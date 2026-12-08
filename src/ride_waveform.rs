use anyhow::ensure;
use async_graphql::{InputObject, Json, SimpleObject};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    domain::{Channel, Platform},
    storage::Storage,
};

#[derive(InputObject, SimpleObject, Serialize, Deserialize)]
#[graphql(input_name = "RideWaveformInput")]
pub struct RideWaveform {
    session_id: String,
    capture_id: String,
    sequence: i32,
    version: i32,
    timestamp: i64,
    #[graphql(name = "final")]
    is_final: bool,
    app_version: String,
    platform: Platform,
    channel: Channel,
    device: Option<String>,
    samples: Json<Vec<Value>>,
}

#[derive(InputObject)]
pub struct WaveformCursor {
    capture_id: String,
    sequence: i32,
}

fn valid_id(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 128
}

fn valid_motion(value: &Value) -> bool {
    value.as_object().is_some_and(|components| {
        components.iter().all(|(name, vector)| {
            let axes = match name.as_str() {
                "acceleration" | "accelerationIncludingGravity" => ["x", "y", "z", "timestamp"],
                "rotation" | "rotationRate" => ["alpha", "beta", "gamma", "timestamp"],
                _ => return false,
            };
            // Android can deliver one sensor before the others. Preserve omissions and nulls.
            vector.is_null()
                || vector.as_object().is_some_and(|values| {
                    values.iter().all(|(key, n)| {
                        axes.contains(&key.as_str()) && (n.is_number() || n.is_null())
                    })
                })
        })
    })
}

impl RideWaveform {
    fn payload(&self) -> anyhow::Result<String> {
        ensure!(
            valid_id(&self.capture_id) && valid_id(&self.session_id) && self.sequence >= 0,
            "invalid waveform key"
        );
        ensure!(
            self.version == 1
                && self.timestamp >= 0
                && !self.app_version.trim().is_empty()
                && self.channel == Channel::Canary
                && matches!(self.platform, Platform::Ios | Platform::Android),
            "invalid waveform source"
        );
        let samples = &self.samples.0;
        ensure!(
            samples.len() <= 256 && (!samples.is_empty() || self.is_final),
            "invalid waveform sample count"
        );
        for sample in samples {
            let row = sample
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("invalid sample"))?;
            ensure!(
                row.get(1).and_then(Value::as_u64).is_some(),
                "invalid sample time"
            );
            let valid = match row.first().and_then(Value::as_str) {
                Some("motion") => row.len() == 3 && valid_motion(&row[2]),
                Some("field") => {
                    row.len() == 6 && row[2..].iter().all(|v| v.is_number() || v.is_null())
                }
                Some("pressure") => {
                    row.len() == 4 && row[2..].iter().all(|v| v.is_number() || v.is_null())
                }
                _ => false,
            };
            ensure!(valid, "invalid waveform sample");
        }
        if let Some(sample) = samples.first() {
            ensure!(
                sample[1].as_i64() == Some(self.timestamp),
                "invalid waveform start time"
            );
        }
        let mut value = serde_json::to_value(self)?;
        value.sort_all_objects();
        let payload = serde_json::to_string(&value)?;
        // 256 motion callbacks fit even when all four three-axis vectors are present.
        ensure!(payload.len() <= 256 * 1024, "waveform batch too large");
        Ok(payload)
    }

    pub async fn store(&self, storage: &Storage) -> anyhow::Result<()> {
        let payload = self.payload()?;
        const INSERT: &str = "INSERT INTO ride_waveform_chunks(session_id,capture_id,sequence,timestamp_ms,payload)
            VALUES ($1,$2,$3,$4,$5) ON CONFLICT(session_id,capture_id,sequence) DO NOTHING RETURNING sequence";
        const MATCH: &str = "SELECT sequence FROM ride_waveform_chunks
            WHERE session_id=$1 AND capture_id=$2 AND sequence=$3 AND payload=$4";
        #[cfg(not(target_arch = "wasm32"))]
        let accepted = {
            let pool = storage.pool()?;
            let inserted = sqlx::query_scalar::<_, i32>(INSERT)
                .bind(&self.session_id)
                .bind(&self.capture_id)
                .bind(self.sequence)
                .bind(self.timestamp)
                .bind(&payload)
                .fetch_optional(pool)
                .await?;
            inserted.is_some()
                || sqlx::query_scalar::<_, i32>(MATCH)
                    .bind(&self.session_id)
                    .bind(&self.capture_id)
                    .bind(self.sequence)
                    .bind(&payload)
                    .fetch_optional(pool)
                    .await?
                    .is_some()
        };
        #[cfg(target_arch = "wasm32")]
        let accepted = {
            use serde_json::json;
            let inserted = storage
                .rows::<Value>(
                    INSERT,
                    json!([
                        self.session_id,
                        self.capture_id,
                        self.sequence,
                        self.timestamp,
                        payload
                    ]),
                )
                .await?;
            !inserted.is_empty()
                || !storage
                    .rows::<Value>(
                        MATCH,
                        json!([self.session_id, self.capture_id, self.sequence, payload]),
                    )
                    .await?
                    .is_empty()
        };
        ensure!(accepted, "conflicting waveform batch");
        Ok(())
    }
}

// Rows use integral milliseconds. Round both bounds up to preserve [from,to)
// when a caller supplies a fractional millisecond.
fn bounds(from: DateTime<Utc>, to: DateTime<Utc>) -> anyhow::Result<(i64, i64)> {
    ensure!(from < to, "invalid waveform time range");
    let ceil_ms = |t: DateTime<Utc>| {
        t.timestamp_millis() + i64::from(t.timestamp_subsec_nanos() % 1_000_000 != 0)
    };
    Ok((ceil_ms(from), ceil_ms(to)))
}

pub async fn history(
    storage: &Storage,
    session: &str,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    after: Option<WaveformCursor>,
    limit: i32,
) -> anyhow::Result<Vec<RideWaveform>> {
    ensure!(valid_id(session), "invalid waveform session or time range");
    ensure!(
        (1..=8).contains(&limit),
        "waveform page size must be between 1 and 8"
    );
    if let Some(cursor) = &after {
        ensure!(
            valid_id(&cursor.capture_id) && cursor.sequence >= 0,
            "invalid waveform cursor"
        );
    }
    let (capture, seq) = after.map_or((String::new(), -1), |cursor| {
        (cursor.capture_id, cursor.sequence)
    });
    const SQL: &str = "SELECT payload FROM ride_waveform_chunks WHERE session_id=$1
        AND timestamp_ms >= $2 AND timestamp_ms < $3 AND (capture_id,sequence) > ($4,$5)
        ORDER BY capture_id,sequence LIMIT $6";
    let (start, end) = bounds(from, to)?;
    #[cfg(not(target_arch = "wasm32"))]
    let payloads = sqlx::query_scalar::<_, String>(SQL)
        .bind(session)
        .bind(start)
        .bind(end)
        .bind(capture)
        .bind(seq)
        .bind(limit)
        .fetch_all(storage.pool()?)
        .await?;
    #[cfg(target_arch = "wasm32")]
    let payloads = {
        #[derive(Deserialize)]
        struct Row {
            payload: String,
        }
        storage
            .rows::<Row>(
                SQL,
                serde_json::json!([session, start, end, capture, seq, limit]),
            )
            .await?
            .into_iter()
            .map(|r| r.payload)
            .collect::<Vec<_>>()
    };
    payloads
        .into_iter()
        .map(|s| Ok(serde_json::from_str(&s)?))
        .collect()
}

#[derive(SimpleObject, Deserialize)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct RideWaveformCapture {
    session_id: String,
    capture_id: String,
    first_timestamp: i64,
    last_timestamp: i64,
    batch_count: i64,
}

#[derive(InputObject)]
pub struct WaveformCaptureCursor {
    first_timestamp: i64,
    session_id: String,
    capture_id: String,
}

/// Metadata only: a ride with no location fixes can still be found by its capture time.
pub async fn captures(
    storage: &Storage,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    after: Option<WaveformCaptureCursor>,
    limit: i32,
) -> anyhow::Result<Vec<RideWaveformCapture>> {
    let (start, end) = bounds(from, to)?;
    ensure!(
        (1..=101).contains(&limit),
        "capture limit must be between 1 and 101"
    );
    let (timestamp, session, capture) = match after {
        Some(cursor) => {
            ensure!(
                cursor.first_timestamp >= 0
                    && valid_id(&cursor.session_id)
                    && valid_id(&cursor.capture_id),
                "invalid waveform capture cursor"
            );
            (cursor.first_timestamp, cursor.session_id, cursor.capture_id)
        }
        None => (-1, String::new(), String::new()),
    };
    const SQL: &str = "SELECT session_id,capture_id,MIN(timestamp_ms) AS first_timestamp,
        MAX(timestamp_ms) AS last_timestamp,COUNT(*) AS batch_count FROM ride_waveform_chunks
        WHERE timestamp_ms >= $1 AND timestamp_ms < $2 GROUP BY session_id,capture_id
        HAVING (MIN(timestamp_ms),session_id,capture_id) > ($3,$4,$5)
        ORDER BY first_timestamp,session_id,capture_id LIMIT $6";
    #[cfg(not(target_arch = "wasm32"))]
    let rows = sqlx::query_as(SQL)
        .bind(start)
        .bind(end)
        .bind(timestamp)
        .bind(session)
        .bind(capture)
        .bind(limit)
        .fetch_all(storage.pool()?)
        .await?;
    #[cfg(target_arch = "wasm32")]
    let rows = storage
        .rows(
            SQL,
            serde_json::json!([start, end, timestamp, session, capture, limit]),
        )
        .await?;
    Ok(rows)
}
