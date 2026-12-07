# AIgraph

Desktop app for thinking out loud with a language model. You talk; when a
conversation ends it is archived, and becomes a note if you ask. Notes are the home screen:
pages you write, with the model's words marked. When you ask, a model reads your
notes and pulls out the ideas; each idea becomes a node on a map linked to the exact
words it came from.

Stack: Tauri v2 · Rust everywhere. `src-tauri/` is the backend (Rust, SQLite).
`ui/` is the whole interface (Rust, Leptos 0.8 `csr`, compiled to WASM). `src/` is
only the page the WASM loads into: `main.ts`, the stylesheets, `dev-mock.ts`. Vite
stays because it bundles the WASM, CSS and fonts for the webview. There is no React,
no TypeScript UI code and no JS UI library.

Current version: 0.9.3. `CHANGELOG.md` is the user-facing history.

## Must do, every session

- **Read the vault before changing the app.** `docs/vault/00-start-here.md` routes your
  task to the note for it. Read `docs/vault/invariants.md` before touching any pipeline
  stage. When a change alters a contract (command name or shape, event, table or
  column, CSS class, module boundary), update the note that owns it in the same change.
- `docs/vault/drift-log.md` lists notes already known to be wrong. If you find another,
  list it there.
- If this file or a vault note disagrees with the code, the code is right. Fix the
  wrong text in the same change.

## Work fast (paid model — don't over-think)

1. Find code with `Grep`/`Glob`; never read files blind. `PROJECT_INDEX.md` is the
   project map: read only the section you need, then open just the function it points
   to. The vault's `backend-code-map.md` and `ui-code-map.md` give file locations.
2. Make the simplest change that works. Don't refactor beyond the task.
3. **Many changes: make them all first, then test.** Do not review or test after every
   change. Make all of the changes at once, layer by layer. Then test each one in a single
   pass, first to last. Then fix what the pass found. Repeat the pass and the fixes until
   everything is done.

## What the app does

Names below are the ones the interface uses.

- **Notes is the home screen.** Pages you write. The model's words are marked
  (`<span class="ai">`) and are only ever inserted, never written over yours. A
  conversation becomes a note only when asked (**Make note**), once, and is not rewritten
  from its transcript afterwards. Notes can be pinned and carry one preset tag.
- **Editor menu** (in a note's toolbar): punctuation and grammar, simplify wording, remove
  repetition, editor notes. A rewrite goes in waves, one task at a time from punctuation to editor notes, and sends one request per paragraph, one after another.
  The AI's words show in yellow until you accept them. Your original paragraph is kept,
  and **History** restores any stage of it.
- **Chat** has a mode pill: Chat (the conversation), Ask (the conversation with the open
  note sent along) or Edit (changes the open note). The chat can be grounded in other
  notes. Past conversations are in the searchable **Conversations** menu in its head.
- **Map** is made from notes ("Map ideas"), through a hidden source session per note.
  Each note shows how mapped out it is. **Main ideas** are curated hubs with no quote of
  their own. The pipeline never merges, re-reads or archives them.
- **Reconcile** decides whether an idea is new, a repeat, a refinement or a
  contradiction. Two judges must agree before the map changes. The **Review** pane
  triages these with the keyboard, with undo after a merge.
- **Outputs** is the shelf of things made from notes: books, and the book writer (beta).
- **Bubik** is the in-app helper (`components/helper.rs`). It suggests actions as cards,
  does nothing until one is pressed, and can undo what it did.
- **Import** by dropping files on the window: notes, folders, Obsidian vaults, ChatGPT
  and Claude exports, Takeout zips, Claude Code logs. **Export**: PDF, Word, slides,
  book, Obsidian vault.
- **MCP server:** `aigraph --mcp` lets an outside agent read and add to your notes over
  stdin/stdout, with no window and no model. What an agent adds waits for you to read,
  like an import.
- **Models** run locally by default: an embedded `llama-server` on `127.0.0.1:8127`,
  LM Studio, Ollama, or an OpenAI-compatible endpoint. Data goes to a cloud provider only
  when one is chosen. API keys live in the OS keychain, never in `settings.json`.
- **Speech:** a dictate button in the chat box. The speech libraries are built into the
  release.

## Architecture

Four processes: the Tauri app (`lib.rs` setup, `AppState` in `commands.rs`, SQLite,
background loops); the webview (`index.html` → `src/main.ts` → WASM → `mountApp`); the
embedded `llama-server` child; and the MCP server (the same binary with `--mcp`, sharing
the SQLite file in WAL mode). Background loops: an idle check every 60 s archives a quiet
conversation; every 2 s the app checks whether an MCP agent has asked to be the model;
on start, a crash is recovered before the window appears.

Backend pipeline. Respect each stage's invariant:

- `chat/` — the conversation is unsteered (invariant 1; the exceptions are recall and
  attached notes). `src-tauri/tests/chat_purity.rs` checks it.
- `session/` — boundaries, idle archiving and the journal. Nothing is lost.
- `extract/` — transcript → proposed ideas → verified. A quote is kept only if it is found
  verbatim in the transcript. Positions are computed in Rust, never taken from model output.
- `reconcile/` — new, repeat, refinement or contradiction. Under-merge, never over-merge.
- `embed/` — local vectors and the NLI judge, for shortlisting and layout. Never leaves
  the machine.
- `hierarchy/` — main ideas: the model proposes, the person accepts. A re-read never
  changes them.
- `notes/` — the notebook. `store/` — SQLite, plus markdown the person owns. Hot read
  queries in `store/mod.rs` use `prepare_cached`; keep that when editing them.
- Support: `llm/` (providers, the embedded server, `quiet_command`), `export/`, `book/`,
  `writer/`, `stt/`, `tts.rs`, `intake.rs`, `mcp.rs`, `secrets.rs`, `settings.rs`,
  `journal.rs`, and `commands.rs`, which holds every Tauri command body.

Boundaries:

- The UI calls the backend only through Tauri commands (`ui/src/tauri.rs`) and listens
  only to named events. It never touches the store. The contract is in the vault's
  `tauri-contract.md`. Command names, arguments and return shapes change on both sides in
  one change.
- Every stage that calls a model gets its own provider object. Chat and extraction never
  share a context (`llm/mod.rs`).
- Generated text (Outputs, Bubik, note AI) is read back to the person and never joins the
  map.

Data on disk, under `%APPDATA%\app.aigraph`: `aigraph.db` (the map and everything
derived from it), `settings.json`, `transcripts/` and `conversations/` (readable copies),
`journal/` (the live conversation), `notes/<id>.md` (a markdown mirror, AI spans as
`<ai>…</ai>`), `models/`, `llm/` and `embeddings/`. The full list is in the vault's
`settings-secrets-data.md`.

Naming history: the app was Idea Graph. `lib.rs` `carry_over_old_data` copies the old
database and settings once, from `dev.ideagraph.app`. The Tauri identifier is now
`app.aigraph`. The keychain service is still `dev.ideagraph.app` (`secrets.rs`). **Do not
rename it**, or every saved key disappears.

## Working in `ui/`

- **Data goes through `ui/src/shared/`.** Components never call a backend command
  directly and never re-implement logic that `shared` already has. If a command wrapper
  is missing, add it in `shared`.
- **Backend calls:** `ui/src/tauri.rs` — `invoke`, `call`, `listen`, `listen_scoped`
  (which unsubscribes when its component goes away).
- **Browser glue:** `ui/src/local.rs` — `on_cleanup` and `cb` for closures that hold
  browser values (they are not `Send`; the webview is one thread), `listen_dom` and
  `listen_capture` for DOM listeners that remove themselves, `store` / `stored` for local
  storage, `sleep`, `frame`, `Bus`.
- **Anything that outlives its component is a bug:** window listeners, timers,
  animation-frame loops, signals read after disposal. Use the helpers above; inside async
  blocks use `try_set` / `try_get`.
- **Layout:** `ui/src/app/` holds the shell, topbar, places, chat, voice and overlays. Each
  surface is a module in `ui/src/components/`. The Editor menu's parts are in
  `components/notes/`. The map is `components/graph.rs`, a hand-rolled simulation.
- **Reusable pieces:** `components/kit.rs` (Sheet, Confirm, Select, Tooltip, Notice…),
  `lists.rs` (ContextMenu, WindowedList, FolderMark…), `markdown.rs`, `definitions.rs`
  (Addenda, NoIdeas).
- **Generated, do not hand-edit:** `ui/src/icons.rs`, `ui/src/shared/i18n_table.rs`. No
  generator is checked in; if you change them, say so.
- **Escape** is handled by layers in `shared::escape`. A panel inside `Sheet` must not
  add its own Escape handler.
- **Porting rules:** `ui/PORTING.md` rules 1–12 still apply to new UI work (text through
  `shared::i18n::t`, dates and money through `ui/src/format.rs`, `data-tip` tooltips,
  `shared::notice`). Comments are prose that says why, in British spelling.
- **No new crates** without a reason in the module doc comment. `wasm-bindgen` is pinned
  to `=0.2.130` in `ui/Cargo.toml` and must equal the installed `wasm-bindgen` CLI;
  bump both together.

## Styles

- `src/styles.css` is the main sheet, ~7,200 lines. Grep it; never read it whole.
- Per-surface sheets live in `src/styles/` and are imported from `src/main.ts`
  (review, workbench, make, notes, conv-rail, chat-modes, hierarchy, resume). The vault's
  `styles-and-classes.md` lists them. Check `main.ts` before adding one.
- Class names are the contract between `ui/` and the stylesheets. Renaming one in Rust
  breaks the look silently, so change both sides in one edit.
- Use existing CSS variables only (`--accent`, `--muted`, `--gold`, `--mono`, surface and
  border variables) so every theme keeps working.
- Pre-redesign rules remain in `styles.css`: `.ask-*` is dead, since the old Ask pane is gone, and
  some `.make-*` rules are too. Grep `ui/src` before deleting any. `outputs.rs` still uses
  `.make-export*`.

## Windows and processes

- **Start every external program through `llm::quiet_command`.** It sets
  `CREATE_NO_WINDOW`. Without it, Windows gives a console program started by this
  window app its own console, which flashes and takes focus. That was the "CMD window
  lag" bug, fixed in `7bfb3e9`. `llm/embedded.rs` still calls `Command::new("cmake")`
  directly (around lines 463 and 488). Route those through `quiet_command` if that path
  runs on Windows.
- Model detection probes LM Studio and Ollama on a timer (`llm/detect.rs`). Keep that
  cheap and don't add probes that start processes.
- Port 1420 is fixed (`strictPort`). The embedded server uses 127.0.0.1:8127.
- The app's data under `%APPDATA%\app.aigraph` must be touched from a real terminal, not
  from an agent's sandboxed shell: that view is virtualised.

## Build & test

Needs: Rust with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` 0.2.130, Node 20.

- **Dev app:** `npm run tauri dev`, or `start.bat` on Windows (it installs `node_modules`
  if missing). `beforeDevCommand` runs `npm run dev`: `build:ui:dev` (dev profile, quick),
  then Vite.
- **Interface only, in a browser:** `npm run dev`, then open `http://localhost:1420`.
  `src/dev-mock.ts` answers backend commands there. Add a command to it when a screen
  needs one. This is the quick way to look at a UI change.
- **Release build:** `npm run build` (`build:ui` release, `tsc --noEmit`, `vite build`).
  `tauri build` runs it first.
- **Checks for what you touched:**
  - `ui/`: `cargo check --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown` and
    `cargo test --manifest-path ui/Cargo.toml`.
  - `src-tauri/`: `cargo test` run from inside `src-tauri/`, not with `--manifest-path`,
    because cargo reads `.cargo/config.toml` (the speech libraries' rpath) from the working
    directory. CI also runs `cargo fmt -- --check`, `cargo clippy --no-default-features
    -- -D warnings` and `cargo test --no-default-features`. Run the formatter and clippy
    before you push backend changes.
  - Docs only: nothing.
- **Live-model tests** are `#[ignore]`d (`src-tauri/tests/`). Run them with
  `IDEA_GRAPH_MODEL=<model>`.
- **CI is manual.** `check.yml` and `release.yml` run only by `workflow_dispatch`. The
  pre-push hook is the per-push gate.

### Things that look like failures and are not

- **"Waiting for your frontend dev server to start on http://localhost:1420/"** repeats:
  `build:ui:dev` is still compiling `ui/`, and Vite starts after it. A fresh `ui/target`
  takes a few minutes; later builds take seconds.
- **The first build after a profile change is slow.** The backend's dev profile optimises
  all dependencies (`[profile.dev.package."*"]` in `src-tauri/Cargo.toml`). Release uses
  fat LTO.
- **Port 1420 is already in use:** a second dev app, or a browser preview left running.
- **"Access is denied … aigraph.exe"** from `cargo test`: the dev app is running and holds
  the binary. Close it, or use another `CARGO_TARGET_DIR`.

## Releases

- Update `CHANGELOG.md` for user-visible changes. Bump the version in `package.json`,
  `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json` and `ui/Cargo.toml` (the number the
  window's footer shows). All four must agree.
- Cut a release with `scripts/release.sh`, as `RELEASING.md` describes. It runs the
  checks, builds the deb and AppImage on this machine, tags, pushes, and opens a **draft**
  release. Then the `Release` workflow builds the Windows NSIS and MSI installers, plus the
  deb, AppImage and rpm, on GitHub's runners.
- Leave the draft unpublished until the owner says to publish. A published release cannot
  be taken back once people download it.
- Before the repository goes public, delete the remote `dev-data` branch. `RELEASING.md`
  explains why: it holds a real database and real transcripts.

## Repository habits

- Work happens in git worktrees under `.claude/worktrees/`. Several may be live at once.
  Do not edit another session's worktree, and check `git worktree list` before assuming a
  branch is free.
- `core.fileMode` is `false` in this clone. On Windows, shell scripts otherwise show
  phantom mode changes that block branch switches.
- `.gitattributes` keeps the repository on LF line endings. Do not convert files wholesale.
- Never commit databases, transcripts, keys or `.env` files. The hooks below refuse them.

## Finishing a task: commit, merge, push, clean up

This is the owner's standing instruction, and it is your authorisation: when a task changes
files, you finish it yourself. The owner works only through agents and does not follow git
details, so never hand this back to them. It covers `main` on `origin` and nothing else: no
other branch, remote, tag, release or pull request unless the owner asks. A session that only
read or explained something makes no commit.

1. **Check it.** Run the checks for what you touched ("Build & test"). Never merge or push a
   change that fails them. Say in your report anything you could not run.
2. **Commit, one per task.** No WIP or fixup commits: amend before pushing. Stage files by
   name; never `git add -A` or `git add .`. Read `git status` and `git diff --cached --stat`
   first, and only your own files may be staged. Message: an imperative summary under 72
   characters, a blank line, then prose on what changed and why. Keep the attribution
   trailer the tool asks for.
3. **Merge into `main`, fast-forward only,** from the main checkout (the folder that holds
   `.git/`). Confirm `git branch --show-current` prints `main`, then
   `git merge --ff-only <branch>`. If `main` has moved, rebase the branch in your worktree,
   re-run the checks and try again. Never a merge commit, a force-push, a rewritten pushed
   history, or `--no-verify`.
4. **Push:** `git push origin main`.
5. **Clean up:** `git worktree remove <path>`, `git branch -d <branch>`, `git worktree prune`.
   If git reports a path as too long, empty it first with `robocopy <empty dir> <path> /MIR`,
   only for a path inside `.claude/worktrees/`, then remove it.

**Stop and report instead of going on** when: the checks fail and you cannot fix them; the
fast-forward is refused because the main checkout holds the owner's uncommitted edits to a
file you changed (or is not on `main`); or the push is rejected. Say what happened and where
the work was left.

**Hooks.** `.githooks/pre-commit` refuses databases and transcripts, `.env` files and keys,
`.opencode/`, `.vite/`, `node_modules/`, build output, private worktree copies, and any file
over 5 MB. If it fires, unstage the file (`git restore --staged <path>`); do not bypass it.
`.githooks/pre-push` runs the interface or backend checks for whatever the push touches, and
stops the push on failure. Hooks and `core.longpaths` are per clone: a fresh clone needs
`git config core.hooksPath .githooks` and `git config core.longpaths true`, once.

**The main checkout is not yours.** It often holds the owner's own uncommitted edits and
untracked helper scripts. Check `git status` first. Never commit, reset, stash or clean them.

Setup, install, GPU and LM Studio guidance: `README.md`.
