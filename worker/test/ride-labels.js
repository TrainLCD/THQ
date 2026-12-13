import assert from "node:assert/strict";

function ride(gql) {
  const session = crypto.randomUUID();
  const mark = async (timestamp, sequence, kind, extra = "", station = 7) => {
    const result = await gql(`mutation {sendInteractionEvent(input:{sessionId:"${session}",appVersion:"test",platform:ios,
      channel:canary,eventName:"ride_observation",timestamp:${timestamp},properties:{
      kind:"${kind}",sequence:${sequence},stationId:${station} ${extra}}}){sessionId}}`, "events");
    assert.equal(result.data?.sendInteractionEvent?.sessionId, session);
  };
  const list = async (all = false) => {
    const result = await gql(`{rideLabels(sessionId:"${session}",includeDisabled:${all}){labelId visitId visitRevision cancelled excluded}}`, "observer");
    assert.equal(result.errors, undefined, JSON.stringify(result));
    return result.data.rideLabels;
  };
  const edit = (target, disabled, rev, writer = true) =>
    gql(`mutation {editRideLabel(sessionId:"${session}",target:"${target}",disabled:${disabled},expectedRevision:${rev})}`, "observer", writer);
  const summary = async () => (await gql(`{stopComparisonSummary(sessionIds:["${session}"]){
    labeledSegments targetArrivals detectedWithMagnetic totalSegments}}`,"observer")).data.stopComparisonSummary;
  return { session, mark, list, edit, summary };
}

export async function checkRideLabels(gql, cancelViaAgent) {
  const { session, mark, list, edit, summary } = ride(gql);
  await mark(1000, 1, "actual_arrival");
  await mark(2000, 2, "actual_departure");
  await mark(2000, 2, "actual_departure");
  await mark(3000, 3, "actual_arrival");
  const segment = await gql(`mutation{sendStopComparison(input:{sessionId:"${session}",segmentIndex:0,fromStationId:7,toStationId:7,
    appVersion:"test",platform:ios,osVersion:"test",withMagnetic:[3000],withoutMagnetic:[],magneticMissing:false,magneticFallback:false,
    departureMs:2000,arrivalMs:3000})}`,"telemetry");
  assert.equal(segment.data?.sendStopComparison,true);
  assert.deepEqual(await summary(),{labeledSegments:1,targetArrivals:1,detectedWithMagnetic:1,totalSegments:1});
  const [arrival, departure, revisit] = await list();
  assert.equal(arrival.visitId, departure.visitId);
  assert.notEqual(revisit.visitId, arrival.visitId);
  assert.equal((await list()).length, 3);
  assert.ok((await edit(arrival.visitId,true,0,false)).errors);
  await cancelViaAgent(session, departure.labelId);
  assert.deepEqual(await list(), [arrival, revisit]);
  assert.deepEqual((await list(true))[1], {...departure, cancelled:true});
  assert.equal((await edit(arrival.visitId,true,0)).data?.editRideLabel,true);
  await cancelViaAgent(session, departure.labelId);
  await mark(4000, 4, "cancel_actual", `targetLabelId:"${departure.labelId}"`);
  await mark(4000, 4, "cancel_actual", `targetLabelId:"${departure.labelId}"`);
  assert.deepEqual(await list(), [revisit]);
  assert.equal((await edit(arrival.visitId,false,1)).data?.editRideLabel,true);
  assert.ok((await edit(arrival.visitId,true,0)).errors);
  assert.deepEqual(await list(), [{...arrival, visitRevision:2},revisit]);
  assert.deepEqual((await list(true))[1], {...departure,cancelled:true,visitRevision:2});
  assert.deepEqual(await summary(),{labeledSegments:0,targetArrivals:1,detectedWithMagnetic:1,totalSegments:1});
  assert.equal((await edit(revisit.visitId,true,0)).data?.editRideLabel,true);
  assert.deepEqual(await summary(),{labeledSegments:0,targetArrivals:0,detectedWithMagnetic:0,totalSegments:1});
  // An older comparison can be edited before a delayed interaction supplies its sequence.
  const historical = await gql(`mutation{sendStopComparison(input:{sessionId:"${session}",segmentIndex:1,fromStationId:9,toStationId:10,
    appVersion:"test",platform:ios,osVersion:"test",withMagnetic:[],withoutMagnetic:[],magneticMissing:false,magneticFallback:false,
    departureMs:9000})}`,"telemetry");
  assert.equal(historical.data?.sendStopComparison,true);
  const before = (await list()).at(-1);
  await cancelViaAgent(session,before.labelId);
  assert.equal((await edit(before.visitId,true,0)).data?.editRideLabel,true);
  await mark(9000,9,"actual_departure",'visitId:"explicit-visit"',9);
  const after = (await list(true)).at(-1);
  assert.equal(after.cancelled,true);
  assert.equal(after.excluded,true);
  assert.equal(after.visitId,before.visitId);
  assert.equal(after.visitRevision, 1);
  assert.equal((await edit(after.visitId,false,1)).data?.editRideLabel,true);
  assert.ok(!(await list()).some((label)=>label.labelId===after.labelId));
  // The legacy departure was excluded before the matching arrival reached THQ.
  await mark(12000, 12, "actual_departure", "", '"42"');
  const early = (await list()).at(-1);
  assert.equal((await edit(early.visitId, true, 0)).data?.editRideLabel, true);
  await mark(11000, 11, "actual_arrival", "", 42);
  const pair = (await list(true)).slice(-2);
  assert.ok(pair.every((row) => row.visitId === early.visitId && row.visitRevision === 1 && row.excluded));
  assert.equal((await edit(early.visitId, false, 1)).data?.editRideLabel, true);
  assert.equal((await list()).at(-1).labelId, early.labelId);

  // A device cancellation targets the original comparison key before the tap arrives.
  const comparison = await gql(`mutation{sendStopComparison(input:{sessionId:"${session}",segmentIndex:2,fromStationId:42,toStationId:43,
    appVersion:"test",platform:ios,osVersion:"test",withMagnetic:[],withoutMagnetic:[],magneticMissing:false,magneticFallback:false,
    departureMs:12000,arrivalMs:15000})}`, "telemetry");
  assert.equal(comparison.data?.sendStopComparison, true);
  const fallback = (await list()).at(-1);
  assert.ok(fallback.labelId.startsWith("label/comparison-"));
  await mark(16000, 16, "cancel_actual", `targetLabelId:"${fallback.labelId}"`);
  await mark(15000, 15, "actual_arrival", "", '"43"');
  assert.equal((await list(true)).at(-1).cancelled, true);
  assert.equal((await list()).at(-1).labelId, early.labelId);
  assert.equal((await summary()).targetArrivals, 0);

  await checkMergedVisits(gql);
}

async function checkMergedVisits(gql) {
  // The late arrival joins an edited departure to an already edited explicit visit.
  for (const restored of ["departure", "arrival", "neither", "comparison"]) {
    const { session, mark, list, edit, summary } = ride(gql);
    await mark(1000, 1, "actual_arrival", 'visitId:"stopA"');
    await mark(1500, 2, "actual_arrival", "", 8);
    if (restored === "comparison") {
      const legacy = await gql(`mutation{sendStopComparison(input:{sessionId:"${session}",segmentIndex:1,fromStationId:7,toStationId:8,
        appVersion:"test",platform:ios,osVersion:"test",withMagnetic:[],withoutMagnetic:[],magneticMissing:false,magneticFallback:false,
        departureMs:3000})}`, "telemetry");
      assert.equal(legacy.data?.sendStopComparison, true);
    } else {
      await mark(3000, 4, "actual_departure");
    }
    const segment = await gql(`mutation{sendStopComparison(input:{sessionId:"${session}",segmentIndex:0,fromStationId:6,toStationId:7,
      appVersion:"test",platform:ios,osVersion:"test",withMagnetic:[1000],withoutMagnetic:[],magneticMissing:false,magneticFallback:false,
      arrivalMs:1000})}`, "telemetry");
    assert.equal(segment.data?.sendStopComparison, true);
    const [arrival, other, departure] = await list();
    const restoredId = restored === "neither" ? null
      : restored === "arrival" ? arrival.visitId : departure.visitId;
    for (const { visitId } of [arrival, departure]) {
      assert.equal((await edit(visitId, true, 0)).data?.editRideLabel, true);
      if (restoredId === visitId)
        assert.equal((await edit(visitId, false, 1)).data?.editRideLabel, true);
    }
    await mark(2000, 3, "actual_arrival", 'visitId:"stopA"');
    if (restored === "comparison") await mark(3000, 4, "actual_departure");
    assert.equal((await summary()).targetArrivals, 0);
    assert.deepEqual(await list(), [other]);
    const merged = (await list(true)).filter(row => row.labelId !== other.labelId);
    assert.equal(merged.length, 3);
    const { visitId, visitRevision } = merged[0];
    assert.equal(visitId, arrival.visitId);
    assert.equal(visitRevision, restoredId ? 3 : 2);
    assert.ok(merged.every(row => row.visitId === visitId && row.visitRevision === visitRevision && row.excluded));
    assert.ok((await edit(visitId, false, restoredId === visitId ? 2 : 1)).errors);
    assert.equal((await edit(visitId, false, visitRevision)).data?.editRideLabel, true);
    assert.equal((await list()).length, 4);
    assert.equal((await summary()).targetArrivals, 1);
    const next = (await list())[0].visitRevision;
    assert.ok(next > visitRevision);
    assert.equal((await edit(visitId, true, next)).data?.editRideLabel, true);
    assert.ok((await edit(visitId, false, visitRevision)).errors);
    assert.deepEqual(await list(), [other]);
    assert.equal((await summary()).targetArrivals, 0);
  }
}
