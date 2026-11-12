# Porting a React surface to `ui/`

Read this before writing a port. It is the contract every ported surface keeps.

## What is already done

`ui/src/shared/` is the whole of `src/lib/` ported: command wrappers, types, and
logic with no drawing in it. **Never port data logic again** — call the existing
`shared` function. If a command wrapper is missing, the port is blocked: say so
rather than inventing one.

`ui/src/components/kit.rs` (Sheet, Confirm, ConfirmThrice, ArmedButton, Notice,
Hint, Mark, Section, Tooltip, Select, SelectOption), `lists.rs` (ContextMenu,
MenuItem, WindowedList, FolderMark, BinSection, Tick), `markdown.rs` (Markdown),
`folders.rs`, `queue.rs`, `deep.rs`, `definitions.rs`, `review.rs`, `bin.rs`,
`wire_log.rs` and `credits.rs` are ported. Reuse them; do not duplicate.

## The rules

1. **Same markup, same classes.** Copy the JSX structure and `className` values
   verbatim. The CSS in `src/styles.css` is not being rewritten; a port that
   renames a class is a broken port.
2. **One file per React file.** `Foo.tsx` → `ui/src/components/foo.rs`, module
   doc comment `//! … Was \`Foo.tsx\`.` Naming: `foo_bar.rs` for `FooBar.tsx`.
3. **No new dependencies.** Leptos 0.8 (csr), web-sys, js-sys, serde are there.
   Anything else needs a reason in the module doc comment.
4. **Props become `#[component]` arguments.** Functions passed as props become
   `Callback<T>`; option-like props stay `Option<T>`; shared state becomes a
   `Signal`/`RwSignal`/`MaybeProp`.
5. **`useState`** → `RwSignal::new(…)`; **`useEffect`** → `Effect::new(move |_| …)`
   or `leptos::task::spawn_local` for async work; **`useMemo`** → `Memo`.
   Local signals are read with `.get()`, written with `.set()`; inside async
   blocks use `try_set` when the component may have unmounted.
6. **Lists** → `<For each=… key=… let:item>`. Conditional rendering → `<Show>`
   or `.then(|| view! { … })`.
7. **Events**: `on:click`, `on:input`, `on:keydown`. Read `event_target_value(&ev)`
   for inputs. Escape layers use `shared::escape::use_escape_layer`.
8. **Text** goes through `shared::i18n::t("key")` exactly where the JSX used
   `t("key")`. Keys already exist in `shared/i18n_table.rs` — if a key is
   missing, use the English literal the table would give, not a new key.
9. **Dates/numbers** use `ui/src/format.rs` (`long_date`, `money`, …) — never
   format by hand.
10. **Notices** use `shared::notice::{notify, warn}`.
11. **Comments**: prose, in the voice of the surrounding code — say why a thing
    is the way it is, at the point it is not obvious. No line-by-line narration.
    British spelling (`colour`, `behaviour`, `organise`).
12. **`data-tip`** stays an attribute; the global `<Tooltip />` in the shell
    reads it.

## Verifying

```sh
cargo check --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown
```

Must pass with no errors and no warnings from your file. `cargo test
--manifest-path ui/Cargo.toml` covers the shared layer; a pure view port usually
adds no tests, but extract any non-trivial helper and test it.

## What not to touch

- `src/` (the React app) — it stays until the last surface is across.
- `ui/src/components/mod.rs` and `ui/src/app.rs` — wiring is done separately.
- `ui/src/shared/**`, `ui/src/kit.rs`, `ui/Cargo.toml`.
