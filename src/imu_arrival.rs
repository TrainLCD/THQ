use anyhow::ensure;
use async_graphql::{Enum, InputObject, SimpleObject};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    domain::{Channel, Platform},
    storage::Storage,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enum, Serialize, Deserialize)]
pub enum ImuArrivalOutcome {
    Running,
    Waiting,
    GapReset,
    StopDetected,
    BeforeArrivalWindow,
    ArrivalHeld,
    ArrivalApplied,
    DistanceArrivalHeld,
    DistanceArrivalApplied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enum, Serialize, Deserialize)]
pub enum ImuArrivalHoldReason {
    Moving,
    AutoMode,
    RouteChanged,
    ManualCorrection,
    FreshLocation,
    AmbiguousStop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enum, Serialize, Deserialize)]
pub enum ImuPhase {
    Waiting,
    Running,
    Stop,
}

#[derive(InputObject, SimpleObject, Serialize, Deserialize)]
#[graphql(input_name = "ImuClassifierObservationInput")]
pub struct ImuClassifierObservation {
    baseline: ImuPhase,
    magnetic: ImuPhase,
    guarded_restart: ImuPhase,
    stop_probability: Option<f64>,
    magnetic_observed: bool,
    magnetic_sd: Option<f64>,
    veto_evidence: Option<bool>,
    guarded_magnetic_veto: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enum, Serialize, Deserialize)]
pub enum BarometerStatus {
    Missing,
    Warming,
    Stale,
    Variable,
    Stable,
}

#[derive(InputObject, SimpleObject, Serialize, Deserialize)]
#[graphql(input_name = "ImuBarometerEvidenceInput")]
pub struct ImuBarometerEvidence {
    status: BarometerStatus,
    sample_sensor_ms: Option<f64>,
    pressure_hpa: Option<f64>,
    range_hpa: Option<f64>,
}

#[derive(InputObject, SimpleObject, Serialize, Deserialize)]
#[graphql(input_name = "ImuDecisionEvidenceInput")]
pub struct ImuDecisionEvidence {
    sensor_ms: f64,
    phase: ImuPhase,
    magnetic_guidance: bool,
    barometer: Option<ImuBarometerEvidence>,
    observation: Option<ImuClassifierObservation>,
}

#[derive(InputObject, SimpleObject, Serialize, Deserialize)]
#[graphql(
    input_name = "ImuArrivalDecisionInput",
    name = "ImuArrivalDecisionFields"
)]
pub struct ImuArrivalInput {
    event_id: String,
    session_id: String,
    stop_id: String,
    occurred_at: DateTime<Utc>,
    outcome: ImuArrivalOutcome,
    evidence: Option<ImuDecisionEvidence>,
    #[serde(alias = "extended_hold_reason")]
    hold_reason: Option<ImuArrivalHoldReason>,
    fix_speed_mps: Option<f64>,
    origin_station_id: Option<i32>,
    target_station_id: Option<i32>,
    eta_seconds: Option<f64>,
    elapsed_seconds: Option<f64>,
    fix_age_ms: Option<i64>,
    fix_accuracy_meters: Option<f64>,
    app_version: Option<String>,
    platform: Option<Platform>,
    channel: Option<Channel>,
}

#[derive(SimpleObject)]
pub struct ImuArrivalDecision {
    #[graphql(flatten)]
    input: ImuArrivalInput,
    recorded_at: DateTime<Utc>,
}

#[derive(Deserialize)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
struct Row {
    payload: String,
    recorded_at: String,
}

impl Row {
    fn decode(self) -> anyhow::Result<ImuArrivalDecision> {
        Ok(ImuArrivalDecision {
            input: serde_json::from_str(&self.payload)?,
            recorded_at: self.recorded_at.parse()?,
        })
    }
}

// Fixed precision keeps text ordering chronological on both stores.
fn timestamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

impl ImuArrivalInput {
    fn payload(&self) -> anyhow::Result<String> {
        if self.hold_reason != Some(ImuArrivalHoldReason::AmbiguousStop) {
            return Ok(serde_json::to_string(self)?);
        }
        // An older reader rejects the entire history on an unknown enum value.
        // Store this reason under an alias it ignores, leaving the event readable.
        let mut payload = serde_json::to_value(self)?;
        let reason = payload
            .as_object_mut()
            .and_then(|fields| fields.remove("hold_reason"))
            .ok_or_else(|| anyhow::anyhow!("missing hold reason"))?;
        payload["extended_hold_reason"] = reason;
        Ok(serde_json::to_string(&payload)?)
    }

    pub async fn store(self, storage: &Storage) -> anyhow::Result<ImuArrivalDecision> {
        for id in [&self.event_id, &self.stop_id, &self.session_id] {
            ensure!(!id.trim().is_empty(), "empty identifier");
        }
        ensure!(
            [
                self.eta_seconds,
                self.elapsed_seconds,
                self.fix_speed_mps,
                self.evidence
                    .as_ref()
                    .and_then(|e| e.observation.as_ref())
                    .and_then(|o| o.magnetic_sd),
                self.fix_accuracy_meters
            ]
            .into_iter()
            .flatten()
            .all(|n| n.is_finite() && n >= 0.0)
                && self.fix_age_ms.is_none_or(|n| n >= 0)
                && [self.origin_station_id, self.target_station_id]
                    .into_iter()
                    .flatten()
                    .all(|n| n >= 0),
            "negative or nonfinite value"
        );

        if let Some(evidence) = &self.evidence {
            ensure!(
                evidence.sensor_ms.is_finite() && evidence.sensor_ms >= 0.0,
                "negative or nonfinite value"
            );
            if let Some(b) = &evidence.barometer {
                let observed = !matches!(b.status, BarometerStatus::Missing);
                ensure!(
                    b.sample_sensor_ms.is_some() == observed
                        && b.pressure_hpa.is_some() == observed
                        && b.sample_sensor_ms
                            .is_none_or(|t| t.is_finite() && t >= 0.0 && t <= evidence.sensor_ms)
                        && b.pressure_hpa.is_none_or(|p| p.is_finite() && p > 0.0)
                        && b.range_hpa.is_none_or(|r| r.is_finite() && r >= 0.0)
                        && (!matches!(
                            b.status,
                            BarometerStatus::Stable | BarometerStatus::Variable
                        ) || b.range_hpa.is_some())
                        && (observed || b.range_hpa.is_none()),
                    "invalid barometer evidence"
                );
            }
            if let Some(p) = evidence
                .observation
                .as_ref()
                .and_then(|o| o.stop_probability)
            {
                ensure!((0.0..=1.0).contains(&p), "invalid stop probability");
            }
        }

        let occurred = timestamp(self.occurred_at);
        let recorded = timestamp(Utc::now());
        let payload = self.payload()?;
        const INSERT: &str =
            "INSERT INTO imu_arrival_decisions(session_id,event_id,occurred_at,recorded_at,payload)
            VALUES ($1,$2,$3,$4,$5) ON CONFLICT(session_id,event_id) DO NOTHING";
        const SELECT: &str = "SELECT payload,recorded_at FROM imu_arrival_decisions WHERE session_id=$1 AND event_id=$2";
        #[cfg(not(target_arch = "wasm32"))]
        let row = {
            let pool = storage.pool()?;
            sqlx::query(INSERT)
                .bind(&self.session_id)
                .bind(&self.event_id)
                .bind(occurred)
                .bind(recorded)
                .bind(payload)
                .execute(pool)
                .await?;
            sqlx::query_as::<_, Row>(SELECT)
                .bind(self.session_id)
                .bind(self.event_id)
                .fetch_one(pool)
                .await?
        };
        #[cfg(target_arch = "wasm32")]
        let row = {
            storage
                .rows::<serde_json::Value>(
                    INSERT,
                    serde_json::json!([
                        self.session_id,
                        self.event_id,
                        occurred,
                        recorded,
                        payload
                    ]),
                )
                .await?;
            storage
                .rows::<Row>(SELECT, serde_json::json!([self.session_id, self.event_id]))
                .await?
                .pop()
                .ok_or_else(|| anyhow::anyhow!("missing decision"))?
        };
        row.decode()
    }
}

pub async fn history(
    storage: &Storage,
    session: String,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    limit: i32,
) -> anyhow::Result<Vec<ImuArrivalDecision>> {
    ensure!(!session.trim().is_empty(), "empty sessionId");
    ensure!(
        from.zip(to).is_none_or(|(a, b)| a < b),
        "invalid time range"
    );
    let from = from.map(timestamp);
    let to = to.map(timestamp);
    const SQL: &str = "SELECT payload,recorded_at FROM imu_arrival_decisions WHERE session_id=$1
        AND (CAST($2 AS TEXT) IS NULL OR occurred_at >= $2)
        AND (CAST($3 AS TEXT) IS NULL OR occurred_at < $3)
        ORDER BY occurred_at DESC,event_id DESC LIMIT $4";
    #[cfg(not(target_arch = "wasm32"))]
    let rows = sqlx::query_as::<_, Row>(SQL)
        .bind(session)
        .bind(from)
        .bind(to)
        .bind(limit)
        .fetch_all(storage.pool()?)
        .await?;
    #[cfg(target_arch = "wasm32")]
    let rows = storage
        .rows::<Row>(SQL, serde_json::json!([session, from, to, limit]))
        .await?;
    rows.into_iter().map(Row::decode).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_stop_survives_a_round_trip_without_breaking_older_readers() {
        #[derive(Deserialize)]
        struct LegacyDecision {
            outcome: ImuArrivalOutcome,
            hold_reason: Option<String>,
            fix_speed_mps: Option<f64>,
        }
        let mut input: ImuArrivalInput = serde_json::from_str(
            r#"{"event_id":"a","session_id":"s","stop_id":"x","occurred_at":"2026-01-01T00:00:00Z","outcome":"ArrivalHeld","fix_speed_mps":0}"#,
        )
        .unwrap();
        for (reason, previous) in [
            (Some(ImuArrivalHoldReason::AmbiguousStop), None),
            (
                Some(ImuArrivalHoldReason::FreshLocation),
                Some("FreshLocation"),
            ),
            (None, None),
        ] {
            input.hold_reason = reason;
            let payload = input.payload().unwrap();
            let legacy: LegacyDecision = serde_json::from_str(&payload).unwrap();
            assert_eq!(legacy.outcome, ImuArrivalOutcome::ArrivalHeld);
            assert_eq!(legacy.hold_reason.as_deref(), previous);
            assert_eq!(legacy.fix_speed_mps, Some(0.0));
            let saved: ImuArrivalInput = serde_json::from_str(&payload).unwrap();
            assert_eq!(saved.hold_reason, reason);
        }
    }

    #[test]
    fn decodes_payload_saved_before_hold_diagnostics() {
        let row = Row {
            payload: r#"{"event_id":"a","session_id":"s","stop_id":"x","occurred_at":"2026-01-01T00:00:00Z","outcome":"ArrivalHeld"}"#.into(),
            recorded_at: "2026-01-01T00:00:01Z".into(),
        };
        let saved = row.decode().unwrap();
        assert_eq!(saved.input.outcome, ImuArrivalOutcome::ArrivalHeld);
        assert_eq!(saved.input.hold_reason, None);
        assert_eq!(saved.input.fix_speed_mps, None);
    }
}
