CREATE TABLE IF NOT EXISTS location_logs (
    id TEXT PRIMARY KEY,
    session_id TEXT,
    device TEXT NOT NULL,
    state TEXT NOT NULL,
    station_id INTEGER,
    line_id INTEGER NOT NULL,
    segment_id TEXT,
    from_station_id INTEGER,
    to_station_id INTEGER,
    latitude REAL NOT NULL,
    longitude REAL NOT NULL,
    accuracy REAL,
    speed REAL,
    timestamp INTEGER NOT NULL,
    battery_level REAL,
    battery_state INTEGER,
    app_version TEXT,
    platform TEXT,
    channel TEXT,
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE TABLE IF NOT EXISTS log_events (
    id TEXT PRIMARY KEY,
    session_id TEXT,
    device TEXT,
    app_version TEXT,
    platform TEXT,
    channel TEXT,
    log_type TEXT NOT NULL,
    log_level TEXT NOT NULL,
    message TEXT NOT NULL,
    timestamp INTEGER NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE TABLE IF NOT EXISTS interaction_events (
    id TEXT PRIMARY KEY,
    session_id TEXT,
    device TEXT,
    app_version TEXT,
    platform TEXT,
    channel TEXT,
    properties TEXT,
    event_name TEXT NOT NULL,
    timestamp INTEGER NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE INDEX IF NOT EXISTS idx_location_logs_device ON location_logs (device);
CREATE INDEX IF NOT EXISTS idx_location_logs_segment ON location_logs (segment_id);
CREATE INDEX IF NOT EXISTS idx_log_events_device ON log_events (device);
CREATE INDEX IF NOT EXISTS idx_interaction_events_name ON interaction_events (event_name);
CREATE INDEX IF NOT EXISTS idx_interaction_events_session ON interaction_events (session_id);
CREATE INDEX IF NOT EXISTS idx_interaction_events_device ON interaction_events (device);
CREATE INDEX IF NOT EXISTS idx_location_logs_timestamp ON location_logs (timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_log_events_timestamp ON log_events (timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_interaction_events_timestamp ON interaction_events (timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_location_logs_session_timestamp ON location_logs (session_id, timestamp);
CREATE INDEX IF NOT EXISTS idx_log_events_session_timestamp ON log_events (session_id, timestamp);
CREATE INDEX IF NOT EXISTS idx_interaction_events_session_timestamp ON interaction_events (session_id, timestamp);
CREATE INDEX idx_location_line_timestamp ON location_logs (line_id, timestamp);
