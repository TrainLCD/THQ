CREATE VIEW ride_label_source AS
SELECT session_id, id, timestamp,
       properties->>'kind' AS kind,
       CASE WHEN json_type(properties,'$.sequence')='integer' THEN properties->>'sequence' END AS sequence,
       CASE WHEN json_type(properties,'$.stationId')='integer' THEN properties->>'stationId' END AS station_id,
       properties->>'stationName' AS station_name, properties->>'visitId' AS visit,
       properties->>'targetLabelId' AS target
FROM interaction_events
WHERE event_name='ride_observation' AND properties->>'kind' IN ('actual_arrival','actual_departure','cancel_actual');
