SELECT f.session_id,
       f.device,
       f.line_id,
       f.segment_id,
       f.from_station_id,
       f.to_station_id,
       f.eff_app_version AS app_version,
       f.eff_platform    AS platform,
       f.eff_channel     AS channel,
       f.timestamp       AS gap_start,
       f.next_timestamp  AS gap_end,
       f.gap_ms,
       f.speed           AS speed_before_gap,
       f.latitude        AS lat_before_gap,
       f.longitude       AS lon_before_gap,
       f.accuracy        AS accuracy_before_gap,
       f.next_latitude   AS lat_after_gap,
       f.next_longitude  AS lon_after_gap,
       f.next_accuracy   AS accuracy_after_gap,
       f.next_speed      AS speed_after_gap,
       f.alive_event_count
FROM freezes_alive f
ORDER BY f.timestamp DESC
LIMIT ?13
