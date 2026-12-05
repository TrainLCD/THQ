use crate::Bindings;
use send_wrapper::SendWrapper;

pub struct TelemetryHub(pub SendWrapper<Bindings>);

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

    pub fn notify_error(&self, event_id: &str) {
        if self.0.notify_error(event_id).is_err() {
            crate::log_error("Could not schedule Orca webhook");
        }
    }

    pub fn publish(&self, message: &str) {
        if self.0.publish(message).is_err() {
            crate::log_error("Telemetry persisted but WebSocket publication failed");
        }
    }
}
