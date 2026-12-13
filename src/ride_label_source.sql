CREATE OR REPLACE VIEW ride_label_source AS
SELECT session_id, id, timestamp,
       properties->>'kind' AS kind,
       CASE WHEN (properties->>'sequence') ~ '^[0-9]{1,16}$' THEN (properties->>'sequence')::bigint END AS sequence,
       CASE WHEN (properties->>'stationId') ~ '^[0-9]{1,16}$' THEN (properties->>'stationId')::bigint END AS station_id,
       properties->>'stationName' AS station_name, properties->>'visitId' AS visit,
       properties->>'targetLabelId' AS target
FROM interaction_events
WHERE event_name='ride_observation' AND properties->>'kind' IN ('actual_arrival','actual_departure','cancel_actual');
