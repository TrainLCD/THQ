# thq-server

A telemetry server for [TrainLCD](https://github.com/TrainLCD). It provides real-time event streaming via WebSocket and a GraphQL API for data ingestion and aggregated reporting — all backed by optional PostgreSQL persistence.

## Features

- **WebSocket** — Real-time broadcast of location updates, log events, and interaction events
- **GraphQL** — Event ingestion (`sendLogEvent`, `sendInteractionEvent`, `sendLocation` mutations), history queries (`logEvents`, `interactionEvents`, `locations`), frozen-position detection (`locationFreezes`, `locationFreezeSessions`, `locationFreezeSummary`) and aggregated per-line accuracy reports (`POST /graphql`)
- **PostgreSQL persistence** — Optionally stores all events in the database
- **Ring buffer** — Keeps the latest N events in memory (default 1000)
- **Scoped authentication** — Three shared secrets: observer (WebSocket + history queries), events (log + interaction submission), telemetry (log + interaction + location submission)
- **Line topology** — Automatic segment annotation from a CSV topology file
- **Freeze detection** — Finds location log gaps that look like a frozen position and compares them across builds (see [docs/location-freeze-regression.md](./docs/location-freeze-regression.md))

## Requirements

- **Rust 1.91+** (pinned via `rust-toolchain.toml`)
- **PostgreSQL 18** (if persistence is enabled)
- **Docker / Docker Compose** (for containerized deployment)

## Quick start

### Local

```bash
# Basic startup
cargo run -- --host 0.0.0.0 --port 8080

# With a config file
cargo run -- --config config.toml

# With PostgreSQL persistence
cargo run -- --database-url postgres://user:pass@localhost:5432/thq

# With authentication
THQ_OBSERVER_AUTH_TOKEN=obs-secret \
THQ_EVENTS_AUTH_TOKEN=events-secret \
THQ_TELEMETRY_AUTH_TOKEN=telemetry-secret \
cargo run -- --host 0.0.0.0 --port 8080
```

### Cloudflare Workers

See [Workers setup, deployment and rollback](docs/cloudflare-workers.md) for the Rust/Wasm deployment with Durable Objects and D1.

### Docker Compose

```bash
# Set the auth tokens in .env (see .env.example)
cp .env.example .env

# Build & start (includes PostgreSQL)
docker compose up --build
```

Endpoints after startup:

| Endpoint | URL |
|---|---|
| WebSocket | `ws://localhost:8080/ws` |
| GraphQL | `http://localhost:8080/graphql` (POST) |
| Health check | `http://localhost:8080/healthz` |

## Configuration

Values can be set via CLI arguments, environment variables, or a config file (`config.toml`).

```toml
host = "0.0.0.0"
port = 8080
ring_size = 1000
database_url = "postgres://user:pass@localhost:5432/thq"
observer_auth_token = "change-me-observer"
events_auth_token = "change-me-events"
telemetry_auth_token = "change-me-telemetry"
```

| Key | Environment variable | Default | Description |
|---|---|---|---|
| `host` | — | `127.0.0.1` | Bind address |
| `port` | — | `8080` | Listen port |
| `ring_size` | — | `1000` | Ring buffer capacity |
| `database_url` | `DATABASE_URL` | — | PostgreSQL connection URL |
| `observer_auth_token` | `THQ_OBSERVER_AUTH_TOKEN` | — | Token for WebSocket observers |
| `events_auth_token` | `THQ_EVENTS_AUTH_TOKEN` | — | Token allowed to send log and interaction events |
| `telemetry_auth_token` | `THQ_TELEMETRY_AUTH_TOKEN` | — | Token allowed to send log/interaction events **and** location updates |

## Orca telemetry webhook

Set `THQ_ORCA_WEBHOOK_URL` to the Orca automation webhook URL in the server
environment or Docker Compose `.env`. For Workers, run
`npx wrangler secret put THQ_ORCA_WEBHOOK_URL` from `worker/`.
Leave it unset to disable notifications.

Each accepted `sendLogEvent` with level `error` triggers one background HTTP
POST with `Content-Type: application/json` and a body such as
`{"eventId":"fa661487-a3e4-4e53-9be1-a8042a806cb7"}`. The ID matches the
log event in the WebSocket stream and history. Delivery is best effort with a
five-second timeout. Failures are logged and do not retry or fail the mutation.

Set `THQ_ORCA_RIDE_ALERTS=true` in the same server environment or as a Workers
text variable to enable ride alerts at that URL. The default is error-only.
Each additional POST contains a server-generated `eventId` and one `kind`:

| Webhook kind | WebSocket type / history query | Trigger |
|---|---|---|
| absent (legacy error) | `log` / `logEvents` | Any error log |
| `tts_queued` | `log` / `logEvents` | App warn exactly matching `[useTTS] Already playing, queuing text as pending` |
| `tts_stalled` | `log` / `logEvents` | App warn beginning with `[ttsAudioPlayer] playback stalled, aborting:` |
| `speed_missing` | `location_update` / `locations` | First missing speed in a session, including an omitted, null, or negative speed |

Zero is a measured speed. Any measured speed re-arms the session's next alert.
The server tracks the 1,024 most recently updated sessions with an active gap
in memory. Eviction, a process restart, or a Durable Object reload can produce
another alert during a continuing gap.

Receivers should match `eventId` to `id` in the observer subscription or history
and verify the corresponding type and trigger above before acting. Ignore unknown
kinds and unmatched IDs. Use the observer token only on the THQ connection.
Webhook delivery and subscription messages may arrive in either order. A local
history write failure can leave a broadcast event available only in the stream.

## Authentication

Three shared secrets grant exactly one role each:

| Token | WebSocket subscribe | History queries (including ride waveforms) | Freeze queries (`locationFreezes` / `locationFreezeSessions` / `locationFreezeSummary`) | `sendLogEvent` / `sendInteractionEvent` | `sendLocation` / `sendRideWaveform` |
|---|---|---|---|---|---|
| Observer | ✅ | ✅ | ✅ | ❌ | ❌ |
| Events | ❌ | ❌ | ❌ | ✅ | ❌ |
| Telemetry | ❌ | ❌ | ❌ | ✅ | ✅ |

- **WebSocket** — send the observer token via subprotocols: `Sec-WebSocket-Protocol: thq, thq-auth-<token>`
- **GraphQL mutations** — send the events or telemetry token via `Authorization: Bearer <token>`
- **GraphQL history and freeze queries** — send the observer token via `Authorization: Bearer <token>`; ride waveforms are retrieved through the dedicated history queries
- **GraphQL aggregated queries** (`accuracyByLine`) — no authentication (aggregated data only)

Authentication is always enforced. At least one token must be configured, or the server refuses to start.

## API

### GraphQL

Endpoint: `POST /graphql`

#### `sendLogEvent` — Submit a log event

Requires the events token or the telemetry token.

```graphql
mutation {
  sendLogEvent(input: {
    sessionId: "d0f7..."   # client-generated unique session identifier
    device: "device-001"   # optional — omit to submit anonymously
    appVersion: "1.2.3"
    platform: ios      # ios | android | macos | unknown
    channel: production    # production | canary
    timestamp: 1706000000000
    type: app          # system | app | client
    level: info        # debug | info | warn | error
    message: "GPS signal acquired"
  }) {
    sessionId
  }
}
```

`sessionId` is a mandatory, client-generated unique identifier (any string). Event IDs are always generated server-side. `device` is optional so that log events can be submitted anonymously; omitted values are broadcast and stored as `null`.

#### `sendInteractionEvent` — Record a user-driven interaction

Requires the events token or the telemetry token (any token except the observer one). Unlike `sendLogEvent`, which carries console.* output, this records a named user action such as an app launch, tab change, TTS request result, or feedback submission result.

```graphql
mutation {
  sendInteractionEvent(input: {
    sessionId: "d0f7..."   # client-generated unique session identifier
    device: "device-001"   # optional — omit to submit anonymously
    appVersion: "1.2.3"
    platform: ios      # ios | android | macos | unknown
    channel: production    # production | canary
    timestamp: 1706000000000
    eventName: "tab_change"    # arbitrary event name
    properties: { tab: "map", index: 2, pinned: true }   # optional flat map
  }) {
    sessionId
  }
}
```

`properties` is an optional flat object — the TS equivalent is `Record<string, string | number | boolean | null>`. Nested objects and arrays are rejected.

#### Canary ride waveforms

During rail guidance, the native Canary app submits batches when the telemetry setting is on. It calls `sendRideWaveform(input: RideWaveformInput!): Boolean!` with its telemetry token. A successful response confirms persistence. The session ID, capture ID and sequence identify a batch. An identical retry succeeds; conflicting content for an existing key returns an error and preserves the first write. Waveforms use a dedicated table in PostgreSQL and D1. WebSocket subscribers and interaction history receive ordinary events only.

Version 1 accepts up to 256 samples per batch (256 KiB of serialized payload). The client supplies its platform, channel, app version, optional device, Unix timestamp in milliseconds and a final flag. An empty final batch can close a capture. Each sample starts with its stream name and wall-clock receipt time in milliseconds. Motion contains native acceleration and rotation measurements with their own timestamps. Field and pressure samples carry native time in seconds followed by the three magnetic axes or pressure in hPa.

Use an observer token to find captures by time, including rides without location fixes. The listed first and last timestamps and batch counts cover the requested half-open time range. The list returns 100 captures per page by default, with a maximum of 101. To read the next page, keep the time range and pass the last row's `firstTimestamp`, `sessionId`, and `captureId` as `after`. To replay a selected session, query `rideWaveforms(sessionId:, from:, to:, after:, limit:)` with the same bounds. Read up to eight batches per page and pass the last capture ID and sequence as the next `WaveformCursor`.

```graphql
query Captures($from: DateTime!, $to: DateTime!, $after: WaveformCaptureCursor) {
  rideWaveformCaptures(from: $from, to: $to, after: $after) {
    sessionId
    captureId
    firstTimestamp
    lastTimestamp
    batchCount
  }
}
```

#### `sendLocation` — Submit a location update

Requires the telemetry token; the events token is deliberately not enough to publish positional data. Unlike `sendLogEvent`, `device` is mandatory here. The update is validated, annotated with segment information, broadcast to WebSocket subscribers, and persisted.

```graphql
mutation {
  sendLocation(input: {
    sessionId: "d0f7..."   # client-generated unique session identifier
    device: "device-001"
    state: moving      # arrived | approaching | passing | moving
    lineId: 11302
    coords: {
      latitude: 35.6812
      longitude: 139.7671
      accuracy: 10.0
      speed: 45.0
      locationTimestampMs: 1705999880000  # optional OS fix time
    }
    timestamp: 1706000000000
    appVersion: "1.2.3"    # optional — same value as sendLogEvent
    platform: ios          # ios | android | macos | unknown
    channel: production    # production | canary
  }) {
    sessionId
    warning   # set when e.g. the reported accuracy exceeds 100 m
  }
}
```

`coords.locationTimestampMs` records when the OS measured these coordinates, in Unix epoch milliseconds. The example fix predates the client event `timestamp` by two minutes. Select `coords { locationTimestampMs }` in `locations` to retrieve it. An omitted or null fix time stays null in history, including for older rows.

`stationId` is only meaningful when `state` is `arrived` or `passing` and is ignored otherwise. `batteryLevel` (0.0–1.0) and `batteryState` (`unknown | unplugged | charging | full`) are optional.

`appVersion` / `platform` / `channel` are optional for backwards compatibility with clients that predate them, and carry the same values the client already sends with `sendLogEvent`. Storing them on the location row lets the freeze queries group by build without joining `log_events`; a blank `appVersion` is rejected. For rows that lack them, the freeze queries fall back to the log and interaction events of the same session.

#### `logEvents` / `interactionEvents` / `locations` — History queries

Each mutation has a matching query returning the persisted events, newest first. All three require the **observer token** (`Authorization: Bearer <token>`) — the same read-only role that observes events in real time over WebSocket — and a configured database.

```graphql
query {
  logEvents(
    sessionId: "d0f7..."       # all filters are optional
    device: "device-001"
    from: "2026-07-01T00:00:00Z"   # client-reported timestamp range
    to: "2026-07-02T00:00:00Z"
    type: app                  # system | app | client
    level: error               # debug | info | warn | error
    limit: 100                 # default 100, cap 2000
  ) {
    id sessionId device appVersion platform channel
    timestamp type level message recordedAt
  }
}
```

```graphql
query {
  interactionEvents(eventName: "tab_change", limit: 50) {
    id sessionId device appVersion platform channel
    timestamp eventName properties recordedAt
  }
}
```

```graphql
query {
  locations(lineId: 11302, state: moving, from: "2026-07-01T00:00:00Z", to: "2026-07-02T00:00:00Z") {
    id sessionId device state stationId lineId
    coords { latitude longitude accuracy speed }
    timestamp segmentId fromStationId toStationId
    batteryLevel batteryState appVersion platform channel recordedAt
  }
}
```

Shared parameters (all optional):

| Parameter | Type | Description |
|---|---|---|
| `sessionId` | `String` | Exact session ID match |
| `device` | `String` | Exact device ID match |
| `from` | `DateTime` | Inclusive lower bound on the client-reported timestamp |
| `to` | `DateTime` | Exclusive upper bound on the client-reported timestamp |
| `limit` | `Int` | Max events returned, newest first (default 100, cap 2000) |

Per-query filters: `logEvents` also accepts `type` and `level`; `interactionEvents` accepts `eventName`; `locations` accepts `lineId` and `state`.

Columns added to the storage schema over time are nullable in the results: legacy rows recorded before a column existed return `null` for it (e.g. `sessionId`, `appVersion`, or `lineId` on old rows). `recordedAt` is the server-side persistence time, while `timestamp` is the client-reported unix-millisecond value.

#### `locationFreezes` / `locationFreezeSessions` / `locationFreezeSummary` — Frozen-position detection

Finds stretches where the location log went silent while the app kept running and the device was moving fast — the signature of a position that stopped advancing on screen. All three require the **observer token** and a configured database, and all three take the same `LocationFreezeFilter`. The background, thresholds and known blind spots are documented in [docs/location-freeze-regression.md](./docs/location-freeze-regression.md).

```graphql
query {
  locationFreezes(
    filter: {
      from: "2026-07-01T00:00:00Z"   # required, client-reported timestamp
      to: "2026-07-02T00:00:00Z"     # required, at most 90 days after from
      lineId: 11302                  # every other filter is optional
      segmentId: "11302:1130201:1130202"
      device: "device-001"
      sessionId: "d0f7..."
      appVersion: "10.4.1(100)"
      platform: ios
      channel: canary
      gapThresholdMs: 60000          # default 60000, minimum 1000
      speedThresholdKmh: 30          # default 30
      requireAppAlive: true          # default true
    }
    limit: 100                       # default 100, cap 2000
  ) {
    sessionId device lineId segmentId fromStationId toStationId
    appVersion platform channel
    gapStart gapEnd gapMs speedBeforeGap
    coordsBeforeGap { latitude longitude accuracy speed }
    coordsAfterGap { latitude longitude accuracy speed }
    jumpDistanceMeters aliveEventCount
  }
}
```

```graphql
query {
  locationFreezeSessions(filter: { from: "2026-07-01T00:00:00Z", to: "2026-07-02T00:00:00Z" }) {
    sessionId device lineIds appVersion platform channel
    startedAt endedAt locationCount maxSpeed
    freezeCount maxGapMs totalGapMs
  }
}
```

```graphql
query {
  locationFreezeSummary(filter: { from: "2026-07-01T00:00:00Z", to: "2026-07-02T00:00:00Z" }) {
    lineId segmentId fromStationId toStationId device
    appVersion platform channel
    sessionCount locationCount
    freezeSessionCount freezeCount maxGapMs totalGapMs
  }
}
```

| Filter | Type | Description |
|---|---|---|
| `from` | `DateTime!` | Inclusive lower bound on the client-reported timestamp |
| `to` | `DateTime!` | Exclusive upper bound; at most 90 days after `from`. It bounds the row that *starts* a gap: a gap whose closing row only arrives after `to` is still reported in full |
| `lineId` / `segmentId` / `device` / `sessionId` | — | Matched against the row immediately before the gap |
| `appVersion` / `platform` / `channel` | — | Build filters, applied after the per-session backfill |
| `gapThresholdMs` | `Int` | Gap length that counts as a freeze candidate (default 60000, minimum 1000) |
| `speedThresholdKmh` | `Float` | Minimum speed on the row before the gap (default 30) |
| `requireAppAlive` | `Boolean` | Require log or interaction events inside the gap (default true) |

`locationFreezes` returns one row per gap, newest first. `locationFreezeSessions` returns exactly one row per session — a ride that crossed several lines is not split up, and the lines it touched are listed in `lineIds`. `locationFreezeSessions` and `locationFreezeSummary` also return sessions and groups with **zero** freezes, so a build can be shown to be clean rather than merely absent from the results. Their counts (`locationCount`, `startedAt`, `endedAt`) cover only rows inside `[from, to)`. Millisecond fields (`gapMs`, `maxGapMs`, `totalGapMs`) are `Int`.

#### `accuracyByLine` — Aggregated accuracy report

Returns aggregated accuracy metrics per line. Raw event data is exposed only through the observer-token history queries above; this aggregated report requires no authentication.

```graphql
query {
  accuracyByLine(
    lineId: "45"
    from: "2024-12-01T00:00:00Z"
    to: "2024-12-03T00:00:00Z"
    bucketSize: hour
    limit: 100
  ) {
    lineId
    buckets {
      bucketStart
      bucketEnd
      avgAccuracy
      p90Accuracy
      sampleCount
    }
  }
}
```

| Parameter | Type | Description |
|---|---|---|
| `lineId` | `ID!` | Line ID |
| `from` | `DateTime!` | Start of the time range |
| `to` | `DateTime!` | End of the time range |
| `bucketSize` | `TimeBucketSize!` | `minute`, `hour`, or `day` |
| `limit` | `Int` | Max buckets returned (default 500, cap 2000) |

Maximum time span per bucket size: minute ≤ 7 days, hour ≤ 90 days, day ≤ 365 days.

#### `GET /healthz` — Health check

No authentication required. Returns `200 OK` if the server is running.

### WebSocket

Endpoint: `ws://<host>:<port>/ws`

Once connected, the server broadcasts `location_update`, `log` and `interaction` messages in real time. Authentication uses the observer token (see [Authentication](#authentication)); on success the server responds with `Sec-WebSocket-Protocol: thq`, while a missing or invalid token results in HTTP 401.

#### Message formats

**subscribe**

```json
{ "type": "subscribe", "device": "device-id" }
```

**location_update**

```json
{
  "id": "uuid",
  "type": "location_update",
  "session_id": "client-generated-session-id",
  "device": "device-id",
  "state": "arrived | approaching | passing | moving",
  "station_id": 123,
  "line_id": 45,
  "coords": {
    "latitude": 35.0,
    "longitude": 139.0,
    "accuracy": 5.0,
    "speed": 10.0
  },
  "timestamp": 1234567890
}
```

**log**

```json
{
  "id": "uuid",
  "type": "log",
  "session_id": "client-generated-session-id",
  "device": "device-id",
  "app_version": "1.2.3",
  "platform": "ios | android | macos | unknown",
  "channel": "production | canary",
  "timestamp": 1234567890,
  "log": {
    "type": "system | app | client",
    "level": "debug | info | warn | error",
    "message": "System operational"
  }
}
```

`device` is `null` when the event was submitted anonymously.

**interaction**

```json
{
  "id": "uuid",
  "type": "interaction",
  "session_id": "client-generated-session-id",
  "device": "device-id",
  "app_version": "1.2.3",
  "platform": "ios | android | macos | unknown",
  "channel": "production | canary",
  "timestamp": 1234567890,
  "event_name": "tab_change",
  "properties": { "tab": "map", "index": 2, "pinned": true }
}
```

As with `log`, `device` is `null` when the event was submitted anonymously.

**error**

```json
{
  "type": "error",
  "error": {
    "type": "websocket_message_error | json_parse_error",
    "reason": "..."
  }
}
```

## Persistence

When `database_url` / `DATABASE_URL` is provided, the server connects to PostgreSQL, auto-creates tables, and stores every event.

| Table | Key columns |
|---|---|
| `location_logs` | `id`, `session_id`, `device`, `state`, `station_id`, `line_id`, `segment_id`, `from_station_id`, `to_station_id`, `latitude`, `longitude`, `accuracy`, `speed`, `battery_level`, `battery_state`, `app_version`, `platform`, `channel`, `timestamp`, `recorded_at` |
| `log_events` | `id`, `session_id`, `device`, `app_version`, `platform`, `channel`, `log_type`, `log_level`, `message`, `timestamp`, `recorded_at` |
| `interaction_events` | `id`, `session_id`, `device`, `app_version`, `platform`, `channel`, `properties` (JSONB), `event_name`, `timestamp`, `recorded_at` |

Without a `database_url` the server still accepts WebSocket traffic but does not persist messages.

## Testing

```bash
# Unit tests only; the PostgreSQL-backed tests skip themselves
cargo test

# Formatting and lints
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

The freeze queries also have an integration test that runs against a real PostgreSQL instance. It is skipped unless `THQ_TEST_DATABASE_URL` points at a database the test may create tables in:

```bash
THQ_TEST_DATABASE_URL=postgres://thq@127.0.0.1:5433/thq_test cargo test
```

Each run uses freshly generated device and session identifiers and filters every query by that device, so it is safe to run against a shared scratch database and to run concurrently.

CI runs the same suite against a `postgres:18` service container on every pull request and on pushes to `main` (`.github/workflows/test.yml`), so the PostgreSQL-backed tests actually execute there.

## Project structure

```text
src/
├── main.rs       # Entrypoint
├── config.rs     # CLI arguments & config file parsing
├── server.rs     # Axum HTTP / WebSocket server
├── state.rs      # Shared application state
├── domain.rs     # Domain model definitions
├── storage.rs    # PostgreSQL persistence layer
├── graphql.rs    # GraphQL schema & resolvers
├── freeze.rs     # Frozen-position detection queries
├── segment.rs    # Line topology & segment inference
└── static/
    └── join.csv  # Line topology data
```

## License

[MIT License](./LICENSE)

### カナリアの磁気併用停車判定

MobileApp #7583 は検証用テレメトリを有効にしたカナリアで、終了した全区間を
`POST /graphql` に telemetry bearer token で送る。次は送信例。
`appVersion` はビルド番号を含める。候補時刻と任意の実発着時刻は同一のミリ秒時間軸を使う。
候補なしは空配列、未記録の実発着は省略または null とする。
手動ラベルも含めて区間を確定してから送信し、再送時は同じ内容を使う。
`sessionId` と乗車内の `segmentIndex` の組で初回だけ保存する。DB 未設定・保存失敗は GraphQL エラーとなる。

```graphql
mutation {
  sendStopComparison(input: {
    sessionId: "ride-a", segmentIndex: 0, fromStationId: 1, toStationId: 2,
    appVersion: "10.20.4(3044)", platform: ios, osVersion: "26.2",
    withMagnetic: [62000], withoutMagnetic: [20000, 62000],
    magneticMissing: false, magneticFallback: false,
    departureMs: 1000, arrivalMs: 60000
  })
}
```

observer bearer token で乗車を指定して集計する。`sessionIds` を省略すると全乗車を集計する。

```graphql
{
  stopComparisonSummary(sessionIds: ["ride-a", "ride-b"]) {
    rides totalSegments disagreementSegments magneticMissingSegments magneticFallbackSegments
    labeledSegments resolvedFalseStops introducedFalseStops
    targetArrivals detectedWithMagnetic detectedWithoutMagnetic
  }
}
```

- 不一致は、時刻順にそろえた候補列が異なる区間を数える。手動ラベルの有無を問わない。
- 実発着が両方ある区間が駅間誤停車の評価対象。実発車より後、実到着の5秒前より前に候補が1件以上あれば、その区間を誤停車ありとする。
- 実到着のある区間が到着検出率の分母。前後5秒（両端含む）に候補が何件あっても検出は1駅と数える。
- しきい値の調整に使わなかった複数乗車を指定し、誤停車を解消した区間が新たに発生した区間を上回り、到着検出率も維持できれば改善と判断する。

収集開始前に検証用 PostgreSQL に接続した THQ を起動し、`THQ_GRAPHQL_URL` と
`THQ_TELEMETRY_AUTH_TOKEN`、`THQ_OBSERVER_AUTH_TOKEN` を設定して
`python3 scripts/check-stop-comparison.py` を実行する。固有の合成セッションを保存し、
認証、再送、ラベル別の集計を実際の受信経路で確認する。

### AIで乗車症状を調べる

このリポジトリを開いた Codex に「さっきのカナリアで停車後も駅名が変わらなかった」のように伝えると、[調査手順](AGENTS.md)に沿って THQ の履歴を照合できる。開発環境に既存の GraphQL エンドポイントを `THQ_GRAPHQL_URL`、観測用トークンを `THQ_OBSERVER_AUTH_TOKEN` として設定する。Python 3.8 以降で動作する。テレメトリ未送信の乗車や DO だけにある内部状態は対象外。

### IMU arrival decisions

Clients submit individual stop detections and arrival outcomes with
`sendImuArrivalDecision(input: ImuArrivalDecisionInput!)` using an events or
telemetry token. A retry with the same session and event ID returns the first
saved decision. An observer can query `imuArrivalDecisions` by session ID and group results
by `stopId`. The optional `from` (inclusive) and `to` (exclusive) filters use
the device's UTC `occurredAt`. The separate `recordedAt` field gives the server time.

For IMU arrival candidates, `holdReason` is the first guard that held the
candidate and `fixSpeedMps` is the effective location speed checked by the
client in metres per second. Zero is a measured speed. An unavailable
effective speed or a payload without the field returns null. Older events do not identify a guard.
These fields do not describe the separate handling of regular GPS updates.

`AMBIGUOUS_STOP` は、停車を検出しても案内中の次駅とその先の停車駅を区別できず、
端末が到着を保留したことを示します。実際に駅を通過したかどうかは、この理由だけでは分かりません。
`ARRIVAL_HELD` と `DISTANCE_ARRIVAL_HELD` のいずれにも付きます。
旧版の記録で理由が `null` の場合は、駅や経過時間から理由を推定しません。
送信側を更新する前に THQ を更新してください。DB の移行は不要です。
旧版の THQ に戻した場合も新しい記録を読み取れます。この理由だけは `null` になります。

Use `scripts/investigate-ride.py --from START --to END evidence SESSION --imu-arrivals`
with an observer token to include these events in the ride timeline. The
timeline timestamp for a decision is its device-side `occurredAt`.

On supporting builds, `RUNNING` and `WAITING` identify transitions, while
`GAP_RESET` identifies an actual classifier reset. Optional `evidence`
contains the sensor clock (ms), phase, magnetic setting, and a nullable
same-sample observation. Baseline and magnetic phases are comparison arms.
The guarded-restart phase drives guidance. On distance arrival events the
classifier observation is concurrent evidence. A null observation means no
classifier result at that instant. `magneticObserved` denotes a usable
field window. `vetoEvidence` is null when the field is missing, and
`guardedMagneticVeto` is true for a magnetic veto, false for passage through
that check, and null when the selected classifier did not consult the check.
On consenting canary rides, `magneticSd` is the standard deviation of
field strength (µT) calculated for that observation, including vetoed
observations. Zero denotes no variation. Missing windows and old records
have null. Use `appVersion` to find the client build's `FIELD_CUTOFF` in
`src/lib/imuStopTrial.ts`. This IMU decision event carries the summary. Canary ride waveforms are stored through the separate `sendRideWaveform` mutation.

An IMU decision can carry an optional `evidence.barometer` object. Read its
`sampleSensorMs` on the same monotonic millisecond clock as `evidence.sensorMs`.
`pressureHpa` is the measured pressure and `rangeHpa` is the trailing pressure
range. `STABLE` and `VARIABLE` describe pressure variation. `WARMING` means
the window is incomplete, `STALE` means the last sample has expired, and
`MISSING` has no measured sample. Older events can omit the entire object.
Use the decision outcome and hold reason to trace the arrival.

### 乗車案内の性能と履歴

[MobileApp の計測手順](https://github.com/TrainLCD/MobileApp/blob/48ad1a1c262e7dec61242f22f315b6cd5c383dad/docs/ride-guidance.md#乗車ごとの性能を照合する)に沿って記録した鉄道・バスの案内を調べます。
先に THQ を更新し、次に計測対応のアプリを使います。DB の変更は不要です。
`sendInteractionEvent` で `ride_guidance` の [v1 形式](https://github.com/TrainLCD/THQ/issues/58) を受け付けます。
`ride_observation` は旧版のままでも送れます。権限と購読方法は既存の操作イベントと共通です。
PostgreSQL を設定した場合と Worker 版では、この 2 種類のイベントを保存してから購読者に配信します。
保存に失敗した場合は配信せず、GraphQL エラーを返します。
PostgreSQL を設定せずにサーバーを起動した場合は配信のみ行い、履歴には残りません。

閲覧用の環境変数 `THQ_GRAPHQL_URL` と `THQ_OBSERVER_AUTH_TOKEN` を設定します。
`sessions` で調べたセッション ID を `SESSION_ID` に指定します。
結果には端末の情報や乗車時刻が含まれます。生の出力は公開しないでください。

```bash
python3 scripts/investigate-ride.py --from 2026-01-01T00:00:00Z --to 2026-01-01T00:02:00Z guidance "$SESSION_ID"
python3 scripts/investigate-ride.py guidance "$SESSION_ID" --whole-session
```

時刻を省略すると直近 15 分、`--whole-session` ではセッション全体を取得します。
端末時刻を使い、開始時刻を含め、終了時刻を除きます。
`interactionEvents` をイベント名ごとに取得し、2,000 件に達した時間帯だけを二分します。
1 ミリ秒で上限に達するか GraphQL エラーがあれば `retrievalComplete=false` です。
`errors` で対象の系列と範囲を確認してください。取得できた分だけで正常終了や出力の欠落を断定できません。

#### Rust の復旧

`guidance "$SESSION_ID" --whole-session` の `runs[].recovery` に、GPS 前処理（`gps`）、駅・停留所の判定と問い合わせ（`guidance`）、発着判定と距離推定（`imu`）の復旧結果が入ります。実乗車の集計に各接頭辞と `RecoverySuccesses`、`RecoveryFailures`、`RecoveryTotalMs` を組み合わせた 9 項目をまとめて指定します。GPS はどのモードでも Rust で処理します。

- `attempts` は成功数と失敗数の和です。`totalMs` は復元処理の合計時間です。`meanMs` は 1 回当たりの時間で、0 件なら null です。センサーの再接続後に次の判定が届くまでの時間は含みません。
- `status=complete` は集計に必要な区間がそろったことを示します。復元に失敗した回数は `failures` で確認します。切り戻しの有無は `switch` で別に確認します。
- 再送分を除き、欠番・競合・最終集計の欠落や旧版の区間が混在する場合は `incomplete` とします。復旧の項目がない旧版や再生だけの記録は null です。

#### IMU の発車・停車判定と距離推定

[MobileApp #7789](https://github.com/TrainLCD/MobileApp/issues/7789) の計測には、上記の `guidance` を使います。
実乗車の `summary` に限り、次の 10 項目を一組で受け付けます。旧版はすべて省略できます。
駅の確定処理と IMU は同じ区間の `mode` を使います。IMU による自動切り戻しは `op=imu` で区別し、駅判定の不一致や失敗の件数から除きます。

| 項目 | 読み方 |
| --- | --- |
| `imuTrials`、`imuEstimates` | 停車判定と距離推定を呼び出した回数です。同じモーションを両方に渡すと各 1 件です。 |
| `imuDecisions` | 停車判定が観測を返した回数です。実際の停車回数や駅の確定回数とは区別します。 |
| `imuTotalMs`、`imuP95Ms` | 両処理の呼び出し時間の合計と p95 です。0 件なら合計は 0、p95 は null です。並行比較では照合も含みます。 |
| `imuDecisionP95Ms` | モーションを受け取ってから停車判定を終えるまでの p95 です。Rust 単独の通常案内では Rust への入力時、記録中・TypeScript 単独・並行比較では JS の受信時から測ります。画面表示や通知までの時間は含みません。判定がない場合や受信時刻が欠けた場合は null です。 |
| `imuMatches` | 判定と推定で両実装の結果が一致した件数です。両方とも観測を返さなかった場合も含めます。 |
| `imuMismatches`、`imuBridgeErrors`、`imuMismatchField` | 初期化や制御入力も含めた比較の不一致件数、呼び出し失敗件数、最初に異なった項目名です。差異がなければ項目名は null です。 |

`runs[].imu` には再送を除いた件数と合計、1 件当たりの平均を示します。
p95 は `runs[].events[].properties` で区間ごとに確認します。旧版や駅判定の再生のみの場合は `imu` が null です。

- `incomplete` は欠番、競合、観測不足、取得失敗、旧版の混在などで計測全体を照合できない場合です。
- `failed` は不一致や呼び出し失敗がある場合です。`no_samples` は入力なし、`single` は IMU 単独実行です。
- `partial` は比較の中断などで一致を確認できない入力が残る場合や、距離推定または判定結果がない場合です。
- `matched` は受信した範囲で両処理の結果が一致したことを示します。発車と停車の両方を通ったかは乗車記録の再生で確認します。

乗車中に実装を切り替えた場合は `switched`（不一致・失敗があれば `failed`）とし、`byMode` にモード別の集計を示します。
`latencies` と `energy[].measurements` でも `mode` を確認できます。
CPU 時間とエネルギーは区間全体の値です。並行比較の値を単独実行の負荷に換算しません。

#### 実乗車での Rust 版と TypeScript 版の比較

`guidance "$SESSION_ID" --whole-session` の `runs[].comparison` で計測ごとの結果を確認します。
同じ入力を両実装に渡した `compare` 区間を集計します。単独実行や再生だけの計測では `null` です。

| 項目 | 集計方法 |
| --- | --- |
| `matches` | 実乗車の `compare` 区間の `events` を合計します。問い合わせも含みます。 |
| `mismatches` | `compare` から `mismatch` で切り戻した回数です。原因の入力は切り戻し後の区間にだけ計上するため、一致件数には含みません。 |
| `bridgeErrors` | `compare` から `bridge_error` で切り戻した回数です。比較できなかった入力は一致率の分母から除外します。 |
| `matchRatePercent` | 100 × 一致件数 ÷（一致件数 ＋ 不一致件数）です。比較が 0 件か、記録が不完全なときは `null` です。 |

全入力を比較して 1 件以上が一致し、失敗がなければ `status=passed` です。
不一致や比較中の呼び出し失敗があれば `failed` です。一致率が 100% でも呼び出し失敗があれば合格にはしません。
比較が 0 件なら `no_comparisons`、手動変更などで単独実行の入力もあれば `partial` です。
計測の開始・終了や区間のつながりを確認できない場合は `incomplete` とします。
取得エラー、観測の欠番や競合、対象の乗車に対応する観測がない場合も同様です。件数は確認できた分だけを示します。
比較記録がすべて競合した場合も `incomplete` とし、一致率は `null` とします。競合した記録は件数に含めません。
この判定で確認するのは両実装の一致です。実際の停車駅や通知の到達は別途確認してください。

不一致のときは `runs[].events` の `switch` で `op` と `mismatchField` を確認します。
例えば `state.position.id` は現在位置の駅 ID、`notices[].station.id` は通知先の駅 ID を示します。
受け付けるのは最初に異なった項目の名前だけです。値や配列の添字は含みません。
戻り値全体の差は `result`、定義外の項目は `unknown` とします。旧版では項目名を省略できます。
旧サーバーでは追加項目を拒否するため、アプリを配布する前に THQ を更新してください。

#### 比較中の処理時間を実装別に確認する

`guidance "$SESSION_ID" --whole-session` の `runs[].comparisonTimings` で、結果が一致した判定と問い合わせの処理時間を確認できます。
次は 2 件が一致した場合の架空の集計例です。

```json
{
  "events": 2,
  "rustTotalMs": 0.12,
  "rustMeanMs": 0.06,
  "typescriptTotalMs": 0.3,
  "typescriptMeanMs": 0.15
}
```

- `events` は `comparison.matches` と同じ件数です。実装ごとに合計時間をこの件数で割ります。0 件のときは合計 0、平均 null です。
- 各区間の `runs[].events[].properties` に `rustTotalMs`、`rustP95Ms`、`typescriptTotalMs`、`typescriptP95Ms` を記録します。0 件の p95 は null です。複数区間の p95 は合成しません。
- この 4 項目は実乗車の `compare` の `summary` に限り、一組で受け付けます。旧版では全項目を省略できます。単独実行、再生、旧版の比較区間を含む計測、`incomplete` の場合は `comparisonTimings` が null です。
- `failed` や `partial` でも記録がそろっていれば一致した入力だけを集計します。失敗した入力と切り戻し後の単独実行分は除きます。比較の成否は `comparison.status` で確認してください。
- Rust の時間にはネイティブとの受け渡しと必要な初期化を含みます。結果の照合は従来の `totalMs` と `p95Ms` にだけ含みます。Rust を先に実行するため、単独再生とは測定条件が異なります。CPU 時間や電力は実装別に分けられません。

#### 区間と案内履歴の読み方

次は架空の結果からの抜粋です。切り替え前の区間で依頼した音声が、切り替え後に始まった例です。

```json
{
  "retrievalComplete": true,
  "runs": [{
    "runId": "run-1", "start": "seen", "end": "final", "complete": true,
    "internalGaps": [],
    "events": [
      {"processCpuPercent": 3, "properties": {"sequence": 1, "kind": "summary", "windowIndex": 1, "mode": "rust", "durationMs": 60000, "processCpuMs": 1800, "final": false}},
      {"properties": {"sequence": 2, "kind": "switch", "windowIndex": 1, "fromMode": "rust", "toMode": "typescript", "reason": "manual", "op": null}},
      {"processCpuPercent": null, "properties": {"sequence": 3, "kind": "summary", "windowIndex": 2, "mode": "typescript", "final": true}}
    ]
  }],
  "latencies": [{"runId": "run-1", "windowIndex": 1, "mode": "rust", "kind": "speech", "trigger": "gps", "samplesMs": [310], "p95Ms": 310}],
  "retries": {"metrics": 1, "observations": 0},
  "conflicts": []
}
```

- `runs[].events` は計測ごとに連番で並びます。`observations` は端末時刻、同時刻なら観測の連番で並びます。系列間で連番を比較しません。
- 同一セッションで性能は runId と sequence、観測は sequence で再送をまとめます。サーバーの id と recordedAt 以外が異なる場合は全候補を `conflicts` に残し、集計から外します。キーが欠けた行は `unkeyed` に残します。
- `internalGaps` は前後に記録がある欠番の範囲です。両端を含みます。内容が競合した連番も受信済みとして数え、計測ごとに `disputedSequences` に記載します。全件が競合した場合も、`events` が空の計測として残します。
- 観測の欠番はセッションごとに `observationGaps` に示します。すべての観測が競合していても、連番 1 と 3 を受信し、2 がなければ `internalGaps` は `[[2, 2]]` です。
- 連番 1 を受信していれば、内容が競合していても `start` は `seen` です。受信した最大の連番で最終集計を一意に確認できた場合だけ、`end` は `final` です。競合がある計測は `complete=false` です。
- 終了を確認できない場合、全期間をエラーなく取得できたときは `end` が `unconfirmed` になります。期間を指定したときや、全期間を指定しても取得エラーがあったときは `outsideOrMissing` です。取得エラーがあれば `retrievalComplete=false` です。
- 案内元は同一セッションの runId と windowIndex が一致する live の区間から求めます。一意に結び付かない場合は null です。乗車は rideId、経路は routeRevision、再訪は visitOrder で確認します。音声は requestedVisitOrder も照合してください。
- `latencies` は入力の種類と出力別に、端末内の遅延をミリ秒で示します。欠測は null です。記録がない場合も通知や音声を 0 件とみなしません。区間別の判定時間の p95 を平均して全体の p95 には使いません。
- `replayComparisons` は同一セッション・同一 inputSetId の単独再生だけを組にします。件数が一致するか countsMatch で確認します。compare は両実装を動かすため、単独実行の性能比較から外します。
- CPU 使用率はプロセスの CPU 時間を経過時間で割って 100 を掛けます。1 コアで 100% です。経過時間が 0 または CPU 時間が欠測なら null です。`energy` は mWh と mAh、対象、測定方法ごとに分けます。アプリ全体の比較には同条件の app 同士を使います。

フリーズ判定では性能イベントもアプリの稼働記録に含みます。
[比較テスト](worker/test/ride-guidance.js)では直前速度 90 km/h、測位間隔 70 秒を固定しました。
空白中の性能イベントを 0 件から 1 件にすると、既定条件での検出は PostgreSQL と Worker ともに 0 件から 1 件に増えます。
測位の間隔は変わりません。ビルド間の差を調べる際は `requireAppAlive=false` の結果と測位履歴も照合してください。
