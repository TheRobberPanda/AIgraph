# AIGraph

Desktop app for thinking out loud with a language model. You talk; on **Done**, a
model reads the conversation back and pulls out your ideas; each idea becomes a
node on a map linked to the exact sentence it came from.

Stack: Tauri v2 · Rust everywhere.

- `src-tauri/` — backend (Rust, SQLite).
- `ui/` — the whole interface (Rust, Leptos 0.8 `csr`, compiled to WASM).
- `src/` — only the page the WASM loads into: `main.ts`, the CSS, a dev mock.
- Vite is still here on purpose: it bundles the WASM, CSS and fonts and serves
  them to the Tauri webview. There is no React and no TypeScript UI code.

## Must do, every session

- Reply in caveman style (terse, no filler). Code, commands, paths stay exact.
- **Read the technical vault before changing the app.** `docs/vault/00-start-here.md`
  routes you to the note for your task. Read `docs/vault/invariants.md` before touching
  any pipeline stage. When a change alters a contract (command name or shape, event,
  table, CSS class, module boundary), update its vault note in the same change.
  `docs/vault/drift-log.md` lists notes already known to be wrong.
- When changing code through Claude: Fable writes the detailed task
  instructions, Sonnet subagents execute them. Claude then reviews the diff and
  runs the build/tests before reporting back. Design decisions (layout,
  behaviour, key maps) are made by the senior model and written into the brief —
  not left to the subagent.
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

## How the interface got to Rust

The interface was React 18 + TypeScript until November 2026. It was ported, not
redesigned, in one commit (`0243cc7`, "Draw the whole interface in Rust, and let
React go"), under the contract in `ui/PORTING.md`:

- **One module per React file.** `Foo.tsx` → `ui/src/components/foo.rs`. Each
  module's doc comment says `Was \`Foo.tsx\`.` so the old file can be found.
- **Same markup, same class names.** The CSS was not rewritten. `src/styles.css`
  still styles everything, so class names are the contract between `ui/` and
  the stylesheets. Renaming a class in Rust breaks the look silently.
- **`src/lib/` became `ui/src/shared/`**, behaviour unchanged: command wrappers,
  types, logic with no drawing in it. `App.tsx` became `ui/src/app.rs` plus
  `ui/src/app/*.rs` (shell, topbar, chat, places, overlays).
- **React idioms mapped one to one:** `useState` → `RwSignal`, `useEffect` →
  `Effect::new` / `spawn_local`, `useMemo` → `Memo`, function props →
  `Callback<T>`, lists → `<For>`, conditionals → `<Show>` / `.then(|| view!{})`.
- **d3-force was replaced** by a hand-rolled simulation in
  `ui/src/components/graph.rs`. No JS libraries remain in the UI.
- The React tree was deleted in the same commit.

After the port, three surfaces were redesigned (`bc7fe0d`): Review (two-pane
triage with keyboard control), Ask and Make (one shared "workbench" layout),
and the conversation marks (one `ConvTag`). Those were designed against the
React code first, then ported, so their React originals exist only in history:

```bash
git show 58b63db:src/components/Review.tsx
```

Use that form (`git show <commit>:src/components/Foo.tsx`) whenever a Rust
module's behaviour is unclear — the React file it replaced is the reference.
Pre-redesign originals are at `1f1db00`.

`ui/PORTING.md` rules 1–12 still hold for any new UI work. Its "What not to
touch" section is from mid-port and is out of date (it speaks of a React `src/`
that no longer exists).

## Working in `ui/`

- **Data goes through `ui/src/shared/`.** Never call a backend command from a
  component directly and never re-implement logic that `shared` has. If a
  command wrapper is missing, add it in `shared`, not in the component.
- **Backend calls:** `ui/src/tauri.rs` — `invoke`, `call`, `listen`,
  `listen_scoped` (unsubscribes when the component goes away).
- **Browser glue:** `ui/src/local.rs` — `on_cleanup` and `cb` for closures that
  hold browser values (not `Send`; the webview is one thread), `listen_dom` /
  `listen_capture` for DOM listeners that remove themselves, `store` / `stored`
  for local storage, `sleep`, `frame`, `Bus`.
- **Anything that outlives its component is a bug**: window listeners, timers,
  animation-frame loops, signals read after disposal. The port fixed several
  (map frame loop, resize observers, a rail closure). Use the helpers above;
  inside async blocks use `try_set` / `try_get` on signals.
- **Reusable pieces:** `components/kit.rs` (Sheet, Confirm, Select, Tooltip,
  Notice…), `lists.rs` (ContextMenu, WindowedList, FolderMark…), `markdown.rs`,
  `definitions.rs` (`ConvTag`, `ImportNote`, `Addenda`, `NoIdeas`).
- **Generated, do not hand-edit:** `ui/src/icons.rs`, `ui/src/shared/i18n_table.rs`.
  No generator script is checked in; change them deliberately and say so.
- **Text** goes through `shared::i18n::t("key")`. Dates and money through
  `ui/src/format.rs`. Tooltips are a `data-tip` attribute.
- **Escape** is handled by layers in `shared::escape`; a panel inside `Sheet`
  must not add its own Escape handler.
- **No new crates** without a reason in the module doc comment. `wasm-bindgen`
  is pinned (`=0.2.130`) and must equal the installed `wasm-bindgen` CLI
  version; bump both together.
- **Comments:** prose, saying why, British spelling. No line-by-line narration.

## Styles

- `src/styles.css` — the main sheet, ~7,300 lines. Grep it; never read it whole.
- `src/styles/review.css` (`rv-`), `workbench.css` (`wb-`, shared by Ask and
  Make), `ask.css` (`ask2-`), `make.css` (`mk2-`) — imported from `src/main.ts`.
- Use existing CSS variables only (`--accent`, `--muted`, `--gold`, `--mono`,
  surface and border variables) so every theme keeps working.
- Dead rules remain in `styles.css` from before the redesign (`.ask-*`,
  `.make-*`). Safe to delete once Grep shows no use in `ui/src`.

## Backend pipeline

Respect each stage's invariant:

- `chat/` — user conversation, unsteered unless the person switches on recall or
  attached notes (see `tests/chat_purity.rs` and invariant 1 in the vault)
- `session/` — boundary detection and archiving (nothing is lost)
- `extract/` — transcript -> proposed ideas -> verified (no unverified quote)
- `reconcile/` — new idea or change to an existing one (under-merge, never over-merge)
- `embed/` — local vectors for shortlisting and layout (never leaves the machine)
- `store/` — SQLite, plus markdown the user owns (no lock-in)
- `hierarchy/` — main ideas: curated syntheses with no quote, only sparks (the ideas
  that point at them), linked into a reverse tree (`idea_links`). Never reconciled,
  merged or archived by a re-read; the model proposes, the person accepts.
- `notes/` — the notebook, now the app's home screen: pages the user writes. The
  model's words are marked `<span class="ai">` and only ever inserted, never
  written over the user's. A conversation becomes a note once (`sync_session_notes`)
  and is never rewritten from the transcript afterwards.

Command names, arguments and return shapes are a contract with `ui/src/shared/`
— change both sides together. Hot read queries in `store/mod.rs` use
`prepare_cached`; keep that when editing them.

## Build & test

Needs: Rust with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli`
0.2.130, Node.

- Dev: `npm run tauri dev` (Windows: `start.bat`). Runs `build:ui:dev` first (dev
  profile, quick). `build:ui` is the release build, used by `npm run build` only.
- UI only, in a browser: `npm run dev`, open `http://localhost:1420`.
  `src/dev-mock.ts` answers backend commands there; add a command to it when a
  screen needs one. This is the quick way to look at a UI change.
- UI check: `cargo check --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown`
- UI tests: `cargo test --manifest-path ui/Cargo.toml`
- Full frontend build: `npm run build`
- Backend tests: `cargo test --manifest-path src-tauri/Cargo.toml`
- Live-model tests ignored by default; run with `IDEA_GRAPH_MODEL=<model>`.

Things that look like failures and are not:

- **"Waiting for your frontend dev server to start on http://localhost:1420/"**
  repeating: `build:ui:dev` is still compiling `ui/`; Vite starts after it. First
  build in a fresh `ui/target` takes a few minutes, later ones seconds.
- **First build after a profile change is slow.** Dev builds optimise all
  dependencies (`[profile.dev.package."*"] opt-level = 3`); release uses fat LTO.
- **Port 1420 is fixed** (`strictPort`). A second dev app, or a browser preview
  left running, makes the next start fail with "Port 1420 is already in use".
- **"Access is denied … aigraph.exe"** from `cargo test`: the dev app is running
  and holds the binary. Close it, or use another `CARGO_TARGET_DIR`.

## Repository habits

- Work happens in git worktrees under `.claude/worktrees/`. Several may be live
  at once; do not edit another session's worktree, and check `git worktree list`
  before assuming a branch is free.
- `src/wasm/` and `ui/target/` are build output, git-ignored.
- `core.fileMode` is `false` here: on Windows the shell scripts otherwise show
  phantom mode changes that block branch switches.
- Never commit databases or transcripts (`*.db`, `transcripts/` are ignored for
  a reason: they are the user's private conversations).
- On Windows, the app's data under `%APPDATA%\app.aigraph` must be touched from
  a real terminal, not from an agent's sandboxed shell (the view is virtualised).

## Finishing a task: commit, merge, push, clean up

This is a standing instruction from the owner, so it is your authorisation: when a
task changes files, you finish it yourself — commit, merge into `main`, push,
remove your worktree. The owner works only through agents and does not follow git
details; never hand this back to them. It covers `main` on `origin` and nothing
else: no other branch, remote, tag, release or pull request unless the owner asks.
A session that only read or explained something makes no commit.

1. **Check it.** Run the checks for what you touched ("Build & test" above). Never
   merge or push a change that fails them. If you could not run something, say what
   in your report.
2. **One commit per task.** No WIP or fixup commits: amend before pushing. Stage
   files by name; never `git add -A` or `git add .`. Read `git status` and
   `git diff --cached --stat` first, and only your own files may be staged.
   Message: an imperative summary under 72 characters, a blank line, then prose on
   what changed and why. Keep any attribution trailer the tool asks for.
3. **Merge into `main`, fast-forward only,** from the main checkout (the folder
   that holds `.git/`). Confirm `git branch --show-current` there prints `main`,
   then `git merge --ff-only <branch>`. If `main` has moved, rebase the branch onto
   it in your worktree, re-run the checks, and try again. Never a merge commit,
   never force-push, never rewrite pushed history, never `--no-verify`.
4. **Push:** `git push origin main`.
5. **Clean up:** `git worktree remove <path>`, `git branch -d <branch>`,
   `git worktree prune`. If git still reports a path as too long, empty it with
   `robocopy <empty dir> <path> /MIR` first, only ever on a path inside
   `.claude/worktrees/`, then remove it.

**Stop and report instead of going on** when: the checks fail and you cannot fix
them; the fast-forward is refused because the main checkout holds the owner's
uncommitted edits to a file you changed (or is not on `main`); or the push is
rejected. Say what happened and what was left where.

**Never into a commit:** databases and transcripts, `.env` files and keys, anything
under `.opencode/`, `.vite/`, `node_modules/` or a build output folder, any single
file over 5 MB. `.githooks/pre-commit` refuses these; if it fires, unstage the file
(`git restore --staged <path>`) and do not bypass it. `.githooks/pre-push` runs the
interface check and tests, or the backend tests, for whatever the push touches, and
stops the push if they fail (a docs-only push runs nothing). The hooks and
`core.longpaths` are per clone, not in the repository: the agent that sets up a fresh
clone runs `git config core.hooksPath .githooks` and `git config core.longpaths true`
once.
`.gitattributes` keeps the repository on LF line endings; do not convert files
wholesale.

**The main checkout is not yours.** It often holds the owner's own uncommitted
edits and untracked helper scripts (at the time of writing `TODO.md`,
`src-tauri/Cargo.toml`, `start-dev.bat`). Never commit, reset, stash or clean them.

Setup, install, GPU/LM-Studio guidance: `README.md`.
