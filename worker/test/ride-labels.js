import assert from "node:assert/strict";

export async function checkRideLabels(gql, cancelViaAgent) {
  const session = crypto.randomUUID();
  const mark = async (timestamp, sequence, kind, extra = "", station = 7) => {
    const result = await gql(`mutation {sendInteractionEvent(input:{sessionId:"${session}",appVersion:"test",platform:ios,
      channel:canary,eventName:"ride_observation",timestamp:${timestamp},properties:{
      kind:"${kind}",sequence:${sequence},stationId:${station} ${extra}}}){sessionId}}`, "events");
    assert.equal(result.data?.sendInteractionEvent?.sessionId, session);
  };
  const list = async (all = false) => {
    const result = await gql(`{rideLabels(sessionId:"${session}",includeDisabled:${all}){labelId visitId cancelled excluded}}`, "observer");
    assert.equal(result.errors, undefined, JSON.stringify(result));
    return result.data.rideLabels;
  };
  const edit = (target, disabled, rev, writer = true) =>
    gql(`mutation {editRideLabel(sessionId:"${session}",target:"${target}",disabled:${disabled},expectedRevision:${rev})}`, "observer", writer);
  await mark(1000, 1, "actual_arrival");
  await mark(2000, 2, "actual_departure");
  await mark(2000, 2, "actual_departure");
  await mark(3000, 3, "actual_arrival");
  const segment = await gql(`mutation{sendStopComparison(input:{sessionId:"${session}",segmentIndex:0,fromStationId:7,toStationId:7,
    appVersion:"test",platform:ios,osVersion:"test",withMagnetic:[3000],withoutMagnetic:[],magneticMissing:false,magneticFallback:false,
    departureMs:2000,arrivalMs:3000})}`,"telemetry");
  assert.equal(segment.data?.sendStopComparison,true);
  const summary = async () => (await gql(`{stopComparisonSummary(sessionIds:["${session}"]){
    labeledSegments targetArrivals detectedWithMagnetic totalSegments}}`,"observer")).data.stopComparisonSummary;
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
  assert.deepEqual(await list(), [arrival,revisit]);
  assert.deepEqual((await list(true))[1], {...departure,cancelled:true});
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
  assert.equal((await edit(after.visitId,false,1)).data?.editRideLabel,true);
  assert.ok(!(await list()).some((label)=>label.labelId===after.labelId));
}
