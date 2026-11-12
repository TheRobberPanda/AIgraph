//! Every talk with Bubik, kept — in their own section of the rail, not in the
//! store with the conversations.
//!
//! Talking to him used to evaporate: the bubble closed and whatever was said
//! in it was gone. Then each talk was filed as an ordinary conversation, which
//! put a hundred talks with a tree into the same bin the person sorts their
//! real work in. So they are not conversations at all any more: the
//! transcript is kept here, shown in the rail under his name, and nothing
//! reads it for ideas.
//!
//! Kept is not the same as findable, though. So when nothing else is using
//! the model, he goes back over the ones he has not looked at yet and says
//! how much each one actually mattered to the person — not how interesting it
//! is, how much of *them* is in it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::local::{now_iso, now_ms, store, stored, Bus};
use crate::shared::chat::{delete_session, rename_session};
use crate::shared::helper::{helper_send, memories, parse_reply, HelperMessage};
use crate::shared::ideas::reextract_session;
use crate::shared::imports::import_conversation;
use crate::shared::settings::get_settings;
use crate::shared::small::session_turns;

/// One talk, as it was kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Talk {
    /// Ours, not the store's: these are not conversations.
    pub id: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub saved_at: String,
    /// The whole transcript. This is the only copy. Missing only on old
    /// records still waiting to be migrated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// 0–100: how much of the person is in it. Set on a quiet pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<f64>,
    /// His one line on why, shown under the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranked_at: Option<String>,
    /// Talks filed as archived conversations, before they moved here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<i64>,
    /// The conversation it was filed as for the digest to read, once it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_as: Option<i64>,
}

impl Talk {
    /// The transcript; empty on a record not migrated yet.
    pub fn body(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }
}

const KEY: &str = "bubik.talks";

thread_local! {
    /// A talk kept, weighed or forgotten: the rail reads them again.
    pub static TALKS_CHANGED: Bus<()> = const { Bus::new() };
}

/// Raw records, migrated ones included — only this file reads these.
fn raw() -> Vec<Talk> {
    let Some(Value::Array(items)) = stored(KEY).and_then(|s| serde_json::from_str(&s).ok()) else {
        return Vec::new();
    };
    items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect()
}

pub fn talks() -> Vec<Talk> {
    collapse(raw().into_iter().filter(|t| t.text.is_some()).collect())
}

/// Text compared without the whitespace that differs between saves.
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn head(s: &str) -> String {
    s.chars().take(200).collect()
}

/// One talk, once. The bubble files the same talk from several places at
/// once (closing, the window going, standing still), and each could save
/// before the others heard its id — so a talk that is the start of a longer
/// one is an earlier copy of it, not a talk of its own.
fn collapse(list: Vec<Talk>) -> Vec<Talk> {
    let keys: Vec<String> = list.iter().map(|t| norm(t.body())).collect();
    let superseded = |i: usize| {
        (0..list.len()).any(|j| {
            if j == i {
                return false;
            }
            let (a, b) = (&keys[i], &keys[j]);
            // The same talk saved twice, one copy further along — or the same
            // opening, answered again after a failed send or a reworded reply.
            let same = b.starts_with(a.as_str())
                || a.starts_with(b.as_str())
                || (list[i].title == list[j].title && head(a) == head(b));
            // Keep the longer copy; between equals, the later one.
            same && (b.len() > a.len() || (b.len() == a.len() && j > i))
        })
    };
    let keep: Vec<bool> = (0..list.len()).map(|i| !superseded(i)).collect();
    list.into_iter().zip(keep).filter(|(_, k)| *k).map(|(t, _)| t).collect()
}

/// The kept talk this transcript grew out of, if any.
fn earlier_copy(text: &str) -> Option<Talk> {
    let n = norm(text);
    talks().into_iter().find(|t| n.starts_with(&norm(t.body())))
}

fn write(list: Vec<Talk>) {
    // Old records still waiting to be migrated have no text to compare.
    let (whole, mut all): (Vec<Talk>, Vec<Talk>) = list.into_iter().partition(|t| t.text.is_some());
    all.extend(collapse(whole));
    let kept = &all[all.len().saturating_sub(200)..];
    // Nothing else holds these, so a full store loses the talk. Better that
    // than a failure on the way out of a bubble.
    if let Ok(s) = serde_json::to_string(kept) {
        store(KEY, &s);
    }
    TALKS_CHANGED.with(|b| b.emit(()));
}

/// Bring talks filed as archived conversations in here, and let the
/// conversations go. Run once on start-up. A talk whose conversation has
/// already been deleted by hand is dropped.
pub async fn migrate_talks() {
    let old: Vec<Talk> =
        raw().into_iter().filter(|t| t.text.is_none() && t.session_id.is_some()).collect();
    for t in old {
        let Some(session) = t.session_id else { continue };
        let turns = session_turns(session).await.unwrap_or_default();
        let text = turns
            .iter()
            .map(|x| format!("{}: {}", if x.role == "assistant" { "Bubik" } else { "You" }, x.text))
            .collect::<Vec<_>>()
            .join("\n\n");
        let text = text.trim();
        let mut list: Vec<Talk> =
            raw().into_iter().filter(|x| x.session_id != Some(session)).collect();
        if text.is_empty() {
            write(list);
        } else {
            list.push(Talk { id: session, text: Some(text.to_string()), session_id: None, ..t });
            write(list);
            let _ = delete_session(session).await;
        }
    }
}

/// Messages the person did not type — results fed back to him — are not talk.
fn spoken(m: &HelperMessage) -> bool {
    !(m.role == "user" && m.content.starts_with('('))
}

/// What was said in the bubble, as a transcript anything else can read.
pub fn transcript_of(messages: &[HelperMessage]) -> String {
    messages
        .iter()
        .filter(|m| spoken(m))
        .map(|m| {
            let prose = parse_reply(&m.content).prose;
            format!(
                "{}: {}",
                if m.role == "assistant" { "Bubik" } else { "You" },
                if prose.is_empty() { &m.content } else { &prose }
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
        .trim()
        .to_string()
}

/// A name for a talk: what they opened with, cut short.
fn title_of(messages: &[HelperMessage]) -> String {
    let first = messages.iter().find(|m| m.role == "user" && spoken(m));
    let line: String = norm(first.map_or("", |m| &m.content)).chars().take(60).collect();
    if line.is_empty() {
        "A talk with Bubik".into()
    } else {
        format!("Bubik: {line}")
    }
}

/// Keep this bubble's talk, replacing the copy saved earlier in it.
///
/// A talk grows while it is open, so the earlier copy is overwritten rather
/// than added to. Returns what was kept, or what was there before when there
/// was nothing new worth keeping.
pub fn keep_talk(messages: &[HelperMessage], previous: Option<Talk>, force: bool) -> Option<Talk> {
    let text = transcript_of(messages);
    // One question and one answer is a talk; a greeting on its own is not.
    let worth = if force {
        !text.trim().is_empty()
    } else {
        messages.iter().any(|m| m.role == "user" && spoken(m)) && text.chars().count() >= 40
    };
    if !worth || previous.as_ref().is_some_and(|p| p.body() == text) {
        return previous;
    }
    let before = previous.or_else(|| earlier_copy(&text));
    if before.as_ref().is_some_and(|b| b.body() == text) {
        return before;
    }
    // What he said about the shorter version does not describe this one, so
    // rank and why start empty.
    let kept = Talk {
        id: before.map_or_else(|| now_ms() as i64, |b| b.id),
        title: title_of(messages),
        saved_at: now_iso(),
        text: Some(text.clone()),
        ..Default::default()
    };
    let mut list: Vec<Talk> =
        talks().into_iter().filter(|t| t.id != kept.id && !text.starts_with(t.body())).collect();
    list.push(kept.clone());
    write(list);
    Some(kept)
}

/// Drop a talk. There is no other copy.
pub fn forget_talk(id: i64) {
    write(talks().into_iter().filter(|t| t.id != id).collect());
}

/// Talks he has not weighed yet, oldest first — the oldest has waited longest.
pub fn unweighed() -> Vec<Talk> {
    talks().into_iter().filter(|t| t.rank.is_none()).collect()
}

/// The kept talks, newest first — the same order the rest of the rail uses.
/// A rank is only a tiebreak: judged by rank alone, every unweighed talk sank
/// to the bottom and the list read oldest-first.
pub fn by_newest() -> Vec<Talk> {
    let mut all = talks();
    all.sort_by(|a, b| {
        b.saved_at
            .cmp(&a.saved_at)
            .then_with(|| b.rank.unwrap_or(-1.0).total_cmp(&a.rank.unwrap_or(-1.0)))
    });
    all
}

const WEIGH_SYSTEM: &str = "You are reading back one conversation the person had with you, Bubik, to decide
how much it is worth showing them again later.

Judge it by how much of *them* is in it, not by how interesting it is or how
well you answered. A talk where they said something about their life, their
work, what they want, what is wearing them down, or worked a thought out while
talking — that is high. A talk that was them asking you to do something in the
app, fix a setting, pick a model, or find where a button is — that is low, even
if it went well, and even if it was long.

Answer with one line of JSON and nothing else:
{\"rank\": 0-100, \"why\": \"one short sentence, plainly, in their language\"}

rank 0-25: housekeeping. 26-60: some of them in it. 61-100: they told you
something about themselves, or thought something through here.
why is shown to them under the title, so write it to them, not about them, and
keep it under twelve words.";

fn parse_weight(reply: &str) -> Option<(f64, String)> {
    let (open, close) = (reply.find('{')?, reply.rfind('}')?);
    let v: Value = serde_json::from_str(reply.get(open..=close)?).ok()?;
    let rank = match v.get("rank")? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    if !rank.is_finite() {
        return None;
    }
    let why = v.get("why").and_then(Value::as_str).map(norm).unwrap_or_default();
    Some((rank.round().clamp(0.0, 100.0), why.chars().take(120).collect()))
}

/// Weigh one kept talk, with the model that is not doing anything else.
///
/// Read back from the store rather than from anything held in memory, so a
/// talk saved in an earlier run weighs the same as one saved a minute ago.
/// `None` when the model gave nothing usable — it stays unweighed and comes
/// round again.
pub async fn weigh_talk(id: i64) -> Option<Talk> {
    let current = talks().into_iter().find(|x| x.id == id)?;
    let text: String = current.body().chars().take(12_000).collect();
    let personal: Vec<String> = memories()
        .into_iter()
        .filter(|m| m.is_personal())
        .map(|m| format!("- {}", m.text))
        .collect();
    let known = personal[personal.len().saturating_sub(12)..].join("\n");
    let system = if known.is_empty() {
        WEIGH_SYSTEM.to_string()
    } else {
        format!("{WEIGH_SYSTEM}\n\nWhat you already know about them:\n{known}")
    };
    let reply = helper_send(&system, &[HelperMessage::user(text)]).await.unwrap_or_default();
    let (rank, why) = parse_weight(&reply)?;
    let mut list = talks();
    let talk = list.iter_mut().find(|x| x.id == id)?;
    talk.rank = Some(rank);
    talk.why = Some(why);
    talk.ranked_at = Some(now_iso());
    let weighed = talk.clone();
    write(list);
    Some(weighed)
}

async fn file_for_digest(t: &Talk) -> Result<(), String> {
    let id = import_conversation(t.body(), false, &format!("bubik/{}", t.title)).await?;
    let _ = rename_session(id, &t.title).await;
    let _ = reextract_session(id).await;
    let mut list = raw();
    for x in list.iter_mut().filter(|x| x.id == t.id) {
        x.read_as = Some(id);
    }
    write(list);
    Ok(())
}

/// When Settings asks for it, hand the talks not yet read to the digest: each
/// is filed as a conversation and queued, once. Left alone otherwise.
pub async fn file_talks_for_digest() {
    if !get_settings().await.is_ok_and(|s| s.digest_talks) {
        return;
    }
    for t in talks().into_iter().filter(|x| x.read_as.is_none()) {
        // A failure is tried again on the next read.
        let _ = file_for_digest(&t).await;
    }
}

/// One talk asked for by name, from its row in the rail: filed as a
/// conversation and queued for the digest, whatever Settings would wait for.
/// Already read, it does nothing.
pub async fn file_talk_for_digest(t: &Talk) -> Result<(), String> {
    if t.read_as.is_some() {
        return Ok(());
    }
    file_for_digest(t).await
}
