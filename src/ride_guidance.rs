//! Only validate at ingestion. Historical properties, including older observations,
//! must remain readable through the ordinary interaction history.
use crate::domain::{Properties, PropertyValue as V};

type Check = Result<(), &'static str>;

fn text(value: &V) -> Option<&str> {
    match value {
        V::String(s) if !s.trim().is_empty() => Some(s),
        _ => None,
    }
}

fn count(value: &V) -> Option<u64> {
    match value {
        V::Number(n) => n.as_u64().filter(|n| *n <= 9_007_199_254_740_991),
        _ => None,
    }
}

fn measurement(value: &V) -> bool {
    matches!(value, V::Number(n) if n.as_f64().is_some_and(|v| v.is_finite() && v >= 0.0))
}

fn mode(value: &V) -> bool {
    matches!(text(value), Some("rust" | "typescript" | "compare"))
}

// Only schema paths, never arbitrary bridge keys, indices or differing values.
fn mismatch_field(value: &V) -> bool {
    matches!(
        text(value),
        Some(
            "result"
                | "unknown"
                | "state"
                | "state.epoch"
                | "state.route"
                | "state.route.direction"
                | "state.route.bound"
                | "state.route.bound.id"
                | "state.route.bound.index"
                | "state.route.trainType"
                | "state.route.trainGroup"
                | "state.position"
                | "state.position.id"
                | "state.position.index"
                | "state.arrived"
                | "state.approach"
                | "state.approach.id"
                | "state.approach.index"
                | "state.visit"
                | "state.visit.station"
                | "state.visit.station.id"
                | "state.visit.station.index"
                | "state.visit.origin"
                | "state.visit.origin.id"
                | "state.visit.origin.index"
                | "state.visit.timestamp"
                | "state.visit.source"
                | "state.departure"
                | "state.departure.target"
                | "state.departure.target.id"
                | "state.departure.target.index"
                | "state.departure.observedAt"
                | "state.departure.approaching"
                | "state.departure.ambiguous"
                | "state.manualAt"
                | "state.lastArrival"
                | "state.lastArrival.id"
                | "state.lastArrival.at"
                | "state.outside"
                | "state.outside.key"
                | "state.outside.timestamp"
                | "state.outside.distance"
                | "state.direction"
                | "state.direction.next"
                | "state.direction.previous"
                | "state.direction.nearest"
                | "state.direction.increases"
                | "state.direction.warning"
                | "state.notified"
                | "state.notified.approach"
                | "state.notified.arrival"
                | "state.notified.wrong"
                | "reason"
                | "notices"
                | "notices[]"
                | "notices[].kind"
                | "notices[].station"
                | "notices[].station.id"
                | "notices[].station.index"
                | "notices[].at"
                | "near"
                | "acceptFix"
                | "markEta"
                | "wakeAt"
                | "hold"
                | "nearest"
                | "nearest[]"
                | "current"
                | "recovered"
                | "[]"
                | "[].index"
                | "[].distance"
        )
    )
}

// IMU classification and distance integration precede the station engine.
// They share mode, but their counts are independent of station events.
const IMU_FIELDS: [&str; 10] = [
    "imuTrials",
    "imuEstimates",
    "imuDecisions",
    "imuTotalMs",
    "imuP95Ms",
    "imuDecisionP95Ms",
    "imuMatches",
    "imuMismatches",
    "imuBridgeErrors",
    "imuMismatchField",
];

fn validate_imu(Properties(p): &Properties) -> Check {
    let invalid = "invalid IMU measurements";
    if !IMU_FIELDS.iter().all(|key| p.contains_key(*key))
        || p.get("kind").and_then(text) != Some("summary")
        || p.get("source").and_then(text) != Some("live")
        || !p.get("mode").is_some_and(mode)
    {
        return Err(invalid);
    }
    let integer = |key: &str| count(&p[key]).ok_or(invalid);
    let trials = integer("imuTrials")?;
    let samples = trials + integer("imuEstimates")?;
    let decisions = integer("imuDecisions")?;
    let matches = integer("imuMatches")?;
    let mismatches = integer("imuMismatches")?;
    let errors = integer("imuBridgeErrors")?;
    let percentile = |key: &str, size| {
        if size == 0 {
            matches!(p[key], V::Null)
        } else {
            measurement(&p[key])
        }
    };
    let V::Number(total) = &p["imuTotalMs"] else {
        return Err(invalid);
    };
    if decisions > trials
        || matches > samples
        || !measurement(&p["imuTotalMs"])
        || (samples == 0 && total.as_f64() != Some(0.0))
        || !percentile("imuP95Ms", samples)
        || (!matches!(p["imuDecisionP95Ms"], V::Null) && !percentile("imuDecisionP95Ms", decisions))
        || matches!(&p["imuP95Ms"], V::Number(n) if n.as_f64() > total.as_f64())
        || (text(&p["mode"]) != Some("compare") && (matches != 0 || mismatches != 0))
        || (text(&p["mode"]) == Some("typescript") && errors != 0)
    {
        return Err(invalid);
    }
    // Never accept arbitrary native keys, coordinates, sensor values or error text.
    match (&p["imuMismatchField"], mismatches) {
        (V::Null, 0) => Ok(()),
        (field, n)
            if n > 0
                && matches!(
                    text(field),
                    Some(
                        "unknown"
                            | "result"
                            | "decision"
                            | "timeMs"
                            | "lastMotionTimeMs"
                            | "restartLookbackMs"
                            | "accelerationStartMs"
                            | "vibrationStartMs"
                            | "baseline"
                            | "magnetic"
                            | "guardedRestart"
                            | "stopProbability"
                            | "magneticSd"
                            | "vetoEvidence"
                            | "assistedPhase"
                            | "pressureReleaseConfirmed"
                            | "tunnelStop"
                            | "recoveryStopCandidate"
                            | "comparisonChanged"
                            | "resumedUnassisted"
                            | "pressureAssistEnabled"
                            | "barometer"
                            | "status"
                            | "sampleSensorMs"
                            | "pressureHpa"
                            | "rangeHpa"
                            | "brakeReleaseConfirmed"
                            | "guardedMagneticVeto"
                            | "phase"
                            | "reason"
                            | "distanceM"
                            | "imuDistanceM"
                            | "speedMps"
                            | "imuSpeedMps"
                            | "sigmaM"
                            | "elapsedSeconds"
                            | "arrivalCandidate"
                    )
                ) =>
        {
            Ok(())
        }
        _ => Err(invalid),
    }
}

// GPS runs in Rust even when the station and IMU publisher is TypeScript.
// Keep all nine fields optional as a group for older live summaries.
const RECOVERY: [[&str; 3]; 3] = [
    [
        "gpsRecoverySuccesses",
        "gpsRecoveryFailures",
        "gpsRecoveryTotalMs",
    ],
    [
        "guidanceRecoverySuccesses",
        "guidanceRecoveryFailures",
        "guidanceRecoveryTotalMs",
    ],
    [
        "imuRecoverySuccesses",
        "imuRecoveryFailures",
        "imuRecoveryTotalMs",
    ],
];

fn recovery_fields(Properties(p): &Properties) -> Result<usize, &'static str> {
    if !RECOVERY.iter().flatten().any(|key| p.contains_key(*key)) {
        return Ok(0);
    }
    let invalid = "invalid ride recovery measurements";
    if p.get("kind").and_then(text) != Some("summary")
        || p.get("source").and_then(text) != Some("live")
    {
        return Err(invalid);
    }
    for [success, failure, total] in RECOVERY {
        let attempts = p.get(success).and_then(count).ok_or(invalid)?
            + p.get(failure).and_then(count).ok_or(invalid)?;
        let ms = p.get(total).ok_or(invalid)?;
        if !measurement(ms)
            || (attempts == 0 && !matches!(ms, V::Number(n) if n.as_f64() == Some(0.0)))
            || (attempts > 0
                && success != "gpsRecoverySuccesses"
                && p.get("mode").and_then(text) != Some("rust"))
        {
            return Err(invalid);
        }
    }
    Ok(RECOVERY.iter().flatten().count())
}

pub fn validate(event: &str, properties: Option<&Properties>) -> Check {
    if event == "ride_observation" {
        if let Some(Properties(p)) = properties {
            let extra = ["runId", "windowIndex", "trigger", "latencyMs"];
            if extra.iter().any(|key| p.contains_key(*key)) {
                let get = |key: &str| p.get(key).unwrap_or(&V::Null);
                if !matches!(
                    text(get("kind")),
                    Some("display" | "notification" | "speech")
                ) || !(matches!((get("runId"), get("windowIndex")), (V::Null, V::Null))
                    || (text(get("runId")).is_some() && count(get("windowIndex")) > Some(0)))
                    || !(matches!(get("trigger"), V::Null)
                        || matches!(
                            text(get("trigger")),
                            Some("gps" | "imu" | "timer" | "manual" | "other")
                        ))
                    || !(matches!(get("latencyMs"), V::Null) || measurement(get("latencyMs")))
                {
                    return Err("invalid ride observation timing");
                }
            }
        }
        return Ok(());
    }
    if event != "ride_guidance" {
        return Ok(());
    }

    let properties = properties.ok_or("missing ride guidance properties")?;
    let Properties(p) = properties;
    // Nullable fields are still required in v1. Reject unrecognized fields
    // (in particular raw input, coordinates and exception messages).
    let common = [
        "version",
        "kind",
        "rideId",
        "routeRevision",
        "visitOrder",
        "osVersion",
        "transport",
        "runId",
        "sequence",
        "windowIndex",
    ];
    let summary = [
        "source",
        "mode",
        "inputSetId",
        "startedAtMs",
        "durationMs",
        "events",
        "queries",
        "notices",
        "totalMs",
        "p95Ms",
        "processCpuMs",
        "jsCpuMs",
        "energyValue",
        "energyUnit",
        "energyScope",
        "energyMethod",
        "final",
    ];
    let switch = ["fromMode", "toMode", "reason", "op"];
    let fields = match p.get("kind").and_then(text) {
        Some("summary") => summary.as_slice(),
        Some("switch") => switch.as_slice(),
        _ => return Err("invalid ride guidance kind"),
    };
    // Older v1 clients omit mismatchField. No other event can carry it.
    let extra = if let Some(field) = p.get("mismatchField") {
        if text(&p["kind"]) != Some("switch")
            || p.get("reason").and_then(text) != Some("mismatch")
            || p.get("op").and_then(text) == Some("imu")
            || !mismatch_field(field)
        {
            return Err("invalid ride guidance mismatch field");
        }
        1
    } else {
        0
    };
    // Older compare summaries have no breakdown. Never accept half a pair
    // or allow an unknown property to stand in for one of the four fields.
    let timings = [
        "rustTotalMs",
        "rustP95Ms",
        "typescriptTotalMs",
        "typescriptP95Ms",
    ];
    let has_timings = timings.iter().any(|key| p.contains_key(*key));
    if has_timings
        && (text(&p["kind"]) != Some("summary") || !timings.iter().all(|key| p.contains_key(*key)))
    {
        return Err("invalid ride guidance timing fields");
    }
    let extra = extra + if has_timings { timings.len() } else { 0 };
    let extra = if IMU_FIELDS.iter().any(|key| p.contains_key(*key)) {
        validate_imu(properties)?;
        extra + IMU_FIELDS.len()
    } else {
        extra
    };
    let extra = extra + recovery_fields(properties)?;
    if p.len() != common.len() + fields.len() + extra
        || !common.iter().chain(fields).all(|k| p.contains_key(*k))
    {
        return Err("invalid ride guidance fields");
    }
    let s = |key: &str| text(&p[key]);
    let null = |key: &str| matches!(p[key], V::Null);
    let int = |key: &str| count(&p[key]);
    if int("version") != Some(1)
        || !["rideId", "routeRevision", "visitOrder"]
            .iter()
            .all(|k| int(k).is_some())
        || !(null("osVersion") || s("osVersion").is_some())
        || !matches!(s("transport"), Some("rail" | "bus"))
        || s("runId").is_none()
        || int("sequence") <= Some(0)
        || int("windowIndex") <= Some(0)
    {
        return Err("invalid ride guidance context");
    }
    if s("kind") == Some("switch") {
        let automatic = s("toMode") == Some("typescript")
            && matches!(
                s("op"),
                Some(
                    "route"
                        | "imu"
                        | "end"
                        | "manual"
                        | "cancelNotice"
                        | "visit"
                        | "fix"
                        | "clock"
                        | "stop"
                        | "departure"
                        | "restart"
                        | "clearDeparture"
                        | "ambiguous"
                        | "eta"
                        | "direction"
                        | "visitFix"
                        | "recoveryScan"
                        | "rollback"
                        | "recovery"
                        | "approach"
                        | "progress"
                        | "stopFix"
                        | "nearestStop"
                        | "passed"
                        | "coverage"
                )
            );
        if mode(&p["fromMode"])
            && mode(&p["toMode"])
            && s("fromMode") != s("toMode")
            && match s("reason") {
                Some("manual") => null("op"),
                Some("bridge_error") => automatic,
                Some("mismatch") => automatic && s("fromMode") == Some("compare"),
                _ => false,
            }
        {
            return Ok(());
        }
        return Err("invalid ride guidance switch");
    }
    let energy = ["energyValue", "energyUnit", "energyScope", "energyMethod"];
    if !(energy.iter().all(|k| null(k))
        || measurement(&p["energyValue"])
            && matches!(s("energyUnit"), Some("mWh" | "mAh"))
            && matches!(s("energyScope"), Some("app" | "device" | "js_thread"))
            && matches!(s("energyMethod"), Some("measured" | "estimated")))
    {
        return Err("invalid ride guidance energy");
    }
    if !mode(&p["mode"])
        || !matches!(p["final"], V::Bool(_))
        || !match s("source") {
            Some("live") => null("inputSetId"),
            Some("replay") => {
                s("inputSetId").is_some()
                    && s("mode") != Some("compare")
                    && int("windowIndex") == Some(1)
                    && int("sequence") == Some(1)
                    && matches!(p["final"], V::Bool(true))
            }
            _ => false,
        }
        || !["startedAtMs", "events", "queries", "notices"]
            .iter()
            .all(|k| int(k).is_some())
        || int("queries") > int("events")
        || !measurement(&p["durationMs"])
        || (int("events") == Some(0) && !null("p95Ms"))
        || !["totalMs", "p95Ms", "processCpuMs", "jsCpuMs"]
            .iter()
            .all(|k| null(k) || measurement(&p[*k]))
    {
        return Err("invalid ride guidance summary");
    }
    if has_timings {
        let valid_pair = |total: &str, p95: &str| {
            let V::Number(sum) = &p[total] else {
                return false;
            };
            if int("events") == Some(0) {
                return sum.as_f64() == Some(0.0) && null(p95);
            }
            let V::Number(percentile) = &p[p95] else {
                return false;
            };
            measurement(&p[p95]) && measurement(&p[total]) && percentile.as_f64() <= sum.as_f64()
        };
        if s("source") != Some("live")
            || s("mode") != Some("compare")
            || !valid_pair("rustTotalMs", "rustP95Ms")
            || !valid_pair("typescriptTotalMs", "typescriptP95Ms")
        {
            return Err("invalid ride guidance comparison timings");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn accepts(event: &str, value: Value) -> bool {
        validate(event, Some(&serde_json::from_value(value).unwrap())).is_ok()
    }

    #[test]
    fn summary_requires_explicit_nullable_fields_and_consistent_measurements() {
        let summary = json!({
            "version":1,"kind":"summary","rideId":1,"routeRevision":1,"visitOrder":0,
            "transport":"bus","runId":"replay","sequence":1,"windowIndex":1,"osVersion":null,
            "source":"replay","mode":"rust","inputSetId":"record","startedAtMs":1,
            "durationMs":0,"events":0,"queries":0,"notices":0,"totalMs":0,"p95Ms":null,
            "processCpuMs":null,"jsCpuMs":0,"energyValue":0,"energyScope":"app",
            "energyUnit":"mWh","energyMethod":"measured","final":true
        });
        let valid = |p| accepts("ride_guidance", p);
        assert!(valid(summary.clone()));
        for (key, bad) in [
            ("version", json!(2)),
            ("rideId", json!(9007199254740992u64)),
            ("visitOrder", json!(-1)),
            ("sequence", json!(0)),
            ("windowIndex", json!(2)),
            ("runId", json!(" ")),
            ("source", json!("live")),
            ("inputSetId", Value::Null),
            ("mode", json!("compare")),
            ("final", json!(false)),
            ("durationMs", json!(-1)),
            ("queries", json!(1)),
            ("p95Ms", json!(0)),
            ("energyUnit", json!("Wh")),
            ("energyMethod", Value::Null),
            ("energyScope", json!("cpu")),
            ("jsCpuMs", json!("0")),
            ("latitude", json!(0)),
        ] {
            let mut p = summary.clone();
            p[key] = bad;
            assert!(!valid(p), "{key}");
        }
        let mut missing = summary;
        missing.as_object_mut().unwrap().remove("osVersion");
        assert!(!valid(missing));
    }

    #[test]
    fn recoveries_are_complete_live_only_and_distinct_from_legacy_zeros() {
        let mut p = json!({
            "version":1,"kind":"summary","rideId":1,"routeRevision":1,"visitOrder":0,
            "transport":"rail","runId":"r","sequence":1,"windowIndex":1,"osVersion":null,
            "source":"live","mode":"typescript","inputSetId":null,"startedAtMs":1,
            "durationMs":10,"events":0,"queries":0,"notices":0,"totalMs":0,"p95Ms":null,
            "processCpuMs":null,"jsCpuMs":null,"energyValue":null,"energyScope":null,
            "energyUnit":null,"energyMethod":null,"final":true
        });
        let valid = |p| accepts("ride_guidance", p);
        assert!(valid(p.clone()));
        for key in RECOVERY.iter().flatten() {
            p[*key] = json!(0);
        }
        assert!(valid(p.clone()));
        p["gpsRecoveryFailures"] = json!(1);
        p["gpsRecoveryTotalMs"] = json!(1.25);
        assert!(valid(p.clone()));
        p["imuRecoverySuccesses"] = json!(2);
        assert!(!valid(p.clone()));
        p["mode"] = json!("rust");
        assert!(valid(p.clone()));
        for key in RECOVERY.iter().flatten() {
            let mut missing = p.clone();
            missing.as_object_mut().unwrap().remove(*key);
            missing["nativeError"] = json!("secret");
            assert!(!valid(missing));
            for bad in [json!(-1), json!("1"), Value::Null] {
                let mut invalid = p.clone();
                invalid[*key] = bad;
                assert!(!valid(invalid));
            }
        }
        p["guidanceRecoveryTotalMs"] = json!(3);
        assert!(!valid(p.clone()));
        p["guidanceRecoveryFailures"] = json!(0.5);
        assert!(!valid(p.clone()));
        p["guidanceRecoveryFailures"] = json!(1);
        assert!(valid(p.clone()));
        p["source"] = json!("replay");
        p["inputSetId"] = json!("record");
        assert!(!valid(p));
    }

    #[test]
    fn live_timings_require_a_complete_pair_only_in_compare_mode() {
        let mut summary = json!({
            "version":1,"kind":"summary","rideId":1,"routeRevision":1,"visitOrder":0,
            "transport":"rail","runId":"r","sequence":1,"windowIndex":1,"osVersion":null,
            "source":"live","mode":"compare","inputSetId":null,"startedAtMs":1,
            "durationMs":10,"events":2,"queries":1,"notices":0,"totalMs":4,"p95Ms":3,
            "processCpuMs":null,"jsCpuMs":null,"energyValue":null,"energyScope":null,
            "energyUnit":null,"energyMethod":null,"final":true
        });
        let valid = |p| accepts("ride_guidance", p);
        assert!(valid(summary.clone()));
        let times =
            json!({"rustTotalMs":1.5,"rustP95Ms":1,"typescriptTotalMs":0,"typescriptP95Ms":0});
        summary
            .as_object_mut()
            .unwrap()
            .extend(times.as_object().unwrap().clone());
        assert!(valid(summary.clone()));
        for key in times.as_object().unwrap().keys() {
            let mut missing = summary.clone();
            missing.as_object_mut().unwrap().remove(key);
            missing["unknown"] = json!(1);
            assert!(!valid(missing));
            for bad in [json!(-1), json!("1"), json!(false), Value::Null] {
                let mut p = summary.clone();
                p[key] = bad;
                assert!(!valid(p), "{key}");
            }
        }
        for mode in ["rust", "typescript"] {
            let mut single = summary.clone();
            single["mode"] = json!(mode);
            assert!(!valid(single.clone()));
            single["source"] = json!("replay");
            single["inputSetId"] = json!("a");
            assert!(!valid(single));
        }
        summary["rustP95Ms"] = json!(2);
        assert!(!valid(summary.clone()));
        for key in ["events", "queries", "totalMs", "rustTotalMs"] {
            summary[key] = json!(0);
        }
        summary["p95Ms"] = Value::Null;
        summary["rustP95Ms"] = Value::Null;
        assert!(!valid(summary.clone()));
        summary["typescriptP95Ms"] = Value::Null;
        assert!(valid(summary.clone()));
        summary["typescriptTotalMs"] = json!(1);
        assert!(!valid(summary));
    }

    #[test]
    fn mismatch_path_is_optional_and_strictly_scoped() {
        let mut change = json!({
            "version":1,"kind":"switch","rideId":1,"routeRevision":1,"visitOrder":0,
            "transport":"rail","runId":"a","sequence":2,"windowIndex":1,"osVersion":"17",
            "fromMode":"compare","toMode":"typescript","reason":"mismatch","op":"fix"
        });
        assert!(accepts("ride_guidance", change.clone()));
        for bad in [
            json!(null),
            json!(7),
            json!(""),
            json!("latitude"),
            json!("state.position.id:1"),
            json!("notices[0].kind"),
        ] {
            change["mismatchField"] = bad;
            assert!(!accepts("ride_guidance", change.clone()));
        }
        for field in [
            "result",
            "unknown",
            "state.position.id",
            "notices[].kind",
            "[].distance",
        ] {
            change["mismatchField"] = json!(field);
            assert!(accepts("ride_guidance", change.clone()));
        }
        change["reason"] = json!("bridge_error");
        assert!(!accepts("ride_guidance", change.clone()));
        change["reason"] = json!("manual");
        change["op"] = json!(null);
        assert!(!accepts("ride_guidance", change));
    }

    #[test]
    fn switch_and_output_links() {
        let mut change = json!({
            "version":1,"kind":"switch","rideId":1,"routeRevision":1,"visitOrder":0,
            "transport":"rail","runId":"a","sequence":2,"windowIndex":1,"osVersion":"17",
            "fromMode":"rust","toMode":"typescript","reason":"manual","op":null
        });
        assert!(accepts("ride_guidance", change.clone()));
        change["op"] = json!("visitFix");
        assert!(!accepts("ride_guidance", change.clone()));
        change["reason"] = json!("bridge_error");
        assert!(accepts("ride_guidance", change.clone()));
        change["fromMode"] = json!("typescript");
        assert!(!accepts("ride_guidance", change));
        let observed = |p| accepts("ride_observation", p);
        assert!(observed(json!({"kind":"display"})));
        assert!(observed(
            json!({"kind":"speech","trigger":null,"latencyMs":null})
        ));
        assert!(!observed(json!({"kind":"visit","latencyMs":0})));
        assert!(!observed(json!({"kind":"display","runId":"a"})));
        assert!(!observed(
            json!({"kind":"notification","trigger":"undefined"})
        ));
        assert!(!observed(json!({"kind":"display","latencyMs":-1})));
    }
}
