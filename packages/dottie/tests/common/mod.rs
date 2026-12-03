//! Runs one tool natively on recorded provider responses (keyed by the
//! runtime's cache keys), the way `package!` runs it in the sandbox.
#![allow(dead_code)]
use aomi_sdk::bindings::aomi::package::types::Outcome as Wit;
use aomi_sdk::{Ctx, Family, Tool, Wallet, WalletKind};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What a call returned, as JSON.
#[derive(Debug)]
pub enum Out {
    Data(Value),
    /// `{summary, txs: [{stage, args, evidence, follow_up}]}`.
    Stage(Value),
}

impl Out {
    pub fn data(self) -> Value {
        match self {
            Out::Data(v) => v,
            Out::Stage(v) => panic!("expected data, got a stage outcome: {v}"),
        }
    }

    pub fn stage(self) -> Value {
        match self {
            Out::Stage(v) => v,
            Out::Data(v) => panic!("expected a stage outcome, got data: {v}"),
        }
    }
}

/// A call context, with a Solana wallet when given one.
pub fn ctx(wallet: Option<&str>) -> Ctx {
    let mut ctx = aomi_sdk::testing::ctx();
    if let Some(address) = wallet {
        ctx.wallets.push(Wallet {
            family: Family::Svm,
            address: address.into(),
            kind: WalletKind::Browser,
            active_chain: None,
            operating_address: None,
        });
    }
    ctx
}

/// Calls `T` with `args`; reads answer from `recorded` and only `secrets`
/// have values. `Err` is the package error (bad arguments included).
pub fn call<T: Tool>(
    args: Value,
    ctx: &Ctx,
    recorded: BTreeMap<String, Value>,
    secrets: &[&str],
) -> Result<Out, aomi_sdk::Error> {
    dottie::runtime::replay::install(recorded, secrets);
    let out = aomi_sdk::testing::block_on(aomi_sdk::__private::call::<T>(&args.to_string(), ctx));
    dottie::runtime::replay::clear();
    let parse = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    Ok(match out? {
        Wit::Data(d) => Out::Data(parse(&d.value)),
        Wit::Prepared(p) => Out::Stage(json!({
            "summary": parse(&p.summary),
            "txs": p.txs.iter().map(|t| json!({
                "stage": format!("{:?}", t.stage),
                "args": parse(&t.args),
                "evidence": t.evidence,
                "follow_up": t.follow_up.as_ref().map(|f| json!({
                    "tool": f.tool, "note": f.note, "data": parse(&f.data),
                })),
            })).collect::<Vec<_>>(),
        })),
        Wit::Sign(_) => panic!("no Dottie tool asks for a signature"),
    })
}
