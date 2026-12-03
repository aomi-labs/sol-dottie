use super::run;
use crate::domain::signals::{self, Query};
use aomi_sdk::schemars::JsonSchema;
use aomi_sdk::{Ctx, Outcome, Tool};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignalsArgs {
    /// Look back this many minutes, 10–240. null = 60.
    pub window_min: Option<i64>,
    /// Market-cap band floor in USD (FDV). null = none.
    pub min_fdv_usd: Option<f64>,
    /// Market-cap band ceiling in USD (FDV). null = none.
    pub max_fdv_usd: Option<f64>,
    /// Also list coins KOLs and smart money are selling. null = false.
    pub include_selling: Option<bool>,
    /// Coins, 1–8. null = 6.
    pub limit: Option<u8>,
}

pub struct Signals;

impl Tool for Signals {
    type Args = SignalsArgs;
    const NAME: &'static str = "signals";
    const DESCRIPTION: &'static str = "GMGN's KOL and smart-money feed on Solana, grouped per coin: named buyers, dollars, whether they still hold, FDV at the latest trade, price-spike/ATH events. These wallets are mostly fast bots and launch flippers (median trade ~$100): use it for new or degen plays, not for \"what big traders/KOLs buy\" (that's dottie_people flow). Leads to research, not picks.";

    async fn run(args: SignalsArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        run(ctx, async |rt, turn| {
            let window_min = args.window_min.unwrap_or(60).clamp(10, 240);
            let query = Query {
                window_min,
                min_fdv_usd: args.min_fdv_usd,
                max_fdv_usd: args.max_fdv_usd,
                include_selling: args.include_selling.unwrap_or(false),
                limit: args.limit.unwrap_or(6).clamp(1, 8) as usize,
            };
            let feed = signals::feed(rt, turn, &query).await?;
            Ok(crate::view::people::signals(&feed, window_min))
        })
        .await
    }
}
