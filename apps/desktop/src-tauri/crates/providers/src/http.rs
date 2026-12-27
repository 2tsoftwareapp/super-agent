//! Thin HTTP layer: POST with SSE streaming, shared by all providers.
//!
//! Resilience: connect/first-byte/idle timeouts, bounded exponential backoff with
//! jitter for retryable statuses (429/5xx, honouring `Retry-After`). Dropping the
//! returned stream drops the underlying connection, which is how "Stop" aborts.

use crate::sse::SseDecoder;
use crate::{EventStream, ProviderError, StreamEvent};
use futures_util::StreamExt;
use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub struct HttpPolicy {
    pub connect_timeout: Duration,
    /// Max wait for response headers (first byte) after the request is sent.
    pub first_byte_timeout: Duration,
    /// Max silence between two chunks of an open stream.
    pub idle_timeout: Duration,
    pub max_retries: u32,
    pub base_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for HttpPolicy {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(15),
            first_byte_timeout: Duration::from_secs(90),
            idle_timeout: Duration::from_secs(60),
            max_retries: 3,
            base_backoff: Duration::from_millis(500),
            max_backoff: Duration::from_secs(8),
        }
    }
}

/// Shared client with a connect timeout. No overall timeout: streams may legitimately run long.
pub fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(HttpPolicy::default().connect_timeout)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500 | 502 | 503 | 504)
}

/// Delay before retry number `attempt` (0-based). `jitter` is in [0,1): the result is in
/// [d/2, d] of the exponential value; a server `Retry-After` wins when larger, capped at max_backoff*4.
pub fn backoff_delay(
    policy: &HttpPolicy,
    attempt: u32,
    retry_after: Option<Duration>,
    jitter: f64,
) -> Duration {
    let exp = policy
        .base_backoff
        .saturating_mul(1u32 << attempt.min(16))
        .min(policy.max_backoff);
    let jittered = exp.mul_f64(0.5 + 0.5 * jitter.clamp(0.0, 1.0));
    match retry_after {
        Some(ra) => ra.min(policy.max_backoff * 4).max(jittered),
        None => jittered,
    }
}

pub(crate) fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let raw = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    // HTTP-date form: wait until that instant (zero if already past).
    let when = httpdate::parse_http_date(raw).ok()?;
    Some(
        when.duration_since(std::time::SystemTime::now())
            .unwrap_or_default(),
    )
}

pub(crate) fn jitter() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    (nanos % 1000) as f64 / 1000.0
}

/// Wrap a byte stream so that silence longer than `idle` yields one `Err` and ends the stream.
pub fn with_idle_timeout<S, B, E>(
    stream: S,
    idle: Duration,
) -> impl futures_util::Stream<Item = Result<B, String>>
where
    S: futures_util::Stream<Item = Result<B, E>> + Unpin,
    E: std::fmt::Display,
{
    futures_util::stream::unfold(Some(stream), move |state| async move {
        let mut inner = state?;
        match tokio::time::timeout(idle, inner.next()).await {
            Ok(Some(item)) => Some((item.map_err(|e| e.to_string()), Some(inner))),
            Ok(None) => None,
            Err(_) => Some((
                Err(format!(
                    "no data for {}s (idle timeout)",
                    idle.as_secs().max(1)
                )),
                None,
            )),
        }
    })
}

/// POST `body` to `url` with headers, stream SSE bytes through `map` per event.
/// `map` is a stateful closure factory — the mapper is created fresh per stream.
pub async fn post_sse<M, F>(
    client: &reqwest::Client,
    url: &str,
    headers: Vec<(String, String)>,
    body: serde_json::Value,
    make_mapper: F,
    mut drain: impl FnMut(&mut M, &crate::sse::SseEvent) -> Vec<StreamEvent> + Send + 'static,
) -> Result<EventStream, ProviderError>
where
    M: Send + 'static,
    F: FnOnce() -> M + Send,
{
    let policy = HttpPolicy::default();
    let mut attempt = 0u32;
    let resp = loop {
        let mut req = client.post(url).json(&body);
        for (k, v) in &headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let sent = tokio::time::timeout(policy.first_byte_timeout, req.send()).await;
        let (err, retry_after) = match sent {
            Err(_) => (
                ProviderError::Network(format!(
                    "no response within {}s",
                    policy.first_byte_timeout.as_secs()
                )),
                None,
            ),
            Ok(Err(e)) => {
                let retryable = e.is_connect() || e.is_timeout();
                let err = ProviderError::Network(e.to_string());
                if !retryable {
                    return Err(err);
                }
                (err, None)
            }
            Ok(Ok(resp)) => {
                let status = resp.status().as_u16();
                if (200..300).contains(&status) {
                    break resp;
                }
                let retry_after = parse_retry_after(resp.headers());
                // A server may send error headers then stall: bound the body read too.
                let text = tokio::time::timeout(policy.first_byte_timeout, resp.text())
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                let err = match status {
                    401 | 403 => ProviderError::Auth(text),
                    429 => ProviderError::RateLimited {
                        retry_after_ms: retry_after.map(|d| d.as_millis() as u64),
                    },
                    _ => ProviderError::Api { status, body: text },
                };
                if !is_retryable_status(status) {
                    return Err(err);
                }
                (err, retry_after)
            }
        };
        if attempt >= policy.max_retries {
            return Err(err);
        }
        tokio::time::sleep(backoff_delay(&policy, attempt, retry_after, jitter())).await;
        attempt += 1;
    };
    let mut mapper = make_mapper();
    // Idle timeout: end the stream with an error event if the server goes silent.
    let idle = policy.idle_timeout;
    let stream = with_idle_timeout(resp.bytes_stream(), idle);
    let events = stream.scan(
        (SseDecoder::new(), Vec::<StreamEvent>::new()),
        move |(decoder, _), chunk| {
            let mut batch = Vec::new();
            match chunk {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    for sse in decoder.feed(&text) {
                        batch.extend(drain(&mut mapper, &sse));
                    }
                }
                Err(e) => batch.push(StreamEvent::Error {
                    message: format!("stream error: {e}"),
                }),
            }
            futures_util::future::ready(Some(batch))
        },
    );
    // flatten batches into individual events, empty batches dropped
    let flat = events.flat_map(|batch| futures_util::stream::iter(batch.into_iter().map(Ok)));
    Ok(Box::pin(flat))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_parses_seconds_and_http_date() {
        use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};
        let mut h = HeaderMap::new();
        h.insert(RETRY_AFTER, HeaderValue::from_static("7"));
        assert_eq!(parse_retry_after(&h), Some(Duration::from_secs(7)));
        h.insert(
            RETRY_AFTER,
            HeaderValue::from_static("Wed, 21 Oct 2015 07:28:00 GMT"),
        );
        assert_eq!(parse_retry_after(&h), Some(Duration::ZERO));
        let future =
            httpdate::fmt_http_date(std::time::SystemTime::now() + Duration::from_secs(60));
        h.insert(RETRY_AFTER, HeaderValue::from_str(&future).unwrap());
        assert!(parse_retry_after(&h).unwrap() > Duration::from_secs(50));
        h.insert(RETRY_AFTER, HeaderValue::from_static("garbage"));
        assert_eq!(parse_retry_after(&h), None);
    }

    #[test]
    fn retryable_statuses() {
        for s in [408, 429, 500, 502, 503, 504] {
            assert!(is_retryable_status(s));
        }
        for s in [400, 401, 403, 404, 422] {
            assert!(!is_retryable_status(s));
        }
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        let p = HttpPolicy::default();
        let d0 = backoff_delay(&p, 0, None, 1.0);
        let d2 = backoff_delay(&p, 2, None, 1.0);
        let d9 = backoff_delay(&p, 9, None, 1.0);
        assert_eq!(d0, Duration::from_millis(500));
        assert_eq!(d2, Duration::from_secs(2));
        assert_eq!(d9, p.max_backoff);
        // jitter lowers it to at least half
        assert_eq!(backoff_delay(&p, 2, None, 0.0), Duration::from_secs(1));
    }

    #[test]
    fn retry_after_is_honoured_but_bounded() {
        let p = HttpPolicy::default();
        assert_eq!(
            backoff_delay(&p, 0, Some(Duration::from_secs(5)), 0.5),
            Duration::from_secs(5)
        );
        assert_eq!(
            backoff_delay(&p, 0, Some(Duration::from_secs(3600)), 0.5),
            p.max_backoff * 4
        );
    }

    /// Tiny HTTP server: `script` decides what each connection gets.
    async fn serve(
        script: Vec<&'static str>,
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let n = h.fetch_add(1, Ordering::SeqCst);
                let reply = script[n.min(script.len() - 1)];
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock.write_all(reply.as_bytes()).await;
                    // keep the socket open briefly so the client reads a full response
                    tokio::time::sleep(Duration::from_millis(200)).await;
                });
            }
        });
        (format!("http://{addr}/"), hits)
    }

    const R503: &str =
        "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 0\r\nContent-Length: 0\r\n\r\n";
    const R401: &str = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\n\r\nno";
    const R200: &str =
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 0\r\n\r\n";

    #[tokio::test]
    async fn retries_503_then_succeeds() {
        let (url, hits) = serve(vec![R503, R503, R200]).await;
        let client = build_client();
        let res = post_sse(
            &client,
            &url,
            vec![],
            serde_json::json!({}),
            || (),
            |_, _| vec![],
        )
        .await;
        assert!(res.is_ok(), "{:?}", res.err());
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn idle_stream_times_out() {
        let pending = futures_util::stream::pending::<Result<Vec<u8>, String>>();
        let mut s = Box::pin(with_idle_timeout(pending, Duration::from_millis(50)));
        let first = s.next().await.unwrap();
        assert!(first.unwrap_err().contains("idle timeout"));
        assert!(s.next().await.is_none());
    }

    #[tokio::test]
    async fn does_not_retry_auth_errors() {
        let (url, hits) = serve(vec![R401]).await;
        let client = build_client();
        let res = post_sse(
            &client,
            &url,
            vec![],
            serde_json::json!({}),
            || (),
            |_, _| vec![],
        )
        .await;
        assert!(matches!(res, Err(ProviderError::Auth(_))));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn gives_up_after_max_retries() {
        let (url, hits) = serve(vec![R503]).await;
        let client = build_client();
        let res = post_sse(
            &client,
            &url,
            vec![],
            serde_json::json!({}),
            || (),
            |_, _| vec![],
        )
        .await;
        assert!(matches!(res, Err(ProviderError::Api { status: 503, .. })));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 4); // 1 + 3 retries
    }
}
