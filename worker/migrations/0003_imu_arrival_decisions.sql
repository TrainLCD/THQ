CREATE TABLE IF NOT EXISTS imu_arrival_decisions (
    session_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    occurred_at TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (session_id, event_id)
);
CREATE INDEX IF NOT EXISTS imu_arrival_decisions_history
    ON imu_arrival_decisions(session_id, occurred_at DESC, event_id DESC);
