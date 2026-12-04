# AIGraph — Project Index

Map of where things live. For deep reference (invariants, command and event contracts, change recipes, one
note per subsystem) see the Obsidian-compatible vault in `docs/vault/00-start-here.md`.

**Read only the section you need** (use offset/limit on
this file, or Grep for the topic). Frontend is Rust (Leptos → WASM) in `ui/`; backend is Rust
in `src-tauri/src/`; the split matches the pipeline below.

## Backend pipeline layers (`src-tauri/src/lib.rs`)

Modules are the pipeline stages; each holds an invariant. Order matters.

- `chat/`        — the user conversation stream. Invariant: provably unsteered,
                   no injected ideas (enforced by `tests/chat_purity.rs`).
                   `chat/style.rs` = tones. `chat/mod.rs` = orchestration.
- `session/`     — conversation boundary detection + archiving; nothing lost.
                   `transcript.rs`, `import.rs`.
- `extract/`     — transcript -> proposed ideas -> verified. Quote must be
                   verbatim or dropped. `verify.rs`, `clash.rs`, `prompt.rs`,
                   `paragraphs.rs`, `replies.rs`, `closing.rs`, `answer.rs`,
                   `style.rs`, `deepen.rs`.
- `reconcile/`   — two-judge engine: `recall.rs` shortlists candidates (cosine +
                   topic-free keyword + recent); judge 1 is the language model,
                   one pair at a time (`prompt.rs`); judge 2 a local NLI model
                   (`embed/nli.rs`). `policy.rs` turns votes into auto / human
                   review / nothing. Under-merge, never over-merge. Merges are
                   undoable (`store` `idea_merges`); uncertain pairs go to the
                   review queue.
- `embed/`       — multilingual-e5-small (CPU, `query: ` prefix) + NLI mDeBERTa
                   fp16, both CPU-only. Local vectors for shortlisting and
                   layout; never leaves the machine.
- `store/`       — SQLite + markdown the user owns. `schema.rs`. `note_maps.rs` = a
                   note's hidden source session (what extraction reads).

## Other backend modules (`src-tauri/src/`)

- `book/`        — Build-a-document ("Make"): a document written from many
                   conversations.
- `compose/`     — writing assistant helpers. `helper.rs`.
- `document/` is frontend; see below.
- `export/`      — Markdown/PDF/Word/slides + Obsidian vault export.
                   `markdown.rs`, `pdf.rs`, `ooxml.rs`, `vault.rs`.
- `intake.rs`    — importing external content into ideas (Obsidian, docs).
- `journal.rs`   — session/event logging.
- `llm/`         — model access. `anthropic.rs`, `openai_compat.rs`,
                   `ollama.rs`, `claude_cli.rs`, `embedded.rs`, `wire.rs`,
                   `types.rs`, `meter.rs`, `detect.rs`, `pulse.rs`, `cancel.rs`.
- `mcp.rs`       — model context protocol integration.
- `hierarchy/`   — main ideas: curated syntheses with no quote, only sparks, linked in
                   a reverse tree (`idea_links`); AI grouping proposals and idea
                   ratings. Rows and guards in `store/hierarchy.rs`.
- `notes/`       — the notebook: pages of rich text, a sanitised HTML subset where
                   `<span class="ai">` marks the model's own words (yellow, until the
                   person merges them), every block carries a `data-pid` id, and an old
                   `<span class="chg-KIND" data-was="…">` is a phrase-level change awaiting
                   accept or revert (`edits.rs` = its prompt and checker; the chat's Edit
                   note still uses it). `polish.rs` = the Editor menu's one-paragraph
                   request and the checks on a rewrite. `versions.rs` = which paragraphs a
                   save changed while they held model text (the history's `edited` rows).
                   `title.rs` = the prompt and reply cleaning for naming an unnamed note
                   (`note_auto_title`). `mapping.rs` = what of a page is on
                   the map (the map is made from notes: paragraphs, hashes, "mapped out"
                   status; rows in `store/note_maps.rs`). `mod.rs` =
                   sanitiser, paragraph ids, plain/markdown renderers, prompts and reply cleaning
                   for `note_ai` / `note_suggest_prompts`. Rows (and a paragraph's
                   versions and comments), and the one-off
                   conversation -> note sync, are in `store/notes.rs`, which also
                   deletes empty notes at exit and start-up (`purge_empty_notes`). A markdown
                   mirror is written to `<app data>/notes/<id>.md` (AI spans as
                   `<ai>…</ai>`). The Tauri commands sit at the end of `commands.rs`.
- `secrets.rs`   — API keys in the system keychain.
- `settings.rs`  — persisted app/model settings.
- `stt/`         — speech-to-text. `parakeet.rs` (NVIDIA Parakeet TDT 0.6B, local),
                   `capture.rs`, `model.rs`. `capture_android.rs` for mobile.
- `downloads.rs` — the list of downloads in flight, with pause / resume / cancel. Every file the
                   app fetches goes through `stt::model::download`, which reports here.
- `tts.rs`       — text-to-speech.
- `writer/`      — typesetting/Markdown rendering. `typeset.rs`.
- `commands.rs`  — Tauri IPC command handlers.

## Backend tests (`src-tauri/tests/`)

- `chat_purity.rs`   — enforces the chat  unsteered invariant.
- `reconcile_fixtures.rs` — live pair-judge cases.
- `examples/engine_probe.rs` — end-to-end grading, `--engine <pairs.tsv>`.
- `real_session.rs`, `speech.rs` — unit/round-trip tests.
- `downloads.rs`    — pause, resume, cancel and partial resumption against a local `Range` server.
- `lmstudio_live.rs`, `openrouter_live.rs` — live-model tests, ignored by default
  (run with `IDEA_GRAPH_MODEL=... cargo test -- --ignored`).

## Frontend entry (`src/`)

What is left outside `ui/` — the page the WASM is loaded into:

- `main.ts`      — imports the styles, loads the WASM, calls `mountApp`.
- `styles.css`   — all styling. Class names are the contract with `ui/`.
- `dev-mock.ts`  — a stand-in backend, dev server only, when not inside Tauri.
- `wasm/`        — generated by `npm run build:ui` (release) or `build:ui:dev` (dev); git-ignored.

## Rust interface (`ui/`) — the frontend, in Rust

The frontend is Leptos (Rust → WASM) in the same Tauri webview. `npm run
build:ui` compiles `ui/` into `src/wasm/` (git-ignored); `build` runs it first,
`dev` runs the quick `build:ui:dev` instead. `ui/PORTING.md` is the porting contract.

- `ui/src/lib.rs`      — WASM exports: `mountApp` (the whole interface) and
  `mountCredits`.
- `ui/src/app.rs`      — the shell: layout, topbar/ribbon, chat pane, places,
  panels, overlays, status bar. Was `App.tsx`.
- `ui/src/tauri.rs`    — `invoke`, `listen`, `listen_scoped`, file dialogs,
  `open_path` (the system's file handler).
- `ui/src/local.rs`    — storage, timers, `Bus` (app-wide announcements),
  DOM listeners, `cb` / `on_cleanup` for non-`Send` closures.
- `ui/src/format.rs`   — dates, money, names (was `lib/format.ts`).
- `ui/src/icons.rs`    — GENERATED from `Icons.tsx`; `IconPause` and `IconDownloads` were added by hand.
- `ui/src/shared/`     — was `src/lib/`, all of it: `chat`, `ideas`, `settings`
  (+ `live_settings`), `folders`, `forks`, `categories`, `labels`, `graph`,
  `views` (+ review), `compose` (+ outputs, book, ask), `chat_mode` (Ask / Edit / Chat), `chat_context` (the open note as
  the chat's context; other conversations), `imports`, `notice`
  (+ intake), `helper` (Bubik; prompt text in `shared/prompts/*.txt`), `talks`,
  `notes` (types, command wrappers, list label/filter, AI paragraph html), `polish` (the Editor menu's logic: tasks, which paragraphs a run takes, paragraph ids), `history` (the History window's logic: versions by paragraph, Current, a restore's plan), `recall`, `similarity` (+ repeats), `voice`, `i18n` (+ generated
  `i18n_table.rs`), `minimap`, `live_read`, `document`, `escape`, `hooks`,
  `small` (sessions, trash, definitions, dictation, recents, making, waiting), `downloads`
  (the downloads list's commands and types, `is_cancelled`).
- `ui/src/components/` — one module per React file, all ported: `kit`
  (Sheet, Confirm, ConfirmThrice, ArmedButton, Select, Hint/Mark/Section,
  Tooltip, Notice), `lists`, `markdown`, `bin`, `deep` (conversation and idea
  files), `definitions`, `folders`, `queue`, `review`, `downloads` (the downloads list), `wire_log`, `credits`,
  `graph` (hand-rolled force simulation — no d3), `fork_map` / `fork_minimap`,
  `notes_list` (the Notes list place: the old conversations rail, merged with the notes; the conversations had about a note are child rows under it), `ideas`, `notes` (the Notes editor place, the home screen: a
  contenteditable page, selection menu, Continue button, Merge changes; submodules `notes/editor_menu.rs` = the Editor menu and its run,
  `notes/comments.rs` = the editor's notes beside the page, `notes/history.rs` = the History button and window), `mode_menu` (the composer's mode pill), `ask_card` (Ask mode's
  answer card), `other_convs` ("Other conversations" under the chat), `books` (the Outputs place: a shelf of books),
  `make` (its composer), `outputs` (one output's page), `book_writer`,
  `settings`, `models`, `engine`, `runtime`, `route_picker`, `helper`, `mic`,
  `call`, `speak_into`, `vitals`, `quick_tune`, `preset_preview`,
  `prompt_helper`, `file_panel`, `boundary`, `crash_notice`, `first_run`,
  `classic_tour`, `drop_import`, `import_chat` / `import_batches`,
  `session_menu`, `category_manager`, `category_picker`,
  `agents`, `source`, `addenda` / `no_ideas` (in `definitions.rs`),
  `folder_mismatch` (in `folders.rs`).
- The React frontend it was ported from is gone; "Was `Foo.tsx`" in a module's
  doc comment names the file it replaced, for reading the git history.
- Tests: `cargo test --manifest-path ui/Cargo.toml`.

## Docs & tooling

- `README.md`        — user-facing docs, install, GPU/LM Studio guidance.
- `CHANGELOG.md`     — release history. `TODO.md` — in-progress work / roadmap.
- `CONTRIBUTING.md`, `RELEASING.md` — contribution + release process.
- `docs/screenshots/` — README screenshots.
- `scripts/`         — `release.sh`, `migrate_claude_project.py`.
- `index.html`, `vite.config.ts`, `tsconfig.json` — frontend tooling.
- `mock.html`, `maptest.html`, `shots.html` — dev scratch pages.
- `.github/workflows/` — CI (`check.yml`) + release builders (`release.yml`).
- `.claude/launch.json` — dev launch config.

## Conventions & notes

- Stack: Leptos (Rust → WASM) + Vite on the front; Rust + SQLite on the back.
- Backend is split by feature into small modules under `src-tauri/src/`.
- Model chat and model-that-reads-back are chosen separately (see README).
- Reasoning models are avoided for the read-back step.
- Everything local by default; only a chosen cloud provider ever sends data out.
- Follow existing module nesting and the pipeline invariants above when adding
  code. Prefer `Grep` to find a symbol before opening a whole file.