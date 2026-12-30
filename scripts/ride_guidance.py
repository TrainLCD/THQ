"""Read-only analysis of the two independent interaction streams."""
from collections import defaultdict
from datetime import datetime, timedelta, timezone
from urllib.error import URLError

EPOCH = datetime(1970, 1, 1, tzinfo=timezone.utc)
LIMIT = 2000
QUERY = """
query Guidance($session: String!, $name: String!, $from: DateTime!, $to: DateTime!) {
  rows: interactionEvents(sessionId: $session, eventName: $name,
                          from: $from, to: $to, limit: 2000) {
    id sessionId device appVersion platform channel timestamp recordedAt eventName properties
  }
}
"""


def history(graphql, session, start, end):
    errors = []

    def read(name, lo, hi):
        window = {"from": lo.isoformat(), "to": hi.isoformat()}
        params = dict(window, session=session, name=name)
        try:
            rows = graphql(QUERY, params)["rows"]
            if not isinstance(rows, list):
                raise ValueError("missing history")
        except (ValueError, KeyError, TypeError, URLError, TimeoutError) as error:
            errors.append(dict(params, error=str(error)))
            return []
        if len(rows) < LIMIT:
            return rows
        width = (hi - lo) // timedelta(milliseconds=1)
        if width <= 1:
            errors.append(dict(params, error="saturated millisecond"))
            return rows
        mid = lo + timedelta(milliseconds=width // 2)
        return read(name, lo, mid) + read(name, mid, hi)

    metrics = read("ride_guidance", start, end)
    observations = read("ride_observation", start, end)
    return metrics, observations, errors


def unique(rows, performance, conflicts, unkeyed, disputed):
    records = {}
    retries = 0
    for row in rows:
        p = row.get("properties") or {}
        session, seq = row.get("sessionId"), p.get("sequence")
        run = p.get("runId") if performance else None
        if (not session or type(seq) is not int or seq < 1 or
                (performance and (not isinstance(run, str) or not run or p.get("version") != 1))):
            unkeyed.append(row)
            continue
        key = (session, run, seq)
        variants = records.setdefault(key, [])
        sent = {k: v for k, v in row.items() if k not in ("id", "recordedAt")}
        # JSON booleans compare equal to 0/1 in Python.
        if any(same_payload(sent, other) for other, _ in variants):
            retries += 1
        else:
            variants.append((sent, row))
    result = []
    for key, variants in records.items():
        if len(variants) == 1:
            result.append(variants[0][1].copy())
        else:
            conflicts.append([row for _, row in variants])
            session, run, sequence = key
            disputed[(session, run) if performance else session].append(sequence)
    return result, retries


def same_payload(a, b):
    if isinstance(a, dict):
        return isinstance(b, dict) and a.keys() == b.keys() and all(
            same_payload(v, b[k]) for k, v in a.items())
    return isinstance(a, bool) == isinstance(b, bool) and a == b


def received_sequences(rows, disputed):
    # An ambiguous sequence was received. It is not a hole in transmission.
    return sorted([row["properties"]["sequence"] for row in rows] + disputed)


def gaps(seq):
    return [[a + 1, b - 1] for a, b in zip(seq, seq[1:]) if b > a + 1]


def latency_groups(timings, windows):
    for (session, run, window, kind, trigger), values in timings.items():
        summary = windows[session, run, window][0]["properties"]
        samples = sorted(v for v in values if v is not None)
        # Raw output latencies only. Per-window processing p95s cannot be combined.
        yield dict(sessionId=session, runId=run, windowIndex=window, kind=kind,
                   trigger=trigger, mode=summary["mode"], samplesMs=values,
                   p95Ms=samples[(95 * len(samples) - 1) // 100] if samples else None)


def comparisons(replays):
    for (session, inputs), modes in replays.items():
        if not modes["typescript"] or not modes["rust"]:
            continue
        counts = {(row["events"], row["queries"], row["notices"])
                  for executions in modes.values() for row in executions}
        yield dict(sessionId=session, inputSetId=inputs, countsMatch=len(counts) == 1, **modes)


def valid_windows(events):
    # A route revision closes a window without changing mode. A mode change
    # adds one switch between the old summary and the next window.
    modes = ("compare", "rust", "typescript")
    window, mode = 0, None
    previous = None
    for index, p in enumerate(events):
        if p.get("kind") == "summary":
            window += 1
            if (p.get("source") != "live" or p.get("windowIndex") != window or
                    p.get("mode") not in modes or
                    (mode is not None and mode != p["mode"]) or
                    p.get("final") is not (index == len(events) - 1) or
                    type(p.get("events")) is not int or p["events"] < 0):
                return False
            mode = p["mode"]
        elif (p.get("kind") == "switch" and previous == "summary" and
              p.get("windowIndex") == window and p.get("fromMode") == mode and
              p.get("toMode") in modes and p["toMode"] != mode and
              p.get("reason") in ("manual", "bridge_error", "mismatch")):
            mode = p["toMode"]
        else:
            return False
        previous = p["kind"]
    return previous == "summary"


def is_compare_event(p):
    if p.get("kind") == "summary":
        return p.get("source") == "live" and p.get("mode") == "compare"
    return p.get("kind") == "switch" and p.get("fromMode") == "compare"


def live_comparison(run, observations_complete, disputed_comparison):
    events = [row["properties"] for row in run["events"]]
    compare_events = [p for p in events if is_compare_event(p)]
    if not compare_events and not disputed_comparison:
        return None
    changes = [p for p in compare_events if p["kind"] == "switch" and p.get("op") != "imu"]
    # The input that caused rollback is timed once in the new TS window.
    matches = sum(p["events"] for p in compare_events
                  if p["kind"] == "summary" and type(p.get("events")) is int and p["events"] >= 0)
    mismatches = sum(p.get("reason") == "mismatch" for p in changes)
    bridge_errors = sum(p.get("reason") == "bridge_error" for p in changes)
    compared = matches + mismatches
    complete = run["complete"] and observations_complete and valid_windows(events)
    if not complete:
        status = "incomplete"
    elif mismatches or bridge_errors:
        status = "failed"
    elif not compared:
        status = "no_comparisons"
    elif any(p.get("kind") == "summary" and p["mode"] != "compare" and p["events"] for p in events):
        status = "partial"
    else:
        status = "passed"
    return dict(matches=matches, mismatches=mismatches, bridgeErrors=bridge_errors,
                matchRatePercent=100 * matches / compared if complete and compared else None,
                status=status)


def comparison_timings(run):
    comparison = run["comparison"]
    if not comparison or comparison["status"] == "incomplete":
        return None
    windows = [row["properties"] for row in run["events"]
               if row["properties"]["kind"] == "summary" and is_compare_event(row["properties"])]
    # Do not dilute timed inputs with untimed legacy windows, or infer a
    # combined percentile from per-window percentiles.
    if not windows or any(p.get(key) is None for p in windows
                          for key in ("rustTotalMs", "typescriptTotalMs")):
        return None
    events = comparison["matches"]
    rust = sum(p["rustTotalMs"] for p in windows)
    typescript = sum(p["typescriptTotalMs"] for p in windows)
    return dict(events=events, rustTotalMs=rust, typescriptTotalMs=typescript,
                rustMeanMs=rust / events if events else None,
                typescriptMeanMs=typescript / events if events else None)


def imu_summary(run, observed, disputed):
    events = [row["properties"] for row in run["events"]]
    windows = [p for p in events if p.get("kind") == "summary"]
    measured = [p for p in windows if "imuTrials" in p]
    if not measured and not disputed:
        return None
    if (not run["complete"] or not observed or not valid_windows(events)
            or len(measured) != len(windows)):
        return dict(status="incomplete")
    by_mode = {mode: imu_totals(mode, [p for p in measured if p["mode"] == mode])
               for mode in dict.fromkeys(p["mode"] for p in measured)}
    if len(by_mode) == 1:
        return next(iter(by_mode.values()))
    failed = any(summary["status"] == "failed" for summary in by_mode.values())
    return dict(status="failed" if failed else "switched", byMode=by_mode)


def imu_totals(mode, measured):
    trials = sum(p["imuTrials"] for p in measured)
    estimates = sum(p["imuEstimates"] for p in measured)
    decisions = sum(p["imuDecisions"] for p in measured)
    samples = trials + estimates
    total = sum(p["imuTotalMs"] for p in measured)
    matches = sum(p["imuMatches"] for p in measured)
    mismatches = sum(p["imuMismatches"] for p in measured)
    errors = sum(p["imuBridgeErrors"] for p in measured)
    if mismatches or errors:
        status = "failed"
    elif not samples:
        status = "no_samples"
    elif mode != "compare":
        status = "single"
    elif matches < samples or not decisions or not estimates:
        status = "partial"
    else:
        status = "matched"
    # matched only describes observed inputs. It cannot prove a complete
    # departure/stop sequence or substitute for a pair of single-engine runs.
    return dict(mode=mode, status=status, trials=trials, estimates=estimates, decisions=decisions,
                totalMs=total, meanMs=total / samples if samples else None, matches=matches,
                mismatches=mismatches, bridgeErrors=errors,
                mismatchField=next((p["imuMismatchField"] for p in measured if p["imuMismatchField"]), None))


def recovery_totals(run, disputed):
    events = [row["properties"] for row in run["events"]]
    windows = [p for p in events if p.get("kind") == "summary" and p.get("source") == "live"]
    if not disputed and not any("gpsRecoverySuccesses" in p for p in windows):
        return None
    # Agreement of observations is independent of bridge recovery. Only
    # combine complete live summaries after deduplication and sequence checks.
    if not run["complete"] or not valid_windows(events):
        return dict(status="incomplete")
    totals = {}
    for engine in ("gps", "guidance", "imu"):
        keys = [engine + "Recovery" + suffix for suffix in ("Successes", "Failures", "TotalMs")]
        if any(key not in p for p in windows for key in keys):
            return dict(status="incomplete")
        successes, failures, total = (sum(p[key] for p in windows) for key in keys)
        attempts = successes + failures
        totals[engine] = dict(attempts=attempts, successes=successes, failures=failures,
                              totalMs=total, meanMs=total / attempts if attempts else None)
    return dict(status="complete", **totals)


def analyze(metrics, observations, whole=False, retrieval_complete=True):
    conflicts, unkeyed = [], []
    disputed_metrics, disputed_observations = defaultdict(list), defaultdict(list)
    metrics, metric_retries = unique(metrics, True, conflicts, unkeyed, disputed_metrics)
    # Conflicting metrics identify comparison runs but never contribute counts.
    disputed_comparisons = {
        (row["sessionId"], row["properties"]["runId"])
        for variants in conflicts for row in variants if is_compare_event(row["properties"])
    }
    disputed_recovery = {
        (row["sessionId"], row["properties"]["runId"])
        for variants in conflicts for row in variants if "gpsRecoverySuccesses" in row["properties"]
    }
    disputed_imu = {
        (row["sessionId"], row["properties"]["runId"])
        for variants in conflicts for row in variants if "imuTrials" in row["properties"]
    }
    observations, observation_retries = unique(
        observations, False, conflicts, unkeyed, disputed_observations)
    grouped = defaultdict(list)
    by_session = defaultdict(list)
    for row in metrics:
        grouped[row["sessionId"], row["properties"]["runId"]].append(row)
    for row in observations:
        by_session[row["sessionId"]].append(row)

    runs, windows = [], defaultdict(list)
    replays = defaultdict(lambda: {"rust": [], "typescript": []})
    energy = defaultdict(list)
    for session, run in sorted(grouped.keys() | disputed_metrics.keys()):
        rows = grouped[session, run]
        rows.sort(key=lambda r: r["properties"]["sequence"])
        disputed = disputed_metrics[session, run]
        received = received_sequences(rows, disputed)
        missing = gaps(received)
        start = received[0] == 1
        last = rows[-1]["properties"] if rows else {}
        final = (last.get("sequence") == received[-1] and
                 last.get("kind") == "summary" and last.get("final") is True)
        runs.append(dict(sessionId=session, runId=run, events=rows, internalGaps=missing,
                         start="seen" if start else ("missing" if whole else "outsideOrMissing"),
                         end="final" if final else ("unconfirmed" if whole else "outsideOrMissing"),
                         disputedSequences=sorted(disputed),
                         complete=retrieval_complete and start and final and not missing and not disputed))
        for row in rows:
            p = row["properties"]
            if p.get("kind") != "summary":
                continue
            cpu, duration = p.get("processCpuMs"), p.get("durationMs")
            row["processCpuPercent"] = 100 * cpu / duration if duration and cpu is not None else None
            if p.get("energyValue") is not None:
                group = (session, p.get("energyUnit"), p.get("energyScope"), p.get("energyMethod"))
                energy[group].append(dict(runId=run, windowIndex=p["windowIndex"], mode=p["mode"],
                                          source=p["source"],
                                          value=p["energyValue"], durationMs=duration))
            if p.get("source") == "live":
                windows[session, run, p.get("windowIndex")].append(row)
            elif (p.get("source") == "replay" and p.get("inputSetId") and
                  p.get("mode") in ("typescript", "rust") and start and final and not disputed and len(rows) == 1):
                key = session, p["inputSetId"]
                fields = ("runId", "events", "queries", "notices", "durationMs",
                          "totalMs", "p95Ms", "processCpuMs", "jsCpuMs")
                replays[key][p["mode"]].append(dict(
                    {k: p.get(k) for k in fields}, processCpuPercent=row["processCpuPercent"]))

    timings = defaultdict(list)
    observations.sort(key=lambda r: (r["timestamp"], r["properties"]["sequence"]))
    for row in observations:
        p = row["properties"]
        if p.get("kind") not in ("display", "notification", "speech"):
            continue
        key = row["sessionId"], p.get("runId"), p.get("windowIndex")
        candidates = windows.get(key, []) if isinstance(key[1], str) and type(key[2]) is int else []
        summary = candidates[0]["properties"] if len(candidates) == 1 else {}
        row["mode"] = summary.get("mode")
        if row["mode"]:
            timings[(*key, p["kind"], p.get("trigger"))].append(p.get("latencyMs"))

    observation_gaps = []
    incomplete = {r.get("sessionId") for r in unkeyed}
    observed_rides = {(r["sessionId"], r["properties"]["rideId"]) for r in observations
                      if type(r["properties"].get("rideId")) is int}
    for session in sorted(by_session.keys() | disputed_observations.keys()):
        received = received_sequences(by_session[session], disputed_observations[session])
        missing = gaps(received)
        observation_gaps.append(dict(sessionId=session, internalGaps=missing))
        if missing or disputed_observations[session] or (whole and received[0] != 1):
            incomplete.add(session)

    for run in runs:
        session = run["sessionId"]
        observed = None not in incomplete and session not in incomplete and all(
            (session, row["properties"].get("rideId")) in observed_rides for row in run["events"])
        disputed = (session, run["runId"]) in disputed_comparisons
        run["comparison"] = live_comparison(run, observed, disputed)
        run["comparisonTimings"] = comparison_timings(run)
        run["recovery"] = recovery_totals(run, (session, run["runId"]) in disputed_recovery)
        run["imu"] = imu_summary(run, observed, (session, run["runId"]) in disputed_imu)

    return dict(runs=runs, observations=observations, observationGaps=observation_gaps,
                latencies=list(latency_groups(timings, windows)),
                energy=[dict(sessionId=s, unit=u, scope=c, method=m, measurements=values)
                        for (s, u, c, m), values in energy.items()],
                replayComparisons=list(comparisons(replays)),
                retries=dict(metrics=metric_retries, observations=observation_retries),
                conflicts=conflicts, unkeyed=unkeyed)


def investigate(graphql, session, start, end, whole):
    if whole:
        start, end = EPOCH, datetime(9999, 12, 31, tzinfo=timezone.utc)
    # The server converts both bounds to integer milliseconds.
    start, end = (dt.replace(microsecond=dt.microsecond // 1000 * 1000) for dt in (start, end))
    if start >= end:
        raise ValueError("choose a window of at least one millisecond")
    metrics, observations, errors = history(graphql, session, start, end)
    result = analyze(metrics, observations, whole and not errors, retrieval_complete=not errors)
    return dict(result, sessionId=session, wholeSession=whole, retrievalComplete=not errors,
                errors=errors, window={"from": start.isoformat(), "to": end.isoformat()})
