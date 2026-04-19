use async_trait::async_trait;
use codex_api::ApiError;
use codex_api::Provider as ApiProvider;
use codex_api::SharedAuthProvider;
use codex_client::HttpTransport;
use codex_client::ReqwestTransport;
use codex_client::build_reqwest_client_with_custom_ca;
use codex_login::default_client::default_headers;
use codex_model_provider::SharedModelProvider;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use http::HeaderValue;
use http::Method;
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::anthropic_request::build_request_body;
use crate::anthropic_sse::AnthropicStreamState;
use crate::runtime::ModelTurnRuntime;
use crate::types::RuntimeCapabilities;
use crate::types::RuntimeResponseStream;
use crate::types::TurnRequest;

const ANTHROPIC_API_KEY_HEADER: &str = "x-api-key";
const ANTHROPIC_VERSION_HEADER: &str = "anthropic-version";
const DEFAULT_ANTHROPIC_VERSION: &str = "2023-06-01";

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
        _provider: SharedModelProvider,
        api_provider: ApiProvider,
        api_auth: SharedAuthProvider,
        request: TurnRequest,
    ) -> Result<RuntimeResponseStream, ApiError> {
        let body = build_request_body(&request)?;
        let mut transport_request =
            api_provider.build_request(Method::POST, messages_path(&api_provider));
        transport_request
            .headers
            .extend(request.extra_headers.clone());
        api_auth.add_auth_headers(&mut transport_request.headers);
        duplicate_bearer_as_api_key(&mut transport_request.headers);
        if !transport_request
            .headers
            .contains_key(ANTHROPIC_VERSION_HEADER)
        {
            transport_request.headers.insert(
                ANTHROPIC_VERSION_HEADER,
                HeaderValue::from_static(DEFAULT_ANTHROPIC_VERSION),
            );
        }
        transport_request.headers.insert(
            http::header::ACCEPT,
            HeaderValue::from_static("text/event-stream"),
        );
        transport_request.body = Some(codex_client::RequestBody::Json(body));
        // Anthropic-compatible gateways commonly reject compressed request bodies,
        // so keep this transport uncompressed for now.
        transport_request.compression = codex_client::RequestCompression::None;

        let stream_response = ReqwestTransport::new(build_anthropic_reqwest_client())
            .stream(transport_request)
            .await
            .map_err(ApiError::Transport)?;

        let (tx, rx) = mpsc::channel(256);
        let idle_timeout = api_provider.stream_idle_timeout;
        let model = request.model.slug.clone();
        tokio::spawn(async move {
            let mut state = AnthropicStreamState::new(&model);
            let mut stream = stream_response.bytes.eventsource();

            loop {
                let response = timeout(idle_timeout, stream.next()).await;
                let sse = match response {
                    Ok(Some(Ok(sse))) => sse,
                    Ok(Some(Err(err))) => {
                        let _ = tx.send(Err(ApiError::Stream(err.to_string()))).await;
                        return;
                    }
                    Ok(None) => {
                        let _ = tx
                            .send(Err(ApiError::Stream(
                                "stream closed before anthropic message_stop".to_string(),
                            )))
                            .await;
                        return;
                    }
                    Err(_) => {
                        let _ = tx
                            .send(Err(ApiError::Stream(
                                "idle timeout waiting for anthropic SSE".to_string(),
                            )))
                            .await;
                        return;
                    }
                };

                match state.apply(&sse.event, &sse.data) {
                    Ok(events) => {
                        for event in events {
                            let is_completed =
                                matches!(event, codex_api::ResponseEvent::Completed { .. });
                            if tx.send(Ok(event)).await.is_err() {
                                return;
                            }
                            if is_completed {
                                return;
                            }
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(Err(err)).await;
                        return;
                    }
                }
            }
        });

        Ok(Box::pin(futures::stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|item| (item, rx))
        })))
    }
}

fn messages_path(provider: &ApiProvider) -> &'static str {
    if provider.base_url.trim_end_matches('/').ends_with("/v1") {
        "messages"
    } else {
        "v1/messages"
    }
}

fn duplicate_bearer_as_api_key(headers: &mut http::HeaderMap) {
    if headers.contains_key(ANTHROPIC_API_KEY_HEADER) {
        return;
    }

    let bearer = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string);
    let Some(bearer) = bearer else {
        return;
    };
    if let Ok(value) = HeaderValue::from_str(&bearer) {
        headers.insert(ANTHROPIC_API_KEY_HEADER, value);
    }
}

fn build_anthropic_reqwest_client() -> reqwest::Client {
    try_build_anthropic_reqwest_client().unwrap_or_else(|error| {
        tracing::warn!(error = %error, "failed to build anthropic reqwest client");
        reqwest::Client::new()
    })
}

fn try_build_anthropic_reqwest_client()
-> Result<reqwest::Client, codex_client::BuildCustomCaTransportError> {
    let mut builder = reqwest::Client::builder().default_headers(default_headers());
    if std::env::var("CODEX_SANDBOX").as_deref() == Ok("seatbelt") {
        builder = builder.no_proxy();
    }
    build_reqwest_client_with_custom_ca(builder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_messages_path_relative_to_base_url_shape() {
        let provider = ApiProvider {
            name: "Claude".to_string(),
            base_url: "https://api.anthropic.com".to_string(),
            query_params: None,
            headers: http::HeaderMap::new(),
            retry: codex_api::RetryConfig {
                max_attempts: 1,
                base_delay: std::time::Duration::from_millis(1),
                retry_429: false,
                retry_5xx: false,
                retry_transport: false,
            },
            stream_idle_timeout: std::time::Duration::from_secs(1),
        };
        assert_eq!(messages_path(&provider), "v1/messages");

        let provider = ApiProvider {
            base_url: "https://api.anthropic.com/v1".to_string(),
            ..provider
        };
        assert_eq!(messages_path(&provider), "messages");
    }

    #[test]
    fn duplicates_authorization_bearer_into_x_api_key() {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            http::header::AUTHORIZATION,
            HeaderValue::from_static("Bearer secret"),
        );

        duplicate_bearer_as_api_key(&mut headers);

        assert_eq!(
            headers
                .get(ANTHROPIC_API_KEY_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("secret")
        );
    }

    #[test]
    fn anthropic_client_omits_user_agent_header() {
        let client = build_anthropic_reqwest_client();

        let request = client
            .get("https://example.com")
            .build()
            .expect("request should build");

        assert_eq!(request.headers().get(http::header::USER_AGENT), None);
    }
}
