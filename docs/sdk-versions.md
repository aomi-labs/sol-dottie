# Dottie SDK versions

| Repository | SDK | Purpose |
| --- | --- | --- |
| `aomi-labs/sol-dottie-playground` | `=6.0.0` | Existing Telegram bot/app deployment, with managed Solana wallets. |
| `aomi-labs/sol-dottie` | aomi-sdk 8 (git pin) | Dottie as an Aomi package project: `packages/dottie` plus the `dottie` agent. |

aomi-sdk 8 is not on crates.io. The workspace pins the git revision Aomi's
runtime and packages use (`Cargo.toml`, `[workspace.dependencies] aomi-sdk`),
with the `svm` feature for Solana reads and staged instructions and `testing`
for the fixtures. Rust is 1.98.0 with the `wasm32-wasip2` target
(`rust-toolchain.toml`).

What changed from the SDK 7 app (`apps/dottie`, a native library loaded over
the C ABI and deployed from `.aomi/config.json`):

- The package is a `wasm32-wasip2` component (world 1), built and published
  by the builder with `aomi build publish`. The repository import and the
  GitHub deploy workflow are gone.
- Tools are SDK 8 `Tool`s registered with `package!`. The host prefixes them
  with the package name, so `buy` is `dottie_buy`.
- HTTP goes through `aomi_sdk::http` to the hosts in `aomi.toml`; secrets are
  `[[secrets]]` slots the host injects. Solana reads use the host's
  `svm-read`; `SOLANA_RPC_URL` and `DOTTIE_SETTINGS_URL` are gone.
- Provider pacing moved from an in-process gate to `[[network.pace]]`.
- The direct buy and sell tools used to return a routed `stage_jupiter_swap`
  call for the host. They now build the swap with Jupiter themselves and
  return `Outcome::stage` with the `svm` instructions, continued by
  `dottie_traded` once the transaction lands. Model-driven trades use the
  `aomi/jupiter` package's `jupiter_prepare`.
- Every call starts fresh. PnL card ids carry the card, and page cursors
  carry their position, instead of living in a process cache.
- Persona text is the agent's voice (`agents/dottie.md`); playbooks are the
  package's skills (`packages/dottie/skills/`).

Do not move the existing bot to this repository as part of the SDK upgrade.
Its current deployment remains owned by `sol-dottie-playground`.
