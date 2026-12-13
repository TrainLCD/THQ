pub use crate::rows::*;
use crate::{
    domain::{OutgoingInteraction, OutgoingLocation, OutgoingLog},
    freeze::*,
    Bindings,
};
use chrono::{DateTime, Utc};
use send_wrapper::SendWrapper;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

#[derive(Clone)]
pub struct Storage(pub SendWrapper<Bindings>);

impl Storage {
    pub fn enabled(&self) -> bool {
        true
    }

    pub(crate) async fn rows<T: DeserializeOwned>(&self, sql: &str, params: Value) -> anyhow::Result<Vec<T>> {
        let params = params.to_string();
        let response = SendWrapper::new(self.0.query(sql, &params))
            .await
            .map_err(|_| anyhow::anyhow!("D1 query failed"))?;
        Ok(serde_json::from_str(
            &response
                .as_string()
                .ok_or_else(|| anyhow::anyhow!("invalid D1 response"))?,
        )?)
    }

    pub async fn store_location(&self, loc: &OutgoingLocation) -> anyhow::Result<()> {
        self.rows::<Value>(r#"INSERT INTO location_logs (id, session_id, device, state, station_id, line_id, segment_id, from_station_id, to_station_id, latitude, longitude, accuracy, speed, timestamp, battery_level, battery_state, app_version, platform, channel, location_timestamp_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20) ON CONFLICT (id) DO NOTHING"#, json!([
            &loc.id,
            &loc.session_id,
            &loc.device,
            loc.state.as_str(),
            loc.station_id,
            loc.line_id,
            &loc.segment_id,
            loc.from_station_id,
            loc.to_station_id,
            loc.coords.latitude,
            loc.coords.longitude,
            loc.coords.accuracy,
            loc.coords.speed,
            loc.timestamp,
            loc.battery_level,
            loc.battery_state,
            &loc.app_version,
            loc.platform.map(|p| p.as_str()),
            loc.channel.map(|c| c.as_str()),
            loc.coords.location_timestamp_ms
        ])).await.map(|_| ())
    }

    pub async fn store_log(&self, log: &OutgoingLog) -> anyhow::Result<()> {
        self.rows::<Value>(r#"INSERT INTO log_events (id, session_id, device, app_version, platform, channel, log_type, log_level, message, timestamp) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT (id) DO NOTHING"#, json!([
            &log.id,
            &log.session_id,
            &log.device,
            &log.app_version,
            log.platform.as_str(),
            log.channel.as_str(),
            log.log.r#type.as_str(),
            log.log.level.as_str(),
            &log.log.message,
            log.timestamp
        ])).await.map(|_| ())
    }

    pub async fn store_interaction(&self, event: &OutgoingInteraction) -> anyhow::Result<()> {
        self.rows::<Value>(r#"INSERT INTO interaction_events (id, session_id, device, app_version, platform, channel, properties, event_name, timestamp) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT (id) DO NOTHING"#, json!([
            &event.id,
            &event.session_id,
            &event.device,
            &event.app_version,
            event.platform.as_str(),
            event.channel.as_str(),
            event.properties.as_ref().map(serde_json::to_string).transpose()?,
            &event.event_name,
            event.timestamp
        ])).await.map(|_| ())
    }

    pub async fn fetch_log_events(
        &self,
        filter: &EventFilter,
        log_type: Option<&str>,
        level: Option<&str>,
    ) -> anyhow::Result<Vec<LogEventRow>> {
        self.rows(
            r#"SELECT id, session_id, device, app_version, platform, channel,
                   log_type, log_level, message, timestamp, recorded_at
            FROM log_events
            WHERE (?1 IS NULL OR session_id = ?1)
              AND (?2 IS NULL OR device = ?2)
              AND (?3 IS NULL OR timestamp >= ?3)
              AND (?4 IS NULL OR timestamp < ?4)
              AND (?5 IS NULL OR log_type = ?5)
              AND (?6 IS NULL OR log_level = ?6)
            ORDER BY timestamp DESC
            LIMIT ?7"#,
            json!([
                &filter.session_id,
                &filter.device,
                filter.from_ts,
                filter.to_ts,
                log_type,
                level,
                filter.limit
            ]),
        )
        .await
    }

    pub async fn fetch_interaction_events(
        &self,
        filter: &EventFilter,
        event_name: Option<&str>,
    ) -> anyhow::Result<Vec<InteractionEventRow>> {
        self.rows(
            r#"SELECT id, session_id, device, app_version, platform, channel,
                   event_name, properties, timestamp, recorded_at
            FROM interaction_events
            WHERE (?1 IS NULL OR session_id = ?1)
              AND (?2 IS NULL OR device = ?2)
              AND (?3 IS NULL OR timestamp >= ?3)
              AND (?4 IS NULL OR timestamp < ?4)
              AND (?5 IS NULL OR event_name = ?5)
            ORDER BY timestamp DESC
            LIMIT ?6"#,
            json!([
                &filter.session_id,
                &filter.device,
                filter.from_ts,
                filter.to_ts,
                event_name,
                filter.limit
            ]),
        )
        .await
    }

    pub async fn fetch_locations(
        &self,
        filter: &EventFilter,
        line_id: Option<i32>,
        state: Option<&str>,
    ) -> anyhow::Result<Vec<LocationEventRow>> {
        self.rows(
            r#"SELECT id, session_id, device, state, station_id, line_id,
                   segment_id, from_station_id, to_station_id,
                   latitude, longitude, accuracy, speed, location_timestamp_ms,
                   timestamp, battery_level, battery_state,
                   app_version, platform, channel, recorded_at
            FROM location_logs
            WHERE (?1 IS NULL OR session_id = ?1)
              AND (?2 IS NULL OR device = ?2)
              AND (?3 IS NULL OR timestamp >= ?3)
              AND (?4 IS NULL OR timestamp < ?4)
              AND (?5 IS NULL OR line_id = ?5)
              AND (?6 IS NULL OR state = ?6)
            ORDER BY timestamp DESC
            LIMIT ?7"#,
            json!([
                &filter.session_id,
                &filter.device,
                filter.from_ts,
                filter.to_ts,
                line_id,
                state,
                filter.limit
            ]),
        )
        .await
    }

    pub async fn fetch_line_accuracy(
        &self,
        line_id: i32,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        _unit: &str,
        bucket_seconds: i64,
        limit: i32,
    ) -> anyhow::Result<Vec<LineAccuracyBucketRow>> {
        // Rows have integer milliseconds; ceil preserves both half-open bounds.
        let bound = |t: DateTime<Utc>| {
            t.timestamp_millis() + i64::from(t.timestamp_subsec_nanos() % 1_000_000 != 0)
        };
        self.rows(
            include_str!("sql/accuracy.sql"),
            json!([bucket_seconds, line_id, bound(from), bound(to), limit]),
        )
        .await
    }

    async fn freezes<T: DeserializeOwned>(
        &self,
        tail: &str,
        f: &LocationFreezeQuery,
    ) -> anyhow::Result<Vec<T>> {
        let sql = format!("{}{}", include_str!("sql/common_cte.sql"), tail);
        self.rows(
            &sql,
            json!([
                f.from_ts,
                f.to_ts,
                f.session_id,
                f.line_id,
                f.segment_id,
                f.device,
                f.app_version,
                f.platform,
                f.channel,
                f.gap_threshold_ms,
                f.speed_threshold_kmh,
                i32::from(f.require_app_alive),
                f.limit
            ]),
        )
        .await
    }
    pub async fn fetch_location_freezes(
        &self,
        f: &LocationFreezeQuery,
    ) -> anyhow::Result<Vec<LocationFreezeRow>> {
        self.freezes(include_str!("sql/freezes_tail.sql"), f).await
    }
    pub async fn fetch_location_freeze_sessions(
        &self,
        f: &LocationFreezeQuery,
    ) -> anyhow::Result<Vec<LocationFreezeSessionRow>> {
        self.freezes(include_str!("sql/sessions_tail.sql"), f).await
    }
    pub async fn fetch_location_freeze_summary(
        &self,
        f: &LocationFreezeQuery,
    ) -> anyhow::Result<Vec<LocationFreezeSummaryRow>> {
        self.freezes(include_str!("sql/summary_tail.sql"), f).await
    }
}
