import { DurableObject } from "cloudflare:workers";
import { Api, initSync } from "./pkg/thq_worker.js";
import module from "./pkg/thq_worker_bg.wasm";

initSync({ module });

export default {
  fetch(request, env) {
    const path = new URL(request.url).pathname;
    if (path === "/healthz" && request.method === "GET")
      return new Response(null);
    if (!["/", "/ws", "/graphql"].includes(path))
      return new Response(null, { status: 404 });
    return env.HUB.getByName("telemetry").fetch(request);
  },
};

const encoder = new TextEncoder();
async function matches(value, expected) {
  if (!value || !expected?.trim()) return false;
  const digest = (s) => crypto.subtle.digest("SHA-256", encoder.encode(s));
  const [actual, wanted] = await Promise.all([digest(value), digest(expected)]);
  return crypto.subtle.timingSafeEqual(actual, wanted);
}

export class TelemetryHub extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    const bindings = new TelemetryBindings(ctx, env.DB, env.THQ_ORCA_WEBHOOK_URL);
    const rideAlerts = Boolean(bindings.webhookUrl) && env.THQ_ORCA_RIDE_ALERTS === "true";
    this.api = new Api(bindings, rideAlerts);
  }

  async fetch(request) {
    if (
      ![
        this.env.THQ_OBSERVER_AUTH_TOKEN,
        this.env.THQ_EVENTS_AUTH_TOKEN,
        this.env.THQ_TELEMETRY_AUTH_TOKEN,
      ].some((value) => value?.trim())
    ) {
      return new Response("Authentication is not configured", { status: 503 });
    }
    if (new URL(request.url).pathname === "/graphql") {
      if (request.method !== "POST") return new Response(null, { status: 405 });
      const token = request.headers
        .get("Authorization")
        ?.match(/^Bearer (.*)$/i)?.[1];
      const scopes = await Promise.all([
        matches(token, this.env.THQ_EVENTS_AUTH_TOKEN),
        matches(token, this.env.THQ_TELEMETRY_AUTH_TOKEN),
        matches(token, this.env.THQ_OBSERVER_AUTH_TOKEN),
        matches(request.headers.get("x-thq-events-token"), this.env.THQ_EVENTS_AUTH_TOKEN),
      ]);
      const body = await request.text();
      try {
        const response = await this.api.execute(body, ...scopes);
        if (response == null)
          return new Response("Invalid GraphQL request", { status: 400 });
        return new Response(response, {
          headers: { "Content-Type": "application/json" },
        });
      } catch {
        return new Response("Internal server error", { status: 500 });
      }
    }
    if (
      request.method !== "GET" ||
      request.headers.get("Upgrade")?.toLowerCase() !== "websocket"
    ) {
      return new Response("Expected WebSocket upgrade", { status: 400 });
    }
    const protocols = (request.headers.get("Sec-WebSocket-Protocol") ?? "")
      .split(",")
      .map((s) => s.trim());
    const token = protocols.find((s) => s.startsWith("thq-auth-"))?.slice(9);
    if (
      !protocols.some((s) => s.toLowerCase() === "thq") ||
      !(await matches(token, this.env.THQ_OBSERVER_AUTH_TOKEN))
    ) {
      return new Response("Unauthorized", { status: 401 });
    }
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    return new Response(null, {
      status: 101,
      webSocket: client,
      headers: { "Sec-WebSocket-Protocol": "thq" },
    });
  }

  webSocketMessage(socket, frame) {
    const error = (type, reason) =>
      socket.send(JSON.stringify({ type: "error", error: { type, reason } }));
    if (typeof frame !== "string")
      return error(
        "websocket_message_error",
        "binary frames are not supported",
      );
    try {
      const msg = JSON.parse(frame);
      if (
        msg?.type !== "subscribe" ||
        (msg.device != null && typeof msg.device !== "string")
      ) {
        throw new Error("invalid subscribe message");
      }
    } catch (err) {
      return error("json_parse_error", String(err));
    }
    if (socket.deserializeAttachment()?.subscribed) return;
    for (const row of this.sql.exec("SELECT message FROM recent ORDER BY seq"))
      socket.send(row.message);
    socket.serializeAttachment({ subscribed: true });
  }
}

// Pass only the I/O adapter to Wasm so it never retains its owning Api.
class TelemetryBindings {
  constructor(ctx, db, webhookUrl) {
    this.webhookUrl = webhookUrl?.trim();
    this.ctx = ctx;
    this.db = db;
    this.sql = ctx.storage.sql;
    this.sql.exec(
      "CREATE TABLE IF NOT EXISTS recent (seq INTEGER PRIMARY KEY, message TEXT NOT NULL)",
    );
    this.sql.exec(
      "CREATE TABLE IF NOT EXISTS tracks (device TEXT PRIMARY KEY, last_seen INTEGER NOT NULL, data TEXT NOT NULL)",
    );
    this.sql.exec(
      "CREATE INDEX IF NOT EXISTS tracks_last_seen ON tracks(last_seen)",
    );
  }

  async query(sql, parameters) {
    const { results } = await this.db
      .prepare(sql)
      .bind(...JSON.parse(parameters))
      .all();
    for (const row of results) {
      if (row.properties != null) row.properties = JSON.parse(row.properties);
      if (row.line_ids != null) row.line_ids = JSON.parse(row.line_ids);
    }
    return JSON.stringify(results);
  }

  track(device, cutoff) {
    return this.sql
      .exec(
        "SELECT data FROM tracks WHERE device = ? AND last_seen >= ?",
        device,
        cutoff,
      )
      .toArray()[0]?.data;
  }

  saveTrack(device, timestamp, cutoff, data) {
    this.sql.exec("DELETE FROM tracks WHERE last_seen < ?", cutoff);
    this.sql.exec(
      "INSERT OR REPLACE INTO tracks(device, last_seen, data) VALUES (?, ?, ?)",
      device,
      timestamp,
      data,
    );
  }

  notify(eventId, kind) {
    if (!this.webhookUrl) return;
    this.ctx.waitUntil(this.postWebhook(eventId, kind));
  }

  async postWebhook(eventId, kind) {
    try {
      const response = await fetch(this.webhookUrl, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(kind === "error" ? { eventId } : { eventId, kind }),
        redirect: "manual",
        signal: AbortSignal.timeout(5000),
      });
      if (!response.ok) console.warn("Orca webhook rejected", eventId, response.status);
    } catch {
      console.warn("Orca webhook delivery failed", eventId);
    }
  }

  publish(message) {
    this.ctx.storage.transactionSync(() => {
      this.sql.exec("INSERT INTO recent(message) VALUES (?)", message);
      this.sql.exec(
        "DELETE FROM recent WHERE seq <= (SELECT max(seq) - 1000 FROM recent)",
      );
    });
    for (const socket of this.ctx.getWebSockets()) {
      if (
        socket.deserializeAttachment()?.subscribed &&
        socket.readyState === WebSocket.OPEN
      ) {
        try {
          socket.send(message);
        } catch {
          socket.close(1011, "Delivery failed");
        }
      }
    }
  }
}
