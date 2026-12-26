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

    let Properties(p) = properties.ok_or("missing ride guidance properties")?;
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
    if p.len() != common.len() + fields.len()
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
