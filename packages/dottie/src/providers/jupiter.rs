//! Jupiter read-only quotes: the router Dottie stages trades through
//! (`swap`), so a quote here is the best proof a size can get
//! out. Keyless works at about one request per two seconds; the operator's
//! `JUPITER_API_KEY` lifts that.
use crate::providers::{SOL, USDC, num};
use crate::runtime::{Fail, Request, Runtime, Source, Turn, send};
use aomi_sdk::http;
use serde_json::Value;
use std::time::Duration;

const URL: &str = "https://api.jup.ag/swap/v1/quote";
/// Quote and instructions in one reply, for a wallet (`taker`).
const BUILD_URL: &str = "https://api.jup.ag/swap/v2/build";
const TTL: Duration = Duration::from_secs(15);
const PRICE_TTL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    /// Atomic units of the input and output tokens.
    pub in_amount: String,
    pub out_amount: String,
    pub min_out: String,
    pub price_impact_pct: Option<f64>,
    /// The venues of each hop (`Whirlpool`, `Pump.fun Amm`…).
    pub route: Vec<String>,
    /// Jupiter's dollar value of the swap.
    pub usd_value: Option<f64>,
}

#[derive(Clone, Copy)]
pub struct Jupiter<'a> {
    rt: &'a Runtime,
    turn: &'a Turn,
}

impl<'a> Jupiter<'a> {
    pub fn new(rt: &'a Runtime, turn: &'a Turn) -> Self {
        Self { rt, turn }
    }

    /// An exact-in quote for `amount` atomic units of `input`.
    pub async fn quote(
        self,
        input: &str,
        output: &str,
        amount: &str,
        slippage_bps: u32,
    ) -> Result<Quote, Fail> {
        self.quote_ttl(input, output, amount, slippage_bps, TTL)
            .await
    }

    /// SOL's dollar price from a 1 SOL → USDC quote.
    pub async fn sol_usd(self) -> Result<f64, Fail> {
        let q = self
            .quote_ttl(SOL, USDC, "1000000000", 50, PRICE_TTL)
            .await?;
        num(&Value::String(q.out_amount))
            .map(|out| out / 1e6)
            .filter(|p| *p > 0.0)
            .ok_or_else(|| Fail::bad(Source::Jupiter, "SOL quote without an amount"))
    }

    async fn quote_ttl(
        self,
        input: &str,
        output: &str,
        amount: &str,
        slippage_bps: u32,
        ttl: Duration,
    ) -> Result<Quote, Fail> {
        // Keyless quotes are paced by the host (`[[network.pace]]` for
        // api.jup.ag, skipped when the operator's key is set and injected).
        let request = Request::new(
            Source::Jupiter,
            format!("jupiter:{input}>{output}:{amount}:{slippage_bps}"),
            ttl,
        )
        .live_only();
        let query = [
            ("inputMint", input.to_string()),
            ("outputMint", output.to_string()),
            ("amount", amount.to_string()),
            ("slippageBps", slippage_bps.to_string()),
        ];
        let value = self
            .rt
            .fetch(self.turn, request, || async {
                let response = send(Source::Jupiter, http::get(URL).query(&query)).await?;
                let status = response.status();
                let body: Value = response.json().unwrap_or(Value::Null);
                unwrap_response(status, body)
            })
            .await?;
        parse_quote(&value)
    }
}

/// One exact-in swap to build: mints, atomic input, tolerance, the wallet
/// that signs, and the staged transaction's kind.
pub struct Swap<'s> {
    pub input: &'s str,
    pub output: &'s str,
    pub amount: &'s str,
    pub slippage_bps: u32,
    pub taker: &'s str,
    pub kind: &'s str,
}

/// A built swap, checked against its request: the summary the user sees
/// and the instructions to stage, with the HTTP record they rest on.
pub struct Built {
    pub summary: Value,
    pub stage: Value,
    pub record: Option<u32>,
}

impl<'a> Jupiter<'a> {
    /// Builds an exact-in swap for `taker`: Jupiter quotes and returns its
    /// instructions in order (compute budget, setup, swap, cleanup). Refused
    /// unless the build is the requested trade: same mints, the exact input,
    /// no wider slippage, a minimum within that tolerance.
    pub async fn build(self, swap: Swap<'_>, description: String) -> Result<Built, Fail> {
        let Swap {
            input,
            output,
            amount,
            slippage_bps,
            taker,
            kind,
        } = swap;
        let query = [
            ("inputMint", input.to_string()),
            ("outputMint", output.to_string()),
            ("amount", amount.to_string()),
            ("slippageBps", slippage_bps.to_string()),
            ("taker", taker.to_string()),
        ];
        let request = Request::new(
            Source::Jupiter,
            format!("jupiter-build:{input}>{output}:{amount}:{slippage_bps}:{taker}"),
            Duration::ZERO,
        )
        .uncached();
        let value = self
            .rt
            .fetch(self.turn, request, || async {
                let response = send(Source::Jupiter, http::get(BUILD_URL).query(&query)).await?;
                let status = response.status();
                let record = response.record().ok();
                let body: Value = response.json().unwrap_or(Value::Null);
                Ok(serde_json::json!({ "build": unwrap_response(status, body)?, "record": record }))
            })
            .await?;
        let raw = &value["build"];
        let quote = parse_quote(raw)?;
        let mismatch = |what: &str| {
            Err(Fail::bad(
                Source::Jupiter,
                format!("the swap build's {what} differs from the request"),
            ))
        };
        if raw["inputMint"].as_str() != Some(input) || raw["outputMint"].as_str() != Some(output) {
            return mismatch("token");
        }
        if quote.in_amount != amount {
            return mismatch("input amount");
        }
        if raw["slippageBps"]
            .as_u64()
            .is_none_or(|bps| bps > u64::from(slippage_bps))
        {
            return mismatch("slippage");
        }
        let (expected, minimum) = (
            quote.out_amount.parse::<u128>().unwrap_or(0),
            quote.min_out.parse::<u128>().unwrap_or(0),
        );
        if minimum > expected || minimum < expected * (10_000 - u128::from(slippage_bps)) / 10_000 {
            return mismatch("minimum output");
        }
        let instruction = |ix: &Value| -> Result<Value, Fail> {
            let accounts: Vec<Value> = ix["accounts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| {
                    serde_json::json!({
                        "pubkey": a["pubkey"],
                        "is_signer": a["isSigner"].as_bool().unwrap_or(false),
                        "is_writable": a["isWritable"].as_bool().unwrap_or(false),
                    })
                })
                .collect();
            match (ix["programId"].as_str(), ix["data"].as_str()) {
                (Some(program), Some(data)) => Ok(serde_json::json!({
                    "program_id": program, "accounts": accounts, "data_base64": data,
                })),
                _ => Err(Fail::bad(Source::Jupiter, "swap instruction is incomplete")),
            }
        };
        let mut instructions = vec![];
        for field in [
            "computeBudgetInstructions",
            "tokenLedgerInstruction",
            "setupInstructions",
            "swapInstruction",
            "cleanupInstruction",
            "otherInstructions",
        ] {
            match &raw[field] {
                Value::Array(list) => {
                    for ix in list {
                        instructions.push(instruction(ix)?);
                    }
                }
                Value::Object(_) => instructions.push(instruction(&raw[field])?),
                _ if field == "swapInstruction" => {
                    return Err(Fail::bad(Source::Jupiter, "swap build without a swap"));
                }
                _ => {}
            }
        }
        let tables: Vec<Value> = match raw["addressLookupTableAddresses"].as_array() {
            Some(list) if !list.is_empty() => list.clone(),
            _ => raw["addressesByLookupTableAddress"]
                .as_object()
                .map(|m| m.keys().map(|k| Value::String(k.clone())).collect())
                .unwrap_or_default(),
        };
        let stage = serde_json::json!({
            "instructions": instructions,
            "description": description,
            "kind": kind,
            "version": if tables.is_empty() { "legacy" } else { "v0" },
            "address_lookup_tables": tables,
            "compute_units": null,
            "priority_microlamports": null,
            "commitment": null,
        });
        let summary = serde_json::json!({
            "input_mint": input,
            "output_mint": output,
            "in_amount_raw": quote.in_amount,
            "expected_out_raw": quote.out_amount,
            "minimum_out_raw": quote.min_out,
            "slippage_bps": raw["slippageBps"],
            "price_impact_pct": quote.price_impact_pct,
            "route": quote.route,
        });
        Ok(Built {
            summary,
            stage,
            record: value["record"].as_u64().and_then(|r| u32::try_from(r).ok()),
        })
    }
}

/// Jupiter answers 400 with an error code when no route exists; that is an
/// answer (`NoRoute`), not an outage.
fn unwrap_response(status: u16, body: Value) -> Result<Value, Fail> {
    match status {
        200..=299 => Ok(body),
        429 => Err(Fail::RateLimited {
            source: Source::Jupiter,
            retry_after_s: 10,
        }),
        401 | 403 => Err(Fail::Unconfigured(Source::Jupiter)),
        _ => {
            let code = body["errorCode"]
                .as_str()
                .or(body["error"].as_str())
                .unwrap_or("")
                .to_string();
            let upper = code.to_ascii_uppercase();
            if upper.contains("ROUTE")
                || upper.contains("NOT_TRADABLE")
                || upper.contains("NO_ROUTES")
            {
                Err(Fail::NoRoute("Jupiter found no route at this size".into()))
            } else {
                Err(Fail::unavailable(
                    Source::Jupiter,
                    format!(
                        "HTTP {status} {}",
                        code.chars().take(80).collect::<String>()
                    ),
                ))
            }
        }
    }
}

pub fn parse_quote(value: &Value) -> Result<Quote, Fail> {
    let amount = |field: &str| {
        value[field]
            .as_str()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_string)
            .ok_or_else(|| Fail::bad(Source::Jupiter, format!("quote without {field}")))
    };
    let out_amount = amount("outAmount")?;
    if out_amount.trim_start_matches('0').is_empty() {
        return Err(Fail::NoRoute("Jupiter quoted zero output".into()));
    }
    let route = value["routePlan"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step.pointer("/swapInfo/label").and_then(Value::as_str))
        .fold(Vec::<String>::new(), |mut labels, label| {
            if !labels.iter().any(|l| l == label) {
                labels.push(label.to_string());
            }
            labels
        });
    Ok(Quote {
        in_amount: amount("inAmount")?,
        out_amount,
        min_out: amount("otherAmountThreshold")?,
        // Jupiter reports impact as a fraction ("0.0002" = 0.02%).
        price_impact_pct: num(&value["priceImpactPct"]).map(|f| f * 100.0),
        route,
        usd_value: num(&value["swapUsdValue"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quotes_parse_and_missing_routes_are_answers() {
        let q = parse_quote(&json!({
            "inAmount": "100000000", "outAmount": "321329633106",
            "otherAmountThreshold": "319722984941", "priceImpactPct": "0.0002306",
            "swapUsdValue": "8.92",
            "routePlan": [{"swapInfo": {"label": "Whirlpool"}}, {"swapInfo": {"label": "Whirlpool"}}]
        }))
        .unwrap();
        assert_eq!(q.route, ["Whirlpool"]);
        assert!((q.price_impact_pct.unwrap() - 0.02306).abs() < 1e-9);
        assert_eq!(q.usd_value, Some(8.92));
        let none = unwrap_response(400, json!({"errorCode": "COULD_NOT_FIND_ANY_ROUTE"}));
        assert!(matches!(none, Err(Fail::NoRoute(_))));
        assert!(matches!(
            unwrap_response(429, Value::Null),
            Err(Fail::RateLimited { .. })
        ));
        assert!(
            parse_quote(&json!({"inAmount": "1", "outAmount": "0", "otherAmountThreshold": "0"}))
                .is_err()
        );
    }
}
