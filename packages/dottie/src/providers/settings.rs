//! Dottie's settings store: one small JSON document per host account in
//! Cloudflare KV, behind the settings Worker (`worker/index.js`).
use crate::runtime::{Fail, Request, Runtime, Source, Turn, send};
use aomi_sdk::http;
use serde_json::Value;
use std::time::Duration;

const TTL: Duration = Duration::from_secs(60);
/// The settings Worker's host; it must match `[network] hosts` and the
/// `DOTTIE_SETTINGS_TOKEN` slot's hosts in `aomi.toml`.
pub const HOST: &str = "dottie-settings.aomi-labs.workers.dev";

#[derive(Clone, Copy)]
pub struct Settings<'a> {
    rt: &'a Runtime,
    turn: &'a Turn,
}

impl<'a> Settings<'a> {
    pub fn new(rt: &'a Runtime, turn: &'a Turn) -> Self {
        Self { rt, turn }
    }

    /// The account's saved document; `{}` when it has none.
    pub async fn get(self, account: &str) -> Result<Value, Fail> {
        self.store()?;
        let request = Request::new(Source::Settings, key(account), TTL).live_only();
        self.rt
            .fetch(self.turn, request, || async {
                let url = format!("https://{HOST}/api/settings/{account}");
                read(send(Source::Settings, http::get(url)).await?)
            })
            .await
    }

    /// Replaces the account's document; later reads see it at once.
    pub async fn put(self, account: &str, doc: &Value) -> Result<(), Fail> {
        self.store()?;
        let url = format!("https://{HOST}/api/settings/{account}");
        read(send(Source::Settings, http::put(url).json(doc)).await?)?;
        self.rt.cache.put(key(account), doc.clone(), TTL);
        Ok(())
    }

    /// The store is usable when the host holds its token; it injects it
    /// as `Authorization: Bearer`.
    fn store(self) -> Result<(), Fail> {
        if self.turn.keyed(Source::Settings) {
            Ok(())
        } else {
            Err(Fail::Unconfigured(Source::Settings))
        }
    }
}

fn key(account: &str) -> String {
    format!("settings:{account}")
}

fn read(response: http::Response) -> Result<Value, Fail> {
    match response.status() {
        200..=299 => response
            .json()
            .map_err(|_| Fail::bad(Source::Settings, "reply not JSON")),
        401 | 403 => Err(Fail::Unconfigured(Source::Settings)),
        status => Err(Fail::unavailable(
            Source::Settings,
            format!("HTTP {status}"),
        )),
    }
}
