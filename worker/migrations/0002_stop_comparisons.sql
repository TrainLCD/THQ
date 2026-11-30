CREATE TABLE IF NOT EXISTS stop_comparisons (
    session_id TEXT NOT NULL,
    segment_index INTEGER NOT NULL,
    from_station_id INTEGER NOT NULL,
    to_station_id INTEGER NOT NULL,
    app_version TEXT NOT NULL,
    platform TEXT NOT NULL,
    os_version TEXT NOT NULL,
    with_magnetic TEXT NOT NULL,
    without_magnetic TEXT NOT NULL,
    magnetic_missing INTEGER NOT NULL,
    magnetic_fallback INTEGER NOT NULL,
    departure_ms INTEGER,
    arrival_ms INTEGER,
    PRIMARY KEY (session_id, segment_index)
);
