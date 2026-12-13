CREATE TABLE IF NOT EXISTS ride_label_edits (
    session_id TEXT NOT NULL,
    target TEXT NOT NULL,
    revision INTEGER NOT NULL,
    disabled INTEGER NOT NULL,
    PRIMARY KEY (session_id, target)
);

CREATE INDEX IF NOT EXISTS idx_ride_label_session_time ON interaction_events(session_id,timestamp)
WHERE event_name='ride_observation' AND properties->>'kind' IN ('actual_arrival','actual_departure','cancel_actual');

CREATE INDEX IF NOT EXISTS idx_ride_cancel_target ON interaction_events(session_id,(properties->>'targetLabelId'))
WHERE event_name='ride_observation' AND properties->>'kind'='cancel_actual';
