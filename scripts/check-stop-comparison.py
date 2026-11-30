"""Check the deployed GraphQL/DB path using a synthetic ride in a test database."""
import json
import os
import uuid
from urllib.request import Request, urlopen


def graphql(token, query, variables):
    request = Request(
        os.environ["THQ_GRAPHQL_URL"],
        data=json.dumps({"query": query, "variables": variables}).encode(),
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
    )
    with urlopen(request, timeout=10) as response:
        return json.load(response)


write = os.environ["THQ_TELEMETRY_AUTH_TOKEN"]
read = os.environ["THQ_OBSERVER_AUTH_TOKEN"]
ride = f"smoke-{uuid.uuid4()}"
mutation = "mutation($i: StopComparisonInput!) { sendStopComparison(input: $i) }"
summary = """query($ids: [String!]) {
  stopComparisonSummary(sessionIds: $ids) {
    rides totalSegments disagreementSegments magneticMissingSegments magneticFallbackSegments
    labeledSegments resolvedFalseStops introducedFalseStops targetArrivals
    detectedWithMagnetic detectedWithoutMagnetic
  }
}"""
base = dict(sessionId=ride, fromStationId=1, toStationId=2, appVersion="smoke(1)",
            platform="ios", osVersion="test", magneticMissing=False, magneticFallback=False)
# Include both edges of the arrival window, several candidates, empty lists,
# an arrival-only label, and a disagreement without any ground truth.
cases = [
    dict(withMagnetic=[35000], withoutMagnetic=[15000, 25000], departureMs=10000, arrivalMs=30000),
    dict(withMagnetic=[24999], withoutMagnetic=[], departureMs=10000, arrivalMs=30000),
    dict(withMagnetic=[], withoutMagnetic=[], magneticMissing=True, magneticFallback=True),
    dict(withMagnetic=[30000, 25000], withoutMagnetic=[25000, 30000], arrivalMs=30000),
    dict(withMagnetic=[], withoutMagnetic=[15000]),
]
for index, case in enumerate(cases):
    variables = {"i": {**base, "segmentIndex": index, **case}}
    if index == 0:
        assert "errors" in graphql(read, mutation, variables)
    for _ in range(2):
        result = graphql(write, mutation, variables)
        assert result == {"data": {"sendStopComparison": True}}, result
assert "errors" in graphql(write, summary, {"ids": [ride]})
expected = dict(rides=1, totalSegments=5, disagreementSegments=3, magneticMissingSegments=1,
                magneticFallbackSegments=1, labeledSegments=2, resolvedFalseStops=1,
                introducedFalseStops=1, targetArrivals=3, detectedWithMagnetic=2,
                detectedWithoutMagnetic=2)
result = graphql(read, summary, {"ids": [ride]})
assert result == {"data": {"stopComparisonSummary": expected}}, result
# An explicit empty list selects no rides; a mixed list only selects matches.
empty = graphql(read, summary, {"ids": []})
assert empty == {"data": {"stopComparisonSummary": dict.fromkeys(expected, 0)}}, empty
mixed = graphql(read, summary, {"ids": [ride, ride + "-absent"]})
assert mixed == result, mixed
print("Verified persisted comparison for", ride)
