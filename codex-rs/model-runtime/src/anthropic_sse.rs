use std::collections::BTreeMap;

use codex_api::ApiError;
use codex_api::ResponseEvent;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseItem;
use codex_protocol::protocol::TokenUsage;

use crate::anthropic_types::ContentBlock;
use crate::anthropic_types::ContentBlockDeltaEvent;
use crate::anthropic_types::ContentBlockStartEvent;
use crate::anthropic_types::ContentBlockStopEvent;
use crate::anthropic_types::ContentDelta;
use crate::anthropic_types::ErrorEvent;
use crate::anthropic_types::MessageDeltaEvent;
use crate::anthropic_types::MessageStartEvent;
use crate::anthropic_types::Usage;

pub(crate) struct AnthropicStreamState {
    response_id: Option<String>,
    usage: Usage,
    blocks: BTreeMap<usize, BlockState>,
}

impl AnthropicStreamState {
    pub(crate) fn new(_model: &str) -> Self {
        Self {
            response_id: None,
            usage: Usage::default(),
            blocks: BTreeMap::new(),
        }
    }

    pub(crate) fn apply(
        &mut self,
        event_type: &str,
        data: &str,
    ) -> Result<Vec<ResponseEvent>, ApiError> {
        match event_type {
            "message_start" => {
                let event: MessageStartEvent = parse_event(data, event_type)?;
                self.response_id = Some(event.message.id);
                self.usage = event.message.usage;
                Ok(vec![ResponseEvent::Created])
            }
            "content_block_start" => {
                let event: ContentBlockStartEvent = parse_event(data, event_type)?;
                match event.content_block {
                    ContentBlock::Text { _text: text } => {
                        let item_id = format!("anthropic-message-{}", event.index);
                        self.blocks.insert(
                            event.index,
                            BlockState::Text {
                                item_id: item_id.clone(),
                                text,
                            },
                        );
                        Ok(vec![ResponseEvent::OutputItemAdded(
                            ResponseItem::Message {
                                id: Some(item_id),
                                role: "assistant".to_string(),
                                content: vec![ContentItem::OutputText {
                                    text: String::new(),
                                }],
                                end_turn: None,
                                phase: None,
                            },
                        )])
                    }
                    ContentBlock::ToolUse { id, name, input } => {
                        let input = if input.is_null() || input == serde_json::json!({}) {
                            String::new()
                        } else {
                            serde_json::to_string(&input).map_err(|err| {
                                ApiError::Stream(format!(
                                    "failed to serialize anthropic tool_use input: {err}"
                                ))
                            })?
                        };
                        self.blocks.insert(
                            event.index,
                            BlockState::ToolUse {
                                item_id: id.clone(),
                                call_id: id.clone(),
                                name: name.clone(),
                                input: input.clone(),
                            },
                        );
                        Ok(vec![ResponseEvent::OutputItemAdded(
                            ResponseItem::CustomToolCall {
                                id: Some(id.clone()),
                                status: Some("in_progress".to_string()),
                                call_id: id,
                                name,
                                input,
                            },
                        )])
                    }
                    ContentBlock::Thinking { .. } => {
                        self.blocks.insert(event.index, BlockState::Thinking);
                        Ok(Vec::new())
                    }
                }
            }
            "content_block_delta" => {
                let event: ContentBlockDeltaEvent = parse_event(data, event_type)?;
                match event.delta {
                    ContentDelta::TextDelta { text } => {
                        let Some(BlockState::Text { text: current, .. }) =
                            self.blocks.get_mut(&event.index)
                        else {
                            return Ok(Vec::new());
                        };
                        current.push_str(&text);
                        Ok(vec![ResponseEvent::OutputTextDelta(text)])
                    }
                    ContentDelta::InputJsonDelta { partial_json } => {
                        let Some(BlockState::ToolUse {
                            item_id,
                            call_id,
                            input,
                            ..
                        }) = self.blocks.get_mut(&event.index)
                        else {
                            return Ok(Vec::new());
                        };
                        input.push_str(&partial_json);
                        Ok(vec![ResponseEvent::ToolCallInputDelta {
                            item_id: item_id.clone(),
                            call_id: Some(call_id.clone()),
                            delta: partial_json,
                        }])
                    }
                    ContentDelta::ThinkingDelta { _thinking: _ }
                    | ContentDelta::SignatureDelta { _signature: _ } => Ok(Vec::new()),
                }
            }
            "content_block_stop" => {
                let event: ContentBlockStopEvent = parse_event(data, event_type)?;
                let Some(block) = self.blocks.remove(&event.index) else {
                    return Ok(Vec::new());
                };
                match block {
                    BlockState::Text { item_id, text } => {
                        Ok(vec![ResponseEvent::OutputItemDone(ResponseItem::Message {
                            id: Some(item_id),
                            role: "assistant".to_string(),
                            content: vec![ContentItem::OutputText { text }],
                            end_turn: None,
                            phase: None,
                        })])
                    }
                    BlockState::ToolUse {
                        item_id,
                        call_id,
                        name,
                        input,
                    } => {
                        if !input.is_empty() {
                            let _: serde_json::Value =
                                serde_json::from_str(&input).map_err(|err| {
                                    ApiError::Stream(format!(
                                        "failed to parse anthropic tool_use input JSON: {err}"
                                    ))
                                })?;
                        }
                        Ok(vec![ResponseEvent::OutputItemDone(
                            ResponseItem::CustomToolCall {
                                id: Some(item_id),
                                status: Some("completed".to_string()),
                                call_id,
                                name,
                                input,
                            },
                        )])
                    }
                    BlockState::Thinking => Ok(Vec::new()),
                }
            }
            "message_delta" => {
                let event: MessageDeltaEvent = parse_event(data, event_type)?;
                self.usage.output_tokens = event.usage.output_tokens;
                if event.usage.cache_creation_input_tokens != 0 {
                    self.usage.cache_creation_input_tokens =
                        event.usage.cache_creation_input_tokens;
                }
                if event.usage.cache_read_input_tokens != 0 {
                    self.usage.cache_read_input_tokens = event.usage.cache_read_input_tokens;
                }
                Ok(Vec::new())
            }
            "message_stop" => {
                let Some(response_id) = self.response_id.clone() else {
                    return Err(ApiError::Stream(
                        "anthropic stream ended before message_start".to_string(),
                    ));
                };
                let token_usage = TokenUsage {
                    input_tokens: self.usage.input_tokens,
                    cached_input_tokens: self.usage.cache_read_input_tokens,
                    output_tokens: self.usage.output_tokens,
                    reasoning_output_tokens: 0,
                    total_tokens: self.usage.input_tokens + self.usage.output_tokens,
                };
                Ok(vec![ResponseEvent::Completed {
                    response_id,
                    token_usage: Some(token_usage),
                }])
            }
            "ping" => Ok(Vec::new()),
            "error" => {
                let event: ErrorEvent = parse_event(data, event_type)?;
                let message = if event.error.message.is_empty() {
                    "anthropic stream error".to_string()
                } else {
                    event.error.message
                };
                Err(ApiError::Stream(message))
            }
            _ => Ok(Vec::new()),
        }
    }
}

#[derive(Debug)]
enum BlockState {
    Text {
        item_id: String,
        text: String,
    },
    ToolUse {
        item_id: String,
        call_id: String,
        name: String,
        input: String,
    },
    Thinking,
}

fn parse_event<T>(data: &str, event_type: &str) -> Result<T, ApiError>
where
    T: serde::de::DeserializeOwned,
{
    serde_json::from_str(data)
        .map_err(|err| ApiError::Stream(format!("failed to parse anthropic {event_type}: {err}")))
}
