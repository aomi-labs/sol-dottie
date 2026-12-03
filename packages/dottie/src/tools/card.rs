use super::address;
use crate::card::{self, Card, Hero, Look, Show, Style, format as f};
use crate::runtime::{Fail, Runtime, Turn};
use aomi_sdk::schemars::JsonSchema;
use aomi_sdk::{Ctx, Image, Outcome, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CardArgs {
    /// Exact Solana mint of the coin. null only with redraw.
    pub token: Option<String>,
    /// Solana wallet. null = the user's.
    pub wallet: Option<String>,
    /// Signature of the sell the host just reported, so the card covers that round. null = the latest round.
    pub signature: Option<String>,
    /// card_id of an earlier card: same numbers, new look. Carry over only the change the user asked for.
    pub redraw: Option<String>,
    /// Only when the user names a style. null = keep (redraw) or a random one that fits the result.
    pub style: Option<Style>,
    /// true = a different random style (the 🎲 button). null = false.
    pub another_style: Option<bool>,
    /// The big number. null = keep (redraw) or pct.
    pub big: Option<Hero>,
    /// Every detail to show. null = keep (redraw) or usd, pct, mult, inout, held.
    pub show: Option<Vec<Show>>,
    /// The user's name, only when they ask for it on the card.
    pub name: Option<String>,
}

pub struct CardTool;

/// What a redraw needs: the frozen figures and the last look. The sandbox
/// keeps nothing between calls, so the card id carries it.
#[derive(Serialize, Deserialize)]
struct Saved {
    card: Card,
    look: Look,
    style: Style,
}

impl Tool for CardTool {
    type Args = CardArgs;
    const NAME: &'static str = "card";
    const DESCRIPTION: &'static str = "Draws a shareable PnL card (square image) for a wallet's trade round in one coin, from its trade records: profit, return, multiple, cost in and dollars out, time held. Telegram sends the image as a photo with buttons. Use after a sell that closes a position, when the user asks for a PnL card, or for a \"Redraw my … card (card …)\" message. Never pass numbers; the card computes them.";

    async fn run(args: CardArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        let (rt, turn) = super::start(ctx);
        let drawn = draw(&rt, &turn, args).await;
        Ok(match drawn {
            Ok((data, png, caption)) => Outcome::data(crate::view::reply(data, &turn))
                .image(Image::png(png).caption(caption)),
            Err(fail) => Outcome::data(crate::view::error(&fail)),
        })
    }
}

async fn draw(rt: &Runtime, turn: &Turn, args: CardArgs) -> Result<(Value, Vec<u8>, String), Fail> {
    let (figures, mut look, last) = match args.redraw.as_deref() {
        Some(id) => {
            let saved = open(id.trim()).ok_or_else(|| {
                Fail::NotFound("that card id is not one Dottie made; make a new one".into())
            })?;
            (saved.card, saved.look, Some(saved.style))
        }
        None => {
            let token = address(
                args.token
                    .as_deref()
                    .ok_or_else(|| Fail::Invalid("token is required".into()))?,
            )?;
            let wallet = match args.wallet.as_deref() {
                Some(w) => address(w)?,
                None => turn.wallet.clone().ok_or(Fail::NoWallet)?,
            };
            let figures =
                crate::domain::pnl::card(rt, turn, &wallet, &token, args.signature.as_deref())
                    .await?;
            (figures, Look::default(), None)
        }
    };
    if let Some(big) = args.big {
        look.hero = big;
    }
    if let Some(show) = args.show {
        look.show = show.into_iter().collect();
    }
    if let Some(name) = args.name.filter(|n| !n.trim().is_empty()) {
        look.name = Some(name);
        look.show.insert(Show::Name);
    }
    let shuffle = args.another_style.unwrap_or(false);
    let (style, style_note) = match last {
        // A redraw keeps its style unless asked for a new one.
        Some(kept) if args.style.is_none() && !shuffle => (kept, None),
        // "Another style" never lands on the same one.
        _ => card::pick(
            &figures,
            args.style,
            last.filter(|_| shuffle),
            seed(&figures, &look),
        ),
    };
    let png = card::png(&figures, &look, style).map_err(Fail::Invalid)?;
    let id = seal(&Saved {
        card: figures.clone(),
        look: look.clone(),
        style,
    })?;
    let caption = caption(&figures);
    let data = json!({
        "card_id": id,
        "card": summary(&figures),
        "style_used": style.name(),
        "style_note": style_note,
        "shown": look.show,
        "big": look.hero,
        "image": "attached",
        "caption": caption,
        "controls": controls(&figures, &look, &id),
    });
    Ok((data, png, caption))
}

/// A random style seed that still replays the same for the same call:
/// the card's numbers, its look and the call's clock.
fn seed(card: &Card, look: &Look) -> u64 {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&(card, look)).unwrap_or_default());
    hash.update(crate::view::now().to_le_bytes());
    let digest = hash.finalize();
    u64::from_le_bytes(digest[..8].try_into().unwrap_or_default())
}

/// The card id: its figures, look and style, base64url JSON.
fn seal(saved: &Saved) -> Result<String, Fail> {
    use base64::Engine as _;
    let json =
        serde_json::to_vec(saved).map_err(|_| Fail::Invalid("card did not encode".into()))?;
    Ok(format!(
        "c{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json)
    ))
}

fn open(id: &str) -> Option<Saved> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(id.strip_prefix('c')?)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The card's own numbers, for the model to quote.
pub(crate) fn summary(c: &Card) -> Value {
    let plain = |s: String| f::plain(&s);
    let mut out = json!({
        "symbol": c.symbol,
        "state": if c.open { "open" } else { "closed" },
        "result": c.mood(),
        "profit": c.pnl().map(|p| plain(f::usd(p, true))),
        "return": c.pct().map(f::pct),
        "multiple": c.mult().map(f::mult),
        "cost_in": c.cost.map(|v| plain(f::usd(v, false))),
        "held": c.held_s.map(f::held),
        "cost_usd": c.cost,
        "basis_known": c.cost.is_some(),
        "proceeds_or_value_usd": c.out,
        "profit_usd": c.pnl(),
        "return_pct": c.pct(),
        "return_scope": "Whole round: (sale proceeds + value now - total buy cost) / total buy cost.",
        "sale_proceeds_usd": c.proceeds,
        "realized_pnl_usd": c.realized,
        "unrealized_pnl_usd": c.unrealized,
        "fees_sol": c.fee_sol,
        "fee_transactions": c.fee_transactions,
        "accounting": c.accounting_note,
        "fee_policy": "Headline PnL excludes network fees and token-account rent (rent comes back when the account closes). Fees are what the wallet paid on these fills. Route fees are already in wallet flows. USDC is valued at $1; SOL legs use the round's implied SOL price, an estimate. Realized/unrealized use moving weighted-average cost.",
    });
    out[if c.open && c.sells > 0 {
        "sold_plus_value_now"
    } else if c.open {
        "value_now"
    } else {
        "out"
    }] = json!(plain(f::usd(c.out, false)));
    out
}

fn caption(c: &Card) -> String {
    let sym = format!("${}", c.symbol);
    let text = match (c.pnl(), c.pct()) {
        (Some(p), Some(r)) if c.open => {
            let kind = if c.sells > 0 {
                "PnL so far"
            } else {
                "unrealized"
            };
            format!("{sym} open: {} ({}) {kind}", f::usd(p, true), f::pct(r))
        }
        (Some(p), Some(r)) => format!("{sym} closed: {} ({})", f::usd(p, true), f::pct(r)),
        _ if c.open => format!("{sym} open: estimated value {}", f::usd(c.out, false)),
        _ => format!("{sym} sold for {}", f::usd(c.out, false)),
    };
    let fees = c
        .fee_sol
        .map(|g| format!(" · fees {g:.6} SOL"))
        .unwrap_or_default();
    f::plain(&format!(
        "{text} · {}{fees}",
        c.accounting_note.to_lowercase()
    ))
}

/// Two buttons: another style, and switching the big number.
fn controls(c: &Card, look: &Look, id: &str) -> Value {
    let who = format!("my ${} card (card {id})", f::clamp(&c.symbol, 14));
    let mut out = vec![json!({
        "label": "🎲 Another style",
        "action": "say",
        "text": format!("Redraw {who} in a different random style."),
    })];
    let (label, what, value) = match look.hero {
        Hero::Pct if c.mult().is_some() => {
            ("🚀 Show multiplier", "the multiple", c.mult().map(f::mult))
        }
        Hero::Pct => (
            "💵 Show $ profit",
            "the dollar profit",
            c.pnl().map(|p| f::usd(p, true)),
        ),
        _ => ("📈 Show %", "the return %", c.pct().map(f::pct)),
    };
    if let Some(value) = value {
        out.push(json!({
            "label": label,
            "action": "say",
            "text": format!("Redraw {who} with {what} ({}) as the big number.", f::plain(&value)),
        }));
    }
    json!(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_ids_round_trip_their_figures_and_look() {
        let saved = Saved {
            card: Card {
                symbol: "DOT".into(),
                out: 12.5,
                ..Card::default()
            },
            look: Look::default(),
            style: Style::ALL[0],
        };
        let id = seal(&saved).unwrap();
        let back = open(&id).unwrap();
        assert_eq!(back.card.symbol, "DOT");
        assert_eq!(back.style, saved.style);
        assert!(open("cnot-base64!").is_none());
        assert!(open("x").is_none());
    }
}
