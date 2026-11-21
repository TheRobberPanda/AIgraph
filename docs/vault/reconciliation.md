---
title: Reconciliation (new, merge, or conflict)
tags: [aigraph, backend, reconcile]
---

# Reconciliation — is this new, or a change to something already there?

Ideas are mutable. "Landlords are parasites", later "it's the arrangement, he acts like one in
certain circumstances", should not become two dots: the bubble is **rewritten** and keeps both
quotes. Stage invariant: **under-merge, never over-merge**. A wrongly merged bubble silently
misrepresents what someone thinks; a duplicate is merely untidy. See [[invariants]] #6–#7, #21.

## Code

| Piece | Where |
|---|---|
| Constants and types: `ENGINE_VERSION`, `WALKBACK_MARK`, `LLM_PAIRS`, `NLI_TOPIC_FLOOR`, `RELATED_FLOOR`, `Verdict`, `Candidate`, `Decision`, `Judged`, `Outcome`, `judge`, `outcome`, `pick_for_llm`, `is_fragment` | `src-tauri/src/reconcile/mod.rs` |
| Candidate shortlist: three channels (embedding similarity, shared content words, recency) | `reconcile/recall.rs` |
| The language-model judge prompt (one pair at a time) | `reconcile/prompt.rs` |
| Voting rules, pure: `class_of`, `nli_vote`, `needs_second_opinion`, `decide_pair` | `reconcile/policy.rs` |
| NLI judge (local model) | `src-tauri/src/embed/nli.rs` — see [[embeddings-and-nli]] |
| Driver inside commands | `commands.rs` — the block that calls `reconcile::recall::recall` and `reconcile::judge` (around line 2735) |
| Store writes: ideas, revisions, relations, review queue, merges | `store/mod.rs` — see [[store-and-schema]] |
| UI | `ui/src/components/review.rs` (review pane), `ui/src/components/resolve.rs` (settling a contradiction), `ui/src/components/ideas.rs`, `ui/src/shared/ideas.rs`, `ui/src/shared/similarity.rs` |

## Pipeline for one new idea

1. **Explicit attach.** If the idea names an existing idea, it attaches with confidence 1.0.
2. **Shortlist.** Otherwise, if the idea has a vector and is not a fragment (`is_fragment`), the
   engine recalls candidates from the engine pool (`engine_pool`) by three channels. If the idea has no
   vector, or is a fragment, it is inserted as new without any judge.
3. **Judge.** `reconcile::judge` asks the language model about up to `LLM_PAIRS` candidates, in
   both directions (the second with the pair swapped: `Judge::LlmSwapped`). The NLI model scores
   each pair both ways. Each judgement is a `Vote`.
4. **Decide.** `policy::decide_pair` collects votes for one pair:
   - a sure walk-back (LLM confidence ≥ `AUTO_CONFIDENCE`, 0.75) is taken at once. It links two
     ideas and changes neither;
   - otherwise a majority over the votes picks a class (`Same`, `Contra`, `Walkback`,
     `Distinct`). `Distinct` means nothing happens;
   - `Same` or `Contra` act automatically only when the language model is sure **and** the NLI
     judge agrees at `NLI_ENTAIL` / `NLI_CONTRA` (0.8). Anything less certain goes to the review
     queue, unless the LLM's own vote is below `REVIEW_FLOOR` (0.4), when it is noise.
   Read `decide_pair` and `nli_vote` for the exact branches before changing a threshold; the tests
   in `policy.rs` (17) pin them.
5. **Act.** The `Decision`:
   - `New { related }` — insert as a new idea. Related ideas get faint links, not merges.
   - `Attach { idea_id, confidence }` — add the evidence; the claim is unchanged.
   - `Rewrite { idea_id, new_claim, confidence }` — rewrite the claim, keep the old one in
     `idea_revisions`, add the evidence.
   - `Conflict { idea_id, confidence, reason }` — a separate idea, recorded as contradicting the
     other. Drawn later, settled by the person.

## Main ideas are outside all of this

A **main idea** (`ideas.kind = 'main'`, see [[store-and-schema]], [[invariants]] #25) is never
shortlisted, never merged, never judged, never put in the review queue and never counted by the engine
sweep. The guards are `kind = 'extracted'` in `engine_pool`, `ideas_for_sweep`, `same_idea` (and, for
embedding, `ideas_with_embeddings`, `ideas_needing_embedding`), and `merge_ideas` refuses a main idea
with an error. Reconciliation only ever sees ideas read out of a conversation, which is why a re-read
cannot touch one either. When `merge_ideas` folds one read idea into another, the links under main ideas
move to the survivor; undo does not move them back.

## Verdicts and what they mean

| Verdict | Meaning | Map effect |
|---|---|---|
| `Distinct` | A genuinely new idea | New node |
| `Duplicate` | Said again | Attach evidence, claim unchanged |
| `Refines` | Narrower or more nuanced | Rewrite the claim; history kept |
| `Contradicts` | Cannot both be true | Separate nodes, recorded as a conflict |
| `Walkback` | Softened or partly retracted later | Both kept, linked and marked `Walk-back: ` |

`Walkback` is only ever given by the language model.

## The review queue and merges

- Uncertain pairs wait in `review_queue`. `list_review` and `decide_review` serve the review
  pane.
- A merge folds one idea into another: `merged_into` is set and the row stays. `idea_merges`
  records it. `list_merges` and `undo_merge` take it back.
- Archived ideas are out of the map and lists, shown under Archived.

## Engine version

`ENGINE_VERSION` (currently `2`) is stored per idea (`engine_version`). When it is bumped, older
ideas are re-checked in the background (`engine_sweep`; read ideas only, a main idea's stays `0`). Bump it whenever verdict meaning, a
threshold or the judge prompt changes in a way that would give a different answer on the same
pair.

## Tests

- `reconcile/policy.rs` — 17 unit tests on votes and thresholds.
- `reconcile/mod.rs` — 11. `recall.rs` — 5. `prompt.rs` — 4.
- `src-tauri/tests/reconcile_fixtures.rs` — live pair-judge cases, `#[ignore]`d. Run with
  `IDEA_GRAPH_MODEL=<model> cargo test -- --ignored`.
- `src-tauri/examples/engine_probe.rs --engine <pairs.tsv>` — end-to-end grading on a TSV of
  labelled pairs. Use it to calibrate thresholds.

## Read next

[[embeddings-and-nli]] · [[llm-providers]] · [[store-and-schema]]
