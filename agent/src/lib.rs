//! A run owns its budget across all turns, including retries. Dropping the
//! turn drops the HTTP stream or tool future. No background model tasks.
mod provider;
pub use provider::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    OpenAI,
    Anthropic,
}
impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenAI => "openai",
            Self::Anthropic => "anthropic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    KeyRejected,
    LimitReached,
    ModelUnavailable,
    ProviderUnreachable,
    Canceled,
    Internal,
}

pub struct Turn<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub prompt: String,
    pub tools: Vec<Tool>,
}

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}
pub struct Call {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}
pub enum Event {
    Text(String),
    Usage { input: u64, output: u64 },
}
pub trait Host: Send {
    fn event(&mut self, event: Event) -> impl Future<Output = Result<(), Failure>> + Send;
    fn tool(&mut self, call: Call) -> impl Future<Output = Result<String, Failure>> + Send;
}

pub struct Budget {
    pub calls: u32,
    pub tokens: u64,
}
struct Reply {
    text: String,
    calls: Vec<Call>,
    input: Option<u64>,
    output: Option<u64>,
}
trait Model {
    fn input_bytes(&self) -> Result<u64, Failure>;
    async fn generate(
        &mut self,
        host: &mut impl Host,
        max: u64,
        started: &mut bool,
        _cancel: &mut (impl Future<Output = ()> + Unpin),
    ) -> Result<Reply, Failure>;
    fn results(&mut self, results: Vec<String>);
}

impl Budget {
    async fn drive(
        &mut self,
        model: &mut impl Model,
        host: &mut impl Host,
        cancel: impl Future<Output = ()>,
    ) -> Result<String, Failure> {
        tokio::pin!(cancel);
        // Within a turn the request only grows by assistant items and tool results.
        let mut measured: Option<(u64, u64)> = None;
        loop {
            let bytes = model.input_bytes()?;
            let bound = match measured {
                Some((previous, input)) => input + bytes.saturating_sub(previous),
                None => bytes,
            };
            let mut retry = true;
            let reply = loop {
                if self.calls == 0 || self.tokens <= bound {
                    return Err(Failure::LimitReached);
                }
                let max = (self.tokens - bound).min(16_384);
                self.calls -= 1;
                let mut started = false;
                let response = model.generate(host, max, &mut started, &mut cancel).await;
                match response {
                    Ok(reply) => {
                        if let Some(input) = reply.input {
                            measured = Some((bytes, input));
                        }
                        let input = reply.input.unwrap_or(bound);
                        let output = reply.output.unwrap_or(max);
                        self.tokens = self
                            .tokens
                            .checked_sub(input.saturating_add(output))
                            .ok_or(Failure::LimitReached)?;
                        host.event(Event::Usage { input, output }).await?;
                        break reply;
                    }
                    Err(error) => {
                        self.tokens -= bound + max;
                        if !retry || started || error != Failure::ProviderUnreachable {
                            return Err(error);
                        }
                        retry = false;
                    }
                }
            };
            if reply.calls.is_empty() {
                return if reply.text.trim().is_empty() {
                    Err(Failure::ModelUnavailable)
                } else {
                    Ok(reply.text)
                };
            }
            if self.tokens == 0 || self.calls == 0 || reply.calls.len() > 16 {
                return Err(Failure::LimitReached);
            }
            let mut results = Vec::new();
            for call in reply.calls {
                let mut result = tokio::select! {
                    biased;
                    _ = &mut cancel => return Err(Failure::Canceled),
                    result = host.tool(call) => result?,
                };
                if result.len() > 32768 {
                    result.truncate(result.floor_char_boundary(32768));
                    result.push_str("… [truncated]");
                }
                results.push(result);
            }
            model.results(results);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    pub struct Recorder {
        pub text: String,
        pub calls: Vec<Call>,
        pub batches: usize,
        pub visible: std::sync::Arc<tokio::sync::Notify>,
    }
    impl Host for Recorder {
        async fn event(&mut self, event: Event) -> Result<(), Failure> {
            if let Event::Text(text) = event {
                self.text += &text;
                self.batches += 1;
                self.visible.notify_one();
            }
            Ok(())
        }
        async fn tool(&mut self, call: Call) -> Result<String, Failure> {
            self.calls.push(call);
            Ok("stored".into())
        }
    }

    struct Script(Vec<&'static str>);
    impl Model for Script {
        fn input_bytes(&self) -> Result<u64, Failure> {
            Ok(10)
        }
        async fn generate(
            &mut self,
            host: &mut impl Host,
            _: u64,
            started: &mut bool,
            _cancel: &mut (impl Future<Output = ()> + Unpin),
        ) -> Result<Reply, Failure> {
            let step = self.0.remove(0);
            *started = step != "offline";
            if step == "partial" {
                host.event(Event::Text("prefix".into())).await?;
            }
            if matches!(step, "partial" | "offline") {
                return Err(Failure::ProviderUnreachable);
            }
            let calls = if step == "tool" {
                vec![Call {
                    id: "a".into(),
                    name: "save".into(),
                    arguments: Value::Null,
                }]
            } else {
                vec![]
            };
            Ok(Reply {
                text: step.into(),
                input: Some(10),
                output: Some(1),
                calls,
            })
        }
        fn results(&mut self, results: Vec<String>) {
            assert_eq!(results, ["stored"])
        }
    }

    #[tokio::test]
    async fn retry_only_before_output_and_charge_attempts() {
        let mut host = Recorder::default();
        let mut budget = Budget {
            calls: 4,
            tokens: 20000,
        };
        let mut script = Script(vec!["tool", "offline", "answer", "partial"]);
        assert_eq!(
            budget
                .drive(&mut script, &mut host, std::future::pending())
                .await
                .unwrap(),
            "answer"
        );
        assert_eq!(host.calls.len(), 1);
        assert_eq!(budget.calls, 1);
        budget.calls = 2;
        assert_eq!(
            budget
                .drive(&mut script, &mut host, std::future::pending())
                .await,
            Err(Failure::ProviderUnreachable)
        );
        assert_eq!(host.text, "prefix");
        assert_eq!(budget.calls, 1);
    }

    #[tokio::test]
    async fn full_history_and_eight_tools_fit_the_run_budget() {
        struct LongChat {
            request: String,
            calls: u64,
        }
        impl Model for LongChat {
            fn input_bytes(&self) -> Result<u64, Failure> {
                Ok(self.request.len() as u64)
            }
            async fn generate(
                &mut self,
                _: &mut impl Host,
                max: u64,
                started: &mut bool,
                _: &mut (impl Future<Output = ()> + Unpin),
            ) -> Result<Reply, Failure> {
                assert_eq!(max, 16_384);
                *started = true;
                let calls = if self.calls < 8 {
                    vec![Call {
                        id: self.calls.to_string(),
                        name: "read_issue".into(),
                        arguments: Value::Null,
                    }]
                } else {
                    vec![]
                };
                let input = 16_000 + self.calls * 2_000;
                self.calls += 1;
                Ok(Reply {
                    text: "done".into(),
                    calls,
                    input: Some(input),
                    output: Some(500),
                })
            }
            fn results(&mut self, _: Vec<String>) {
                self.request.push_str(&"x".repeat(6000));
            }
        }
        let mut budget = Budget {
            calls: 16,
            tokens: 256_000,
        };
        let mut host = Recorder::default();
        let mut model = LongChat {
            request: "가".repeat(16_000),
            calls: 0,
        };
        assert_eq!(
            budget
                .drive(&mut model, &mut host, std::future::pending())
                .await
                .unwrap(),
            "done"
        );
        assert_eq!(host.calls.len(), 8);
        assert_eq!(budget.tokens, 35_500);
    }

    #[tokio::test]
    async fn no_effect_after_limits() {
        let mut host = Recorder::default();
        for (calls, tokens) in [(0, 50), (1, 50), (3, 10), (3, 11)] {
            let mut budget = Budget { calls, tokens };
            assert_eq!(
                budget
                    .drive(&mut Script(vec!["tool"]), &mut host, std::future::pending())
                    .await,
                Err(Failure::LimitReached)
            );
        }
        assert!(host.calls.is_empty());
    }
}
