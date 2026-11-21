---
title: Embeddings and the NLI judge
tags: [aigraph, backend, embed]
---

# Embeddings and the NLI judge

Two small local models. Both run on the CPU. Neither ever sends data off the machine. See
[[invariants]] #13.

## Code

| Piece | Where |
|---|---|
| Sentence embeddings (`MODEL_ID` = `multilingual-e5-small`, `query: ` prefix) | `src-tauri/src/embed/mod.rs` — `Embedder` |
| NLI cross-encoder (`NLI_REPO` = `Xenova/mDeBERTa-v3-base-xnli-multilingual-nli-2mil7`, int8, about 340 MB) | `src-tauri/src/embed/nli.rs` — `NliScores` |
| Vector storage | `store/mod.rs` — `embeddings_for`, table `embeddings` |
| Shortlisting | `reconcile/recall.rs`, `commands.rs` `rank_by_relevance` (chat recall) |
| Layout | `ui/src/components/graph.rs` (force simulation); data from the `graph` command (`store/mod.rs` `Graph`) |
| Calibration | `src-tauri/examples/engine_probe.rs` |
| Tests | `embed/mod.rs` (7), `embed/nli.rs` (2) |

## Why embeddings do not follow the chat model

`embed/mod.rs` documents this and it must stay true. Vectors from different models are not
comparable. If the embedder were whatever chat model the person picked, every model switch would
invalidate every stored vector and force a rebuild of the map. A small fixed local model keeps the
vectors stable for the life of the database. Changing `MODEL_ID` means re-embedding everything;
do it deliberately and bump `ENGINE_VERSION` ([[reconciliation]]).

## Why there is a second judge

The language model is one opinion. The NLI model scores a pair both ways (entails, contradicts,
neutral) and is deterministic and offline, so it does not fail the way a model server does. Policy
requires agreement before the map changes. See [[reconciliation]].

## Main ideas have no vector

A main idea (`kind = 'main'`, [[store-and-schema]]) is never embedded: `ideas_needing_embedding` and
`ideas_with_embeddings` skip it, `engine_pool` skips it, and `backfill_embeddings` therefore never
makes one. Vectors are for shortlisting what to compare a *new read idea* with, and a main idea is
never compared. Nothing in the backend lays the map out from vectors (layout is `ui/src/components/graph.rs`,
fed by the `graph` command), and a main idea has neither a vector nor a stored position: the map
must not require either. `edit_idea` on a main idea deletes no vector because it has none.

## Practical notes

- Both models are downloaded on demand into the app data directory (`embeddings/` and the model
  folders; see [[settings-secrets-data]]). The app works without them but with cruder shortlisting
  (shared words instead of meaning).
- `embed/` is loaded lazily. The first use can take a while; `AppState` loads it on demand.
- Vectors carry the `query: ` prefix that e5 expects. Keep it when you add a call site.
- `NliScores` is the only type the policy sees from the NLI side. Keep policy pure
  (`reconcile/policy.rs` has no I/O and no model calls).

## Read next

[[reconciliation]] · [[store-and-schema]]
