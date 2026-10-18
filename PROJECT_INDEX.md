# AIGraph — Project Index

Map of where things live. **Read only the section you need** (use offset/limit on
this file, or Grep for the topic). Frontend is React/TS in `src/`; backend is Rust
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
- `store/`       — SQLite + markdown the user owns. `schema.rs`.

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
- `secrets.rs`   — API keys in the system keychain.
- `settings.rs`  — persisted app/model settings.
- `stt/`         — speech-to-text. `parakeet.rs` (NVIDIA Parakeet TDT 0.6B, local),
                   `capture.rs`, `model.rs`. `capture_android.rs` for mobile.
- `tts.rs`       — text-to-speech.
- `writer/`      — typesetting/Markdown rendering. `typeset.rs`.
- `commands.rs`  — Tauri IPC command handlers.

## Backend tests (`src-tauri/tests/`)

- `chat_purity.rs`   — enforces the chat  unsteered invariant.
- `reconcile_fixtures.rs` — live pair-judge cases.
- `examples/engine_probe.rs` — end-to-end grading, `--engine <pairs.tsv>`.
- `real_session.rs`, `speech.rs` — unit/round-trip tests.
- `lmstudio_live.rs`, `openrouter_live.rs` — live-model tests, ignored by default
  (run with `IDEA_GRAPH_MODEL=... cargo test -- --ignored`).

## Frontend (`src/`)

- `App.tsx`        — root; wires tabs/views together.
- `main.tsx`       — React entry.
- `styles.css`     — global styling.
- `lib/`           — pure/UI helpers and the frontend half of each feature:
  `chat.ts`, `sessions.ts`, `talks.ts`, `ideas.ts`, `categories.ts` (conversation
  categories; mirrors hidden defaults + added ones, opens the manager), `labels.ts` (tag/category colours),
  `graph.ts`, `similarity.ts` (dedupe/layout), `folders.ts`, `trash.ts`,
  `recent.ts`, `remembered.ts`, `recall.ts` (recall past ideas), `forks.ts`,
  `minimap.ts` (fork layout),
  `repeats.ts`, `imports.ts`, `import.ts`, `making.ts`, `book.ts`, `document.ts`,
  `outputs.ts`, `compose.ts`, `credits.ts`→(`intake.ts`?), `intake.ts`,
  `definitions.ts`, `views.ts`, `settings.ts`, `format.ts`, `i18n.ts`,
  `voice.ts`, `dictation.ts`, `undo.ts`, `noWheel.ts`, `escape.ts`,
  `waiting.ts`, `helper.ts`, `ideaTitles.ts`, `notice.ts`, `liveRead.ts`,
  `ask.ts`.
- `components/`    — one file per UI surface, named by feature:
  `Graph.tsx` (the map), `Ideas.tsx` (ideas list), `Make.tsx` (document build),
  `BookWriter.tsx`, `Settings.tsx`, `Models.tsx`, `Engine.tsx`, `Boundary.tsx`
  (session boundary), `ConversationsRail.tsx`, `Source.tsx`, `Chat`→(`Talks`?)
  `SessionMenu.tsx`, `ForkMap.tsx`, `ForkMinimap.tsx` (the drawn forks),
  `Fork`→(`Deep.tsx`?/`Resolve.tsx`),
  `Resolve.tsx`, `Deep.tsx` (arguing back/notes), `Call.tsx`, `Mic.tsx`
  (dictation), `SpeakInto.tsx`, `Helper.tsx`, `PromptHelper.tsx`, `Ask.tsx`
  (MCP agent asks), `Agents.tsx`, `Definitions.tsx`, `RoutePicker.tsx`,
  `Queue.tsx`, `Vitals.tsx`, `Runtime.tsx`, `WireLog.tsx`, `Credits.tsx`,
  `FirstRun.tsx`, `ClassicTour.tsx`, `Hint.tsx`, `Tooltip.tsx`, `Confirm.tsx`,
  `CrashNotice.tsx` (unexpected-close notice),
  `ContextMenu.tsx`, `FolderPicker.tsx`, `FolderMark.tsx`, `MoveTo.tsx`,
  `Archive.tsx`, `BinSection.tsx`, `Trash.tsx`, `ImportChat.tsx`,
  `ImportBatches.tsx`, `ImportNote.tsx`, `DropImport.tsx`, `WindowedList.tsx`
  (virtual list), `Markdown.tsx` (render), `Sheet.tsx`, `Outputs.tsx`,
  `FilePanel.tsx`, `Select.tsx`, `Icons.tsx`, `QuickTune.tsx`,
  `PresetPreview.tsx`, `Notice.tsx`, `NoIdeas.tsx`, `RecallHighlight.tsx`,
  `Addenda.tsx`, `CategoryPicker.tsx` (rail popover: pick only; New/Edit jump
  to Settings → Categories), `CategoryManager.tsx` (that table: add, rename,
  kind/hint, delete; defaults hide via `hidden_categories`, Reset brings them
  back), `ArmedButton.tsx`, `Boundary.tsx`.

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

- Stack: React 18 + TS + Vite on the front; Rust + SQLite on the back.
- Backend is split by feature into small modules under `src-tauri/src/`.
- Model chat and model-that-reads-back are chosen separately (see README).
- Reasoning models are avoided for the read-back step.
- Everything local by default; only a chosen cloud provider ever sends data out.
- Follow existing module nesting and the pipeline invariants above when adding
  code. Prefer `Grep` to find a symbol before opening a whole file.