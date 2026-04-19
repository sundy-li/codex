use async_trait::async_trait;
use codex_api::ApiError;
use codex_api::Provider as ApiProvider;
use codex_api::Reasoning;
use codex_api::ReqwestTransport;
use codex_api::ResponsesApiRequest;
use codex_api::ResponsesClient;
use codex_api::ResponsesOptions;
use codex_api::SharedAuthProvider;
use codex_api::create_text_param_for_request;
use codex_login::default_client::build_reqwest_client;
use codex_model_provider::SharedModelProvider;
use codex_protocol::config_types::ReasoningSummary as ReasoningSummaryConfig;
use codex_protocol::config_types::ServiceTier;
use std::collections::HashMap;

use crate::runtime::ModelTurnRuntime;
use crate::types::RuntimeCapabilities;
use crate::types::RuntimeResponseStream;
use crate::types::TurnRequest;

pub(crate) struct OpenAiResponsesTurnRuntime;

#[async_trait]
impl ModelTurnRuntime for OpenAiResponsesTurnRuntime {
    fn capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities {
            supports_turn_streaming_websocket: true,
            supports_compaction: true,
            supports_memories: true,
            supports_realtime: true,
        }
    }

    async fn stream_turn(
        &self,
        _provider: SharedModelProvider,
        api_provider: ApiProvider,
        api_auth: SharedAuthProvider,
        request: TurnRequest,
    ) -> Result<RuntimeResponseStream, ApiError> {
        let client = ResponsesClient::new(
            ReqwestTransport::new(build_reqwest_client()),
            api_provider.clone(),
            api_auth,
        );
        let options = ResponsesOptions {
            conversation_id: Some(request.conversation_id.clone()),
            session_source: Some(request.session_source.clone()),
            extra_headers: request.extra_headers.clone(),
            compression: request.compression,
            turn_state: request.turn_state.clone(),
        };
        let response_stream = client
            .stream_request(build_responses_request(&api_provider, &request), options)
            .await?;
        Ok(Box::pin(response_stream))
    }
}

fn build_responses_request(provider: &ApiProvider, request: &TurnRequest) -> ResponsesApiRequest {
    let reasoning = if request.model.supports_reasoning_summaries {
        Some(Reasoning {
            effort: request
                .reasoning_effort
                .or(request.model.default_reasoning_level),
            summary: if request.reasoning_summary == ReasoningSummaryConfig::None {
                None
            } else {
                Some(request.reasoning_summary)
            },
        })
    } else {
        None
    };
    let include = if reasoning.is_some() {
        vec!["reasoning.encrypted_content".to_string()]
    } else {
        Vec::new()
    };
    let text = create_text_param_for_request(request.verbosity, &request.output_schema);
    let tools = codex_tools::create_tools_json_for_responses_api(&request.tools)
        .expect("tool serialization should succeed");
    ResponsesApiRequest {
        model: request.model.slug.clone(),
        instructions: request.instructions.clone(),
        input: request.input.clone(),
        tools,
        tool_choice: "auto".to_string(),
        parallel_tool_calls: request.parallel_tool_calls,
        reasoning,
        store: provider.is_azure_responses_endpoint(),
        stream: true,
        include,
        service_tier: request.service_tier.map(|tier| match tier {
            ServiceTier::Fast => "priority".to_string(),
            other => other.to_string(),
        }),
        prompt_cache_key: Some(request.conversation_id.clone()),
        text,
        client_metadata: Some(HashMap::from([(
            "x-codex-installation-id".to_string(),
            request.installation_id.clone(),
        )])),
    }
}

#[cfg(test)]
mod tests {
    use codex_api::Compression;
    use codex_api::Provider as ApiProvider;
    use codex_api::RetryConfig;
    use codex_protocol::config_types::Verbosity;
    use codex_protocol::openai_models::ModelInfo;
    use codex_protocol::protocol::SessionSource;
    use http::HeaderMap;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::OnceLock;
    use std::time::Duration;

    use super::*;

    #[test]
    fn build_responses_request_includes_reasoning_and_text_controls() {
        let provider = ApiProvider {
            name: "OpenAI".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            query_params: None,
            headers: HeaderMap::new(),
            retry: RetryConfig {
                max_attempts: 1,
                base_delay: Duration::from_millis(200),
                retry_429: false,
                retry_5xx: true,
                retry_transport: true,
            },
            stream_idle_timeout: Duration::from_secs(30),
        };
        let request = build_responses_request(&provider, &test_turn_request());

        assert_eq!(request.model, "gpt-5.4");
        assert!(request.reasoning.is_some());
        assert!(request.text.is_some());
        assert!(request.stream);
    }

    fn test_turn_request() -> TurnRequest {
        TurnRequest {
            model: serde_json::from_value::<ModelInfo>(json!({
                "slug": "gpt-5.4",
                "display_name": "gpt-5.4",
                "description": "desc",
                "default_reasoning_level": "medium",
                "supported_reasoning_levels": [
                    {"effort": "medium", "description": "medium"}
                ],
                "shell_type": "shell_command",
                "visibility": "list",
                "supported_in_api": true,
                "priority": 1,
                "upgrade": null,
                "base_instructions": "base instructions",
                "model_messages": null,
                "supports_reasoning_summaries": true,
                "default_reasoning_summary": "none",
                "support_verbosity": true,
                "default_verbosity": "low",
                "apply_patch_tool_type": null,
                "truncation_policy": {"mode": "bytes", "limit": 10000},
                "supports_parallel_tool_calls": true,
                "supports_image_detail_original": false,
                "context_window": 272000,
                "auto_compact_token_limit": null,
                "experimental_supported_tools": [],
                "supports_search_tool": true
            }))
            .expect("deserialize test model info"),
            instructions: "Be concise".to_string(),
            input: Vec::new(),
            tools: Vec::new(),
            parallel_tool_calls: true,
            output_schema: Some(json!({
                "type": "object",
                "properties": {
                    "answer": {"type": "string"}
                },
                "required": ["answer"],
                "additionalProperties": false
            })),
            reasoning_effort: None,
            reasoning_summary: ReasoningSummaryConfig::None,
            service_tier: Some(ServiceTier::Fast),
            verbosity: Some(Verbosity::Low),
            conversation_id: "conversation-123".to_string(),
            session_source: SessionSource::Cli,
            installation_id: "installation-123".to_string(),
            extra_headers: HeaderMap::new(),
            compression: Compression::None,
            turn_state: Some(Arc::new(OnceLock::new())),
        }
    }
}
