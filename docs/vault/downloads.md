---
title: Downloads
tags: [aigraph, downloads, backend]
updated: 2026-12-04
---

# Downloads

One list of everything the app is fetching, that the person can pause, resume or cancel. Backend:
`src-tauri/src/downloads.rs` (the list) and `stt::model::download` (the transfer). Interface:
`ui/src/components/downloads.rs`, opened from the downloads button in the top bar (and the classic ribbon).

## The one door

Every download goes through `stt::model::download` (public as `download_to`): the speech model and its voice
detector (`Models::ensure`), a voice (`tts.rs`, through `fetch_archive`), a GGUF (`Embedded::download`,
`download_file`) and the `llama-server` archives and CUDA source (`Embedded::install_server`). A new download
must use it, or it is invisible to the list and cannot be held. Do not call `ureq` for a file of any size.

## Rows and ids

A row is an `Item { id, what, received, total, state, error }`. `id` is the destination path, so it is unique
per file and a second request for a file already being fetched is refused (`ModelError::Busy`, "x is already
downloading"): two writers on one partial would corrupt it. `what` is the label (a file name, "speech model").
`total` is the server's `Content-Length`, else the caller's estimate, else 0 (the bar is then not drawn).

States: `running`, `paused`, `failed`. A finished or cancelled download leaves the list. A failed one stays,
with the error, until it is cancelled (the button then reads "remove") or the same file is requested again.

## One engine install at a time

`install_llama_server` and `setup_cuda` take `EngineInstall` (a process-wide flag in `commands.rs`) before they
stop the running model. A second call while one runs returns "an engine install is already running". The list
already refuses the same file twice, but an install also unpacks and compiles, which are not downloads, and the
panel's own busy flag dies when Settings is closed. A paused install still holds the flag; cancelling frees it.

## Pause, resume, cancel

- The thread that started the download is **kept alive** through a pause: it closes its connection and sleeps
  in `Handle::park` (a condvar with a 500 ms timeout, so a lost wake-up is harmless). The command that asked for
  the file, and anything awaiting it, never sees the pause. Resume reconnects with `Range: bytes=<on disk>-`.
- Pause takes effect at the next chunk. A server gone silent holds the thread until the 20 s read timeout
  (`agent()`), then the download reconnects.
- Cancel deletes the partial and its `.etag` and makes the command return `download cancelled`
  (`downloads::CANCELLED`). A paused download wakes to do it. UI callers test `shared::downloads::is_cancelled`
  and show nothing.
- Cancelling a **failed** row has no thread to stop: `downloads::cancel` removes the row and the partial itself.
- The cancel button is a two-click `ArmedButton`: it throws away what may be gigabytes.

## Partial files and what is trusted

The partial is `<dest>.partial` (the whole name plus `.partial`, so `x.tar.gz` and `x.tar.bz2` cannot collide)
and its validator is `<dest>.partial.etag`, holding the first response's `ETag` (or `Last-Modified`).

- A partial is resumed across runs **only if** the validator file exists. It is sent as `If-Range`, so a file
  that changed upstream makes the server answer 200 with the whole body, and the download starts again from 0.
- A response that is not 206 also starts again from 0 (a server without ranges).
- 416 with `Content-Range: bytes */<have>` means the partial was already whole and is just renamed; any other 416
  discards the partial.
- Partials written by older builds were `<name>.partial` (extension swapped). They are never read again and may
  be deleted by hand.

Within one run, pause and resume trust the bytes written without needing a validator.

## Progress and events

Progress is reported to the per-kind channel the caller passed in (`model:download`, `speech:download`,
`voice:download`, `server:download`), roughly every megabyte, as before, and to the registry, which sends the
whole list on `downloads:changed` (state changes at once; progress at most every 250 ms). The notifier is set
once in `lib.rs` setup, so threads need no `AppHandle`. The per-kind channels still drive the bar next to the
thing that asked; the list is the one place all of them can be seen. Contract: [[tauri-contract]].

## Limits

- Reconnect limits in `fetch`: 3 in a row with no new bytes, 30 in all, then the download fails with the bytes
  it has kept.
- Not covered: unpacking an archive after it arrives, and the CUDA toolkit install and compile (`setup_cuda`).
  Neither is a download; they cannot be paused.
- The registry is process-wide static state. Tests that touch it use their own ids.

## Tests

`src-tauri/src/downloads.rs` (registry: listing, double start, pause and resume waking a parked thread,
cancel of a paused one, failed rows, a dropped handle) and `src-tauri/tests/downloads.rs` (a real `Range`
server: whole file, pause then resume asking only for the rest, cancel, cancel while paused, resume from a
vouched partial, restart on a changed file, distrust of an unvouched partial, a failure staying listed,
double start). See [[build-test-release]] for the command.
