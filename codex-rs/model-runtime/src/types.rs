use codex_api::ApiError;
use codex_api::Compression;
use codex_api::ResponseEvent;
use codex_protocol::config_types::ReasoningSummary as ReasoningSummaryConfig;
use codex_protocol::config_types::ServiceTier;
use codex_protocol::config_types::Verbosity as VerbosityConfig;
use codex_protocol::models::ResponseItem;
use codex_protocol::openai_models::ModelInfo;
use codex_protocol::openai_models::ReasoningEffort as ReasoningEffortConfig;
use codex_protocol::protocol::SessionSource;
use codex_tools::ToolSpec;
use futures::Stream;
use http::HeaderMap;
use serde_json::Value;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::OnceLock;

pub type RuntimeResponseStream =
    Pin<Box<dyn Stream<Item = std::result::Result<ResponseEvent, ApiError>> + Send>>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeCapabilities {
    pub supports_turn_streaming_websocket: bool,
    pub supports_compaction: bool,
    pub supports_memories: bool,
    pub supports_realtime: bool,
}

#[derive(Debug, Clone)]
pub struct TurnRequest {
    pub model: ModelInfo,
    pub instructions: String,
    pub input: Vec<ResponseItem>,
    pub tools: Vec<ToolSpec>,
    pub parallel_tool_calls: bool,
    pub output_schema: Option<Value>,
    pub reasoning_effort: Option<ReasoningEffortConfig>,
    pub reasoning_summary: ReasoningSummaryConfig,
    pub service_tier: Option<ServiceTier>,
    pub verbosity: Option<VerbosityConfig>,
    pub conversation_id: String,
    pub session_source: SessionSource,
    pub installation_id: String,
    pub extra_headers: HeaderMap,
    pub compression: Compression,
    pub turn_state: Option<Arc<OnceLock<String>>>,
}
