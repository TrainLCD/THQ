use crate::storage::Storage;
use anyhow::ensure;
use async_graphql::{InputObject, SimpleObject};

use crate::domain::Platform;

#[derive(InputObject)]
pub struct StopComparisonInput {
    session_id: String,
    segment_index: i32,
    from_station_id: i32,
    to_station_id: i32,
    app_version: String,
    platform: Platform,
    os_version: String,
    with_magnetic: Vec<i64>,
    without_magnetic: Vec<i64>,
    magnetic_missing: bool,
    magnetic_fallback: bool,
    departure_ms: Option<i64>,
    arrival_ms: Option<i64>,
}

impl StopComparisonInput {
    pub async fn store(mut self, storage: &Storage) -> anyhow::Result<()> {
        ensure!(!self.session_id.trim().is_empty(), "sessionId is required");
        ensure!(self.segment_index >= 0, "segmentIndex must be non-negative");
        ensure!(
            !self.app_version.trim().is_empty(),
            "appVersion is required"
        );
        ensure!(!self.os_version.trim().is_empty(), "osVersion is required");
        if let (Some(departure), Some(arrival)) = (self.departure_ms, self.arrival_ms) {
            ensure!(departure < arrival, "departureMs must precede arrivalMs");
        }
        ensure!(
            self.with_magnetic
                .iter()
                .chain(&self.without_magnetic)
                .chain(&self.departure_ms)
                .chain(&self.arrival_ms)
                .all(|t| (0..=9_007_199_254_740_991).contains(t)),
            "times must be non-negative safe integers in milliseconds"
        );
        self.with_magnetic.sort_unstable();
        self.without_magnetic.sort_unstable();
        self.persist(storage).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn persist(self, storage: &Storage) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO stop_comparisons
             (session_id, segment_index, from_station_id, to_station_id, app_version, platform,
              os_version, with_magnetic, without_magnetic, magnetic_missing, magnetic_fallback,
              departure_ms, arrival_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
             ON CONFLICT (session_id, segment_index) DO NOTHING",
        )
        .bind(self.session_id)
        .bind(self.segment_index)
        .bind(self.from_station_id)
        .bind(self.to_station_id)
        .bind(self.app_version)
        .bind(self.platform.as_str())
        .bind(self.os_version)
        .bind(self.with_magnetic)
        .bind(self.without_magnetic)
        .bind(self.magnetic_missing)
        .bind(self.magnetic_fallback)
        .bind(self.departure_ms)
        .bind(self.arrival_ms)
        .execute(storage.pool()?)
        .await?;
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    async fn persist(self, storage: &Storage) -> anyhow::Result<()> {
        storage
            .rows::<serde_json::Value>(
                "INSERT INTO stop_comparisons
             (session_id, segment_index, from_station_id, to_station_id, app_version, platform,
              os_version, with_magnetic, without_magnetic, magnetic_missing, magnetic_fallback,
              departure_ms, arrival_ms)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT (session_id, segment_index) DO NOTHING",
                serde_json::json!([
                    self.session_id,
                    self.segment_index,
                    self.from_station_id,
                    self.to_station_id,
                    self.app_version,
                    self.platform.as_str(),
                    self.os_version,
                    serde_json::to_string(&self.with_magnetic)?,
                    serde_json::to_string(&self.without_magnetic)?,
                    i32::from(self.magnetic_missing),
                    i32::from(self.magnetic_fallback),
                    self.departure_ms,
                    self.arrival_ms
                ]),
            )
            .await?;
        Ok(())
    }
}

#[derive(SimpleObject)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
#[cfg_attr(target_arch = "wasm32", derive(serde::Deserialize))]
pub struct StopComparisonSummary {
    rides: i64,
    total_segments: i64,
    disagreement_segments: i64,
    magnetic_missing_segments: i64,
    magnetic_fallback_segments: i64,
    labeled_segments: i64,
    resolved_false_stops: i64,
    introduced_false_stops: i64,
    target_arrivals: i64,
    detected_with_magnetic: i64,
    detected_without_magnetic: i64,
}

impl Storage {
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn stop_comparison_summary(
        &self,
        ids: Option<Vec<String>>,
    ) -> anyhow::Result<StopComparisonSummary> {
        Ok(sqlx::query_as(include_str!("stop_comparison_summary.sql"))
            .bind(ids)
            .fetch_one(self.pool()?)
            .await?)
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn stop_comparison_summary(
        &self,
        ids: Option<Vec<String>>,
    ) -> anyhow::Result<StopComparisonSummary> {
        let ids = ids.map(|ids| serde_json::to_string(&ids)).transpose()?;
        self.rows(
            include_str!("../worker/src/sql/stop_comparison_summary.sql"),
            serde_json::json!([ids]),
        )
        .await?
        .pop()
        .ok_or_else(|| anyhow::anyhow!("missing stop comparison summary"))
    }
}
