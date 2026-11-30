WITH scored AS (
    SELECT *,
        EXISTS (SELECT FROM unnest(with_magnetic) t
                WHERE t > departure_ms AND t < arrival_ms - 5000) AS false_with,
        EXISTS (SELECT FROM unnest(without_magnetic) t
                WHERE t > departure_ms AND t < arrival_ms - 5000) AS false_without,
        EXISTS (SELECT FROM unnest(with_magnetic) t
                WHERE t BETWEEN arrival_ms - 5000 AND arrival_ms + 5000) AS detected_with,
        EXISTS (SELECT FROM unnest(without_magnetic) t
                WHERE t BETWEEN arrival_ms - 5000 AND arrival_ms + 5000) AS detected_without
    FROM stop_comparisons
    WHERE $1::text[] IS NULL OR session_id = ANY($1)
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
