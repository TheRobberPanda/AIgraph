# AIGraph

Desktop app for thinking out loud with a language model. You talk; on **Done**, a
model reads the conversation back and pulls out your ideas; each idea becomes a
node on a map linked to the exact sentence it came from.

Stack: Tauri v2 · React 18 + TypeScript + Vite (frontend) · Rust (backend, SQLite).

## Must do, every session

- Reply in caveman style (terse, no filler). Code, commands, paths stay exact.
- When changing code through Claude: fable-5.2 writes the detailed task
  instructions, then sonnet-5.5 agent swarm executes them. Claude reviews the diff
  and runs the build/tests before reporting back.
- Rule above void when code changes are not driven through Claude — e.g. working
  directly in opencode instead of the Claude GUI.

## Work fast (paid model — don't over-think)

1. Locate code with `Grep`/`Glob`, never by reading files blind. Read only the
   exact lines/range a change needs.
2. The project map is `PROJECT_INDEX.md`. Read only the relevant section with
   offset/limit — never the whole file.
3. When the map says a concept lives in module `X`, open just `X`'s relevant
   function, not the file.
4. Make the simplest change that works. Don't refactor beyond the task.

## Backend pipeline

Respect each stage's invariant:

- `chat/` — user conversation, provably unsteered (see `tests/chat_purity.rs`)
- `session/` — boundary detection and archiving (nothing is lost)
- `extract/` — transcript -> proposed ideas -> verified (no unverified quote)
- `reconcile/` — new idea or change to an existing one (under-merge, never over-merge)
- `embed/` — local vectors for shortlisting and layout (never leaves the machine)
- `store/` — SQLite, plus markdown the user owns (no lock-in)

## Build & test

- Dev: `npm run tauri dev`
- Typecheck+build frontend: `npm run build`
- Backend tests: `cargo test --manifest-path src-tauri/Cargo.toml`
- Live-model tests ignored by default; run with `IDEA_GRAPH_MODEL=<model>`.

Setup, install, GPU/LM-Studio guidance: `README.md`.