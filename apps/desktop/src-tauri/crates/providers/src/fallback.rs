//! Fallback chain: when a provider fails with a retryable error, continue on the next one.

use crate::{CompletionRequest, EventStream, Provider, ProviderError};
use async_trait::async_trait;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Route {
    pub provider: Box<dyn Provider>,
    pub model: String,
}

/// Reports a switch: `(from_label, to_label, reason)`.
pub type OnSwitch = Box<dyn Fn(&str, &str, &str) + Send + Sync>;

pub struct FallbackProvider {
    routes: Vec<Route>,
    /// Route in use. It only moves forward, so a tool loop stays on the fallback.
    active: AtomicUsize,
    on_switch: OnSwitch,
}

/// Worth trying another provider: rate limits, network failures and server errors.
/// The HTTP layer has already retried these with backoff.
pub fn is_retryable(error: &ProviderError) -> bool {
    match error {
        ProviderError::RateLimited { .. } | ProviderError::Network(_) => true,
        ProviderError::Api { status, .. } => *status == 429 || *status >= 500,
        _ => false,
    }
}

impl Route {
    fn label(&self) -> String {
        format!("{} · {}", self.provider.display_name(), self.model)
    }
}

impl FallbackProvider {
    /// `routes` must not be empty.
    pub fn new(routes: Vec<Route>, on_switch: OnSwitch) -> Self {
        assert!(!routes.is_empty(), "a fallback chain needs a route");
        Self {
            routes,
            active: AtomicUsize::new(0),
            on_switch,
        }
    }

    pub fn active_model(&self) -> &str {
        &self.routes[self.active.load(Ordering::Relaxed)].model
    }
}

#[async_trait]
impl Provider for FallbackProvider {
    fn id(&self) -> &str {
        self.routes[self.active.load(Ordering::Relaxed)]
            .provider
            .id()
    }
    fn display_name(&self) -> &str {
        self.routes[self.active.load(Ordering::Relaxed)]
            .provider
            .display_name()
    }

    /// `req.model` is replaced by the model of whichever route serves the request.
    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        let mut index = self.active.load(Ordering::Relaxed);
        loop {
            let route = &self.routes[index];
            let mut attempt = req.clone();
            attempt.model = route.model.clone();
            match route.provider.complete(attempt).await {
                Ok(stream) => return Ok(stream),
                Err(error) if is_retryable(&error) && index + 1 < self.routes.len() => {
                    index += 1;
                    self.active.store(index, Ordering::Relaxed);
                    (self.on_switch)(
                        &route.label(),
                        &self.routes[index].label(),
                        &error.to_string(),
                    );
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn list_models(&self) -> Result<Vec<String>, ProviderError> {
        self.routes[self.active.load(Ordering::Relaxed)]
            .provider
            .list_models()
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Fixed(Option<u16>);

    #[async_trait]
    impl Provider for Fixed {
        fn id(&self) -> &str {
            "fixed"
        }
        fn display_name(&self) -> &str {
            "Fixed"
        }
        async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
            match self.0 {
                Some(status) => Err(ProviderError::Api {
                    status,
                    body: String::new(),
                }),
                None => Ok(Box::pin(futures_util::stream::empty())),
            }
        }
        async fn list_models(&self) -> Result<Vec<String>, ProviderError> {
            Ok(vec![])
        }
    }

    fn chain(first: u16) -> (FallbackProvider, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let route = |status, model: &str| Route {
            provider: Box::new(Fixed(status)),
            model: model.into(),
        };
        let provider = FallbackProvider::new(
            vec![route(Some(first), "a"), route(None, "b")],
            Box::new(move |from, to, _| log.lock().unwrap().push(format!("{from} -> {to}"))),
        );
        (provider, seen)
    }

    fn request() -> CompletionRequest {
        CompletionRequest {
            model: "ignored".into(),
            system: None,
            messages: vec![],
            tools: vec![],
            max_tokens: 1,
        }
    }

    #[tokio::test]
    async fn switches_on_retryable_errors_only() {
        for status in [429, 503] {
            let (provider, seen) = chain(status);
            assert!(provider.complete(request()).await.is_ok());
            assert_eq!(provider.active_model(), "b");
            assert_eq!(*seen.lock().unwrap(), ["Fixed · a -> Fixed · b"]);
        }
        let (provider, seen) = chain(400);
        assert!(provider.complete(request()).await.is_err());
        assert_eq!(provider.active_model(), "a");
        assert!(seen.lock().unwrap().is_empty());
    }
}
