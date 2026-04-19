use async_trait::async_trait;
use codex_api::Provider as ApiProvider;
use codex_api::SharedAuthProvider;
use codex_model_provider::SharedModelProvider;

use crate::types::RuntimeCapabilities;
use crate::types::RuntimeResponseStream;
use crate::types::TurnRequest;

/// Executes one model turn for a configured provider/runtime pair.
#[async_trait]
pub trait ModelTurnRuntime: Send + Sync {
    /// Describes which provider-specific features are available.
    fn capabilities(&self) -> RuntimeCapabilities;

    /// Streams a single turn request and returns unified response events.
    async fn stream_turn(
        &self,
        provider: SharedModelProvider,
        api_provider: ApiProvider,
        api_auth: SharedAuthProvider,
        request: TurnRequest,
    ) -> Result<RuntimeResponseStream, codex_api::ApiError>;
}
