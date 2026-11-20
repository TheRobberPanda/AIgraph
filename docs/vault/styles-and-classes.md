---
title: Styles and class names
tags: [aigraph, ui, css]
---

# Styles and class names

The stylesheets are plain CSS in `src/`, imported by `src/main.ts`. The Rust markup in `ui/` uses the
same class names. **Class names are the contract** between `ui/` and the stylesheets. Renaming a class in
Rust breaks the look silently ([[invariants]] #17).

## Files

| File | Scope | Notes |
|---|---|---|
| `src/styles.css` | The main sheet, about 7,300 lines | Grep it; never read it whole. Most of the app lives here |
| `src/styles/review.css` | Review, `rv-` prefix | |
| `src/styles/workbench.css` | Shared layout for Ask and Make, `wb-` prefix | |
| `src/styles/ask.css` | Ask, `ask2-` prefix | |
| `src/styles/make.css` | Make, `mk2-` prefix | |
| `src/styles/notes.css` | The notebook (home screen) | Imported by `src/main.ts`; not listed in `AGENTS.md` ([[drift-log]]) |

Dead rules from before the redesign remain in `styles.css` (`.ask-*`, `.make-*`). They are safe to delete
once a Grep over `ui/src` shows no use.

## Rules

- **Copy class names from the existing markup.** A port copies the JSX structure and `className` values
  verbatim (`PORTING.md` rule 1). For new surfaces, reuse the names of the nearest existing surface.
- **Use existing CSS variables only** so every theme keeps working: `--accent`, `--muted`, `--gold`,
  `--mono`, and the surface and border variables. Grep `:root` in `styles.css` for the full set. Do not
  introduce hard-coded colours.
- Theme is a setting (`Theme`, default `Auto` in `settings.rs`); accent colour is the `accent` setting.
  Check a change in both light and dark.
- The page gets an `away` class on `<html>` while the window is in the background (`src/main.ts`).
  Decorative animation rules should respect it.
- Where a rule lives: put it beside the surface it styles. Surface-specific CSS goes in its own file if
  it is a redesigned surface (`review.css`, `ask.css`, `make.css`, `notes.css`), otherwise in `styles.css`.

## Checking a style change

1. `npm run dev`, then open `http://localhost:1420` and look at the surface with the mock backend
   ([[ui-architecture]]).
2. Check the narrow window and the classic layout.
3. In a Tauri build, check that the class names you changed still match in Rust (`Grep` the name in `ui/src`).

## Read next

[[ui-architecture]] · [[change-recipes]] · [[build-test-release]]
