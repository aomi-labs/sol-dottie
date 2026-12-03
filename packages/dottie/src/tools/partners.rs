//! Dottie's own catalog and build, and the partner tools: FluxBeam quotes
//! and Solomon USDv. Their skills (`fluxbeam`, `earn`) say when to use
//! them: only when the user asks about that partner.
use super::{address, run};
use crate::domain::market::catalog;
use crate::providers::{fluxbeam, solomon};
use crate::runtime::Fail;
use aomi_sdk::{Ctx, Outcome, Tool, schemars::JsonSchema};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("properties" = {}, "required" = []))]
pub struct EmptyArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetArgs {
    /// Exact symbol or mint; null lists the catalog.
    pub query: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WalletArgs {
    /// Public Solana address; null = the connected wallet.
    pub wallet: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuoteArgs {
    pub input_mint: String,
    pub output_mint: String,
    /// Integer base units, not a decimal amount. Demo cap: 100000000.
    pub amount: String,
    /// 1 through 100 basis points.
    pub slippage_bps: u16,
}

pub struct About;
impl Tool for About {
    type Args = EmptyArgs;
    const NAME: &'static str = "about";
    const DESCRIPTION: &'static str = "Report which build of Dottie is running: package name, build, SDK and package world versions, and the thread id.";
    async fn run(_: EmptyArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        Ok(Outcome::data(
            json!({"package":"dottie","build":crate::BUILD,"sdk":crate::SDK,"world":aomi_sdk::WORLD,"thread_id":ctx.thread_id}),
        ))
    }
}

pub struct Assets;
impl Tool for Assets {
    type Args = AssetArgs;
    const NAME: &'static str = "assets";
    const DESCRIPTION: &'static str = "Dottie's verified Solana catalog: SOL, stables, LSTs, majors, xStocks and partner tokens with exact mints and decimals, or one exact symbol or mint. Never substitute a lookalike; stock tokens are not brokerage shares.";
    async fn run(args: AssetArgs, _: &Ctx) -> aomi_sdk::Result<Outcome> {
        let q = args.query.as_deref().map(str::trim);
        let assets: Vec<&crate::domain::market::Asset> = catalog()
            .iter()
            .filter(|a| q.is_none_or(|q| a.mint == q || a.symbol.eq_ignore_ascii_case(q)))
            .collect();
        Ok(Outcome::data(
            json!({"status":if assets.is_empty(){"not_found"}else{"ok"},"cluster":"mainnet-beta","assets":assets}),
        ))
    }
}

pub struct FluxbeamQuote;
impl Tool for FluxbeamQuote {
    type Args = QuoteArgs;
    const NAME: &'static str = "fluxbeam_quote";
    const DESCRIPTION: &'static str = "Direct FluxBeam quote for the verified WSOL/FLUXB pair. Integer base units; max 100000000. Indicative: net Token-2022 fee effects are not verified. Never silently use another venue.";
    async fn run(args: QuoteArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        run(ctx, async |rt, turn| {
            fluxbeam::quote(
                rt,
                turn,
                &args.input_mint,
                &args.output_mint,
                &args.amount,
                args.slippage_bps,
            )
            .await
            .map(|quote| json!({ "quote": quote }))
        })
        .await
    }
}

pub struct FluxbeamPrepare;
impl Tool for FluxbeamPrepare {
    type Args = EmptyArgs;
    const NAME: &'static str = "fluxbeam_prepare";
    const DESCRIPTION: &'static str = "FluxBeam execution readiness. Disabled pending full payload validation; returns no transaction and never signs or sends.";
    async fn run(_: EmptyArgs, _: &Ctx) -> aomi_sdk::Result<Outcome> {
        Ok(Outcome::data(fluxbeam::prepare()))
    }
}

pub struct SolomonProduct;
impl Tool for SolomonProduct {
    type Args = EmptyArgs;
    const NAME: &'static str = "solomon_product";
    const DESCRIPTION: &'static str = "The verified current Solomon USDv rewards model, official app and available operations. No invented APR; not legacy vault staking.";
    async fn run(_: EmptyArgs, _: &Ctx) -> aomi_sdk::Result<Outcome> {
        Ok(Outcome::data(solomon::product()))
    }
}

pub struct SolomonPosition;
impl Tool for SolomonPosition {
    type Args = WalletArgs;
    const NAME: &'static str = "solomon_position";
    const DESCRIPTION: &'static str = "A wallet's Solomon enrollment, holdings and program positions. Null and incomplete holdings are unknown, not zero. null wallet = the connected Solana wallet.";
    async fn run(args: WalletArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        run(ctx, async |rt, turn| {
            let wallet = match args.wallet.as_deref() {
                Some(w) => address(w)?,
                None => turn.wallet.clone().ok_or(Fail::NoWallet)?,
            };
            solomon::position(rt, turn, &wallet)
                .await
                .map(|position| json!({ "position": position }))
        })
        .await
    }
}

pub struct SolomonPrepare;
impl Tool for SolomonPrepare {
    type Args = EmptyArgs;
    const NAME: &'static str = "solomon_prepare";
    const DESCRIPTION: &'static str = "Solomon enrollment readiness. Disabled pending ownership-proof validation; never request a signature or substitute a legacy vault deposit.";
    async fn run(_: EmptyArgs, _: &Ctx) -> aomi_sdk::Result<Outcome> {
        Ok(Outcome::data(solomon::prepare()))
    }
}
