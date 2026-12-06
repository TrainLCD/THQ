use crate::Bindings;
use send_wrapper::SendWrapper;

pub struct TelemetryHub {
    pub bindings: SendWrapper<Bindings>,
    pub ride_alerts: bool,
}

impl TelemetryHub {
    pub async fn deliver(
        &self,
        message: String,
        persist: impl std::future::Future<Output = anyhow::Result<()>>,
    ) -> anyhow::Result<()> {
        persist.await?;
        self.publish(&message);
        Ok(())
    }

    pub fn notify(&self, event_id: &str, kind: &str) {
        if self.bindings.notify(event_id, kind).is_err() {
            crate::log_error("Could not schedule Orca webhook");
        }
    }

    pub fn publish(&self, message: &str) {
        if self.bindings.publish(message).is_err() {
            crate::log_error("Telemetry persisted but WebSocket publication failed");
        }
    }
}
