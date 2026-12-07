# Changelog

## Unreleased

- **A List button in the note editor.** Turn the paragraphs you have selected
  into bullet points, or back. Enter on an empty bullet ends the list. Lists are
  kept in exports and in the Markdown copy (`- item`).
- **Undo and redo cover the editor.** Ctrl+Z takes back an Editor menu rewrite,
  an Edit-mode change, a restored version, a list and the model's words put in
  after a paragraph, each in one press; Ctrl+Y makes it again.
- **Edit mode works one paragraph at a time.** Each paragraph is its own request
  with its place in the note and a glimpse of its neighbours, so a long note no
  longer gets skipped and a small-context model has no trouble. The Editor
  button's Stop ends it.
- **The Editor menu works in waves, one request at a time.** Each ticked task
  is its own pass over the note, from punctuation to the editor's notes, and
  inside a pass each paragraph is its own request, sent only after the last one
  is in the page. Nothing runs side by side. The panel says which pass and
  paragraph it is on. A paragraph changed by two passes keeps your original
  once, and its yellow words are the ones that differ from what you wrote.
- **Punctuation and grammar corrects everything.** It was leaving mistakes in, and
  refusing a whole paragraph if a model fixed more than two words. Now rules fix
  what a rule can (a lowercase "i", a sentence with no capital, "dont", "the the",
  spacing) before and after the model, the model is asked to proofread by
  category (spelling, capitals, end marks, commas, their/there, agreement), and
  a paragraph it changed is shown to it again, up to three looks, until nothing
  is left. Grammar fixes are accepted; swapping one of your words for another
  still is not. The menu item is now called "Punctuation and grammar".
- **The reasoning orders work on small models.** If a model gives a paragraph
  back in the same order, it is asked which sentence holds the point, and that
  sentence is moved to the end (inductive) or the start (deductive) without
  changing a word.
- **Small models get through the Editor menu.** Each task shows the model one
  worked example. A reply that repeats the paragraph before or after has that
  part taken out instead of being refused, and a reply that still cannot be used
  is asked for once more, with the reason. A simpler wording may use other words
  than the original.
- **Edit mode no longer answers "nothing needed that change" to everything.** It
  asked the model for exact phrases in a strict format, and a small model that
  gave back the rewritten paragraph instead had every answer thrown away. It now
  asks for the whole paragraph, and only the words that differ show as the
  model's. Paragraphs that still have the model's yellow words waiting are left
  for you to accept or revert first.
- **The model's colour stays after you accept.** Accepted words keep their tint
  by default (Settings, Appearance turns it off).
- **Starting an 8B model no longer freezes the machine.** The context length is
  limited to what the model was trained for (read from the model file), and the
  slider stops there, instead of reserving gigabytes of memory for 256K.
- **A deleted conversation leaves the chat.** Deleting the conversation you are
  in clears the chat instead of leaving it on screen.
- **New conversation button** beside the Conversations search box.
- **Models tab.** MCP is a half-width button under Local server.
- **Fixes.** The chat box's placeholder is no longer cut off. The note's
  selection popup stays on screen and scrolls, and menus are no longer
  see-through over the text. A note's right-click Delete stays armed when the
  pointer moves off it. Tag dots have their colours again.

## 0.9.3

- **Chat, Ask, Edit.** The composer's mode menu has three modes again. Ask sends
  the open note along with your message; Chat no longer does, so it knows only
  what you type (plus recall and any note you attach yourself). Edit changes the
  open note.
- **No more tags on conversations.** Category chips and mode pills are gone, and
  the app no longer guesses a category. A conversation is still given a title.
- **Conversation head.** New and Make note are icons beside the conversation's
  title. A side panel's "Open" button now says "Expand".
- **A right-click menu of its own in notes.** Spelling suggestions (Windows),
  accept or deny one of the AI's changes at a time, and cut, copy and paste. "How
  do I continue from here?" is no longer on it.
- **Accepted words.** An optional tint (off by default) keeps the AI's words in a
  darkened shade of the accent after you accept them.
- **Editor menu.** Split paragraphs lets the AI decide where a paragraph can
  break into more, accepted or denied as a whole; Reasoning order rewrites a
  paragraph details-first (Inductive) or main-point-first (Deductive).
- **Conversations file themselves under a note.** The note open when you send a
  conversation's first message is its home; merely attaching a note no longer
  links it.
- **A conversation is not a note until you say so.** Filing one no longer makes a
  page, and neither does importing a conversation: Make note (the chat's head, or
  right-click on the conversation) does. Documents you import still become notes,
  and pages you already have stay.
- **Conversations in the rail.** The ones under no note lead the list in a folding
  "Noteless conversations" section. Each note shows its two newest, with "more"
  for the rest (Settings, Layout: Off, 2, 4, 8 or All). Drag a conversation onto
  another note, or onto that section to take it out; if it would land behind
  "more", the note opens out. Clicking one opens it in the chat and leaves the
  page you have open where it is.
- **Pins and tags for notes.** Right-click a note to pin it to the top, or to tag
  it: project, work, study, philosophy, opinion, story, dream or personal. Find
  looks through tags too.
- **Markers can be hidden.** A switch in Settings takes away the "made from a
  conversation" mark, the map wording and the small chips beside notes.
- **The chat's conversations are in its head.** A searchable Conversations menu
  replaces the rail down the chat's side and the "Other conversations" bar.
- **Ctrl+Z and Ctrl+Y** undo and redo accepting or denying the AI's changes.
- **Spelling suggestions** are there as the right-click menu opens.
- **After a sudden closure** a reminder says your work was saved. Resume puts the
  windows back and writes out the last thing you typed, and the last exchange in
  the chat, again. It can be switched off.
- **Local server** has its own button on the model page, under Cloud API; Local is
  the built-in model.
- "Slightly mapped out" now reads "outdated map".
- **The Simple layout's chat tab** is no longer blank.
- **Bubik's tidying.** He now offers it when five or more conversations have no
  title, and only proposes new names.
- **A downloads list.** A button in the top bar (and the classic side ribbon)
  shows everything the app is fetching: models, the speech model, voices and the
  engine, each with pause, resume and cancel. A download that was cut off carries
  on from what it had saved.
- **One engine install at a time.** Closing and reopening Settings mid-download
  could start a second install over the first.
- **A smoother map.** It now moves on every frame the display draws, so it no
  longer stutters on screens faster than 60 Hz.
- **The footer's version number** is right again (0.9.2 called itself 0.9.1).

## 0.9.2

- **The whole interface is Rust now.** Every screen was ported from React to
  Leptos (compiled to WASM) in one pass, with the same markup and class names.
  The map's force simulation is hand-rolled in place of d3. Fixed on the way:
  the map's frame loop and resize callbacks outliving the map, and a rail
  closure reading a disposed signal.
- **Notes is the home screen.** The app opens on pages you write; the chat is
  one tab among the others. The model's words are marked and only ever inserted
  into a page, never written over yours, and every finished conversation
  becomes a note once and is not rewritten afterwards.
- **The rest of the notebook.** The chat can be grounded in notes (the note you
  have open is attached automatically; never stored); terms coined from several
  notes are kept as definitions. Ratings and "What am I describing?" no longer
  have screens.
- **The Editor is a menu.** An accent-coloured button in the note's toolbar opens
  a checklist: punctuation, simplify wording, remove repetition, editor notes.
  Rewrite sends one request per paragraph (three at a time) and the changes
  appear in yellow as they arrive. Your original paragraph is saved before the AI
  touches it. **Merge changes** (top of the note) or right-click > Accept changes
  makes the yellow text yours; Editor notes appear as a speech bubble beside the
  paragraph that opens under it. **History** keeps every stage of a paragraph
  (yours, the AI's, your edits of it) and restores any of them. The old Editor and
  Simplify windows are gone; the AI's text is yellow everywhere.
- **Chat modes.** The composer's mode pill (Chat, Edit) replaces the Edit note
  switch. Edit changes the open note; Chat is the conversation. The Ask place is
  gone, and so is Ask mode (a question about a passage is asked from the
  three-dot menu on a selection in a note); conversations carry edit / chat
  labels instead of tags. An "Other conversations" menu sits under the chat.
- **Notes editing, tidied.** Only the words the model *adds* are coloured; what you
  wrote stays yours even when it rewrites the whole paragraph, and what it took
  out is shown struck through in red. Each edit has its own colour, with accept
  and deny beside the paragraph, a Show before / Show after flip under it (and
  one for the whole page), and **Accept all changes** at the top. Selecting words
  shows a small bar (bold, underline, highlight, three dots) instead of opening
  the questions at once; the three dots open them over the selected words, with
  the first two questions editable in Settings. Continue is an arrow after the
  last word of a paragraph, and "How do I continue from here?" is in the
  right-click menu. The Notes list is one flat list, and a deleted note shows
  a draining bar for the time left to restore it.
- **Chat box.** The send button no longer animates, the dictate button is a plain
  mic that turns red while it records, and the mode menu is smaller. Dragging the
  chat to a side no longer puts the Map where the Notes were.
- **Outputs.** Make is now Outputs: a shelf of books, with "Create new" first.
- **The Notes list.** Notes only: conversations about a note are child rows under
  it, one filter bubble replaces the sort buttons, every row has the same
  right-click menu (Rename first), "Not read yet", ratings and categories are gone,
  and a note with no words is previewed by its conversation.
- **Notes look after themselves.** Empty notes are deleted when the app closes;
  an unnamed note is titled by the model after a quiet minute (Settings can turn
  it off); the Read button became **Map ideas** in the Map place.
- **The map is made from notes.** Mapping a note reads its words (through a hidden
  source log per note); conversations are no longer read on their own. Each note
  says how mapped out it is: mapped out, mostly, partly, slightly, or not.
- **Main ideas.** A curated idea with no quote of its own, held over the ideas
  that sparked it. You make them, or the model proposes groupings and you
  accept. They are never merged, re-read or archived by the pipeline, and show
  on the map as larger hubs with arrowed edges.
- **Better repeat and contradiction catching.** Reconcile gained a policy that
  needs two judges to agree before the map changes, a Review pane (a two-pane
  triage with keyboard control and undo after a merge), and an NLI judge.
- **Ask and Make share one layout.** Preset chips, a centred thread, a docked
  composer and a collapsible side panel. The marks for imported, short and
  made-without-a-model conversations are one component.
- **Faster.** Optimised dependencies in dev builds, LTO in release, SQLite
  pragmas, cached statements on hot reads, new indexes and more lazily loaded
  panels.
- **One map shape.** Forest, Sunflower, Neuron and Galaxy were removed rather
  than archived. An old settings file with `map_style` still loads.
- **Small things.** Text selection takes the accent colour everywhere; the
  Windows icon puts the 256px image first.

## 0.9.1

- **The helper reads a conversation back word for word.**
- **Recall highlights are back** in replies inside archived conversations.
- **One map shape, for now.** Every arrangement but Classic was archived.

## 0.9.0

- **Categories replace tags.** A conversation is filed under many categories,
  with model-composed subtags the map groups by. The rail filters and searches
  by category, and flags a conversation that likely repeats an earlier one.
- **The conversations rail was rebuilt**, with a crash notice and label
  handling.
- **Choose an engine flavour** among the installed ones in the Models panel.
- **Helper:** bulk actions, and a folder banner above the chat.
- **The chat drops text the model echoed back** from your own message.
- **Fixed:** the first-run tour's timing, and the cloud model picker after an
  API key is saved.
- **MIT licence.**

## 0.8.0

- **An MCP server, so any agent can read and add to the map.** Run `aigraph
  --mcp` and an outside agent — Claude Desktop, Claude Code, Cursor, VS Code —
  talks to the same notes you do, over stdin/stdout with no window and no
  model loaded. Anything an agent adds lands the way an import does: waiting
  for you to read it. What becomes an idea is still your call.
- **Export the whole app as an Obsidian vault.** One markdown note per
  conversation and per idea, plus an index, linked with `[[wikilinks]]` and
  named so Logseq, Joplin and the rest read it too.
- **Bubik's talks live in their own place.** What you say to the helper is no
  longer filed with your real work — it keeps a section in the rail under his
  name, and nothing reads it for ideas.
- **Remembered without asking.** A conversation's subject shows before its
  ideas do, recent sessions come back under their own heading, and a repeated
  passage is caught and pointed out instead of being filed twice.
- **First-run gets a guide.** A walkthrough on first launch, a mascot, and an
  empty state that says what to do when the map has no ideas yet.
- **Faster at the same job.** Database indexes on the tables the list and the
  map read every time mean conversation-scoped lookups stop scanning
  everything, and the embedded model and detection work leaner.

## 0.7.0

- **Drop anything on the window to import it.** A note, a folder, an Obsidian
  vault, a ChatGPT or Claude.ai export, a Google Takeout zip or Claude Code's
  logs. Each import is kept as a batch that can be moved to a folder whole.
- **Bubik, the in-app helper.** Ask the tree at the top left about the app.
  It suggests actions as cards, does nothing until one is pressed, and can
  undo what it did.
- **See a conversation's branches.** A map at the top right of the chat lists
  every fork and switches between them.
- **Set up CUDA on Linux with one button.** With an Nvidia card and no
  toolkit, the app installs the CUDA toolkit and cmake (asking for your
  password) and builds llama.cpp for your card.
- **The app's own model runs faster.** The KV cache is stored as q8_0 by
  default, which halves its memory, and repeated instructions are read from
  the cache instead of again. Speculative decoding with a small draft model
  can be switched on.
- **Ollama keeps the model loaded for 30 minutes** instead of five, and gets
  the same context size on every request, so it no longer reloads mid-session.

## 0.6.7

- **Settling a contradiction says what the conflict is.** The settling view
  asks for a paragraph, not a line — what each side claims, where exactly
  they collide, and the words each was said in — and keeps it.
- **Add a note to a claim instead of rewriting it.** What settling adds is
  kept beside the idea and shown in brackets wherever it is listed.
- **Answer a message that never got one.** A reply that failed can be
  written for that turn alone, with everything said after it left in place.
- **Export a book as a printed PDF**, with a title page, contents and page
  numbers, and a subtitle and author to put on it.
- **Switching models keeps the conversation.** It used to file what was on
  screen and clear the window mid-reply.
- **Read any answer aloud**, with the voice downloading on first use and the
  progress shown.
- **The map draws ties and bridges better.** A bridge sits between the two
  claims it reconciles, ties take a colour nothing else uses, and the legend
  lists the biggest subjects first.
- **Recall numbers stay out of replies.** A model that wrote "echoes [633]"
  into its prose had it left there; now it is stripped.
- **A provider that refuses the reasoning switch is asked without it**
  rather than failing every message.

## 0.6.6

- **Ask a folder anything.** A new Ask tab answers questions from what a
  folder's conversations said, or from every folder at once.
- **Write a book (beta).** The Book tab turns a folder's ideas into a book in
  your own voice: an outline you edit first, then a chapter at a time, saved
  as you go so it can be written over days.
- **A welcome on first open** asks for a model before anything else and says
  which to pick.
- **Pick an OpenRouter route**, or let the router rank providers, and see
  what has been spent per model.
- **Watch a read as it runs.** The wire log shows what is coming back from
  the model, as it arrives.
- **The queue, models and settings screens are reworked**, and the bin is
  sorted into sections.

## 0.6.5

- **Edit a definition.** Each definition has a pencil beside its bin button
  to reword the term or what it means. An edited definition is kept as
  written when the conversation is read again.
- **Archived and the bin sit beside the Read button.** Archived is its own
  window, and the bin is sorted into Conversations, Ideas, Outputs and
  Messages.
- **Deleted messages go to the bin**, whether deleted or rewound past.
- **Pick several things in the bin**, and restore or delete them together.
  Deleting anything for good asks three times, and Enter answers none of them.
- **Correlations on the map are off by default.** Turn them on in
  Settings › Map.
- **One node per idea.** An idea said twice is drawn once, and a repeat is
  caught before it is saved.
- **A node answers a click at every zoom**, and letting go of it keeps the
  view where it is.
- **Have AI write an instruction from an example** on the Make tab.

## 0.6.4

- **The conversations rail's arrow sits on the rail's edge again.** It had
  been left inside the rail since the rail got wider.

## 0.6.3

- **A new chat starts clean.** New and Done go back to the screen the app
  opens on. Nothing about the conversation just filed is shown any more: no
  "Filed" card, no "Waiting to be read", no Read it back button, and no
  waiting count in the status bar.
- **Write without a model.** A message sent before a model is picked waits
  in the chat, survives a restart, and goes out once there is one.
- **Read any message aloud.** Every message has a speaker button on hover.
- **Calls read replies aloud** in the downloaded voice when it is
  installed, and the app no longer hears its own voice as an interruption.
- **Models that need reasoning get it.** One that refuses to answer with
  reasoning off is asked again with it on, and that is remembered.
- **Read an unread conversation from its file**, with the Read for ideas
  button where its ideas would be.
- **Fewer, better correlations on the map.** A correlation now has to be
  mutual and stand out from how close each idea is to the rest.
- **Relation lines cross less.** They curve away from each other on the
  map.
- **Chat suggestions can be turned off** from the suggestion itself, and
  back on in Settings › Conversation.

## 0.6.2

- **Correlations show on the map.** Ideas that are close in meaning are
  joined by green dotted lines, found the same way recall finds earlier
  ideas in the chat. The old correlation lines needed a model to judge each
  pair, and almost never appeared.
- **Unread conversations come first.** On the Think tab, conversations not
  yet read for ideas sit in their own "Not read yet" section at the top of
  the list, each with a Read button that reads just that one. The Make tab
  lists them in their own group too.
- **The Archived count counts conversations.** The digest window added every
  archived idea to the number on its Archived tab.
- **Remake a reply.** A button under the latest answer asks the same thing
  again and replaces the answer.
- **Write a Make prompt from an example.** In Settings, under Prompts, paste
  text that reads the way you want, list what it must never do, and the
  model writes the instruction.
- **Brief mode answers every point.** A long message with several points
  gets each one answered briefly, instead of a few sentences overall.
- The version number is shown at the bottom right.

## 0.6.1

- **The recall card shows the whole quote.** The text around the words an
  idea came from could fill the card and push the highlighted words out of
  sight. The text on either side is now cut to about a line, so the quote is
  always shown whole.
- **The recall card links to its conversation.** Click the conversation's
  name on the card to open it at the words the idea came from.
- The release build passes its checks again: 0.6.0 failed the formatting
  and lint steps.

## 0.6.0

### Nothing you type is lost

A conversation used to live only in memory until it was filed, and a crash,
a killed process or a power cut lost all of it. Now every message is written
to disk the moment it is sent, before the model is asked anything, and the
conversation is written again every time it changes. What is typed and not
yet sent is saved as it is typed. Each write is flushed to the disk and
swapped in whole, so a crash mid-write leaves the previous copy intact.

If the app stops without filing a conversation, the next launch files it and
offers to continue it. A message that was sent but never answered goes back
into the box. The on-disk copies live in `journal/` in the app's data folder
and are never deleted: a filed conversation's copy moves to `journal/filed/`.

### Recall that answers what was just said

- The earlier ideas handed to the chat are now chosen for every message,
  from what that message says. They used to be chosen once, from the opening
  line, so after a restart they were whatever sat closest to "hi".
- Only the sentence that makes the connection is highlighted, not the whole
  paragraph around it.
- The hover card shows the words the idea was taken from, in focus, with
  the text around it readable. It used to open with nothing in focus for
  ideas merged or re-read since.
- The model the recall uses is loaded in the background at launch, so the
  first message does not wait for it.

### New

- **Definitions.** A tab of what you have said your words mean — "by freedom
  I mean…" — found when a conversation is read back, with the words you said
  it in.
- **Also answer.** Extra ways for the chat to answer, under How it responds:
  brief, plain words, with examples, analogies, step by step, or ending with
  a question. Any number at once.
- **A question under Call mode.** Every second new chat, one question about
  how the AI is behaving — "Is the AI being too agreeable?" — with the fix a
  click away.
- **Cost of the last read** in the status bar, as the provider reported it: a
  price from OpenRouter, token counts elsewhere.
- **Generation timing**, an optional line under each reply saying where the
  time went.

### Fixed

- The Read button stays in place, and no longer offers to read a
  conversation that was already deleted or set aside.
- Archived conversations and ideas can be moved to the trash bin from the
  waiting-to-be-read page, one at a time or all at once.
- Confirming a delete no longer dims and blurs the chat behind it.

## 0.5.1

- **The Windows installers start again.** They shipped only the program, not
  the speech libraries it loads at startup, so a fresh install stopped at
  once with "sherpa-onnx-c-api.dll was not found". The installers now carry
  those libraries beside the program.

## 0.5.0

### The map, drawn as one picture

Every arrangement is now laid out once, in map units, and drawn under a
single zoom — trees, roots, grass, petals and the gaps between them all grow
and shrink together. Before, each piece was rebuilt in screen pixels with its
own size limits, so spacing never showed once a map was framed and petals
drifted off their flowers. What is drawn, what answers to the pointer and
what the spacing setting moves are now the same shapes.

- **Forest.** Each tree has a real root system: a few roots leave the trunk
  and divide into the roots that end at its ideas, and none cross. Relation
  lines run in lanes under the deepest roots instead of over the grass and
  through other trees. A tree's size says how much came out of its
  conversation — a seed, a sprout, a sapling, a young tree, a full-grown one —
  and conversations nothing came out of yet are seeds on the ground. Pointing
  at a tree lights the tree, not a disc laid over it.
- **Secret woodland.** A hidden forest setting, beside the galaxy's: each
  conversation grows its own species — acacia, baobab, oak, birch or fir.
- **Sunflower.** The ideas are the flower's petals, attached under its disc.
  Titles sit above the heads. Pollen is a loose stream of grains on the wind,
  not a line. A flower can be picked up by its stem and carried along the
  ground.
- **Galaxy.** No more decorative planets that looked like nodes, and no grey
  spots on the suns or smudges on the worlds.
- **Neuron.** Ideas sit close to their conversation, and spacing moves each
  conversation and its ideas apart as a whole.
- **Simplified.** A new arrangement: each conversation with its ideas on a
  ring around it, set out in rows, titles above.
- Spacing now changes the gap between trees, flowers and systems; the things
  either side of it keep their size.
- Contradictions can be pointed at and settled at any zoom. A hovered title
  shrinks as a whole when zoomed out instead of squashing into a column.
- Switching tabs or arrangements no longer freezes the app: the map stops
  drawing while it is off screen, and settles its layout over a few frames
  rather than in one blocking pass.

### Reading documents in

The Think tab's **Import** reads a finished document back into ideas, filed
in the folder you are in. PDFs are read through a model that accepts
documents — Claude, or one routed through OpenRouter — and a model that
cannot is said to be unable rather than failing in its own words. Imports
read as documents in their file, not as transcripts. Learning mode itself is
parked; see TODO.md.

### Answering the notes on a whole conversation

The AI's notes on a conversation can be answered, typed or spoken, and the
reply is kept with the conversation.

### Folders, outputs and clutter

- A folder can be merged into another; nothing is destroyed. A new folder can
  be made from the Move dialog.
- Outputs can be archived, renamed in place and asked again as a fresh
  output. Several passages can be pointed at before an instruction, and an
  output whose sources were archived or binned offers to bring them back.
- Conversations that yielded nothing wait in their own drawer, and can be
  cleared in one go. Likely repeats — the same thinking said twice — are
  pointed out in the rail and the Ideas list.
- A folder's map only links nodes that are actually on it.

### A CUDA engine on Linux

llama.cpp ships no prebuilt CUDA server for Linux. Where the CUDA toolkit is
installed, the app now builds one from the tagged source instead of leaving
the option off.

### Check passes again

The speech libraries are downloaded into the user cache, not the build
directory, so the CI cache restored a build that could not link them. They
are cached together now.

## 0.4.0

### A trash bin, so a delete can be taken back

Deleting a conversation, an idea or an output used to destroy it outright —
which is how a click in the wrong list took real thinking with it. Every
delete now moves the whole record into a bin instead: the conversation with
its turns, its evidence and every idea it was the only supporter of, an idea
with its quotes and its links, an output with its text. The bin sits beside
the archive toggle in the Ideas tab; each entry can be put back exactly where
it was — under its own id where that is still free, re-pointed where new work
has taken it — and emptying the bin is the only delete that cannot be undone,
so it is the only one that asks twice.

### Deleting from the archive deleted the current conversations

The Ideas list only carries ideas kept alive by a conversation that is not
archived — archiving a conversation puts what came out of it out of view — so
a row that gave an idea whose conversation had not reached the list a home
still had to exist. But it ran in both views and knew nothing of the archive:
in the archive view it handed the whole current list a home, the archive
filled with conversations that were not archived, and deleting from the
archive deleted those. The fallback row belongs to the current view only, and
an idea whose first saying was archived now hangs under the conversation that
still keeps it rather than dragging the archived one back into view. The
archive view lists the archived conversations themselves, so what it shows is
what deleting from it deletes.

### The digest button works after stopping a digest

Pressing Stop asked the reading to end between conversations, and the drain
did stop — but the snapshot that told the screen a stop was pending was
cleared without anything saying so. The button read `stopping` off that last
snapshot and stayed disabled for the life of the app: every press after a
stopped digest did nothing, and the queue sat there unread, which is where
"the ideas never showed up" ended too — the conversations were never read at
all. The screen is told now, at the moment the flags actually clear, and the
button only holds itself disabled while a read is genuinely in flight.

### Ideas arrive as they are read

A digest of several conversations said nothing to the Ideas tab and the map
until the whole queue was done. Each conversation's ideas are announced the
moment they are folded in, so an hour-long digest fills in as it goes instead
of arriving all at once at the end.

### The app remembers which folder it was in

The folder being worked in lived only in memory, so every restart opened
Root — and because everything on screen is scoped to one folder, the ideas,
the map, the Make picker and the digest all looked like they had vanished
until the folder was picked again. The folder is remembered now, in the
settings file, and the app opens where it was left.

### A check that answers, in the model settings

A model list says what a server *has*; only an answer says a model works.
Every provider section — cloud and local — now has "Test it" beside the
current pick: one tiny request, through that provider, to that model, and the
result with the round trip in seconds beside it. An OpenRouter id that key
cannot route, a listed-but-not-loaded LM Studio model, a name the CLI does
not recognise — all of them now say so here instead of three screens later.

### The OpenRouter picker can be chosen by

OpenRouter's plain listing carries ids and nothing else, which made three
hundred models a wall to scroll. The tab now reads the catalogue, which has
the facts, and puts the choosing in front of the list: a provider dropdown
(anthropic, openai, google, and the rest), a sort (newest, cheapest, biggest
window, name), and filters for free-only, a price ceiling and a minimum
context. Each row shows what it costs per million tokens and how much it can
hold. The whole Cloud API section is drawn tighter to match — the key row and
the saved keys on one line, the rows at a list's height rather than a page's.

### The Make tab's chat has its own column, on the right

The thread and its composer sat at the bottom of the instructions' container.
They have a container of their own now, last in the row: instructions on the
left, the material beside them, and the asking at the right edge, scrolling
itself so a long answer never pushes the composer away.

### The Make tab's model can export files

One command, deliberately. The Make tab now tells the model it may end a
reply with `::export <format> <file name>` — format one of pdf, docx (Word /
LibreOffice Writer), pptx (slides) or md — and the app executes that line
itself, with the same exporters the Save button uses, into the app's `made`
folder. Nothing the model says is ever executed; the command is one line,
parsed off the end of a reply, and it runs only here. The files are named
under the answer that asked for them, and open with whatever the system opens
PDFs and decks with. The document chat on the outputs page has the same
command.

### Outputs look like their documents

The outputs page is a wall of titles and summaries, which is the one thing it
could not be: a list of what something says, when the question is "which one
was it?". It is a grid of miniatures now — a document as its opening page, a
deck as its first slides — with the name, the kind and the date under each,
the way a folder of pictures is laid out. The archive card in the Make thread
carries the same miniature.

### Settling a contradiction, tightened

The two claims stand next to each other, neither in the default's seat. Each
carries a pencil and a bin at its foot: the pencil rewords one of them, saved
as a revision; hover the bin and that claim crosses itself out while it is
still a hover, and the press that follows drops it. The clash is one message
now, with the answer written into a small box under it — or spoken into it,
by way of the mic at the box's edge.

### A doubt is a conversation now

The AI's note on an idea was a verdict with a button under it. Each doubt is
its own small chat instead: the note, the replies made under it, and a box
that is simply there — "answer this" greyed out in it, the way a typebox says
what it is for. The notes and their chats sit at the foot of the idea's page,
after the claim, the quotes, the reading and the tensions, rather than crowded
in among them. The "Answer this dispute" button on the map has gone with the
old shape.

### Settled contradictions can be unsettled

Settling a contradiction was a permanent act. It still is a decision — but
the decisions get revised, so a settled one is now listed on the idea's file,
quieter, with "Settle it again" underneath.

The settling window says why the two clash — asking the model, once, when
the link was drawn without a reason — and asks how both can stand, in a box
that is the default answer. What is written there is kept on the link and
shown on the idea's file under the settled pair. "Both stand" still closes
one without a word, for the pair that was never really in tension.

### An output looks like what it will be

A PDF or Word output opens as pages in a small viewer of its own, a deck as
its slides — the same slides the saved file will have — and markdown as its
text, readable or editable by hand. Beside it is a chat that changes it.
Select any passage and add it to the chat, as many as you like, and the
instruction goes with all of them attached.

### Also

- The galaxy stops turning while anything on it is pointed at. Holding only
  the one under the pointer still pulled it off its ring, and nodes came away
  snagged and bunched.
- "Use everything again" is gone from the Make tab; "Select all" does the same.
- Opening or closing the model picker no longer throws the conversation
  away. It restarted the conversation every time, even with the same model
  still chosen, while the screen went on showing it — so the next reply was
  filed on its own, with nothing of what was said to take an idea from. A
  real change of model files the conversation first, and a reply that lands
  after that is not added to a conversation that never asked for it.
- A model that will not answer with reasoning off says so plainly, with a
  button beside the error that switches reasoning on and sends the message
  again — in the chat and on the Make tab — instead of a trip to Settings.
- An idea node answers a click at any zoom. A door that opened only when its
  label happened to be drawn was a door that mostly did not open.
- The node being pointed at holds still: highlighted, it used to keep moving
  in the background while the highlight sat where it had been.
- A setting to lock the map's nodes, so an arrangement stays exactly as
  drawn. It is on the map's own arrangement panel, and in Settings.
- Right-click menus render through a portal and are placed from their own
  measured size, so one opened near an edge no longer lands cropped outside
  the app.
- An Obsidian vault can be read: pick a folder, and each markdown note
  becomes a conversation, its frontmatter left behind.
- An output opens as a spread now — the document on the left, the editing of
  it on the right.
- The forest's taproots are one clean tapering shape, not two wandering
  forks; they read as roots again.
- A reply shown in part ends at its own paragraph or sentence instead of
  cutting into the next one, and a quote's context stops at the blank line
  that ends the quote's paragraph rather than trailing the next paragraph's
  opening words.
- A `[[open:…]]` marker that arrived at the start of a later paragraph, not
  the start of the reply, is acted on and removed instead of typing itself
  out mid-answer.
- The advanced layout's Make panel reads in order again: what the model
  reads, then what it is made from, then the asking — the picker had been
  pinned underneath the composer at the bottom of the panel.
- "This is what will be sent" is gone from the Make instruction preview.

## 0.3.0

### The margin notes can be answered

An idea's notes were a verdict: the model said "no measurement is offered"
and there was nothing to do about it. Every doubt now carries a box with a
microphone beside it, and so does the question in your own voice underneath
them — "why would this be so" was the one thing on the page addressed to
the reader with nowhere to reply.

An answer is not filed as an idea. Every idea in this app owes its existence
to words it can quote from a transcript, and a paragraph typed into a box has
none, so it becomes a **moon** instead: a smaller node held by the claim it
defends, which is held by the conversation that produced it. Answering works
from the map as well as from the idea's own file — clicking a doubt on the
map opens the file with that box already waiting.

### Make can ask for a shape

An instruction on the Make tab now carries a format — Markdown, PDF, Word or
slides — chosen beside its wording in Settings and shown on the button that
sends it. The format reaches the model, not just the file writer: a deck and
an essay are not the same text in two wrappers, and asking for one and
wrapping the other gets you an essay cut into slides.

Pressing an instruction opens its wording first, editable, before anything is
sent. What a button asks for is the thing most worth arguing with, and the
only way to read it used to be opening Settings in another tab.

### Also

- An idea's file leads with the words it rests on, shown with the sentences
  either side of them, and says which conversation they were said in. Clicking
  a quote goes there and pulses it rather than opening a transcript at the top.
- Which notes an idea shows follows the stance the chat is set to: pushing back
  keeps the doubts, laying it out keeps the summary, and the default keeps both.
  "Just organize" is now "Lay it out".
- Opening an idea no longer spends a model call. "Read it back" generated a
  reading whenever none was cached, including on every open.
- A conversation's file scrolls in two columns, so pointing at an extracted
  idea moves the transcript without moving the list you are pointing at.
- The map's Fit button was underneath the arrangement chip, invisible and
  unclickable. It is an icon now, with zoom in and out beside it, down the
  right edge.
- A hovered node's title is set wide enough to read instead of being wrapped
  into four short lines and then cut off.
- Pulled back past the zoom where anything is legible, hovering stops raising
  cards about nodes you cannot see. Clicking still works.
- The `[[open:…]]` marker that lets a reply open a tab no longer appears on
  screen while an answer streams, and no longer reaches the stored transcript.
- Ticking a conversation on the Make tab now shows its ideas as ticked, which
  they always were. Deselecting everything says so instead of claiming the
  whole folder.
- Explanations in Settings sit in the heading they explain rather than under
  the group of controls below it.

## 0.2.0

The first release with a Linux download. There was never one before: the
prebuilt onnxruntime the speech model pulls in is compiled against glibc 2.38,
the release ran on Ubuntu 22.04 with glibc 2.35, and the build failed at the
linker every time — with an exit code that read like a failing test. Building
on 24.04 fixes it. Linux needs glibc 2.38 or newer (Ubuntu 24.04, Debian 13,
Fedora 39 and later); that floor was always set by onnxruntime rather than by
the choice of builder.

### A folder can become a book

There is a Conversations tab now, showing everything said in the folder you
are in and nothing from any other. From it, **Turn this into…** sets the whole
folder as a book: a contents page listing every idea under its subject, the
ideas themselves with the reasoning and the words they came from set as dated
quotations, and a conclusion. As a typeset PDF, or as Markdown.

The opening and the conclusion are written by the model from the ideas. They
are the only prose in the app that is not something you said or a reading of
something you said, and both say so on the page. Without a model loaded the
book still exports, without those two sections.

Noto Serif is bundled for it, so a Polish or Spanish book keeps its diacritics
on any machine.

### Also

- The language setting reaches the app's own tabs and buttons, not just the
  model — partly; screens not yet translated stay in English.
- Talking over the model in a call interrupts it: reading stops, the reply is
  discarded, and what you said joins the message that prompted it.
- Closing the window stops the local model before the window goes, and says so
  if it cannot, instead of leaving it holding memory.
- Ideas are titled with a statement of the idea rather than a label for its
  topic.
- A quote that verifies except for one substituted word keeps the idea, using
  the longest run that really was said, rather than discarding the thought.

## 0.1.0 — first public release

The app was called Idea Graph while it was being built. It is AIgraph now.
Data from an existing install is carried across on first run; the old copy is
left where it was rather than moved, so going back is possible.

### What it does

- Talk to a model, press Done, and the ideas in what you said become a map.
- Every idea carries a verbatim quote, located by exact search in your own
  words. An idea whose quote cannot be found is discarded rather than shown,
  and the drop rate is on screen.
- The same thought said twice becomes one idea, rewritten to the more nuanced
  wording, keeping both quotes and a one-click undo.
- Folders scope the map, the ideas, the conversations, and what the chat may
  recall.
- Runs a model itself — weights and engine downloaded on request — or uses LM
  Studio, Ollama, or a cloud API.
- Dictation into the composer, and a call mode that answers as you speak.
- Writes in the language you think in.

### Known limits

- **macOS is untested.** It should build; nobody has run it.
- **CUDA is not offered on Linux.** The GPU build is Vulkan, which works across
  AMD, Nvidia and Intel and is about twenty per cent slower than CUDA on an
  Nvidia card. llama.cpp publishes no prebuilt CUDA archive for Linux, so
  offering it would mean building from source. A CUDA `llama-server` already on
  your PATH is preferred over the bundled one.
- **Extraction is slow on a local model.** Reading a long conversation back is
  a few thousand tokens of generation; on a 12 GB card that is a couple of
  minutes. It runs in the background and you can keep working.
- **Quantised models write imperfect prose in some languages.** The 1-bit
  build used by default gets Polish grammar wrong here and there. A
  higher-fidelity model fixes it.
