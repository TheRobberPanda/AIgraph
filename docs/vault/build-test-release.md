---
title: Build, test, CI and release
tags: [aigraph, build, test, release]
---

# Build, test, CI and release

What you need, the commands, what passes, what looks like a failure but is not, and how a release is cut.

## Needs

- Rust, with the `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`).
- `wasm-bindgen-cli` **0.2.130** (must equal the pinned `wasm-bindgen` in `ui/Cargo.toml`; bump both together).
- Node (CI uses 20). `npm ci` installs the Tauri CLI and Vite.
- On Linux: `libwebkit2gtk-4.1-dev`, `libasound2-dev`, `clang`, `libclang-dev` (see `check.yml`).

## Commands

| Task | Command | What it does |
|---|---|---|
| Run the app (dev) | `npm run tauri dev` or `start.bat` on Windows | Runs `dev`, which runs `build:ui:dev` first (quick dev-profile WASM, seconds when incremental). `start.bat` sets `VITE_BUILD_TAG=rust` (the "rust" tag bottom-right) |
| Build the interface only (release) | `npm run build:ui` | `cargo build --release` for `ui/` to WASM (fat LTO, minutes), then `wasm-bindgen --target web` into `src/wasm/`. Used by `npm run build`, not by dev |
| Build the interface only (dev) | `npm run build:ui:dev` | Same, with the `[profile.dev]` of `ui/Cargo.toml` (`opt-level = 1`, no LTO). Name section stripped: with it the WASM is 100 MB, without it about 19 MB |
| Look at the UI in a browser | `npm run dev`, open `http://localhost:1420` | Vite plus the mock backend (`src/dev-mock.ts`) |
| Full frontend build | `npm run build` | `build:ui`, `tsc --noEmit`, `vite build` |
| Check the interface | `cargo check --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown` | No warnings from your file |
| Interface tests | `cargo test --manifest-path ui/Cargo.toml` | Covers `ui/src/shared` and the pure helpers |
| Backend tests | `cargo test --manifest-path src-tauri/Cargo.toml` | Unit and integration tests; live ones skipped |
| Backend tests, as CI runs them | from `src-tauri`: `cargo test --no-default-features` | Run from `src-tauri`, not from the root (rpath, see below) |
| Lint | from `src-tauri`: `cargo fmt -- --check` and `cargo clippy --no-default-features -- -D warnings` | CI runs both |
| Live model tests | `IDEA_GRAPH_MODEL=<model> cargo test --manifest-path src-tauri/Cargo.toml -- --ignored` | Need a running server or a key. OpenRouter costs money |
| Engine calibration | `cargo run --example engine_probe -- --engine <pairs.tsv>` (from `src-tauri`; the example's doc comment has the exact invocation) | Grades pairs for the NLI and LLM judges |
| Package (Linux) | `npm run package` | Uses `LD_LIBRARY_PATH` for the release libraries |

Ports: the dev server is pinned to **1420** with `strictPort`. A second dev app, or a browser preview left
running, makes the next start fail with "Port 1420 is already in use".

## What looks like a failure but is not

- "Waiting for your frontend dev server to start on http://localhost:1420/" repeating: `build:ui:dev` is still
  compiling `ui/`. Vite, and so the port, only start after it ends. The first build in a fresh `ui/target` takes
  a few minutes; later ones take seconds. (Dev used to run the release build, fat LTO, and sat here for many
  minutes on every UI change; do not point `dev` back at `build:ui`.)
- The first build after a profile change is slow. Dev builds optimise dependencies (`[profile.dev.package."*"]
  opt-level = 3`); release uses fat LTO and `opt-level = "z"` for the WASM.
- "Access is denied … aigraph.exe" from `cargo test`: the dev app is running and holds the binary. Close it, or
  use another `CARGO_TARGET_DIR`.
- `libsherpa-onnx-c-api.so: cannot open shared object file` (exit 127): run the tests from `src-tauri`, not from
  the root. Cargo reads `.cargo/config.toml` from the working directory, and that is where the `$ORIGIN` rpath lives.
- `undefined symbol: __isoc23_strtol` on Ubuntu 22.04: use 24.04; the prebuilt onnxruntime needs glibc 2.38.

## CI

- `.github/workflows/check.yml` — **manual only** (`workflow_dispatch`). Builds on Ubuntu 24.04: npm build,
  `cargo fmt --check`, clippy with `-D warnings`, `cargo test --no-default-features`. Comments say why each
  step is the way it is; read them before changing a step.
- `.githooks/pre-push` — the per-push gate, since CI is manual. Reads the refs being pushed and runs only
  what they touch: `ui/` → `cargo check` (wasm32) plus `cargo test` for the interface; `src-tauri/` →
  `cargo test` run from `src-tauri`. A docs-only push runs nothing; a new or unknown remote ref runs both.
  Enabled per clone by `git config core.hooksPath .githooks`. It does not run fmt or clippy: those are
  still `check.yml` only.
- `.github/workflows/release.yml` — the release builders. Releases are built on the dev machine by
  `scripts/release.sh` (Linux installers only; Windows installers cannot be built there), which puts a draft
  on GitHub Releases.

## Testing map

Where tests live and what they pin:

- `src-tauri/src/**` — unit tests inside modules. Largest: `store/mod.rs` (58), `notes/mod.rs` (43),
  `chat/mod.rs` (28), `llm/openai_compat.rs` (23), `reconcile/policy.rs` (17). See each note for its count.
- `src-tauri/tests/chat_purity.rs` — the chat's purity invariant. Must pass.
- `src-tauri/tests/reconcile_fixtures.rs`, `lmstudio_live.rs`, `openrouter_live.rs`, `real_session.rs`,
  `speech.rs` — ignored by default; need a model, a key or the speech download.
- `src-tauri/tests/downloads.rs` — the download manager against a local server (9 tests, about 2 s). Run with
  `cargo test --manifest-path src-tauri/Cargo.toml --test downloads`. Do not pass a bare `downloads` filter: it
  matches the registry's unit tests in `src/downloads.rs` and filters these out.
- `ui/src/**` tests — `shared/notes.rs` (12), `components/graph.rs` (9), `components/models.rs` (6), and others.

A change to a pipeline stage needs its stage's tests to pass and, for prompts, a look at the live-test output
([[change-recipes]] recipe 6).

## Versioning and release

- Version lives in four places and must agree: `package.json`, `src-tauri/Cargo.toml`,
  `src-tauri/tauri.conf.json` and `ui/Cargo.toml` (the window's footer). `scripts/release.sh` checks
  that they agree before it builds.
- `CHANGELOG.md` gets an entry per release. It is behind: see [[drift-log]].
- `RELEASING.md` is the step-by-step. Run the release from a clean `main`.

## Git hygiene

- `*.db`, `*.sqlite`, `transcripts/` are ignored on purpose: they are the person's private thinking.
- `src/wasm/`, `ui/target/`, `src-tauri/target/` are build output.
- `core.fileMode` is `false` in this repo. On Windows the shell scripts otherwise show phantom mode changes
  that block branch switches.

## Read next

[[change-recipes]] · [[invariants]] · [[drift-log]]
