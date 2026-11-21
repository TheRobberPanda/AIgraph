//! The live conversation.
//!
//! # The purity rule
//!
//! By default the chat carries no persona, no tool definitions, no retrieved
//! context, and no extraction instructions — nothing built from what the user
//! said or from what the app knows. The one exception is the system prompt: a
//! fixed house voice, identical for every conversation and every provider that
//! shares its stance. There are several of them — [`style::SYSTEM_PROMPT`],
//! which argues, [`style::ORGANIZE_SYSTEM_PROMPT`], which doesn't, and the
//! connecting one — and which one is sent is a setting the person chose, not
//! something built from what they said. It is a product decision, not a quiet
//! addition — see `style.rs`.
//!
//! Two things the person switches on may add to that, and only for the latest
//! message: recall (their earlier ideas, [`Conversation::set_recall`]) and
//! attached notes (pages of their own notebook, [`Conversation::set_notes`]).
//! Each is a fixed paragraph appended to the system prompt plus a marked block
//! on the last user turn. Neither is ever stored in the conversation, the
//! journal or the transcript, and with both off the request is exactly what it
//! was without them.
//!
//! This is enforced two ways:
//!
//! 1. [`Conversation`] only ever grows by real user and assistant turns; the
//!    system prompt is carried separately and is built only from fixed
//!    constants.
//! 2. `tests/chat_purity.rs` asserts the serialized request body carries
//!    nothing but the user's own words and those fixed strings, and that
//!    nothing attached reaches the stored turns.

pub mod style;

use crate::llm::types::{ChatRequest, Message, Role};

/// The idea ids a reply's `[[recall:N]]` markers point at, each once.
pub fn recall_ids(text: &str) -> Vec<i64> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut rest = lower.as_str();
    while let Some(start) = rest.find("[[recall:") {
        rest = &rest[start + "[[recall:".len()..];
        let Some(end) = rest.find("]]") else { break };
        if let Ok(id) = rest[..end].trim().parse::<i64>() {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        rest = &rest[end..];
    }
    out
}

/// Remove `[[recall:N]]` markers from a reply.
///
/// The marker earns its keep for exactly as long as the reply is fresh on
/// screen and there's a UI on the other end to turn it into a highlight — a
/// stored turn, a future prompt, or a transcript file has no such UI, so it
/// gets a plain sentence instead of a bracketed number nobody there can use.
pub fn strip_recall_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Case-insensitively: models write `[[Recall:3]]` often enough. ASCII
    // lowering keeps every byte offset where it was.
    while let Some(start) = rest.to_ascii_lowercase().find("[[recall:") {
        out.push_str(&rest[..start]);
        match rest[start..].find("]]") {
            Some(end) => rest = &rest[start + end + 2..],
            None => {
                // Unterminated — a truncated stream, most likely. Drop the
                // dangling fragment rather than show it.
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    strip_bare_ids(&out)
}

/// Remove `[633]` — a recall number the model copied out of the block's
/// `- [633] title` lines into its prose instead of writing the marker. Left
/// in a stored turn it reads as a citation to nothing, and teaches the next
/// reply to cite the same way.
fn strip_bare_ids(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' && (i == 0 || bytes[i - 1] != b'[') {
            // `[[1789]]` too: some models drop the `recall:` from the marker.
            let open = if bytes.get(i + 1) == Some(&b'[') { 2 } else { 1 };
            let digits = bytes[i + open..].iter().take_while(|b| b.is_ascii_digit()).count();
            let close = i + open + digits;
            let bare = digits > 0
                && bytes.get(close) == Some(&b']')
                && if open == 2 {
                    bytes.get(close + 1) == Some(&b']')
                } else {
                    !matches!(bytes.get(close + 1), Some(b'(' | b']'))
                };
            if bare {
                if out.ends_with(' ') {
                    out.pop();
                }
                i = close + open;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// The navigation markers a reply may open with, longest first so a prefix
/// test cannot match the short one and leave the rest of a longer marker
/// behind. Kept beside the stripper rather than beside the prompt: the prompt
/// asks for them, this is the only place that has to know their exact shape.
const OPEN_MARKERS: [&str; 3] = ["[[open:conversations]]", "[[open:ideas]]", "[[open:map]]"];

/// Remove every `[[open:…]]` marker from a reply, wherever it landed.
///
/// The marker asks the app to open a tab. It means nothing to a future
/// request, to extraction, or to a transcript file — and a stored turn that
/// carries it teaches the model that this is a normal way to answer, so it
/// starts arriving where nobody asked to see anything. Models put it first,
/// last, mid-sentence and wrapped in bold, so it goes from all of those.
pub fn strip_open_marker(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // ASCII lowering keeps every byte offset where it was.
    while let Some((start, len)) = next_open_marker(&rest.to_ascii_lowercase()) {
        let before = rest[..start].trim_end_matches(['*', '_', '`']);
        let before = before.trim_end_matches([' ', '\t']);
        let after = rest[start + len..].trim_start_matches(['*', '_', '`']);
        out.push_str(before);
        rest = after.trim_start_matches([' ', '\t']);
        // Keep the words either side apart, but not a space before a full stop.
        let joins_words = !out.is_empty()
            && !out.ends_with(char::is_whitespace)
            && rest.starts_with(|c: char| c.is_alphanumeric());
        if joins_words {
            out.push(' ');
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Where the first open marker in already-lowered `text` starts, and how long it is.
fn next_open_marker(lower: &str) -> Option<(usize, usize)> {
    OPEN_MARKERS.iter().filter_map(|m| lower.find(m).map(|at| (at, m.len()))).min()
}

/// Everything the app writes into a reply, taken back out again before the
/// reply is stored.
pub fn strip_markers(text: &str) -> String {
    strip_open_marker(&strip_recall_markers(text))
}

/// How long a run of their own words a reply has to repeat before it is read
/// as the message being handed back rather than as a reply that quotes it.
///
/// Well past any quotation a reply makes on purpose — a line it argues with,
/// a phrase it picks up — and well inside the restatements that gave rise to
/// this: a weak model writing the whole message out again, or its points one
/// after another with an answer wedged between them.
const ECHO_RUN: usize = 240;

/// How many words of the person's message have to match before a run is worth
/// measuring — the k-gram the scan looks for a place to start from.
const ECHO_ANCHOR: usize = 6;

/// Take the person's own words back out of a reply.
///
/// A model given one long message and several things to do with it sometimes
/// answers by writing the message back first — in one run, or in pieces with
/// its own sentences in between — and the person reads their own words before
/// they read anything of the answer. The prompt asks for this never to happen
/// (see [`style::SYSTEM_PROMPT`]); this is what makes it so when the model is
/// too weak to follow it, which is the case that matters: the smaller the
/// model, the more likely it is to repeat, and the more a person needs the
/// answer to be an answer.
///
/// Nothing is lost. Their message stands in the conversation above the reply,
/// whole, and it is their own: what the reply keeps is what it says about it.
/// Runs shorter than [`ECHO_RUN`] are left alone, so a reply that quotes a
/// line to disagree with it still can.
pub fn drop_echoed_text(reply: &str, person: &str) -> String {
    // Words with the text that follows each one, so removing a run leaves the
    // reply's own paragraphs, bullets and line breaks where they were.
    let split = |s: &str| -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut word = String::new();
        for c in s.chars() {
            if c.is_whitespace() {
                if word.is_empty() {
                    if let Some(last) = out.last_mut() {
                        last.1.push(c);
                    } else {
                        out.push((String::new(), c.to_string()));
                    }
                } else {
                    out.push((std::mem::take(&mut word), c.to_string()));
                }
            } else {
                word.push(c);
            }
        }
        if !word.is_empty() {
            out.push((word, String::new()));
        }
        out
    };
    let theirs = split(person);
    let mine = split(reply);
    if theirs.len() < ECHO_ANCHOR || mine.len() < ECHO_ANCHOR {
        return reply.to_string();
    }
    let words: Vec<String> = theirs.iter().map(|(w, _)| w.to_lowercase()).collect();
    // Where each word of theirs stands, for the anchor word to start from.
    let mut starts: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
    for (i, w) in words.iter().enumerate() {
        starts.entry(w.as_str()).or_default().push(i);
    }

    let mut keep = vec![true; mine.len()];
    let mut i = 0;
    let mut dropped = false;
    while i + ECHO_ANCHOR <= mine.len() {
        let anchor = mine[i].0.to_lowercase();
        let Some(places) = starts.get(anchor.as_str()) else {
            i += 1;
            continue;
        };
        let mut best: Option<(usize, usize)> = None;
        for &j in places {
            let mut n = 0;
            while i + n < mine.len()
                && j + n < words.len()
                && mine[i + n].0.to_lowercase() == words[j + n]
            {
                n += 1;
            }
            if n >= ECHO_ANCHOR && best.map(|(_, b)| n > b).unwrap_or(true) {
                best = Some((j, n));
            }
        }
        let Some((_, n)) = best else {
            i += 1;
            continue;
        };
        // Length in characters, whitespace and all, is what the run is judged
        // by: six words of a list of titles is not a restatement, six words of
        // a paragraph usually is.
        let chars: usize =
            mine[i..i + n].iter().map(|(w, s)| w.chars().count() + s.chars().count()).sum();
        if chars >= ECHO_RUN {
            keep[i..i + n].fill(false);
            dropped = true;
            i += n;
        } else {
            i += 1;
        }
    }
    if !dropped {
        return reply.to_string();
    }

    let mut out = String::new();
    let mut pending = String::new();
    for (k, (word, after)) in mine.iter().enumerate() {
        if keep[k] {
            out.push_str(&pending);
            pending.clear();
            out.push_str(word);
            out.push_str(after);
        } else {
            // The gap the dropped words stood in is kept, so what is left
            // either side of them is not run together into one sentence. The
            // words themselves are not: that is the whole point.
            pending.push_str(after);
        }
    }
    // A run that ended the reply leaves nothing behind it; one that began it
    // must not leave the reply opening on a blank.
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return reply.to_string();
    }
    trimmed.to_string()
}

#[cfg(test)]
mod echo_tests {
    use super::drop_echoed_text;

    #[test]
    fn a_reply_that_hands_the_message_back_is_cut_to_its_own_words() {
        let person = "The premise is that power moves quietly. \
                      Nobody announces it while it happens, and the structures that carry it \
                      were built long before anyone looked, which is why the moment it becomes \
                      visible is already too late to do anything about the shape of it.";
        let reply = format!(
            "{person} What that leaves out is who pays for the silence while it holds. \
             **Power moves before it is named** — this extends it, because both depend on the lag."
        );
        let out = drop_echoed_text(&reply, person);
        assert!(!out.contains("Nobody announces it"), "{out}");
        assert!(out.contains("What that leaves out is who pays"), "{out}");
        assert!(out.contains("this extends it"), "{out}");
    }

    #[test]
    fn a_reply_in_the_model_s_own_words_is_left_exactly_as_it_was() {
        let person = "Talk about how institutions keep a problem at arm's length.";
        let reply = "Institutions usually have a queue, and the queue is the policy.";
        assert_eq!(drop_echoed_text(reply, person), reply);
    }

    #[test]
    fn a_short_quotation_inside_a_reply_survives() {
        let person = "The economy has been slowing since the spring, and the numbers the \
                      ministry publishes are revised upwards every quarter, which nobody \
                      outside the ministry believes any more.";
        let reply = "You say the numbers are \"revised upwards every quarter\". \
                     That is the part worth pressing on — a revision schedule is a \
                     statement about who is allowed to be wrong in public.";
        let out = drop_echoed_text(reply, person);
        assert!(out.contains("revised upwards every quarter"), "{out}");
        assert!(out.contains("who is allowed to be wrong"), "{out}");
    }
}

/// One earlier idea attached to a message for recall: its number, its title,
/// and what it actually says. The claim is what lets the model judge whether
/// the idea bears on the message rather than guessing from the name alone.
#[derive(Debug, Clone)]
pub struct RecallIdea {
    pub id: i64,
    pub title: String,
    pub claim: String,
}

/// One page of the person's notebook attached to the chat: its title and its
/// plain text, as read from the database for this message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatNote {
    pub title: String,
    pub text: String,
}

/// How many characters of notes go out with one message, titles included.
/// Past this a page is not context any more, it is the whole prompt.
pub const NOTES_BUDGET: usize = 8_000;

#[derive(Debug, Clone)]
pub struct Conversation {
    model: String,
    messages: Vec<Message>,
    /// Short answers, because they are being spoken rather than read.
    call_mode: bool,
    /// Recall, when the setting asks for it: the earlier ideas closest to the
    /// latest message, by id.
    ///
    /// `None` is recall off. `Some` adds the fixed [`style::RECALL`]
    /// instructions to the system prompt and attaches these ideas to the
    /// latest message only. Never stored: the next request carries the next
    /// message's ideas, and the transcript carries none. The id travels with
    /// the title so a reply can mark exactly which idea it drew on.
    recall: Option<Vec<RecallIdea>>,
    /// Pages of the person's notebook attached for the next message, empty when
    /// none are.
    ///
    /// Like recall, added to the latest message and the system prompt for one
    /// request and never stored. Read again from the notebook for every
    /// message, so an edit made since the last one is what the model sees.
    notes: Vec<ChatNote>,
    /// Extra ways of answering the person chose — see [`style::answer_style`].
    styles: Vec<crate::settings::AnswerStyle>,
    /// Whether the model may think out loud before answering.
    reasoning: bool,
    /// Argue the substance, or just help lay it out. See
    /// [`crate::settings::ChatStance`].
    stance: crate::settings::ChatStance,
}

impl Conversation {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            messages: Vec::new(),
            call_mode: false,
            recall: None,
            notes: Vec::new(),
            styles: Vec::new(),
            reasoning: false,
            stance: crate::settings::ChatStance::default(),
        }
    }

    pub fn push_user(&mut self, content: impl Into<String>) {
        self.messages.push(Message { role: Role::User, content: content.into() });
    }

    pub fn push_assistant(&mut self, content: impl Into<String>) {
        self.messages.push(Message { role: Role::Assistant, content: content.into() });
    }

    /// Point the conversation at a different model without losing it.
    pub fn set_model(&mut self, model: impl Into<String>) {
        self.model = model.into();
    }

    /// Whether this conversation is still waiting on an answer to `text`.
    ///
    /// A reply takes seconds to minutes to arrive, and the conversation it was
    /// asked from can be replaced in that time. Adding it to whatever is live
    /// when it lands put an answer into a conversation that never asked the
    /// question — which was then filed as a session holding nothing but that
    /// answer, with no words of the person's in it to find an idea in.
    pub fn awaits_reply_to(&self, text: &str) -> bool {
        self.messages.last().map(|m| m.role == Role::User && m.content == text).unwrap_or(false)
    }

    pub fn set_call_mode(&mut self, on: bool) {
        self.call_mode = on;
    }

    pub fn set_stance(&mut self, stance: crate::settings::ChatStance) {
        self.stance = stance;
    }

    /// Turn recall on with the ideas for the next message, or off with `None`.
    ///
    /// Chosen for every message, not once per conversation. Decided once from
    /// the opening line, the list was whatever sat closest to "hi" — and after
    /// a restart every conversation starts from an opening line — so the model
    /// was handed ideas unrelated to anything said after it.
    ///
    /// The ideas go on the latest message rather than in the system prompt,
    /// which stays one constant from the first turn to the last. A server keeps
    /// the work it did on a prefix it has already seen, and a system prompt
    /// that changed every turn would throw that away from the first token.
    pub fn set_recall(&mut self, ideas: Option<Vec<RecallIdea>>) {
        self.recall = ideas;
    }

    /// How many ideas go out with the next message.
    pub fn recall_len(&self) -> usize {
        self.recall.as_ref().map(Vec::len).unwrap_or(0)
    }

    /// Attach pages of the person's notebook to the next message, or none with
    /// an empty list.
    ///
    /// Called with what was read from the notebook just now, for every message,
    /// for the same reason recall is: the pages may have been edited since the
    /// last one. They are cut to [`NOTES_BUDGET`] here, the longest first, so
    /// whoever calls this cannot send more than that.
    pub fn set_notes(&mut self, mut notes: Vec<ChatNote>) {
        use crate::notes::text::{clip, fit};
        let titles: usize = notes.iter().map(|n| n.title.chars().count()).sum();
        let lens: Vec<usize> = notes.iter().map(|n| n.text.chars().count()).collect();
        for (note, keep) in notes.iter_mut().zip(fit(&lens, NOTES_BUDGET.saturating_sub(titles))) {
            note.text = clip(&note.text, keep);
        }
        self.notes = notes;
    }

    /// How many notes go out with the next message.
    pub fn notes_len(&self) -> usize {
        self.notes.len()
    }

    pub fn set_answer_styles(&mut self, styles: Vec<crate::settings::AnswerStyle>) {
        self.styles = styles;
    }

    /// The conversation as sent: the stored turns, with this message's recall
    /// ideas and attached notes added to the last one when there are any.
    fn outgoing_messages(&self) -> Vec<Message> {
        let mut messages = self.messages.clone();
        let ideas = self.recall.as_deref().unwrap_or_default();
        if ideas.is_empty() && self.notes.is_empty() {
            return messages;
        }
        if let Some(last) = messages.last_mut().filter(|m| m.role == Role::User) {
            if !ideas.is_empty() {
                last.content.push_str(style::RECALL_ATTACHED);
                for idea in ideas {
                    last.content.push_str(&format!("\n- [{}] {}", idea.id, idea.title));
                    last.content.push_str(&format!("\n  claim: {}", idea.claim));
                }
            }
            if !self.notes.is_empty() {
                last.content.push_str(style::NOTES_ATTACHED);
                for note in &self.notes {
                    let title =
                        if note.title.trim().is_empty() { "Untitled" } else { note.title.as_str() };
                    last.content.push_str(&format!("\n\n# {title}\n{}", note.text));
                }
            }
        }
        messages
    }

    pub fn set_reasoning(&mut self, on: bool) {
        self.reasoning = on;
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Remove one turn, leaving everything else in place.
    ///
    /// Out-of-range is a no-op rather than a panic: by the time this runs the
    /// index came from a UI snapshot that may already be stale (a reply
    /// finished streaming, another turn was deleted), and losing nothing is
    /// the safe direction when that happens.
    pub fn remove(&mut self, index: usize) {
        if index < self.messages.len() {
            self.messages.remove(index);
        }
    }

    /// Take back the last thing said, when it never reached the model.
    ///
    /// Only ever removes a trailing user turn, so it cannot silently swallow
    /// an exchange that did happen.
    pub fn drop_last_user(&mut self) {
        if self.messages.last().map(|m| m.role == Role::User).unwrap_or(false) {
            self.messages.pop();
        }
    }

    /// Rewind to before a turn, dropping it and everything said after it.
    ///
    /// Chat is sequential — a later reply can only be understood in light of
    /// what came before it, so "go back" has to mean the conversation from
    /// that point on, not one arbitrary turn plucked out of the middle.
    /// Put a different branch of the conversation in place of this one.
    pub fn replace_messages(&mut self, messages: Vec<Message>) {
        self.messages = messages;
    }

    pub fn rewind(&mut self, index: usize) {
        if index < self.messages.len() {
            self.messages.truncate(index);
        }
    }

    /// Find the user turn at `index` holding `text`, putting it back when it
    /// is not there, and return where it sits.
    ///
    /// A send that failed takes its words back out of the conversation while
    /// the window keeps showing them, so every later turn sits one further
    /// along on screen than here. The words are looked for as an unanswered
    /// turn first; failing that they go back in where the window has them.
    pub fn ensure_user_at(&mut self, index: usize, text: &str) -> usize {
        let is_it = |m: &Message| m.role == Role::User && m.content == text;
        if self.messages.get(index).is_some_and(is_it) {
            return index;
        }
        let unanswered = (0..self.messages.len()).find(|&i| {
            is_it(&self.messages[i])
                && self
                    .messages
                    .get(i + 1)
                    .map_or(true, |m| m.role == Role::User || m.content.is_empty())
        });
        if let Some(i) = unanswered {
            return i;
        }
        let at = index.min(self.messages.len());
        self.messages.insert(at, Message { role: Role::User, content: text.into() });
        at
    }

    /// The request for answering the user turn at `index`, as if nothing had
    /// been said after it. No recall and no notes: those are chosen for the
    /// latest message.
    pub fn request_through(&self, index: usize) -> ChatRequest {
        let mut upto = self.clone();
        upto.messages.truncate(index + 1);
        upto.recall = None;
        upto.notes.clear();
        upto.to_request()
    }

    /// Put an answer straight after the user turn at `index`, filling an empty
    /// reply already there rather than adding a second one. False when that
    /// turn is no longer the one asked about.
    pub fn answer_at(&mut self, index: usize, text: &str, reply: &str) -> bool {
        if !self.messages.get(index).is_some_and(|m| m.role == Role::User && m.content == text) {
            return false;
        }
        match self.messages.get_mut(index + 1) {
            Some(m) if m.role == Role::Assistant && m.content.is_empty() => {
                m.content = reply.into()
            }
            _ => self
                .messages
                .insert(index + 1, Message { role: Role::Assistant, content: reply.into() }),
        }
        true
    }

    /// Build the outgoing request. The only additions are a `clone` and the
    /// one fixed house-style system prompt — see the module doc.
    pub fn to_request(&self) -> ChatRequest {
        ChatRequest {
            model: self.model.clone(),
            messages: self.outgoing_messages(),
            reasoning: self.reasoning,
            system: Some({
                // Neutral adds nothing: no voice, no instructions about how to
                // answer. What follows — the navigation marker, the language
                // line, call mode, recall — is plumbing the app needs whatever
                // stance is chosen, and is not a character.
                let mut sys = String::from(match self.stance {
                    crate::settings::ChatStance::Neutral => "",
                    crate::settings::ChatStance::Challenge => style::SYSTEM_PROMPT,
                    crate::settings::ChatStance::Organize => style::ORGANIZE_SYSTEM_PROMPT,
                    crate::settings::ChatStance::Connect => style::CONNECT_SYSTEM_PROMPT,
                });
                sys.push_str(style::NAVIGATION);
                sys.push_str(&crate::settings::language_instruction());
                if self.call_mode {
                    sys.push_str(style::CALL_MODE);
                }
                for s in &self.styles {
                    // Numbered steps are a list, and a call is spoken.
                    if self.call_mode && *s == crate::settings::AnswerStyle::Steps {
                        continue;
                    }
                    sys.push_str(style::answer_style(*s));
                }
                if self.recall.is_some() {
                    sys.push_str(style::RECALL);
                }
                if !self.notes.is_empty() {
                    sys.push_str(style::NOTES);
                }
                sys
            }),
        }
    }

    /// Render the session for archiving and extraction.
    ///
    /// Delegates to [`crate::session::transcript::render`], which is the single
    /// place transcripts are formatted — text and turn offsets have to be
    /// produced together or they drift.
    pub fn render(&self) -> crate::session::transcript::Rendered {
        crate::session::transcript::render(&self.messages)
    }

    pub fn to_transcript(&self) -> String {
        self.render().text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answering_a_turn_in_the_middle_keeps_what_came_after() {
        let mut c = Conversation::new("m");
        c.push_user("first");
        c.push_user("second");
        c.push_assistant("reply to second");
        let at = c.ensure_user_at(0, "first");
        assert_eq!(at, 0);
        assert_eq!(c.request_through(at).messages.len(), 1);
        assert!(c.answer_at(at, "first", "reply to first"));
        let said: Vec<_> = c.messages().iter().map(|m| m.content.as_str()).collect();
        assert_eq!(said, ["first", "reply to first", "second", "reply to second"]);
    }

    #[test]
    fn a_failed_turn_goes_back_where_the_window_shows_it() {
        let mut c = Conversation::new("m");
        c.push_user("a");
        c.push_assistant("reply to a");
        c.push_user("c");
        c.push_assistant("reply to c");
        // "b" failed and was taken back; on screen it is turn 2.
        let at = c.ensure_user_at(2, "b");
        assert_eq!(at, 2);
        assert!(c.answer_at(at, "b", "reply to b"));
        assert_eq!(c.messages()[4].content, "c");
    }

    #[test]
    fn an_empty_reply_is_filled_not_doubled() {
        let mut c = Conversation::new("m");
        c.push_user("a");
        c.push_assistant("");
        assert!(c.answer_at(0, "a", "now"));
        assert_eq!(c.messages().len(), 2);
        assert_eq!(c.messages()[1].content, "now");
    }

    #[test]
    fn strips_one_marker_and_leaves_the_sentence() {
        assert_eq!(
            strip_recall_markers("Debt cuts both ways.[[recall:12]] So does trust."),
            "Debt cuts both ways. So does trust."
        );
    }

    #[test]
    fn reads_the_ideas_a_reply_recalled() {
        assert_eq!(recall_ids("A.[[recall:12]] B.[[Recall: 3]] C.[[recall:12]]"), vec![12, 3]);
    }

    #[test]
    fn strips_a_recall_number_written_into_the_prose() {
        assert_eq!(
            strip_recall_markers("It directly echoes [633]. See [a](b) and [[x]]."),
            "It directly echoes. See [a](b) and [[x]]."
        );
        assert_eq!(strip_recall_markers("left only seeds [[1789]]. Then"), "left only seeds. Then");
    }

    #[test]
    fn strips_several_markers_in_one_reply() {
        assert_eq!(
            strip_recall_markers("First point.[[recall:1]]\n\nSecond point.[[recall:2]]"),
            "First point.\n\nSecond point."
        );
    }

    #[test]
    fn a_reply_with_no_marker_is_untouched() {
        assert_eq!(strip_recall_markers("Nothing recalled here."), "Nothing recalled here.");
    }

    #[test]
    fn a_marker_cut_off_mid_stream_is_dropped_rather_than_shown_raw() {
        assert_eq!(strip_recall_markers("Debt cuts both ways.[[recall:1"), "Debt cuts both ways.");
    }

    #[test]
    fn the_open_marker_never_reaches_the_record() {
        assert_eq!(strip_open_marker("[[open:map]]\nOpening the map."), "Opening the map.");
        // The longest marker wins: matching "[[open:map]]" first would leave
        // "conversations]]" sitting at the front of the stored turn.
        assert_eq!(strip_open_marker("[[open:conversations]] Here they are."), "Here they are.");
        assert_eq!(strip_open_marker("[[OPEN:IDEAS]] Right."), "Right.");
    }

    #[test]
    fn a_marker_tacked_on_at_the_end_is_dropped_too() {
        assert_eq!(
            strip_open_marker("We can live our own way.\n[[open:ideas]]"),
            "We can live our own way."
        );
        assert_eq!(strip_open_marker("Right. [[open:map]]  "), "Right.");
    }

    #[test]
    fn a_marker_anywhere_or_in_bold_is_dropped() {
        assert_eq!(
            strip_open_marker(
                "Opening the map.\n\n**[[open:map]]** That's [[open:conversations]]."
            ),
            "Opening the map.\n\nThat's."
        );
        assert_eq!(strip_open_marker("I would [[open:map]] do that."), "I would do that.");
    }

    #[test]
    fn both_kinds_of_marker_come_out_together() {
        assert_eq!(
            strip_markers("[[open:ideas]] Debt cuts both ways.[[recall:12]]"),
            "Debt cuts both ways."
        );
    }

    #[test]
    fn organize_stance_replaces_the_argumentative_prompt() {
        let mut c = Conversation::new("m");
        c.push_user("something");
        c.set_stance(crate::settings::ChatStance::Organize);
        let sys = c.to_request().system.unwrap();
        assert!(sys.starts_with(style::ORGANIZE_SYSTEM_PROMPT));
        assert!(!sys.starts_with(style::SYSTEM_PROMPT));
    }

    #[test]
    fn the_default_stance_adds_no_voice_of_its_own() {
        let c = Conversation::new("m");
        let sys = c.to_request().system.unwrap();
        // Neutral is the default now. The model answers as it would anywhere
        // else; a house voice is a preference, and this one was nobody's
        // choice until they made it.
        assert!(!sys.contains(style::SYSTEM_PROMPT));
        assert!(!sys.contains(style::ORGANIZE_SYSTEM_PROMPT));
        // The navigation marker still goes: it is how the app is asked to open
        // a tab, which is plumbing rather than character.
        assert!(sys.contains(style::NAVIGATION));
    }

    #[test]
    fn asking_to_be_challenged_gets_the_voice_that_challenges() {
        let mut c = Conversation::new("m");
        c.set_stance(crate::settings::ChatStance::Challenge);
        assert!(c.to_request().system.unwrap().starts_with(style::SYSTEM_PROMPT));
    }

    #[test]
    fn request_contains_only_the_conversation_and_the_fixed_house_voice() {
        let mut c = Conversation::new("llama3.2");
        c.push_user("I think latency is the real problem");
        c.push_assistant("What makes you say that?");

        let req = c.to_request();
        let json = serde_json::to_value(&req).unwrap();

        let mut keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        // `reasoning` is a switch the person set, carrying nothing of theirs
        // and saying nothing about the subject — it decides whether the model
        // deliberates before answering, not what it answers. Anything beyond
        // these four is a field steering the model per-request, which is what
        // the promise is about.
        assert_eq!(
            keys,
            vec!["messages", "model", "reasoning", "system"],
            "the chat payload grew a field beyond the conversation, the one \
             fixed system prompt, and the reasoning switch — if that field \
             steers the model per-request, the purity promise is broken"
        );
        assert_eq!(req.messages.len(), 2);
        // Composed from compile-time constants only — never from anything the
        // person said. That is the part worth guarding.
        let sys = req.system.as_deref().unwrap();
        assert!(sys.contains(style::NAVIGATION));
        assert!(!sys.contains("latency"), "the system prompt drew on the conversation");
    }

    #[test]
    fn recall_ideas_ride_on_the_latest_message_and_are_never_stored() {
        let mut c = Conversation::new("m");
        c.push_user("first");
        c.push_assistant("reply");
        c.push_user("debt is a promise");
        c.set_recall(Some(vec![RecallIdea {
            id: 7,
            title: "Debt binds the future".into(),
            claim: "A promise of repayment owns the person who made it.".into(),
        }]));
        let req = c.to_request();
        assert!(req.messages[2].content.starts_with("debt is a promise"));
        assert!(req.messages[2].content.contains("[7] Debt binds the future"));
        assert!(
            req.messages[2].content.contains("claim: A promise of repayment owns the person"),
            "the claim travels with the title so the model can read the idea"
        );
        assert_eq!(req.messages[0].content, "first", "earlier turns go out as they were");
        let sys = req.system.unwrap();
        assert!(sys.contains(style::RECALL));
        assert!(!sys.contains("Debt binds"), "the system prompt stays constant");
        assert_eq!(c.messages()[2].content, "debt is a promise", "nothing attached is stored");
    }

    fn note(title: &str, text: &str) -> ChatNote {
        ChatNote { title: title.into(), text: text.into() }
    }

    fn talking() -> Conversation {
        let mut c = Conversation::new("m");
        c.push_user("first");
        c.push_assistant("reply");
        c.push_user("what are these about?");
        c
    }

    #[test]
    fn with_no_notes_attached_the_request_is_exactly_what_it_was() {
        let plain = serde_json::to_string(&talking().to_request()).unwrap();

        let mut cleared = talking();
        cleared.set_notes(vec![note("Kings", "A king is a story.")]);
        cleared.set_notes(Vec::new());
        assert_eq!(serde_json::to_string(&cleared.to_request()).unwrap(), plain);

        assert!(!plain.contains(style::NOTES_ATTACHED.trim()));
        assert!(!plain.contains("Some of the person's messages end with a block marked [notes]"));
        assert_eq!(talking().notes_len(), 0);
    }

    #[test]
    fn notes_ride_on_the_latest_message_only_and_are_never_stored() {
        let mut c = talking();
        c.set_notes(vec![
            note("Kings", "A king is a story told in the dark."),
            note("", "The price of bread."),
        ]);
        let req = c.to_request();

        assert_eq!(req.messages[0].content, "first", "earlier turns go out as they were");
        assert_eq!(req.messages[1].content, "reply");
        let last = &req.messages[2].content;
        assert!(last.starts_with("what are these about?"), "the person's words go first");
        assert!(last.contains("\n\n[notes]\n\n# Kings\nA king is a story told in the dark."));
        assert!(last.contains("# Untitled\nThe price of bread."), "{last}");
        assert!(last.find("# Kings") < last.find("# Untitled"), "in the order attached");

        let sys = req.system.unwrap();
        assert!(sys.contains(style::NOTES));
        assert!(sys.ends_with(style::NOTES), "appended, never woven in");
        assert!(!sys.contains("told in the dark"), "the system prompt stays constant");

        // Nothing attached is part of the conversation: not the turn, not the
        // transcript that is archived and read for ideas.
        assert_eq!(c.messages()[2].content, "what are these about?");
        for kept in [c.to_transcript(), c.render().text] {
            assert!(!kept.contains("[notes]") && !kept.contains("A king is a story"), "{kept}");
        }
        assert_eq!(c.notes_len(), 2);
    }

    #[test]
    fn notes_are_read_again_for_each_message() {
        let mut c = talking();
        c.set_notes(vec![note("Kings", "The old wording.")]);
        assert!(c.to_request().messages[2].content.contains("The old wording."));

        // The note was edited, and the next send reads it again.
        c.set_notes(vec![note("Kings", "The new wording.")]);
        let said = &c.to_request().messages[2].content;
        assert!(said.contains("The new wording."));
        assert!(!said.contains("The old wording."));
    }

    #[test]
    fn notes_go_with_the_last_turn_only_when_it_is_the_person_s() {
        let mut c = Conversation::new("m");
        c.push_user("one");
        c.push_assistant("two");
        c.set_notes(vec![note("Kings", "A king.")]);
        let req = c.to_request();
        assert!(req.messages.iter().all(|m| !m.content.contains("[notes]")));
        assert!(req.system.unwrap().contains(style::NOTES));
    }

    #[test]
    fn notes_are_cut_to_the_budget_with_the_longest_cut_first() {
        let mut c = talking();
        let long = "word ".repeat(10_000);
        c.set_notes(vec![note("Short", "A short one, kept whole."), note("Long", &long)]);
        let said = &c.to_request().messages[2].content;
        assert!(said.contains("A short one, kept whole."));
        let extra = said.chars().count() - "what are these about?".chars().count();
        assert!(extra <= NOTES_BUDGET + 200, "{extra} characters of notes went out");
        assert!(said.contains('\u{2026}'), "the cut is marked");
    }

    #[test]
    fn recall_and_notes_can_both_be_on() {
        let mut c = talking();
        c.set_recall(Some(vec![RecallIdea {
            id: 7,
            title: "Debt binds the future".into(),
            claim: "A promise owns the person who made it.".into(),
        }]));
        c.set_notes(vec![note("Kings", "A king is a story.")]);
        let req = c.to_request();
        let last = &req.messages[2].content;
        assert!(last.find("[earlier ideas]") < last.find("[notes]"));
        let sys = req.system.unwrap();
        assert!(sys.contains(style::RECALL) && sys.contains(style::NOTES));
        assert_eq!(c.messages()[2].content, "what are these about?");
    }

    #[test]
    fn answering_a_turn_in_the_middle_leaves_the_notes_out() {
        let mut c = talking();
        c.set_notes(vec![note("Kings", "A king is a story.")]);
        let req = c.request_through(2);
        assert!(!req.messages[2].content.contains("[notes]"));
        assert!(!req.system.unwrap().contains(style::NOTES));
    }

    #[test]
    fn answer_styles_add_their_fixed_lines() {
        let mut c = Conversation::new("m");
        c.set_answer_styles(vec![
            crate::settings::AnswerStyle::Brief,
            crate::settings::AnswerStyle::Layman,
        ]);
        let sys = c.to_request().system.unwrap();
        assert!(sys.contains(style::answer_style(crate::settings::AnswerStyle::Brief)));
        assert!(sys.contains(style::answer_style(crate::settings::AnswerStyle::Layman)));
    }

    #[test]
    fn call_mode_only_adds_the_brevity_rule() {
        let mut plain = Conversation::new("m");
        plain.push_user("x");
        let mut brief = Conversation::new("m");
        brief.push_user("x");
        brief.set_call_mode(true);

        let a = plain.to_request().system.unwrap();
        let b = brief.to_request().system.unwrap();
        assert!(!a.contains(style::CALL_MODE));
        assert!(b.contains(style::CALL_MODE));
        assert!(b.starts_with(&a), "call mode should append, not rewrite the voice");
    }

    #[test]
    fn transcript_marks_speakers_for_the_extractor() {
        let mut c = Conversation::new("m");
        c.push_user("hello");
        c.push_assistant("hi");
        assert_eq!(c.to_transcript(), "USER: hello\n\nASSISTANT: hi");
    }

    #[test]
    fn removing_a_turn_leaves_the_rest_in_order() {
        let mut c = Conversation::new("m");
        c.push_user("one");
        c.push_assistant("two");
        c.push_user("three");
        c.remove(1);
        let texts: Vec<_> = c.messages().iter().map(|m| m.content.as_str()).collect();
        assert_eq!(texts, vec!["one", "three"]);
    }

    #[test]
    fn removing_out_of_range_does_nothing() {
        let mut c = Conversation::new("m");
        c.push_user("one");
        c.remove(5);
        assert_eq!(c.messages().len(), 1);
    }

    #[test]
    fn rewinding_drops_a_turn_and_everything_after_it() {
        let mut c = Conversation::new("m");
        c.push_user("one");
        c.push_assistant("two");
        c.push_user("three");
        c.push_assistant("four");
        c.rewind(1);
        let texts: Vec<_> = c.messages().iter().map(|m| m.content.as_str()).collect();
        assert_eq!(texts, vec!["one"], "everything from the rewind point on should be gone");
    }

    /// The session that filed no ideas: its reply landed in a conversation
    /// that had been replaced while the reply was being written.
    #[test]
    fn a_reply_only_belongs_to_the_conversation_that_asked_for_it() {
        let mut c = Conversation::new("m");
        c.push_user("is exit a discipline?");
        assert!(c.awaits_reply_to("is exit a discipline?"));
        assert!(!c.awaits_reply_to("something else"));

        let fresh = Conversation::new("m");
        assert!(!fresh.awaits_reply_to("is exit a discipline?"), "nothing was asked here");

        c.push_assistant("yes");
        assert!(!c.awaits_reply_to("is exit a discipline?"), "already answered");
    }
}
