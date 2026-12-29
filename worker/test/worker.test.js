import { checkGuidance } from "./ride-guidance.js";
import { checkRideLabels } from "./ride-labels.js";
import { checkRideWaveforms } from "./ride-waveforms.js";
import { checkImuDecisions } from "./imu-arrival.js";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { createServer } from "node:http";
import { once } from "node:events";
import { mkdtemp, readdir, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { Miniflare, convertV4MiniflareOptions } from "miniflare";

test(
  "ingest, subscribe, restart and query the same ride",
  { timeout: 60000 },
  async (t) => {
    const state = await mkdtemp(path.join(tmpdir(), "thq-worker-"));
    const deliveries = [];
    const receiver = createServer(async (req, res) => {
      let body = "";
      for await (const chunk of req) body += chunk;
      deliveries.push({ method: req.method, body: JSON.parse(body) });
      res.writeHead(204).end();
      receiver.emit("delivery");
    });
    receiver.listen(0, "127.0.0.1");
    await once(receiver, "listening");
    t.after(() => receiver.close());
    const options = {
      modulesRoot: "dist",
      modules: [
        { type: "ESModule", path: "dist/index.js" },
        ...(await readdir("dist"))
          .filter((name) => name.endsWith(".wasm"))
          .map((name) => ({ type: "CompiledWasm", path: "dist/" + name })),
      ],
      compatibilityDate: "2026-11-01",
      durableObjects: { HUB: { className: "TelemetryHub", useSQLite: true } },
      d1Databases: ["DB"],
      isolatedResourcePersistencePath: state,
      resourcePersistencePath: state,
      bindings: {
        THQ_OBSERVER_AUTH_TOKEN: "observer",
        THQ_EVENTS_AUTH_TOKEN: "events",
        THQ_ORCA_RIDE_ALERTS: "true",
        THQ_ORCA_WEBHOOK_URL: `http://127.0.0.1:${receiver.address().port}/hook`,
        THQ_TELEMETRY_AUTH_TOKEN: "telemetry",
      },
    };
    let mf = new Miniflare(convertV4MiniflareOptions(options));
    t.after(async () => {
      await mf.dispose();
      await rm(state, { recursive: true, force: true });
    });
    const db = await mf.getD1Database("DB");
    const legacySession = crypto.randomUUID();
    for (const name of (await readdir("migrations"))
      .filter((name) => name.endsWith(".sql"))
      .sort()) {
      if (name === "0009_location_timestamp.sql") {
        await db.prepare(`INSERT INTO location_logs
          (id, session_id, device, state, line_id, latitude, longitude, timestamp)
          VALUES (?, ?, 'legacy', 'moving', 1, 35, 139, 1706000000000)`)
          .bind(legacySession, legacySession).run();
      }
      const migration = await readFile(path.join("migrations", name), "utf8");
      await db.batch(
        migration
          .split(";")
          .map((s) => s.trim())
          .filter(Boolean)
          .map((s) => db.prepare(s)),
      );
    }
    await promisify(execFile)(
      "python3",
      ["../scripts/check-stop-comparison.py"],
      {
        env: {
          ...process.env,
          ...options.bindings,
          THQ_GRAPHQL_URL: new URL("/graphql", await mf.ready).href,
        },
      },
    );
    const gql = async (query, token, native = false, writer = false) => {
      const init = {
        method: "POST",
        headers: {
          "content-type": "application/json",
          authorization: "Bearer " + token,
          ...(writer ? { "x-thq-events-token": "events" } : {}),
        },
        body: JSON.stringify({ query }),
      };
      const res = native
        ? await fetch(process.env.THQ_REFERENCE_URL + "/graphql", init)
        : await mf.dispatchFetch("http://local/graphql", init);
      const body = await res.text();
      assert.equal(res.status, 200, body);
      return JSON.parse(body);
    };
    const legacy = await gql(`{locations(sessionId:"${legacySession}") {timestamp coords {locationTimestampMs}}}`, "observer");
    assert.deepEqual(legacy.data.locations, [
      { timestamp: 1706000000000, coords: { locationTimestampMs: null } },
    ]);
    await checkRideWaveforms(gql);
    if (process.env.THQ_REFERENCE_URL)
      await checkRideWaveforms((query, token) => gql(query, token, true));
    const imuSession = await checkImuDecisions(gql);
    if (process.env.THQ_REFERENCE_URL)
      await checkImuDecisions((query, token) => gql(query, token, true));
    const malformed = await mf.dispatchFetch("http://local/graphql", {
      method: "POST",
      body: "{",
    });
    assert.equal(malformed.status, 400);
    const ride = crypto.randomUUID();
    const time = Date.UTC(2026, 0, 1);
    const from = new Date(time).toISOString(),
      to = new Date(time + 200000).toISOString();
    const location = (
      ts,
      station,
      accuracy,
      version = "",
      fixTime,
    ) => `mutation {sendLocation(input: { sessionId:"${ride}",device:"${ride}",state:arrived,
    ${version} stationId:${station}, lineId:1002,coords:{latitude:35,longitude:139,speed:90,accuracy:${accuracy}${fixTime === undefined ? "" : ",locationTimestampMs:" + fixTime}},timestamp:${ts}}){sessionId}}`;
    const interaction = `mutation {sendInteractionEvent(input:{sessionId:"${ride}",appVersion:"canary-test",platform:ios,
    channel:canary,eventName:"check",properties:{ok:true},timestamp:${time + 2000}}){sessionId}}`;
    const log = `mutation {sendLogEvent(input:{sessionId:"${ride}",appVersion:"canary-test",platform:ios,channel:canary,
    type:app,level:info,message:"alive",timestamp:${time + 1000}}){sessionId}}`;
    const socketResponse = (token) =>
      mf.dispatchFetch("http://local/ws", {
        headers: {
          Upgrade: "websocket",
          "Sec-WebSocket-Protocol": "thq, thq-auth-" + token,
        },
      });
    assert.equal((await socketResponse("events")).status, 401);
    assert.ok((await gql(location(time, 100201, 10), "events")).errors);
    assert.ok((await gql(log, "observer")).errors);
    assert.ok((await gql("{locations {id}}", "telemetry")).errors);

    async function ingest(query, token) {
      assert.equal((await gql(query, token)).errors, undefined);
      if (process.env.THQ_REFERENCE_URL)
        assert.equal((await gql(query, token, true)).errors, undefined);
    }
    await ingest(location(time, 100201, 10, "", time - 120000), "telemetry");
    const { webSocket: socket } = await socketResponse("observer");
    socket.accept();
    const next = () =>
      once(socket, "message").then(([m]) => JSON.parse(m.data));
    const snapshot = next();
    socket.send(JSON.stringify({ type: "subscribe" }));
    const replay = await snapshot;
    assert.equal(replay.type, "location_update");
    assert.equal(replay.timestamp, time);
    assert.equal(replay.coords.locationTimestampMs, time - 120000);
    const live = next();
    await ingest(log, "events");
    assert.equal((await live).log.message, "alive");
    await ingest(interaction, "events");
    await db
      .prepare(
        "CREATE TRIGGER fail_location BEFORE INSERT ON location_logs BEGIN SELECT RAISE(ABORT, 'test failure'); END",
      )
      .run();
    assert.ok(
      (await gql(location(time + 70000, 100202, 30), "telemetry")).errors,
    );
    await db.prepare("DROP TRIGGER fail_location").run();
    await ingest(location(time + 70000, 100202, 30), "telemetry");
    socket.close();
    await mf.dispose();
    mf = new Miniflare(convertV4MiniflareOptions(options));

    await ingest(
      location(time + 71000, 100203, 50, 'appVersion:"second-build"'),
      "telemetry",
    );
    const filter = `{from:"${from}",to:"${to}",sessionId:"${ride}"}`;
    const query = `{
    locations(sessionId:"${ride}") {segmentId timestamp coords { accuracy locationTimestampMs }}
    interactionEvents(sessionId:"${ride}") {properties}
    logEvents(sessionId:"${ride}") {message}
    accuracyByLine(lineId:"1002",from:"${from}",to:"${to}",bucketSize:hour) {buckets {bucketStart bucketEnd p90Accuracy avgAccuracy sampleCount}}
    locationFreezes(filter:${filter}) {gapMs aliveEventCount appVersion coordsBeforeGap {locationTimestampMs} coordsAfterGap {locationTimestampMs}}
    locationFreezeSessions(filter:${filter}) {lineIds freezeCount locationCount maxGapMs}
    locationFreezeSummary(filter:${filter}) {freezeCount sessionCount locationCount}
  }`;
    const result = await gql(query, "observer");
    assert.equal(result.errors, undefined, JSON.stringify(result.errors));
    const data = result.data;
    assert.deepEqual(data.locations.map(row => [row.timestamp, row.coords.locationTimestampMs]), [
      [time + 71000, null],
      [time + 70000, null],
      [time, time - 120000],
    ]);
    assert.equal(data.locations[0].segmentId, "1002:100202:100203");
    assert.equal(data.locations[1].segmentId, "1002:100201:100202");
    assert.deepEqual(data.interactionEvents, [{ properties: { ok: true } }]);
    assert.deepEqual(data.logEvents, [{ message: "alive" }]);
    assert.equal(data.accuracyByLine.buckets[0].p90Accuracy, 46);
    assert.deepEqual(data.locationFreezes, [
      { gapMs: 70000, aliveEventCount: 2, appVersion: "canary-test",
        coordsBeforeGap: { locationTimestampMs: time - 120000 }, coordsAfterGap: { locationTimestampMs: null } },
    ]);
    assert.deepEqual(data.locationFreezeSessions, [
      { lineIds: [1002], freezeCount: 0, locationCount: 1, maxGapMs: null },
      { lineIds: [1002], freezeCount: 1, locationCount: 2, maxGapMs: 70000 },
    ]);
    if (process.env.THQ_REFERENCE_URL)
      assert.deepEqual(data, (await gql(query, "observer", true)).data);
    await checkGuidance(await mf.ready);
    if (process.env.THQ_REFERENCE_URL) await checkGuidance(process.env.THQ_REFERENCE_URL);
    const hookRide = crypto.randomUUID();
    const hookLog = log.replace(ride, hookRide);
    assert.equal((await gql(hookLog, "events")).errors, undefined);
    const delivered = once(receiver, "delivery", { signal: AbortSignal.timeout(5000) });
    assert.equal((await gql(hookLog.replace("level:info", "level:error"), "events")).errors, undefined);
    await delivered;
    const history = await gql(`{logEvents(sessionId:"${hookRide}", level:error){id}}`, "observer");
    assert.equal(history.data.logEvents.length, 1);
    assert.deepEqual(deliveries, [{ method: "POST", body: { eventId: history.data.logEvents[0].id } }]);
    const missing = (ts) => location(ts, 100201, 10).replace("speed:90", "speed:-1");
    for (const [query, token, kind, table, timestamp] of [
      [hookLog.replace("level:info", "level:warn"), "events", null],
      [hookLog.replace("level:info", "level:warn").replace("alive", "[useTTS] Already playing, queuing text as pending"), "events", "tts_queued", "logEvents"],
      [hookLog.replace("level:info", "level:warn").replace("alive", "[ttsAudioPlayer] playback stalled, aborting: private-uri"), "events", "tts_stalled", "logEvents"],
      [missing(time + 80000), "telemetry", "speed_missing", "locations", time + 80000],
      [missing(time + 81000), "telemetry", null],
      [location(time + 82000, 100201, 10).replace("speed:90", "speed:0"), "telemetry", null],
      [missing(time + 83000), "telemetry", "speed_missing", "locations", time + 83000],
    ]) {
      const delivery = kind && once(receiver, "delivery", { signal: AbortSignal.timeout(5000) });
      assert.equal((await gql(query, token)).errors, undefined);
      if (delivery) {
        await delivery;
        const locations = table === "locations";
        const rows = await gql(`{${table}(sessionId:"${locations ? ride : hookRide}") {id ${locations ? "timestamp" : "message"}}}`, "observer");
        const row = rows.data[table].find(row => locations ? Number(row.timestamp) === timestamp : query.includes(JSON.stringify(row.message)));
        assert.deepEqual(deliveries.at(-1).body, {eventId: row.id, kind});
      }
    }
    assert.equal(deliveries.length, 5);
    const locationTime = Date.parse("2026-12-04T23:56:30Z");
    const loc = await gql(`mutation {sendLocation(input: {sessionId:"${imuSession}",device:"test",state:arrived,
      stationId:123,lineId:1002,coords:{latitude:35,longitude:139,locationTimestampMs:${locationTime - 120000}},timestamp:${locationTime}}){sessionId}}`, "telemetry");
    assert.equal(loc.errors, undefined, JSON.stringify(loc));
    const { stdout } = await promisify(execFile)("python3", [
      "../scripts/investigate-ride.py",
      "--from", "2026-12-04T23:56:00Z", "--to", "2026-12-05T00:01:00Z",
      "evidence", imuSession, "--imu-arrivals",
    ], {
      env: {
        ...process.env,
        THQ_OBSERVER_AUTH_TOKEN: options.bindings.THQ_OBSERVER_AUTH_TOKEN,
        THQ_GRAPHQL_URL: new URL("/graphql", await mf.ready).href,
      },
    });
    const timeline = JSON.parse(stdout).timeline;
    const locIndex = timeline.findIndex((row) => row.stream === "locations");
    assert.ok(locIndex > 0 && locIndex < timeline.length - 1);
    assert.equal(timeline[locIndex].coords.locationTimestampMs, locationTime - 120000);
    const imuHistory = timeline.filter(
      (row) => row.stream === "imuArrivalDecisions"
    );
    assert.equal(imuHistory.length, 18);
    for (const id of ["ambiguous", "ambiguous-distance"]) {
      assert.equal(imuHistory.find(row => row.eventId === id).holdReason, "AMBIGUOUS_STOP");
    }
    assert.equal(imuHistory.find(row => row.eventId === "pressure-variable").evidence.barometer.pressureHpa, 1001.25);
    assert.equal(imuHistory.find(row => row.eventId === "pressure-stable").evidence.barometer.status, "STABLE");
    assert.equal(imuHistory.find(row => row.eventId === "no-pressure").evidence.barometer.pressureHpa, null);
    assert.equal(imuHistory.find((row) => row.eventId === "moving").holdReason, "MOVING");
    assert.equal(imuHistory.find((row) => row.eventId === "stopped").fixSpeedMps, 0);
    assert.equal(imuHistory.find((row) => row.eventId === "legacy").holdReason, null);
    for (const native of process.env.THQ_REFERENCE_URL ? [false, true] : [false]) {
      const url = new URL("/graphql", native ? process.env.THQ_REFERENCE_URL : await mf.ready).href;
      await checkRideLabels((query, token, writer) => gql(query, token, native, writer),
        (session, id) => promisify(execFile)("python3", ["../scripts/investigate-ride.py", "cancel-label", session, id],
          { env: { ...process.env, ...options.bindings, THQ_GRAPHQL_URL: url } }));
    }
  },
);
