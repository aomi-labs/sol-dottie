//! Direct tools: the host runs them from Telegram shortcuts and buttons,
//! without the model, and shows their reply as is (`view::direct`). Their
//! descriptions are notes for maintainers; the model never sees them. A
//! checked buy or sell comes back as a stage outcome; `traded` is its
//! follow-up.
use super::address;
use crate::domain::amount::{Amount, order, parse};
use crate::domain::token::Identity;
use crate::domain::token::identity;
use crate::domain::trade::Trade;
use crate::domain::{portfolio, settings, trade};
use crate::providers::jupiter::{Jupiter, Swap};
use crate::providers::rpc::Rpc;
use crate::providers::{SOL, USDC};
use crate::runtime::{Fail, Runtime, Source, Turn};
use crate::view::direct::{self as view, TRADED};
use aomi_sdk::schemars::JsonSchema;
use aomi_sdk::{Ctx, Outcome, StageTx, Tool, ToolAudience};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Runs a direct tool body; a failure becomes a short reply too.
async fn reply<F>(ctx: &Ctx, body: F) -> aomi_sdk::Result<Outcome>
where
    F: AsyncFnOnce(&Runtime, &Turn) -> Result<Value, Fail>,
{
    let (rt, turn) = super::start(ctx);
    let out = body(&rt, &turn).await;
    Ok(Outcome::data(
        out.unwrap_or_else(|fail| view::failed(&fail)),
    ))
}

/// Runs a buy or sell body: a checked trade is staged as Jupiter's swap
/// instructions for the host to simulate and the user to approve; then
/// `traded` follows up once it lands. Anything else is a short reply.
async fn trade_or_reply<F>(ctx: &Ctx, side: Side, body: F) -> aomi_sdk::Result<Outcome>
where
    F: AsyncFnOnce(&Runtime, &Turn) -> Result<Reply, Fail>,
{
    let (rt, turn) = super::start(ctx);
    let staged = match body(&rt, &turn).await {
        Ok(Reply::Text(value)) => return Ok(Outcome::data(value)),
        Ok(Reply::Stage { id, trade, text }) => stage(&rt, &turn, side, &id, &trade, text).await,
        Err(fail) => Err(fail),
    };
    Ok(staged.unwrap_or_else(|fail| Outcome::data(view::failed(&fail))))
}

/// What a buy or sell body decided.
enum Reply {
    Text(Value),
    Stage {
        id: Identity,
        trade: Box<Trade>,
        text: String,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

/// What the follow-up needs to report the landed trade.
#[derive(Serialize, Deserialize)]
pub struct Landed {
    pub side: Side,
    pub token: String,
    pub symbol: String,
    pub wallet: String,
}

async fn stage(
    rt: &Runtime,
    turn: &Turn,
    side: Side,
    id: &Identity,
    t: &Trade,
    text: String,
) -> Result<Outcome, Fail> {
    let wallet = turn.wallet.clone().ok_or(Fail::NoWallet)?;
    let mint = |token: &str| {
        if token == "SOL" {
            SOL.to_string()
        } else {
            token.to_string()
        }
    };
    let (input, output) = (mint(&t.input), mint(&t.output));
    let decimals = match input.as_str() {
        SOL => 9,
        USDC => 6,
        _ => id.decimals,
    };
    let raw = crate::domain::amount::from_decimal(&t.amount, decimals).map_err(Fail::Invalid)?;
    let (verb, kind) = match side {
        Side::Buy => ("Buy", "dottie_buy"),
        Side::Sell => ("Sell", "dottie_sell"),
    };
    let built = Jupiter::new(rt, turn)
        .build(
            Swap {
                input: &input,
                output: &output,
                amount: &raw.to_string(),
                slippage_bps: t.slippage_bps,
                taker: &wallet,
                kind,
            },
            format!("{verb} {} ({})", id.symbol, id.token),
        )
        .await?;
    let mut tx = StageTx::svm_ix(built.stage);
    if let Some(record) = built.record {
        tx = tx.evidence(record);
    }
    let landed = Landed {
        side,
        token: id.token.clone(),
        symbol: id.symbol.clone(),
        wallet,
    };
    let note = match side {
        Side::Buy => "Report the buy once it lands.",
        Side::Sell => "Report the sell once it lands and offer the PnL card.",
    };
    Ok(
        Outcome::stage(json!({ "text": text, "swap": built.summary }))
            .tx(tx)
            .then(TRADED, note, &landed),
    )
}

/// The token and size from a button's `amount`, typed `text` ("Dez… 0.5"),
/// or both.
fn order_of(
    token: Option<&str>,
    amount: Option<&str>,
    text: Option<&str>,
) -> Result<(Option<String>, Option<Amount>), Fail> {
    let (typed, size) = order(text.unwrap_or("")).map_err(Fail::Invalid)?;
    let token = typed.or(token.map(address).transpose()?);
    let size = match amount {
        Some(a) => Some(parse(a).map_err(Fail::Invalid)?),
        None => size,
    };
    Ok((token, size))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewArgs {
    /// The pasted Solana mint.
    pub token: String,
}

pub struct Preview;
impl Tool for Preview {
    type Args = PreviewArgs;
    const NAME: &'static str = view::PREVIEW;
    const DESCRIPTION: &'static str =
        "Direct: a pasted mint's identity card, holding and buy/sell buttons.";
    const AUDIENCE: ToolAudience = ToolAudience::Direct;
    async fn run(args: PreviewArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        reply(ctx, async |rt, turn| {
            let token = address(&args.token)?;
            let (id, settings, held) = futures::join!(
                identity(rt, turn, &token),
                settings::load(rt, turn),
                async {
                    let wallet = turn.wallet.as_deref()?;
                    Some(Rpc::new(rt, turn).balance(&token, wallet).await.ok())
                }
            );
            let id = id?;
            let held = held.map(|h| h.map(|raw| crate::domain::exit::units(raw, id.decimals)));
            Ok(view::preview(&id, held, &settings))
        })
        .await
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuyArgs {
    /// Solana mint; null = from text.
    pub token: Option<String>,
    /// "0.5 SOL", "$20" or "5 USDC"; a bare number is SOL. null = from text.
    pub amount: Option<String>,
    /// What the user typed: "/buy" rest ("Dez… 0.5") or a reply ("0.5").
    pub text: Option<String>,
    /// Warnings explicitly accepted by Buy anyway; null = not yet reviewed.
    pub accepted_risks: Option<String>,
    /// Wallet that reviewed those warnings; a changed wallet needs a new review.
    pub reviewed_wallet: Option<String>,
    /// Bounds preserved by Buy anyway. null = the user's saved/default slippage.
    pub slippage_bps: Option<u32>,
}

pub struct Buy;
impl Tool for Buy {
    type Args = BuyArgs;
    const NAME: &'static str = view::BUY;
    const DESCRIPTION: &'static str =
        "Direct: a checked buy with SOL or USDC, staged as Jupiter swap instructions.";
    const AUDIENCE: ToolAudience = ToolAudience::Direct;
    async fn run(args: BuyArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        trade_or_reply(ctx, Side::Buy, async |rt, turn| {
            let (token, size) = order_of(
                args.token.as_deref(),
                args.amount.as_deref(),
                args.text.as_deref(),
            )?;
            let Some(token) = token else {
                return Ok(Reply::Text(view::text(
                    "Which coin? Send `/buy <mint> <amount>`, e.g. `/buy Dez… 0.5`, or paste its mint.",
                )));
            };
            let (id, settings) =
                futures::join!(identity(rt, turn, &token), settings::for_trade(rt, turn));
            let id = id?;
            let mut settings = settings?;
            if let Some(bps) = args.slippage_bps {
                settings.slippage_bps = Some(trade::chosen_slippage(Some(bps), bps)?);
            }
            let Some(size) = size else {
                return Ok(Reply::Text(view::how_much(&id, &settings, false)));
            };
            let plan = trade::buy(
                rt,
                turn,
                &id,
                &size,
                &settings,
                args.accepted_risks
                    .as_deref()
                    .filter(|_| args.reviewed_wallet == turn.wallet),
            )
            .await?;
            Ok(match view::buy(&id, plan, turn.wallet.as_deref()) {
                view::Direct::Reply(value) => Reply::Text(value),
                view::Direct::Stage(trade, text) => Reply::Stage { id, trade: Box::new(trade), text },
            })
        })
        .await
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SellArgs {
    /// Solana mint; null = from text.
    pub token: Option<String>,
    /// "25%", "1000 BONK", "$5" or "0.2 SOL" to receive; null = from text.
    pub amount: Option<String>,
    /// What the user typed: "/sell" rest ("Dez… 50%") or a reply ("50%").
    pub text: Option<String>,
    /// Sell even though price impact loses over 10%. null = false.
    pub accept_loss: Option<bool>,
}

pub struct Sell;
impl Tool for Sell {
    type Args = SellArgs;
    const NAME: &'static str = view::SELL;
    const DESCRIPTION: &'static str =
        "Direct: a sell for SOL from a fresh balance, staged as Jupiter swap instructions.";
    const AUDIENCE: ToolAudience = ToolAudience::Direct;
    async fn run(args: SellArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        trade_or_reply(ctx, Side::Sell, async |rt, turn| {
            let (token, size) = order_of(
                args.token.as_deref(),
                args.amount.as_deref(),
                args.text.as_deref(),
            )?;
            let Some(token) = token else {
                return Ok(Reply::Text(view::text(
                    "Which coin? Send `/sell <mint> <amount>`, e.g. `/sell Dez… 50%`.",
                )));
            };
            let (id, settings) =
                futures::join!(identity(rt, turn, &token), settings::for_trade(rt, turn));
            let id = id?;
            let settings = settings?;
            let Some(size) = size else {
                return Ok(Reply::Text(view::how_much(&id, &settings, true)));
            };
            let accept = args.accept_loss == Some(true);
            let plan = trade::sell(rt, turn, &id, &size, &settings, accept).await?;
            let again = json!({
                "token": token,
                "amount": args.amount,
                "text": args.text,
                "accept_loss": true,
            });
            Ok(match view::sell(&id, plan, &settings, again) {
                view::Direct::Reply(value) => Reply::Text(value),
                view::Direct::Stage(trade, text) => Reply::Stage {
                    id,
                    trade: Box::new(trade),
                    text,
                },
            })
        })
        .await
    }
}

/// The continuation of a staged buy or sell: what landed, and for a sell
/// the PnL card it can share.
pub struct Traded;
impl Tool for Traded {
    type Args = TradedArgs;
    const NAME: &'static str = TRADED;
    const DESCRIPTION: &'static str = "Follow-up of a Dottie buy or sell the host committed: whether it landed, its signature, and for a sell the PnL card to offer (dottie_card with token and signature).";
    const CONTINUATION: bool = true;
    async fn run(_: TradedArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        let c = ctx.continuation::<Landed>()?;
        Ok(Outcome::data(view::traded(
            &c.state,
            &c.commit_state,
            c.tx_hash.as_deref(),
        )))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("properties" = {}, "required" = []))]
pub struct TradedArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PositionsViewArgs {
    /// "/positions" rest; ignored.
    pub text: Option<String>,
    /// Next page from this tool's Next button; null = first page.
    pub cursor: Option<String>,
}

pub struct PositionsView;
impl Tool for PositionsView {
    type Args = PositionsViewArgs;
    const NAME: &'static str = view::POSITIONS;
    const DESCRIPTION: &'static str =
        "Direct: the connected wallet's holdings, five per page, one button each.";
    const AUDIENCE: ToolAudience = ToolAudience::Direct;
    async fn run(args: PositionsViewArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        reply(ctx, async |rt, turn| {
            let wallet = turn.wallet.clone().ok_or(Fail::NoWallet)?;
            let cursor = args.cursor.as_deref().filter(|c| !c.is_empty());
            let page = portfolio::positions(rt, turn, &wallet, None, 0.0, 5, cursor).await?;
            Ok(view::positions(&wallet, &page))
        })
        .await
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsViewArgs {
    /// "/settings" rest; ignored.
    pub text: Option<String>,
}

pub struct SettingsView;
impl Tool for SettingsView {
    type Args = SettingsViewArgs;
    const NAME: &'static str = view::SETTINGS;
    const DESCRIPTION: &'static str = "Direct: the user's quick-action settings.";
    const AUDIENCE: ToolAudience = ToolAudience::Direct;
    async fn run(_args: SettingsViewArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        reply(ctx, async |rt, turn| {
            let note = match (&turn.account, turn.keyed(Source::Settings)) {
                (None, _) => Some("Sign in to save settings."),
                (_, false) => Some("Settings can't be saved here yet."),
                _ => None,
            };
            Ok(view::settings(&settings::load(rt, turn).await, note))
        })
        .await
    }
}
