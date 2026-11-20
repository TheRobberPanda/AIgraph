---
title: Export, import and intake
tags: [aigraph, backend, export, import]
---

# Export, import and intake

Two directions. **Export** turns what a model wrote into files: PDF, Word, slides, a book, an Obsidian
vault. **Import** brings conversations and documents in from elsewhere. Stage invariant for export:
**one direction only**. Generated text is read out to the person and never written back into the
record ([[invariants]] #12).

## Export

| Piece | Where |
|---|---|
| The model is asked for markdown whatever format was chosen; a narrow reader turns it into headings, paragraphs and bullets | `src-tauri/src/export/markdown.rs` |
| Format dispatch | `export/mod.rs` |
| A4 report or essay as PDF (`printpdf`) | `export/pdf.rs` |
| Word and slide decks, written by hand as OOXML zip parts | `export/ooxml.rs` |
| Whole-app Obsidian vault zip: one note per conversation and per idea, an index, `[[wikilinks]]`, YAML frontmatter | `export/vault.rs` (`build`, `conversation_body`, `file_stem`) |
| A folder's ideas set as a book (A5, chapters per subject, quotations) | `src-tauri/src/book/mod.rs` |
| A written book (book writer, beta), set for print | `src-tauri/src/writer/mod.rs`, `writer/typeset.rs` |
| Writing assistant helpers for Make instructions | `src-tauri/src/compose/helper.rs` |
| Folder-wide model context for Make and Ask | `src-tauri/src/compose/mod.rs` (reads conversations, not ideas) |

Commands: `export_everything`, `export_composed`, `export_book`, `book_project`, `book_save`,
`book_outline`, `book_write_chapter`, `book_check`, `book_export`, `save_text`, `save_document`,
`compose_save_output`.

Rules:

- The book renderer (`book/`) and the report renderer (`export/pdf.rs`) are different on purpose: one
  sets a folder's *ideas* as a book; the other sets one document. Do not merge them.
- Markdown support is deliberately small: headings, paragraphs, bullets. Tables and nested lists are not
  supported, and the module doc says why.
- A book's opening and closing (`extract/closing.rs`) are marked as generated on the page.
- The vault export names files so every filesystem accepts them (`file_stem`). Quotes from other
  conversations (`> >` blocks left behind by imports) are dropped, not read as the person's own words.

## Import and intake

Entry points: drag-and-drop on the window (`ui/src/components/drop_import.rs`) and the import buttons.
`src-tauri/src/intake.rs` is the one entry point: each thing dropped is **sniffed from its shape**, not
asked about, and turned into the same thing, a titled conversation or document.

Sniffed inputs: a single note, a folder, an Obsidian vault, a ChatGPT or Claude.ai data export, a Google
Takeout zip, Claude Code's own logs.

| Piece | Where |
|---|---|
| Intake and sniffing | `src-tauri/src/intake.rs` |
| Reading another assistant's conversation; deciding which speaker is the person | `src-tauri/src/session/import.rs` |
| Preview before keeping | `ui/src/components/import_chat.rs` |
| Past imports as batches, movable to a folder | `ui/src/components/import_batches.rs`, `ui/src/shared/imports.rs` |
| "This was imported, not lived" marker | `ui/src/components/import_note.rs` |
| Notices raised during intake | `ui/src/shared/notice.rs` |

Commands: `preview_import`, `scan_import`, `import_paths`, `import_conversation`,
`list_claude_imports`, `import_claude_conversation`, `list_obsidian_notes`, `import_obsidian_note`,
`learn_document`.

Rules:

- **Always previewed before it is kept.** Getting the roles the wrong way round would file an assistant's
  words as the person's own thinking. The guess is shown and can be reversed (`session/import.rs`).
- Imports, and anything an agent adds over MCP, wait "to be read". Nothing is digested on import
  ([[invariants]] #10).
- An imported conversation is marked as imported wherever it is listed.

## Read next

[[tauri-contract]] · [[mcp-server]] · [[extraction]]
