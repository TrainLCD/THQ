#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Deserialize))]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct LineAccuracyBucketRow {
    pub bucket_start: chrono::DateTime<chrono::Utc>,
    pub bucket_end: chrono::DateTime<chrono::Utc>,
    pub avg_accuracy: f64,
    pub p90_accuracy: f64,
    pub sample_count: i32,
    pub avg_speed: Option<f64>,
    pub max_speed: Option<f64>,
}

/// Common optional filters shared by the raw history queries. `None` fields
/// leave the corresponding column unfiltered.
pub struct EventFilter {
    pub session_id: Option<String>,
    pub device: Option<String>,
    /// Inclusive lower bound on the client-reported timestamp, unix millis.
    pub from_ts: Option<i64>,
    /// Exclusive upper bound on the client-reported timestamp, unix millis.
    pub to_ts: Option<i64>,
    pub limit: i32,
}

/// Raw row of the `log_events` table. Columns added by later migrations are
/// nullable because legacy rows predate them.
#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Deserialize))]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct LogEventRow {
    pub id: String,
    pub session_id: Option<String>,
    pub device: Option<String>,
    pub app_version: Option<String>,
    pub platform: Option<String>,
    pub channel: Option<String>,
    pub log_type: String,
    pub log_level: String,
    pub message: String,
    pub timestamp: i64,
    pub recorded_at: chrono::DateTime<chrono::Utc>,
}

/// Raw row of the `interaction_events` table.
#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Deserialize))]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct InteractionEventRow {
    pub id: String,
    pub session_id: Option<String>,
    pub device: Option<String>,
    pub app_version: Option<String>,
    pub platform: Option<String>,
    pub channel: Option<String>,
    pub event_name: String,
    pub properties: Option<serde_json::Value>,
    pub timestamp: i64,
    pub recorded_at: chrono::DateTime<chrono::Utc>,
}

/// Raw row of the `location_logs` table.
#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Deserialize))]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct LocationEventRow {
    pub id: String,
    pub session_id: Option<String>,
    pub device: String,
    pub state: String,
    pub station_id: Option<i32>,
    pub line_id: Option<i32>,
    pub segment_id: Option<String>,
    pub from_station_id: Option<i32>,
    pub to_station_id: Option<i32>,
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: Option<f64>,
    pub location_timestamp_ms: Option<i64>,
    pub speed: Option<f64>,
    pub timestamp: i64,
    pub battery_level: Option<f64>,
    pub battery_state: Option<i16>,
    /// Build metadata added by THQ#30; NULL on rows written before the
    /// column existed or by clients that do not send it yet.
    pub app_version: Option<String>,
    pub platform: Option<String>,
    pub channel: Option<String>,
    pub recorded_at: chrono::DateTime<chrono::Utc>,
}
