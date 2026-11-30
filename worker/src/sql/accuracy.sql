WITH samples AS (
    SELECT (timestamp - ((timestamp % (?1 * 1000) + ?1 * 1000) % (?1 * 1000))) / 1000 AS bucket, accuracy, speed
    FROM location_logs
    WHERE line_id = ?2 AND timestamp >= ?3 AND timestamp < ?4 AND accuracy IS NOT NULL
), ranked AS (
    SELECT *, row_number() OVER (PARTITION BY bucket ORDER BY accuracy) - 1 AS rank,
           count(*) OVER (PARTITION BY bucket) AS n
    FROM samples
)
SELECT strftime('%Y-%m-%dT%H:%M:%SZ', bucket, 'unixepoch') AS bucket_start,
       strftime('%Y-%m-%dT%H:%M:%SZ', bucket + ?1, 'unixepoch') AS bucket_end,
       avg(accuracy) AS avg_accuracy,
       sum(CASE WHEN rank = (9*(n-1))/10 THEN accuracy*(10-(9*(n-1))%10)/10.0 ELSE 0 END
         + CASE WHEN rank = (9*(n-1))/10+1 THEN accuracy*((9*(n-1))%10)/10.0 ELSE 0 END) AS p90_accuracy,
       count(*) AS sample_count, avg(speed) AS avg_speed, max(speed) AS max_speed
FROM ranked GROUP BY bucket ORDER BY bucket LIMIT ?5
