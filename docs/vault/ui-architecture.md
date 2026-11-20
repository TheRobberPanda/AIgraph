---
title: UI architecture (ui/)
tags: [aigraph, ui, leptos]
---

# UI architecture — the interface in Rust

The whole interface is Rust compiled to WASM with Leptos 0.8 (`csr`), drawn inside the Tauri webview.
It was React and TypeScript until November 2026. It was ported, not redesigned, in one commit
(`0243cc7`), under the contract in `ui/PORTING.md`. Three surfaces were redesigned after the port
(`bc7fe0d`, `58b63db`): Review, the shared workbench for Ask and Make, and the conversation marks
(`ConvTag`). Notes became the home screen in `03fbdf1`.

## Layers

```
src/main.ts ──► wasm (ui/)  mountApp()                 ui/src/lib.rs
                  │
                  ├─ app.rs, app/*.rs                  shape of the window: layouts, panes, overlays
                  │     shell.rs  the state every pane shares
                  │
                  ├─ components/*.rs                   one module per surface (draws, reads shared)
                  │
                  ├─ shared/*.rs                       data: command wrappers, types, pure logic
                  │     │
                  │     └─ tauri.rs  invoke / call / listen (the only door to the backend)
                  │
                  └─ local.rs, format.rs, icons.rs     browser glue, dates/money, icons
```

Rules, from `AGENTS.md` and `PORTING.md`:

- Components draw. Data comes from `shared`. A component never calls `invoke` itself. If a wrapper is
  missing, add it to `shared` ([[change-recipes]] recipe 1).
- Logic with no drawing in it lives in `shared` and is tested there (`cargo test --manifest-path ui/Cargo.toml`).
- Anything that outlives its component is a bug ([[invariants]] #19).

## Mapping from React (for porting or reading history)

| React idiom | Leptos here |
|---|---|
| `useState` | `RwSignal::new(…)`; read `.get()`, write `.set()` |
| `useEffect` | `Effect::new(move |_| …)`; async work with `spawn_local` |
| `useMemo` | `Memo` |
| function props | `Callback<T>` |
| lists | `<For each key let:item>` |
| `{x && <Y/>}` | `<Show>` or `.then(|| view!{…})` |
| `d3-force` | hand-rolled simulation in `components/graph.rs`, same constants and tick order |

Each module's doc comment says `Was \`Foo.tsx\`.` The original is in git history:
`git show 58b63db:src/components/Review.tsx`. Pre-redesign originals are at `1f1db00`. Use that form
(`git show <commit>:src/…`) when a Rust module's behaviour is unclear.

## The shell (`app.rs`, `app/`)

- `app.rs` — the root. Three layouts (the bars each one wears and the places each puts on screen).
  `App` itself is only the shape; the state lives in `shell`.
- `app/shell.rs` — **what the window holds**. Three kinds of state, deliberately apart:
  - signals, for anything the screen draws;
  - `StoredValue`s, for what only a loop or timer reads (the reply as it arrives, which exchange is in
    flight, what was heard and not sent). Reading them must not redraw the window;
  - module state in `shared`, for anything that outlives a surface.
  The loops that keep the window in step with the backend also live here.
- `app/chat.rs` — the conversation pane, wherever it is shown (main area or a docked panel). Its state
  is in the shell, so moving it loses nothing. Every reactive closure clones the shell first.
- `app/overlays.rs` — everything that opens over the window: folder picker, queue, bins, call screen,
  sheets. One `{x && <Y/>}` per thing that can be open, gathered here.
- `app/places.rs` — the places the window can show (about ten). A place's icon and name are properties of
  the place, so the three bars cannot disagree about what it is called.
- `app/topbar.rs` — the top bar, classic's ribbon, the status bar.
- `app/read_button.rs` — Read, in the conversations rail head. Keeps its own copy of the progress, because
  that moves twice a second; held in shell state it redrew the whole window on every tick.
- `app/voice.rs` — call mode toggle and the read-aloud button.

## Components

Ported surfaces are listed in `ui/PORTING.md` and in [[ui-code-map]]. Reuse these, do not duplicate:

- `components/kit.rs` — `Sheet` (a file opens in one), `Confirm`, `ConfirmThrice`, `ArmedButton`
  (two-click), `Select`, `Hint`, `Mark`, `Section`, `Tooltip` (global, reads `data-tip`), `Notice`.
- `components/lists.rs` — `ContextMenu`, `MenuItem`, `WindowedList` (draws only rows you can see),
  `FolderMark`, `BinSection`, `Tick`.
- `components/markdown.rs` — `Markdown` (renders a model reply) and the recall hover card.
- `components/definitions.rs` — `ConvTag` (the conversation marks), `ImportNote`, `Addenda`, `NoIdeas`.
- `components/folders.rs` — folder picker and the folder-mismatch question.
- `components/deep.rs` — a conversation file and an idea file.
- `components/source.rs` — click-to-source: the conversation with the quote highlighted in place.

## Shared layer (`ui/src/shared/`)

Command wrappers, the types the backend sends, pure logic. Modules: `chat`, `ideas`, `settings`, `folders`,
`forks`, `categories`, `labels`, `graph`, `views`, `compose`, `imports`, `notice`, `helper`, `talks`,
`notes`, `recall`, `similarity`, `voice`, `i18n` (+ generated `i18n_table.rs`), `minimap`, `live_read`,
`document`, `escape`, `hooks`, `small`. Module list: `ui/src/shared/mod.rs`. Map of files:
[[ui-code-map]].

- `shared/escape.rs` — a stack of overlays that close on Escape, topmost first. `use_escape_layer`.
  A panel inside `Sheet` adds no Escape handler of its own.
- `shared/i18n.rs` — `t("key")` and `tv(key, vars)`. Languages: English, Polish and Spanish, in
  `i18n_table.rs` (`(key, English, Polish, Spanish)`). Missing translation falls back to English.
- `shared/notice.rs` — `notify`, `warn`: short warnings the app raises itself, including intake notices.
- `shared/hooks.rs` — what React hooks did: remembered flags, drafts, undo in a text box, sliders that
  ignore a passing scroll.
- `shared/small.rs` — thin wrappers and per-person conveniences in browser storage.

## Browser glue (`local.rs`, `tauri.rs`, `format.rs`)

- `local.rs` — `on_cleanup`, `cb` (non-`Send` closures; the webview is one thread), `listen_dom` and
  `listen_capture` (DOM listeners that remove themselves), `store` / `stored` / `unstore` (local storage),
  `sleep`, `within`, `frame` (animation frame), `now_ms`, `now_iso`, `fresh_id`, `Bus` (app-wide
  announcements).
- `tauri.rs` — `invoke`, `call`, `listen`, `listen_scoped`, `pick_paths`, `pick_save`, `open_path`. See
  [[tauri-contract]].
- `format.rs` — `long_date`, `short_date`, `time_only`, `date_time`, `when_ago`, `clock`, `grouped`,
  `dollars`, `pct`, `model_name`, `copy_text`. Dates and money are never formatted by hand.
- `icons.rs` — **generated** from an earlier icon set. Hand edits are deliberate; say so in the change.

## Errors and crashes

- `components/boundary.rs` — a panel-level boundary. One broken panel says what it was and offers a way
  back, so the composer and half-written text survive. Catches Leptos `Result` render errors; panics go to
  the shell.
- `console_error_panic_hook` is in the WASM build, so a panic names itself in the console.

## Performance habits

- Keep frequently-changing values out of the shell's signals. A signal that moves many times a second
  redraws everything that reads the shell.
- `WindowedList` for long lists; `Memo` for derived lists.
- `main.ts` toggles an `away` class on `<html>` when the window is in the background; CSS uses it to stop
  decorative loops ([[styles-and-classes]]).

## Dev without the desktop app

`npm run dev` serves the page at `http://localhost:1420`. `src/dev-mock.ts` answers the commands the ported
screens ask, with made-up data, so a screen can be looked at in a plain browser. Add a command to the mock
when a screen needs one. It is loaded only in dev and only outside Tauri.

## Read next

[[ui-code-map]] · [[styles-and-classes]] · [[tauri-contract]] · [[change-recipes]]
