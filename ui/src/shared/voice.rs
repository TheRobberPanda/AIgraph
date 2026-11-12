//! Speaking replies aloud, and letting a reply open part of the app.
//!
//! Two voices. The machine's own is the default and the fallback: it needs no
//! download and it uses whatever voice and rate is already configured, which
//! for anyone who relies on speech is usually what they have already tuned.
//! The downloaded one sounds better and is synthesised in the backend.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::LazyLock;

use fancy_regex::{Captures, Regex};
use leptos::prelude::*;
use wasm_bindgen::prelude::*;

use crate::local::{now_ms, Bus};
use crate::shared::settings::{speak_neural, stop_neural, voice_status, warm_voice};

/// Whether the downloaded voice is on disk, so a call can use it — and, if it
/// is, load it now rather than in front of the first sentence of the answer.
pub async fn downloaded_voice_ready() -> bool {
    match voice_status().await {
        Ok(s) if s.installed => {
            leptos::task::spawn_local(async {
                let _ = warm_voice().await;
            });
            true
        }
        _ => false,
    }
}

/// Where a reply asked the app to go ("map" | "ideas" | "conversations"), and
/// the reply with the marker removed.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub open: Option<String>,
    pub text: String,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

fn is_match(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)^\s*(?:\*\*|__|`)?\[\[open:(map|ideas|conversations)\]\](?:\*\*|__|`)?\s*")
});
/// Any complete marker, with bold or code wrapped round it, for removal.
static WRAPPED: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)[ \t]*(?:\*\*|__|`)?\[\[open:(?:map|ideas|conversations)\]\](?:\*\*|__|`)?[ \t]*")
});

/// Pull a navigation marker off the front of a reply.
///
/// The marker is stripped before anything is displayed or archived, so the
/// transcript keeps what was actually said and not the app's own plumbing.
/// Only a marker opening the reply opens anything. One anywhere else is a
/// model tacking it on unasked, so it is removed but not acted on.
pub fn parse_reply(text: &str) -> Parsed {
    let (open, rest) = match MARKER.captures(text) {
        Ok(Some(m)) => (Some(m[1].to_lowercase()), &text[m.get(0).map_or(0, |w| w.end())..]),
        _ => (None, text),
    };
    let rest = WRAPPED.replace_all(rest, |c: &Captures| {
        let whole = c.get(0).expect("a match");
        let before = &rest[..whole.start()];
        let after = &rest[whole.end()..];
        // Words on both sides stay apart.
        let joins = before.chars().last().is_some_and(|c| !c.is_whitespace())
            && after.chars().next().is_some_and(char::is_alphanumeric);
        if joins { " " } else { "" }
    });
    Parsed { open, text: rest.trim().to_string() }
}

fn place(target: &str) -> &'static str {
    match target {
        "map" => "map|graph",
        "ideas" => "ideas?|notes?",
        _ => "conversations?|chats?|talks?|history",
    }
}

const ASK: &str = r"open|show|see|view|go\s+to|take\s+me\s+to|bring\s+up|pull\s+up|switch\s+to|look\s+at";

/// Whether the person's own message asked to see `target` — a request word
/// followed, within a few words, by the place. Naming the place is not
/// enough: "the map of my life" is a thought, "open the map" is a request. A
/// marker the model wrote without this is ignored.
pub fn asked_to_open(message: &str, target: &str) -> bool {
    let request = re(&format!(r"(?i)\b(?:{ASK})\b(?:\W+\w+){{0,3}}?\W+(?:{})\b", place(target)));
    let negated = |at: usize| {
        let before = &message[..at];
        let said = before.trim_end();
        if said.len() == before.len() {
            return false;
        }
        let said = said.to_lowercase();
        said.ends_with("n't")
            || ["not", "never", "dont"].iter().any(|w| {
                said.strip_suffix(w)
                    .is_some_and(|rest| !rest.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_'))
            })
    };
    request.find_iter(message).flatten().any(|m| !negated(m.start()))
}

static OPENING_LINE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?im)^\s*(?:ok(?:ay)?[,.!]?\s*)?opening\b[^.\n!]{0,40}[.!]?\s*$")
});

/// A reply that only announces a place opening — "Opening the map." — says
/// something untrue once its marker is ignored, so that line goes too.
pub fn drop_opening_line(text: &str) -> String {
    OPENING_LINE.replace_all(text, "").trim().to_string()
}

const OPENERS: [&str; 3] = ["[[open:map]]", "[[open:ideas]]", "[[open:conversations]]"];

/// A reply as it should look on screen while it is still arriving.
///
/// `parse_reply` can only run once the whole answer is back, so until then
/// the marker was on the screen — the app's own plumbing typed out a
/// character at a time. So complete markers go, wherever they landed, and
/// anything that is still only a *fragment* of a marker — at the head of the
/// reply, or starting a line — shows as nothing. It either completes and is
/// dropped, or it turns out to be something that was actually said and
/// appears whole on the next chunk.
pub fn visible_reply(text: &str) -> String {
    let stripped = WRAPPED.replace_all(text, " ").into_owned();
    let lower = stripped.to_lowercase();
    // The head of the reply first: a marker being typed there is mid-word.
    let head = lower.trim_start();
    if !head.is_empty() && OPENERS.iter().any(|o| o.starts_with(head)) {
        return String::new();
    }
    // Then a half-arrived marker opening any later paragraph. Lowercasing can
    // change a text's length, so the cut is only made where it cannot have.
    if lower.len() == stripped.len() {
        if let Some(at) = lower.rfind("[[open") {
            let opens_line = at == 0 || stripped[..at].trim_end_matches([' ', '\t']).ends_with('\n');
            if opens_line && OPENERS.iter().any(|o| o.starts_with(&lower[at..])) {
                return stripped[..at].to_string();
            }
        }
    }
    stripped
}

static RECALL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\[\[\s*recall\s*:\s*\d+\s*\]\]"));
static CODE_BLOCK: LazyLock<Regex> = LazyLock::new(|| re(r"```[\s\S]*?```"));
static LINK: LazyLock<Regex> = LazyLock::new(|| re(r"\[([^\]]+)\]\([^)]*\)"));

/// Strip markdown that has no spoken equivalent, so it isn't read out.
fn for_speech(text: &str) -> String {
    let t = MARKER.replace(text, "");
    let t = RECALL.replace_all(&t, "");
    let t = CODE_BLOCK.replace_all(&t, " ");
    let t: String = t.chars().filter(|c| !"*_`#>".contains(*c)).collect();
    let t = LINK.replace_all(&t, "$1");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

thread_local! {
    /// Sentences waiting to be spoken.
    ///
    /// A reply is generated at twenty-odd tokens a second, so waiting for all
    /// of it before saying any of it is several seconds of silence at the
    /// exact moment a call feels broken. Spoken a sentence at a time as they
    /// arrive, the wait is the first sentence rather than the whole answer.
    static QUEUE: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
    static DRAINING: Cell<bool> = const { Cell::new(false) };
    /// Bumped on stop, so a drain in flight knows it has been cancelled.
    static GENERATION: Cell<u32> = const { Cell::new(0) };
    /// Told when speech starts and stops, so a "stop talking" button can
    /// appear only while there is something to stop.
    pub static SPEAKING: Bus<bool> = const { Bus::new() };
    /// What has been read out lately, to recognise it coming back in.
    ///
    /// Without echo cancellation the microphone hears the speakers. The voice
    /// detector took the reply's own voice for someone talking over it, and
    /// the transcriber would have sent the reply back as the next question.
    static SPOKEN_LATELY: RefCell<String> = const { RefCell::new(String::new()) };
    /// When the last piece finished, since the tail of it is still in the room.
    static LAST_SPOKE_AT: Cell<f64> = const { Cell::new(0.0) };
}

/// Whether something is being read out right now.
pub fn is_speaking() -> bool {
    DRAINING.get()
}

fn announce(on: bool) {
    SPEAKING.with(|b| b.emit(on));
}

static SENTENCE_END: LazyLock<Regex> =
    LazyLock::new(|| re(r#"([.!?\u{2026}]+["')\]]?\s|\n+)"#));

/// Split off whatever complete sentences are at the front of a growing text.
/// Returns them, and what is left.
pub fn take_sentences(buffer: &str) -> (Vec<String>, String) {
    let mut spoken = Vec::new();
    let mut rest = buffer;
    // A sentence ends at .?!… or a newline, followed by space or end.
    // Decimals and abbreviations get through occasionally; the cost of that
    // is a pause in the wrong place, against seconds of silence.
    while let Ok(Some(m)) = SENTENCE_END.find(rest) {
        let piece = rest[..m.end()].trim();
        if !piece.is_empty() {
            spoken.push(piece.to_string());
        }
        rest = &rest[m.end()..];
    }
    (spoken, rest.to_string())
}

/// Say one piece now, or as soon as whatever is being said finishes.
pub fn speak_next(text: &str, neural: bool) {
    let said = for_speech(text);
    if said.is_empty() {
        return;
    }
    remember(&said);
    QUEUE.with(|q| q.borrow_mut().push_back(said));
    if !DRAINING.get() {
        leptos::task::spawn_local(drain(neural));
    }
}

async fn drain(neural: bool) {
    DRAINING.set(true);
    announce(true);
    let mine = GENERATION.get();
    while GENERATION.get() == mine {
        let Some(next) = QUEUE.with(|q| q.borrow_mut().pop_front()) else { break };
        let first = if neural { speak_neural(&next).await } else { say_with_system_voice(&next, None).await };
        if first.is_err() {
            // A voice that fails should not take the rest of the answer with
            // it: each one falls back to the other.
            if GENERATION.get() != mine {
                break;
            }
            let _ = if neural { say_with_system_voice(&next, None).await } else { speak_neural(&next).await };
        }
    }
    // Only if this drain is still the live one: a stop bumps the generation
    // and a new drain may already have started, and clearing its flag would
    // let a third run alongside it.
    if GENERATION.get() == mine {
        DRAINING.set(false);
        LAST_SPOKE_AT.set(now_ms());
        announce(false);
    }
}

fn synth() -> Option<web_sys::SpeechSynthesis> {
    // The property is missing altogether on some webviews.
    let has = js_sys::Reflect::has(&window(), &"speechSynthesis".into()).unwrap_or(false);
    if has { window().speech_synthesis().ok() } else { None }
}

/// Resolves when the utterance has finished, so the queue paces itself.
///
/// Fails when the machine's voice never starts. WebKitGTK exposes
/// `speechSynthesis` even where nothing behind it can make a sound, and an
/// utterance there neither ends nor errors: the queue waited on it forever
/// and a call answered in silence. Failing hands the sentence to the
/// downloaded voice instead.
async fn say_with_system_voice(said: &str, on_start: Option<Rc<dyn Fn()>>) -> Result<(), String> {
    let synth = synth().ok_or("no system voice")?;
    let utterance =
        web_sys::SpeechSynthesisUtterance::new_with_text(said).map_err(|_| "no system voice")?;
    let settle: Rc<RefCell<Option<(js_sys::Function, js_sys::Function)>>> = Rc::default();
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        *settle.borrow_mut() = Some((resolve, reject));
    });
    // Whichever comes first settles it; the rest find nothing left to call.
    let finish = {
        let settle = settle.clone();
        move |ok: bool| {
            if let Some((resolve, reject)) = settle.borrow_mut().take() {
                let _ = if ok { resolve.call0(&JsValue::NULL) } else { reject.call0(&JsValue::NULL) };
            }
        }
    };
    let started = Rc::new(Cell::new(false));
    let no_start = {
        let (started, synth, finish) = (started.clone(), synth.clone(), finish.clone());
        set_timeout_with_handle(
            move || {
                if !started.get() {
                    synth.cancel();
                    finish(false);
                }
            },
            std::time::Duration::from_millis(2500),
        )
        .ok()
    };
    let on_started = {
        let started = started.clone();
        Closure::<dyn FnMut()>::new(move || {
            started.set(true);
            if let Some(f) = &on_start {
                f();
            }
        })
    };
    let on_end = {
        let finish = finish.clone();
        Closure::<dyn FnMut()>::new(move || finish(true))
    };
    let on_error = {
        let started = started.clone();
        Closure::<dyn FnMut()>::new(move || finish(started.get()))
    };
    utterance.set_onstart(Some(on_started.as_ref().unchecked_ref()));
    utterance.set_onend(Some(on_end.as_ref().unchecked_ref()));
    utterance.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    synth.speak(&utterance);
    let outcome = wasm_bindgen_futures::JsFuture::from(promise).await;
    if let Some(t) = no_start {
        t.clear();
    }
    utterance.set_onstart(None);
    utterance.set_onend(None);
    utterance.set_onerror(None);
    outcome.map(|_| ()).map_err(|_| "the system voice did not start".to_string())
}

fn remember(said: &str) {
    SPOKEN_LATELY.with(|s| {
        let mut s = s.borrow_mut();
        s.push(' ');
        s.push_str(said);
        let extra = s.chars().count().saturating_sub(2000);
        if extra > 0 {
            *s = s.chars().skip(extra).collect();
        }
    });
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether a phrase that was just heard is the app's own voice.
///
/// Only while speaking or just after. Most of its words appearing in what
/// was read counts, rather than an exact match, because transcription of
/// speech played through a speaker is never word-perfect.
pub fn is_echo(heard: &str) -> bool {
    if !DRAINING.get() && now_ms() - LAST_SPOKE_AT.get() > 1500.0 {
        return false;
    }
    let said: HashSet<String> = SPOKEN_LATELY.with(|s| words(&s.borrow())).into_iter().collect();
    let h = words(heard);
    if h.is_empty() {
        return true;
    }
    let hits = h.iter().filter(|w| said.contains(*w)).count();
    hits as f64 / h.len() as f64 >= 0.6
}

/// Read a reply out. Any reply already being spoken is cut off first.
///
/// The downloaded voice falls back to the system one on any failure — a
/// missing voice file or no audio device should cost the neural quality, not
/// the speech. Returns whether any voice actually started.
pub async fn speak(text: &str, neural: bool) -> bool {
    let said = for_speech(text);
    if said.is_empty() {
        return true;
    }
    stop_speaking();
    remember(&said);
    let mine = GENERATION.get();
    let live = move || GENERATION.get() == mine;
    let started = Rc::new(Cell::new(false));
    let begin: Rc<dyn Fn()> = {
        let started = started.clone();
        Rc::new(move || {
            if live() {
                started.set(true);
                announce(true);
            }
        })
    };
    // Loading the downloaded voice takes a few seconds the first time, so
    // "speaking" is only announced once it is ready.
    let downloaded = || {
        let (said, begin) = (said.clone(), begin.clone());
        async move {
            warm_voice().await?;
            if !live() {
                return Ok(());
            }
            begin();
            speak_neural(&said).await
        }
    };
    let system = || {
        let (said, begin) = (said.clone(), begin.clone());
        async move { say_with_system_voice(&said, Some(begin)).await }
    };
    let first = if neural { downloaded().await } else { system().await };
    if first.is_err() && live() && !started.get() {
        let _ = if neural { system().await } else { downloaded().await };
    }
    if !live() {
        return true;
    }
    LAST_SPOKE_AT.set(now_ms());
    announce(false);
    started.get()
}

pub fn stop_speaking() {
    GENERATION.set(GENERATION.get().wrapping_add(1));
    QUEUE.with(|q| q.borrow_mut().clear());
    if let Some(s) = synth() {
        s.cancel();
    }
    leptos::task::spawn_local(async {
        let _ = stop_neural().await;
    });
    DRAINING.set(false);
    announce(false);
}

/// Whether this machine can speak at all — the setting is hidden if not.
pub fn can_speak() -> bool {
    synth().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_marker_opening_the_reply_opens_anything() {
        let p = parse_reply("[[open:map]] Here it is.");
        assert_eq!(p.open.as_deref(), Some("map"));
        assert_eq!(p.text, "Here it is.");
        let p = parse_reply("Here it is. **[[open:ideas]]**");
        assert_eq!(p.open, None);
        assert_eq!(p.text, "Here it is.");
        assert_eq!(parse_reply("one[[open:map]]two").text, "one two");
    }

    #[test]
    fn asking_and_naming_are_told_apart() {
        assert!(asked_to_open("can you open the map", "map"));
        assert!(!asked_to_open("the map of my life is strange", "map"));
        assert!(!asked_to_open("do not open the map", "map"));
        assert!(asked_to_open("show me my old chats", "conversations"));
    }

    #[test]
    fn a_half_arrived_marker_shows_as_nothing() {
        assert_eq!(visible_reply("[[open:ma"), "");
        assert_eq!(visible_reply("Sure.\n[[open:conv"), "Sure.\n");
        assert_eq!(visible_reply("See [[ok]] this"), "See [[ok]] this");
    }

    #[test]
    fn sentences_come_off_the_front_as_they_complete() {
        let (spoken, rest) = take_sentences("One. Two! And thr");
        assert_eq!(spoken, ["One.", "Two!"]);
        assert_eq!(rest, "And thr");
        assert_eq!(drop_opening_line("Okay, opening the map.\nAlso this."), "Also this.");
        assert_eq!(for_speech("**Bold** and [a link](x)."), "Bold and a link.");
    }
}
