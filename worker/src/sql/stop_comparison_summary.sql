WITH disabled_labels AS (
    SELECT session_id, timestamp, kind, station_id FROM ride_scoring_labels
    WHERE cancelled=1 OR excluded=1
), eligible AS (
    SELECT c.session_id, with_magnetic, without_magnetic, magnetic_missing, magnetic_fallback,
        CASE WHEN NOT EXISTS (SELECT 1 FROM disabled_labels l WHERE l.session_id=c.session_id
            AND l.kind='actual_departure' AND l.station_id=c.from_station_id AND l.timestamp=c.departure_ms)
            THEN c.departure_ms END AS departure_ms,
        CASE WHEN NOT EXISTS (SELECT 1 FROM disabled_labels l WHERE l.session_id=c.session_id
            AND l.kind='actual_arrival' AND l.station_id=c.to_station_id AND l.timestamp=c.arrival_ms)
            THEN c.arrival_ms END AS arrival_ms
    FROM stop_comparisons c
    WHERE ?1 IS NULL OR session_id IN (SELECT value FROM json_each(?1))
), scored AS (
    SELECT *,
        EXISTS (SELECT 1 FROM json_each(with_magnetic) t
                WHERE t.value > departure_ms AND t.value < arrival_ms - 5000) AS false_with,
        EXISTS (SELECT 1 FROM json_each(without_magnetic) t
                WHERE t.value > departure_ms AND t.value < arrival_ms - 5000) AS false_without,
        EXISTS (SELECT 1 FROM json_each(with_magnetic) t
                WHERE t.value BETWEEN arrival_ms - 5000 AND arrival_ms + 5000) AS detected_with,
        EXISTS (SELECT 1 FROM json_each(without_magnetic) t
                WHERE t.value BETWEEN arrival_ms - 5000 AND arrival_ms + 5000) AS detected_without
    FROM eligible
)
SELECT count(DISTINCT session_id) AS rides,
       count(*) AS total_segments,
       count(*) FILTER (WHERE with_magnetic <> without_magnetic) AS disagreement_segments,
       count(*) FILTER (WHERE magnetic_missing) AS magnetic_missing_segments,
       count(*) FILTER (WHERE magnetic_fallback) AS magnetic_fallback_segments,
       count(*) FILTER (WHERE departure_ms IS NOT NULL AND arrival_ms IS NOT NULL) AS labeled_segments,
       count(*) FILTER (WHERE false_without AND NOT false_with) AS resolved_false_stops,
       count(*) FILTER (WHERE false_with AND NOT false_without) AS introduced_false_stops,
       count(arrival_ms) AS target_arrivals,
       count(*) FILTER (WHERE detected_with) AS detected_with_magnetic,
       count(*) FILTER (WHERE detected_without) AS detected_without_magnetic
FROM scored
