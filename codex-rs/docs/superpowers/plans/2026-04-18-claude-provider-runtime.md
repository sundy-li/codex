# Claude Provider Runtime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add Claude/Anthropic support for the main interactive turn-streaming path by introducing a provider runtime trait and routing both OpenAI Responses and Anthropic Messages through a unified runtime layer.

**Architecture:** Keep `codex-model-provider` responsible for provider metadata and auth resolution, add a new `codex-model-runtime` crate for turn-streaming runtime selection and execution, and update `codex-core` to delegate only the main turn stream through that abstraction while leaving compaction, memories, realtime, and websocket-specific OpenAI paths outside the new trait.

**Tech Stack:** Rust workspace crates, `tokio`, `futures`, `reqwest`, `serde`, existing `codex-api` Responses clients, Anthropic SSE over HTTP, existing `ResponseEvent` / `ResponseStream` types from `codex-api` and `codex-core`.

---

### Task 1: Extend Provider Config to Recognize Anthropic

**Files:**
- Modify: `Cargo.toml`
- Modify: `model-provider-info/src/lib.rs`
- Modify: `model-provider-info/src/model_provider_info_tests.rs`
- Modify: `core/src/client.rs`

- [ ] **Step 1: Write the failing config tests for `wire_api = "anthropic"`**

Add tests in `model-provider-info/src/model_provider_info_tests.rs` for:

```rust
#[test]
fn test_deserialize_anthropic_model_provider_toml() {
    let toml = r#"
name = "Claude"
base_url = "https://codex.databend.cloud"
env_key = "ANTHROPIC_API_KEY"
wire_api = "anthropic"
"#;

    let provider: ModelProviderInfo = toml::from_str(toml).expect("provider should deserialize");

    assert_eq!(
        provider,
        ModelProviderInfo {
            name: "Claude".to_string(),
            base_url: Some("https://codex.databend.cloud".into()),
            env_key: Some("ANTHROPIC_API_KEY".into()),
            env_key_instructions: None,
            experimental_bearer_token: None,
            auth: None,
            wire_api: WireApi::Anthropic,
            query_params: None,
            http_headers: None,
            env_http_headers: None,
            request_max_retries: None,
            stream_max_retries: None,
            stream_idle_timeout_ms: None,
            websocket_connect_timeout_ms: None,
            requires_openai_auth: false,
            supports_websockets: false,
        }
    );
}
```

Add a second failure-oriented test asserting `"anthropic"` appears in the accepted `WireApi` variants rather than triggering the current unknown-variant error.

- [ ] **Step 2: Run the provider-info tests to verify they fail**

Run: `cargo test -p codex-model-provider-info`

Expected: FAIL with an unknown variant error for `"anthropic"` and/or a missing `WireApi::Anthropic` compile error in the test code.

- [ ] **Step 3: Implement the enum and parsing changes**

Update `model-provider-info/src/lib.rs` so `WireApi` becomes:

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WireApi {
    /// The Responses API exposed by OpenAI at `/v1/responses`.
    #[default]
    Responses,
    /// Anthropic Messages API style streaming over `/v1/messages`.
    Anthropic,
}

impl fmt::Display for WireApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Responses => "responses",
            Self::Anthropic => "anthropic",
        };
        f.write_str(value)
    }
}

impl<'de> Deserialize<'de> for WireApi {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "responses" => Ok(Self::Responses),
            "anthropic" => Ok(Self::Anthropic),
            "chat" => Err(serde::de::Error::custom(CHAT_WIRE_API_REMOVED_ERROR)),
            _ => Err(serde::de::Error::unknown_variant(
                &value,
                &["responses", "anthropic"],
            )),
        }
    }
}
```

Update the `core/src/client.rs` `match wire_api` site to remain exhaustive by adding a compile-only `WireApi::Anthropic => unreachable!("anthropic runtime not integrated yet")` arm in this task. Replace that arm in Task 4 once the Anthropic runtime is wired.

Add the new workspace member entry in `Cargo.toml` now so subsequent tasks can compile incrementally.

- [ ] **Step 4: Run the provider-info tests to verify they pass**

Run: `cargo test -p codex-model-provider-info`

Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml model-provider-info/src/lib.rs model-provider-info/src/model_provider_info_tests.rs core/src/client.rs
git commit -m "feat: add anthropic wire api config"
```

### Task 2: Create the `codex-model-runtime` Crate and Neutral Turn Types

**Files:**
- Create: `model-runtime/Cargo.toml`
- Create: `model-runtime/BUILD.bazel`
- Create: `model-runtime/src/lib.rs`
- Create: `model-runtime/src/types.rs`
- Create: `model-runtime/src/factory.rs`
- Create: `model-runtime/src/runtime.rs`
- Modify: `Cargo.toml`

- [ ] **Step 1: Write the failing crate-integration test**

Add a test module in `model-runtime/src/lib.rs` that compiles only once the public API exists:

```rust
#[cfg(test)]
mod tests {
    use codex_model_provider_info::ModelProviderInfo;
    use codex_model_provider_info::WireApi;

    use crate::factory::create_model_turn_runtime;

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
        assert_eq!(runtime.capabilities().supports_turn_streaming_websocket, false);
    }
}
```

- [ ] **Step 2: Run the new crate tests to verify they fail**

Run: `cargo test -p codex-model-runtime`

Expected: FAIL because the crate does not exist yet.

- [ ] **Step 3: Create the crate, runtime trait, and neutral request types**

Create `model-runtime/Cargo.toml` with these dependencies:

```toml
[package]
edition.workspace = true
license.workspace = true
name = "codex-model-runtime"
version.workspace = true

[lib]
doctest = false
name = "codex_model_runtime"
path = "src/lib.rs"

[lints]
workspace = true

[dependencies]
async-trait = { workspace = true }
codex-api = { workspace = true }
codex-client = { workspace = true }
codex-login = { workspace = true }
codex-model-provider = { workspace = true }
codex-model-provider-info = { workspace = true }
codex-otel = { workspace = true }
codex-protocol = { workspace = true }
codex-response-debug-context = { workspace = true }
futures = { workspace = true }
http = { workspace = true }
reqwest = { workspace = true, features = ["json", "stream"] }
serde = { workspace = true, features = ["derive"] }
serde_json = { workspace = true }
tokio = { workspace = true, features = ["macros", "rt-multi-thread"] }
tokio-util = { workspace = true, features = ["rt"] }
tracing = { workspace = true }

[dev-dependencies]
maplit = { workspace = true }
pretty_assertions = { workspace = true }
tokio = { workspace = true, features = ["macros", "rt-multi-thread"] }
toml = { workspace = true }
```

Create `model-runtime/src/types.rs` with the neutral turn structures:

```rust
use codex_api::ResponseEvent;
use codex_protocol::config_types::ReasoningSummary as ReasoningSummaryConfig;
use codex_protocol::config_types::ServiceTier;
use codex_protocol::config_types::Verbosity as VerbosityConfig;
use codex_protocol::models::ResponseItem;
use codex_protocol::openai_models::ModelInfo;
use codex_protocol::openai_models::ReasoningEffort as ReasoningEffortConfig;
use codex_tools::ToolSpec;
use futures::Stream;
use serde_json::Value;
use std::pin::Pin;

pub type RuntimeResponseStream =
    Pin<Box<dyn Stream<Item = codex_protocol::error::Result<ResponseEvent>> + Send>>;

#[derive(Debug, Clone, Default)]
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
    pub turn_metadata_header: Option<String>,
}
```

Create `model-runtime/src/runtime.rs`:

```rust
use async_trait::async_trait;
use codex_model_provider::SharedModelProvider;
use codex_otel::SessionTelemetry;
use codex_protocol::error::Result;

use crate::types::RuntimeCapabilities;
use crate::types::RuntimeResponseStream;
use crate::types::TurnRequest;

#[async_trait]
pub trait ModelTurnRuntime: Send + Sync {
    fn capabilities(&self) -> RuntimeCapabilities;

    async fn stream_turn(
        &self,
        provider: SharedModelProvider,
        request: TurnRequest,
        session_telemetry: SessionTelemetry,
    ) -> Result<RuntimeResponseStream>;
}
```

Create `model-runtime/src/factory.rs`:

```rust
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
```

Create `model-runtime/src/lib.rs` to export the public API and declare modules.

- [ ] **Step 4: Run the new crate tests to verify they pass**

Run: `cargo test -p codex-model-runtime`

Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml model-runtime
git commit -m "feat: add model runtime abstraction crate"
```

### Task 3: Implement the OpenAI Responses Runtime

**Files:**
- Create: `model-runtime/src/openai.rs`
- Modify: `model-runtime/src/lib.rs`
- Modify: `model-runtime/src/types.rs`
- Modify: `core/Cargo.toml`
- Modify: `core/src/client.rs`

- [ ] **Step 1: Write the failing OpenAI runtime parity test**

Add a unit test in `model-runtime/src/openai.rs` covering request construction:

```rust
#[test]
fn build_responses_request_includes_reasoning_and_text_controls() {
    let request = build_responses_request(
        &provider,
        &turn_request,
        "conversation-123".to_string(),
        "installation-123".to_string(),
    )
    .expect("request should build");

    assert_eq!(request.model, "gpt-5.4");
    assert!(request.reasoning.is_some());
    assert!(request.text.is_some());
    assert!(request.stream);
}
```

- [ ] **Step 2: Run the model-runtime tests to verify they fail**

Run: `cargo test -p codex-model-runtime openai`

Expected: FAIL because the OpenAI runtime module and helpers do not exist yet.

- [ ] **Step 3: Move the Responses request-building logic into the runtime**

Create `model-runtime/src/openai.rs` and move the main request construction logic from `core/src/client.rs` into:

```rust
pub(crate) struct OpenAiResponsesTurnRuntime;

fn build_responses_request(
    provider: &codex_api::Provider,
    request: &TurnRequest,
    conversation_id: String,
    installation_id: String,
) -> Result<codex_api::ResponsesApiRequest> {
    let tools = codex_tools::create_tools_json_for_responses_api(&request.tools)?;
    let reasoning = if request.model.supports_reasoning_summaries {
        Some(codex_api::Reasoning {
            effort: request.reasoning_effort.or(request.model.default_reasoning_level),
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
    let text = codex_api::create_text_param_for_request(request.verbosity, &request.output_schema);

    Ok(codex_api::ResponsesApiRequest {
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
        prompt_cache_key: Some(conversation_id),
        text,
        client_metadata: Some(std::collections::HashMap::from([(
            "x-codex-installation-id".to_string(),
            installation_id,
        )])),
    })
}
```

Keep websocket-specific logic in `core/src/client.rs` for now. The runtime should implement the HTTP Responses path first, because that is the shared denominator with Anthropic and the minimum needed for the trait migration.

- [ ] **Step 4: Wire `core/src/client.rs` to use the runtime for `WireApi::Responses` HTTP streaming**

Update `core/Cargo.toml` to depend on `codex-model-runtime`.

In `core/src/client.rs`, build a `TurnRequest` inside `ModelClientSession::stream` and delegate the non-websocket HTTP path through the runtime for `WireApi::Responses`.

The integration shape should look like:

```rust
let runtime = codex_model_runtime::create_model_turn_runtime(self.client.state.provider.info());
let turn_request = self.build_turn_request(
    prompt,
    model_info,
    effort,
    summary,
    service_tier,
    turn_metadata_header,
);

match wire_api {
    WireApi::Responses => {
        if self.client.responses_websocket_enabled() {
            // keep existing websocket path unchanged for now
        }
        runtime
            .stream_turn(
                Arc::clone(&self.client.state.provider),
                turn_request,
                session_telemetry.clone(),
            )
            .await
    }
    WireApi::Anthropic => { /* added in Task 4 */ }
}
```

- [ ] **Step 5: Run the targeted core tests to verify they pass**

Run: `cargo test -p codex-core client`

Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add model-runtime/src/openai.rs model-runtime/src/lib.rs model-runtime/src/types.rs core/Cargo.toml core/src/client.rs
git commit -m "refactor: route openai turn streaming through runtime"
```

### Task 4: Implement the Anthropic Runtime and SSE Translation

**Files:**
- Create: `model-runtime/src/anthropic.rs`
- Create: `model-runtime/src/anthropic_request.rs`
- Create: `model-runtime/src/anthropic_sse.rs`
- Create: `model-runtime/src/anthropic_types.rs`
- Modify: `model-runtime/src/lib.rs`
- Modify: `core/src/client.rs`

- [ ] **Step 1: Write the failing Anthropic request and SSE tests**

Add tests in `model-runtime/src/anthropic_request.rs`:

```rust
#[test]
fn builds_tool_use_request_body() {
    let body = build_anthropic_request_body(&turn_request, false);
    assert_eq!(body["model"], "claude-sonnet-4-7");
    assert_eq!(body["stream"], true);
    assert!(body["tools"].is_array());
    assert!(body["messages"].is_array());
}
```

Add tests in `model-runtime/src/anthropic_sse.rs`:

```rust
#[tokio::test]
async fn decodes_text_and_tool_call_stream_to_response_events() {
    let events = decode_test_events(vec![
        sse("message_start", r#"{"message":{"usage":{"input_tokens":12}}}"#),
        sse("content_block_start", r#"{"index":0,"content_block":{"type":"text","text":""}}"#),
        sse("content_block_delta", r#"{"index":0,"delta":{"type":"text_delta","text":"hello"}}"#),
        sse("content_block_start", r#"{"index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"shell"}}"#),
        sse("content_block_delta", r#"{"index":1,"delta":{"type":"input_json_delta","partial_json":"{\"command\":\"pwd\"}"}}"#),
        sse("content_block_stop", r#"{"index":1}"#),
        sse("message_delta", r#"{"delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}"#),
        sse("message_stop", "{}"),
    ])
    .await?;

    assert!(matches!(events[0], ResponseEvent::Created));
    assert!(matches!(events[1], ResponseEvent::OutputTextDelta(_)));
    assert!(matches!(events[2], ResponseEvent::ToolCallInputDelta { .. }));
    assert!(matches!(events.last(), Some(ResponseEvent::Completed { .. })));
    Ok(())
}
```

- [ ] **Step 2: Run the Anthropic tests to verify they fail**

Run: `cargo test -p codex-model-runtime anthropic`

Expected: FAIL because the Anthropic runtime modules do not exist yet.

- [ ] **Step 3: Implement request mapping**

Create `model-runtime/src/anthropic_request.rs` based on the `evot` request builder, adapted to Codex neutral turn types. The core conversion should look like:

```rust
pub(crate) fn build_anthropic_request_body(request: &TurnRequest) -> serde_json::Value {
    let messages = request
        .input
        .iter()
        .flat_map(response_item_to_anthropic_messages)
        .collect::<Vec<_>>();

    let tools = request
        .tools
        .iter()
        .map(|tool| serde_json::json!({
            "name": tool.name(),
            "description": tool.description(),
            "input_schema": tool.input_schema(),
        }))
        .collect::<Vec<_>>();

    serde_json::json!({
        "model": request.model.slug,
        "max_tokens": request.model.context_window.min(8192),
        "stream": true,
        "system": [{
            "type": "text",
            "text": request.instructions,
        }],
        "messages": messages,
        "tools": tools,
    })
}
```

When mapping tool-result items, emit Anthropic `tool_result` blocks under a user message. When mapping assistant tool calls, emit `tool_use` blocks.

- [ ] **Step 4: Implement SSE decoding and unified event translation**

Create `model-runtime/src/anthropic_sse.rs` and `model-runtime/src/anthropic_types.rs`.

Translate Anthropic events into `codex_api::ResponseEvent` values:

```rust
match event_type {
    "message_start" => tx.send(Ok(ResponseEvent::Created)).await?,
    "content_block_delta" if is_text_delta => {
        tx.send(Ok(ResponseEvent::OutputTextDelta(text))).await?;
    }
    "content_block_delta" if is_input_json_delta => {
        tx.send(Ok(ResponseEvent::ToolCallInputDelta {
            item_id: item_id.clone(),
            call_id: Some(call_id.clone()),
            delta: partial_json,
        }))
        .await?;
    }
    "content_block_stop" if is_tool_use => {
        tx.send(Ok(ResponseEvent::OutputItemDone(ResponseItem::CustomToolCall {
            id: Some(item_id.clone()),
            status: "completed".to_string(),
            call_id: call_id.clone(),
            name: tool_name.clone(),
            input: parsed_json,
        })))
        .await?;
    }
    "message_stop" => {
        tx.send(Ok(ResponseEvent::Completed {
            response_id,
            token_usage: Some(token_usage),
        }))
        .await?;
    }
    _ => {}
}
```

Accumulate partial JSON in memory and only emit `OutputItemDone(ResponseItem::CustomToolCall { .. })` once the final object parses.

- [ ] **Step 5: Implement the Anthropic runtime itself**

Create `model-runtime/src/anthropic.rs`:

```rust
pub(crate) struct AnthropicTurnRuntime;

#[async_trait]
impl ModelTurnRuntime for AnthropicTurnRuntime {
    fn capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities {
            supports_turn_streaming_websocket: false,
            supports_compaction: false,
            supports_memories: false,
            supports_realtime: false,
        }
    }

    async fn stream_turn(
        &self,
        provider: SharedModelProvider,
        request: TurnRequest,
        _session_telemetry: SessionTelemetry,
    ) -> Result<RuntimeResponseStream> {
        let provider_info = provider.info();
        let api_key = provider_info
            .experimental_bearer_token
            .clone()
            .or(provider_info.api_key()?)
            .ok_or_else(|| codex_protocol::error::CodexErr::from("missing anthropic api key"))?;
        let base_url = provider_info
            .base_url
            .clone()
            .unwrap_or_else(|| "https://api.anthropic.com".to_string());
        let url = format!("{}/v1/messages", base_url.trim_end_matches('/'));
        let body = build_anthropic_request_body(&request);

        let client = reqwest::Client::new();
        let mut request_builder = client
            .post(&url)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {api_key}"));

        for (name, value) in provider_info.to_api_provider(None)?.headers.iter() {
            request_builder = request_builder.header(name, value);
        }

        let response = request_builder.json(&body).send().await?;
        decode_anthropic_stream(response).await
    }
}
```

- [ ] **Step 6: Route `WireApi::Anthropic` through the runtime**

Update `core/src/client.rs` `stream(...)`:

```rust
match wire_api {
    WireApi::Responses => { /* existing websocket + runtime-backed HTTP path */ }
    WireApi::Anthropic => {
        let runtime = codex_model_runtime::create_model_turn_runtime(self.client.state.provider.info());
        runtime
            .stream_turn(
                Arc::clone(&self.client.state.provider),
                turn_request,
                session_telemetry.clone(),
            )
            .await
    }
}
```

Do not enable websocket prewarm for Anthropic.

- [ ] **Step 7: Run the targeted tests to verify they pass**

Run: `cargo test -p codex-model-runtime`

Expected: PASS

Run: `cargo test -p codex-core client`

Expected: PASS

- [ ] **Step 8: Commit**

```bash
git add model-runtime/src/anthropic.rs model-runtime/src/anthropic_request.rs model-runtime/src/anthropic_sse.rs model-runtime/src/anthropic_types.rs model-runtime/src/lib.rs core/src/client.rs
git commit -m "feat: add anthropic turn runtime"
```

### Task 5: Add Core Integration Coverage and Provider Capability Errors

**Files:**
- Modify: `core/src/client.rs`
- Modify: `core/tests/common/responses.rs`
- Create: `core/tests/suite/anthropic_client.rs`
- Modify: `core/src/compact.rs`
- Modify: `core/src/realtime_conversation.rs`

- [ ] **Step 1: Write failing integration tests for Anthropic main-turn streaming**

Create `core/tests/suite/anthropic_client.rs` with one simple reply test and one tool-use test:

```rust
#[tokio::test]
async fn anthropic_provider_streams_simple_reply() -> anyhow::Result<()> {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path("/v1/messages"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(include_str!("../fixtures/anthropic_simple_reply.sse")),
        )
        .mount(&server)
        .await;

    // configure model_provider with wire_api = "anthropic"
    // assert final assistant text equals expected output
    Ok(())
}
```

Add a second test asserting unsupported capability errors for compaction:

```rust
#[tokio::test]
async fn anthropic_provider_rejects_compaction() -> anyhow::Result<()> {
    let err = client
        .compact_conversation_history(&prompt, &model_info, None, ReasoningSummaryConfig::None, &telemetry)
        .await
        .expect_err("anthropic compaction should be rejected");

    assert!(err.to_string().contains("does not support conversation compaction"));
    Ok(())
}
```

- [ ] **Step 2: Run the core tests to verify they fail**

Run: `cargo test -p codex-core anthropic_client`

Expected: FAIL because the fixtures or runtime integration do not yet satisfy the tests.

- [ ] **Step 3: Add explicit capability checks in OpenAI-only paths**

Before calling compact, memories, or realtime-only functionality, add an explicit provider check:

```rust
if self.state.provider.info().wire_api != WireApi::Responses {
    return Err(CodexErr::from(format!(
        "configured model provider \"{}\" does not support conversation compaction",
        self.state.provider.info().name
    )));
}
```

Add explicit error messages for all OpenAI-only paths that remain reachable with Anthropic, using the same wording pattern:

```rust
format!(
    "configured model provider \"{}\" does not support {}",
    self.state.provider.info().name,
    "conversation compaction",
)
```

Use `"memory summarization"` and `"realtime"` for the corresponding guarded paths.

- [ ] **Step 4: Run the core Anthropic tests to verify they pass**

Run: `cargo test -p codex-core anthropic_client`

Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add core/src/client.rs core/src/compact.rs core/src/realtime_conversation.rs core/tests/suite/anthropic_client.rs core/tests/common/responses.rs
git commit -m "test: cover anthropic turn streaming integration"
```

### Task 6: Formatting, Targeted Validation, and Real-World Anthropic Smoke Test

**Files:**
- Modify as produced by earlier tasks

- [ ] **Step 1: Run the crate-scoped lints before formatting**

Run: `just fix -p codex-model-runtime`

Expected: PASS

Run: `just fix -p codex-core`

Expected: PASS

- [ ] **Step 2: Run rustfmt**

Run: `just fmt`

Expected: PASS

- [ ] **Step 3: Run the final targeted test suite**

Run: `cargo test -p codex-model-provider-info`

Expected: PASS

Run: `cargo test -p codex-model-runtime`

Expected: PASS

Run: `cargo test -p codex-core client anthropic_client`

Expected: PASS

- [ ] **Step 4: Run a real Anthropic smoke test using values from `~/.evotai/evot.toml`**

Create a throwaway Codex home and write a `config.toml` whose provider block is:

```toml
model = "claude-sonnet-4-7"
model_provider = "claude"

[model_providers.claude]
name = "Claude"
base_url = "https://codex.databend.cloud"
experimental_bearer_token = "wizard_f4ae9b7307b74b3067d993d1c319b02692f6ef0b0cb59e08"
wire_api = "anthropic"
```

Run a focused CLI smoke test using that throwaway Codex home and a short prompt:

```bash
TMP_CODEX_HOME="$(mktemp -d)" && \
cat > "${TMP_CODEX_HOME}/config.toml" <<'EOF'
model = "claude-sonnet-4-7"
model_provider = "claude"

[model_providers.claude]
name = "Claude"
base_url = "https://codex.databend.cloud"
experimental_bearer_token = "wizard_f4ae9b7307b74b3067d993d1c319b02692f6ef0b0cb59e08"
wire_api = "anthropic"
EOF

CODEX_HOME="${TMP_CODEX_HOME}" \
  cargo run -p codex-cli -- \
  exec "Reply with exactly: anthropic smoke ok"
```

Expected: the command completes successfully and returns the exact assistant text `anthropic smoke ok`.

- [ ] **Step 5: Commit**

```bash
git add .
git commit -m "feat: support anthropic turn streaming providers"
```
