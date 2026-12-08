CREATE TABLE IF NOT EXISTS ride_waveform_chunks (
    session_id TEXT NOT NULL,
    capture_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    timestamp_ms BIGINT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (session_id, capture_id, sequence)
);
CREATE INDEX IF NOT EXISTS ride_waveform_chunks_time
    ON ride_waveform_chunks(session_id, timestamp_ms);
CREATE INDEX IF NOT EXISTS ride_waveform_captures_time
    ON ride_waveform_chunks(timestamp_ms, session_id, capture_id);
