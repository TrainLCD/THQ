, session_stats AS (
  SELECT s.session_id, s.device,
         s.eff_app_version, s.eff_platform, s.eff_channel,
         json_group_array(DISTINCT s.line_id ORDER BY s.line_id) FILTER (WHERE s.line_id IS NOT NULL) AS line_ids,
         MIN(s.timestamp) AS started_at,
         MAX(s.timestamp) AS ended_at,
         COUNT(*) AS location_count,
         MAX(s.speed) AS max_speed
  FROM scoped s
  GROUP BY s.session_id, s.device, s.eff_app_version, s.eff_platform, s.eff_channel
),
session_freezes AS (
  SELECT f.session_id, f.device, f.eff_app_version, f.eff_platform, f.eff_channel,
         COUNT(*) AS freeze_count,
         MAX(f.gap_ms) AS max_gap_ms,
         COALESCE(SUM(f.gap_ms), 0) AS total_gap_ms
  FROM freezes_alive f
  GROUP BY f.session_id, f.device, f.eff_app_version, f.eff_platform, f.eff_channel
)
SELECT s.session_id,
       s.device,
       s.line_ids,
       s.eff_app_version AS app_version,
       s.eff_platform    AS platform,
       s.eff_channel     AS channel,
       s.started_at,
       s.ended_at,
       s.location_count,
       s.max_speed,
       COALESCE(f.freeze_count, 0) AS freeze_count,
       f.max_gap_ms,
       COALESCE(f.total_gap_ms, 0) AS total_gap_ms
FROM session_stats s
LEFT JOIN session_freezes f ON f.session_id = s.session_id
  AND f.device = s.device
  AND f.eff_app_version IS NOT DISTINCT FROM s.eff_app_version
  AND f.eff_platform IS NOT DISTINCT FROM s.eff_platform
  AND f.eff_channel IS NOT DISTINCT FROM s.eff_channel
ORDER BY s.started_at DESC
LIMIT ?13
