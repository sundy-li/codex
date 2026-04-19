mod anthropic;
mod anthropic_request;
mod anthropic_sse;
mod anthropic_types;
mod factory;
mod openai;
mod runtime;
mod types;

pub use factory::SharedModelTurnRuntime;
pub use factory::create_model_turn_runtime;
pub use runtime::ModelTurnRuntime;
pub use types::RuntimeCapabilities;
pub use types::RuntimeResponseStream;
pub use types::TurnRequest;

#[cfg(test)]
mod tests {
    use codex_model_provider_info::ModelProviderInfo;
    use codex_model_provider_info::WireApi;
    use codex_protocol::config_types::ReasoningSummary;
    use codex_protocol::models::ContentItem;
    use codex_protocol::models::FunctionCallOutputPayload;
    use codex_protocol::models::ResponseItem;
    use codex_protocol::openai_models::ModelInfo;
    use codex_tools::FreeformTool;
    use codex_tools::FreeformToolFormat;
    use codex_tools::JsonSchema;
    use codex_tools::JsonSchemaPrimitiveType;
    use codex_tools::JsonSchemaType;
    use codex_tools::ResponsesApiTool;
    use codex_tools::ToolSpec;
    use serde_json::json;

    use crate::create_model_turn_runtime;
    use crate::types::TurnRequest;

    #[test]
    fn creates_anthropic_runtime_from_provider_info() {
        let provider = ModelProviderInfo {
            name: "Claude".to_string(),
            base_url: Some("https://codex.databend.cloud".to_string()),
            env_key: Some("ANTHROPIC_API_KEY".to_string()),
            env_key_instructions: None,
            experimental_bearer_token: None,
            auth: None,
            wire_api: WireApi::Anthropic,
            models: None,
            query_params: None,
            http_headers: None,
            env_http_headers: None,
            request_max_retries: None,
            stream_max_retries: None,
            stream_idle_timeout_ms: None,
            websocket_connect_timeout_ms: None,
            requires_openai_auth: false,
            supports_websockets: false,
        };

        let runtime = create_model_turn_runtime(&provider);
        assert!(!runtime.capabilities().supports_turn_streaming_websocket);
    }

    #[test]
    fn builds_anthropic_request_body_from_turn_request() {
        let request = test_turn_request();

        let body = crate::anthropic_request::build_request_body(&request)
            .expect("anthropic request should serialize");

        assert_eq!(body["model"], json!("claude-sonnet-4-7"));
        assert_eq!(body["stream"], json!(true));
        assert_eq!(
            body["system"],
            json!([{
                "type": "text",
                "text": "You are concise.",
            }])
        );
        assert_eq!(
            body["messages"],
            json!([
                {
                    "role": "user",
                    "content": [{"type": "text", "text": "hello"}],
                },
                {
                    "role": "assistant",
                    "content": [
                        {"type": "text", "text": "working"},
                        {"type": "tool_use", "id": "call-1", "name": "apply_patch", "input": {"input": "*** Begin Patch\n"}},
                    ],
                },
                {
                    "role": "user",
                    "content": [{
                        "type": "tool_result",
                        "tool_use_id": "call-1",
                        "content": "done",
                        "is_error": false,
                    }],
                }
            ])
        );
        assert_eq!(
            body["tools"],
            json!([
                {
                    "name": "exec",
                    "description": "Run a command",
                    "input_schema": {
                        "type": "object",
                        "properties": {
                            "cmd": {"type": "string"},
                        },
                        "required": ["cmd"],
                        "additionalProperties": false,
                    },
                },
                {
                    "name": "apply_patch",
                    "description": "Patch files",
                    "input_schema": {
                        "type": "object",
                        "properties": {
                            "input": {"type": "string"},
                        },
                        "required": ["input"],
                        "additionalProperties": false,
                    },
                }
            ])
        );
    }

    #[test]
    fn anthropic_sse_translates_text_and_tool_use_events() {
        let mut state = crate::anthropic_sse::AnthropicStreamState::new("claude-sonnet-4-7");
        let mut actual = Vec::new();

        actual.extend(
            state
                .apply(
                    "message_start",
                    r#"{"message":{"id":"msg_1","usage":{"input_tokens":11}}}"#,
                )
                .expect("message_start"),
        );
        actual.extend(
            state
                .apply(
                    "content_block_start",
                    r#"{"index":0,"content_block":{"type":"text","text":""}}"#,
                )
                .expect("text start"),
        );
        actual.extend(
            state
                .apply(
                    "content_block_delta",
                    r#"{"index":0,"delta":{"type":"text_delta","text":"Hello"}}"#,
                )
                .expect("text delta"),
        );
        actual.extend(
            state
                .apply("content_block_stop", r#"{"index":0}"#)
                .expect("text stop"),
        );
        actual.extend(
            state
                .apply(
                    "content_block_start",
                    r#"{"index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"exec","input":{}}}"#,
                )
                .expect("tool start"),
        );
        actual.extend(
            state
                .apply(
                    "content_block_delta",
                    r#"{"index":1,"delta":{"type":"input_json_delta","partial_json":"{\"cmd\":\"ls\"}"}}"#,
                )
                .expect("tool delta"),
        );
        actual.extend(
            state
                .apply("content_block_stop", r#"{"index":1}"#)
                .expect("tool stop"),
        );
        actual.extend(
            state
                .apply(
                    "message_delta",
                    r#"{"delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":7}}"#,
                )
                .expect("message delta"),
        );
        actual.extend(state.apply("message_stop", r#"{}"#).expect("message stop"));

        assert_eq!(actual.len(), 8);
        assert!(matches!(
            actual.first(),
            Some(codex_api::ResponseEvent::Created)
        ));
        assert!(matches!(
            actual.get(1),
            Some(codex_api::ResponseEvent::OutputItemAdded(ResponseItem::Message {
                id,
                role,
                content,
                ..
            })) if id.as_deref() == Some("anthropic-message-0")
                && role == "assistant"
                && matches!(content.as_slice(), [ContentItem::OutputText { text }] if text.is_empty())
        ));
        assert!(matches!(
            actual.get(2),
            Some(codex_api::ResponseEvent::OutputTextDelta(delta)) if delta == "Hello"
        ));
        assert!(matches!(
            actual.get(3),
            Some(codex_api::ResponseEvent::OutputItemDone(ResponseItem::Message {
                id,
                role,
                content,
                ..
            })) if id.as_deref() == Some("anthropic-message-0")
                && role == "assistant"
                && matches!(content.as_slice(), [ContentItem::OutputText { text }] if text == "Hello")
        ));
        assert!(matches!(
            actual.get(4),
            Some(codex_api::ResponseEvent::OutputItemAdded(ResponseItem::CustomToolCall {
                id,
                status,
                call_id,
                name,
                input,
            })) if id.as_deref() == Some("toolu_1")
                && status.as_deref() == Some("in_progress")
                && call_id == "toolu_1"
                && name == "exec"
                && input.is_empty()
        ));
        assert!(matches!(
            actual.get(5),
            Some(codex_api::ResponseEvent::ToolCallInputDelta {
                item_id,
                call_id,
                delta,
            }) if item_id == "toolu_1"
                && call_id.as_deref() == Some("toolu_1")
                && delta == "{\"cmd\":\"ls\"}"
        ));
        assert!(matches!(
            actual.get(6),
            Some(codex_api::ResponseEvent::OutputItemDone(ResponseItem::CustomToolCall {
                id,
                status,
                call_id,
                name,
                input,
            })) if id.as_deref() == Some("toolu_1")
                && status.as_deref() == Some("completed")
                && call_id == "toolu_1"
                && name == "exec"
                && input == "{\"cmd\":\"ls\"}"
        ));
        assert!(matches!(
            actual.get(7),
            Some(codex_api::ResponseEvent::Completed {
                response_id,
                token_usage: Some(codex_protocol::protocol::TokenUsage {
                    input_tokens,
                    cached_input_tokens,
                    output_tokens,
                    reasoning_output_tokens,
                    total_tokens,
                }),
            }) if response_id == "msg_1"
                && *input_tokens == 11
                && *cached_input_tokens == 0
                && *output_tokens == 7
                && *reasoning_output_tokens == 0
                && *total_tokens == 18
        ));
    }

    fn test_turn_request() -> TurnRequest {
        TurnRequest {
            model: serde_json::from_value::<ModelInfo>(json!({
                "slug": "claude-sonnet-4-7",
                "display_name": "claude-sonnet-4-7",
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
                "supports_reasoning_summaries": false,
                "default_reasoning_summary": "none",
                "support_verbosity": false,
                "default_verbosity": "low",
                "apply_patch_tool_type": null,
                "truncation_policy": {"mode": "bytes", "limit": 10000},
                "supports_parallel_tool_calls": true,
                "supports_image_detail_original": false,
                "context_window": 200000,
                "auto_compact_token_limit": null,
                "experimental_supported_tools": [],
                "supports_search_tool": true
            }))
            .expect("deserialize test model info"),
            instructions: "You are concise.".to_string(),
            input: vec![
                ResponseItem::Message {
                    id: None,
                    role: "user".to_string(),
                    content: vec![ContentItem::InputText {
                        text: "hello".to_string(),
                    }],
                    end_turn: None,
                    phase: None,
                },
                ResponseItem::Message {
                    id: Some("assistant-1".to_string()),
                    role: "assistant".to_string(),
                    content: vec![ContentItem::OutputText {
                        text: "working".to_string(),
                    }],
                    end_turn: None,
                    phase: None,
                },
                ResponseItem::CustomToolCall {
                    id: Some("call-1".to_string()),
                    status: Some("completed".to_string()),
                    call_id: "call-1".to_string(),
                    name: "apply_patch".to_string(),
                    input: "*** Begin Patch\n".to_string(),
                },
                ResponseItem::CustomToolCallOutput {
                    call_id: "call-1".to_string(),
                    name: Some("apply_patch".to_string()),
                    output: FunctionCallOutputPayload::from_text("done".to_string()),
                },
            ],
            tools: vec![
                ToolSpec::Function(ResponsesApiTool {
                    name: "exec".to_string(),
                    description: "Run a command".to_string(),
                    strict: false,
                    defer_loading: None,
                    parameters: JsonSchema::object(
                        [(
                            "cmd".to_string(),
                            JsonSchema {
                                schema_type: Some(JsonSchemaType::Single(
                                    JsonSchemaPrimitiveType::String,
                                )),
                                ..JsonSchema::default()
                            },
                        )]
                        .into_iter()
                        .collect(),
                        Some(vec!["cmd".to_string()]),
                        Some(false.into()),
                    ),
                    output_schema: None,
                }),
                ToolSpec::Freeform(FreeformTool {
                    name: "apply_patch".to_string(),
                    description: "Patch files".to_string(),
                    format: FreeformToolFormat {
                        r#type: "grammar".to_string(),
                        syntax: "lark".to_string(),
                        definition: "patch".to_string(),
                    },
                }),
            ],
            parallel_tool_calls: true,
            output_schema: None,
            reasoning_effort: None,
            reasoning_summary: ReasoningSummary::None,
            service_tier: None,
            verbosity: None,
            conversation_id: "conversation-123".to_string(),
            session_source: codex_protocol::protocol::SessionSource::Cli,
            installation_id: "installation-123".to_string(),
            extra_headers: http::HeaderMap::new(),
            compression: codex_api::Compression::None,
            turn_state: None,
        }
    }
}
