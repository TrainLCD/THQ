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
        self.0
            .publish(&message)
            .map_err(|_| anyhow::anyhow!("failed to publish telemetry"))
    }
}
