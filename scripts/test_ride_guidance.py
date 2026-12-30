import unittest
from datetime import datetime, timedelta

from ride_guidance import EPOCH, LIMIT, analyze, history, investigate


def metric(seq=1, run="r", session="s", **extra):
    p = dict(version=1, kind="summary", runId=run, rideId=1, sequence=seq, windowIndex=1,
             source="live", mode="rust", final=True, durationMs=100, processCpuMs=15,
             queries=1, events=5, notices=0)
    return dict(sessionId=session, timestamp=1, properties={**p, **extra})


def output(seq, **extra):
    p = dict(kind="display", sequence=seq, rideId=1)
    return dict(sessionId="s", timestamp=2, properties={**p, **extra})


class GuidanceTests(unittest.TestCase):
    def test_recovery_skips_retries_and_never_converts_missing_windows_to_zero(self):
        def report(*rows):
            return analyze(rows, [], whole=True)["runs"][0]["recovery"]

        fields = {engine + "Recovery" + field: 0 for engine in ("gps", "guidance", "imu")
                  for field in ("Successes", "Failures", "TotalMs")}
        first = metric(final=False, **{**fields, "imuRecoverySuccesses": 1, "imuRecoveryTotalMs": 2.5})
        last = metric(2, windowIndex=2, **{**fields, "imuRecoveryFailures": 1, "imuRecoveryTotalMs": 5.5})
        totals = report(last, first, first)
        self.assertEqual(totals["imu"], dict(attempts=2, successes=1, failures=1, totalMs=8, meanMs=4))
        self.assertIsNone(totals["gps"]["meanMs"])
        self.assertEqual(totals["guidance"]["attempts"], 0)
        self.assertIsNone(report(metric()))
        for rows in [(first,), (last,), (first, metric()), (first, metric(2, windowIndex=2)),
                     (first, last, metric(2, windowIndex=2, **fields))]:
            self.assertEqual(report(*rows), dict(status="incomplete"))

    def test_imu_uses_station_mode_and_skips_ambiguous_runs(self):
        imu = dict(mode="compare", imuTrials=4, imuEstimates=2, imuDecisions=1,
                   imuTotalMs=3, imuP95Ms=1, imuDecisionP95Ms=3, imuMatches=6,
                   imuMismatches=0, imuBridgeErrors=0, imuMismatchField=None)
        first = metric(final=False, **imu)
        last = metric(2, windowIndex=2, **imu)
        def summary(*rows):
            return analyze(rows, [output(1)], whole=True)["runs"][0]["imu"]
        self.assertIsNone(summary(metric()))
        self.assertEqual(summary(last, first, dict(first, id="retry")), dict(
            status="matched", mode="compare", trials=8, estimates=4, decisions=2,
            totalMs=6, meanMs=0.5, matches=12, mismatches=0, bridgeErrors=0, mismatchField=None))
        for rows in [[first], [last], [metric(final=False), last],
                     [first, metric(final=False)], [first, last, metric(2, windowIndex=2)]]:
            self.assertEqual(summary(*rows), dict(status="incomplete"))
        for status, changes in [
            ("single", dict(mode="typescript", imuMatches=0)),
            ("partial", dict(imuMatches=5)),
            ("failed", dict(imuMatches=5, imuMismatches=1, imuMismatchField="timeMs")),
            ("failed", dict(imuMatches=0, imuBridgeErrors=1)),
            ("no_samples", dict(imuMatches=0, imuTrials=0, imuEstimates=0, imuDecisions=0,
                                imuTotalMs=0, imuP95Ms=None, imuDecisionP95Ms=None)),
        ]:
            self.assertEqual(summary(metric(**{**imu, **changes}))["status"], status)

    def test_imu_switches_separate_measurements_and_failures_from_station_counts(self):
        imu = dict(imuTrials=2, imuEstimates=1, imuDecisions=1,
                   imuTotalMs=3, imuP95Ms=1, imuDecisionP95Ms=2, imuMatches=3,
                   imuMismatches=0, imuBridgeErrors=0, imuMismatchField=None)
        last = metric(3, mode="typescript", windowIndex=2, **dict(imu, imuMatches=0, imuTotalMs=6))
        for reason in ("manual", "mismatch", "bridge_error"):
            first = metric(final=False, mode="compare", **dict(
                imu, imuMismatches=int(reason == "mismatch"), imuBridgeErrors=int(reason == "bridge_error"),
                imuMismatchField="decision" if reason == "mismatch" else None))
            change = metric(2, kind="switch", fromMode="compare", toMode="typescript", reason=reason,
                            op=None if reason == "manual" else "imu")
            run = analyze([last, first, change], [output(1)], whole=True)["runs"][0]
            self.assertEqual(run["imu"]["status"], "switched" if reason == "manual" else "failed")
            self.assertEqual(run["imu"]["byMode"]["typescript"]["meanMs"], 2)
            self.assertEqual(run["imu"]["byMode"]["compare"]["meanMs"], 1)
            self.assertEqual(run["comparison"]["mismatches"], 0)
            self.assertEqual(run["comparison"]["bridgeErrors"], 0)

    def test_compare_sums_windows_including_queries_once(self):
        first = metric(mode="compare", events=6, queries=4, final=False, rideId=1)
        last = metric(2, windowIndex=2, mode="compare", events=3, rideId=1)
        rows = [last, first, dict(first, recordedAt="later"), metric(run="solo"),
                metric(run="replay", source="replay", inputSetId="a")]
        report = analyze(rows, [output(1, rideId=1)], whole=True)
        runs = {r["runId"]: r["comparison"] for r in report["runs"]}
        self.assertEqual(runs["r"], dict(matches=9, mismatches=0, bridgeErrors=0,
                                         matchRatePercent=100, status="passed"))
        self.assertIsNone(runs["solo"])
        self.assertIsNone(runs["replay"])

    def test_compare_timings_weight_matched_inputs_and_preserve_window_percentiles(self):
        first = metric(mode="compare", events=3, final=False, rustTotalMs=6, rustP95Ms=4,
                       typescriptTotalMs=3, typescriptP95Ms=2)
        last = metric(2, windowIndex=2, mode="compare", events=1, rustTotalMs=1, rustP95Ms=1,
                      typescriptTotalMs=0, typescriptP95Ms=0)
        run, = analyze([last, first, dict(first, id="retry")], [output(1)])["runs"]
        self.assertEqual(run["comparisonTimings"], dict(
            events=4, rustTotalMs=7, typescriptTotalMs=3, rustMeanMs=1.75, typescriptMeanMs=0.75))
        self.assertEqual([r["properties"]["rustP95Ms"] for r in run["events"]], [4, 1])
        legacy = metric(mode="compare", final=False)
        for rows in [[legacy, last], [first], [last], [first, last, legacy]]:
            run, = analyze(rows, [output(1)], whole=True)["runs"]
            self.assertIsNone(run["comparisonTimings"])
        run, = analyze([first, last], [output(1), output(3)], whole=True)["runs"]
        self.assertIsNone(run["comparisonTimings"])
        empty = metric(mode="compare", events=0, queries=0, rustTotalMs=0, rustP95Ms=None,
                       typescriptTotalMs=0, typescriptP95Ms=None)
        run, = analyze([empty], [output(1)])["runs"]
        self.assertEqual(run["comparisonTimings"], dict(
            events=0, rustTotalMs=0, typescriptTotalMs=0, rustMeanMs=None, typescriptMeanMs=None))

    def test_compare_rollback_and_manual_change(self):
        first = metric(mode="compare", events=3, final=False, rustTotalMs=6, rustP95Ms=4,
                       typescriptTotalMs=3, typescriptP95Ms=2)
        last = metric(3, windowIndex=2, mode="typescript", events=20)
        for reason, errors, mismatches, rate, status in [
                ("mismatch", 0, 1, 75, "failed"),
                ("bridge_error", 1, 0, 100, "failed"),
                ("manual", 0, 0, 100, "partial")]:
            switch = dict(sessionId="s", timestamp=1, properties=dict(
                version=1, kind="switch", runId="r", rideId=1, windowIndex=1, sequence=2,
                fromMode="compare", toMode="typescript", reason=reason,
                op=None if reason == "manual" else "fix"))
            run, = analyze([last, switch, first, dict(switch, id="retry")], [output(1)])["runs"]
            self.assertEqual(run["comparisonTimings"], dict(
                events=3, rustTotalMs=6, typescriptTotalMs=3, rustMeanMs=2, typescriptMeanMs=1))
            self.assertEqual(run["comparison"], dict(matches=3, mismatches=mismatches,
                             bridgeErrors=errors, matchRatePercent=rate, status=status))

    def test_no_comparisons_and_incomplete_evidence_never_pass(self):
        empty = metric(mode="compare", events=0, queries=0)
        comparison = analyze([empty], [output(1)])["runs"][0]["comparison"]
        self.assertEqual(comparison["status"], "no_comparisons")
        self.assertIsNone(comparison["matchRatePercent"])
        row = metric(mode="compare")
        start = metric(mode="compare", final=False)
        for rows, obs in [
                ([start], [output(1)]),
                ([metric(2, mode="compare")], [output(1)]),
                ([start, metric(3, windowIndex=2, mode="compare")], [output(1)]),
                ([start, metric(2, windowIndex=3, mode="compare")], [output(1)]),
                ([start, metric(2, windowIndex=2, mode="typescript")], [output(1)]),
                ([row, metric(2, windowIndex=2, mode="compare")], [output(1)]),
                ([row, metric(0)], [output(1)]),
                ([row, metric(2), metric(2, events=2)], [output(1)]),
                ([row], []), ([row], [output(1, rideId=2)]), ([row], [output(1, rideId=None)]),
                ([row], [output(2)]), ([row], [output(1), output(3)]),
                ([row], [output(1), output(1, stationId=2)])]:
            with self.subTest(metrics=rows, observations=obs):
                report = analyze(rows, obs, whole=True)
                comparison = report["runs"][0]["comparison"]
                self.assertEqual(comparison["status"], "incomplete")
                self.assertIsNone(comparison["matchRatePercent"])

    def test_comparison_is_incomplete_after_partial_retrieval(self):
        def graphql(query, args):
            if args["name"] == "ride_guidance":
                return {"rows": [metric(mode="compare")]}
            raise ValueError("partial error")
        report = investigate(graphql, "s", EPOCH, EPOCH, True)
        self.assertEqual(report["runs"][0]["comparison"]["status"], "incomplete")
        self.assertIsNone(report["runs"][0]["comparison"]["matchRatePercent"])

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
        self.assertIsNone(run["comparison"])
        self.assertEqual(len(report["conflicts"]), 2)
        self.assertIsNone(report["observations"][0]["mode"])

    def test_conflicted_comparisons_preserve_scope_but_not_counts(self):
        first = metric(mode="compare")
        rows = [first, dict(first, id="retry"), metric(mode="compare", events=2),
                metric(session="other"), metric(session="other", events=2),
                metric(run="replay", source="replay", inputSetId="a"),
                metric(run="replay", source="replay", inputSetId="a", events=2)]
        report = analyze(rows, [output(1)], whole=True)
        runs = {(r["sessionId"], r["runId"]): r for r in report["runs"]}
        run = runs["s", "r"]
        self.assertEqual(run["events"], [])
        self.assertEqual(run["disputedSequences"], [1])
        self.assertFalse(run["complete"])
        self.assertEqual(run["comparison"], dict(matches=0, mismatches=0, bridgeErrors=0,
                                                matchRatePercent=None, status="incomplete"))
        self.assertEqual(report["retries"]["metrics"], 1)
        self.assertIsNone(runs["other", "r"]["comparison"])
        self.assertIsNone(runs["s", "replay"]["comparison"])

    def test_compare_evidence_in_any_conflicting_variant(self):
        def switch(mode, reason):
            return dict(sessionId="s", timestamp=1, properties=dict(
                version=1, kind="switch", runId="r", rideId=1, windowIndex=1, sequence=2,
                fromMode=mode, toMode="typescript", reason=reason, op="fix"))

        for pair in [
                [metric(2), metric(2, mode="compare")],
                [switch("rust", "bridge_error"), switch("compare", "mismatch")]]:
            for variants in (pair, pair[::-1]):
                with self.subTest(variants=variants):
                    rows = variants + [metric(1, final=False)]
                    run, = analyze(rows, [output(1)])["runs"]
                    self.assertEqual(run["comparison"], dict(matches=0, mismatches=0,
                                     bridgeErrors=0, matchRatePercent=None, status="incomplete"))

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
