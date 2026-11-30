, group_stats AS (
  SELECT s.line_id, s.segment_id, s.device,
         s.eff_app_version, s.eff_platform, s.eff_channel,
         MIN(s.from_station_id) AS from_station_id,
         MIN(s.to_station_id) AS to_station_id,
         COUNT(DISTINCT s.session_id) AS session_count,
         COUNT(*) AS location_count
  FROM scoped s
  GROUP BY s.line_id, s.segment_id, s.device, s.eff_app_version, s.eff_platform, s.eff_channel
),
group_freezes AS (
  SELECT f.line_id, f.segment_id, f.device,
         f.eff_app_version, f.eff_platform, f.eff_channel,
         COUNT(DISTINCT f.session_id) AS freeze_session_count,
         COUNT(*) AS freeze_count,
         MAX(f.gap_ms) AS max_gap_ms,
         COALESCE(SUM(f.gap_ms), 0) AS total_gap_ms
  FROM freezes_alive f
  GROUP BY f.line_id, f.segment_id, f.device, f.eff_app_version, f.eff_platform, f.eff_channel
)
SELECT g.line_id,
       g.segment_id,
       g.from_station_id,
       g.to_station_id,
       g.device,
       g.eff_app_version AS app_version,
       g.eff_platform    AS platform,
       g.eff_channel     AS channel,
       g.session_count,
       g.location_count,
       COALESCE(f.freeze_session_count, 0) AS freeze_session_count,
       COALESCE(f.freeze_count, 0) AS freeze_count,
       f.max_gap_ms,
       COALESCE(f.total_gap_ms, 0) AS total_gap_ms
FROM group_stats g
LEFT JOIN group_freezes f
       ON f.device = g.device
      AND f.line_id IS NOT DISTINCT FROM g.line_id
      AND f.segment_id IS NOT DISTINCT FROM g.segment_id
      AND f.eff_app_version IS NOT DISTINCT FROM g.eff_app_version
      AND f.eff_platform IS NOT DISTINCT FROM g.eff_platform
      AND f.eff_channel IS NOT DISTINCT FROM g.eff_channel
ORDER BY freeze_count DESC, session_count DESC
LIMIT ?13
