//! Per-tool-call context: which keys are configured, the thread and wallet
//! the call belongs to, and the gaps and sources the reply must disclose.
//! Shared by reference across the concurrent reads of one tool call.
use super::Source;
use aomi_sdk::{Ctx, Family};
use std::collections::BTreeSet;
use std::sync::Mutex;

/// Secret slots from `aomi.toml`. The host injects each into its
/// provider's requests; the package only learns whether it is set.
pub const GMGN_KEY: &str = "GMGN_API_KEY";
pub const FOMO_KEY: &str = "FOMO_API_KEY";
pub const JUPITER_KEY: &str = "JUPITER_API_KEY";
pub const SETTINGS_TOKEN: &str = "DOTTIE_SETTINGS_TOKEN";

#[derive(Default)]
pub struct Turn {
    /// The chat thread; budgets that should be per answer key on it.
    pub thread: String,
    /// The user's connected Solana wallet (base58, case kept): the funds
    /// address when it differs from the signer.
    pub wallet: Option<String>,
    /// The host account the chat belongs to; `None` for guests.
    pub account: Option<String>,
    keys: BTreeSet<Source>,
    notes: Mutex<Notes>,
}

#[derive(Default)]
struct Notes {
    gaps: Vec<String>,
    sources: BTreeSet<Source>,
}

impl Turn {
    pub fn new(ctx: &Ctx) -> Self {
        let wallet = ctx
            .wallet(Family::Svm)
            .map(|w| w.operating_address.as_deref().unwrap_or(&w.address))
            .and_then(|a| crate::view::address(a).ok());
        // It becomes a URL path segment in the settings store.
        let account = ctx
            .account_id
            .as_deref()
            .filter(|a| {
                (1..=128).contains(&a.len())
                    && a.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
            .map(str::to_string);
        let keys = [
            (Source::Gmgn, GMGN_KEY),
            (Source::Fomo, FOMO_KEY),
            (Source::Jupiter, JUPITER_KEY),
            (Source::Settings, SETTINGS_TOKEN),
        ]
        .into_iter()
        .filter(|(_, slot)| super::replay::has_secret(slot))
        .map(|(source, _)| source)
        .collect();
        Self {
            thread: ctx.thread_id.clone(),
            wallet,
            account,
            keys,
            notes: Mutex::default(),
        }
    }

    /// Whether the host has a key for this source.
    pub fn keyed(&self, source: Source) -> bool {
        self.keys.contains(&source)
    }

    /// Something the reply is missing or approximating, said once.
    pub fn gap(&self, gap: impl Into<String>) {
        let gap = gap.into();
        if let Ok(mut notes) = self.notes.lock()
            && !notes.gaps.contains(&gap)
        {
            notes.gaps.push(gap);
        }
    }

    pub fn used(&self, source: Source) {
        if let Ok(mut notes) = self.notes.lock() {
            notes.sources.insert(source);
        }
    }

    pub fn gaps(&self) -> Vec<String> {
        self.notes
            .lock()
            .map(|n| n.gaps.clone())
            .unwrap_or_default()
    }

    pub fn sources(&self) -> Vec<Source> {
        self.notes
            .lock()
            .map(|n| n.sources.iter().copied().collect())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn with_keys(gmgn: bool, fomo: bool) -> Self {
        let mut keys = BTreeSet::new();
        if gmgn {
            keys.insert(Source::Gmgn);
        }
        if fomo {
            keys.insert(Source::Fomo);
        }
        Self {
            thread: "test".into(),
            keys,
            ..Self::default()
        }
    }
}
