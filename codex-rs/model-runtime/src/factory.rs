use std::sync::Arc;

use codex_model_provider_info::ModelProviderInfo;
use codex_model_provider_info::WireApi;

use crate::anthropic::AnthropicTurnRuntime;
use crate::openai::OpenAiResponsesTurnRuntime;
use crate::runtime::ModelTurnRuntime;

pub type SharedModelTurnRuntime = Arc<dyn ModelTurnRuntime>;

pub fn create_model_turn_runtime(provider: &ModelProviderInfo) -> SharedModelTurnRuntime {
    match provider.wire_api {
        WireApi::Responses => Arc::new(OpenAiResponsesTurnRuntime),
        WireApi::Anthropic => Arc::new(AnthropicTurnRuntime),
    }
}
