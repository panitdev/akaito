//! The only Rig boundary. Never forward diagnostic bodies or provider errors.
use super::*;
use futures_util::StreamExt;
use rig_core::{
    ProviderError,
    completion::{CompletionRequest, ToolDefinition},
    message::{Message, StopReason, ToolCall, ToolName, ToolResultContent},
    providers::{
        anthropic::{Anthropic, AnthropicConfig},
        openai::{OpenAI, OpenAIConfig},
    },
    streaming::{Item, StreamEvent},
};
use rig_reqwest::ReqwestClient;
use secrecy::{ExposeSecret, SecretString};
use std::time::Duration;

enum Backend {
    OpenAI(Box<OpenAI>),
    Anthropic(Box<Anthropic>),
}
pub struct Client(Backend);

fn classify(error: ProviderError) -> Failure {
    match error.provider_response_status().map(|s| s.as_u16()) {
        Some(401 | 403) => Failure::KeyRejected,
        Some(429 | 402) => Failure::LimitReached,
        Some(408 | 500..=599) => Failure::ProviderUnreachable,
        None if error.is_retryable() => Failure::ProviderUnreachable,
        _ => Failure::ModelUnavailable,
    }
}

fn transport() -> Result<ReqwestClient, Failure> {
    // Install the workspace rustls provider before reqwest constructs its client.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        #[expect(
            deprecated,
            reason = "The daemon and server share the ring provider. Enabling aws-lc as well breaks automatic provider selection."
        )]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .timeout(Duration::from_secs(90))
        .build()
        .map(Into::into)
        .map_err(|_| Failure::ProviderUnreachable)
}

impl Client {
    pub fn new(provider: Provider, key: &SecretString) -> Result<Self, Failure> {
        let key = key.expose_secret();
        let http = transport()?;
        Ok(Self(match provider {
            Provider::OpenAI => Backend::OpenAI(OpenAIConfig::new(key).connect(http).into()),
            Provider::Anthropic => {
                Backend::Anthropic(AnthropicConfig::new(key).connect(http).into())
            }
        }))
    }
    pub async fn models(&self) -> Result<Vec<String>, Failure> {
        let list = tokio::time::timeout(Duration::from_secs(20), async {
            match &self.0 {
                Backend::OpenAI(c) => c.list_models().await,
                Backend::Anthropic(c) => c.list_models().await,
            }
        })
        .await
        .map_err(|_| Failure::ProviderUnreachable)?
        .map_err(classify)?;
        Ok(list.data.into_iter().map(|m| m.id).collect())
    }

    pub async fn turn(
        &self,
        Turn {
            model,
            system,
            prompt,
            tools,
        }: Turn<'_>,
        budget: &mut Budget,
        host: &mut impl Host,
        cancel: impl Future<Output = ()>,
    ) -> Result<String, Failure> {
        let mut request = CompletionRequest::new(prompt).preamble(system);
        for t in tools {
            request = request.tool(ToolDefinition::new(
                ToolName::new(t.name).map_err(|_| Failure::Internal)?,
                t.description,
                t.schema,
            ));
        }
        let mut session = Session {
            backend: &self.0,
            model,
            request,
            calls: Vec::new(),
        };
        budget.drive(&mut session, host, cancel).await
    }
}

struct Session<'a> {
    backend: &'a Backend,
    model: &'a str,
    request: CompletionRequest,
    calls: Vec<ToolCall>,
}

impl Model for Session<'_> {
    // Reserve one token per serialized byte plus framing before sending.
    fn input_bytes(&self) -> Result<u64, Failure> {
        Ok(serde_json::to_vec(&self.request)
            .map_err(|_| Failure::Internal)?
            .len() as u64
            + 1024)
    }
    async fn generate(
        &mut self,
        host: &mut impl Host,
        max: u64,
        started: &mut bool,
        cancel: &mut (impl Future<Output = ()> + Unpin),
    ) -> Result<Reply, Failure> {
        let req = self.request.clone().max_tokens(max);
        let mut stream = match self.backend {
            Backend::OpenAI(c) => c
                .responses(self.model)
                .stream(req.additional_params(serde_json::json!({"store": false}))),
            Backend::Anthropic(c) => c.completion(self.model).stream(req),
        }
        .map_err(classify)?;
        let mut bytes = 0;
        let deltas = stream.by_ref().map(|item| {
            let item = item.map_err(classify)?;
            *started = true;
            bytes += serde_json::to_vec(&item)
                .map_err(|_| Failure::Internal)?
                .len();
            if bytes > 2_000_000 {
                return Err(Failure::LimitReached);
            }
            Ok(match item {
                Item::Event(StreamEvent::Text { text, .. }) => text,
                _ => String::new(),
            })
        });
        forward_text(deltas, host, cancel).await?;
        let reply = stream.finish().await.map_err(classify)?;
        match reply.stop() {
            StopReason::Length => return Err(Failure::LimitReached),
            reason if reason.is_failure() => return Err(Failure::ModelUnavailable),
            _ => {}
        }
        if reply.unfinished_calls().next().is_some() {
            return Err(Failure::ModelUnavailable);
        }
        self.calls = reply.tool_calls().cloned().collect();
        if !self.calls.is_empty() {
            self.request
                .chat_history
                .push(reply.message().ok_or(Failure::ModelUnavailable)?.into());
        }
        Ok(Reply {
            text: reply.text(),
            calls: self
                .calls
                .iter()
                .map(|c| Call {
                    id: c.id.to_string(),
                    name: c.function.name.to_string(),
                    arguments: c.function.arguments_value(),
                })
                .collect(),
            input: reply.usage.input_tokens,
            output: reply.usage.output_tokens,
        })
    }
    fn results(&mut self, results: Vec<String>) {
        let results = self
            .calls
            .drain(..)
            .zip(results)
            .map(|(call, result)| call.result(vec![ToolResultContent::text(result)]))
            .collect();
        self.request
            .chat_history
            .push(Message::tool_results(results).into());
    }
}

// Only interrupt reads, never an in-flight host write. Drain the last
// batch before returning control to usage, tools or terminal handling.
async fn forward_text(
    mut stream: impl futures_util::Stream<Item = Result<String, Failure>> + Unpin,
    host: &mut impl Host,
    mut cancel: impl Future<Output = ()> + Unpin,
) -> Result<(), Failure> {
    use tokio::time::{Instant, sleep_until};
    const LIMIT: usize = 8192;
    let mut batch = String::new();
    let mut deadline = Instant::now();
    let result = loop {
        let next = tokio::select! {
            biased;
            _=&mut cancel=>break Err(Failure::Canceled),
            _=sleep_until(deadline), if !batch.is_empty()=>{
                host.event(Event::Text(std::mem::take(&mut batch))).await?;
                continue;
            }
            next=stream.next()=>next,
        };
        let delta = match next {
            Some(Ok(text)) => text,
            Some(Err(error)) => break Err(error),
            None => break Ok(()),
        };
        for ch in delta.chars() {
            if batch.is_empty() {
                deadline = Instant::now() + Duration::from_millis(100);
            }
            batch.push(ch);
            if batch.len() >= LIMIT {
                host.event(Event::Text(std::mem::take(&mut batch))).await?;
            }
        }
    };
    if !batch.is_empty() {
        host.event(Event::Text(batch)).await?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Recorder;
    use axum::{
        Json, Router,
        body::Body,
        http::StatusCode,
        routing::{get, post},
    };
    use serde_json::json;
    use std::{future::pending, sync::Arc};
    use tokio::sync::Notify;

    async fn stub(app: Router, provider: Provider) -> Client {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = transport().unwrap();
        Client(match provider {
            Provider::OpenAI => {
                let mut config = OpenAIConfig::new("test");
                config.base_url = format!("{url}/v1");
                Backend::OpenAI(config.connect(http).into())
            }
            Provider::Anthropic => {
                let mut config = AnthropicConfig::new("test");
                config.base_url = url;
                Backend::Anthropic(config.connect(http).into())
            }
        })
    }
    fn turn() -> Turn<'static> {
        Turn {
            model: "fixture",
            system: "test",
            prompt: "go".into(),
            tools: vec![Tool {
                name: "save",
                description: "save",
                schema: json!({"type":"object","properties":{"x":{"type":"integer"}},"required":["x"]}),
            }],
        }
    }
    fn budget() -> Budget {
        Budget {
            calls: 4,
            tokens: 100_000,
        }
    }

    fn split(data: String) -> Body {
        let chunks = data
            .into_bytes()
            .chunks(7)
            .map(|s| Ok::<_, std::io::Error>(s.to_vec()))
            .collect::<Vec<_>>();
        Body::from_stream(futures_util::stream::iter(chunks))
    }

    #[tokio::test]
    async fn paused_stream_displays_one_batch_without_waiting_for_more_input() {
        use futures_util::stream;
        let mut host = Recorder::default();
        let visible = host.visible.clone();
        let deltas = stream::iter([Ok("a".into()), Ok("한".into())]).chain(stream::pending());
        let stop = std::pin::pin!(visible.notified());
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            forward_text(deltas, &mut host, stop),
        )
        .await
        .unwrap();
        assert_eq!(result, Err(Failure::Canceled));
        assert_eq!(host.text, "a한");
        assert_eq!(host.batches, 1);
    }

    #[tokio::test]
    async fn size_failure_and_cancel_drain_pending_text_once() {
        use futures_util::stream;
        let mut host = Recorder::default();
        let text = "가".repeat(3000);
        let deltas = stream::iter([
            Ok(text.clone()),
            Ok("!".into()),
            Err(Failure::ProviderUnreachable),
        ]);
        assert_eq!(
            forward_text(deltas, &mut host, pending()).await,
            Err(Failure::ProviderUnreachable)
        );
        assert_eq!(host.batches, 2);
        assert_eq!(host.text, format!("{text}!"));

        let cancel = Notify::new();
        let stop = std::pin::pin!(cancel.notified());
        let deltas = stream::iter([Ok("last".into())])
            .inspect(|_| cancel.notify_one())
            .chain(stream::pending());
        assert_eq!(
            forward_text(deltas, &mut host, stop).await,
            Err(Failure::Canceled)
        );
        assert_eq!(host.text, format!("{text}!last"));
        assert_eq!(host.batches, 3);
    }

    #[tokio::test]
    async fn split_stream_tool_arguments_and_result() {
        async fn responses(Json(body): Json<Value>) -> impl axum::response::IntoResponse {
            assert_eq!(body["stream"], true);
            assert_eq!(body["store"], false);
            assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
            assert_eq!(body["max_output_tokens"], 16_384);
            let input = body["input"].as_array().unwrap();
            let mut events = Vec::new();
            if input.last().unwrap()["type"] == "function_call_output" {
                let items = &input[input.len() - 3..];
                assert_eq!(items[0]["type"], "reasoning");
                assert_eq!(items[0]["encrypted_content"], "opaque");
                assert_eq!(items[1]["type"], "function_call");
                assert_eq!(items[1]["call_id"], "call_1");
                assert_eq!(items[1]["name"], "save");
                assert_eq!(items[2]["call_id"], "call_1");
                assert_eq!(items[2]["output"], "stored");
                for delta in ["안", "녕"] {
                    events.push(json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":delta}));
                }
                events.push(
                    json!({"type":"response.output_item.done","output_index":0,"item":{
                        "type":"message","id":"msg_1","role":"assistant","status":"completed",
                        "content":[{"type":"output_text","text":"안녕","annotations":[]}]
                    }}),
                );
            } else {
                events.push(json!({"type":"response.output_item.done","output_index":0,
                    "item":{"type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"opaque"}}));
                let mut call = json!({"type":"function_call","id":"fc_1","call_id":"call_1","name":"save","arguments":""});
                events.push(
                    json!({"type":"response.output_item.added","output_index":1,"item":call}),
                );
                for delta in ["{\"x\":", "2}"] {
                    events.push(json!({"type":"response.function_call_arguments.delta","output_index":1,"delta":delta}));
                }
                call["arguments"] = json!("{\"x\":2}");
                events
                    .push(json!({"type":"response.output_item.done","output_index":1,"item":call}));
            }
            events.push(json!({"type":"response.completed","response":{"id":"resp_1","status":"completed","output":[]}}));
            let data = events.iter().map(|e| format!("data: {e}\n\n")).collect();
            ([("content-type", "text/event-stream")], split(data))
        }
        let app = Router::new()
            .route(
                "/v1/models",
                get(|| async {
                    Json(json!({"object":"list","data":[
                        {"id":"fixture","object":"model","created":1,"owned_by":"test"}
                    ]}))
                }),
            )
            .route("/v1/responses", post(responses));
        let client = stub(app, Provider::OpenAI).await;
        assert_eq!(client.models().await.unwrap(), ["fixture"]);
        let mut host = Recorder::default();
        assert_eq!(
            client
                .turn(turn(), &mut budget(), &mut host, pending())
                .await
                .unwrap(),
            "안녕"
        );
        assert_eq!(host.text, "안녕");
        assert_eq!(host.calls.len(), 1);
        assert_eq!(host.calls[0].arguments, json!({"x":2}));
    }

    #[tokio::test]
    async fn anthropic_split_text_and_usage() {
        let app=Router::new().route("/v1/messages",post(||async {
            let events=[
                json!({"type":"message_start","message":{
                    "id":"msg_1","type":"message","role":"assistant","content":[],"model":"fixture",
                    "usage":{"input_tokens":17,"output_tokens":0}
                }}),
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"ready"}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}),
                json!({"type":"message_stop"}),
            ];
            let data=events.iter().map(|e|format!("event: {}\ndata: {e}\n\n",e["type"].as_str().unwrap())).collect();
            ([("content-type","text/event-stream")],split(data))
        }));
        let client = stub(app, Provider::Anthropic).await;
        let mut host = Recorder::default();
        let mut limits = budget();
        assert_eq!(
            client
                .turn(turn(), &mut limits, &mut host, pending())
                .await
                .unwrap(),
            "ready"
        );
        assert_eq!(host.text, "ready");
        assert_eq!(limits.tokens, 100_000 - 19);
    }

    #[tokio::test]
    async fn anthropic_errors_never_return_the_body() {
        for (status, expected) in [
            (401, Failure::KeyRejected),
            (429, Failure::LimitReached),
            (404, Failure::ModelUnavailable),
            (503, Failure::ProviderUnreachable),
        ] {
            let app =
                Router::new().route(
                    "/v1/messages",
                    post(move || async move {
                        (StatusCode::from_u16(status).unwrap(), "sensitive error")
                    }),
                );
            let client = stub(app, Provider::Anthropic).await;
            let mut limits = budget();
            assert_eq!(
                client
                    .turn(turn(), &mut limits, &mut Recorder::default(), pending())
                    .await,
                Err(expected)
            );
            assert_eq!(limits.calls, if status == 503 { 2 } else { 3 });
        }
    }

    #[tokio::test]
    async fn cancel_while_provider_is_silent() {
        let hit = Arc::new(Notify::new());
        let signal = hit.clone();
        let app = Router::new().route(
            "/v1/messages",
            post(move || async move {
                signal.notify_one();
                pending::<String>().await
            }),
        );
        let client = stub(app, Provider::Anthropic).await;
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            client.turn(
                turn(),
                &mut budget(),
                &mut Recorder::default(),
                hit.notified(),
            ),
        )
        .await
        .unwrap();
        assert_eq!(result, Err(Failure::Canceled));
    }
}
