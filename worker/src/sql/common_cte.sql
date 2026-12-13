WITH candidate_sessions AS (
  SELECT DISTINCT c.session_id
  FROM location_logs c
  WHERE c.session_id IS NOT NULL
    AND c.timestamp >= ?1 AND c.timestamp < ?2
    AND (?3 IS NULL OR c.session_id = ?3)
    AND (?4  IS NULL OR c.line_id = ?4)
    AND (?5 IS NULL OR c.segment_id = ?5)
    AND (?6 IS NULL OR c.device = ?6)
),
ordered AS (
  SELECT l.session_id, l.device, l.line_id, l.segment_id, l.from_station_id, l.to_station_id,
         l.latitude, l.longitude, l.accuracy, l.location_timestamp_ms, l.speed, l.timestamp,
         l.app_version, l.platform, l.channel,
         LEAD(l.timestamp) OVER w AS next_timestamp,
         LEAD(l.latitude)  OVER w AS next_latitude,
         LEAD(l.longitude) OVER w AS next_longitude,
         LEAD(l.location_timestamp_ms) OVER w AS next_location_timestamp_ms,
         LEAD(l.accuracy)  OVER w AS next_accuracy,
         LEAD(l.speed)     OVER w AS next_speed
  FROM location_logs l
  WHERE l.session_id IN (SELECT session_id FROM candidate_sessions)
    AND l.timestamp >= ?1
  WINDOW w AS (PARTITION BY l.session_id ORDER BY l.timestamp)
),
session_meta AS (
  SELECT * FROM (SELECT e.*, ROW_NUMBER() OVER (PARTITION BY e.session_id ORDER BY (e.app_version IS NULL), e.timestamp) AS preference
  FROM (
    SELECT session_id, app_version, platform, channel, timestamp FROM log_events
     WHERE session_id IN (SELECT session_id FROM candidate_sessions)
    UNION ALL
    SELECT session_id, app_version, platform, channel, timestamp FROM interaction_events
     WHERE session_id IN (SELECT session_id FROM candidate_sessions)
  ) e
  ) WHERE preference = 1
),
scoped AS (
  SELECT o.*,
         COALESCE(o.app_version, m.app_version) AS eff_app_version,
         COALESCE(o.platform,    m.platform)    AS eff_platform,
         COALESCE(o.channel,     m.channel)     AS eff_channel
  FROM ordered o LEFT JOIN session_meta m ON m.session_id = o.session_id
  WHERE o.timestamp < ?2
    AND (?4  IS NULL OR o.line_id = ?4)
    AND (?5 IS NULL OR o.segment_id = ?5)
    AND (?6 IS NULL OR o.device = ?6)
    AND (?7 IS NULL OR COALESCE(o.app_version, m.app_version) = ?7)
    AND (?8 IS NULL OR COALESCE(o.platform, m.platform) = ?8)
    AND (?9 IS NULL OR COALESCE(o.channel, m.channel) = ?9)
),
freezes AS (
  SELECT s.*, (s.next_timestamp - s.timestamp) AS gap_ms,
         (
           (SELECT COUNT(*) FROM log_events e
             WHERE e.session_id = s.session_id AND e.timestamp > s.timestamp AND e.timestamp < s.next_timestamp)
           +
           (SELECT COUNT(*) FROM interaction_events i
             WHERE i.session_id = s.session_id AND i.timestamp > s.timestamp AND i.timestamp < s.next_timestamp)
         ) AS alive_event_count
  FROM scoped s
  WHERE s.next_timestamp IS NOT NULL
    AND s.next_timestamp - s.timestamp > ?10
    AND s.speed IS NOT NULL AND s.speed > ?11
),
freezes_alive AS (
  SELECT * FROM freezes WHERE (NOT ?12) OR alive_event_count > 0
)
