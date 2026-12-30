import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

export async function checkGuidance(url) {
  const endpoint = new URL("/graphql", url).href;
  const gql = async (query, variables, token = "telemetry") => {
    const res = await fetch(endpoint, {
      method: "POST",
      headers: { authorization: "Bearer " + token, "content-type": "application/json" },
      body: JSON.stringify({ query, variables }),
    });
    return res.json();
  };
  const send = "mutation($input:InteractionEventInput!){sendInteractionEvent(input:$input){sessionId}}";
  const t = Date.UTC(2026, 0, 3);
  for (const platform of ["ios", "android"]) {
    const sessionId = crypto.randomUUID();
    const put = async (properties, eventName = "ride_guidance", timestamp = t + 1) => {
      const input = { sessionId, platform, appVersion: "1(2)", channel: "canary",
        eventName, timestamp, properties };
      const result = await gql(send, { input });
      assert.equal(result.errors, undefined, JSON.stringify(result.errors));
      assert.equal(result.data.sendInteractionEvent.sessionId, sessionId);
    };
    // Identical location history, with and without a single guidance event in the gap.
    for (const ts of [t, t + 70000]) {
      const result = await gql(`mutation {sendLocation(input:{sessionId:"${sessionId}",
        device:"${sessionId}",state:moving,stationId:100201,lineId:1002,timestamp:${ts},
        coords:{latitude:35,longitude:139,speed:90,accuracy:5}}){sessionId}}`);
      assert.equal(result.errors, undefined, JSON.stringify(result.errors));
    }
    const freezes = async () => {
      const result = await gql(`{locationFreezes(filter:{sessionId:"${sessionId}",
        from:"2026-01-03T00:00:00Z",to:"2026-01-03T01:00:00Z"}){gapMs aliveEventCount}}`, {}, "observer");
      return result.data.locationFreezes;
    };
    assert.deepEqual(await freezes(), []);
    const common = { version: 1, rideId: 1, routeRevision: 1, visitOrder: 0,
      transport: "rail", runId: "rail", sequence: 1, windowIndex: 1, osVersion: null };
    const summary = { ...common, kind: "summary", source: "live", mode: "rust",
      startedAtMs: t, durationMs: 1, inputSetId: null, events: 1, queries: 0, notices: 1,
      totalMs: 0.1, p95Ms: 0.1, processCpuMs: 0, jsCpuMs: null, energyValue: null,
      energyUnit: null, energyScope: null, energyMethod: null, final: true };
    const imu = { mode: "compare", imuTrials: 3, imuEstimates: 2, imuDecisions: 1,
      imuTotalMs: 4, imuP95Ms: 2, imuDecisionP95Ms: 5, imuMatches: 5,
      imuMismatches: 0, imuBridgeErrors: 0, imuMismatchField: null };
    for (const patch of [
      { mode: "rust" }, { imuMatches: 6 }, { imuDecisions: 4 }, { imuP95Ms: -1 },
      { imuDecisions: 0 }, { imuTrials: undefined }, { imuBridgeErrors: 1.1 },
      { imuMismatches: 1, imuMismatchField: "raw" }, { source: "replay", inputSetId: "a" },
    ]) {
      const input = { sessionId, platform, appVersion: "1(2)", channel: "canary",
        eventName: "ride_guidance", timestamp: t + 1, properties: { ...summary, ...imu, ...patch } };
      const result = await gql(send, { input });
      assert.ok(result.errors?.some(e => e.message.includes("IMU")), JSON.stringify(result));
    }
    const recovery = {
      gpsRecoverySuccesses: 1, gpsRecoveryFailures: 0, gpsRecoveryTotalMs: 0.5,
      guidanceRecoverySuccesses: 0, guidanceRecoveryFailures: 0, guidanceRecoveryTotalMs: 0,
      imuRecoverySuccesses: 0, imuRecoveryFailures: 0, imuRecoveryTotalMs: 0,
    };
    await put({ ...summary, ...imu, ...recovery });
    assert.deepEqual(await freezes(), [{ gapMs: 70000, aliveEventCount: 1 }]);
    const output = { kind: "notification", stationId: 2, sequence: 1, runId: "rail",
      rideId: 1, visitOrder: 0, windowIndex: 1, trigger: "imu", latencyMs: 0 };
    await put(output, "ride_observation");
    await put({ kind: "display", sequence: 2 }, "ride_observation");
    for (const [index, reason] of ["manual", "bridge_error", "mismatch"].entries()) {
      const runId = "bus-" + index;
      const rideId = index + 2;
      const context = { ...common, transport: "bus", rideId, runId };
      const fromMode = reason === "mismatch" ? "compare" : "rust";
      // Out of order delivery with a retry and delayed speech from the earlier visit.
      await put({ ...summary, ...context, sequence: 3, windowIndex: 2, mode: "typescript" });
      await put({ ...context, kind: "switch", fromMode, toMode: "typescript",
        ...(reason === "mismatch" ? { mismatchField: "state.position.id" } : {}),
        reason, sequence: 2, op: reason === "manual" ? null : reason === "bridge_error" ? "imu" : "fix" });
      for (let i = 0; i < 2; ++i)
        await put({ ...summary, ...context, mode: fromMode, final: false,
          ...(fromMode === "compare" ? { rustTotalMs: 0.025, rustP95Ms: 0.025,
            typescriptTotalMs: 0.05, typescriptP95Ms: 0.05 } : {}) });
      await put({ ...output, rideId, runId, kind: "speech", latencyMs: 35,
        requestedVisitOrder: 0, visitOrder: 2, sequence: 3 + index }, "ride_observation", t + 36);
    }
    const { stdout } = await promisify(execFile)("python3",
      ["-B", "../scripts/investigate-ride.py", "guidance", sessionId, "--whole-session"],
      { env: { ...process.env, THQ_GRAPHQL_URL: endpoint, THQ_OBSERVER_AUTH_TOKEN: "observer" } });
    const report = JSON.parse(stdout);
    assert.equal(report.retrievalComplete, true, stdout);
    assert.equal(report.retries.metrics, 3);
    assert.equal(report.runs.length, 4);
    assert.ok(report.runs.every(run => run.complete));
    assert.deepEqual(report.observations.map(o => o.mode), ["compare", null, "rust", "rust", "compare"]);
    assert.equal(report.runs.find(r => r.runId === "rail").events[0].processCpuPercent, 0);
    const rail = report.runs.find(r => r.runId === "rail");
    assert.deepEqual(rail.recovery.gps, { attempts: 1, successes: 1, failures: 0, totalMs: 0.5, meanMs: 0.5 });
    assert.equal(report.runs.find(r => r.runId === "bus-0").recovery, null);
    assert.equal(rail.imu.status, "matched");
    assert.equal(rail.imu.matches, 5);
    assert.equal(rail.imu.meanMs, 0.8);
    assert.equal(rail.events[0].properties.imuDecisionP95Ms, 5);
    assert.equal(report.observations[0].mode, "compare");
    assert.equal(report.latencies[0].mode, "compare");
    assert.equal(report.runs.find(r => r.runId === "bus-0").imu, null);
    const compared = report.runs.find(r => r.runId === "bus-2");
    assert.deepEqual(compared.comparison, {
      matches: 1, mismatches: 1, bridgeErrors: 0, matchRatePercent: 50, status: "failed",
    });
    assert.deepEqual(compared.comparisonTimings, {
      events: 1, rustTotalMs: 0.025, rustMeanMs: 0.025, typescriptTotalMs: 0.05, typescriptMeanMs: 0.05,
    });
    assert.equal(compared.events[0].properties.rustP95Ms, 0.025);
    assert.equal(compared.events[0].properties.typescriptP95Ms, 0.05);
    assert.equal(compared.events[1].properties.mismatchField, "state.position.id");
    const labels = await gql(`{rideLabels(sessionId:"${sessionId}"){labelId}}`, {}, "observer");
    assert.deepEqual(labels.data.rideLabels, []);
  }
}
