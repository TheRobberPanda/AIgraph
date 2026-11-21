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
  ...over,
});

// The conversations the Notes list joins to its notes (`source_session_id`).
const sessions = [session(9, "On rest"), session(10, "Habits", { idea_count: 0 })];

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
    { id: 1, term: "Discipline", definition: "Doing it on the days you don't want to.", quote: "by discipline I mean doing it on the days you don't want to", session_id: 9, started_at: iso(5), session_title: "On rest" },
    { id: 2, term: "Freedom", definition: "Choosing your own constraints.", quote: "freedom is choosing your own constraints", session_id: 9, started_at: iso(6), session_title: "On rest" },
    { id: 3, term: "discipline", definition: "A habit that survives a bad mood.", quote: "a habit that survives a bad mood", session_id: 10, started_at: iso(2), session_title: "Habits" },
  ],
  pending: [
    session(20, "", { extract_state: "pending", idea_count: 0 }),
    session(21, "Why I stopped planning", { extract_state: "pending", idea_count: 0 }),
    session(22, "Read me again", { reread_queued: true }),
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
];
let nextNote = 5;
let nextTrash = 100;

const plainText = (html: string) => new DOMParser().parseFromString(html.replace(/<\/(p|h[1-3]|blockquote)>/g, " "), "text/html").body.textContent ?? "";
const noteSummary = (n: MockNote) => {
  const text = plainText(n.body).replace(/\s+/g, " ").trim();
  return {
    id: n.id,
    folder_id: n.folder_id,
    title: n.title,
    preview: text.slice(0, 160),
    source_session_id: n.source_session_id,
    quality: n.quality,
    words: text ? text.split(" ").length : 0,
    archived: n.archived,
    updated_at: n.updated_at,
  };
};
const findNote = (id: unknown) => {
  const n = notes.find((n) => n.id === id);
  if (!n) throw `no note ${String(id)}`;
  return n;
};
const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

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

const handlers: Record<string, (a: Args) => unknown> = {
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
    show_crash_notice: false,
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
    rail_recent_count: 5,
    answer_styles: [],
    accent: "",
    presets: [],
    router_routes: {},
    ask_presets: [],
  }),
  startup: () => ({ servers: [], selected: null }),
  startup_crash: () => null,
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
  make_outputs: () => [],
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
    title: "On rest",
    model: "local/model",
    turns,
    contradictions: [{ relation_id: 1, idea_id: 5, idea_claim: "Rest is part of the work.", idea_title: "Rest is work", other_id: 7, other_claim: "Only output counts.", other_title: "Output only", reasoning: "One counts rest, the other excludes it.", resolved: false, resolution: null }],
    walkbacks: [],
    ai_profile: { stance: "challenge" },
  }),
  idea_view: (a) => ({
    id: a.ideaId,
    claim: "Rest is part of the work.",
    title: "Rest is work",
    revision: 1,
    evidence: [{ id: 1, session_id: 9, turn_id: 1, started_at: iso(5), quote: "rest is part of the work", reasoning: "Stated as a belief, not a mood.", normalized: true, session_title: "On rest", before: "I keep thinking that", after: ", not a break from it." }],
    revisions: [],
    contradictions: [{ relation_id: 1, other_id: 7, other_claim: "Only output counts.", other_title: "Output only", reasoning: "One counts rest, the other excludes it.", resolved: false, resolution: null }],
    walkbacks: [],
    addenda: [{ id: 1, text: "on working days", kind: "reword", other_claim: null }],
  }),
  list_sessions: (a) => sessions.filter((s) => a.folder == null || s.folder_id === a.folder),
  explain_contradiction: () => "One says rest counts as work; the other says only what is produced counts.",
  deepen_contradiction: () => "A longer account: the two disagree about what is measured.",
  helper_suggest: () => "Rest counts when it serves the output.",
  resolve_relation: () => null,
  amend_idea: () => null,
  delete_idea: () => null,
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
  get_note: (a) => ({ ...findNote(a.noteId) }),
  create_note: (a) => {
    const n = mockNote(nextNote++, "", "", { folder_id: typeof a.folder === "number" ? a.folder : 1, updated_at: iso(0) });
    notes.push(n);
    emit("notes:changed");
    return { ...n };
  },
  save_note: (a) => {
    const n = findNote(a.noteId);
    Object.assign(n, { title: String(a.title ?? ""), body: String(a.body ?? ""), updated_at: iso(0) });
    emit("notes:changed");
    return noteSummary(n);
  },
  // The conversation behind a note is set aside with it.
  archive_note: (a) => {
    const n = findNote(a.noteId);
    n.archived = Boolean(a.archived);
    const s = sessions.find((s) => s.id === n.source_session_id);
    if (s) s.archived = n.archived;
    emit("notes:changed");
  },
  rename_note: (a) => {
    const n = findNote(a.noteId);
    n.title = String(a.title ?? "");
    emit("notes:changed");
    return noteSummary(n);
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
  sync_session_notes: () => 0,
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
