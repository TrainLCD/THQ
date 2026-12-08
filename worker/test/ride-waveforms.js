import assert from "node:assert/strict";
import { randomInt } from "node:crypto";

export async function checkRideWaveforms(gql) {
  const session = crypto.randomUUID();
  // Per-run windows keep concurrent runs and old fixtures in the reference DB separate.
  const time = Date.UTC(2060, 0, 1) + randomInt(2 ** 40) * 4;
  const from = new Date(time).toISOString();
  const to = new Date(time + 1).toISOString();
  const fields =
    "sessionId captureId sequence timestamp final samples version appVersion device platform channel";
  const read = (args = "", token = "observer", id = session) =>
    gql(
      `{rideWaveforms(sessionId:"${id}",from:"${from}",to:"${to}" ${args}){${fields}}}`,
      token,
    );
  const samples = `[["pressure",${time},0.12345678901234568,1001.25]]`;
  const write = (
    capture,
    sequence,
    rows = samples,
    extra = {},
    token = "telemetry",
  ) => {
    const input = {
      sessionId: JSON.stringify(session),
      captureId: JSON.stringify(capture),
      sequence,
      version: 1,
      timestamp: time,
      final: false,
      samples: rows,
      channel: "canary",
      platform: "ios",
      appVersion: '"test"',
      device: '"phone"',
      ...extra,
    };
    const args = Object.entries(input)
      .map(([k, v]) => `${k}:${v}`)
      .join(",");
    return gql(`mutation {sendRideWaveform(input:{${args}})}`, token);
  };
  for (const token of ["observer", "events"])
    assert.ok((await write("a", 0, samples, {}, token)).errors);
  assert.ok((await read("", "telemetry")).errors);
  for (const invalid of [
    { version: 2 },
    { channel: "production" },
    { platform: "macos" },
    { sequence: -1 },
    { samples: "[]" },
    { samples: '[["pressure",1,0,1]]' },
    { samples: '[["unknown",1]]' },
  ]) {
    assert.ok(
      (await write("bad", 0, samples, invalid)).errors,
      JSON.stringify(invalid),
    );
  }
  assert.ok(
    (await write("extra", 0, `[["motion",${time},{latitude:35}]]`)).errors,
  );
  const a = await Promise.all([write("a", 2), write("a", 2)]);
  assert.ok(
    a.every((r) => r.data?.sendRideWaveform === true),
    JSON.stringify(a),
  );
  assert.ok((await write("a", 2, samples, { final: true })).errors);
  for (const result of [
    await write("a", 0),
    await write("b", 0, "[]", { final: true }),
    await write("outside", 0, "[]", { timestamp: time + 1, final: true }),
  ])
    assert.equal(result.data?.sendRideWaveform, true, JSON.stringify(result));
  const rows = async (...args) => {
    const res = await read(...args);
    assert.equal(res.errors, undefined, JSON.stringify(res));
    return res.data.rideWaveforms;
  };
  const first = await rows("limit:1");
  assert.equal(first.length, 1);
  assert.deepEqual([first[0].captureId, first[0].sequence], ["a", 0]);
  const rest = await rows('after:{captureId:"a",sequence:0}');
  assert.deepEqual(
    rest.map((r) => [r.captureId, r.sequence, r.final]),
    [
      ["a", 2, false],
      ["b", 0, true],
    ],
  );
  assert.deepEqual(rest[0].samples, JSON.parse(samples));
  assert.deepEqual(await rows('after:{captureId:"b",sequence:0}'), []);
  assert.deepEqual(await rows("", "observer", session + "-other"), []);
  const list = (args = "", end = to) =>
    `{rideWaveformCaptures(from:"${from}",to:"${end}" ${args}){sessionId captureId firstTimestamp lastTimestamp batchCount}}`;
  assert.ok((await gql(list(), "telemetry")).errors);
  const captures = async (args, end) => {
    const result = await gql(list(args, end), "observer");
    assert.equal(result.errors, undefined);
    return result.data.rideWaveformCaptures;
  };
  const matches = await captures();
  assert.deepEqual(
    matches.map((c) => [
      c.captureId,
      c.firstTimestamp,
      c.lastTimestamp,
      c.batchCount,
    ]),
    [
      ["a", time, time, 2],
      ["b", time, time, 1],
    ],
  );
  const partial = await gql(
    `{rideWaveforms(sessionId:"${session}",from:"${from.replace("Z", "5Z")}",to:"${to.replace("Z", "5Z")}"){captureId}}`,
    "observer",
  );
  assert.deepEqual(partial.data.rideWaveforms, [{ captureId: "outside" }]);
  const expectedIds = ["a", "b"];
  for (let i = 0; i < 99; i++) {
    const id = `c${String(i).padStart(2, "0")}`;
    assert.equal((await write(id, 0)).data?.sendRideWaveform, true);
    expectedIds.push(id);
  }
  const other = session + "-next";
  assert.equal(
    (await write("a", 0, samples, { sessionId: JSON.stringify(other) })).data
      ?.sendRideWaveform,
    true,
  );
  // A later batch of an earlier capture must not introduce that capture again on page two.
  assert.equal(
    (await write("a", 3, "[]", { timestamp: time + 1, final: true })).data
      ?.sendRideWaveform,
    true,
  );
  const throughNextMs = new Date(time + 2).toISOString();
  const page = await captures("limit:101", throughNextMs);
  assert.deepEqual(
    page.map((c) => [c.sessionId, c.captureId]),
    expectedIds.map((id) => [session, id]),
  );
  const cursor = ({ firstTimestamp, sessionId, captureId }) =>
    `after:{firstTimestamp:${firstTimestamp},sessionId:${JSON.stringify(sessionId)},captureId:${JSON.stringify(captureId)}}`;
  const next = await captures(cursor(page.at(-1)), throughNextMs);
  assert.deepEqual(
    next.map((c) => [c.firstTimestamp, c.sessionId, c.captureId]),
    [
      [time, other, "a"],
      [time + 1, session, "outside"],
    ],
  );
  assert.deepEqual(await captures(cursor(next.at(-1)), throughNextMs), []);
  assert.deepEqual(await captures(cursor(page.at(-2)), to), [
    page.at(-1),
    next[0],
  ]);
  assert.ok((await gql(list("limit:102"), "observer")).errors);
  const interactions = await gql(
    `{interactionEvents(sessionId:"${session}"){id}}`,
    "observer",
  );
  assert.deepEqual(interactions.data?.interactionEvents, []);
}
