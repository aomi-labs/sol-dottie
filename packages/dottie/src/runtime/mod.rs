//! One tool call's request path. The sandbox runs every call on a fresh
//! instance, so this holds only what one call shares across its concurrent
//! reads: a cache, the identical requests in flight and recent failures.
//! Pacing per provider is the host's `[[network.pace]]` (see `aomi.toml`),
//! shared by every call of the package.
mod cache;
mod error;
pub mod replay;
mod turn;

pub use cache::{Cache, Hit};
pub use error::Fail;
pub use turn::{FOMO_KEY, GMGN_KEY, JUPITER_KEY, SETTINGS_TOKEN, Turn};

use aomi_sdk::http;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where a number came from; every reply lists the sources it used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Gmgn,
    Fomo,
    Jupiter,
    /// Solana JSON-RPC, through the host's `svm-read`.
    Rpc,
    Rugcheck,
    Fluxbeam,
    Solomon,
    /// Dottie's own settings store.
    Settings,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Gmgn => "gmgn",
            Source::Fomo => "fomo",
            Source::Jupiter => "jupiter",
            Source::Rpc => "rpc",
            Source::Rugcheck => "rugcheck",
            Source::Fluxbeam => "fluxbeam",
            Source::Solomon => "solomon",
            Source::Settings => "settings",
        }
    }

    pub fn parse(name: &str) -> Option<Source> {
        [
            Source::Gmgn,
            Source::Fomo,
            Source::Jupiter,
            Source::Rpc,
            Source::Rugcheck,
            Source::Fluxbeam,
            Source::Solomon,
            Source::Settings,
        ]
        .into_iter()
        .find(|s| s.name() == name)
    }
}

/// One cacheable read: its cache key and how long it stays fresh. A zero
/// TTL is never served fresh but still backs a stale answer.
pub struct Request {
    pub source: Source,
    pub key: String,
    pub ttl: Duration,
    /// Whether an older answer may stand in when the provider fails.
    pub stale_ok: bool,
    /// Whether a fresh cached answer may be served instead of a new read.
    pub reuse: bool,
}

impl Request {
    pub fn new(source: Source, key: impl Into<String>, ttl: Duration) -> Self {
        Self {
            source,
            key: key.into(),
            ttl,
            stale_ok: true,
            reuse: true,
        }
    }

    /// Never answer from an expired entry: quotes must be live.
    pub fn live_only(mut self) -> Self {
        self.stale_ok = false;
        self
    }

    /// Always read now; the answer still refreshes the cache for others.
    pub fn uncached(mut self) -> Self {
        self.reuse = false;
        self.live_only()
    }
}

/// How long a failure is shared with identical requests that were waiting
/// on it, so one slow board isn't retried back to back.
const FAILURE_TTL: Duration = Duration::from_secs(5);

type Slot = Arc<futures::lock::Mutex<()>>;

#[derive(Default)]
pub struct Runtime {
    pub cache: Cache,
    inflight: Mutex<HashMap<String, Slot>>,
    failures: Mutex<HashMap<String, (std::time::Instant, Fail)>>,
}

impl Runtime {
    /// The one request path: fresh cache → wait for an identical request in
    /// flight → `send` → cache. When the provider says no, an older cached
    /// answer is served with its age.
    pub async fn fetch<F, Fut>(&self, turn: &Turn, req: Request, send: F) -> Result<Value, Fail>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Value, Fail>>,
    {
        if let Some(recorded) = replay::lookup(&req.key) {
            turn.used(req.source);
            let value = recorded.ok_or_else(|| {
                Fail::unavailable(req.source, format!("no recorded response for {}", req.key))
            })?;
            return match Fail::replayed(&value) {
                Some(fail) => Err(fail),
                None => Ok(value),
            };
        }
        if req.reuse
            && let Some(Hit::Fresh(value)) = self.cache.get(&req.key)
        {
            turn.used(req.source);
            return Ok(value);
        }
        let slot = self.slot(&req.key);
        let held = slot.lock().await;
        let result = self.fetch_held(turn, &req, send).await;
        drop(held);
        self.release(&req.key, slot);
        if result.is_ok() {
            turn.used(req.source);
        }
        result
    }

    async fn fetch_held<F, Fut>(&self, turn: &Turn, req: &Request, send: F) -> Result<Value, Fail>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Value, Fail>>,
    {
        // Someone else may have fetched it, or just failed, while we waited.
        if req.reuse
            && let Some(Hit::Fresh(value)) = self.cache.get(&req.key)
        {
            return Ok(value);
        }
        if let Some(fail) = self.recent_failure(&req.key) {
            return self.stale_or(turn, req, fail);
        }
        match send().await {
            Ok(value) => {
                self.cache.put(req.key.clone(), value.clone(), req.ttl);
                Ok(value)
            }
            Err(fail) => {
                if let Ok(mut failures) = self.failures.lock() {
                    failures.retain(|_, (at, _)| at.elapsed() < FAILURE_TTL);
                    failures.insert(req.key.clone(), (std::time::Instant::now(), fail.clone()));
                }
                self.stale_or(turn, req, fail)
            }
        }
    }

    fn recent_failure(&self, key: &str) -> Option<Fail> {
        let failures = self.failures.lock().ok()?;
        let (at, fail) = failures.get(key)?;
        (at.elapsed() < FAILURE_TTL).then(|| fail.clone())
    }

    fn stale_or(&self, turn: &Turn, req: &Request, fail: Fail) -> Result<Value, Fail> {
        if !fail.stale_ok() || !req.stale_ok {
            return Err(fail);
        }
        match self.cache.get(&req.key) {
            Some(Hit::Stale { value, age }) => {
                turn.gap(format!(
                    "{}; showing {} data from {} ago",
                    fail.message(),
                    req.source.name(),
                    crate::view::duration(age)
                ));
                Ok(value)
            }
            Some(Hit::Fresh(value)) => Ok(value),
            None => Err(fail),
        }
    }

    fn slot(&self, key: &str) -> Slot {
        let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(key.to_string()).or_default().clone()
    }

    fn release(&self, key: &str, slot: Slot) {
        let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        // Ours plus the map's: nobody else is waiting on this key.
        if Arc::strong_count(&slot) <= 2 {
            map.remove(key);
        }
    }
}

/// Sends one HTTP request through the host. A transport failure or a host
/// refusal (an unlisted host, a pacing queue that is full) is `Unavailable`
/// or `RateLimited`; the reply's `date` header sets the call's clock.
pub async fn send(source: Source, request: http::RequestBuilder) -> Result<http::Response, Fail> {
    match request.send().await {
        Ok(response) => {
            crate::view::observe_date(response.headers());
            Ok(response)
        }
        Err(e) if e.code.contains("pace") || e.code.contains("rate") => Err(Fail::RateLimited {
            source,
            retry_after_s: 5,
        }),
        Err(e) => Err(Fail::unavailable(
            source,
            format!("request failed ({})", e.code),
        )),
    }
}

/// Waits `wait` (a transaction landing, a short 429 reset). Natively the
/// mock host answers at once, so tests never wait.
pub async fn sleep(wait: Duration) {
    #[cfg(target_arch = "wasm32")]
    wstd::task::sleep(wait.into()).await;
    #[cfg(not(target_arch = "wasm32"))]
    let _ = wait;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn req(key: &str) -> Request {
        Request::new(Source::Rpc, key, Duration::from_secs(30))
    }

    #[test]
    fn identical_requests_share_one_call() {
        let rt = Runtime::default();
        let turn = Turn::default();
        let calls = AtomicU32::new(0);
        let send = || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(json!(7))
        };
        let (a, b) = aomi_sdk::testing::block_on(async {
            futures::join!(
                rt.fetch(&turn, req("k"), send),
                rt.fetch(&turn, req("k"), send)
            )
        });
        assert_eq!((a.unwrap(), b.unwrap()), (json!(7), json!(7)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(rt.inflight.lock().unwrap().is_empty());
        assert_eq!(turn.sources(), [Source::Rpc]);
    }

    #[test]
    fn outages_fall_back_to_stale_with_age() {
        let rt = Runtime::default();
        let turn = Turn::default();
        use aomi_sdk::testing::block_on as run;
        rt.cache.put("k".into(), json!(1), Duration::ZERO);
        let out = run(rt.fetch(&turn, req("k"), || async {
            Err(Fail::unavailable(Source::Rpc, "down"))
        }));
        assert_eq!(out.unwrap(), json!(1));
        assert!(turn.gaps()[0].starts_with("rpc: down; showing rpc data from"));
        // Within a few seconds the same key reuses that failure, no resend.
        let out = run(rt.fetch(&turn, req("k"), || async {
            panic!("a failure seconds ago is shared, not retried")
        }));
        assert_eq!(out.unwrap(), json!(1));
        // A missing token isn't an outage: no stale substitute.
        rt.cache.put("k2".into(), json!(2), Duration::ZERO);
        let out = run(rt.fetch(&turn, req("k2"), || async {
            Err(Fail::NotFound("no such token".into()))
        }));
        assert_eq!(out.unwrap_err(), Fail::NotFound("no such token".into()));
        // Live-only reads never fall back.
        rt.cache.put("q".into(), json!(3), Duration::ZERO);
        let out = run(rt.fetch(&turn, req("q").live_only(), || async {
            Err(Fail::unavailable(Source::Jupiter, "down"))
        }));
        assert!(out.is_err());
    }
}
