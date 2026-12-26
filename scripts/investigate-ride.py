"""THQ ride evidence lookup and targeted label cancellation for a repository-aware assistant."""
import argparse
from datetime import datetime, timedelta, timezone
import json
import os
import sys
from urllib.error import URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def graphql(query, variables, *, edit=False):
    url = os.environ["THQ_GRAPHQL_URL"]
    address = urlsplit(url)
    if address.scheme != "https" and not (
        address.scheme == "http" and address.hostname in {"localhost", "127.0.0.1", "::1"}
    ):
        raise ValueError("THQ_GRAPHQL_URL requires HTTPS or local HTTP")
    token = os.environ["THQ_OBSERVER_AUTH_TOKEN"]
    headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}
    if edit:
        headers["X-THQ-Events-Token"] = os.environ["THQ_EVENTS_AUTH_TOKEN"]
    request = Request(url, data=json.dumps(dict(query=query, variables=variables)).encode(),
                      headers=headers)
    proxy = ProxyHandler({}) if address.scheme == "http" else ProxyHandler()
    with build_opener(proxy, NoRedirect).open(request, timeout=20) as response:
        result = json.load(response)
    if result.get("errors"):
        raise ValueError("; ".join(error["message"] for error in result["errors"]))
    return result["data"]


def instant(value):
    dt = datetime.fromisoformat(value.replace("Z", "+00:00"))
    if dt.tzinfo is None:
        raise ValueError("timestamps require a timezone")
    return dt


def timeline_ms(row):
    if row["stream"] == "imuArrivalDecisions":
        return instant(row["timestamp"]).timestamp() * 1000
    return row["timestamp"]


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--from", dest="start", type=instant)
    cli.add_argument("--to", dest="end", type=instant)
    modes = cli.add_subparsers(dest="mode", required=True)
    sessions = modes.add_parser("sessions")
    sessions.add_argument("--device")
    sessions.add_argument("--line-id", type=int)
    sessions.add_argument("--app-version")
    evidence = modes.add_parser("evidence")
    evidence.add_argument("session_id")
    evidence.add_argument("--stop-comparison", action="store_true")
    evidence.add_argument("--imu-arrivals", action="store_true")
    guidance = modes.add_parser("guidance")
    guidance.add_argument("session_id")
    guidance.add_argument("--whole-session", action="store_true")
    labels = modes.add_parser("labels")
    labels.add_argument("session_id")
    cancel = modes.add_parser("cancel-label")
    cancel.add_argument("session_id")
    cancel.add_argument("label_id")
    args = cli.parse_args()
    if args.mode == "labels":
        result = graphql("""query($s:String!) { rideLabels(sessionId:$s,includeDisabled:true) {
            labelId visitId stationId stationName kind timestamp cancelled excluded visitRevision } }""", {"s":args.session_id})
        return result
    if args.mode == "cancel-label":
        if not args.label_id.startswith("label/"):
            cli.error("select an exact label ID from labels")
        result = graphql("""mutation($s:String!,$target:String!) { editRideLabel(sessionId:$s,target:$target,
            disabled:true,expectedRevision:0) }""", {"s":args.session_id,"target":args.label_id}, edit=True)
        return result
    end = args.end or datetime.now(timezone.utc)
    start = args.start or end - timedelta(minutes=15)
    if not timedelta(0) < end - start <= timedelta(hours=24):
        cli.error("choose a positive window up to 24 hours")
    if args.mode == "guidance":
        from ride_guidance import investigate
        if args.whole_session and (args.start or args.end):
            cli.error("--whole-session cannot be combined with --from or --to")
        return investigate(graphql, args.session_id, start, end, args.whole_session)
    window = {"from": start.isoformat(), "to": end.isoformat()}
    if args.mode == "sessions":
        filters = dict(device=args.device, lineId=args.line_id, appVersion=args.app_version)
        filters = {key: value for key, value in filters.items() if value is not None}
        query = """query($f: LocationFreezeFilter!) {
          locationFreezeSessions(filter: $f, limit: 51) {
            sessionId startedAt endedAt device lineIds platform channel appVersion locationCount freezeCount
          }
        }"""
        rows = graphql(query, {"f": {**window, **filters}})["locationFreezeSessions"]
        return dict(window=window, sessions=rows[:50], truncated=len(rows) > 50)

    params = "sessionId: $id, from: $from, to: $to, limit: 121"
    query = """query($id: String!, $from: DateTime!, $to: DateTime!) {
      locations(PARAMS) { id timestamp state lineId stationId fromStationId toStationId
                            coords { latitude longitude accuracy speed locationTimestampMs } }
      logEvents(PARAMS) { id timestamp type level message }
      interactionEvents(PARAMS) { id timestamp eventName properties }
    """
    if args.imu_arrivals:
        query += """imuArrivalDecisions(PARAMS) {
          sessionId eventId stopId timestamp: occurredAt recordedAt platform channel appVersion outcome holdReason
          fixSpeedMps fixAgeMs fixAccuracyMeters originStationId targetStationId
          etaSeconds elapsedSeconds
          evidence { sensorMs phase magneticGuidance barometer {status sampleSensorMs pressureHpa rangeHpa} observation {
            baseline magnetic guardedRestart stopProbability magneticObserved magneticSd vetoEvidence guardedMagneticVeto
          } }
        }"""
    query = (query + "}").replace("PARAMS", params)
    streams = graphql(query, {"id": args.session_id, **window})
    timeline = sorted((dict(stream=name, **row) for name, rows in streams.items()
                       for row in rows[:120]), key=timeline_ms)
    result = dict(window=window, sessionId=args.session_id, timeline=timeline,
                  truncatedStreams=[name for name, rows in streams.items() if len(rows) > 120])
    if args.stop_comparison:
        query = """query($ids: [String!]) { stopComparisonSummary(sessionIds: $ids) {
          totalSegments disagreementSegments magneticMissingSegments magneticFallbackSegments
          labeledSegments detectedWithMagnetic detectedWithoutMagnetic
        } }"""
        result["wholeSessionStopComparison"] = graphql(
            query, {"ids": [args.session_id]})["stopComparisonSummary"]
    return result


if __name__ == "__main__":
    try:
        print(json.dumps(main(), ensure_ascii=False))
    except (KeyError, ValueError, URLError, TimeoutError) as error:
        sys.exit(f"THQ lookup failed: {error}")
