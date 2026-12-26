#![cfg(target_arch = "wasm32")]

#[path = "../../src/domain.rs"]
mod domain;
#[path = "../../src/freeze.rs"]
mod freeze;
#[path = "../../src/graphql.rs"]
mod graphql;
#[path = "../../src/imu_arrival.rs"]
mod imu_arrival;
#[path = "../../src/ride_guidance.rs"]
mod ride_guidance;
#[path = "../../src/ride_labels.rs"]
mod ride_labels;
#[path = "../../src/ride_waveform.rs"]
mod ride_waveform;
#[path = "../../src/rows.rs"]
mod rows;
#[path = "../../src/segment.rs"]
mod segment;
mod state;
#[path = "../../src/stop_comparison.rs"]
mod stop_comparison;
mod storage;

use graphql::{AppSchema, RequestAuth};
use send_wrapper::SendWrapper;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn log_error(message: &str);

    #[derive(Clone)]
    pub type Bindings;

    #[wasm_bindgen(method, catch)]
    async fn query(this: &Bindings, sql: &str, parameters: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn track(this: &Bindings, device: &str, cutoff: f64) -> Result<Option<String>, JsValue>;

    #[wasm_bindgen(method, catch, js_name = saveTrack)]
    fn save_track(
        this: &Bindings,
        device: &str,
        timestamp: f64,
        cutoff: f64,
        data: &str,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(method, catch)]
    fn notify(this: &Bindings, event_id: &str, kind: &str) -> Result<(), JsValue>;

    #[wasm_bindgen(method, catch)]
    fn publish(this: &Bindings, message: &str) -> Result<(), JsValue>;
}

#[wasm_bindgen]
pub struct Api(AppSchema);

#[wasm_bindgen]
impl Api {
    #[wasm_bindgen(constructor)]
    pub fn new(bindings: Bindings, ride_alerts: bool) -> Result<Api, JsError> {
        let topology = segment::LineTopology::read_csv(
            &include_bytes!("../../src/static/join.csv")[..],
            "embedded join.csv",
        )
        .map_err(|error| JsError::new(&error.to_string()))?;
        let bindings = SendWrapper::new(bindings);
        Ok(Api(graphql::build_schema(
            storage::Storage(bindings.clone()),
            Arc::new(state::TelemetryHub {
                bindings,
                ride_alerts,
            }),
            segment::SegmentEstimator::new(topology),
        )))
    }

    pub async fn execute(
        &self,
        request: String,
        events: bool,
        location: bool,
        observer: bool,
        editor: bool,
    ) -> Result<Option<String>, JsError> {
        let Ok(request) = serde_json::from_str::<async_graphql::Request>(&request) else {
            return Ok(None);
        };
        let response = self
            .0
            .execute(request.data(RequestAuth {
                can_send_events: events || location,
                can_send_location: location,
                can_read_events: observer,
                can_edit_labels: observer && editor,
            }))
            .await;
        Ok(Some(serde_json::to_string(&response)?))
    }
}
