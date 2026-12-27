# THQ on Cloudflare Workers

The Worker exposes the existing GraphQL schema at `POST /graphql`, the WebSocket observer at `/ws` and `/`, and `GET /healthz`. A single named Durable Object coordinates subscriptions, the latest 1,000 messages and per-device segment inference. Its SQLite storage preserves the replay buffer and track state across hibernation. Rust/Wasm runs the shared GraphQL resolvers and reads the bundled station topology. D1 stores event history and runs the accuracy and freeze queries.

## Local development

Install Node.js 24, Python 3, and the repository's Rust toolchain. Run the following from the repository root.

```sh
python3 --version
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.106 --locked
cd worker
npm ci
npx wrangler d1 migrations apply DB --local
```

Set `THQ_EVENTS_AUTH_TOKEN`, `THQ_TELEMETRY_AUTH_TOKEN` and `THQ_OBSERVER_AUTH_TOKEN` in `worker/.dev.vars`. Run `npm run dev` inside `worker/`. Use `npm test` for a workerd integration test with an isolated D1 database. CI runs the same fixture against a native THQ server and PostgreSQL 18 and compares the results.

## Staging deployment

The [Test and deploy to staging](../.github/workflows/test.yml) workflow runs
tests on pull requests and pushes to `main`, including PR merges. On a push,
if the tests pass and the commit is still the tip of `main`, the workflow
applies pending staging D1 migrations, deploys `thq-staging` with its existing
variables and secrets, and checks `/healthz`. Pull requests run tests only.

Configure the repository Actions secret `CLOUDFLARE_API_TOKEN` with access to
deploy Workers scripts and apply D1 migrations in the staging account. Worker
runtime secrets, including the THQ tokens and optional Orca webhook URL, are
managed on the Worker.

Use synthetic ride data first. Check `/healthz`, connect to `/ws` with the observer subprotocol, send a subscribe frame and submit a log and location via GraphQL. Verify both live delivery and observer history. Verify the events token cannot submit a location or query history. A successful health check alone does not exercise D1.

## Cutover and rollback

For production, select a separate Worker name, D1 database and production secrets. Confirm the data handling and retention policy before sending real rides. D1 contains location and device history. Durable Object storage also contains replay messages and per-device track state. The earlier domestic self-hosted storage description in TrainLCD/THQ#37 needs review against the actual Cloudflare configuration for both stores.

Decide whether existing PostgreSQL history must be carried over before changing the endpoint. A new D1 database starts empty. If history is required, import with the original IDs, timestamps and metadata and compare counts and reports before switching traffic. Keep the old service and database available through verification.

To roll back the initial cutover, restore the previous endpoint or route and resume the native service with its existing PostgreSQL database. Preserve the D1 database and record the cutover interval for reconciliation of events accepted by the Worker. For a later Worker-only code regression, select the prior compatible Worker version in Cloudflare and verify ingestion, subscription and history again. Database schema changes require their own rollback or forward fix.

Ride scoring reads `rideLabels(sessionId: ...)` with the observer token. The default result includes eligible arrivals and departures in observation order. Request `includeDisabled: true` to see the original labels, visit identifiers, independent cancellation and exclusion flags, and the observed visit revision. Older observations use their timestamp and sequence for retry deduplication. An adjacent arrival and departure at the same station form one legacy visit. Records without a sequence use their original interaction ID.

Theia and the observer CLI send the observer bearer credential and the existing event-writing credential in `X-THQ-Events-Token` for `editRideLabel`. A label target supports cancellation. A visit target supports exclusion and restoration against the observed revision. Original interaction events and waveform chunks remain available through their existing queries.

If a late observation joins previously edited visits, any outstanding exclusion applies to the entire visit. A single edit keeps its target and revision. With multiple edits, the existing target of the inferred visit takes precedence and the revision sums the distinct targets' revisions. Restoring or excluding the visit updates all matching edits together. Read the new revision from `rideLabels` after each edit. Cancelling an individual label remains independent.

Apply pending D1 migrations before updating the Worker. Databases already at 0007 need 0008, which replaces the scoring view and retains all observations and edits. The native server replaces the equivalent PostgreSQL view on startup. Neither upgrade requires replaying events.

The stop-comparison summary applies the same label state to the matching session, station, kind and millisecond. A historical comparison with no matching interaction supplies its own label. Cancelling one endpoint removes the labeled travel interval. An eligible arrival can still score detection by itself. Segment totals, candidate timestamps and sensor coverage continue to describe the underlying recording.
