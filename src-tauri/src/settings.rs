//! User settings.
//!
//! Stored as JSON next to the database rather than inside it. It is a handful of
//! values a person might reasonably want to read, edit, or copy between machines
//! without a SQL client — which fits the rest of the app's local-first, nothing-
//! locked-away stance.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::llm::detect::LocalKind;

/// Which model, on which server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChoice {
    pub kind: LocalKind,
    pub host: String,
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Auto,
    Dark,
    Light,
    /// A warmer dark: the same ink ground with browner surfaces.
    Ember,
    /// Near-black, for late nights.
    Ink,
    /// Volcanic glass: black with a violet sheen. Briefly stored as "obsidian".
    #[serde(alias = "obsidian")]
    Purpura,
    /// Graphite greys with a violet accent, after the Obsidian note app.
    Volcanic,
    /// A cool dark with blue-grey surfaces.
    Slate,
    /// Green-black under a pine canopy, needle-green accent.
    Conifer,
    /// Warm paper, deeper than Light. Also where a removed "birch" theme
    /// lands, so a file that chose it still loads.
    #[serde(alias = "birch")]
    Paper,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Overall interface scale, as a percentage of the default (100). Applied as
    /// a root font-size multiplier, so it scales text, spacing and controls
    /// together rather than just the type.
    pub ui_scale: u32,
    /// Whether `ui_scale` is on the current scale, where 100 means what 125
    /// used to mean. Settings written before the default grew lack it, and are
    /// rescaled once on load so nobody's interface jumps a quarter bigger.
    ///
    /// The field default rather than the struct's: the struct's is `true`, for
    /// new settings, and would mark an old file migrated before it was.
    #[serde(default)]
    pub ui_scale_rebased: bool,
    /// Whether a context left at the old 8K default has been raised to the
    /// new one. Field default `false` for the same reason as above.
    #[serde(default)]
    pub context_rebased: bool,
    /// Whether `ai_tint_kept` has been moved to its new default, on. Settings
    /// written while it was off by default lack this and are turned on once on
    /// load. Field default `false` for the same reason as above.
    #[serde(default)]
    pub ai_tint_rebased: bool,
    /// File a conversation by itself once it has gone quiet.
    ///
    /// Off. Walking away from a half-finished thought and coming back to find
    /// it filed — and read, and turned into ideas — is the app deciding you
    /// were done when you were making tea. Pressing Done is not a burden;
    /// having a conversation ended for you is.
    pub auto_file: bool,
    /// Minutes of silence before that happens, when it is switched on.
    pub idle_minutes: u32,
    /// Where the plain-markdown copies go. Empty means the default location.
    pub transcripts_dir: String,
    /// The model you talk to.
    pub chat: Option<ModelChoice>,
    /// The model that reads sessions afterwards.
    ///
    /// Separate from `chat` on purpose. Extraction is a mechanical structured
    /// task where a small fast model does fine, while conversation may want a
    /// larger one — and tying them together means paying for the large model
    /// twice.
    pub extraction: Option<ModelChoice>,
    /// Short answers, read aloud as they arrive — for talking rather than
    /// reading. Nothing is truncated; the model is asked to be brief.
    pub call_mode: bool,
    /// How a reply is spoken. `off`, `system` for the machine's own voice, or
    /// `neural` for the downloaded one.
    pub voice: Voice,
    /// Which downloaded voice reads replies aloud, by id — see `tts::VOICES`.
    pub voice_id: String,
    /// Hand the model the titles of ideas already recorded, so it can connect
    /// what is being said now to what was said before.
    pub recall: bool,
    /// Let the model think out loud before answering.
    ///
    /// Off. A reasoning model will spend thousands of tokens deliberating over
    /// a sentence, and none of it is shown or recorded — it is pure latency
    /// between asking and hearing. Worth turning on for something genuinely
    /// hard, which is not most of what gets said to this app.
    pub reasoning: bool,
    /// Reasoning is on because the app switched it on for a model that would
    /// not answer without it, not because the person asked. Picking another
    /// model switches it back off.
    pub reasoning_auto: bool,
    /// Whether the chat pushes back on what's said, or just helps lay it out.
    pub chat_stance: ChatStance,
    /// Extra ways of answering, on top of the stance. Each adds one fixed line
    /// to the system prompt — see `chat::style::answer_style`.
    pub answer_styles: Vec<AnswerStyle>,
    /// The language the model is asked to answer and write in.
    ///
    /// `Auto` follows whatever the person is writing, which is right until it
    /// is not: a short first message, or one with a name in it, is not much to
    /// go on, and a model that guesses wrong answers a Polish speaker in
    /// English. Naming it settles the question.
    pub language: Language,
    /// Seconds of quiet in a call before what you said is sent. Zero means
    /// nothing sends itself.
    ///
    /// Fractional, because the wait that makes a call feel like a call is
    /// under a second. 0.7 is roughly the gap people leave before answering
    /// each other; anyone who pauses longer mid-thought can raise it.
    /// Settings saved as whole seconds read back unchanged.
    pub call_silence_seconds: f32,
    /// Seconds of open microphone with nothing said before dictation stops
    /// itself. Zero means never, and is the default: dictation is something
    /// someone actively started, and stopping it for them is a decision they
    /// didn't ask for. Available for anyone who wants that safety net anyway.
    pub mic_timeout_seconds: u32,
    /// How the model bundled with the app is run, when that is the one in use.
    pub runtime: Runtime,
    /// Whether the map, ideas and conversations sit around the conversation
    /// or are visited one at a time.
    pub layout: Layout,
    /// Whether the next launch says the last one closed unexpectedly.
    ///
    /// On. The app saves every conversation as it happens, so a crash costs
    /// nothing — but not being told reads as if it might have, and the folder
    /// of plain files is the reassurance. Off for anyone who would rather the
    /// app stayed quiet about it; nothing about what is saved changes.
    #[serde(default = "default_true")]
    pub show_crash_notice: bool,
    /// Whether the app's explanations sit on the page or wait under a hint.
    ///
    /// Off by default: most of them are read once and then are furniture, and
    /// a settings page that argues its own case in paragraphs is mostly the
    /// app talking about itself. They are still there, one hover away, which
    /// is what makes turning this back on a restoration rather than a repair.
    pub show_explanations: bool,
    /// Whether an idea's notes are followed by a question about them.
    pub ask_why: bool,
    /// The inverse workflow: a document is taken as an output and read back
    /// into ideas, instead of ideas being talked out and made into documents.
    ///
    /// Off. It changes what the app is for, so it is a mode rather than a
    /// setting quietly altered under somebody who came here to think.
    pub learning_mode: bool,
    /// How hard the map's nodes push each other apart.
    pub map_spread: MapSpread,
    /// How hard ideas of other conversations push each other apart inside a
    /// grouped disc.
    pub map_family_repulsion: FamilyRepulsion,
    /// Whether the map's nodes can be dragged out of place.
    ///
    /// Off by default — pushing nodes around is half of what a live map is
    /// for. But the map is a composition, and a node dragged sideways stays
    /// sideways; anyone who wants the picture kept exactly as drawn asks for
    /// it to be locked.
    pub map_lock_nodes: bool,
    /// Advanced layout order: conversations on the left and Make on the
    /// right, instead of the default Make left / conversations right.
    pub advanced_swap: bool,
    /// Show under each reply how long it took, and where the time went —
    /// choosing recall titles, the model reading the prompt, and writing.
    /// Off: it is a diagnostic, not something to read every turn.
    pub show_timing: bool,
    /// Whether a new chat sometimes offers one quick change to how the AI
    /// behaves. On: it is how most people find those settings at all. Its
    /// own switch turns it off, and Settings is where it comes back.
    pub quick_tune: bool,
    /// Bubik, the helper tree: his icon, his bubble, and his pop-ups. On.
    pub helper: bool,
    /// Whether Bubik sometimes opens with a question of his own about one of
    /// the person's ideas, when he knows nothing personal about them yet. On.
    pub helper_asks_first: bool,
    /// Whether the digest also reads the talks with Bubik. Off: they are
    /// off the leash, not work, so they stay out unless asked in.
    pub digest_talks: bool,
    /// Whether the model gives an unnamed note a title once its writer has
    /// stopped for a minute, and keeps it up as the note grows
    /// (`note_auto_title`). On. A title the writer typed is never touched.
    pub auto_title: bool,
    /// How many conversations the rail's "Recently opened" section holds.
    /// 0 keeps the section out entirely. 8 by default.
    #[serde(default = "default_rail_recent")]
    pub rail_recent_count: u32,
    /// How many of a note's conversations the rail shows under it before the
    /// rest wait behind "more". 0 shows none. 2 by default; "All" is a number
    /// no note will reach.
    #[serde(default = "default_rail_convs_per_note")]
    pub rail_convs_per_note: u32,
    /// The folder the app was in when it last closed.
    ///
    /// Everything on screen — the ideas, the map, the Make tab, the digest —
    /// is scoped to one folder, so opening somewhere else than the last place
    /// looked like the work had vanished. Remembered rather than reset to Root,
    /// which is where a restart used to land, silently.
    #[serde(default = "default_current_folder")]
    pub current_folder: i64,
    /// The accent colour, as a hex string. Empty means the theme's own.
    pub accent: String,
    /// Whether the model's words keep a dimmed tint of the accent once the
    /// writer has accepted them. On, so what the model wrote stays visible in a
    /// page. Only how the page draws them: the mark is kept either way, so the
    /// switch reaches past accepts too.
    pub ai_tint_kept: bool,
    /// Whether the small markers beside a note are drawn: that it was made from
    /// a conversation, how much of it is on the map. On.
    pub show_markers: bool,
    /// The one-click instructions on the Make tab.
    ///
    /// Stored rather than compiled in, because the whole point of them is that
    /// the wording is yours to argue with: what makes a script sound like you
    /// and not like a content farm is exactly the part a default cannot know.
    pub presets: Vec<Preset>,
    /// Which OpenRouter provider each model goes through, by model id: an
    /// endpoint tag, or "sort:price" / "sort:throughput" / "sort:latency".
    /// See `llm::openai_compat::pin_router_routes`.
    pub router_routes: std::collections::BTreeMap<String, String>,
    /// The one-click questions on the Ask tab. The same shape as a Make
    /// preset; the format is ignored, since an answer is read, not filed.
    pub ask_presets: Vec<Preset>,
}

/// A named instruction, one button on the Make tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    /// Stable across renames, so editing the label does not orphan the entry.
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// What pressing it is meant to produce. Defaulted rather than required:
    /// every preset written before formats existed is in somebody's settings
    /// file already, and a missing field must not throw their wording away.
    #[serde(default)]
    pub format: OutputFormat,
}

impl Preset {
    fn new(id: &str, name: &str, prompt: &str, format: OutputFormat) -> Self {
        Self { id: id.into(), name: name.into(), prompt: prompt.trim().into(), format }
    }
}

/// What an instruction is asking the model to make.
///
/// Not a save-time choice, a write-time one. A deck and an essay are not the
/// same text in two wrappers — one is a sequence of slides with a title and
/// four short lines, the other is prose under headings — so the format has to
/// reach the model as well as the file writer.
///
/// Markdown is the default and the interchange: the model writes markdown
/// whatever is chosen, and `crate::export` turns it into the rest. Asking a
/// language model to emit a zip archive it has only ever read about is not a
/// feature, it is a bug with a progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Markdown,
    Pdf,
    Docx,
    Pptx,
}

impl OutputFormat {
    /// The format a stored or model-suggested name names. "odt" and "word"
    /// land on the Writer document deliberately: LibreOffice Writer and Word
    /// both open what `ooxml::docx` writes, and the model may ask for either
    /// by the name people call it.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "markdown" | "md" => Some(Self::Markdown),
            "pdf" => Some(Self::Pdf),
            "docx" | "word" | "writer" | "odt" => Some(Self::Docx),
            "pptx" | "slides" | "presentation" => Some(Self::Pptx),
            _ => None,
        }
    }

    /// The extension its file carries.
    pub fn ext(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Pdf => "pdf",
            Self::Docx => "docx",
            Self::Pptx => "pptx",
        }
    }
}

/// What the buttons say out of the box.
///
/// Few, deliberately. Six shipped presets are six guesses at what someone
/// wants to make, and a row of them reads as the menu rather than as a
/// starting point — the button that matters is the one that adds your own.
/// The instruction is written out in full rather than as a keyword, because
/// that is what makes it editable: whoever wants a blunter script can see the
/// sentence that made it polite and change that sentence.
pub fn default_presets() -> Vec<Preset> {
    vec![
        Preset::new(
            "book",
            "A book",
            "Write this as a book. Open with what the thinking is about, work through it \
             in chapters that follow the argument rather than the order it was said in, \
             and close with what it amounts to and what is still open. Keep the voice of \
             the transcripts — the phrasing, the bluntness, the way points get made. \
             Quote directly where the original wording is better than a paraphrase.",
            OutputFormat::Pdf,
        ),
        // The form of Industrial Society and Its Future, not its content. The
        // closing check is there because numbered prose fails in one way above
        // all: counts that restart, and cross-references to paragraphs that
        // say something else.
        Preset::new("dissection", "A dissection", DISSECTION, OutputFormat::Pdf),
    ]
}

const DISSECTION: &str = r#"
Write this as a dissection in the form of Industrial Society and Its Future: a long treatise made of short, numbered paragraphs, grouped under plain section headings, that takes the thinking in these transcripts apart and argues it through to its conclusions.

FORM
- Number every paragraph. The numbering runs straight through the whole document, 1, 2, 3 and on, and does not restart under a new heading. Section headings are not numbered and do not count as paragraphs.
- Each paragraph makes one point in roughly 2 to 6 sentences. If a paragraph is doing two things, split it.
- Headings are short and flat, in capitals: INTRODUCTION, THE PROBLEM WITH X, HOW Y WORKS, OBJECTIONS, WHAT FOLLOWS, and so on. Name them after what the material is actually about.
- Open with an INTRODUCTION of a few paragraphs that states the thesis bluntly in its first sentence and says what the rest will do.
- Close with a section on what follows from all this and what is still unresolved, then a short NOTES section. Notes are numbered 1, 2, 3, marked in the text as (Note 1), and each one qualifies or expands a point instead of repeating it.

VOICE
- Plain, dry, declarative. Short sentences. No flourishes, no rhetorical questions, no exclamation marks, no motivational language, no metaphors where a literal statement will do.
- Write in the first person plural ("we argue", "we call this") as the author of the treatise, but every position argued must be one the person actually took in the transcripts.
- When a key idea first comes up, give it a name and define it in one sentence, then use that exact term the same way every time after. Do not switch to synonyms.
- Build the argument step by step. Show the reasoning, not just the conclusion. Where it helps, give a concrete example from the transcripts.
- State the strongest objections to the argument and answer each one, or admit plainly where it can't be answered.
- Refer back to earlier points by number, as in "(see paragraph 14)". Only cite a paragraph that exists and actually says what you claim it says.
- Quote the person directly where their wording is sharper than yours, in quotation marks.

LIMITS
- This is about the form and the analytical manner only. Do not take on the original's subject, its politics, or its call to action, and never argue for violence or harm to anyone. The subject is whatever these transcripts are about.
- Do not invent positions, facts, statistics, sources or quotes. If the material doesn't support a section, leave it out or say in one paragraph that the material stops there.
- Be long because the material supports it, not by padding. No paragraph may restate an earlier one.

BEFORE YOU FINISH
Check three things and fix anything wrong: the paragraph numbers run in order with no gaps or repeats; every "(see paragraph N)" points at a paragraph that says what you claim; every (Note N) has a matching note and every note is cited.
"#;

/// The shipped presets put back, with every one the person wrote kept after
/// them. A preset counts as shipped by its id, so an edited original is
/// restored to its wording and a renamed one is not duplicated.
pub fn restore_default_presets(current: &[Preset]) -> Vec<Preset> {
    let shipped = default_presets();
    let own = current.iter().filter(|p| !shipped.iter().any(|d| d.id == p.id)).cloned();
    shipped.iter().cloned().chain(own).collect()
}

/// The questions the Ask tab offers before anything has been typed. Short,
/// and about the material rather than about making anything out of it.
pub fn default_ask_presets() -> Vec<Preset> {
    vec![
        Preset::new(
            "ask-summary",
            "What is this about?",
            "In a few paragraphs, what is the thinking in these conversations about, and \
             where has it got to?",
            OutputFormat::Markdown,
        ),
        Preset::new(
            "ask-open",
            "What is unresolved?",
            "List the questions these conversations raise and never settle, each with a \
             line on why it is still open.",
            OutputFormat::Markdown,
        ),
        Preset::new(
            "ask-contradictions",
            "Where do I contradict myself?",
            "Find the places where I say one thing in one conversation and something \
             incompatible in another. Quote both sides.",
            OutputFormat::Markdown,
        ),
        Preset::new(
            "ask-changed",
            "How has my view changed?",
            "Trace how my position on the main subjects here has moved over time, oldest \
             first, quoting what I said at each point.",
            OutputFormat::Markdown,
        ),
    ]
}

/// Where a fresh settings file, or one from before folders were remembered,
/// opens: Root.
fn default_current_folder() -> i64 {
    crate::store::ROOT_FOLDER
}

/// A switch that is on unless a settings file says otherwise.
fn default_true() -> bool {
    true
}

/// How many conversations the rail's recent section holds out of the box.
fn default_rail_recent() -> u32 {
    8
}

/// How many conversations show under each note out of the box.
fn default_rail_convs_per_note() -> u32 {
    2
}

/// How much room the map's nodes appear to have.
///
/// A zoom on the drawn map, not a layout: the same shape stands closer or
/// further back — the difference between a map you can read a single node out
/// of and one whose shape you can take in at a glance. Both are worth having
/// and neither is right for everyone, which is what makes it a setting rather
/// than a number in the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MapSpread {
    /// Room to breathe: the map drawn large, a node at a time.
    Loose,
    #[default]
    Balanced,
    /// The whole shape at a glance, ideas drawn close together.
    Tight,
}

/// How hard ideas of other conversations push each other apart inside a
/// grouped disc.
///
/// The same idea-to-idea force as `map_spread`, but between nodes that belong
/// to different conversations: off lets the groups blend, firm holds them as
/// separate piles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FamilyRepulsion {
    /// No extra push between conversations; the groups mingle.
    Off,
    Gentle,
    /// The default: groups hold together without crowding their neighbours.
    #[default]
    Firm,
    Strong,
}

/// How much of the app is on screen at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// One place at a time, reached from tabs. Less on screen, less to read.
    Simple,
    /// The map, the conversations and the ideas all around the talking.
    Advanced,
    /// Advanced's panels, dressed like Obsidian: an icon ribbon down the
    /// left edge, flat greys, tab-like panel heads. What a new install gets.
    #[default]
    Classic,
}

/// Whether the chat is asked to argue, or asked to stay out of the way.
///
/// Argument is the sharper tool for testing whether a thought holds up, and
/// it is wrong for someone who came to lay a thought out and look at it, not
/// defend it — a challenge lands as a fight when nobody asked for a debate.
/// Neither is a "better" default; they are for different reasons to be here,
/// and only the person having the conversation knows which one this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ChatStance {
    /// Nothing added. The model behaves exactly as it would anywhere else,
    /// because that is what most people arriving here already know how to
    /// talk to — and because a house voice is a preference, not a default
    /// anyone asked for. Only the navigation marker and the language line go
    /// out, and both are plumbing rather than character.
    #[default]
    Neutral,
    /// Find the weakest part of what was said and press on it. The app's
    /// original voice, and still the sharper tool for testing a thought.
    Challenge,
    /// Help structure and clarify without arguing the substance.
    Organize,
    /// Leave the thought itself alone and make the connections around it: how
    /// it relates to other things already said or already recorded. Commentary
    /// on the links, never a verdict on the point.
    Connect,
}

/// An extra way of answering, chosen on top of the stance. Any number of
/// them at once; each is one fixed sentence in the system prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnswerStyle {
    Brief,
    Examples,
    Questions,
    Plain,
    Steps,
    Analogies,
    /// Plain language and brevity together, for someone who finds the reply
    /// both wordy and abstract — the two failures travel together, since
    /// padding is what abstract phrasing looks like when it has room.
    Layman,
    /// Carry the person's thought one step past where they left it.
    Further,
}

/// The language the app works in.
///
/// A short list on purpose: these are the ones actually tested end to end,
/// through extraction, digests and quote verification. Adding a name here that
/// nobody has run a conversation in would be a promise rather than a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    English,
    Polish,
    Spanish,
}

/// The language every prompt is currently pinned to.
///
/// Held apart from the settings file because prompts are built deep inside the
/// extractor, the digest and the chat, in places that have no reason to know
/// what a settings file is. Threading one enum through all of them would touch
/// a dozen signatures to say one thing that never varies within a run.
static PINNED: std::sync::RwLock<Language> = std::sync::RwLock::new(Language::Auto);

/// Point every prompt at a language. Called when settings are loaded or saved.
pub fn pin_language(language: Language) {
    if let Ok(mut p) = PINNED.write() {
        *p = language;
    }
}

/// The pinned language, or `Auto` if nothing has pinned one.
pub fn pinned_language() -> Language {
    PINNED.read().map(|p| *p).unwrap_or_default()
}

/// The line to add to a prompt so the model answers in the chosen language.
///
/// Empty under `Auto`, where the existing rule — follow the source — stands.
///
/// Said twice, once in English and once in the language itself. The English
/// sentence is the one the model parses; the native one is the one that
/// actually moves it. A small quantised model reading a wall of English
/// instructions answers in English however plainly the English told it not to,
/// and a single imperative in the target language pulls harder than a
/// paragraph about it.
pub fn language_instruction() -> String {
    let language = pinned_language();
    let (Some(name), Some(native)) = (language.name(), language.imperative()) else {
        return String::new();
    };
    format!(
        "\n\n## Language: {name}\n\n\
         {native}\n\n\
         Write every field in {name}, whatever language the text you are given \
         is in: titles, claims, categories, reasoning, notes, all of it. The \
         one exception is a quote, which is copied character for character \
         from the source and never translated.\n"
    )
}

impl Language {
    /// The name to put in a prompt, in English, as the schemas expect.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Language::Auto => None,
            Language::English => Some("English"),
            Language::Polish => Some("Polish"),
            Language::Spanish => Some("Spanish"),
        }
    }

    /// Read one back from the database, where it is stored as the same
    /// lowercase word `serde` writes.
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "english" => Some(Language::English),
            "polish" => Some(Language::Polish),
            "spanish" => Some(Language::Spanish),
            // "auto" and "" both mean nobody has chosen, which is not the same
            // as choosing Auto for this folder in particular — the caller
            // falls back to the global setting either way.
            _ => None,
        }
    }

    /// The same instruction, written in the language it is asking for.
    pub fn imperative(self) -> Option<&'static str> {
        match self {
            Language::Auto => None,
            Language::English => Some("Write everything in English."),
            Language::Polish => Some("Pisz wszystko po polsku."),
            Language::Spanish => Some("Escribe todo en español."),
        }
    }
}

/// How a reply gets read out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Voice {
    #[default]
    Off,
    /// The machine's own speech, through whatever it already has installed.
    /// Nothing to download, and it respects the voice already configured.
    System,
    /// A downloaded neural voice (Piper). Better, at the cost of a download
    /// and a little CPU. Falls back to `System` if the voice is missing.
    Neural,
}

/// Knobs for the model that runs inside the app.
///
/// These are the ones that decide whether a 27B model is pleasant or painful
/// on a given machine, so they are settings rather than constants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Runtime {
    /// Layers handed to the GPU. 0 keeps everything on the CPU.
    pub gpu_layers: u32,
    /// Tokens of context to allocate. Bonsai carries 262K, but reserving all
    /// of it costs memory that most conversations never use.
    pub context_length: u32,
    /// Keep the key/value cache in GPU memory. Faster, at the cost of VRAM
    /// that the chat model may want for itself.
    pub kv_cache_on_gpu: bool,
    /// Hold the weights in memory between sessions instead of unloading.
    /// Avoids a reload on every conversation, at the cost of holding the RAM.
    pub keep_in_memory: bool,
    /// CPU threads. 0 lets llama.cpp decide from the machine.
    pub threads: u32,
    /// How many sequences are processed at once. Above one, two conversations
    /// can be answered in parallel; each costs its own slice of the context.
    pub parallel: u32,
    /// Logical batch: how many prompt tokens are handed to the backend at
    /// once. This is the one that decides how fast a long prompt is read.
    pub batch_size: u32,
    /// Physical batch: how many of those are actually computed in one pass.
    /// Bounded by memory rather than by throughput, and rarely worth raising.
    pub ubatch_size: u32,
    /// One KV cache shared across slots instead of one each. With several
    /// slots this is the difference between the cache fitting and not.
    pub kv_unified: bool,
    /// Fused attention kernels: faster and lighter on memory where the backend
    /// has them, and ignored where it does not.
    pub flash_attention: bool,
    /// Lock the weights in RAM so the OS cannot page them out. Costly on a
    /// machine that is already short, and a large win on one that is not.
    pub mlock: bool,
    /// How adventurous the wording is. Sampling settings apply to the model
    /// the app runs; a hosted provider has its own.
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    /// Pressure against repeating itself. 1.0 is off.
    pub repeat_penalty: f32,
    /// How the key/value cache is stored. `q8_0` halves its memory for a
    /// difference nobody can read, which is room for more context or more
    /// layers on the card. Quantised caches need flash attention.
    pub kv_cache_type: KvCacheType,
    /// Smallest shared chunk, in tokens, llama-server will shift into place
    /// from the cache rather than read again. 0 is off. Every read starts with
    /// the same long instructions, and this is what stops paying for them twice.
    pub cache_reuse: u32,
    /// A small GGUF from the same family as the main model, for speculative
    /// decoding. Empty is off. The small one guesses a run of tokens and the
    /// big one checks them in one pass — structured JSON is predictable enough
    /// that most guesses land.
    pub draft_model: String,
    /// Longest run the draft model may guess before the big one checks.
    pub draft_max: u32,
    /// Context Ollama is asked to allocate. Its own default is small enough to
    /// cut a long transcript off without saying so, and a size that changes
    /// between requests makes it reload the model.
    pub ollama_context: u32,
}

/// Storage for the key/value cache. llama.cpp's names, as its flags take them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KvCacheType {
    F16,
    #[default]
    Q8_0,
    Q4_0,
}

impl KvCacheType {
    pub fn flag(self) -> &'static str {
        match self {
            KvCacheType::F16 => "f16",
            KvCacheType::Q8_0 => "q8_0",
            KvCacheType::Q4_0 => "q4_0",
        }
    }
}

/// Context a fresh install allocates, for the app's model and for Ollama.
///
/// The old 8K could not hold a read: the instructions, the transcript and the
/// 5,000 tokens extraction may write all have to fit, and a real conversation
/// cut the answer off until someone found the slider. With the cache stored as
/// `q8_0` this is still a fraction of what the models carry.
const DEFAULT_CONTEXT: u32 = 32_768;
/// The default before `DEFAULT_CONTEXT`, raised once on load where it was
/// never changed.
const OLD_DEFAULT_CONTEXT: u32 = 8_192;

impl Default for Runtime {
    fn default() -> Self {
        Self {
            // Conservative on purpose: the extraction model and the chat model
            // already contend for one card, and a bad default here shows up as
            // a crash rather than as slowness.
            gpu_layers: 0,
            context_length: DEFAULT_CONTEXT,
            // On. The cache is several gigabytes at a large context, and left
            // in system memory every token of it crosses the bus. It was off
            // out of caution about VRAM and the caution cost more than it
            // saved.
            kv_cache_on_gpu: true,
            keep_in_memory: true,
            threads: 0,
            parallel: 4,
            // llama.cpp's own defaults. The previous 512 was this app halving
            // the logical batch for no reason, which quartered how fast a long
            // prompt was read.
            batch_size: 2048,
            ubatch_size: 512,
            kv_unified: true,
            flash_attention: true,
            mlock: false,
            // llama.cpp's own defaults. Anything else here would be this app
            // quietly having an opinion about how every model should sound.
            temperature: 0.8,
            top_p: 0.95,
            top_k: 40,
            repeat_penalty: 1.1,
            kv_cache_type: KvCacheType::Q8_0,
            cache_reuse: 256,
            draft_model: String::new(),
            draft_max: 16,
            ollama_context: DEFAULT_CONTEXT,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            ui_scale: 100,
            ui_scale_rebased: true,
            context_rebased: true,
            ai_tint_rebased: true,
            auto_file: false,
            idle_minutes: 10,
            transcripts_dir: String::new(),
            chat: None,
            extraction: None,
            call_mode: false,
            voice: Voice::Off,
            voice_id: "libritts_r".into(),
            recall: true,
            reasoning: false,
            reasoning_auto: false,
            language: Language::Auto,
            // The plain model, unprompted. A house voice is a preference,
            // not something anyone asked for on arrival — and "argues with
            // you" is a strong thing to be by default.
            chat_stance: ChatStance::Neutral,
            answer_styles: Vec::new(),
            call_silence_seconds: 0.7,
            mic_timeout_seconds: 0,
            runtime: Runtime::default(),
            layout: Layout::default(),
            show_crash_notice: true,
            show_explanations: false,
            ask_why: true,
            learning_mode: false,
            map_spread: MapSpread::default(),
            map_family_repulsion: FamilyRepulsion::default(),
            map_lock_nodes: false,
            advanced_swap: false,
            show_timing: false,
            quick_tune: true,
            helper: true,
            helper_asks_first: true,
            digest_talks: false,
            auto_title: true,
            rail_recent_count: default_rail_recent(),
            rail_convs_per_note: default_rail_convs_per_note(),
            current_folder: crate::store::ROOT_FOLDER,
            accent: String::new(),
            ai_tint_kept: true,
            show_markers: true,
            presets: default_presets(),
            router_routes: Default::default(),
            ask_presets: default_ask_presets(),
        }
    }
}

impl Settings {
    fn path(dir: &Path) -> PathBuf {
        dir.join("settings.json")
    }

    /// Read settings, falling back to defaults.
    ///
    /// A corrupt or half-written file yields defaults rather than an error: it
    /// is a preferences file, and refusing to start over it would be absurd.
    pub fn load(dir: &Path) -> Self {
        let mut loaded: Self = std::fs::read_to_string(Self::path(dir))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        if !loaded.ui_scale_rebased {
            // The old percentage of the old reference is the new percentage of
            // a reference a quarter larger, so the interface keeps its size.
            loaded.ui_scale = (loaded.ui_scale * 4 / 5).clamp(70, 130);
            loaded.ui_scale_rebased = true;
        }
        if !loaded.context_rebased {
            // Only a context nobody touched: one someone chose stays theirs.
            let rt = &mut loaded.runtime;
            if rt.context_length == OLD_DEFAULT_CONTEXT {
                rt.context_length = DEFAULT_CONTEXT;
            }
            if rt.ollama_context == OLD_DEFAULT_CONTEXT {
                rt.ollama_context = DEFAULT_CONTEXT;
            }
            loaded.context_rebased = true;
        }
        if !loaded.ai_tint_rebased {
            // The tint was off by default, so an old file's `false` is almost
            // always the default and not a choice. Turned on once; switching it
            // off afterwards sticks.
            loaded.ai_tint_kept = true;
            loaded.ai_tint_rebased = true;
        }
        // Pin here rather than at the call site: every way into the app reads
        // settings, and only one of them would remember to do this.
        pin_language(loaded.language);
        crate::llm::ollama::pin_runtime(&loaded.runtime);
        crate::llm::openai_compat::pin_router_routes(loaded.router_routes.clone());
        loaded
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let body = serde_json::to_string_pretty(self)?;
        // Write beside, then rename, so an interrupted save cannot leave a
        // truncated file that reads back as defaults.
        let tmp = Self::path(dir).with_extension("json.tmp");
        std::fs::write(&tmp, body)?;
        std::fs::rename(tmp, Self::path(dir))
    }

    /// Where transcripts should be written.
    pub fn transcripts_path(&self, default_dir: &Path) -> PathBuf {
        if self.transcripts_dir.trim().is_empty() {
            default_dir.to_path_buf()
        } else {
            PathBuf::from(&self.transcripts_dir)
        }
    }

    pub fn idle_timeout(&self) -> std::time::Duration {
        // A zero timeout would archive a session the moment you paused to think,
        // which is exactly when people pause.
        std::time::Duration::from_secs(60 * self.idle_minutes.max(1) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory per test. Tests run in parallel, and sharing one meant they
    /// deleted each other's files mid-run.
    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ig-settings-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trips() {
        let dir = tmpdir("round");
        let mut s = Settings { theme: Theme::Dark, idle_minutes: 5, ..Settings::default() };
        s.chat = Some(ModelChoice {
            kind: LocalKind::LmStudio,
            host: "http://x/v1".into(),
            model: "m".into(),
        });
        s.save(&dir).unwrap();

        let back = Settings::load(&dir);
        assert_eq!(back.theme, Theme::Dark);
        assert_eq!(back.idle_minutes, 5);
        assert_eq!(back.chat.unwrap().model, "m");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_ai_tint_is_on_by_default_and_turned_on_once_for_an_old_file() {
        assert!(Settings::default().ai_tint_kept);
        let dir = tmpdir("tint");
        std::fs::write(Settings::path(&dir), r#"{"ai_tint_kept":false}"#).unwrap();
        let back = Settings::load(&dir);
        assert!(back.ai_tint_kept, "the old default is replaced");
        assert!(back.ai_tint_rebased);

        // Once migrated, switching it off is respected.
        let mut s = back;
        s.ai_tint_kept = false;
        s.save(&dir).unwrap();
        assert!(!Settings::load(&dir).ai_tint_kept);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_untouched_old_context_is_raised_once() {
        let dir = tmpdir("context");
        let old = r#"{"runtime":{"context_length":8192,"ollama_context":16384}}"#;
        std::fs::write(Settings::path(&dir), old).unwrap();
        let back = Settings::load(&dir);
        assert_eq!(back.runtime.context_length, DEFAULT_CONTEXT);
        assert_eq!(back.runtime.ollama_context, 16384, "a chosen size stays");
        assert!(back.context_rebased);

        // Once migrated, choosing 8K again is respected.
        let mut s = back;
        s.runtime.context_length = OLD_DEFAULT_CONTEXT;
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir).runtime.context_length, OLD_DEFAULT_CONTEXT);
        assert_eq!(Settings::default().runtime.context_length, DEFAULT_CONTEXT);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_corrupt_file_yields_defaults_rather_than_failing() {
        let dir = tmpdir("corrupt");
        std::fs::write(Settings::path(&dir), "{ not json").unwrap();
        assert_eq!(Settings::load(&dir).idle_minutes, 10);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_fields_fall_back_rather_than_wiping_the_file() {
        // An older settings file, or one edited by hand, must still load.
        let dir = tmpdir("partial");
        std::fs::write(Settings::path(&dir), r#"{"idle_minutes": 7}"#).unwrap();
        let s = Settings::load(&dir);
        assert_eq!(s.idle_minutes, 7);
        assert_eq!(s.theme, Theme::Auto);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A settings file from before the map's other arrangements were removed
    /// still carries a `map_style`. It must load — the key is ignored, not
    /// treated as corrupt, or choosing Galaxy once would reset every setting.
    #[test]
    fn a_removed_map_style_does_not_wipe_the_file() {
        let dir = tmpdir("map-style");
        std::fs::write(Settings::path(&dir), r#"{"idle_minutes": 7, "map_style": "galaxy"}"#)
            .unwrap();
        let s = Settings::load(&dir);
        assert_eq!(s.idle_minutes, 7);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Coming back to an unfinished conversation is the default behaviour.
    #[test]
    fn nothing_is_filed_by_itself_unless_asked() {
        assert!(!Settings::default().auto_file);
    }

    /// The crash notice is on for a new install and for a settings file
    /// written before it existed — it must not read as "off" just because the
    /// file predates the field.
    #[test]
    fn the_crash_notice_starts_on() {
        assert!(Settings::default().show_crash_notice);
        let dir = tmpdir("crash-notice");
        std::fs::write(Settings::path(&dir), r#"{"idle_minutes": 7}"#).unwrap();
        assert!(Settings::load(&dir).show_crash_notice);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Naming notes is on for a new install and for a settings file written
    /// before the switch existed, and a file that turned it off stays off.
    #[test]
    fn automatic_titles_start_on_and_a_file_can_turn_them_off() {
        assert!(Settings::default().auto_title);
        let dir = tmpdir("auto-title");
        std::fs::write(Settings::path(&dir), r#"{"idle_minutes": 7}"#).unwrap();
        assert!(Settings::load(&dir).auto_title);
        std::fs::write(Settings::path(&dir), r#"{"auto_title": false}"#).unwrap();
        assert!(!Settings::load(&dir).auto_title);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A language nobody chose is a language the source decides.
    #[test]
    fn language_starts_out_following_the_text() {
        assert_eq!(Settings::default().language, Language::Auto);
        assert_eq!(Language::Auto.name(), None);
    }

    /// The pinned language is what reaches the prompts, or nothing at all.
    #[test]
    fn pinning_a_language_puts_its_name_in_the_prompt() {
        pin_language(Language::Polish);
        assert!(language_instruction().contains("Polish"));
        pin_language(Language::Auto);
        assert!(language_instruction().is_empty());
    }

    #[test]
    fn idle_timeout_never_collapses_to_nothing() {
        let s = Settings { idle_minutes: 0, ..Settings::default() };
        assert_eq!(s.idle_timeout().as_secs(), 60, "a pause to think is not the end");
    }

    /// Putting the originals back must not cost the person their own.
    #[test]
    fn restoring_presets_keeps_the_ones_you_wrote() {
        let mut edited = default_presets()[0].clone();
        edited.prompt = "shorter".into();
        let mine = Preset::new("mine", "Mine", "my words", OutputFormat::Markdown);
        let back = restore_default_presets(&[edited, mine.clone()]);

        let ids: Vec<&str> = back.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["book", "dissection", "mine"]);
        assert_eq!(back[0], default_presets()[0], "an edited original goes back to its wording");
        assert_eq!(back[2], mine);
    }

    #[test]
    fn transcripts_default_when_unset() {
        let s = Settings::default();
        assert_eq!(s.transcripts_path(Path::new("/tmp/def")), PathBuf::from("/tmp/def"));
    }
}
