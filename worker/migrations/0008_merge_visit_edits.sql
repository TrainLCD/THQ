DROP VIEW IF EXISTS ride_scoring_labels;
CREATE VIEW ride_scoring_labels AS
WITH observations AS NOT MATERIALIZED (
    SELECT *, COALESCE(CAST(timestamp AS TEXT) || '-' || CAST(sequence AS TEXT), id) AS key
    FROM ride_label_source WHERE kind IN ('actual_arrival','actual_departure')
), comparison_marks AS (
    SELECT session_id, departure_ms AS timestamp, 'actual_departure' AS kind, from_station_id AS station_id
    FROM stop_comparisons WHERE departure_ms IS NOT NULL
    UNION
    SELECT session_id, arrival_ms, 'actual_arrival', to_station_id
    FROM stop_comparisons WHERE arrival_ms IS NOT NULL
), all_marks AS (
    SELECT session_id, id, timestamp, kind, sequence, station_id, station_name, visit, key
    FROM observations
    UNION ALL
    SELECT c.session_id, '', c.timestamp, c.kind, NULL, c.station_id, NULL, NULL,
           'comparison-' || c.kind || '-' || CAST(c.station_id AS TEXT) || '-' || CAST(c.timestamp AS TEXT)
    FROM comparison_marks c WHERE NOT EXISTS (
        SELECT 1 FROM observations o WHERE o.session_id=c.session_id AND o.station_id=c.station_id
        AND o.kind=c.kind AND o.timestamp=c.timestamp
    )
), ranked AS (
    SELECT *, row_number() OVER (PARTITION BY session_id,key ORDER BY id) AS copy
    FROM all_marks
), neighbors AS (
    SELECT *, lag(kind) OVER chronology AS previous_kind,
           lag(station_id) OVER chronology AS previous_station,
           lag(COALESCE(visit,key)) OVER chronology AS previous_visit
    FROM ranked WHERE copy=1
    WINDOW chronology AS (PARTITION BY session_id ORDER BY timestamp,sequence NULLS FIRST,kind,key)
), inferred_visits AS (
    SELECT *, 'label/' || key AS label_id,
        'comparison-' || kind || '-' || CAST(station_id AS TEXT) || '-' || CAST(timestamp AS TEXT) AS comparison_key,
        'visit/' || COALESCE(visit,
        CASE WHEN kind='actual_departure' AND previous_kind='actual_arrival'
             AND previous_station=station_id THEN previous_visit END, key) AS visit_id
    FROM neighbors
), visit_edits AS (
    -- Delayed arrivals or observations may join several previously edited stops.
    -- Count each edit once even when both endpoints refer to the same target.
    SELECT DISTINCT v.session_id, v.visit_id, e.target, e.disabled, e.revision
    FROM inferred_visits v
    JOIN ride_label_edits e ON e.session_id=v.session_id
        AND e.target IN (v.visit_id, 'visit/' || v.key, 'visit/' || v.comparison_key)
), merged AS (
    -- Keep the existing visit target when edited, otherwise inherit an earlier one.
    -- Target selection is independent of exclusion. A merge invalidates old revisions.
    SELECT session_id, visit_id,
           COALESCE(MAX(CASE WHEN target=visit_id THEN target END), MAX(target)) AS edit_visit_id,
           MAX(disabled) AS excluded, CAST(SUM(revision) AS INTEGER) AS visit_revision
    FROM visit_edits GROUP BY session_id, visit_id
)
SELECT v.session_id, v.label_id, COALESCE(e.edit_visit_id,v.visit_id) AS visit_id,
    v.station_id, v.station_name, v.kind, v.timestamp, v.sequence,
    CASE WHEN c.target IS NOT NULL OR fallback.target IS NOT NULL OR EXISTS (
        SELECT 1 FROM ride_label_source undo WHERE undo.session_id=v.session_id
        AND undo.kind='cancel_actual' AND undo.target IN (v.label_id,'label/' || v.comparison_key)
    ) THEN 1 ELSE 0 END AS cancelled,
    COALESCE(e.excluded,0) AS excluded, COALESCE(e.visit_revision,0) AS visit_revision,
    'visit/' || v.key AS original_visit_id, 'visit/' || v.comparison_key AS comparison_visit_id
FROM inferred_visits v
LEFT JOIN ride_label_edits c ON c.session_id=v.session_id AND c.target=v.label_id
LEFT JOIN ride_label_edits fallback ON fallback.session_id=v.session_id AND fallback.target='label/' || v.comparison_key
LEFT JOIN merged e ON e.session_id=v.session_id AND e.visit_id=v.visit_id;
