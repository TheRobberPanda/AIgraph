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
