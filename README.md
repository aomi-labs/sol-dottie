# Sol Dottie

Sol Dottie is the Solana sidekick from the "Ship a Financial Agent in an Hour"
clinic (Solana Hacker House London, Breakpoint 2026). This repo holds the site
and the Aomi project behind it: one package and one agent.

- `aomi.toml`: the project root. `[project] publisher`, the package list and
  the `dottie` agent (voice, chains, packages, Telegram group tools and
  shortcuts, wallet rules).
- `packages/dottie/`: the Aomi package, "Hoodit for Solana", built on aomi-sdk
  8 as a `wasm32-wasip2` component: memecoin research on GMGN (`chain=sol`),
  real traders and theses from Fomo, Jupiter exit quotes, Solana holdings,
  history and receipt-based PnL cards, watches, Telegram quick actions and
  settings. FluxBeam quotes and Solomon USDv reads live in their own skills.
  `aomi.toml` declares hosts, secrets, pacing and the `svm` transaction family;
  `skills/` holds the playbooks and `fixtures/` the recorded test cases.
- `agents/dottie.md`: Dottie's voice, loaded by the agent.
- `worker/`: the settings Worker (Cloudflare KV) behind quick-action settings.
- `web/`: the landing page and live desk, a Vite and React site on the published
  `@aomi-labs/widget` (4.0.2). It comes from the `dottie.html` design, in the
  workshop palette (#8E44AD, #A3D9A1, #F5B041, #D5DBDB, #6C3483).
- `docs/`: integration evidence, validation notes, release gates and the
  workshop script.
- `client/`: Node scripts that chat with a running Dottie, the same shape as
  the `aomi-labs/playground-example` template. `ask` sends one prompt and
  `tour` runs a scripted check of every tool.
- `tests/evals/`, `scripts/check-trace.mjs`: hosted conversation cases and the
  checker for normalized host traces.

Node 22.12+, Rust 1.98.0 with the `wasm32-wasip2` target (`rust-toolchain.toml`
installs both) and the Aomi CLI `@aomi-labs/cli@2.0.1` are required. npm's
`latest` tag still points at an old CLI, so install the exact version:
`npm i -g @aomi-labs/cli@2.0.1` (or `@next`). `web/` and `client/` form one pnpm
workspace. The root `pnpm-lock.yaml` and `Cargo.lock` pin dependencies.

## Run the site

```sh
pnpm install
pnpm dev            # http://localhost:3004
```

The desk has two modes:

- **Concept** (default): the sample-data conversation from the design. Nothing
  touches a wallet.
- **Live**: open `http://localhost:3004/?application_id=<id>` or set
  `VITE_DOTTIE_APPLICATION_ID` in `web/.env.local`. The middle column becomes
  the real Aomi widget, with Solana wallets only (Phantom, Solflare, Backpack,
  Glow), pinned Direct to that app. The playbook cards put a starter prompt in
  the composer without sending it. `?concept` forces the sample desk.

Build the static site with:

```sh
NODE_OPTIONS=--max-old-space-size=6144 pnpm build:web
```

`pnpm -C web run deploy` publishes `web/dist` through Cloudflare when credentials
are configured.

### Site config

Defaults live in `web/src/site-config.ts`. A Vite env var in `web/.env.local`
(see `web/.env.example`) overrides each one:

| Variable | Meaning |
| --- | --- |
| `VITE_DOTTIE_APPLICATION_ID` | Hosted Dottie app. Empty means concept mode. `VITE_DOTTIE_APP_ID` and `VITE_AOMI_APPLICATION_ID` are accepted as fallbacks. |
| `VITE_AOMI_API_URL` | Aomi backend. Empty means `https://chat.aomi.dev`. `VITE_AOMI_BASE_URL` is accepted as a fallback. |
| `VITE_DOTTIE_TELEGRAM_URL` | Telegram bot link for the "Meet me on Telegram" buttons. |

### Site files

- `web/index.html`: the page markup from the concept.
- `web/src/dottie.css`: the concept's styles, recoloured.
- `web/src/mock-desk.ts`: page chrome and the sample-data desk.
- `web/src/live-desk.tsx` and `web/src/live.css`: the live widget desk.

## Telegram groups

The root `aomi.toml` (`[agents.telegram.group]`) opts the Dottie agent into
group chats with an explicit public research tool allowlist: token discovery,
charts, holders, traders, exit quotes, Solana reads and web research. Personal
wallet/account tools and direct trading shortcuts are excluded; the host
continues personal or trading requests in the asker's DM. `/buy`, `/sell`,
`/positions` and `/settings` are `[[agents.shortcuts]]` that run Dottie's direct
tools without the model.

In a group, use `/ask@<bot_username> <question>`, mention Dottie, or reply to her
message. For mentions to work reliably, disable privacy mode through BotFather
(`/setprivacy` → Disable), then remove and re-add Dottie to existing groups.
`/ask` works with privacy mode on too. Untagged conversation receives no reply.
Start Dottie in a private chat once so she can send DM handoffs directly;
otherwise, follow the Open chat button she posts for the asker.

## Test the package

```sh
cargo test                                       # unit, replay and fixture tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
cargo build --target wasm32-wasip2 --release     # target/wasm32-wasip2/release/dottie.wasm
aomi build doctor                                # publish's manifest checks, no build
aomi build test                                  # builds the component, runs fixtures/
pnpm test:trace                                  # trace checker rules
pnpm test:settings                               # settings Worker
```

`packages/dottie/fixtures/*.json` are recorded cases, one or more per tool:
the tool's arguments, the secrets and wallet in scope, every HTTP exchange and
Solana read it makes, and the exact outcome (data, a staged transaction, or an
error). `cargo test` runs them natively through `run_fixtures!`; `aomi build
test` runs the same files against the built component. GMGN signs each
request with a fresh timestamp and client id, so GMGN-backed tools have
fixtures only for the cases that make no GMGN request. The replay, direct-trade
and PnL tests in `packages/dottie/tests/` cover those tools on recorded GMGN,
Fomo, Jupiter and RPC responses, offline.

### Package secrets

Builder secrets are `[[secrets]]` slots in `packages/dottie/aomi.toml`; the host
injects each as a header on its own hosts, and the package only sees whether
it is set. Set them with `aomi build secret set dottie <NAME>` once the package
is published.

| Secret | Needed | Used for |
| --- | --- | --- |
| `GMGN_API_KEY` | required | boards, token research, KOL and smart-money feeds, wallets, history |
| `FOMO_API_KEY` | optional | top traders, positions, theses, Fomo warnings (credits) |
| `JUPITER_API_KEY` | optional | exit quotes and quick-trade builds; keyless calls are paced to one per 2.2 s |
| `DOTTIE_SETTINGS_TOKEN` | optional | saved quick-action settings; unset means defaults (0.1/0.5/1 SOL buys, 25/50/100% sells) |

Solana reads (holdings, mint accounts, PnL receipts) go through the host's
`svm-read` on mainnet-beta, so there is no RPC URL to configure.

The settings Worker's host is a placeholder, `dottie-settings.aomi-labs.workers.dev`,
in `packages/dottie/aomi.toml` and `src/providers/settings.rs`. Deploy
`worker/` (see `worker/wrangler.jsonc`) and put its real host in both places
before setting `DOTTIE_SETTINGS_TOKEN`.

## What works today

| Capability | Status |
| --- | --- |
| Site, concept desk and live desk | Implemented. The real widget needs a hosted app ID. |
| Research: boards, find, card, chart, trades, holders, signals, wallets, exit | Implemented on GMGN `chain=sol`, mint accounts, RugCheck summaries and Jupiter quotes. |
| Real traders (`dottie_people`) | Implemented on the Fomo API, paced by the host to 18 requests a minute. |
| Positions, history, PnL and PnL cards | Implemented: RPC holdings on both token programs, GMGN history, receipts from `getTransaction`. |
| Telegram quick actions (/buy, /sell, /positions, /settings) | Direct tools. A reviewed buy or sell builds the exact Jupiter swap and returns it staged (`svm` instructions); the host simulates it and the wallet approves. `dottie_traded` reports it once it lands. |
| Model trades | The `dottie_trade` skill prepares swaps with Aomi's `jupiter` package (`jupiter_prepare`). |
| FluxBeam WSOL/FLUXB quotes, Solomon USDv reads | In the `dottie_fluxbeam` and `dottie_earn` skills. |
| FluxBeam trade preparation, Solomon enrollment | Disabled until verified. |

The package never signs or broadcasts: it stages, and the host simulates and
asks the wallet. Common Solana capabilities come from Aomi's packages
(`aomi/jupiter` always on; Kamino, Marinade, Raydium and Orca by default).

The host paces every provider from `[[network.pace]]`: GMGN's weight window,
Fomo's per-minute cap and keyless Jupiter. Within a call, Dottie shares
identical requests and caches reads. Each call starts fresh, so a PnL card's
id carries the card itself (a redraw needs no stored state) and a page
cursor carries its own position.

## Chat from Node

`client/` reaches Dottie in direct mode with a guest sign-in:

```sh
cp client/.env.example client/.env       # set AOMI_APPLICATION_ID and AOMI_BASE_URL
pnpm --filter client ask "Which build are you?"
pnpm tour
```

`tour` runs scripted sessions against the hosted app. It
prints each tool call and the final reply. Bump `BUILD` in
`packages/dottie/src/lib.rs` on every change so `dottie_about` shows which build
answered.

## Publish

Publishing is the builder's own step: the CLI builds the components locally
(or in this repo's CI) and uploads them. Aomi never compiles this source.

1. Set `[project] publisher` in `aomi.toml`. It is a placeholder,
   `replace-me`: the publisher is the lowercased GitHub login of the account
   whose builder key publishes (`aomi build whoami`). Replace the
   `replace-me/dottie` id in `[[agents]] packages` with it too.
2. Create a builder key at aomi.build -> Keys and give it to the CLI as
   `AOMI_BUILDER_KEY` (or `--key-file`).
3. Check, then publish and make the release current:

   ```sh
   aomi build doctor
   aomi build test
   aomi build publish --promote
   ```

   Staging: prefix the commands with `AOMI_BUILD_URL=https://staging.aomi.build`.
4. Set the package secrets: `aomi build secret set dottie GMGN_API_KEY` (it
   reads the value from stdin or a prompt), and the optional ones above.

CI can do step 3: the manual **Publish to Aomi** workflow
(`.github/workflows/publish.yml`) calls Aomi's reusable
`publish-packages.yml` and needs the repository secret `AOMI_BUILDER_KEY`.
`Checks` builds, tests and runs `aomi build doctor` and `aomi build test` on
every push; it never publishes.

### Review and testing

A new package is live but unlisted. To try it before review, create an
activation code and activate it on a tester's account:

```sh
aomi build codes create dottie        # builder: prints a code, shown once
aomi library activate                 # tester: asks for the code
aomi library on <publisher>/dottie    # tester: activation alone leaves an unverified package off
```

An Aomi operator reviews the release's capability envelope (hosts, secret
slots, the `svm` transaction family, guards) and lists it. Later releases with
the same or a narrower envelope stay verified; a wider one (a new host, secret
or transaction family) waits for review again.

## Live chat setup

1. Publish the package and agent as above. Record the release and the agent.
2. Set `VITE_DOTTIE_APPLICATION_ID` and `VITE_AOMI_API_URL` in `web/.env.local`,
   or open `http://localhost:3004/?application_id=<id>`.
3. Point the Telegram adapter at the same agent.
4. Complete the [release gates](docs/release.md). A successful build does not
   prove hosted skill activation or trades.
