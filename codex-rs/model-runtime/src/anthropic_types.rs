use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct MessageStartEvent {
    pub(crate) message: Message,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Message {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) usage: Usage,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Usage {
    #[serde(default)]
    pub(crate) input_tokens: i64,
    #[serde(default)]
    pub(crate) output_tokens: i64,
    #[serde(default)]
    pub(crate) cache_read_input_tokens: i64,
    #[serde(default)]
    pub(crate) cache_creation_input_tokens: i64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ContentBlockStartEvent {
    pub(crate) index: usize,
    pub(crate) content_block: ContentBlock,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum ContentBlock {
    #[serde(rename = "text")]
    Text {
        #[serde(rename = "text")]
        _text: String,
    },
    #[serde(rename = "thinking")]
    Thinking {
        #[serde(rename = "thinking")]
        _thinking: String,
    },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: serde_json::Value,
    },
}

#[derive(Debug, Deserialize)]
pub(crate) struct ContentBlockDeltaEvent {
    pub(crate) index: usize,
    pub(crate) delta: ContentDelta,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
#[allow(clippy::enum_variant_names)]
pub(crate) enum ContentDelta {
    #[serde(rename = "text_delta")]
    TextDelta { text: String },
    #[serde(rename = "thinking_delta")]
    ThinkingDelta {
        #[serde(rename = "thinking")]
        _thinking: String,
    },
    #[serde(rename = "input_json_delta")]
    InputJsonDelta { partial_json: String },
    #[serde(rename = "signature_delta")]
    SignatureDelta {
        #[serde(rename = "signature")]
        _signature: String,
    },
}

#[derive(Debug, Deserialize)]
pub(crate) struct ContentBlockStopEvent {
    pub(crate) index: usize,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MessageDeltaEvent {
    #[serde(rename = "delta")]
    pub(crate) _delta: MessageDelta,
    #[serde(default)]
    pub(crate) usage: Usage,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageDelta {
    #[serde(rename = "stop_reason")]
    pub(crate) _stop_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ErrorEvent {
    #[serde(default)]
    pub(crate) error: ErrorBody,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ErrorBody {
    #[serde(default)]
    pub(crate) message: String,
    #[serde(default)]
    #[serde(rename = "type")]
    pub(crate) _type: Option<String>,
}
