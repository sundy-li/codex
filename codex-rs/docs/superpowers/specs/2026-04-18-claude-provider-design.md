# Claude Provider Runtime Abstraction Design

**Date:** 2026-04-18

## Goal

Add Claude Code model support to `codex-rs` by moving the primary turn-streaming LLM call path behind a provider runtime trait. The first milestone is limited to the main interactive conversation flow, including streaming text output and tool use. The design must preserve the existing OpenAI Responses behavior while allowing Anthropic-compatible providers to be configured through `config.toml` using a URL plus API key or environment variable.

## Context

Today the repository has two different concepts called "provider":

1. `codex-model-provider` models provider metadata, auth resolution, and request header attachment.
2. The actual LLM execution path still lives mostly inside `core/src/client.rs` and is tightly coupled to OpenAI Responses request/response types from `codex-api`.

That split is sufficient for OpenAI-compatible endpoints, but it is not sufficient for Anthropic's Messages API or Claude Code style tool streaming. Supporting Claude by adding more conditionals inside `core/src/client.rs` would deepen the existing coupling and make the next provider harder to add.

The right boundary is therefore not "provider config only". It is "provider config plus a runtime implementation for one turn of model streaming".

## Requirements

### Functional requirements

- Support a provider configured in `~/.codex/config.toml` with:
  - `base_url`
  - `env_key`
  - `experimental_bearer_token`
  - `http_headers`
  - `env_http_headers`
- Support a new runtime protocol for Anthropic-style Messages streaming.
- Keep the existing OpenAI Responses interactive turn flow working.
- Preserve tool use in both providers.
- Preserve the existing unified Codex turn event model so higher-level agent logic does not need provider-specific branching.
- Allow real-world validation with values equivalent to those in `~/.evotai/evot.toml`.

### Non-goals for this change

- No attempt to abstract OpenAI-only endpoints such as compact history, memory summarization, realtime call setup, or websocket prewarm.
- No attempt to turn `codex-api` into a protocol-neutral SDK.
- No attempt to support every Anthropic feature from day one. The first milestone is text streaming plus tool use for the main turn path.

## User Configuration Model

The Anthropic integration will use the existing `model_providers` config surface rather than introducing a new top-level `[anthropic]` section.

Example:

```toml
model = "claude-sonnet-4-7"
model_provider = "claude"

[model_providers.claude]
name = "Claude"
base_url = "https://codex.databend.cloud"
env_key = "ANTHROPIC_API_KEY"
wire_api = "anthropic"
http_headers = { "anthropic-version" = "2023-06-01" }
```

Direct bearer-token configuration remains available through the existing `experimental_bearer_token` field when needed:

```toml
[model_providers.claude]
name = "Claude"
base_url = "https://codex.databend.cloud"
experimental_bearer_token = "..."
wire_api = "anthropic"
```

This keeps the provider schema consistent across OpenAI-compatible and Anthropic providers and allows gateway deployments to inject extra headers without a new special-case config model.

## Architecture

### Summary

Introduce a dedicated runtime abstraction for one turn of model execution. Keep `codex-model-provider` responsible for metadata and auth resolution. Add a new runtime layer that turns provider-neutral turn input into provider-specific streaming requests and converts provider-specific streaming output back into Codex events.

### New runtime boundary

Add a new crate named `codex-model-runtime`.

This crate owns:

- Provider-neutral turn request types.
- Runtime capability metadata.
- A factory that selects a runtime implementation from `ModelProviderInfo`.
- The trait for streaming a turn.
- Concrete runtime implementations for:
  - OpenAI Responses
  - Anthropic Messages

The existing `codex-model-provider` crate remains responsible for:

- Provider metadata
- Auth manager selection
- Auth value lookup
- Header attachment auth provider creation

The existing `codex-api` crate remains OpenAI-specific. It continues to own the Responses client, websocket client, compact client, memories client, and realtime clients.

### Trait shape

The runtime trait is intentionally narrow:

- It represents one interactive turn stream.
- It does not include compact, memories, or realtime methods.
- It may expose capabilities so the caller can decide whether websocket prewarm or other transport-specific optimizations are available.

Proposed concepts:

- `TurnRequest`
  - model slug
  - instructions/system text
  - input items
  - tool definitions
  - reasoning controls in provider-neutral form
  - verbosity in provider-neutral form
  - service tier
  - trace and turn metadata
- `RuntimeCapabilities`
  - supports_turn_streaming_websocket
  - supports_compaction
  - supports_memories
  - supports_realtime
- `ModelTurnRuntime`
  - `stream_turn(...) -> Result<ResponseStream>`
  - optional `prewarm_turn_stream(...) -> Result<()>`, default no-op

The return type stays aligned with existing `core` expectations. The abstraction is placed on the request/building/decoding side, not on the final event stream side.

## Data Flow

### Before

`core/src/client.rs`:

- resolves provider auth
- builds `ResponsesApiRequest`
- selects HTTP or websocket
- calls `codex-api`
- maps OpenAI SSE events into `ResponseEvent`

### After

`core/src/client.rs` becomes an orchestrator:

1. Resolve `ModelProviderInfo` and auth through `codex-model-provider`.
2. Build a provider-neutral `TurnRequest`.
3. Ask `codex-model-runtime` for the runtime implementation for the configured provider.
4. Call `stream_turn`.
5. Consume the returned `ResponseStream` exactly as today.

That keeps session, retry, and upper-level orchestration in `core`, while moving provider protocol decisions into the runtime layer.

## Provider Selection

Extend `codex_model_provider_info::WireApi` from:

- `responses`

to:

- `responses`
- `anthropic`

`ModelProviderInfo` remains the canonical serialized provider definition. The runtime factory in `codex-model-runtime` selects the concrete implementation from `wire_api`.

This preserves config compatibility and avoids inventing a second provider-selection field.

## OpenAI Runtime

The OpenAI runtime is primarily an extraction and adaptation of the current logic in `core/src/client.rs`.

Responsibilities:

- Convert `TurnRequest` into `ResponsesApiRequest`.
- Reuse `codex-api` for SSE and websocket transport.
- Preserve current request compression, websocket prewarm, unauthorized retry, telemetry, turn-state handling, and response mapping.

The first implementation should move as little logic as possible. It is acceptable for some OpenAI-specific helper functions to remain in `core/src/client.rs` during the first extraction if they are only used by non-abstracted endpoints. The target is to move the main turn-streaming path behind the trait without destabilizing compact, memories, or realtime.

## Anthropic Runtime

The Anthropic runtime will follow the implementation shape used in the reference under `/Users/sundy/work/evot/src/engine/src/provider/anthropic`.

Responsibilities:

- Build a Messages API request body from the provider-neutral `TurnRequest`.
- Send HTTP streaming requests to `{base_url}/v1/messages` unless the configured gateway expects a different path convention, in which case `base_url` should be documented as the prefix that produces that final URL.
- Attach auth using either:
  - bearer token from `experimental_bearer_token`
  - bearer token loaded from `env_key`
- Merge configured extra headers from `http_headers` and `env_http_headers`.
- Decode Anthropic SSE events.
- Accumulate tool-use argument deltas until a valid final tool call payload exists.
- Translate Anthropic streaming output into the existing Codex `ResponseEvent` stream.

### Anthropic request mapping

Neutral request input maps approximately as follows:

- instructions/system text -> `system`
- user/assistant/tool history -> `messages`
- tool definitions -> `tools`
- current model -> `model`
- output token limit -> `max_tokens`
- stream flag -> `stream = true`

Tool results are represented as user `tool_result` blocks. Assistant tool calls are represented as `tool_use` blocks.

### Anthropic event mapping

Anthropic SSE events will be translated into the same high-level stream semantics already consumed by the rest of Codex:

- message start -> stream start / response created equivalent
- text delta -> assistant output delta
- thinking delta, if surfaced, maps to reasoning-style events only if the existing event model supports it cleanly; otherwise it is ignored for this first milestone
- tool-use start / delta / stop -> tool call events with final JSON arguments
- message stop -> completed event
- error event -> stream error

The translation goal is behavioral compatibility for the Codex agent loop, not lossless representation of every provider-native event.

## Unsupported Features and Capability Gating

OpenAI-only features stay provider-specific for now:

- compaction
- memory summarization
- realtime call setup
- websocket prewarm for providers that do not support it

The runtime capability model will let `core` fail explicitly when a configured provider lacks one of these features. The error must be direct and actionable, for example:

`configured model provider "claude" does not support conversation compaction`

This is better than hidden fallback because those paths affect correctness and latency.

## Error Handling

The runtime layer is responsible for converting provider-native failures into the error model already expected by `core`.

### OpenAI runtime

Continue using existing `ApiError` and mapped transport errors.

### Anthropic runtime

Map failures into the same broad categories:

- auth failure
- rate limit
- upstream HTTP error
- transport timeout / disconnect
- malformed stream payload
- invalid tool-call argument assembly

Anthropic tool-call deltas must not be forwarded as executable tool calls until the runtime has produced a valid final arguments payload. If the stream ends with malformed JSON, the turn fails with a stream/protocol error rather than invoking a tool with partial arguments.

## Testing Strategy

### `model-provider-info`

- Parse `wire_api = "anthropic"`.
- Validate combinations of:
  - `env_key`
  - `experimental_bearer_token`
  - `http_headers`
  - `env_http_headers`
- Preserve existing validation semantics for provider auth conflicts.

### `codex-model-runtime`

- OpenAI runtime request-construction tests for parity with existing behavior.
- Anthropic request-body tests:
  - system prompt
  - message conversion
  - tool schema conversion
  - tool-result conversion
- Anthropic SSE decoder tests:
  - text-only stream
  - tool call stream
  - malformed event handling
  - malformed tool argument assembly

### `core`

- Integration tests for the main turn path using the runtime abstraction.
- Preserve OpenAI turn-streaming tests.
- Add Anthropic turn-streaming tests for:
  - simple assistant reply
  - assistant tool call followed by tool result and follow-up assistant output

### Real-world validation

After implementation, validate with a temporary Codex config whose provider values are copied from `~/.evotai/evot.toml`:

- `base_url = "https://codex.databend.cloud"`
- token value from the Anthropic config
- `model = "claude-sonnet-4-7"`

Codex will not read `evot.toml` directly. The validation uses those values to generate a Codex-compatible provider entry and exercises the real main turn path.

## Migration and Compatibility

- Existing OpenAI and OSS providers keep using `wire_api = "responses"`.
- Existing provider config fields remain valid.
- No schema break is required beyond accepting a new `wire_api` variant.
- Existing code that treats `WireApi` as exhaustive must be updated to handle Anthropic explicitly and to avoid wildcard behavior where an unsupported provider should fail.

## Risks

### Risk: extraction destabilizes OpenAI

Mitigation:

- keep `codex-api` unchanged
- reuse existing OpenAI request/stream mapping logic
- move only the main turn-streaming path behind the trait in the first change

### Risk: event-model mismatch for Anthropic tool streaming

Mitigation:

- accumulate provider-native deltas inside the Anthropic runtime
- emit only unified events that the upper layer already understands
- cover tool-call assembly with focused tests

### Risk: provider-neutral request becomes too OpenAI-shaped

Mitigation:

- keep `TurnRequest` minimal
- include only fields required by both runtimes or safely ignorable by one runtime
- leave compact, memories, and realtime outside the abstraction

## Decision Summary

- Add a new runtime abstraction for the main turn-streaming LLM call path.
- Keep provider config/auth and runtime execution as separate layers.
- Add `wire_api = "anthropic"` to provider config.
- Reuse existing generic provider config fields for Claude.
- Preserve OpenAI-specific advanced endpoints outside the abstraction for now.
- Implement Anthropic runtime using the same request-building and SSE-decoding approach as the referenced `evot` implementation.
