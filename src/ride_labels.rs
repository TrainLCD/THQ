use crate::storage::Storage;
use anyhow::ensure;
use async_graphql::SimpleObject;
use serde::Deserialize;

#[derive(SimpleObject, Debug)]
pub struct RideLabel {
    label_id: String,
    visit_id: String,
    station_id: Option<i64>,
    station_name: Option<String>,
    kind: String,
    timestamp: i64,
    cancelled: bool,
    excluded: bool,
    visit_revision: i32,
}

impl RideLabel {
    pub fn eligible(&self) -> bool {
        !self.cancelled && !self.excluded
    }
}

#[derive(Deserialize)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
struct LabelRow {
    label_id: String,
    visit_id: String,
    station_id: Option<i64>,
    station_name: Option<String>,
    kind: String,
    timestamp: i64,
    cancelled: i32,
    excluded: i32,
    visit_revision: i32,
}

#[derive(Deserialize)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
struct Edit {
    target: String,
}

pub async fn history(storage: &Storage, session: &str) -> anyhow::Result<Vec<RideLabel>> {
    ensure!(!session.is_empty(), "session required");
    const SQL: &str = "SELECT label_id,visit_id,station_id,station_name,kind,timestamp,cancelled,excluded,visit_revision
        FROM ride_scoring_labels WHERE session_id=$1 ORDER BY timestamp,sequence NULLS FIRST,kind,label_id";
    #[cfg(not(target_arch = "wasm32"))]
    let rows = sqlx::query_as::<_, LabelRow>(SQL)
        .bind(session)
        .fetch_all(storage.pool()?)
        .await?;
    #[cfg(target_arch = "wasm32")]
    let rows = storage
        .rows::<LabelRow>(SQL, serde_json::json!([session]))
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| RideLabel {
            label_id: row.label_id,
            visit_id: row.visit_id,
            station_id: row.station_id,
            station_name: row.station_name,
            kind: row.kind,
            timestamp: row.timestamp,
            cancelled: row.cancelled != 0,
            excluded: row.excluded != 0,
            visit_revision: row.visit_revision,
        })
        .collect())
}

pub async fn edit(
    storage: &Storage,
    session: &str,
    target: &str,
    disabled: bool,
    revision: i32,
) -> anyhow::Result<()> {
    let labels = history(storage, session).await?;
    let current = labels
        .iter()
        .find_map(|l| {
            if l.visit_id == target {
                Some((l.visit_revision, l.excluded))
            } else if l.label_id == target && disabled {
                Some((i32::from(l.cancelled), l.cancelled))
            } else {
                None
            }
        })
        .ok_or_else(|| anyhow::anyhow!("unknown target or unsupported edit"))?;
    if current.1 == disabled {
        return Ok(());
    }
    ensure!(current.0 == revision, "stale revision");
    ensure!(revision < i32::MAX, "revision overflow");
    // The first edit creates a row. Later visit edits update all inherited targets
    // in one statement, including any exclusions hidden behind the chosen visit ID.
    let sql = if revision == 0 {
        "INSERT INTO ride_label_edits(session_id,target,revision,disabled)
         VALUES($1,$2,$3+1,$4) ON CONFLICT(session_id,target) DO NOTHING RETURNING target"
    } else {
        // Check the combined revision, then compare each stored revision as well
        // in case a concurrent PostgreSQL update acquired the row lock first.
        "WITH matched AS MATERIALIZED (
            SELECT DISTINCT e.target, e.revision FROM ride_label_edits e
            JOIN ride_scoring_labels l ON l.session_id=e.session_id
                AND e.target IN (l.visit_id, l.original_visit_id, l.comparison_visit_id)
            WHERE l.session_id=$1 AND l.visit_id=$2 AND l.visit_revision=$3
         )
         UPDATE ride_label_edits SET disabled=$4, revision=revision+1
         WHERE session_id=$1 AND (target,revision) IN (SELECT target,revision FROM matched)
           AND $3 <= 2147483647 - (SELECT count(*) FROM matched)
         RETURNING target"
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows = sqlx::query_as::<_, Edit>(sql)
        .bind(session)
        .bind(target)
        .bind(revision)
        .bind(i32::from(disabled))
        .fetch_all(storage.pool()?)
        .await?;
    #[cfg(target_arch = "wasm32")]
    let rows = storage
        .rows::<Edit>(
            sql,
            serde_json::json!([session, target, revision, i32::from(disabled)]),
        )
        .await?;
    ensure!(
        rows.iter().any(|row| row.target == target),
        "stale revision"
    );
    Ok(())
}
