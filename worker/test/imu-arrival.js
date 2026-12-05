import assert from "node:assert/strict";

export async function checkImuDecisions(gql) {
  const ride = crypto.randomUUID();
  const time = "2026-12-04T23:56:15Z";
  const fields =
    "sessionId eventId stopId occurredAt recordedAt outcome targetStationId etaSeconds elapsedSeconds fixAccuracyMeters";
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
}
