//! Dottie's catalog, manifest and Telegram config, and the partner tools
//! (FluxBeam, Solomon) on recorded responses. No network.
mod common;

use dottie::providers::fluxbeam::{self, FLUXB};
use dottie::providers::{SOL, USDC, solomon};
use dottie::tools;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn quote() -> Value {
    serde_json::from_str(include_str!("fixtures/fluxbeam-quote.json")).unwrap()
}
fn pos() -> Value {
    serde_json::from_str(include_str!("fixtures/solomon-position.json")).unwrap()
}
fn data<T: aomi_sdk::Tool>(args: Value) -> Value {
    common::call::<T>(args, &common::ctx(None), BTreeMap::new(), &[])
        .unwrap()
        .data()
}

#[test]
fn fluxbeam_quote_matches_live_fixture_without_claiming_execution() {
    let q = fluxbeam::normalize(&quote(), SOL, FLUXB, 10_000_000, 100).unwrap();
    assert_eq!(q["minimum_out_base_units"], "28272856");
    assert_eq!(q["executable"], false);
}

#[test]
fn fluxbeam_rejects_wrong_mint_amount_program_pool_slippage_and_zero_out() {
    for (field, value) in [
        ("inputMint", json!(FLUXB)),
        ("outputMint", json!(SOL)),
        ("amountIn", json!(1)),
        ("program", json!(SOL)),
        ("pool", json!(SOL)),
        ("minimumOut", json!(1)),
        ("outAmount", json!(0)),
    ] {
        let mut q = quote();
        q["quote"][field] = value;
        assert!(
            fluxbeam::normalize(&q, SOL, FLUXB, 10_000_000, 100).is_err(),
            "{field}"
        );
    }
    assert!(fluxbeam::pair(SOL, USDC).is_err());
    for a in ["-1", "0", "0.1", "1e6", "100000001", "18446744073709551616"] {
        assert!(fluxbeam::base_units(a).is_err(), "{a}");
    }
    assert_eq!(fluxbeam::base_units("10000000").unwrap(), 10_000_000);
}

#[test]
fn instruction_contract_checks_payer_mints_amounts_and_freshness() {
    let ix: Value =
        serde_json::from_str(include_str!("fixtures/fluxbeam-instruction.json")).unwrap();
    let wallet = "11111111111111111111111111111111";
    assert!(fluxbeam::validate_instruction(&ix, &quote(), wallet, 100, 110).is_ok());
    assert!(fluxbeam::validate_instruction(&ix, &quote(), SOL, 100, 110).is_err());
    assert!(fluxbeam::validate_instruction(&ix, &quote(), wallet, 100, 121).is_err());
    let mut wrong = ix.clone();
    wrong["instruction"]["accounts"][10]["PublicKey"] = json!(SOL);
    assert!(fluxbeam::validate_instruction(&wrong, &quote(), wallet, 100, 110).is_err());
}

#[test]
fn solomon_partial_holdings_stay_unknown_and_mismatches_fail() {
    let v = solomon::normalize(&pos(), "11111111111111111111111111111111").unwrap();
    assert!(v["account"].is_null());
    assert!(v["holdings"][0]["amount"].is_null());
    assert_eq!(v["observation"]["complete"], false);
    assert!(solomon::normalize(&pos(), SOL).is_err());
    assert!(solomon::normalize(&json!({"walletAddress": SOL}), SOL).is_err());
}

#[test]
fn disabled_preparations_emit_no_transactions() {
    for out in [
        data::<tools::FluxbeamPrepare>(json!({})),
        data::<tools::SolomonPrepare>(json!({})),
    ] {
        assert_eq!(out["status"], "unavailable");
        assert!(out["transaction"].is_null());
    }
}

#[test]
fn catalog_exact_mint_never_substitutes_ticker() {
    let assets = |q: &str| data::<tools::Assets>(json!({ "query": q }));
    assert_eq!(
        assets("NVDAx")["assets"][0]["mint"],
        "Xsc9qvGR1efVDFGLrVsmkzv3qi45LTBjeUKSPmx9qEh"
    );
    assert_eq!(assets("usdc")["assets"][0]["kind"], "stable");
    assert_eq!(
        assets("5h9W6mpNmz8MeG3fgjLrajHSB2BrRSuGeWGD61tLmoon")["status"],
        "not_found"
    );
}

#[test]
fn package_manifest_declares_every_skill_file_and_tool() {
    let config: toml::Value = toml::from_str(include_str!("../aomi.toml")).unwrap();
    let package = &config["package"];
    assert_eq!(package["name"].as_str(), Some("dottie"));
    assert_eq!(package["world"].as_integer(), Some(1));
    for skill in package["skills"].as_array().unwrap() {
        let path = skill["path"].as_str().unwrap();
        let file = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
        assert!(std::path::Path::new(&file).is_file(), "{path}");
    }
    // Every tool says whether it writes off-chain; only settings_set does.
    let tools = config["tools"].as_table().unwrap();
    let names: Vec<String> = <dottie::AomiPackage as aomi_sdk::bindings::Guest>::describe()
        .tools
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(tools.len(), names.len());
    for name in &names {
        let writes = tools[name.as_str()]["writes"].as_bool().unwrap();
        assert_eq!(writes, name == "settings_set", "{name}");
    }
    let transactions = config["capabilities"]["transactions"].as_array().unwrap();
    assert_eq!(transactions, &[toml::Value::String("svm".into())]);
}

#[test]
fn about_reports_build_and_thread() {
    let mut ctx = common::ctx(None);
    ctx.thread_id = "t-1".into();
    let out = common::call::<tools::About>(json!({}), &ctx, BTreeMap::new(), &[])
        .unwrap()
        .data();
    assert_eq!(out["package"], "dottie");
    assert_eq!(out["build"], dottie::BUILD);
    assert_eq!(out["sdk"], dottie::SDK);
    assert_eq!(out["world"], aomi_sdk::WORLD);
    assert_eq!(out["thread_id"], "t-1");
}

#[test]
fn telegram_agent_provisions_solana_wallets_and_routes_shortcuts_to_direct_tools() {
    let root: toml::Value = toml::from_str(include_str!("../../../aomi.toml")).unwrap();
    let agent = &root["agents"][0];
    assert_eq!(agent["name"].as_str(), Some("dottie"));
    let wallets = &agent["wallet_rules"];
    assert_eq!(wallets["agent"].as_bool(), Some(true));
    assert_eq!(wallets["create"].as_bool(), Some(true));
    assert_eq!(wallets["default"].as_str(), Some("instant"));
    assert_eq!(
        wallets["families"].as_array().unwrap(),
        &[toml::Value::String("svm".into())]
    );
    let tools = <dottie::AomiPackage as aomi_sdk::bindings::Guest>::describe().tools;
    let shortcuts = agent["shortcuts"].as_array().unwrap();
    for shortcut in shortcuts {
        let full = shortcut["tool"].as_str().unwrap();
        let tool = tools
            .iter()
            .find(|t| format!("dottie_{}", t.name) == full)
            .unwrap_or_else(|| panic!("{shortcut}"));
        assert_eq!(
            tool.audience,
            aomi_sdk::ToolAudience::Direct,
            "{}",
            tool.name
        );
        let schema: Value = serde_json::from_str(&tool.schema).unwrap();
        assert!(schema["properties"].get("text").is_some(), "{full}");
    }
    let commands: Vec<&str> = shortcuts
        .iter()
        .filter_map(|s| s.get("command").and_then(|c| c.as_str()))
        .collect();
    assert_eq!(commands, ["buy", "sell", "positions", "settings"]);
    // Group chats see only public research tools, never trading or wallets.
    let group: Vec<&str> = agent["telegram"]["group"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t.as_str())
        .collect();
    for private in [
        "dottie_buy",
        "dottie_sell",
        "dottie_wallet",
        "dottie_positions",
        "dottie_settings_set",
    ] {
        assert!(!group.contains(&private), "{private}");
    }
}

#[test]
fn a_pasted_mint_that_is_not_a_solana_address_is_refused_before_any_request() {
    // A base58-shaped value can still have the wrong decoded size.
    let invalid = "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";
    let out = data::<tools::Preview>(json!({ "token": invalid }));
    assert!(
        out["text"].as_str().unwrap().contains("not a Solana"),
        "{out}"
    );
}

#[test]
fn workspace_and_package_share_the_sdk8_pin() {
    let root: toml::Value = toml::from_str(include_str!("../../../Cargo.toml")).unwrap();
    let package: toml::Value = toml::from_str(include_str!("../Cargo.toml")).unwrap();
    let pin = &root["workspace"]["dependencies"]["aomi-sdk"];
    assert_eq!(
        pin["git"].as_str(),
        Some("https://github.com/aomi-labs/aomi-sdk")
    );
    assert_eq!(pin["rev"].as_str().map(str::len), Some(40));
    assert_eq!(
        package["dependencies"]["aomi-sdk"]["workspace"].as_bool(),
        Some(true)
    );
}
