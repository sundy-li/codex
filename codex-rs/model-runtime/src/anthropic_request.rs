use codex_api::ApiError;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseItem;
use codex_tools::JsonSchema;
use codex_tools::ToolSpec;
use serde_json::Value;
use serde_json::json;
use tracing::warn;

use crate::types::TurnRequest;

const DEFAULT_MAX_TOKENS: u32 = 8_192;

pub(crate) fn build_request_body(request: &TurnRequest) -> Result<Value, ApiError> {
    let mut system = Vec::new();
    if !request.instructions.is_empty() {
        system.push(json!({
            "type": "text",
            "text": request.instructions,
        }));
    }

    let mut messages = Vec::new();
    for item in &request.input {
        match item {
            ResponseItem::Message { role, content, .. } => match role.as_str() {
                "assistant" => push_message(
                    &mut messages,
                    "assistant",
                    content
                        .iter()
                        .filter_map(content_item_to_anthropic_text_block)
                        .collect(),
                ),
                "developer" | "system" => {
                    system.extend(
                        content
                            .iter()
                            .filter_map(content_item_to_anthropic_text_block),
                    );
                }
                _ => push_message(
                    &mut messages,
                    "user",
                    content
                        .iter()
                        .filter_map(content_item_to_anthropic_text_block)
                        .collect(),
                ),
            },
            ResponseItem::FunctionCall {
                call_id,
                name,
                arguments,
                ..
            } => push_message(
                &mut messages,
                "assistant",
                vec![json!({
                    "type": "tool_use",
                    "id": call_id,
                    "name": name,
                    "input": parse_json_string(arguments)?,
                })],
            ),
            ResponseItem::CustomToolCall {
                call_id,
                name,
                input,
                ..
            } => push_message(
                &mut messages,
                "assistant",
                vec![json!({
                    "type": "tool_use",
                    "id": call_id,
                    "name": name,
                    "input": {
                        "input": input,
                    },
                })],
            ),
            ResponseItem::FunctionCallOutput {
                call_id, output, ..
            } => push_message(
                &mut messages,
                "user",
                vec![json!({
                    "type": "tool_result",
                    "tool_use_id": call_id,
                    "content": tool_output_to_text(output),
                    "is_error": output.success == Some(false),
                })],
            ),
            ResponseItem::CustomToolCallOutput {
                call_id, output, ..
            } => push_message(
                &mut messages,
                "user",
                vec![json!({
                    "type": "tool_result",
                    "tool_use_id": call_id,
                    "content": tool_output_to_text(output),
                    "is_error": output.success == Some(false),
                })],
            ),
            _ => {}
        }
    }

    let tools = request
        .tools
        .iter()
        .filter_map(|tool| match tool_to_anthropic(tool) {
            Ok(tool) => tool.map(Ok),
            Err(err) => Some(Err(err)),
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(json!({
        "model": request.model.slug,
        "system": system,
        "messages": messages,
        "tools": tools,
        "max_tokens": DEFAULT_MAX_TOKENS,
        "stream": true,
    }))
}

fn content_item_to_anthropic_text_block(item: &ContentItem) -> Option<Value> {
    let text = match item {
        ContentItem::InputText { text } | ContentItem::OutputText { text } => text,
        ContentItem::InputImage { .. } => return None,
    };
    Some(json!({
        "type": "text",
        "text": text,
    }))
}

fn push_message(messages: &mut Vec<Value>, role: &str, content: Vec<Value>) {
    if content.is_empty() {
        return;
    }

    if let Some(last) = messages.last_mut()
        && last["role"] == role
        && let Some(existing) = last["content"].as_array_mut()
    {
        existing.extend(content);
        return;
    }

    messages.push(json!({
        "role": role,
        "content": content,
    }));
}

fn parse_json_string(value: &str) -> Result<Value, ApiError> {
    serde_json::from_str(value).map_err(|err| {
        ApiError::Stream(format!(
            "failed to parse function call arguments as JSON: {err}"
        ))
    })
}

fn tool_output_to_text(output: &codex_protocol::models::FunctionCallOutputPayload) -> String {
    output
        .text_content()
        .map(str::to_owned)
        .or_else(|| output.body.to_text())
        .unwrap_or_default()
}

fn tool_to_anthropic(tool: &ToolSpec) -> Result<Option<Value>, ApiError> {
    let (name, description, input_schema) = match tool {
        ToolSpec::Function(tool) => (
            tool.name.clone(),
            tool.description.clone(),
            serde_json::to_value(&tool.parameters),
        ),
        ToolSpec::Freeform(tool) => (
            tool.name.clone(),
            tool.description.clone(),
            serde_json::to_value(JsonSchema::object(
                [("input".to_string(), JsonSchema::string(None))]
                    .into_iter()
                    .collect(),
                Some(vec!["input".to_string()]),
                Some(false.into()),
            )),
        ),
        _ => {
            warn!(
                tool = tool.name(),
                "skipping unsupported anthropic tool definition"
            );
            return Ok(None);
        }
    };

    let input_schema = input_schema.map_err(|err| {
        ApiError::Stream(format!("failed to encode anthropic tool schema: {err}"))
    })?;
    Ok(Some(json!({
        "name": name,
        "description": description,
        "input_schema": input_schema,
    })))
}
