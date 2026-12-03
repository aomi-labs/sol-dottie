//! Dottie: a Solana trading friend. Hoodit's habits on Solana: GMGN finds
//! coins and labels wallets, Fomo brings real traders and their theses,
//! RugCheck reads authorities and fees, Jupiter proves the exit and builds
//! the trades the host stages.
//!
//! Layers, one way down: `tools` (thin adapters) → `domain` (Dottie's
//! rules) → `providers` (one per source) → `runtime` (cache and the one
//! request path); `view` builds every model-facing reply. The package is a
//! wasm32-wasip2 component for aomi-sdk 8 (`aomi:package@1.0.0`).
pub mod card;
pub mod domain;
pub mod providers;
pub mod runtime;
pub mod tools;
pub mod view;

/// Bump this when you ship a change so `dottie_about` shows which build is running.
pub const BUILD: &str = "v5.0";
/// The aomi-sdk this build is compiled against.
pub const SDK: &str = "8.0.0";

aomi_sdk::package!(
    tools::Signals,
    tools::Scan,
    tools::Find,
    tools::Token,
    tools::People,
    tools::Chart,
    tools::Trades,
    tools::Holders,
    tools::Wallet,
    tools::Exit,
    tools::Check,
    tools::CardTool,
    tools::History,
    tools::Positions,
    tools::Pnl,
    tools::About,
    tools::Assets,
    tools::Preview,
    tools::Buy,
    tools::Sell,
    tools::Traded,
    tools::PositionsView,
    tools::SettingsView,
    tools::SettingsGet,
    tools::SettingsSet,
    tools::FluxbeamQuote,
    tools::FluxbeamPrepare,
    tools::SolomonProduct,
    tools::SolomonPosition,
    tools::SolomonPrepare,
);

#[cfg(test)]
mod tests {
    use aomi_sdk::ToolAudience;
    use aomi_sdk::bindings::Guest;
    use serde_json::Value;

    fn tools() -> Vec<(String, String, Value, ToolAudience, bool)> {
        super::AomiPackage::describe()
            .tools
            .into_iter()
            .map(|t| {
                (
                    t.name,
                    t.description,
                    serde_json::from_str(&t.schema).unwrap(),
                    t.audience,
                    t.continuation,
                )
            })
            .collect()
    }

    #[test]
    fn manifest_lists_model_direct_and_follow_up_tools() {
        let manifest = super::AomiPackage::describe();
        assert_eq!(manifest.contract, aomi_sdk::WORLD);
        let tools = tools();
        let names: Vec<&str> = tools.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "signals",
                "scan",
                "find",
                "token",
                "people",
                "chart",
                "trades",
                "holders",
                "wallet",
                "exit",
                "check",
                "card",
                "history",
                "positions",
                "pnl",
                "about",
                "assets",
                "preview",
                "buy",
                "sell",
                "traded",
                "positions_view",
                "settings_view",
                "settings_get",
                "settings_set",
                "fluxbeam_quote",
                "fluxbeam_prepare",
                "solomon_product",
                "solomon_position",
                "solomon_prepare"
            ]
        );
        let direct: Vec<&str> = tools
            .iter()
            .filter(|t| t.3 == ToolAudience::Direct)
            .map(|t| t.0.as_str())
            .collect();
        assert_eq!(
            direct,
            ["preview", "buy", "sell", "positions_view", "settings_view"]
        );
        let follow_ups: Vec<&str> = tools.iter().filter(|t| t.4).map(|t| t.0.as_str()).collect();
        assert_eq!(follow_ups, ["traded"]);
        assert!(tools.iter().all(|t| t.2["additionalProperties"] == false));
        // The model's catalogue stays small: direct tools never reach it.
        let descriptions: usize = tools
            .iter()
            .filter(|t| t.3 == ToolAudience::Model)
            .map(|t| t.1.len())
            .sum();
        assert!(
            descriptions < 7000,
            "tool descriptions are {descriptions} chars"
        );
    }

    #[test]
    fn skills_and_voice_stay_small() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/skills");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let chars = std::fs::read_to_string(&path).unwrap().len();
            assert!(chars < 7000, "{} is {chars} chars", path.display());
        }
        let voice = concat!(env!("CARGO_MANIFEST_DIR"), "/../../agents/dottie.md");
        assert!(std::fs::read_to_string(voice).unwrap().len() < 3000);
    }

    /// The host makes every property required, so optional ones must accept null.
    #[test]
    fn optional_arguments_accept_null() {
        for (name, _, schema, ..) in tools() {
            let required: Vec<&str> = schema["required"]
                .as_array()
                .map(|r| r.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            for (field, prop) in schema["properties"].as_object().into_iter().flatten() {
                if required.contains(&field.as_str()) {
                    continue;
                }
                let text = prop.to_string();
                assert!(
                    text.contains("\"null\""),
                    "{name}.{field} is optional but not nullable: {text}"
                );
            }
        }
    }

    #[test]
    fn tool_object_schemas_always_have_properties() {
        fn check(schema: &Value, tool: &str) {
            match schema {
                Value::Object(fields) => {
                    if schema["type"] == "object"
                        || schema["type"]
                            .as_array()
                            .is_some_and(|types| types.iter().any(|kind| kind == "object"))
                    {
                        assert!(schema["properties"].is_object(), "{tool}: {schema}");
                    }
                    for value in fields.values() {
                        check(value, tool);
                    }
                }
                Value::Array(items) => {
                    for value in items {
                        check(value, tool);
                    }
                }
                _ => {}
            }
        }
        for (name, _, schema, ..) in tools() {
            check(&schema, &name);
        }
    }

    #[test]
    fn every_fixture() {
        aomi_sdk::testing::run_fixtures!("fixtures");
    }
}
