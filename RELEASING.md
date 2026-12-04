# Releasing

## Before the repository is public

**Delete the `dev-data` branch from the remote.** It holds a real database and
real transcripts — actual conversations, including someone else's — committed
during development so the extraction prompts could be tuned against real
material. It is not on `main` and never has been, but a public repository
publishes every branch.

```bash
git push origin --delete dev-data
```

Keep the local branch if it is still useful; it is the remote copy that
matters. Check nothing else came with it:

```bash
git ls-tree -r --name-only main | grep -iE '\.db$|transcripts/'   # expect nothing
```

`.gitignore` now refuses `*.db` and `transcripts/`, so this cannot happen again
by accident.

## Cutting a release

1. Update `CHANGELOG.md`.
2. Bump the version in four places, which must agree — Tauri reads its own,
   and a mismatch ships installers whose filenames disagree with the app:
   - `package.json`
   - `src-tauri/Cargo.toml`
   - `src-tauri/tauri.conf.json`
   - `ui/Cargo.toml` — the number the window's footer shows
3. Commit, then build and upload from this machine:

   ```bash
   scripts/release.sh
   ```

   It runs the checks CI used to run, builds the deb and AppImage, tags
   `vX.Y.Z`, pushes `main` and the tag, and opens a **draft** release with
   them attached. Then it starts the `Release` workflow on GitHub, which builds
   every installer again on its runners and uploads them into the same draft.
4. Wait for that run (`gh run watch`), check the files, publish.

Every installer the workflow builds comes from GitHub's runners: Windows
(NSIS and MSI) on `windows-latest`, and deb, AppImage and rpm on Ubuntu 24.04.
Windows installers cannot be made on Linux, and a Windows machine cannot make
the Linux ones at all. So from a machine that cannot run `release.sh`, push the
tag yourself, create the draft, and dispatch the workflow:

```bash
gh release create vX.Y.Z --draft --title "AIgraph vX.Y.Z" --notes "See CHANGELOG.md. Downloads are below."
gh workflow run release.yml -f tag=vX.Y.Z
```

To add files to a release that already exists, run the workflow by hand
(Actions → Release → Run workflow) with its tag.

Drafts rather than direct publication on purpose: a release is the one thing
here that cannot be taken back once people have downloaded it.

## Building locally

```bash
npm run package
```

Linux only, from a Linux machine. Windows installers cannot be
cross-compiled — the toolchain, the webview headers and the NSIS packaging all
want to run there — which is why the workflow has a matrix rather than a single
job.
