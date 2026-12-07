// A stand-in backend for looking at the Rust interface in a plain browser.
//
// Only loaded by the dev server, and only when the page is not inside Tauri:
// the real window has `__TAURI_INTERNALS__` and this file is never touched.
// It answers the commands the ported surfaces ask with a little made-up data,
// so a screen can be opened and clicked through without building the app.

type Args = Record<string, unknown>;

const iso = (daysAgo: number) => new Date(Date.now() - daysAgo * 86_400_000).toISOString();

const session = (id: number, title: string, over: Args = {}) => ({
  id,
  started_at: iso(id),
  ended_at: iso(id),
  md_path: null,
  model: "local/model",
  extract_state: "done",
  turn_count: 4,
  idea_count: 2,
  tags: ["work"],
  opening: "I keep thinking that rest is part of the work.\nNot a break from it.",
  title,
  category: "",
  subtags: [],
  uid: `u${id}`,
  archived: false,
  folder_id: 1,
  last_opened_at: null,
  reread_queued: false,
  digested_turns: 4,
  text_chars: 900,
  kind: "chat",
  note_id: null as number | null,
  ...over,
});

// The conversations the Notes list joins to its notes (`source_session_id`).
const sessions = [
  session(9, "On rest"),
  session(10, "Habits", { idea_count: 0 }),
  session(11, "What the Tuesday review is for"),
  session(12, "Why I stopped planning", { turn_count: 2 }),
  session(13, "A walk without the phone", { turn_count: 6 }),
];

// A mapped note has a hidden source session, titled by the note. It is listed
// only when asked for (`kinds: "note" | "all"`), never as a conversation.
const noteLogs = [session(30, "Reading list", { kind: "note", note_id: 3, turn_count: 2, idea_count: 1 })];

const state = {
  folders: [
    { id: 1, name: "Root", session_count: 3 },
    { id: 2, name: "Work", session_count: 5 },
    { id: 3, name: "Stories", session_count: 1 },
  ],
  trash: [
    { id: 1, kind: "session", label: "On rest", detail: "4 turns, 2 ideas", deleted_at: iso(1) },
    { id: 3, kind: "idea", label: "Rest is work", detail: "", deleted_at: iso(3) },
  ] as { id: number; kind: string; label: string; detail: string; deleted_at: string }[],
  definitions: [
    { id: 1, term: "Discipline", definition: "Doing it on the days you don't want to.", quote: "by discipline I mean doing it on the days you don't want to", session_id: 9, started_at: iso(5), session_title: "On rest", origin: "said", note_ids: [] as number[] },
    { id: 2, term: "Freedom", definition: "Choosing your own constraints.", quote: "freedom is choosing your own constraints", session_id: 9, started_at: iso(6), session_title: "On rest", origin: "said", note_ids: [] as number[] },
    { id: 3, term: "discipline", definition: "A habit that survives a bad mood.", quote: "a habit that survives a bad mood", session_id: 10, started_at: iso(2), session_title: "Habits", origin: "said", note_ids: [] as number[] },
  ],
  // What waits to be read: notes' source sessions, titled by the note.
  pending: [
    session(20, "", { kind: "note", note_id: 1, extract_state: "pending", idea_count: 0 }),
    session(21, "Why I stopped planning", { kind: "note", note_id: 5, extract_state: "pending", idea_count: 0 }),
    session(22, "Read me again", { kind: "note", note_id: 6, reread_queued: true }),
  ],
  review: [
    { id: 1, idea_a: 5, idea_b: 6, claim_a: "Rest is part of the work.", claim_b: "Resting is a kind of working.", title_a: "Rest is work", title_b: "", kind: "duplicate", confidence: 0.82, reason: "Both say rest belongs to work.", merged_claim: null, votes: JSON.stringify([{ judge: "llm", verdict: "duplicate", confidence: 0.8 }, { judge: "nli", verdict: "entails", confidence: 0 }]), created_at: iso(1) },
    { id: 2, idea_a: 5, idea_b: 7, claim_a: "Rest is part of the work.", claim_b: "Only output counts.", title_a: "Rest is work", title_b: "Output only", kind: "contradicts", confidence: 0.6, reason: null, merged_claim: null, votes: "[]", created_at: iso(1) },
  ],
};

const turns = [
  {
    id: 1,
    role: "user",
    digest: null,
    segments: [
      { text: "I keep thinking that ", idea_id: null, claim: null, title: null, reasoning: null, tag: null, paragraph_start: true },
      { text: "rest is part of the work", idea_id: 5, claim: "Rest is part of the work.", title: "Rest is work", reasoning: "Stated as a belief, not a mood.", tag: "work", paragraph_start: false },
      { text: ", not a break from it. And by discipline I mean doing it on the days you don't want to.", idea_id: null, claim: null, title: null, reasoning: null, tag: null, paragraph_start: false },
      { text: "A second paragraph, to be numbered.", idea_id: null, claim: null, title: null, reasoning: null, tag: null, paragraph_start: true },
    ],
  },
  {
    id: 2,
    role: "assistant",
    digest: "Agrees, and asks what counts as rest.",
    segments: [{ text: "That **fits** what you said before. What counts as rest for you?", idea_id: null, claim: null, title: null, reasoning: null, tag: null, paragraph_start: true }],
  },
];

// The app's opening moves: what the last run left behind, and the folder as
// it stands. Empty rather than absent, so the pages that read a list or a
// count render their "nothing yet" state instead of an error.
const packed = { conversations: 2, dropped: 0, shortened: 0, characters: 1840, titles: ["On rest", "Habits"] };

// Notes. A body is the sanitised HTML subset the backend keeps: p, h1-h3,
// blockquote, em, strong, br, and span.ai around what a model wrote.
type MockNote = {
  id: number;
  folder_id: number;
  title: string;
  body: string;
  source_session_id: number | null;
  quality: number | null;
  quality_why: string;
  archived: boolean;
  created_at: string;
  updated_at: string;
  // A conversation's page that was never asked for: the list leaves it out.
  hidden?: boolean;
  pinned?: boolean;
  tag?: string;
};

const mockNote = (id: number, title: string, body: string, over: Partial<MockNote> = {}): MockNote => ({
  id,
  folder_id: 1,
  title,
  body,
  source_session_id: null,
  quality: null,
  quality_why: "",
  archived: false,
  created_at: iso(id),
  updated_at: iso(id / 4),
  ...over,
});

const notes: MockNote[] = [
  mockNote(1, "", "<p>Ideas for the Tuesday review: keep it to twenty minutes, one decision per item, and nobody presents slides.</p>"),
  mockNote(
    2,
    "On rest",
    '<p><span class="ai">You said rest is part of the work, not a break from it. Later you described discipline as doing it on the days you do not want to.</span></p>' +
      '<p><span class="ai">The two sit together: rest is what makes the discipline last.</span></p>' +
      "<p>My own addition: I should plan the rest days the way I plan the hard ones.</p>",
    { source_session_id: 9, quality: 0.82, quality_why: "Clear claims, each said more than once." },
  ),
  mockNote(
    4,
    "Habits",
    "<p>You asked whether a habit survives a bad mood. It does, if it was small enough to do on the worst day.</p>",
    { source_session_id: 10, updated_at: iso(2) },
  ),
  mockNote(
    3,
    "Reading list",
    "<h2>This autumn</h2><p>Start with <em>The Overstory</em>, then something short. <strong>Finish</strong> one before buying the next.</p>",
  ),
  // A hidden page from before conversations stopped becoming notes. The other
  // two conversations (12 and 13) have none.
  mockNote(51, "What the Tuesday review is for", '<p><span class="ai">A made-up page.</span></p>', { source_session_id: 11, hidden: true }),
];
// Which conversation is filed under which note. Note 1 has four, so two wait
// behind "more"; the walk is filed under none.
const links: { note_id: number; session_id: number }[] = [
  { note_id: 1, session_id: 9 },
  { note_id: 1, session_id: 10 },
  { note_id: 1, session_id: 11 },
  { note_id: 1, session_id: 12 },
  { note_id: 3, session_id: 10 },
];
let nextNote = 5;
let nextTrash = 100;
let nextVersion = 1;
let nextComment = 1;
const versions: { id: number; note_id: number; pid: string; kind: string; html: string; created_at: string }[] = [];
const comments: { id: number; note_id: number; pid: string; text: string; created_at: string }[] = [];
let chatNotes: number[] = [];

const plainText = (html: string) => new DOMParser().parseFromString(html.replace(/<\/(p|h[1-3]|blockquote)>/g, " "), "text/html").body.textContent ?? "";
// How much of each note is on the map. A note with words and no entry here has
// not been mapped; one with none of the person's words has no label.
const mapped: Record<number, string> = { 2: "mapped", 4: "partly" };
const mapState = (n: MockNote) => {
  const words = plainText(n.body).trim();
  return words ? (mapped[n.id] ?? "none") : "empty";
};
const noteSummary = (n: MockNote) => {
  const text = plainText(n.body).replace(/\s+/g, " ").trim();
  return {
    id: n.id,
    folder_id: n.folder_id,
    title: n.title,
    preview: text.slice(0, 160),
    source_session_id: n.source_session_id,
    quality: n.quality,
    quality_why: n.quality_why,
    words: text ? text.split(" ").length : 0,
    archived: n.archived,
    updated_at: n.updated_at,
    map_state: mapState(n),
    hidden: Boolean(n.hidden),
    pinned: Boolean(n.pinned),
    tag: n.tag ?? "",
  };
};
const findNote = (id: unknown) => {
  const n = notes.find((n) => n.id === id);
  if (!n) throw `no note ${String(id)}`;
  return n;
};
const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

// Ideas, and the hierarchy over them. An extracted idea carries the quote it
// came from; a main idea has none, only the ideas that sparked it. The links are
// kept as (parent, child) pairs and read out per idea, the way the backend sends
// `parents` and `children`.
type MockIdea = {
  id: number;
  claim: string;
  title: string;
  tag: string;
  kind: "extracted" | "main";
  made_by: "model" | "person";
  folder_id: number;
  quality: number | null;
  quality_why: string;
  session_id: number;
  quote: string;
};

const mockIdea = (id: number, title: string, claim: string, tag: string, session_id: number, quote: string, over: Partial<MockIdea> = {}): MockIdea => ({
  id,
  claim,
  title,
  tag,
  kind: "extracted",
  made_by: "model",
  folder_id: 1,
  quality: null,
  quality_why: "",
  session_id,
  quote,
  ...over,
});

const ideas: MockIdea[] = [
  mockIdea(5, "Rest is work", "Rest is part of the work.", "work", 9, "rest is part of the work", { quality: 0.78, quality_why: "Said plainly, and again in a later conversation." }),
  mockIdea(6, "Resting is a kind of working", "Resting is a kind of working.", "work", 9, "not a break from it", { quality: 0.35, quality_why: "Close to the first one said again." }),
  mockIdea(7, "Output only", "Only output counts.", "work", 9, "only output counts", { quality: 0.5, quality_why: "A claim, but nothing yet says why." }),
  mockIdea(8, "Discipline is doing it anyway", "Discipline is doing it on the days you don't want to.", "habits", 10, "doing it on the days you don't want to", { quality: 0.74, quality_why: "A definition you gave and kept to." }),
  mockIdea(9, "A habit survives a bad mood", "A habit is something that survives a bad mood.", "habits", 10, "a habit that survives a bad mood"),
  mockIdea(11, "Small enough for the worst day", "A habit has to be small enough to do on the worst day.", "habits", 10, "small enough to do on the worst day"),
  mockIdea(20, "Rest is part of the work", "Rest is not a pause from the work. It is one of its parts, and the hard days depend on it.", "work", 0, "", {
    kind: "main",
    made_by: "person",
    quality: 0.82,
    quality_why: "Two of your ideas say it and it accounts for a third.",
  }),
  mockIdea(21, "Making things last means planning the slow parts", "What lasts is what was planned for the slow days as carefully as the fast ones.", "work", 0, "", {
    kind: "main",
    made_by: "model",
  }),
];
// (parent, child). Idea 6 sits under two main ideas, to show it under each.
const ideaLinks: [number, number][] = [
  [20, 5],
  [20, 6],
  [21, 20],
  [21, 9],
  [21, 6],
];
let nextIdea = 30;

const findIdea = (id: unknown) => {
  const i = ideas.find((i) => i.id === id);
  if (!i) throw `no idea ${String(id)}`;
  return i;
};
const kidsOf = (id: number) => ideaLinks.filter(([p]) => p === id).map(([, c]) => c);
const parentsOf = (id: number) => ideaLinks.filter(([, c]) => c === id).map(([p]) => p);
// Whether `to` is somewhere beneath `from`.
const reaches = (from: number, to: number, seen = new Set<number>()): boolean => {
  if (seen.has(from)) return false;
  seen.add(from);
  return kidsOf(from).some((c) => c === to || reaches(c, to, seen));
};
const evidenceOf = (i: MockIdea) =>
  i.kind === "main"
    ? []
    : [{ id: i.id, session_id: i.session_id, turn_id: 1, quote: i.quote, start_byte: 0, end_byte: i.quote.length, normalized: false, ambiguous: false }];
const ideaOut = (i: MockIdea) => ({
  id: i.id,
  claim: i.claim,
  title: i.title,
  tag: i.tag,
  evidence: evidenceOf(i),
  addenda: [],
  kind: i.kind,
  made_by: i.made_by,
  parents: parentsOf(i.id),
  children: kidsOf(i.id),
  quality: i.quality,
  quality_why: i.quality_why,
});
const link = (parent: number, child: number) => {
  if (parent === child) throw "an idea cannot sit under itself";
  if (findIdea(parent).kind !== "main") throw "only a main idea can have ideas under it";
  findIdea(child);
  if (reaches(child, parent)) throw "that would put an idea under something it already holds, which makes a loop";
  if (!ideaLinks.some(([p, c]) => p === parent && c === child)) ideaLinks.push([parent, child]);
};

// The map: conversations, ideas and main ideas, with a line from each spark to
// the main idea it sits under.
const mockGraph = () => {
  const live = ideas.filter((i) => i.kind === "extracted");
  const mains = ideas.filter((i) => i.kind === "main");
  const sessionIds = [...new Set(live.map((i) => i.session_id))];
  return {
    nodes: [
      ...sessionIds.map((sid) => ({
        id: `c${sid}`,
        kind: "conversation",
        label: sessions.find((s) => s.id === sid)?.title ?? `Conversation ${sid}`,
        weight: live.filter((i) => i.session_id === sid).length,
        session_id: sid,
        idea_id: null,
        tag: "",
        date: iso(sid),
      })),
      ...live.map((i) => ({
        id: `i${i.id}`,
        kind: "idea",
        label: i.title,
        weight: 1,
        session_id: null,
        idea_id: i.id,
        tag: i.tag,
        shared: false,
        quality: i.quality,
      })),
      ...mains.map((i) => ({
        id: `i${i.id}`,
        kind: "main",
        label: i.title,
        weight: kidsOf(i.id).length + 1,
        session_id: null,
        idea_id: i.id,
        tag: i.tag,
        quality: i.quality,
      })),
    ],
    edges: [
      ...live.map((i) => ({ source: `c${i.session_id}`, target: `i${i.id}`, kind: "from", weight: 1 })),
      { id: 1, source: "i5", target: "i7", kind: "contradicts", weight: 1, reasoning: "One counts rest, the other excludes it." },
      ...ideaLinks.map(([parent, child]) => ({ source: `i${child}`, target: `i${parent}`, kind: "holds", weight: 1 })),
    ],
  };
};

// Live event subscriptions, so a command can announce what it changed the way
// the backend does.
const listeners: Record<string, { id: number; handler: number }[]> = {};
let nextListener = 1;
function emit(event: string, payload: unknown = null): void {
  const w = window as unknown as Record<string, unknown>;
  setTimeout(() => {
    for (const l of listeners[event] ?? []) (w[`_${l.handler}`] as (e: unknown) => void)?.({ event, id: l.id, payload });
  }, 0);
}

const savedSettings: Args = {};

// Two downloads in flight so the downloads list can be looked at in a browser.
// The running one creeps forward; pausing, resuming and cancelling answer as
// the backend does.
type MockDownload = {
  id: string;
  what: string;
  received: number;
  total: number;
  state: "running" | "paused" | "failed";
  error: string | null;
};
let mockDownloads: MockDownload[] = [
  { id: "models/Bonsai-27B-Q1_0.gguf", what: "Bonsai-27B-Q1_0.gguf", received: 1.2e9, total: 3.8e9, state: "running", error: null },
  { id: "models/parakeet.tar.bz2", what: "speech model", received: 90e6, total: 487e6, state: "paused", error: null },
];
const announceDownloads = () => emit("downloads:changed", mockDownloads.map((d) => ({ ...d })));
setInterval(() => {
  const running = mockDownloads.filter((d) => d.state === "running");
  for (const d of running) d.received = Math.min(d.total, d.received + d.total / 80);
  mockDownloads = mockDownloads.filter((d) => d.received < d.total);
  if (running.length) announceDownloads();
}, 700);
const downloadNamed = (a: Args) => mockDownloads.find((d) => d.id === String(a.id));

const handlers: Record<string, (a: Args) => unknown> = {
  list_downloads: () => mockDownloads.map((d) => ({ ...d })),
  pause_download: (a) => {
    const d = downloadNamed(a);
    if (d && d.state === "running") d.state = "paused";
    announceDownloads();
    return null;
  },
  resume_download: (a) => {
    const d = downloadNamed(a);
    if (d && d.state === "paused") d.state = "running";
    announceDownloads();
    return null;
  },
  cancel_download: (a) => {
    mockDownloads = mockDownloads.filter((d) => d.id !== String(a.id));
    announceDownloads();
    return null;
  },
  // Every field the backend's `Settings` has: a missing one is a deserialisation
  // error, and the app then draws its error line instead of the window.
  get_settings: () => ({
    theme: "auto",
    ui_scale: 100,
    auto_file: false,
    idle_minutes: 20,
    transcripts_dir: "",
    chat: null,
    extraction: null,
    call_mode: false,
    voice: "off",
    voice_id: "",
    recall: true,
    reasoning: false,
    reasoning_auto: false,
    language: "auto",
    chat_stance: "neutral",
    call_silence_seconds: 3,
    mic_timeout_seconds: 120,
    runtime: {
      gpu_layers: 0,
      context_length: 8192,
      kv_cache_on_gpu: false,
      keep_in_memory: true,
      threads: 0,
      parallel: 1,
      batch_size: 512,
      ubatch_size: 128,
      kv_unified: true,
      flash_attention: false,
      mlock: false,
      temperature: 0.7,
      top_p: 0.95,
      top_k: 40,
      repeat_penalty: 1.1,
      kv_cache_type: "f16",
      cache_reuse: 256,
      draft_model: "",
      draft_max: 4,
      ollama_context: 8192,
    },
    layout: "classic",
    // localStorage "mock.crash" stands in for a sudden closure last time.
    show_crash_notice: localStorage.getItem("mock.crash") !== null,
    current_folder: 1,
    show_explanations: false,
    ask_why: true,
    learning_mode: false,
    map_spread: "balanced",
    map_family_repulsion: "gentle",
    map_lock_nodes: false,
    advanced_swap: false,
    show_timing: false,
    quick_tune: true,
    helper: true,
    helper_asks_first: true,
    digest_talks: false,
    auto_title: true,
    rail_recent_count: 5,
    rail_convs_per_note: 2,
    answer_styles: [],
    accent: "",
    ai_tint_kept: true,
    show_markers: true,
    presets: [],
    router_routes: {},
    ask_presets: [],
    ...savedSettings,
  }),
  // What was changed is kept and announced, so the window follows it.
  save_settings: (a) => {
    Object.assign(savedSettings, a.settings);
    emit("settings:changed", handlers.get_settings({}));
    return handlers.get_settings({});
  },
  startup: () => ({ servers: [], selected: null }),
  startup_crash: () => (localStorage.getItem("mock.crash") === null ? null : { folder: "conversations" }),
  recovered_session: () => null,
  load_draft: () => "",
  save_draft: () => null,
  compose_load: () => packed,
  ask_load: () => packed,
  compose_select: () => packed,
  compose_selectable: () => [],
  compose_clear: () => null,
  idea_threads: () => [],
  category_kinds: () => ({ kinds: [], custom: [], defaults: [], hidden: [], usage: [] }),
  speech_model_status: () => ({ installed: false, download_mb: 0 }),
  openrouter_credits: () => null,
  stop_dictation: () => null,
  folders: () => state.folders,
  current_folder: () => 1,
  // Picking a conversation back up: its turns come back as the live chat.
  continue_session: () => 2,
  mark_session_opened: () => null,
  live_forks: () => [],
  session_turns: () => [
    { id: 1, ord: 0, role: "user", text: "I keep thinking that rest is part of the work.", start_byte: 0, end_byte: 46 },
    { id: 2, ord: 1, role: "assistant", text: "What counts as rest for you?", start_byte: 47, end_byte: 75 },
  ],
  create_folder: (a) => {
    const id = state.folders.length + 10;
    state.folders.push({ id, name: String(a.name), session_count: 0 });
    return id;
  },
  delete_folder: (a) => void (state.folders = state.folders.filter((f) => f.id !== a.folderId)),
  merge_folders: (a) => void (state.folders = state.folders.filter((f) => f.id !== a.from)),
  folder_merges: () => [],
  move_session: () => null,
  reextract_all: () => 3,
  list_trash: () => state.trash,
  restore_trash_item: (a) => void (state.trash = state.trash.filter((t) => t.id !== a.trashId)),
  purge_trash_item: (a) => void (state.trash = state.trash.filter((t) => t.id !== a.trashId)),
  empty_trash: () => void (state.trash = []),
  archived_sessions: () => [session(30, "", { archived: true })],
  archived_ideas: () => [{ id: 40, title: "Old idea", claim: "A claim that stood once", tag: "work" }],
  archived_definitions: () => [],
  // What the folder has been made into: three books on the Outputs shelf.
  make_outputs: () => [
    { id: 1, folder_id: 1, title: "On rest and work", summary: "", content: "# On rest and work\n\nRest is part of the work.", format: "pdf", prompt: "Write an essay", sessions: [], archived: false, created_at: iso(6), updated_at: iso(6) },
    { id: 2, folder_id: 1, title: "A short talk", summary: "", content: "# A short talk\n\n## Why rest\n\n- It comes first", format: "pptx", prompt: "Make a talk", sessions: [], archived: false, created_at: iso(3), updated_at: iso(3) },
    { id: 3, folder_id: 1, title: "", summary: "", content: "Notes toward a book.", format: "markdown", prompt: "Draft something", sessions: [], archived: false, created_at: iso(1), updated_at: iso(1) },
  ],
  definitions: () => state.definitions,
  edit_definition: (a) => {
    const d = state.definitions.find((d) => d.id === a.definitionId);
    if (d) Object.assign(d, { term: a.term, definition: a.definition });
  },
  set_definition_archived: (a) => void (state.definitions = state.definitions.filter((d) => d.id !== a.definitionId)),
  remove_definition: (a) => void (state.definitions = state.definitions.filter((d) => d.id !== a.definitionId)),
  conversation_view: (a) => ({
    session_id: a.sessionId,
    started_at: iso(5),
    title: a.sessionId === 30 ? "Reading list" : "On rest",
    model: a.sessionId === 30 ? "note/3" : "local/model",
    kind: a.sessionId === 30 ? "note" : "chat",
    note_id: a.sessionId === 30 ? 3 : null,
    turns,
    contradictions: [{ relation_id: 1, idea_id: 5, idea_claim: "Rest is part of the work.", idea_title: "Rest is work", other_id: 7, other_claim: "Only output counts.", other_title: "Output only", reasoning: "One counts rest, the other excludes it.", resolved: false, resolution: null }],
    walkbacks: [],
    ai_profile: { stance: "challenge" },
  }),
  // A main idea has no quote, so its file comes back with no evidence and the
  // interface asks for the list of ideas to find out what it is.
  idea_view: (a) => {
    const idea = findIdea(a.ideaId);
    const first = idea.id === 5;
    return {
      id: idea.id,
      claim: idea.claim,
      title: idea.title,
      revision: 1,
      evidence:
        idea.kind === "main"
          ? []
          : [{ id: idea.id, session_id: idea.session_id, turn_id: 1, started_at: iso(5), quote: idea.quote, reasoning: "Stated as a belief, not a mood.", normalized: first, session_title: sessions.find((s) => s.id === idea.session_id)?.title ?? "", before: "I keep thinking that", after: ", not a break from it." }],
      revisions: [],
      contradictions: first ? [{ relation_id: 1, other_id: 7, other_claim: "Only output counts.", other_title: "Output only", reasoning: "One counts rest, the other excludes it.", resolved: false, resolution: null }] : [],
      walkbacks: [],
      addenda: first ? [{ id: 1, text: "on working days", kind: "reword", other_claim: null }] : [],
    };
  },
  ideas: (a) => ideas.filter((i) => a.folder == null || i.folder_id === a.folder).map(ideaOut),
  graph: () => mockGraph(),
  edit_idea: (a) => {
    findIdea(a.ideaId).claim = String(a.claim ?? "");
    emit("ideas:changed");
    return null;
  },
  create_main_idea: (a) => {
    const title = String(a.title ?? "").trim();
    const claim = String(a.claim ?? "").trim();
    if (!title || !claim) throw "a main idea needs a title and a claim";
    const id = nextIdea++;
    ideas.push(mockIdea(id, title, claim, "", 0, "", { kind: "main", made_by: a.madeBy === "model" ? "model" : "person", folder_id: typeof a.folder === "number" ? a.folder : 1 }));
    for (const child of (a.childIds as number[]) ?? []) link(id, child);
    emit("ideas:changed");
    return id;
  },
  link_ideas: (a) => {
    link(Number(a.parentId), Number(a.childId));
    emit("ideas:changed");
    return null;
  },
  unlink_ideas: (a) => {
    const at = ideaLinks.findIndex(([p, c]) => p === a.parentId && c === a.childId);
    if (at >= 0) ideaLinks.splice(at, 1);
    emit("ideas:changed");
    return null;
  },
  // Canned, after a pause like a model's. Looks among the ideas it was given,
  // or among the ones that sit under nothing.
  suggest_main_ideas: async (a) => {
    await wait(700);
    const among = ((a.among as number[] | null) ?? ideas.filter((i) => i.kind === "extracted" && parentsOf(i.id).length === 0).map((i) => i.id)).filter((id) => ideas.some((i) => i.id === id));
    const hint = typeof a.hint === "string" && a.hint.trim() ? ` You said these might be about "${a.hint.trim()}".` : "";
    if (among.length < 2) return [];
    const half = Math.ceil(among.length / 2);
    const proposals = [
      { title: "Discipline is planned for the bad day", claim: "Discipline is not willpower on the day. It is making the bad day small enough in advance.", child_ids: among.slice(0, half), why: `These keep returning to what a habit has to survive.${hint}` },
    ];
    if (among.length - half >= 2) {
      proposals.push({ title: "Output is not the only measure", claim: "Counting only output leaves out what makes the output possible.", child_ids: among.slice(half), why: "Each one argues for or against counting what is produced." });
    }
    return proposals;
  },
  // Rates what has no rating yet, and says how many it did.
  rate_ideas: async () => {
    await wait(900);
    const ratings: Record<number, [number, string]> = {
      9: [0.4, "True, but it is not yet more than a saying."],
      11: [0.72, "A rule you could act on tomorrow."],
      21: [0.76, "It joins two of your larger ideas into one."],
    };
    let rated = 0;
    for (const i of ideas) {
      if (i.quality !== null) continue;
      const [q, why] = ratings[i.id] ?? [0.5, "Reasonable, but thin."];
      Object.assign(i, { quality: q, quality_why: why });
      rated++;
    }
    if (rated > 0) emit("ideas:changed");
    return rated;
  },
  rate_idea: async (a) => {
    await wait(500);
    const idea = findIdea(a.ideaId);
    idea.quality = idea.quality !== null && idea.quality >= 0.7 ? 0.55 : 0.84;
    idea.quality_why = idea.quality >= 0.7 ? "Clear, and said more than once." : "Fragments with no thread between them yet.";
    emit("ideas:changed");
    return null;
  },
  // Conversations unless asked otherwise: a note's source session is not one.
  list_sessions: (a) =>
    (a.kinds === "all" ? [...sessions, ...noteLogs] : a.kinds === "note" ? noteLogs : sessions).filter(
      (s) => a.folder == null || s.folder_id === a.folder,
    ),
  // Put the words of the notes that are not on the map on the list to be read.
  map_notes: (a) => {
    for (const n of notes) {
      if (!n.archived && (a.folder == null || n.folder_id === a.folder) && mapState(n) !== "empty") mapped[n.id] = "mapped";
    }
    emit("notes:changed");
    return state.pending.length;
  },
  map_note: (a) => {
    const n = findNote(a.noteId);
    const todo = mapState(n) !== "empty" && mapState(n) !== "mapped";
    if (todo) mapped[n.id] = "mapped";
    emit("notes:changed");
    return todo ? 1 : 0;
  },
  explain_contradiction: () => "One says rest counts as work; the other says only what is produced counts.",
  deepen_contradiction: () => "A longer account: the two disagree about what is measured.",
  helper_suggest: () => "Rest counts when it serves the output.",
  resolve_relation: () => null,
  amend_idea: () => null,
  // A main idea goes with its links; what was under it is left standing.
  delete_idea: (a) => {
    const at = ideas.findIndex((i) => i.id === a.ideaId);
    if (at >= 0) ideas.splice(at, 1);
    for (let n = ideaLinks.length - 1; n >= 0; n--) if (ideaLinks[n][0] === a.ideaId || ideaLinks[n][1] === a.ideaId) ideaLinks.splice(n, 1);
    emit("ideas:changed");
    return null;
  },
  unresolve_relation: () => null,
  extraction_progress: () => ({ running: null, last: { session_id: 9, ideas: 2, dropped: 0, drop_rate: 0, seconds: 12, retried: false, cost: { calls: 1, read_tokens: 0, read_ms: 0, wrote_tokens: 0, wrote_ms: 0, usage_in: 0, usage_out: 0, cost_usd: null }, read_per_second: null, wrote_per_second: 31.4, error: null }, pending: 3, stopping: false }),
  extraction_trouble: () => [{ session_id: 21, title: "Why I stopped planning", error: "provider unavailable: 503", state: "pending", retry_in_minutes: 4, attempts: 2 }],
  pending_sessions: () => state.pending,
  set_session_archived: (a) => void (state.pending = state.pending.filter((s) => s.id !== a.sessionId)),
  // A conversation and its note go to the bin together.
  delete_session: (a) => {
    const at = sessions.findIndex((s) => s.id === a.sessionId);
    if (at < 0) return null;
    const [gone] = sessions.splice(at, 1);
    for (let i = links.length - 1; i >= 0; i--) if (links[i].session_id === gone.id) links.splice(i, 1);
    state.trash.push({ id: nextTrash++, kind: "session", label: gone.title || "Conversation", detail: `${gone.turn_count} turns`, deleted_at: iso(0) });
    const note = notes.findIndex((n) => n.source_session_id === gone.id);
    if (note >= 0) {
      const [n] = notes.splice(note, 1);
      state.trash.push({ id: nextTrash++, kind: "note", label: n.title || "Untitled note", detail: `${noteSummary(n).words} words`, deleted_at: iso(0) });
    }
    emit("notes:changed");
    return null;
  },
  active_models: () => ({ chat: { kind: "ollama", label: "Ollama", model: "gemma" }, extraction: null }),
  list_review: () => state.review,
  list_merges: () => [{ id: 1, kept_id: 5, kept_claim: "Rest is part of the work.", absorbed_id: null, claim: "Resting helps.", verdict: "duplicate", confidence: 0.9, created_at: iso(2) }],
  decide_review: (a) => void (state.review = state.review.filter((r) => r.id !== a.id)),
  undo_merge: () => 1,
  engine_sweep: () => null,
  wire_log: () => {
    const now = Date.now();
    const sec = Math.floor(now / 1000);
    return {
      now_ms: now,
      seconds: Array.from({ length: 30 }, (_, i) => ({ at: sec - i, bytes: 400, content: i % 5 ? 60 : 0, reasoning: i % 3 ? 20 : 0, pings: 1 })),
      events: [
        { at_ms: now - 9000, text: "request started" },
        { at_ms: now - 4000, text: "first token" },
      ],
      request: { model: "local/model", streamed: true, prompt_chars: 12345, started_ms: now - 9000, first_byte_ms: now - 8000, first_token_ms: now - 4000, last_token_ms: now - 200, bytes: 9000, content: 800, reasoning: 300, pings: 4, outcome: null, ended_ms: null, output: '{"language":"english","title":"On rest","ideas":[{"title":"Rest is work","claim":"Rest is part of', thinking: "Considering what was said…", reasoning_forced: false },
    };
  },
  list_notes: (a) =>
    notes
      .filter((n) => n.archived === Boolean(a.archived) && (a.folder == null || n.folder_id === a.folder))
      .sort((x, y) => y.updated_at.localeCompare(x.updated_at))
      .map(noteSummary),
  get_note: (a) => ({ ...findNote(a.noteId), map_state: mapState(findNote(a.noteId)) }),
  create_note: (a) => {
    const n = mockNote(nextNote++, "", "", { folder_id: typeof a.folder === "number" ? a.folder : 1, updated_at: iso(0) });
    notes.push(n);
    emit("notes:changed");
    return { ...n };
  },
  save_note: (a) => {
    const n = findNote(a.noteId);
    const next = { title: String(a.title ?? ""), body: String(a.body ?? "") };
    if (next.title !== n.title || next.body !== n.body) n.hidden = false;
    Object.assign(n, next, { updated_at: iso(0) });
    emit("notes:changed");
    return noteSummary(n);
  },
  // The conversation behind a note is set aside with it.
  archive_note: (a) => {
    const n = findNote(a.noteId);
    n.archived = Boolean(a.archived);
    const s = sessions.find((s) => s.id === n.source_session_id);
    if (s) s.archived = n.archived;
    // Its hidden log leaves the queue with it.
    if (n.archived) state.pending = state.pending.filter((p) => p.note_id !== n.id);
    emit("notes:changed");
  },
  rename_note: (a) => {
    const n = findNote(a.noteId);
    n.title = String(a.title ?? "");
    emit("notes:changed");
    return noteSummary(n);
  },
  // The model names an unnamed note after the writer has paused. Canned: the first
  // few words, once there are six of them, and never over a title that is there.
  note_auto_title: async (a) => {
    const n = findNote(a.noteId);
    if (n.title.trim() !== "") return null;
    const words = n.body.replace(/<[^>]*>/g, " ").split(/\s+/).filter(Boolean);
    if (words.length < 6) return null;
    await wait(400);
    n.title = words.slice(0, 5).join(" ");
    emit("notes:changed");
    return n.title;
  },
  // A note takes its conversation along.
  move_note: (a) => {
    const n = findNote(a.noteId);
    n.folder_id = Number(a.folder);
    const s = sessions.find((s) => s.id === n.source_session_id);
    if (s) s.folder_id = n.folder_id;
    emit("notes:changed");
    return null;
  },
  // Only for a note with no conversation behind it.
  delete_note: (a) => {
    const at = notes.findIndex((n) => n.id === a.noteId);
    if (at < 0) throw `no note ${String(a.noteId)}`;
    if (notes[at].source_session_id !== null) throw "this note has a conversation: delete the conversation";
    const [n] = notes.splice(at, 1);
    state.trash.push({ id: nextTrash++, kind: "note", label: n.title || "Untitled note", detail: `${noteSummary(n).words} words`, deleted_at: iso(0) });
    emit("notes:changed");
    return null;
  },
  pin_note: (a) => {
    findNote(a.noteId).pinned = Boolean(a.pinned);
    emit("notes:changed");
    return null;
  },
  tag_note: (a) => {
    findNote(a.noteId).tag = String(a.tag);
    emit("notes:changed");
    return null;
  },
  // Canned, after a pause like a model's.
  note_ai: async (a) => {
    await wait(600);
    const chosen = typeof a.selection === "string" ? a.selection.slice(0, 60) : "";
    switch (a.action) {
      case "ask":
        return { text: `What makes "${chosen}" matter to you now?\n\nWhat would you say to someone who disagreed?` };
      case "reorganise":
        return { text: `Starting from "${chosen}":\n\nThe claim first, then the reason, then what follows from it.` };
      case "custom":
        return { text: `On "${String(a.prompt ?? "")}":\n\nHere is one way to take it. It keeps what you wrote and adds a second angle.` };
      default:
        return { text: "The next part follows from that: say what changes once it is true.\n\nThen name the first small thing you would do about it." };
    }
  },
  note_suggest_prompts: async () => {
    await wait(400);
    return ["What is the strongest objection?", "Say it more simply", "Give me an example"];
  },

  // The system spell checker, stood in for by one misspelling.
  spell_suggest: (a) => (String(a.word).toLowerCase() === "helo" ? ["hello", "help", "halo"] : null),

  // The Editor menu, one paragraph at a time. The mock cannot edit, so it applies a
  // small rule per ticked task after a pause like a model's. A rewrite that is the
  // paragraph again comes back with no text, as the backend sends it, and a
  // paragraph under three words is refused.
  note_polish: async (a) => {
    // A record of the requests, for looking at how a run sends them: one at a time,
    // a task at a time, in waves. Read it in the console as `window.__polish`.
    const seen = ((window as any).__polish ??= { log: [], inflight: 0, most: 0 });
    seen.inflight++;
    seen.most = Math.max(seen.most, seen.inflight);
    seen.log.push({ tasks: a.tasks, paragraph: String(a.paragraph ?? "").slice(0, 40), at: Date.now() });
    try {
      await wait(250 + Math.random() * 250);
    } finally {
      seen.inflight--;
    }
    const tasks = (a.tasks as string[]) ?? [];
    const paragraph = String(a.paragraph ?? "");
    if (paragraph.split(/\s+/).filter(Boolean).length < 3) throw "That paragraph is too short to work on.";
    let text = paragraph;
    if (tasks.includes("simplify")) {
      for (const [was, now] of [["and nobody presents slides", "and no slides"], ["if it was small enough to do on the worst day", "if it was small enough for the worst day"], ["the way I plan the hard ones", "as I plan the hard ones"]]) text = text.replace(was, now);
    }
    if (tasks.includes("repetition")) text = text.replace(/\b(\w+) \1\b/gi, "$1");
    if (tasks.includes("punctuation")) {
      text = text.trim();
      text = text.charAt(0).toUpperCase() + text.slice(1);
      if (!/[.!?"”]$/.test(text)) text += ".";
    }
    // A split comes back as one paragraph a line: here, a sentence to a paragraph.
    // The mock does not reorder, so the two reasoning orders change nothing.
    if (tasks.includes("split")) text = text.trim().split(/(?<=[.!?])\s+/).join("\n");
    const comment = tasks.includes("notes") ? (paragraph.length > 90 ? "This runs long: which of these is the point?" : "Say who or what this is about.") : "";
    return { text: tasks.some((t) => t !== "notes") && text !== paragraph ? text : "", comment };
  },
  // What a paragraph said before the model's words went over it, and the editor's
  // notes on a paragraph. Kept in memory, in the order they were made.
  add_note_version: (a) => {
    findNote(a.noteId);
    if (!/^[a-z0-9]{6,16}$/.test(String(a.pid))) throw "that is not a paragraph id";
    if (!["original", "ai", "edited"].includes(String(a.kind))) throw `"${String(a.kind)}" is not a kind of version`;
    const v = { id: nextVersion++, note_id: a.noteId as number, pid: String(a.pid), kind: String(a.kind), html: String(a.html ?? ""), created_at: iso(0) };
    versions.push(v);
    return v.id;
  },
  list_note_versions: (a) =>
    versions.filter((v) => v.note_id === a.noteId).map((v) => ({ id: v.id, pid: v.pid, kind: v.kind, html: v.html, created_at: v.created_at })),
  add_note_comment: (a) => {
    findNote(a.noteId);
    if (!/^[a-z0-9]{6,16}$/.test(String(a.pid))) throw "that is not a paragraph id";
    const text = String(a.text ?? "").replace(/\s+/g, " ").trim();
    if (!text) throw "a note needs some words";
    const c = { id: nextComment++, note_id: a.noteId as number, pid: String(a.pid), text, created_at: iso(0) };
    comments.push(c);
    return c.id;
  },
  list_note_comments: (a) =>
    comments.filter((c) => c.note_id === a.noteId).map((c) => ({ id: c.id, pid: c.pid, text: c.text, created_at: c.created_at })),
  delete_note_comment: (a) => {
    const at = comments.findIndex((c) => c.id === a.id);
    if (at >= 0) comments.splice(at, 1);
    return null;
  },
  // Changes the writer asked for in the chat's edit mode. The mock cannot read an
  // instruction, so it offers one rule per seed phrase, as the backend would have
  // checked it: the phrase is in its paragraph word for word, and every change is
  // a polish one.
  note_instruct: async (a) => {
    await wait(800);
    if (!String(a.instruction ?? "").trim()) throw "Say what to change in the note.";
    const rules: [string, string][] = [
      ["Ideas for the Tuesday review", "Agenda for the Tuesday review"],
      ["keep it to twenty minutes", "hold it to twenty minutes"],
      ["and nobody presents slides", "and nobody shows slides"],
      ["You asked whether a habit survives a bad mood", "You asked whether a habit outlasts a bad mood"],
    ];
    const paragraphs = (a.paragraphs as string[]) ?? [];
    const hints: { para: number; kind: string; was: string; now: string }[] = [];
    paragraphs.forEach((p, para) => {
      for (const [was, now] of rules) if (p.includes(was)) hints.push({ para, kind: "polish", was, now });
    });
    return hints;
  },
  // The same, one paragraph at a time, as Edit mode now asks: the whole paragraph
  // with the change made, or "" when it is to stay as it is.
  note_instruct_para: async (a) => {
    await wait(300);
    if (!String(a.instruction ?? "").trim()) throw "Say what to change in the note.";
    const rules: [string, string][] = [
      ["Ideas for the Tuesday review", "Agenda for the Tuesday review"],
      ["keep it to twenty minutes", "hold it to twenty minutes"],
      ["and nobody presents slides", "and nobody shows slides"],
      ["You asked whether a habit survives a bad mood", "You asked whether a habit outlasts a bad mood"],
    ];
    let paragraph = String(a.paragraph ?? "");
    const was = paragraph;
    for (const [from, to] of rules) paragraph = paragraph.replace(from, to);
    return paragraph === was ? "" : paragraph;
  },
  note_edit_other: async (a) => {
    await wait(700);
    const other: Record<string, string> = {
      "Ideas for the Tuesday review": "Plan for the Tuesday review",
      "keep it to twenty minutes": "cap it at twenty minutes",
      "and nobody presents slides": "and skip the slides",
    };
    return other[String(a.was)] && other[String(a.was)] !== a.now ? other[String(a.was)] : `${String(a.now)} (another way)`;
  },
  coin_terms: async () => {
    await wait(900);
    return [
      {
        term: "Rest days",
        definition: "Days planned with the same care as the hard ones, because the hard ones depend on them.",
        note_ids: [2, 4],
        quotes: ["I should plan the rest days the way I plan the hard ones.", "small enough to do on the worst day"],
      },
      {
        term: "One decision per item",
        definition: "A rule for keeping a meeting short: nothing is raised unless something can be settled.",
        note_ids: [1],
        quotes: ["keep it to twenty minutes, one decision per item"],
      },
    ];
  },
  accept_term: async (a) => {
    await wait(300);
    state.definitions.push({
      id: 100 + state.definitions.length,
      term: String(a.term),
      definition: String(a.definition),
      quote: typeof a.quote === "string" ? a.quote : "",
      session_id: 0,
      started_at: iso(0),
      session_title: "",
      origin: "coined",
      note_ids: (a.noteIds as number[]) ?? [],
    });
    emit("ideas:changed");
    return null;
  },
  // Which notes the live chat is about. Kept here, as the backend keeps it
  // until a new conversation starts.
  set_chat_notes: (a) => {
    chatNotes = ((a.noteIds as number[]) ?? []).slice();
    return null;
  },
  chat_notes: () => chatNotes.flatMap((id) => notes.filter((n) => n.id === id).map(noteSummary)),
  // The chat's Ask mode: a question put to the folder's conversations. The
  // answer arrives a few words at a time on `ask:token`, then comes back whole.
  ask_clear: () => null,
  ask_send: async (a) => {
    const answer = `Rest comes up again and again. (A made-up answer to "${String(a.question)}" from the dev mock.)`;
    for (const word of answer.split(" ")) {
      emit("ask:token", { text: `${word} ` });
      await wait(60);
    }
    return answer;
  },
  // The transcript does not say a message was sent in Ask or an instruction in
  // Edit; the backend keeps that with the conversation when it is filed.
  record_chat_mode: () => null,
  // The conversations filed under notes, for the child rows in the list and
  // the chat's small rail.
  note_conversations: () =>
    links.flatMap(({ note_id, session_id }) => {
      const s = sessions.find((s) => s.id === session_id && !s.archived);
      if (!s || !notes.some((n) => n.id === note_id)) return [];
      const own = notes.find((n) => n.source_session_id === session_id);
      return [{ note_id, session_id, title: own?.title || s.title, turns: s.turn_count, started_at: s.started_at, modes: ["chat"], page_hidden: own ? Boolean(own.hidden) : true }];
    }),
  file_conversation: (a) => {
    const under = a.noteId == null ? null : findNote(a.noteId).id;
    for (let i = links.length - 1; i >= 0; i--) if (links[i].session_id === a.sessionId) links.splice(i, 1);
    if (under !== null) links.push({ note_id: under, session_id: a.sessionId as number });
    emit("notes:changed");
    return null;
  },
  show_conversation_page: (a) => {
    let n = notes.find((n) => n.source_session_id === a.sessionId);
    if (!n) {
      const s = sessions.find((s) => s.id === a.sessionId);
      if (!s) throw "That conversation has nothing to make a note of.";
      n = mockNote(60 + s.id, s.title, '<p><span class="ai">A made-up page.</span></p>', { source_session_id: s.id });
      notes.push(n);
    }
    n.hidden = false;
    emit("notes:changed");
    return n.id;
  },
};

const calls: string[] = [];

export function installDevMock(): void {
  const w = window as unknown as Record<string, unknown>;
  w.__DEV_MOCK_CALLS__ = calls;
  w.__TAURI_INTERNALS__ = {
    transformCallback(cb: (v: unknown) => void) {
      const id = Math.floor(Math.random() * 2 ** 31);
      w[`_${id}`] = cb;
      return id;
    },
    async invoke(cmd: string, args: Args = {}) {
      calls.push(cmd);
      if (cmd === "plugin:event|listen") {
        const id = nextListener++;
        (listeners[String(args.event)] ??= []).push({ id, handler: Number(args.handler) });
        return id;
      }
      if (cmd === "plugin:event|unlisten") {
        const list = listeners[String(args.event)];
        if (list) listeners[String(args.event)] = list.filter((l) => l.id !== args.eventId);
        return null;
      }
      if (cmd.startsWith("plugin:event|")) return 1;
      const handler = handlers[cmd];
      if (!handler) {
        console.warn(`dev mock: no answer for "${cmd}"`);
        return null;
      }
      return handler(args) ?? null;
    },
  };
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener(event: string, id: number) {
      const list = listeners[event];
      if (list) listeners[event] = list.filter((l) => l.id !== id);
    },
  };
}
