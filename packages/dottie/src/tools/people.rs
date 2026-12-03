use super::run;
use crate::domain::people::{self, Mode, Query};
use aomi_sdk::schemars::JsonSchema;
use aomi_sdk::{Ctx, Outcome, Tool};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum ModeArg {
    /// Top traders by PnL over `window`.
    Leaders,
    /// One trader by handle: verified wallet, PnL, Solana positions.
    Trader,
    /// Theses on a coin from its biggest Fomo holders (`sort`).
    Theses,
    /// Which Fomo trader owns a wallet.
    Owner,
    /// The coins Fomo users trade, hold or buy big now (`board`).
    Trending,
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
pub enum WindowArg {
    #[serde(rename = "24h")]
    H24,
    #[serde(rename = "7d")]
    D7,
    #[serde(rename = "30d")]
    D30,
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub enum BoardArg {
    Trending,
    MostHeld,
    /// Live large buys ($1.4k+) grouped per coin, with named buyers.
    Flow,
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum SortArg {
    /// Biggest holders first, with position and PnL.
    Size,
    /// Most liked among the newest posts.
    Likes,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PeopleArgs {
    pub mode: ModeArg,
    /// leaders window. null = 24h.
    pub window: Option<WindowArg>,
    /// trending board. null = trending.
    pub board: Option<BoardArg>,
    /// theses order. null = size.
    pub sort: Option<SortArg>,
    /// trader: Fomo handle, e.g. "@Binkieee".
    pub handle: Option<String>,
    /// theses: exact Solana mint.
    pub token: Option<String>,
    /// owner: Solana wallet address.
    pub wallet: Option<String>,
    /// leaders and trending rows, 1–20. null = 10.
    pub limit: Option<u8>,
}

pub struct People;

impl Tool for People {
    type Args = PeopleArgs;
    const NAME: &'static str = "people";
    const DESCRIPTION: &'static str = "Real traders from Fomo, verified wallets. leaders: top traders by PnL (24h/7d/30d) with their Solana wallet and top coins. trader: one handle's verified wallet, PnL, Solana holdings by value and recent positions (coverage top_token_summary: no Solana rows). theses: takes on a mint from its biggest holders with position and PnL (sort=likes: most liked recent posts). owner: which trader owns a wallet. trending: coins Fomo users trade now or hold most; board=flow: live $1.4k+ buys per coin with named buyers. Calls spend credits: reuse results.";

    async fn run(args: PeopleArgs, ctx: &Ctx) -> aomi_sdk::Result<Outcome> {
        run(ctx, async |rt, turn| {
            let query = Query {
                mode: match args.mode {
                    ModeArg::Leaders => Mode::Leaders,
                    ModeArg::Trader => Mode::Trader,
                    ModeArg::Theses => Mode::Theses,
                    ModeArg::Owner => Mode::Owner,
                    ModeArg::Trending => Mode::Trending,
                },
                window: match args.window.unwrap_or(WindowArg::H24) {
                    WindowArg::H24 => "24h",
                    WindowArg::D7 => "7d",
                    WindowArg::D30 => "30d",
                },
                board: match args.board.unwrap_or(BoardArg::Trending) {
                    BoardArg::Trending => "trending",
                    BoardArg::MostHeld => "most-held",
                    BoardArg::Flow => "flow",
                },
                sort: match args.sort.unwrap_or(SortArg::Size) {
                    SortArg::Size => "size",
                    SortArg::Likes => "likes",
                },
                handle: args.handle.as_deref(),
                token: args.token.as_deref(),
                wallet: args.wallet.as_deref(),
                limit: u32::from(args.limit.unwrap_or(10).clamp(1, 20)),
            };
            people::people(rt, turn, &query).await
        })
        .await
    }
}
