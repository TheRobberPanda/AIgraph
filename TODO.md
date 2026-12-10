# Still to do

Things asked for and not yet built. Each entry says what it is, what it depends
on, and where the real decision sits — so the next pass doesn't have to
reconstruct that.

Done work isn't tracked here; that's what the git history is for.

---

## 1. CUDA on Linux, for the last twenty per cent

Measured on an RTX 3060, Bonsai 27B Q1_0, 2351-token prompt:

| build | prompt | generation |
|---|---|---|
| CPU | 12 tok/s | 8.8 tok/s |
| Vulkan | 268 tok/s | 22.1 tok/s |
| LM Studio (CUDA) | — | ~28 tok/s |

Vulkan gets most of the way there and is one archive for AMD, Nvidia and Intel.
The remaining gap is CUDA, and llama.cpp **publishes no prebuilt CUDA tarball
for Linux** — Windows gets `win-cuda-x64`, Linux gets CPU, Vulkan, ROCm, SYCL
and OpenVINO. So CUDA on Linux means building from source, with the toolchain
that implies.

Worth doing only if the gap starts mattering. Two cheaper things first: offer
the Windows CUDA build on Windows, where it costs nothing but a filename, and
say in the app that Vulkan is the general answer and CUDA is faster on Nvidia
if you have your own build on PATH.

## 2. Recall past a few hundred ideas

The chat is handed up to 200 idea titles from the current folder. Past that it
stops being a prompt and starts being a retrieval problem — an embedding
shortlist over titles, which is the same machinery reconciliation already uses.

Not urgent: 200 titles is a long time at one person's pace, and the cap fails
safely by dropping the oldest.

## 3. Learning mode, out of scope for now

Learning mode — a document in, ideas out, no conversation first, plus the
Settings category that switched it on — is hidden from the interface. The
import path underneath it is still used: the Think tab's **Import** button reads
a document back into ideas. What is parked is the mode itself and its settings
surface:

- `learning_mode` in `settings.ts` / `src-tauri/src/settings.rs` still exists
  and is still saved; nothing in the UI sets or reads it.
- The Settings category, the Ideas-tab Learn button, the tab reversal
  (Think/Ask, Make/Learn) and the Learning-mode opening screen were removed.
- Bringing it back means restoring those surfaces, not rebuilding the reading:
  `learn_document` is untouched and the Think-tab Import button proves it works.

Decide first whether a mode is the right shape at all, or whether Import plus
the ordinary extraction is enough. If it stays parked, the dead `learning_mode`
setting should be removed from the store in the same pass.

---

# To try

Not "build this" — "find out what this looks like". Worth a throwaway branch and
a real folder of thinking before any of it becomes a feature.

## 4. Research and web search for the model

Asked for on 2026-09-17. Let the chat (and Ask, and the in-app helper) look
things up: a web search tool the model can call, and a slower research mode
that searches, reads a handful of pages and answers with links.

Depends on tool calling per provider — OpenRouter and Anthropic have it,
local servers vary by model — and on a search backend (a key-based API, or
OpenRouter's `:online` suffix, which does it server-side for any model). The
real decision is privacy: this is the first feature that sends the person's
words to a search engine, so it needs to be off by default, said plainly
where it is switched on, and visible on every answer that used it. Results
must stay out of extraction — a fact found on the web is not something the
person said.

---

## 5. A "professional" build for the corporate sector

Asked for on 2026-09-20. A second version of the app — same engine, dressed up:
a more conventional, corporately presentable look and feel (restraint where the
current one has personality, admin-facing polish: onboarding, accounts,
licensing, support expectations) aimed at selling seats rather than individuals.

Where the decision sits: `businessmodel.md` currently says the opposite — "sell
to individuals, not corporates" — and the monetisation plan has no licensing
track. Corporate sales usually mean per-seat licensing, SSO, audit trails and a
support burden the current single-developer shape does not carry. Before any
skin is designed, decide whether this is a fork, a theme/skin on the same
build, or a change to the business model itself — and whether the "professional"
ask is really about looks or about the service wrapper around them. Worth a
throwaway branch and a real folder of thinking first; a reskin without the
sales story behind it will not land.

---

## 6. A folder page: the whole shape at a glance

Asked for on 2026-09-24. Today a folder is a scope you look *through* — the Ideas
tab lists its conversations and ideas flat, one folder at a time, and the only
picture of structure is the map inside a single folder. What is missing is a
place that shows the folders themselves: root and its subfolders as regions,
the conversations and ideas inside each, and how they relate — an interactive
graphic in the same spirit as the map, but one level up.

The rough shape:

- Folders drawn as nested regions or clusters, not a list. Root is the whole
  page; each subfolder is a bounded area within it.
- Conversations and ideas sit inside their folder's region, so the separation
  is visible rather than inferred from a picker.
- Interactable like the map: pan/zoom, click a folder to open or scope it,
  click a conversation or idea to read it, drag or animate between folders if
  moving is in scope.
- It must respect the same rule the rest of the app does — a folder hides what
  is outside it — and an idea supported by conversations in several folders
  needs a decided answer here (see "Ideas moving between folders" below).

Where the real decision sits: whether this is a *view* over the existing folder
tree, or a new editing surface where things can be moved and made. Start as a
read-only picture over real folders; wiring drag-and-drop in is a second pass.
Reuses `lib/folders.ts`, the folder picker's data, and whatever the map's layout
already does for regions.

---

## 7. Your own theme, by hand or from Bubik

Asked for on 2026-09-28. Two ways to change how the app looks: design a theme
yourself (colours, fonts, maybe the map's palette), or describe what you want
and have Bubik make one for you.

Both come down to the same thing: a theme as data — a set of the CSS variables
`styles.css` already runs on — that can be saved, switched and shared. Bubik
writes that same data from a sentence; the hand-made editor edits it directly.
Where the decision sits: which variables are open to change, and how a theme
Bubik made stays readable (contrast checked before it applies, one click back
to the default).

---

## 8. Shareable, and connected to other people

Asked for on 2026-10-01. Today the app is one person, one machine, one SQLite
file. Goal: share a map (or a conversation, or a folder) and let several people
work in it together.

Two steps, easiest first:

1. **Share a copy.** Export a map or folder as a bundle (the markdown the user
   already owns, plus the quote links) another install can import. No server,
   no accounts.
2. **Work together.** Several people on one map, changes merged live or on
   sync. Needs a sync layer, identity, and permissions.

Decisions to make before building:

- Where the data lives: peer-to-peer, a relay the user hosts, or a hosted
  service. Local-first and "never leaves the machine" are the app's promise, so
  sharing has to be opt-in per map.
- What gets shared: ideas and quotes only, or the full conversations too.
  Conversations are private by default.
- Embeddings are local, so each person recomputes their own; the bundle
  carries text, not vectors.
- Merging: two people edit the same idea. Keep `reconcile/`'s rule (under-merge,
  never over-merge) and show both versions rather than picking one.
- Whose voice: tag each idea with who said it.

---

## 9. Plugins

Asked for on 2026-10-01. Let people extend the app without forking it: add a
view, a way to export, a new kind of idea, a hook into the pipeline.

Decisions to make before building:

- What a plugin can touch. Start narrow: read ideas and quotes, add a panel or
  command, export. Writing to the store, or anything in `chat/`, comes later if
  at all. `chat/` has to stay provably unsteered, so no plugin may add to the
  prompt or alter the conversation.
- Where it runs. A sandbox (webview iframe or WASM) so a plugin cannot read the
  disk or network unless the user allows it. Nothing leaves the machine without
  the user saying so.
- How it is packaged and installed: a folder with a manifest (name, version,
  permissions), dropped into the app's data directory. No store at first.
- Trust. Show the permissions a plugin asks for before it loads, and let the
  user switch it off or remove it.
- Overlap with item 7: a theme is already data, so it could be the first thing
  that ships as a plugin.

---

## 10. Link your map to other people's ideas and conversations

Asked for on 2026-10-01. Builds on item 8. Not only sharing a map, but letting
your own ideas connect to what other people have said: an idea of yours sits
next to a related idea from a friend's map, and you can jump to the sentence
and conversation it came from.

Decisions to make before building:

- Needs item 8 first: something has to carry other people's ideas to your
  machine, and only the ones they chose to share.
- How a link is found. Embeddings are local, so a match is computed on your
  machine against the ideas you were given. Nothing of yours is sent out to
  look for matches.
- How it looks: other people's ideas as a separate, marked layer on the map, so
  they are never mistaken for your own and can be hidden in one click.
- Quotes. Each idea links to its source sentence; a shared idea should still
  open to the quote and, if the owner shared it, the conversation around it.
  If the conversation is not shared, show the quote only.
- `reconcile/`: never merge someone else's idea into yours. Link, don't merge.
- Taking one in: copy a foreign idea into your own map as a new idea that
  remembers who it came from.

---

## 11. Let the assistant write the plugin for you

Asked for on 2026-10-01. Builds on item 9. Describe what you want ("a view that
groups ideas by week", "export to my notes folder") and Bubik writes the
plugin, the same way item 7 has it write a theme from a sentence.

It only works as well as what the model is given to read, so this needs docs
written for the AI, not just for people:

- A plugin guide for the model: the manifest format, every API a plugin may
  call with its signature, the permissions, and what is off limits (nothing in
  `chat/`). Kept short and exact, with a few small working examples, because the
  model copies examples.
- Kept in the repo and loaded into the helper's context only when the user asks
  for a plugin, so it costs nothing the rest of the time. One source for the
  human docs and the model docs, so they cannot drift apart.

Decisions to make before building:

- Review before it runs. Show the code and the permissions it asks for, and
  require a yes. A plugin the model wrote is untrusted like any other, and it
  runs in the same sandbox.
- Check it first: validate the manifest, load it in the sandbox, and show any
  error back to the model so it can fix its own mistake before the user sees it.
- Fixing and changing: "make it blue", "also show the date" edits the same
  plugin instead of starting over, and the user can see what changed.
- Works with small local models? A short guide and strict checks matter more
  here than a long one.

---

## 12. A chat with no sense of itself

Asked for on 2026-10-01. The chat model should not talk about itself: no "as an
AI", no "I'm a language model", no "I think" or "in my opinion" put on as if it
were a person with views, no commentary on being in a note-taking app. It
should read as a mirror for the user's thinking, not a character in the room.

This fits what `chat/` already promises (no persona, provably unsteered, see
`tests/chat_purity.rs`), but the model's own habits still leak through, and the
fix has to stay inside that rule. Steering it with a long list of "never say"
instructions would break the purity the stage exists to keep.

Decisions to make before building:

- What "no self" means exactly. No talk about being an AI or about its own
  nature or feelings. Does it still say "I" at all, or only answer in terms of
  what the user said?
- Where to fix it. Not in the chat prompt. Options: a post-filter that checks a
  reply for self-reference, or a check in the live-model tests that flags it,
  so a model that does it gets caught instead of coached.
- Which models do it most. Test the ones people run locally, since small models
  tend to over-introduce themselves.
- Keep out of the helper. Bubik is a named helper on purpose and can have a
  voice. This only concerns the chat.

---

## 13. Bug: contradictions and repeated ideas are not being caught

Reported on 2026-10-01. In use, a contradicting idea is not marked as one, and
a repeated idea shows up as a second node instead of attaching to the first.
Both come out of `reconcile/` (`mod.rs`, `prompt.rs`), so look there first. Find
out which stage drops them before changing any threshold.

Where it can fail, in the order the idea travels:

1. **Shortlist.** `SHORTLIST_FLOOR` (0.55) drops anything not close in embedding
   space, so the model never sees it. Reworded repeats and contradictions that
   use different words are the likely victims. Check the scores on a real pair
   that was missed.
2. **Embeddings.** Are the vectors actually computed and stored for every idea
   (older ones, ones from before a model change)? A missing or stale vector
   means the idea can never be shortlisted.
3. **The model's verdict.** Log the raw judgements for a missed pair. A small
   local model may answer `distinct` for everything, because the prompt tells it
   to be conservative.
4. **Confidence gate.** `MERGE_CONFIDENCE` (0.75) turns a correct `duplicate` or
   `refines` into a new node if the model reports a lower confidence. Small
   models often do.
5. **Contradiction only checks the new idea against each one.** Nothing looks
   across ideas already recorded, and the conflict is "recorded, drawn later",
   so a user may see nothing even when it was caught. Confirm whether it is
   stored and not shown, or not caught at all.

The rule stays: under-merge, never over-merge. Fix it by finding what is
actually wrong, not by lowering every threshold. Add a fixture to
`tests/reconcile_fixtures.rs` for each missed pair so it stays caught, and
check against the live-model tests (`IDEA_GRAPH_MODEL=<model>`), not only the
scripted ones.

### Status 2026-10-01

Root causes found on the real DB: e5/MiniLM shortlist floor 0.55 dropped today's
repeats at cosine 0.30-0.49; a confident `distinct` outranked real hits in
`decide()`; one outcome per idea; edited/reverted ideas lost their vector
forever; old DBs' relations CHECK lacked `related` so links were silently
dropped; no re-check of saved ideas.

Built: the two-judge engine, review queue + undo merges, a sweep, vector
backfill, relations rebuild migration, Review sheet.

Measured on 25 labeled pairs with Bonsai-27B: 0 wrong merges, 14 good, 3 to
review, 5 missed. Known gaps: vague repeats the language model calls distinct
and NLI agrees (`companies will pay` vs `hopefully companies help me`);
contradictions only the NLI sees are dropped on purpose (the NLI flags ~1 in 6
random pairs); `ENGINE_VERSION` bump re-checks everything; team/author field not
started.

---

## 14. A minimum context length for local models

Asked for on 2026-10-01. A local model run with too small a context fails
quietly: the chat loses the start of the conversation, and extraction or
reconciliation gets a cut-off transcript or prompt and returns junk. That may
be part of item 13.

Today `context_length` (`settings.rs`) defaults to 32,768 and the user can set
it to anything. Nothing stops them going too low.

Decisions to make before building:

- The floor itself. Work it out from what the app really sends: the biggest
  extraction transcript, the reconcile prompt with 10 candidates, and the
  recall list of up to 200 idea titles (item 2). Measure it, don't guess.
- Where it applies. The settings field, a model's own limit (some models carry
  less than the floor, see `context_length` in `llm/embedded.rs`), and LM Studio
  or Ollama, where the app doesn't set the size and can only read it back.
- What happens below it. Refuse to save, or clamp up with a visible note. A
  warning on a model that can't reach the floor, rather than silently running.
- Long conversations. If one outgrows the context, say so, and don't drop the
  start without telling the user (`session/` promises nothing is lost).

---

## T1. Deductive mode: one node everything hangs from

Right now the map is flat: every idea is a peer, and structure comes from
conversations and shared subjects. This is the opposite arrangement — a folder
gets a **root claim**, and every other idea is somewhere on a chain beneath it.

The shape being tested:

1. Each recorded idea generates its own *why* — not "what does this mean" but
   "why would this be true".
2. The model answers that why in one claim.
3. That answer gets asked why in turn, and so on, and chains that arrive at the
   same answer merge.
4. Whatever the chains converge on is the root: the most general thing that,
   if true, would account for the rest.

The bet is that the root gets sharper the more you put in — that it starts as a
platitude and, after fifty conversations, is a sentence that actually says what
you think. That is the whole thing worth finding out, and it cannot be reasoned
about in advance: it either happens or the root stays a fortune cookie.

What to build for the test, and no more:

- A one-off command that walks a folder's ideas and produces the chains. Not
  wired into extraction — it can take minutes and cost a hundred calls.
- A second map layout that draws the tree: root at the centre, chains radiating
  out, ideas as leaves.
- Nothing written to `ideas` or `relations`. A separate table, or a JSON file,
  so a bad run is deleted rather than migrated away from.

Known problems to watch for rather than solve up front:

- **The model will happily invent a root.** A convergence that comes from the
  model's own priors rather than from what was said is the failure mode, and it
  will look exactly like success. The check is whether the intermediate claims
  can still be traced to something in a transcript — the same provenance rule
  the rest of the app runs on, applied one level up.
- **Why-chains do not terminate on their own.** They bottom out in "because
  people are like that" unless something stops them. A depth cap is the crude
  answer; a better one might be stopping when the answer stops being about
  anything the person actually said.
- **One root per folder may be wrong.** Two or three attractors would be a more
  honest result than one, and forcing a single root would hide that. Let the
  chains converge where they converge and draw however many roots come out.

## T2. Learning mode, which is T1 pointed the other way

Same machinery as the deductive mode above, run forwards instead of backwards.
There the chains are built out of what someone already said and climb towards a
root. Here you start with a topic you know nothing about, and the chains are
what gets drawn *for* you: the root claim first, then what has to be true
underneath it, down to the leaves you actually asked about.

Not the parked mode in section 3. That one was a document in, ideas out — a
reading pipeline. This is a window you sit in to learn something, and it should
take the name, which means section 3's leftovers get deleted rather than
revived.

How it goes:

1. Pick a topic. One line, typed.
2. The model researches it — this is section 4's web search, and the first
   place it earns its keep.
3. What comes back is laid out as the same tree the deductive map draws: the
   claim at the centre, what it rests on radiating out.
4. You choose what you want to learn — a node, or a few — rather than reading
   top to bottom.
5. **Bubik explains it.** Not a wall of text: he talks, in his own voice, the
   way he does everywhere else, and you can interrupt and ask again. He is the
   protagonist of the window, not a panel in the corner of it.

What that means for him: he already has six faces and a refusal to talk down,
and both matter more here than anywhere. The failure mode is a teacher voice.
The other failure mode is him inventing the tree — the provenance rule from T1
applies with the sources standing in for the transcripts, and a claim with
nothing behind it should say so instead of being explained confidently.

Open: whether what you learn ends up on the map at all. It is not something the
person said, so it must not be extracted as an idea — but a folder of things
you have been taught, sitting beside the folders of things you have thought, is
the obvious shape and worth trying once the rest works.

---

## W. From the Windows test run

Raw feedback from someone using the Windows build for the first time. Most of
it is done; what is left is here because it needs something that does not
exist yet, not because it was forgotten.

### Still open

- **The GPU install on Windows.** The install itself is now staged and swapped
  in rather than unpacked over the top, and a directory that cannot be cleared
  is reported instead of swallowed — which is the failure that leaves two
  builds mixed together. Whether that was *the* failure is unconfirmed: it
  needs a Windows machine with an Nvidia card to say.
- **Bubik sending pictures from the web.** He has no way to reach the web at
  all — no search, no fetch, no key for either. This is section 4 above
  wearing a different hat, and it should be built once, for the model and for
  him, rather than twice.
- **Translation past the first screens.** The rail, the composer, the digest
  window and the opening questions are translated. Settings, the map, Make,
  the Book writer, the import flows and every confirmation dialog are not.
  Roughly fifty strings go through `t()` and there are several hundred in the
  app. This stays a grind rather than a task, and the note at the top of
  `lib/i18n.ts` still applies: add them as they come up.

### Done, and what to watch for

- **Animations at 1000mph** was the refresh rate, not Windows. The map ticked
  once per animation frame; a 165Hz display therefore settled it 2.75× faster
  than the 60Hz machine it was written on. The simulation now steps on the
  wall clock at a fixed 60 a second, driven from the render loop rather than
  by d3's own timer. Worth watching: the map's feel at 60Hz should be
  unchanged, and reheating on a drag should still respond instantly.
- **The chat locking after one message** was a watchdog that deliberately
  never fired for a local model that had not produced a first token — so an
  embedded server that failed to start left Send disabled forever with nothing
  on screen. It now has a ten minute bound.
- **Dictation crashing** had two holes plugged: a panic escaping the audio
  thread (Windows refusing the microphone) now becomes a message, and the
  model files are checked before they reach sherpa-onnx, which calls `exit`
  rather than returning an error for a file it cannot read. Whether either was
  the actual crash is unconfirmed — but a crash now leaves a log line where it
  left nothing before.
- **Speak automatically** is out of the composer; Settings already had it.
- **The conversation rail's two targets** are swapped: the row picks the
  conversation back up, the arrow — now pointing up — opens it on its own.
- **The conversation being digested** has its own static box above the queue
  rather than being the first row in it.
- **Tab suggestions in the chat**, reusing Bubik's guess with a prompt that
  asks for the person's next *thought* rather than their next instruction.
- **The opening questions**: cloud or local, and the voice downloads. Shown
  once, only with no model set, and skippable at every step.
- **Bubik** never says he is an AI, does not talk down, gives as good as he
  gets, has six faces he sets himself, offers to keep an exchange as a
  conversation (or as ideas on the map), and walks out — closing the app —
  if someone will not let up.

## M. Other map arrangements removed

The map has one shape: Classic (Obsidian's graph view). Forest, Sunflower,
Neuron (`nodes`) and Galaxy were archived here, then deleted outright — the
type, the settings keys (`map_style`, `secret_galaxy`, `secret_trees`), and all
their layout and drawing code are gone.

- **Forest and sunflower never held up on large folders.** With many
  conversations and ideas the layouts stopped working — trees and flowers piled
  up and the map became unusable. They were hard to read, and the decoration got
  in the way of seeing what connects to what.
- **Neuron and Galaxy went with them**, so the map has one shape to learn and
  one layout to keep working.
- **Old settings still load.** A file carrying `map_style` from before the
  removal loads fine; the key is ignored and the map draws Classic, and nothing
  else in the file is reset.

Bringing one back would now be a rewrite, not a flag — worth it only with a
layout that holds up at hundreds of ideas and a reason to choose it over
Classic.

## Decided against, so they stop coming back

- **Ideas moving between folders on their own.** A folder holds conversations;
  ideas follow the conversation they came from. An idea can be supported by
  several conversations, so "which folder is it in" has no single answer.
- **Ideas appearing live during a conversation.** Extraction runs once over the
  whole session, which is what lets it see the arc of a thought rather than a
  turn at a time, and costs one call per session instead of one per message.
  Live would mean per-turn extraction: a different pipeline and a different
  cost model, for a worse reading of the material.
- **Intercepting "show me the map" before it is sent.** Swallowing the message
  would mean the thought was never recorded. The model emits a marker instead,
  so the app responds *and* the turn is kept.
- **Dragging conversations between folders.** The only drop target lived inside
  a modal, and right-click already moves them.
- **Editing a past turn.** Continuing a conversation only appends, which is
  what makes it safe: every byte offset already recorded points into the part
  that has not moved. Editing earlier would silently invalidate quotes.
- **Zooming *into* the map so it renders over the chat.** Expanding the map
  grows its grid column, which keeps the simulation and the positions intact.
  Rebuilding it as an overlay would throw both away and cover what you are
  typing, to arrive somewhere no better.

## 15. Walk-backs as first-class

Decided 2026-10-01: a walk-back — a claim softened or partly retracted later —
means the person was unsure. It is stored, not merged and not a contradiction:
both ideas stay as nodes, linked and marked. Today it is a `related` relation
whose reasoning starts with `Walk-back: ` (`WALKBACK_MARK`).

To do:
- a real relation kind (needs the relations CHECK rebuild again, plus
  `review_queue`);
- draw it on the map distinctly;
- show it in the idea's file as "You were unsure";
- let the person settle it;
- use it later — unsure ideas rank lower in recall and are flagged in Make.

## 16. Build mode: a folder compiled into one prompt

Asked for on 2026-10-20. Treat a folder as something being built rather than
thought about: read every conversation in it and compile one prompt — a brief
that can be handed to a coding agent, a designer or another model to make the
thing. The focus is the final output, not the ideas: what it is, who it is for,
what it must do, what it must not, the decisions already taken and the
questions still open. Ideas are inputs to that brief, not the product.

Where it sits: close to the Make tab, which already turns chosen conversations
into an output with an instruction. The difference is scope and stance — the
whole folder at once, and a spec rather than a summary. Open questions:
- a folder setting ("this folder builds something") or a one-off button;
- how later conversations override earlier ones — the newest decision wins,
  and contradictions are listed for the person rather than silently resolved;
- every requirement in the prompt should point back to the sentence it came
  from, the same rule as extraction, so nothing in the brief is invented;
- regenerate on demand, or keep the prompt current as the folder grows.
