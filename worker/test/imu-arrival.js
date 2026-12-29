import assert from "node:assert/strict";

export async function checkImuDecisions(gql) {
  const ride = crypto.randomUUID();
  const time = "2026-12-04T23:56:15Z";
  const fields =
    "sessionId eventId stopId occurredAt recordedAt outcome targetStationId etaSeconds elapsedSeconds fixAccuracyMeters holdReason fixSpeedMps evidence {sensorMs phase magneticGuidance barometer {status sampleSensorMs pressureHpa rangeHpa} observation {baseline magnetic guardedRestart stopProbability magneticObserved magneticSd vetoEvidence guardedMagneticVeto}}";
  const write = (id, outcome, at = time, extra = "") =>
    `mutation { sendImuArrivalDecision(input: {sessionId:"${ride}", eventId:"${id}", stopId:"nerima", occurredAt:"${at}", outcome:${outcome}, targetStationId:9930135, etaSeconds:78.3, elapsedSeconds:18.6 ${extra}}) { ${fields} } }`;
  const read = (session, filter = "") =>
    `{imuArrivalDecisions(sessionId:"${session}" ${filter}) { ${fields} }}`;
  const apply = write("c", "ARRIVAL_APPLIED", "2026-12-05T00:00:00Z");
  assert.ok((await gql(apply, "observer")).errors);
  assert.ok((await gql(read(ride), "events")).errors);
  assert.ok(
    (await gql(write("bad", "STOP_DETECTED", time, "fixAgeMs:-1"), "events"))
      .errors
  );
  const first = await gql(apply, "telemetry");
  assert.ok(
    first.data?.sendImuArrivalDecision?.recordedAt,
    JSON.stringify(first)
  );
  assert.deepEqual(await gql(write("c", "ARRIVAL_HELD"), "events"), first);
  for (const [id, outcome] of [
    ["b", "BEFORE_ARRIVAL_WINDOW"],
    ["a", "STOP_DETECTED"],
  ]) {
    assert.equal((await gql(write(id, outcome), "events")).errors, undefined);
  }
  const rows = async (session, filter) => {
    const result = await gql(read(session, filter), "observer");
    assert.equal(result.errors, undefined, JSON.stringify(result));
    return result.data.imuArrivalDecisions;
  };
  assert.deepEqual(
    (await rows(ride)).map((r) => r.eventId),
    ["c", "b", "a"]
  );
  assert.deepEqual(await rows(ride, `to:"${time}"`), []);
  const pair = await rows(ride, `from:"${time}" to:"2026-12-04T23:56:16Z"`);
  assert.deepEqual(
    pair.map((r) => [
      r.outcome,
      r.stopId,
      r.etaSeconds,
      r.elapsedSeconds,
      r.fixAccuracyMeters,
    ]),
    [
      ["BEFORE_ARRIVAL_WINDOW", "nerima", 78.3, 18.6, null],
      ["STOP_DETECTED", "nerima", 78.3, 18.6, null],
    ]
  );
  assert.deepEqual(
    (await rows(ride, "limit:1")).map((r) => r.eventId),
    ["c"]
  );
  assert.deepEqual(await rows(ride + "-other"), []);
  for (const [id, extra, reason, speed] of [
    ["moving", "holdReason:MOVING fixSpeedMps:3", "MOVING", 3],
    ["stopped", "holdReason:FRESH_LOCATION fixSpeedMps:0", "FRESH_LOCATION", 0],
    ["missing", "holdReason:FRESH_LOCATION", "FRESH_LOCATION", null],
    ["ambiguous", "holdReason:AMBIGUOUS_STOP fixSpeedMps:0", "AMBIGUOUS_STOP", 0],
    ["legacy", "", null, null],
  ]) {
    const saved = await gql(write(id, "ARRIVAL_HELD", time, extra), "telemetry");
    assert.equal(saved.errors, undefined);
    const row = (await rows(ride)).find((r) => r.eventId === id);
    assert.deepEqual([row.holdReason, row.fixSpeedMps], [reason, speed]);
  }
  const distance = await gql(
    write("ambiguous-distance", "DISTANCE_ARRIVAL_HELD", time, "holdReason:AMBIGUOUS_STOP"),
    "events"
  );
  assert.equal(distance.data?.sendImuArrivalDecision?.holdReason, "AMBIGUOUS_STOP");
  assert.deepEqual(await gql(write("ambiguous-distance", "ARRIVAL_APPLIED"), "events"), distance);
  const held = (await rows(ride)).filter((row) => row.eventId === "ambiguous-distance");
  assert.deepEqual(held, [distance.data.sendImuArrivalDecision]);
  const invalid = await gql(
    write("bad-speed", "ARRIVAL_HELD", time, "fixSpeedMps:-1"), "events"
  );
  assert.ok(invalid.errors);
  for (const [id, outcome, phase] of [
    ["start", "RUNNING", "RUNNING"], ["wait", "WAITING", "WAITING"], ["gap", "GAP_RESET", "WAITING"],
  ]) {
    const extra = `evidence:{sensorMs:0,phase:${phase},magneticGuidance:true}`;
    assert.equal((await gql(write(id, outcome, time, extra), "telemetry")).errors, undefined);
    const row = (await rows(ride)).find((r) => r.eventId === id);
    assert.deepEqual(row.evidence, {sensorMs: 0, phase, magneticGuidance: true, barometer:null, observation:null});
  }
  for (const [id, value, veto] of [["zero",0,false],["veto",4,true],["field-missing",null,null]]) {
    const obs = `baseline:STOP magnetic:RUNNING guardedRestart:RUNNING stopProbability:0.9 magneticObserved:${value!==null} magneticSd:${value} vetoEvidence:${veto} guardedMagneticVeto:${veto}`;
    const extra = `evidence:{sensorMs:10 phase:RUNNING magneticGuidance:true observation:{${obs}}}`;
    assert.equal((await gql(write(id, "DISTANCE_ARRIVAL_HELD", time, extra), "telemetry")).errors, undefined);
    const row = (await rows(ride)).find((r) => r.eventId === id);
    assert.deepEqual([row.evidence.observation.magneticSd,row.evidence.observation.guardedMagneticVeto], [value,veto]);
  }
  for (const [id, outcome, status, sample, range, pressure, reason] of [
    ["pressure-variable", "ARRIVAL_APPLIED", "VARIABLE", 1000, 0.3, 1001.25, null],
    ["pressure-stable", "ARRIVAL_HELD", "STABLE", 2000, 0.04, 1001.21, "FRESH_LOCATION"],
    ["no-pressure", "ARRIVAL_APPLIED", "MISSING", null, null, null, null],
  ]) {
    const extra = `holdReason:${reason} evidence:{sensorMs:2500 phase:STOP magneticGuidance:false barometer:{status:${status} sampleSensorMs:${sample} pressureHpa:${pressure} rangeHpa:${range}}}`;
    assert.equal((await gql(write(id, outcome, time, extra), "telemetry")).errors, undefined);
    const row = (await rows(ride)).find(r => r.eventId === id);
    assert.equal(row.stopId, "nerima");
    assert.equal(row.holdReason, reason);
    assert.deepEqual(row.evidence.barometer, {status, sampleSensorMs:sample, pressureHpa:pressure, rangeHpa:range});
  }
  const invalidPressure = [
    ["future-sample", "status:STALE sampleSensorMs:2501 pressureHpa:1001"],
    ["missing-with-value", "status:MISSING pressureHpa:1001"],
    ["stable-without-range", "status:STABLE sampleSensorMs:2500 pressureHpa:1001"],
    ["negative-range", "status:VARIABLE sampleSensorMs:2400 pressureHpa:1001 rangeHpa:-1"],
  ];
  for (const [id, barometer] of invalidPressure) {
    const extra = `evidence:{sensorMs:2500 phase:STOP magneticGuidance:false barometer:{${barometer}}}`;
    const response = await gql(write(id, "STOP_DETECTED", time, extra), "telemetry");
    assert.ok(response.errors?.length, id);
  }
  const savedIds = new Set((await rows(ride)).map(row => row.eventId));
  for (const [id] of invalidPressure) assert.equal(savedIds.has(id), false, id);
  return ride;
}
