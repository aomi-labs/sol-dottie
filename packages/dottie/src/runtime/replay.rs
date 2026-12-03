//! Recorded provider responses for native tests that run whole tools
//! without a fixture file (`tests/*.rs`): installed on the test's thread,
//! they answer every read by its cache key and say which secret slots
//! have a value. Never compiled into the component.
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::{BTreeMap, BTreeSet};

#[cfg(not(target_arch = "wasm32"))]
std::thread_local! {
    static REPLAY: std::cell::RefCell<Option<Replay>> = const { std::cell::RefCell::new(None) };
}

#[cfg(not(target_arch = "wasm32"))]
struct Replay {
    responses: BTreeMap<String, Value>,
    secrets: BTreeSet<String>,
}

/// Answers this thread's reads from `responses` until [`clear`]. A
/// `$recorded_at` entry freezes the clock at recording time.
#[cfg(not(target_arch = "wasm32"))]
pub fn install(responses: BTreeMap<String, Value>, secrets: &[&str]) {
    if let Some(at) = responses.get("$recorded_at").and_then(Value::as_i64) {
        crate::view::freeze_clock(at);
    }
    REPLAY.with(|r| {
        *r.borrow_mut() = Some(Replay {
            responses,
            secrets: secrets.iter().map(|s| s.to_string()).collect(),
        })
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub fn clear() {
    REPLAY.with(|r| *r.borrow_mut() = None);
}

/// `None` when no replay is installed; `Some(None)` for a key it lacks.
pub(crate) fn lookup(key: &str) -> Option<Option<Value>> {
    #[cfg(not(target_arch = "wasm32"))]
    return REPLAY.with(|r| {
        r.borrow()
            .as_ref()
            .map(|replay| replay.responses.get(key).cloned())
    });
    #[cfg(target_arch = "wasm32")]
    {
        let _ = key;
        None
    }
}

/// Whether a secret slot has a value: the replay's list, else the host's.
pub(crate) fn has_secret(slot: &str) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(has) = REPLAY.with(|r| {
        r.borrow()
            .as_ref()
            .map(|replay| replay.secrets.contains(slot))
    }) {
        return has;
    }
    aomi_sdk::secrets::has(slot)
}
