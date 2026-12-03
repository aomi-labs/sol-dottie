//! Real direct-tool flow with offline providers: warn, accept, prepare. A
//! checked buy comes back as a stage outcome: Jupiter's swap instructions
//! for exactly the reviewed trade, with `traded` as its follow-up.
mod common;

use dottie::providers::{SOL, TOKEN_PROGRAM, USDC};
use dottie::runtime::GMGN_KEY;
use dottie::tools::{Buy, Sell};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const TOKEN: &str = "uKHabaEbP6T5eSn4jDo6S5Ha8n3GcBgiZDeJzuXZfFz";
const WALLET: &str = "Gm5cm4KpqJYghgwCYZXryMfhFxjMKbTzhs3pVj61f4qv";

fn rpc(method: &str, params: Value) -> String {
    format!("rpc:{method}:{params}")
}

fn accounts(mint: &str, raw: &str, decimals: u8) -> Value {
    json!({"value": [{"account": {"data": {"parsed": {"info": {"mint": mint,
        "tokenAmount": {"amount": raw, "decimals": decimals}}}}}}]})
}

fn quote(input: &str, output: &str, amount: &str, out: &str) -> (String, Value) {
    (
        format!("jupiter:{input}>{output}:{amount}:500"),
        json!({"inAmount": amount, "outAmount": out, "otherAmountThreshold": out,
            "routePlan": [{"swapInfo": {"label": "Pump.fun Amm"}}]}),
    )
}

/// Jupiter's swap build for the wallet: the same terms, with instructions.
fn build(input: &str, output: &str, amount: &str, out: &str) -> (String, Value) {
    let ix = |program: &str, data: &str| json!({"programId": program, "accounts": [{"pubkey": WALLET, "isSigner": true, "isWritable": true}], "data": data});
    (
        format!("jupiter-build:{input}>{output}:{amount}:500:{WALLET}"),
        json!({"build": {"inputMint": input, "outputMint": output, "inAmount": amount,
            "outAmount": out, "otherAmountThreshold": out, "slippageBps": 500,
            "routePlan": [{"swapInfo": {"label": "Pump.fun Amm"}}],
            "computeBudgetInstructions": [ix("ComputeBudget111111111111111111111111111111", "AsBuAAA=")],
            "setupInstructions": [],
            "swapInstruction": ix("JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4", "5RfLl3rjrSo="),
            "addressLookupTableAddresses": []}, "record": null}),
    )
}

fn responses() -> BTreeMap<String, Value> {
    let confirmed = json!({"commitment": "confirmed", "encoding": "jsonParsed"});
    let mut out = BTreeMap::from([
        (
            rpc("getAccountInfo", json!([TOKEN, confirmed])),
            json!({"value": {"owner": TOKEN_PROGRAM, "data": {"parsed": {"type": "mint",
                "info": {"decimals": 6, "mintAuthority": null, "freezeAuthority": null}}}}}),
        ),
        (
            format!("gmgn:/v1/token/info?chain=sol&address={TOKEN}"),
            json!({"address": TOKEN, "symbol": "DOT", "liquidity": 40000, "price": {"price": "0.0001"}}),
        ),
        (
            format!("gmgn-live:/v1/token/security?chain=sol&address={TOKEN}"),
            json!({"honeypot": 0, "buy_tax": "0", "sell_tax": "0", "renounced_mint": true, "renounced_freeze_account": true}),
        ),
        (
            rpc("getBalance", json!([WALLET, {"commitment": "confirmed"}])),
            json!({"value": 2_000_000_000u64}),
        ),
        (
            rpc(
                "getTokenAccountsByOwner",
                json!([WALLET, {"mint": USDC}, confirmed]),
            ),
            accounts(USDC, "0", 6),
        ),
        (
            rpc(
                "getTokenAccountsByOwner",
                json!([WALLET, {"mint": TOKEN}, confirmed]),
            ),
            accounts(TOKEN, "5000000000", 6),
        ),
        (
            format!("jupiter:{SOL}>{USDC}:1000000000:50"),
            json!({"inAmount": "1000000000", "outAmount": "90000000", "otherAmountThreshold": "89000000"}),
        ),
    ]);
    out.extend([
        quote(SOL, TOKEN, "100000000", "90000000000"),
        quote(TOKEN, SOL, "2500000000", "95000000"),
        build(SOL, TOKEN, "100000000", "90000000000"),
        build(TOKEN, SOL, "2500000000", "95000000"),
    ]);
    // No sell quote back at the bought size: unverified, not a honeypot.
    out.insert(
        format!("jupiter:{TOKEN}>{SOL}:90000000000:500"),
        json!({"$fail": {"code": "NO_ROUTE", "message": "Jupiter found no route", "source": "jupiter"}}),
    );
    out
}

fn buy(recorded: BTreeMap<String, Value>, args: Value) -> common::Out {
    common::call::<Buy>(args, &common::ctx(Some(WALLET)), recorded, &[GMGN_KEY]).unwrap()
}

#[test]
fn a_reviewed_buy_stages_exactly_the_reviewed_swap() {
    let first = buy(responses(), json!({"text": format!("{TOKEN} 0.1")})).data();
    assert!(
        first["text"].as_str().unwrap().contains("unable to exit"),
        "{first}"
    );
    let control = &first["controls"][0];
    assert_eq!(control["label"], "Buy anyway");
    assert_eq!(control["tool"], "dottie_buy");
    assert_eq!(control["args"]["amount"], "0.1 SOL");
    assert_eq!(control["args"]["slippage_bps"], 500);
    assert_eq!(control["args"]["reviewed_wallet"], WALLET);
    let accepted = buy(responses(), control["args"].clone()).stage();
    assert!(
        accepted["summary"]["text"]
            .as_str()
            .unwrap()
            .starts_with("Preparing to buy **DOT**"),
        "{accepted}"
    );
    assert_eq!(accepted["summary"]["swap"]["input_mint"], SOL);
    assert_eq!(accepted["summary"]["swap"]["in_amount_raw"], "100000000");
    let tx = &accepted["txs"][0];
    assert_eq!(tx["stage"], "StageKind::SvmStageIx");
    assert_eq!(tx["args"]["kind"], "dottie_buy");
    assert_eq!(tx["args"]["version"], "legacy");
    assert_eq!(tx["args"]["instructions"].as_array().unwrap().len(), 2);
    assert_eq!(
        tx["args"]["instructions"][1]["program_id"],
        "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4"
    );
    assert_eq!(tx["follow_up"]["tool"], "traded");
    assert_eq!(tx["follow_up"]["data"]["side"], "buy");
    assert_eq!(tx["follow_up"]["data"]["token"], TOKEN);
    // One button's consent, never a saved bypass.
    let mut changed_wallet = control["args"].clone();
    changed_wallet["reviewed_wallet"] = json!(TOKEN);
    assert!(matches!(
        buy(responses(), changed_wallet),
        common::Out::Data(_)
    ));
}

#[test]
fn a_build_that_differs_from_the_quote_is_refused() {
    let args =
        buy(responses(), json!({"token": TOKEN, "amount": "0.1"})).data()["controls"][0]["args"]
            .clone();
    let mut wider = responses();
    let key = format!("jupiter-build:{SOL}>{TOKEN}:100000000:500:{WALLET}");
    wider.get_mut(&key).unwrap()["build"]["slippageBps"] = json!(800);
    let out = buy(wider, args).data();
    assert!(
        out["text"].as_str().unwrap().contains("slippage differs"),
        "{out}"
    );
}

#[test]
fn consent_cannot_create_a_route_or_a_balance() {
    let args =
        buy(responses(), json!({"token": TOKEN, "amount": "0.1"})).data()["controls"][0]["args"]
            .clone();
    let mut no_route = responses();
    no_route.insert(
        format!("jupiter:{SOL}>{TOKEN}:100000000:500"),
        json!({"$fail": {"code": "NO_ROUTE", "message": "none", "source": "jupiter"}}),
    );
    assert!(matches!(buy(no_route, args.clone()), common::Out::Data(_)));
    let out = buy(responses(), json!({"token": TOKEN, "amount": "5 sol"})).data();
    assert!(
        out["text"].as_str().unwrap().starts_with("Not enough SOL"),
        "{out}"
    );
}

#[test]
fn a_percent_sell_stages_the_exact_token_amount_for_sol() {
    let out = common::call::<Sell>(
        json!({"token": TOKEN, "amount": "50%"}),
        &common::ctx(Some(WALLET)),
        responses(),
        &[GMGN_KEY],
    )
    .unwrap()
    .stage();
    assert_eq!(out["summary"]["swap"]["input_mint"], TOKEN);
    assert_eq!(out["summary"]["swap"]["output_mint"], SOL);
    assert_eq!(out["summary"]["swap"]["in_amount_raw"], "2500000000");
    assert_eq!(out["summary"]["swap"]["slippage_bps"], 500);
    assert_eq!(out["txs"][0]["args"]["kind"], "dottie_sell");
    assert_eq!(out["txs"][0]["follow_up"]["data"]["side"], "sell");
}
