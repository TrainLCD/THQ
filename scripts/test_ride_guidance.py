import unittest
from datetime import datetime, timedelta

from ride_guidance import EPOCH, LIMIT, analyze, history, investigate


def metric(seq=1, run="r", session="s", **extra):
    p = dict(version=1, kind="summary", runId=run, sequence=seq, windowIndex=1,
             source="live", mode="rust", final=True, durationMs=100, processCpuMs=15,
             queries=1, events=5, notices=0)
    return dict(sessionId=session, timestamp=1, properties={**p, **extra})


def output(seq, **extra):
    return dict(sessionId="s", timestamp=2, properties=dict(
        kind="display", sequence=seq, **extra))


class GuidanceTests(unittest.TestCase):
    def test_boundaries_and_gaps(self):
        rows = [metric(5, final=False), metric(2, final=False)]
        for whole, start, end in [(True, "missing", "unconfirmed"),
                                  (False, "outsideOrMissing", "outsideOrMissing")]:
            run, = analyze(rows, [], whole)["runs"]
            self.assertEqual(run["internalGaps"], [[3, 4]])
            self.assertEqual((run["start"], run["end"]), (start, end))
            self.assertFalse(run["complete"])
            self.assertEqual(run["events"][0]["properties"]["sequence"], 2)

    def test_retry_conflict_and_unknown_window(self):
        rows = [metric(), dict(metric(), recordedAt="later", id="new"), metric(processCpuMs=0)]
        display = output(2, runId="r", windowIndex=1)
        report = analyze(rows, [display, output(1), dict(display, id="duplicate"),
                                output(4, ok=True), output(4, ok=1)])
        self.assertEqual(report["retries"], dict(metrics=1, observations=1))
        self.assertEqual([len(v) for v in report["conflicts"]], [2, 2])
        self.assertEqual([r["properties"]["sequence"] for r in report["observations"]], [1, 2])
        self.assertEqual([r["mode"] for r in report["observations"]], [None, None])
        self.assertEqual(report["latencies"], [])

    def test_disputed_sequence_is_not_missing(self):
        rows = [metric(1, final=False), metric(2), metric(2, mode="typescript"), metric(4)]
        run, = analyze(rows, [])["runs"]
        self.assertFalse(run["complete"])
        self.assertEqual(run["internalGaps"], [[3, 3]])
        self.assertEqual(run["disputedSequences"], [2])
        self.assertEqual((run["start"], run["end"]), ("seen", "final"))

    def test_only_disputed_observations_still_bound_a_gap(self):
        rows = [output(i, stationId=station) for i in (3, 1) for station in (10, 20)]
        report = analyze([], rows)
        self.assertEqual(report["observationGaps"], [{"sessionId": "s", "internalGaps": [[2, 2]]}])
        self.assertEqual(report["observations"], [])
        self.assertEqual(len(report["conflicts"]), 2)

    def test_partial_whole_session_does_not_claim_missing_endpoints(self):
        def graphql(query, args):
            if args["name"] == "ride_observation":
                raise ValueError("partial error")
            return {"rows": [metric(2, final=False)]}
        report = investigate(graphql, "s", EPOCH, EPOCH, True)
        self.assertFalse(report["retrievalComplete"])
        run, = report["runs"]
        self.assertEqual((run["start"], run["end"]), ("outsideOrMissing", "outsideOrMissing"))
        self.assertFalse(run["complete"])

    def test_disputed_first_sequence_was_received(self):
        rows = [metric(2), metric(1, final=False), metric(1, final=False, mode="typescript")]
        for whole in (True, False):
            run, = analyze(rows, [], whole)["runs"]
            self.assertEqual((run["start"], run["end"]), ("seen", "final"))
            self.assertEqual(run["disputedSequences"], [1])
            self.assertEqual([r["properties"]["sequence"] for r in run["events"]], [2])
            self.assertFalse(run["complete"])

    def test_disputed_last_sequence_prevents_confirming_an_earlier_final(self):
        rows = [metric(2), metric(1), metric(2, mode="typescript")]
        for whole, end in [(True, "unconfirmed"), (False, "outsideOrMissing")]:
            run, = analyze(rows, [], whole)["runs"]
            self.assertEqual((run["start"], run["end"]), ("seen", end))
            self.assertEqual(run["disputedSequences"], [2])
            self.assertFalse(run["complete"])

    def test_only_disputed_sequences_preserve_run_without_measurements(self):
        rows = [metric(i, mode=mode) for i in (3, 1) for mode in ("rust", "typescript")]
        report = analyze(rows, [output(1, runId="r", windowIndex=1)], whole=True)
        run, = report["runs"]
        self.assertEqual((run["start"], run["end"]), ("seen", "unconfirmed"))
        self.assertFalse(run["complete"])
        self.assertEqual(run["disputedSequences"], [1, 3])
        self.assertEqual(run["internalGaps"], [[2, 2]])
        self.assertEqual(run["events"], [])
        self.assertEqual(len(report["conflicts"]), 2)
        self.assertIsNone(report["observations"][0]["mode"])

    def test_separate_runs_and_nullable_measurements(self):
        rows = [metric(), metric(run="zero", durationMs=0), metric(run="missing", processCpuMs=None)]
        observations = [output(i, runId="r", windowIndex=1, latencyMs=latency, trigger=trigger)
                        for i, (latency, trigger) in enumerate([(None, None), (0, "imu"), (3, "gps")], 1)]
        report = analyze(rows, observations)
        self.assertEqual({r["runId"]: r["events"][0]["processCpuPercent"] for r in report["runs"]},
                         {"r": 15, "zero": None, "missing": None})
        self.assertEqual([g["p95Ms"] for g in report["latencies"]], [None, 0, 3])

    def test_pair_only_same_recording_in_session(self):
        def replay(run, mode, session="s", inputs="i", unit="mAh", scope="device"):
            return metric(run=run, mode=mode, source="replay", session=session, inputSetId=inputs,
                          energyUnit=unit, energyMethod="measured", energyScope=scope, energyValue=0)
        report = analyze([replay("a", "rust"), replay("b", "typescript", unit="mWh"),
                          replay("c", "typescript", scope="app"), replay("d", "rust", inputs="j"),
                          replay("a", "rust", session="other"), metric(mode="compare")], [])
        pair, = report["replayComparisons"]
        self.assertEqual([r["runId"] for r in pair["rust"]], ["a"])
        self.assertEqual([r["runId"] for r in pair["typescript"]], ["b", "c"])
        self.assertTrue(pair["countsMatch"])
        self.assertEqual(len(report["energy"]), 4)

    def test_split_only_saturated_stream_on_half_open_boundaries(self):
        def graphql(query, args):
            if args["name"] == "ride_observation":
                return {"rows": [output(1)]}
            lo, hi = (datetime.fromisoformat(args[key]) for key in ("from", "to"))
            if hi-lo > timedelta(milliseconds=1):
                return {"rows": [metric()] * LIMIT}
            return {"rows": [metric(lo.microsecond // 1000 + 1)]}
        rows, outputs, errors = history(graphql, "s", EPOCH, EPOCH + timedelta(milliseconds=3))
        self.assertEqual([r["properties"]["sequence"] for r in rows], [1, 2, 3])
        self.assertEqual(outputs, [output(1)])
        self.assertEqual(errors, [])

    def test_partial_errors_and_saturated_millisecond(self):
        def graphql(query, args):
            if args["name"] == "ride_observation":
                raise ValueError("GraphQL partial error")
            return {"rows": [metric()] * LIMIT}
        result = investigate(graphql, "s", EPOCH, EPOCH + timedelta(milliseconds=1), False)
        self.assertFalse(result["retrievalComplete"])
        self.assertFalse(result["runs"][0]["complete"])
        self.assertEqual(len(result["errors"]), 2)
