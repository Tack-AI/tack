//! Provider event wrapper: emits `before_provider_request` before the request
//! and `after_provider_response` once per HTTP attempt (status + headers), so
//! extensions can read `retry-after` and rate-limit information even for
//! failed and retried requests (upstream #12502/#12376).
//!
//! Payloads carry no message bodies, so plugins cannot exfiltrate
//! conversation content by default.

use std::sync::Arc;

use tack_ai::provider::{Provider, ResponseObserver, StreamOptions};
use tack_ai::stream::AssistantMessageEventStream;
use tack_ai::types::{Context, Model};

/// Anything that accepts lifecycle events (ExtensionManager implements it).
pub trait EventSink: Send + Sync + std::fmt::Debug {
    fn notify(&self, event: &str, payload: serde_json::Value);
}

/// Wraps a provider and fires provider-boundary lifecycle events.
#[derive(Debug)]
pub struct ExtNotifyProvider {
    inner: Arc<dyn Provider>,
    sink: Arc<dyn EventSink>,
}

impl ExtNotifyProvider {
    pub fn new(inner: Arc<dyn Provider>, sink: Arc<dyn EventSink>) -> Self {
        ExtNotifyProvider { inner, sink }
    }
}

impl Provider for ExtNotifyProvider {
    fn stream(
        &self,
        model: &Model,
        context: &Context,
        mut options: StreamOptions,
    ) -> AssistantMessageEventStream {
        self.sink.notify(
            "before_provider_request",
            serde_json::json!({
                "provider": model.provider,
                "model": model.id,
                "messageCount": context.messages.len(),
                "toolCount": context.tools.len(),
                "hasSystemPrompt": context.system_prompt.is_some(),
            }),
        );

        // Observe the HTTP layer directly: one event per attempt, with the
        // response's status and headers, before its body is consumed.
        let sink = self.sink.clone();
        let provider = model.provider.clone();
        let model_id = model.id.clone();
        options.on_http_response = Some(ResponseObserver(Arc::new(move |response| {
            sink.notify(
                "after_provider_response",
                serde_json::json!({
                    "provider": provider,
                    "model": model_id,
                    "status": response.status,
                    "headers": response.headers,
                }),
            );
        })));

        self.inner.stream(model, context, options)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::Value;
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use tack_ai::provider::HttpResponseInfo;
    use tack_ai::stream::event_stream;
    use tack_ai::types::{AssistantMessage, StopReason};

    #[derive(Debug, Default)]
    struct RecordingSink(Mutex<Vec<(String, Value)>>);

    impl EventSink for RecordingSink {
        fn notify(&self, event: &str, payload: Value) {
            self.0.lock().unwrap().push((event.to_string(), payload));
        }
    }

    /// Reports one HTTP response per attempt, exactly like the adapters do.
    #[derive(Debug)]
    struct FakeProvider;

    impl Provider for FakeProvider {
        fn stream(
            &self,
            model: &Model,
            _context: &Context,
            options: StreamOptions,
        ) -> AssistantMessageEventStream {
            if let Some(observer) = &options.on_http_response {
                (observer.0)(HttpResponseInfo {
                    status: 429,
                    headers: BTreeMap::from([("retry-after".to_string(), "7".to_string())]),
                });
            }
            let (sender, stream) = event_stream();
            let mut message = AssistantMessage::pending(model);
            message.stop_reason = StopReason::Stop;
            sender.end(message);
            stream
        }
    }

    fn model() -> Model {
        Model {
            rank: None,
            label: None,
            id: "m".into(),
            name: "m".into(),
            api: "openai-completions".into(),
            provider: "openai".into(),
            base_url: "https://api.openai.com/v1".into(),
            reasoning: false,
            thinking_level_map: None,
            input: vec![],
            cost: Default::default(),
            context_window: 128_000,
            max_tokens: 8192,
            sampling_params: None,
            headers: None,
            compat: None,
        }
    }

    /// Upstream #12502: `after_provider_response` carries the HTTP status and
    /// headers (here a rate-limit `retry-after`), not end-of-stream usage.
    #[test]
    fn after_provider_response_reports_status_and_headers() {
        let sink = Arc::new(RecordingSink::default());
        let provider = ExtNotifyProvider::new(Arc::new(FakeProvider), sink.clone());
        let _stream = provider.stream(&model(), &Context::default(), StreamOptions::default());

        let events = sink.0.lock().unwrap();
        let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            vec!["before_provider_request", "after_provider_response"]
        );
        let payload = &events[1].1;
        assert_eq!(payload["status"], Value::from(429));
        assert_eq!(payload["headers"]["retry-after"], Value::from("7"));
        assert_eq!(payload["provider"], Value::from("openai"));
        assert_eq!(payload["model"], Value::from("m"));
    }
}
