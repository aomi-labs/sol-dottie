//! Structured wallet reads. Filtered pages hand back a self-contained
//! cursor (the provider page the rows came from and how many were already
//! shown), so response size limits cannot silently skip trades and no state
//! has to outlive the call.
use super::market::{Kind, known};
use crate::providers::gmgn::{Gmgn, types::Activity};
use crate::providers::jupiter::Jupiter;
use crate::providers::rpc::Rpc;
use crate::providers::{pubkey, signature};
use crate::runtime::{Fail, Runtime, Source, Turn};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CURSOR_MAX: usize = 4096;

/// What a `next_cursor` carries.
#[derive(Deserialize, Serialize)]
struct Cursor {
    /// Hash of the wallet and filters the cursor belongs to.
    scope: String,
    at: i64,
    /// Provider page the pending rows came from; `None` is the first page.
    from: Option<Value>,
    /// Filtered rows of that page already returned.
    skip: usize,
}

struct Page {
    scope: String,
    at: i64,
    from: Option<Value>,
    skip: usize,
    rows: Vec<Value>,
    next: Option<Value>,
}

fn scope_hash(scope: &Value) -> String {
    let digest = Sha256::digest(scope.to_string().as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn start(scope: Value, cursor: Option<&str>) -> Result<Page, Fail> {
    let scope = scope_hash(&scope);
    let Some(cursor) = cursor else {
        // Stamped when the page is finished, after the reads, so a
        // provider's clock is used when one answered.
        return Ok(Page {
            scope,
            at: 0,
            from: None,
            skip: 0,
            rows: vec![],
            next: None,
        });
    };
    let invalid = || Fail::Invalid("invalid page cursor; start again without cursor".into());
    if cursor.len() > CURSOR_MAX
        || !cursor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(invalid());
    }
    let saved: Cursor = B64
        .decode(cursor)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .ok_or_else(invalid)?;
    if saved.scope != scope {
        return Err(Fail::Invalid(
            "cursor does not match this wallet and filters".into(),
        ));
    }
    Ok(Page {
        scope,
        at: saved.at,
        from: saved.from,
        skip: saved.skip,
        rows: vec![],
        next: None,
    })
}

fn seal(cursor: &Cursor) -> Option<String> {
    let sealed = B64.encode(serde_json::to_vec(cursor).ok()?);
    (sealed.len() <= CURSOR_MAX).then_some(sealed)
}

/// Returns up to `limit` rows after the ones a cursor already showed.
fn finish(mut page: Page, limit: usize) -> Value {
    if page.at == 0 {
        page.at = crate::view::now();
    }
    let shown = page.skip.min(page.rows.len());
    page.rows.drain(..shown);
    let mut items = vec![];
    // Budget before making the continuation: envelope trimming must never
    // remove an item that the next cursor has already advanced past.
    while !page.rows.is_empty() && items.len() < limit {
        let row = page.rows.remove(0);
        items.push(row);
        if crate::view::size(&json!({"items":items})) > 1900 && items.len() > 1 {
            page.rows.insert(0, items.pop().unwrap());
            break;
        }
    }
    let cursor = if !page.rows.is_empty() {
        Some(Cursor {
            scope: page.scope,
            at: page.at,
            from: page.from,
            skip: shown + items.len(),
        })
    } else {
        page.next.map(|next| Cursor {
            scope: page.scope,
            at: page.at,
            from: Some(next),
            skip: 0,
        })
    };
    let cursor = cursor.as_ref().and_then(seal);
    let more = cursor.is_some();
    json!({"items":items,"has_more":more,"next_cursor":cursor,"snapshot_at":page.at})
}

pub struct HistoryQuery<'a> {
    pub wallet: &'a str,
    pub token: Option<&'a str>,
    pub side: Option<&'a str>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub min_usd: f64,
    pub limit: usize,
    pub cursor: Option<&'a str>,
}

pub async fn history(rt: &Runtime, turn: &Turn, q: HistoryQuery<'_>) -> Result<Value, Fail> {
    let scope = json!([
        "history", q.wallet, q.token, q.side, q.from, q.to, q.min_usd
    ]);
    let mut page = start(scope, q.cursor)?;
    {
        let next = page.from.clone();
        let data = Gmgn::new(rt, turn)
            .activity_page(q.wallet, q.token, next.as_ref().and_then(Value::as_str))
            .await?;
        let rows = data["activities"]
            .as_array()
            .filter(|r| r.len() <= 50)
            .ok_or_else(|| Fail::bad(Source::Gmgn, "wallet history page missing or too large"))?;
        for value in rows {
            let row: Activity = crate::providers::parse(Source::Gmgn, value.clone())?;
            if pubkey(&row.token.address).is_err()
                || signature(&row.tx_hash).is_err()
                || !matches!(
                    row.event_type.as_str(),
                    "buy" | "sell" | "transferIn" | "transferOut" | "add" | "remove"
                )
            {
                return Err(Fail::bad(
                    Source::Gmgn,
                    "wallet history identifiers are invalid",
                ));
            }
            let at = row.timestamp.ts();
            if q.side.is_some_and(|s| s != row.event_type)
                || q.token.is_some_and(|t| t != row.token.address.trim())
                || q.from.is_some_and(|t| at.is_none_or(|a| a < t))
                || q.to.is_some_and(|t| at.is_none_or(|a| a > t))
                || (q.min_usd > 0.0 && row.cost_usd.get().is_none_or(|v| v < q.min_usd))
            {
                continue;
            }
            let event = if row.is_open_or_close.get() == Some(1.0) {
                match row.event_type.as_str() {
                    "buy" => Some("opened"),
                    "sell" => Some("closed"),
                    _ => None,
                }
            } else {
                None
            };
            page.rows.push(json!({"tx_hash":row.tx_hash,"token":row.token.address,"symbol":row.token.symbol.map(|s|crate::card::format::clamp(&s,20)),"side":row.event_type,"timestamp":at,"token_amount":row.token_amount.get(),"indexed_value_usd":row.cost_usd.get(),"position_event":event}));
        }
        page.next = provider_next(&data, "next")?;
        if page.next == next && page.next.is_some() {
            return Err(Fail::bad(
                Source::Gmgn,
                "wallet history cursor did not advance",
            ));
        }
    }
    let mut out = finish(page, q.limit);
    out["wallet"] = json!(q.wallet);
    turn.used(Source::Gmgn);
    out["value_policy"] = json!(
        "indexed_value_usd is GMGN's pool-leg estimate, not wallet spend or PnL. Use dottie_pnl for verified round accounting. Pages cover indexed history only."
    );
    Ok(out)
}

/// Tokens priced per first page; the rest show without a value.
const PRICED: usize = 6;
const STABLES_USD: f64 = 1.0;

pub async fn positions(
    rt: &Runtime,
    turn: &Turn,
    wallet: &str,
    token: Option<&str>,
    min_usd: f64,
    limit: usize,
    cursor: Option<&str>,
) -> Result<Value, Fail> {
    let mut page = start(json!(["positions", wallet, token, min_usd]), cursor)?;
    let rpc = Rpc::new(rt, turn);
    let first = cursor.is_none();
    // Later pages read the holdings again and skip what was already shown.
    {
        let mut held = rpc.holdings(wallet).await?;
        held.retain(|h| token.is_none_or(|t| t == h.mint));
        // Catalog assets first, then the rest; only the first few get a price.
        held.sort_by_key(|h| known(&h.mint).is_none());
        let gmgn = Gmgn::new(rt, turn);
        let mut unpriced = 0;
        for (i, h) in held.iter().enumerate() {
            // The host paces GMGN (aomi.toml); cached prices answer at once.
            let info = if i < PRICED && known(&h.mint).is_none_or(|a| a.kind != Kind::Stable) {
                gmgn.token_info(&h.mint).await.ok()
            } else {
                None
            };
            let catalog = known(&h.mint);
            let stable = catalog.is_some_and(|a| a.kind == Kind::Stable);
            let info = info.filter(|i| i.address.trim() == h.mint);
            let price = if stable {
                Some(STABLES_USD)
            } else {
                info.as_ref().and_then(|i| i.price.price.get())
            };
            if price.is_none() {
                unpriced += 1;
            }
            let usd = price.map(|p| p * h.amount()).filter(|v| v.is_finite());
            if min_usd > 0.0 && usd.is_none_or(|v| v < min_usd) {
                continue;
            }
            let symbol = catalog
                .map(|a| a.symbol.clone())
                .or_else(|| info.as_ref().and_then(|i| i.symbol.clone()))
                .map(|s| crate::card::format::clamp(&s, 20));
            page.rows.push(json!({"token":h.mint,"symbol":symbol,"balance_raw":h.raw.to_string(),"decimals":h.decimals,"amount":h.amount(),"estimated_value_usd":usd,"token_2022":h.token_2022.then_some(true)}));
        }
        if unpriced > 0 && first {
            turn.gap(format!(
                "{unpriced} holdings have no price; their value is unknown, not zero"
            ));
        }
    }
    let (native, sol_usd) = if first {
        let (lamports, price) =
            futures::join!(rpc.native_balance(wallet), Jupiter::new(rt, turn).sol_usd());
        let native = match lamports {
            Ok(v) => Some(v as f64 / 1e9),
            Err(fail) => {
                turn.gap(format!("SOL balance unavailable: {}", fail.message()));
                None
            }
        };
        (native, price.ok())
    } else {
        (None, None)
    };
    let mut out = finish(page, limit);
    out["wallet"] = json!(wallet);
    turn.used(Source::Rpc);
    out["native_sol"] = json!(native);
    out["sol_usd"] = json!(sol_usd.map(|p| crate::view::sig(p, 4)));
    out["value_policy"] = json!(
        "Token balances from Solana RPC, both token programs; dust and unpriced coins included when min_value_usd is 0. Values are GMGN prices (stables at $1), not cost basis. Use dottie_pnl for a coin's round."
    );
    Ok(out)
}

fn provider_next(data: &Value, key: &str) -> Result<Option<Value>, Fail> {
    match &data[key] {
        Value::Null => Ok(None),
        Value::String(s) if s.is_empty() => Ok(None),
        Value::String(s) if s.len() <= 2048 => Ok(Some(json!(s))),
        _ => Err(Fail::NoData("provider page cursor is invalid".into())),
    }
}
