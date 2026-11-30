CREATE TABLE IF NOT EXISTS stop_comparisons (
    session_id TEXT NOT NULL,
    segment_index INTEGER NOT NULL,
    from_station_id INTEGER NOT NULL,
    to_station_id INTEGER NOT NULL,
    app_version TEXT NOT NULL,
    platform TEXT NOT NULL,
    os_version TEXT NOT NULL,
    with_magnetic BIGINT[] NOT NULL,
    without_magnetic BIGINT[] NOT NULL,
    magnetic_missing BOOLEAN NOT NULL,
    magnetic_fallback BOOLEAN NOT NULL,
    departure_ms BIGINT,
    arrival_ms BIGINT,
    PRIMARY KEY (session_id, segment_index)
)
