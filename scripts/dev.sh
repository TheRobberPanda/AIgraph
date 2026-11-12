#!/usr/bin/env bash
# Start AIGraph in development: Tauri builds the Rust backend in debug and
# serves the frontend from Vite's dev server (beforeDevCommand in
# src-tauri/tauri.conf.json). The window shows a DEV tag beside the version,
# so a dev build is never mistaken for a release one.
#
# Any arguments are passed through to `tauri dev`, e.g.:
#   scripts/dev.sh --no-watch
set -euo pipefail

cd "$(dirname "$0")/.."

# Vite is what marks the frontend as a dev build, and tauri dev runs it itself.
# The backend is a debug build either way.
if [[ ! -d node_modules ]]; then
  echo "node_modules is missing — run 'npm install' first." >&2
  exit 1
fi

exec npm run tauri dev -- "$@"
