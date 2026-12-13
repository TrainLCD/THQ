CREATE VIEW ride_label_source AS
SELECT session_id, id, timestamp,
       properties->>'kind' AS kind,
       CASE WHEN json_type(properties,'$.sequence') IN ('integer','text')
                 AND length(properties->>'sequence') BETWEEN 1 AND 16
                 AND (properties->>'sequence') NOT GLOB '*[^0-9]*'
            THEN CAST(properties->>'sequence' AS INTEGER) END AS sequence,
       CASE WHEN json_type(properties,'$.stationId') IN ('integer','text')
                 AND length(properties->>'stationId') BETWEEN 1 AND 16
                 AND (properties->>'stationId') NOT GLOB '*[^0-9]*'
            THEN CAST(properties->>'stationId' AS INTEGER) END AS station_id,
       properties->>'stationName' AS station_name, properties->>'visitId' AS visit,
       properties->>'targetLabelId' AS target
FROM interaction_events
WHERE event_name='ride_observation' AND properties->>'kind' IN ('actual_arrival','actual_departure','cancel_actual');
