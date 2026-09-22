# Business Model

How AIgraph makes money. The direction is decided; the points below are the
what and why, in build order. Sync and the plugin studio are paid; the core
stays free. See `TODO.md` for feature-level work.

## The model in one line

Free local core. Paid sync + a paid "make and share plugins with the LM"
studio. PolyForm keeps the source readable but unprofitable to copy.

## License

- **PolyForm Noncommercial 1.0.0.** The code stays source-available: people
  can read it, learn from it, and share noncommercial forks — good optics,
  community trust, no lock-in. But nobody can legally resell it or run a
  competing subscription off it.
- The one feature that justifies the price — the LM plugin generator — lives
  behind a paid account, so even with readable source a fork cannot rebuild
  what we sell.

## What is free

- Everything that runs locally today: the whole think-out-loud loop
  (`chat/` → `extract/` → `reconcile/`), the graph, recall, forks,
  tags/folders/trash, exports, STT/TTS.
- Local models and the user's own Anthropic/OpenRouter keys.

## What is paid

1. **Sync** — notes/maps/ideas synced across devices through our servers.
2. **Plugin Studio (Pro)** — make plugins *inside the app* using the LM, and
   a **plugin store** to share them.

Sync and the store are services that need our servers, so they cannot be
rebuilt from readable source. The plugin generator needs model access we
route. That is the moat.

## Why the moat holds

- **Plugins cannot defeat the purpose.** A plugin is code that runs inside the
  app; it can't install the very feature that writes plugins.
- **Forking the source cannot either.** The generator and store are gated
  behind a paid account and our servers.
- Someone could hand-roll sync via the plugin API. That is fine — sync is a
  convenience, not the moat.

## Build order

1. **Plugin sandbox design** — before any generator code. Non-negotiable:
   - Plugins are sandboxed (restricted JS in the WebView), no naked system
     access. Every capability needs explicit user approval.
   - Apply the same "verify before you give power" discipline as
     `extract/verify.rs`.
2. **Account server + billing** — a single backend that serves both sync and
   the store. Stripe/Paddle; API token per user; `cloud/` module in
   `src-tauri/src/`.
3. **Sync** — the simplest paid feature; encrypt + push/pull via a new
   `cloud/sync.rs` against the `store/` layer.
4. **Plugin runtime + sandbox.**
5. **LM plugin generator + store.**

## Positioning notes

- **Two plugin kinds, build UI/automation plugins first:** UI/automation
  plugins (menus, layout, shortcuts — safe) vs. model-pipeline plugins
  (custom extract/compose steps — the differentiator).
- **Trademark the name before going public.** Keep the brand out of any
  license; a fork can copy code but not the name.
- **Sell to individuals, not corporates.** Monetize with convenience (sync,
  plugin studio), not licenses.