//! The notebook: pages of rich text, some of it written by the model.
//!
//! A note's body is a small HTML subset and nothing else. Block elements are
//! `p`, `h1`, `h2`, `h3` and `blockquote`, and a list item, which is a `p` that
//! carries `data-li` (one item a block, so every item has its own id and the
//! rewrites can reach it; a pasted `<li>` is still a plain paragraph); inline ones are `em`, `strong`, `u`
//! (underline), `mark` (the writer's highlighter), `br` and `<span class="ai">`
//! for words the model wrote, which the editor draws in another colour: `ai-N`
//! after `ai` (N below [`AI_HUES`]) picks which, so each edit has its own. The
//! one other span is a tracked change, which the Editor makes
//! once the writer has ticked a proposal: `<span class="chg-KIND" data-was="…">`,
//! the new words with the original they replaced in `data-was`, so the writer can
//! accept the change or put the original back. It is the only place the model's
//! words stand where the writer's were, and only the writer's tick puts them there.
//! The other is the Editor menu's rewrite ([`polish`]), which puts a paragraph's new
//! wording in `<span class="ai">` over the paragraph's own, after the writer's
//! original has been kept as a `note_versions` row. Every block also carries a
//! stable id, `data-pid` ([`assign_pids`]), which is what a kept original or a
//! comment is tied to; it is read and written by the sanitiser and by nothing
//! else (the plain-text and markdown views ignore it). A paragraph the Editor
//! menu split off another also carries `data-split`, the id of the paragraph it
//! came from, until the writer accepts or denies the split: the sanitiser keeps a
//! valid one so that a split still pending survives a save, and reads nothing
//! from it.
//! HTML rather than markdown because that is what an editable
//! page hands back, and a subset because the body comes from a webview and from
//! pasted web pages, and gets put back into a page: every tag, attribute and
//! entity that is not on the list has to be gone before it is stored.
//!
//! Everything that reads a body (the sanitiser, the plain-text view used for
//! previews and model context, the markdown copy) goes through one parser, so
//! they cannot disagree about what a body says.
//!
//! No new crates: the tokenizer below is small enough to read in one sitting,
//! which is what a security boundary should be.
//!
//! What the model is asked about a note or several of them lives in the
//! submodules, each with its prompt and the parser that reads the reply back:
//! [`reading`] (what the notes seem to be about), [`styles`] (a look for a
//! page), [`edits`] (changes to a page's words, to make it fit to publish),
//! [`polish`] (one paragraph rewritten or commented on, for the Editor menu),
//! [`mapping`] (what of a page has been put on the map: the idea map is made from
//! notes, and this says which paragraphs of one have been read),
//! [`rating`] (how good a note is), [`terms`] (names for recurring ideas) and
//! [`title`] (a name for a note that has none).
//! [`text`] is what they share. None of them stores anything or writes into a
//! note; a reply is only ever shown for the person to accept, or checked and
//! handed to the page, which keeps the original before it writes. [`versions`] is
//! no prompt: it says which paragraphs a save changed while they held the model's
//! words, so that the store can keep each stage of them.

pub mod edits;
pub mod mapping;
pub mod polish;
pub mod rating;
pub mod reading;
pub mod styles;
pub mod terms;
pub mod text;
pub mod tidy;
pub mod title;
pub mod versions;

use std::path::Path;

use serde::Serialize;

/// A body longer than this is refused rather than stored. A page of prose is a
/// few kilobytes; this is for the paste that is not prose.
pub const MAX_BODY_BYTES: usize = 2_000_000;

/// Titles are one line in a list. Longer is a paste, not a title.
pub const MAX_TITLE_CHARS: usize = 200;

/// How far a tag may stretch before it is treated as stray text. Real tags are
/// tens of bytes; the cap is what keeps a megabyte of unclosed `<a ` from
/// costing a quadratic amount of scanning.
const MAX_TAG_BYTES: usize = 4096;

/// How deeply inline marks may nest. The tree is walked recursively, and a
/// body made of a million `<em>` must not be able to take the stack with it.
const MAX_MARK_DEPTH: usize = 16;

/// The entities a stored body may contain. Anything else that starts with `&`
/// has its ampersand escaped, so what a person typed is what they see.
const ENTITIES: [(&str, char); 6] = [
    ("&amp;", '&'),
    ("&lt;", '<'),
    ("&gt;", '>'),
    ("&quot;", '"'),
    ("&#39;", '\''),
    ("&nbsp;", ' '),
];

/// Tags that are not kept but still end a paragraph, so a pasted list or table
/// does not run together into one line.
const BREAKS: &[&str] = &[
    "ul",
    "ol",
    "li",
    "pre",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "aside",
    "nav",
    "figure",
    "figcaption",
    "table",
    "thead",
    "tbody",
    "tr",
    "hr",
    "dl",
    "dt",
    "dd",
    "form",
    "fieldset",
    "address",
    "h4",
    "h5",
    "h6",
    "details",
];

// ---------------------------------------------------------------------------
// The parsed shape of a body
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Para,
    H1,
    H2,
    H3,
    Quote,
    /// A list item: written as `<p data-li="">`.
    Item,
}

/// How far a change's original may stretch in a stored body, entities and all.
/// The editor writes at most `edits::MAX_WAS_CHARS` characters, which is far
/// inside this and inside `MAX_TAG_BYTES`; a longer one is not ours.
const MAX_WAS_BYTES: usize = 2_000;

/// A tracked change: the words now on the page are its children.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    kind: edits::Kind,
    /// What the words were before, already in stored form.
    was: String,
}

/// How many colours the model's ink comes in. Each edit it makes is drawn in
/// the next one (`class="ai ai-N"`), so two edits side by side can be told
/// apart; 0 is the original yellow and is written as a bare `ai`.
pub const AI_HUES: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mark {
    Em,
    Strong,
    /// Underlined by the writer.
    Under,
    /// Highlighted by the writer. Not the model's ink, which is `Ai`.
    Highlight,
    /// The model's words, in the colour numbered here.
    Ai(u8),
    /// Words of the model's the writer has accepted. Theirs from then on, in
    /// every view of a body; remembered only so the page may tint them.
    Kept,
    Edit(Change),
}

#[derive(Debug)]
enum Node {
    /// Already in stored form: the entities are the six allowed ones and there
    /// is no `<` in it.
    Text(String),
    Br,
    Mark(Mark, Vec<Node>),
}

#[derive(Debug)]
struct Block {
    kind: Kind,
    nodes: Vec<Node>,
    /// The paragraph's stable id, when it has a valid one (`data-pid`).
    pid: Option<String>,
    /// The id of the paragraph this one was split off, while the split waits for
    /// the writer (`data-split`).
    split: Option<String>,
}

/// An element that is open while parsing. `Plain` is one that is dropped but
/// whose children are kept: it has to be tracked all the same, or the closing
/// tag of an unkept `<span>` would close the `<span class="ai">` around it.
enum Open {
    Mark(Mark),
    Plain,
}

struct Frame {
    tag: Open,
    nodes: Vec<Node>,
}

struct Builder {
    blocks: Vec<Block>,
    /// The kind of the block being filled, if there is one.
    kind: Option<Kind>,
    /// Open inline elements, innermost last. Index 0 is the block itself and is
    /// never popped.
    frames: Vec<Frame>,
    quote: usize,
    marks: usize,
    /// The id of the block being filled.
    pid: Option<String>,
    /// The id a `<blockquote>` carried, for the first line inside it that has
    /// none of its own: a quotation written as `<blockquote>words</blockquote>`
    /// is one block, and the id belongs to it.
    quote_pid: Option<String>,
    /// `data-split` of the block being filled, and of a `<blockquote>`, which
    /// passes to its first line as the id does.
    split: Option<String>,
    quote_split: Option<String>,
}

impl Builder {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            kind: None,
            frames: vec![Frame { tag: Open::Plain, nodes: Vec::new() }],
            quote: 0,
            marks: 0,
            pid: None,
            quote_pid: None,
            split: None,
            quote_split: None,
        }
    }

    fn top(&mut self) -> &mut Vec<Node> {
        &mut self.frames.last_mut().expect("the block frame is never popped").nodes
    }

    /// Paragraphs inside a quotation are quotation lines.
    fn plain_kind(&self) -> Kind {
        if self.quote > 0 {
            Kind::Quote
        } else {
            Kind::Para
        }
    }

    /// Make sure there is a block to put content in: text sitting at the top
    /// level is wrapped in a paragraph.
    fn begin(&mut self) {
        if self.kind.is_none() {
            self.kind = Some(self.plain_kind());
            self.pid = self.quote_pid.take();
            self.split = self.quote_split.take();
        }
    }

    fn start_block(&mut self, kind: Kind, pid: Option<String>, split: Option<String>) {
        self.end_block();
        self.kind = Some(kind);
        self.pid = pid.or_else(|| self.quote_pid.take());
        self.split = split.or_else(|| self.quote_split.take());
    }

    fn end_block(&mut self) {
        while self.frames.len() > 1 {
            self.pop_frame();
        }
        let nodes = std::mem::take(&mut self.frames[0].nodes);
        let pid = self.pid.take();
        let split = self.split.take();
        let Some(kind) = self.kind.take() else { return };
        let mut space = true;
        let mut nodes = tidy(nodes, &mut space);
        trim_end(&mut nodes);
        // A paragraph with nothing in it is a stray tag, not a blank line. A
        // blank line is `<p><br></p>`, which has a `br` and so survives.
        if !nodes.is_empty() {
            self.blocks.push(Block { kind, nodes, pid, split });
        }
    }

    fn text(&mut self, s: String) {
        if s.is_empty() || (self.kind.is_none() && s.bytes().all(|b| b == b' ')) {
            return;
        }
        self.begin();
        self.top().push(Node::Text(s));
    }

    fn br(&mut self) {
        self.begin();
        self.top().push(Node::Br);
    }

    fn open_mark(&mut self, mark: Mark) {
        self.begin();
        let tag = if self.marks >= MAX_MARK_DEPTH {
            Open::Plain
        } else {
            self.marks += 1;
            Open::Mark(mark)
        };
        self.frames.push(Frame { tag, nodes: Vec::new() });
    }

    fn open_plain(&mut self) {
        self.begin();
        self.frames.push(Frame { tag: Open::Plain, nodes: Vec::new() });
    }

    /// A `<span>`. Words of the model's or a tracked change are marks, but a
    /// tracked change is a replacement for the writer's words and holds nothing
    /// else, and the model's ink does not hold one: either inside the other
    /// (or a change inside a change) is the outer one's words and nothing more.
    /// Accepted words (`ai-kept`) are the writer's, so the model may write inside
    /// them; inside its ink or inside each other they add nothing and are dropped.
    fn open_span(&mut self, t: &Tag) {
        let open = |m: fn(&Mark) -> bool| {
            self.frames.iter().any(|f| matches!(&f.tag, Open::Mark(k) if m(k)))
        };
        let in_edit = open(|m| matches!(m, Mark::Edit(_)));
        let in_ai = open(|m| matches!(m, Mark::Ai(_)));
        let in_kept = open(|m| matches!(m, Mark::Kept));
        if in_edit {
            return self.open_plain();
        }
        if t.ai {
            return self.open_mark(Mark::Ai(t.hue));
        }
        if t.kept {
            return if in_ai || in_kept { self.open_plain() } else { self.open_mark(Mark::Kept) };
        }
        match (t.edit, t.was.as_deref()) {
            (Some(kind), Some(was)) if !was.is_empty() && !in_ai => {
                self.open_mark(Mark::Edit(Change { kind, was: was.to_string() }));
            }
            _ => self.open_plain(),
        }
    }

    /// Close the innermost open element that `wanted` accepts, and everything
    /// opened inside it. A closing tag with nothing to close is ignored.
    fn close(&mut self, wanted: impl Fn(&Open) -> bool) {
        let found = self.frames.iter().rposition(|f| wanted(&f.tag)).filter(|&i| i > 0);
        if let Some(i) = found {
            while self.frames.len() > i {
                self.pop_frame();
            }
        }
    }

    fn pop_frame(&mut self) {
        let Frame { tag, nodes } = self.frames.pop().expect("only called above the block frame");
        match tag {
            Open::Mark(m) => {
                self.marks -= 1;
                self.top().push(Node::Mark(m, nodes));
            }
            Open::Plain => self.top().extend(nodes),
        }
    }

    fn tag(&mut self, t: &Tag) {
        let name = t.name.as_str();
        if t.closing {
            match name {
                "p" | "div" | "h1" | "h2" | "h3" => self.end_block(),
                "blockquote" => {
                    self.quote = self.quote.saturating_sub(1);
                    self.quote_pid = None;
                    self.quote_split = None;
                    self.end_block();
                }
                "em" | "i" => self.close(|o| matches!(o, Open::Mark(Mark::Em))),
                "strong" | "b" => self.close(|o| matches!(o, Open::Mark(Mark::Strong))),
                "u" => self.close(|o| matches!(o, Open::Mark(Mark::Under))),
                "mark" => self.close(|o| matches!(o, Open::Mark(Mark::Highlight))),
                "span" => self.close(|o| {
                    matches!(o, Open::Plain | Open::Mark(Mark::Ai(_) | Mark::Kept | Mark::Edit(_)))
                }),
                n if BREAKS.contains(&n) => self.end_block(),
                _ => {}
            }
            return;
        }
        match name {
            "p" | "div" => {
                let kind = if t.item { Kind::Item } else { self.plain_kind() };
                self.start_block(kind, t.pid.clone(), t.split.clone());
            }
            "h1" => self.start_block(Kind::H1, t.pid.clone(), t.split.clone()),
            "h2" => self.start_block(Kind::H2, t.pid.clone(), t.split.clone()),
            "h3" => self.start_block(Kind::H3, t.pid.clone(), t.split.clone()),
            "blockquote" => {
                self.end_block();
                self.quote += 1;
                self.quote_pid = t.pid.clone();
                self.quote_split = t.split.clone();
            }
            "br" => self.br(),
            "em" | "i" => self.open_mark(Mark::Em),
            "strong" | "b" => self.open_mark(Mark::Strong),
            "u" => self.open_mark(Mark::Under),
            "mark" => self.open_mark(Mark::Highlight),
            "span" => self.open_span(t),
            n if BREAKS.contains(&n) => self.end_block(),
            _ => {}
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.end_block();
        self.blocks
    }
}

/// Collapse whitespace the way a page does, and drop what would draw nothing:
/// the space at the start of a block or after a line break, and any mark that
/// ends up empty. Without this, indentation in pasted source becomes text.
fn tidy(nodes: Vec<Node>, space: &mut bool) -> Vec<Node> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            Node::Text(mut s) => {
                if *space && s.starts_with(' ') {
                    s.remove(0);
                }
                if s.is_empty() {
                    continue;
                }
                *space = s.ends_with(' ');
                out.push(Node::Text(s));
            }
            Node::Br => {
                *space = true;
                out.push(Node::Br);
            }
            Node::Mark(m, children) => {
                let children = tidy(children, space);
                if !children.is_empty() {
                    out.push(Node::Mark(m, children));
                }
            }
        }
    }
    out
}

/// Take the trailing space off the end of a block, wherever in the tree it is.
fn trim_end(nodes: &mut Vec<Node>) {
    loop {
        match nodes.last_mut() {
            Some(Node::Text(s)) => {
                while s.ends_with(' ') {
                    s.pop();
                }
                if s.is_empty() {
                    nodes.pop();
                    continue;
                }
            }
            Some(Node::Mark(_, children)) => {
                trim_end(children);
                if children.is_empty() {
                    nodes.pop();
                    continue;
                }
            }
            _ => {}
        }
        return;
    }
}

// ---------------------------------------------------------------------------
// Tokenizing
// ---------------------------------------------------------------------------

struct Tag {
    name: String,
    closing: bool,
    /// Whether a `class` attribute names `ai`.
    ai: bool,
    /// Whether it names `ai-kept`.
    kept: bool,
    /// Which of the model's colours it names (`ai-N`), 0 when none or unknown.
    hue: u8,
    /// The kind of tracked change a `class` attribute names, if one.
    edit: Option<edits::Kind>,
    /// What a `data-was` attribute says, in stored form: the original of a
    /// tracked change. `class`, `data-was`, `data-pid` and `data-split` are the
    /// only attributes ever read.
    was: Option<String>,
    /// A block's `data-pid`, when it is a valid id (see [`valid_pid`]).
    pid: Option<String>,
    /// A block's `data-split`, held to the same rule: it names an id.
    split: Option<String>,
    /// Whether it has a `data-li` attribute, whatever its value: a list item.
    item: bool,
    /// Where the tag ends, just past its `>`.
    end: usize,
}

enum Markup {
    Tag(Tag),
    /// A comment or declaration: nothing to keep, continue from here.
    Skip(usize),
}

/// Read the tag that starts at `at` (a `<`), or say it is not one. A `<` that
/// does not start a well-formed tag is ordinary text, so "a < b" survives.
fn lex(html: &str, at: usize) -> Option<Markup> {
    let b = html.as_bytes();
    let rest = &html[at + 1..];
    if rest.starts_with("!--") {
        let end = html[at + 4..].find("-->").map_or(html.len(), |p| at + 4 + p + 3);
        return Some(Markup::Skip(end));
    }
    if rest.starts_with('!') || rest.starts_with('?') {
        return rest.find('>').map(|p| Markup::Skip(at + 1 + p + 1));
    }

    let limit = (at + MAX_TAG_BYTES).min(b.len());
    let mut i = at + 1;
    let closing = b.get(i) == Some(&b'/');
    if closing {
        i += 1;
    }
    let name_start = i;
    if !b.get(i)?.is_ascii_alphabetic() {
        return None;
    }
    while i < limit && b[i].is_ascii_alphanumeric() {
        i += 1;
    }
    let name = html[name_start..i].to_ascii_lowercase();

    let mut ai = false;
    let mut kept = false;
    let mut hue = 0u8;
    let mut edit = None;
    let mut was = None;
    let mut pid = None;
    let mut split = None;
    let mut item = false;
    loop {
        while i < limit && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= limit {
            return None;
        }
        if b[i] == b'>' {
            i += 1;
            break;
        }
        // An attribute name. At least one byte is always taken, so a stray
        // `=` or quote cannot stall the loop.
        let name_from = i;
        i += 1;
        while i < limit && !(b[i].is_ascii_whitespace() || matches!(b[i], b'=' | b'>' | b'/')) {
            i += 1;
        }
        let is_class = b[name_from..i].eq_ignore_ascii_case(b"class");
        let is_was = b[name_from..i].eq_ignore_ascii_case(b"data-was");
        let is_pid = b[name_from..i].eq_ignore_ascii_case(b"data-pid");
        let is_split = b[name_from..i].eq_ignore_ascii_case(b"data-split");
        item |= b[name_from..i].eq_ignore_ascii_case(b"data-li");
        while i < limit && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < limit && b[i] == b'=' {
            i += 1;
            while i < limit && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= limit {
                return None;
            }
            let (from, to);
            if b[i] == b'"' || b[i] == b'\'' {
                let quote = b[i];
                i += 1;
                from = i;
                while i < limit && b[i] != quote {
                    i += 1;
                }
                if i >= limit {
                    return None;
                }
                to = i;
                i += 1;
            } else {
                from = i;
                while i < limit && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                to = i;
            }
            if is_class {
                let classes = String::from_utf8_lossy(&b[from..to]);
                ai |= classes.split_ascii_whitespace().any(|c| c == "ai");
                kept |= classes.split_ascii_whitespace().any(|c| c == "ai-kept");
                // A colour that is not one of ours is the first.
                if let Some(n) = classes
                    .split_ascii_whitespace()
                    .find_map(|c| c.strip_prefix("ai-")?.parse::<u8>().ok())
                    .filter(|n| *n < AI_HUES)
                {
                    hue = n;
                }
                edit = edit
                    .or_else(|| classes.split_ascii_whitespace().find_map(edits::Kind::from_class));
            } else if is_was {
                // Entities are kept to the allowed six, like any other text; a
                // value too long to be one of ours is as good as none.
                let value = ingest(&String::from_utf8_lossy(&b[from..to]));
                was = Some(value).filter(|v| v.len() <= MAX_WAS_BYTES);
            } else if is_pid {
                // An id that is not one of ours is as good as none: a fresh one
                // is given where it is wanted (`assign_pids`).
                pid = Some(String::from_utf8_lossy(&b[from..to]).into_owned())
                    .filter(|v| valid_pid(v));
            } else if is_split {
                split = Some(String::from_utf8_lossy(&b[from..to]).into_owned())
                    .filter(|v| valid_pid(v));
            }
        }
    }
    Some(Markup::Tag(Tag { name, closing, ai, kept, hue, edit, was, pid, split, item, end: i }))
}

/// Where the content of a `script` or `style` element ends, just past its
/// closing tag. With no closing tag the rest of the input is the element's:
/// dropping it is safer than guessing where it stopped.
fn raw_text_end(html: &str, from: usize, name: &str) -> usize {
    let closer = format!("</{name}");
    let hay = html.as_bytes();
    let needle = closer.as_bytes();
    let found = (from..hay.len().saturating_sub(needle.len() - 1))
        .find(|&i| hay[i..i + needle.len()].eq_ignore_ascii_case(needle));
    match found {
        Some(i) => html[i..].find('>').map_or(html.len(), |p| i + p + 1),
        None => html.len(),
    }
}

/// Turn the raw text between tags into stored form: whitespace collapsed, the
/// allowed entities kept, every other `&` escaped, non-breaking spaces written
/// as the entity, control characters dropped.
fn ingest(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut space = false;
    let mut chars = raw.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' | '\x0c' => {
                if !space {
                    out.push(' ');
                }
                space = true;
                continue;
            }
            '&' => match ENTITIES.iter().find(|(e, _)| raw[i..].starts_with(e)) {
                Some((e, _)) => {
                    out.push_str(e);
                    for _ in 1..e.len() {
                        chars.next();
                    }
                }
                None => out.push_str("&amp;"),
            },
            '\u{a0}' => out.push_str("&nbsp;"),
            // Dropped without touching `space`: "a \u{7} b" must still collapse.
            c if c.is_control() => continue,
            c => out.push(c),
        }
        space = false;
    }
    out
}

fn parse(html: &str) -> Vec<Block> {
    let mut b = Builder::new();
    let bytes = html.as_bytes();
    // A `<` after the last `>` cannot open a tag, so it need not be scanned.
    let last_gt = html.rfind('>');
    let mut i = 0;
    while i < html.len() {
        if bytes[i] != b'<' {
            let j = html[i..].find('<').map_or(html.len(), |p| i + p);
            b.text(ingest(&html[i..j]));
            i = j;
            continue;
        }
        // A comment that never closes swallows the rest, as it does in a page;
        // the `last_gt` shortcut would otherwise show its opening as text.
        let comment = html[i..].starts_with("<!--");
        let markup = if comment || last_gt.is_some_and(|g| i < g) { lex(html, i) } else { None };
        match markup {
            Some(Markup::Skip(end)) => i = end,
            Some(Markup::Tag(t)) => {
                i = t.end;
                if matches!(t.name.as_str(), "script" | "style") {
                    if !t.closing {
                        i = raw_text_end(html, i, &t.name);
                    }
                } else {
                    b.tag(&t);
                }
            }
            None => {
                b.text("&lt;".to_string());
                i += 1;
            }
        }
    }
    b.finish()
}

// ---------------------------------------------------------------------------
// The three things a body is turned into
// ---------------------------------------------------------------------------

fn write_nodes(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(s) => out.push_str(s),
            Node::Br => out.push_str("<br>"),
            Node::Mark(m, children) => {
                match m {
                    Mark::Em => out.push_str("<em>"),
                    Mark::Strong => out.push_str("<strong>"),
                    Mark::Under => out.push_str("<u>"),
                    Mark::Highlight => out.push_str("<mark>"),
                    Mark::Ai(0) => out.push_str("<span class=\"ai\">"),
                    Mark::Ai(n) => out.push_str(&format!("<span class=\"ai ai-{n}\">")),
                    Mark::Kept => out.push_str("<span class=\"ai-kept\">"),
                    Mark::Edit(c) => {
                        // `ingest` kept the six entities and left `"`, `<` and
                        // `>` as they came, which an attribute cannot hold.
                        let was =
                            c.was.replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
                        out.push_str(&format!(
                            "<span class=\"{}\" data-was=\"{was}\">",
                            c.kind.class()
                        ));
                    }
                }
                write_nodes(children, out);
                out.push_str(match m {
                    Mark::Em => "</em>",
                    Mark::Strong => "</strong>",
                    Mark::Under => "</u>",
                    Mark::Highlight => "</mark>",
                    Mark::Ai(_) | Mark::Kept | Mark::Edit(_) => "</span>",
                });
            }
        }
    }
}

fn write_blocks(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        let tag = match block.kind {
            Kind::Para => "p",
            Kind::H1 => "h1",
            Kind::H2 => "h2",
            Kind::H3 => "h3",
            Kind::Quote => "blockquote",
            Kind::Item => "p",
        };
        out.push('<');
        out.push_str(tag);
        if block.kind == Kind::Item {
            out.push_str(" data-li=\"\"");
        }
        for (name, id) in [(" data-pid=\"", &block.pid), (" data-split=\"", &block.split)] {
            if let Some(id) = id {
                out.push_str(name);
                out.push_str(id);
                out.push('"');
            }
        }
        out.push('>');
        write_nodes(&block.nodes, &mut out);
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
    out
}

/// Reduce any HTML to the subset a note may hold.
///
/// Idempotent: a body that has been through this comes out unchanged, which is
/// what lets "did the note change?" be a string comparison. A block's valid
/// `data-pid` is kept as it is; [`assign_pids`] is what gives every block one.
pub fn sanitise(html: &str) -> String {
    write_blocks(&parse(html))
}

/// A paragraph id is lowercase letters and digits, six to sixteen of them: what
/// [`new_pid`] makes, and all that is safe in an attribute and in a CSS
/// attribute selector without escaping.
pub fn valid_pid(pid: &str) -> bool {
    (6..=16).contains(&pid.len())
        && pid.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A fresh paragraph id: the clock's nanoseconds and a counter, in base 36. The
/// counter is what keeps two made in the same instant apart.
pub fn new_pid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    fn base36(mut n: u64, width: usize) -> String {
        let mut out = Vec::new();
        while n > 0 || out.len() < width {
            out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
            n /= 36;
        }
        out.reverse();
        String::from_utf8(out).unwrap_or_default()
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    // 36^10 nanoseconds is about 36 days: the low digits are what moves, and the
    // counter breaks a tie. Ten digits and four make fourteen, inside the limit.
    format!("{}{}", base36(nanos % 3_656_158_440_062_976, 10), base36(count % 1_679_616, 4))
}

/// Give every block an id of its own. A block that has none, has one that is
/// not valid, or has one an earlier block holds is given a fresh one from
/// `fresh`; the first holder of an id keeps it (pressing Enter in the editor
/// copies a paragraph's attributes onto the new one). The result is a sanitised
/// body, as if it had been through [`sanitise`] as well.
pub fn assign_pids(body: &str, fresh: impl FnMut() -> String) -> String {
    assign_pids_from(body, "", fresh)
}

/// [`assign_pids`] for a body that replaces `previous`: a block that needs an id
/// and sits where a block with one sat before takes that one, if no block of the
/// new body holds it. That is what lets a body written without ids (anything
/// but the editor) save over one with them and change nothing.
pub fn assign_pids_from(body: &str, previous: &str, mut fresh: impl FnMut() -> String) -> String {
    use std::collections::HashSet;
    let mut blocks = parse(body);
    // First holders keep what they hold.
    let mut used: HashSet<String> = HashSet::new();
    for block in &mut blocks {
        if block.pid.as_ref().is_some_and(|p| used.contains(p)) {
            block.pid = None;
        }
        if let Some(p) = &block.pid {
            used.insert(p.clone());
        }
    }
    let before: Vec<Option<String>> = if previous.is_empty() {
        Vec::new()
    } else {
        parse(previous).into_iter().map(|b| b.pid).collect()
    };
    for (i, block) in blocks.iter_mut().enumerate() {
        if block.pid.is_some() {
            continue;
        }
        let pid =
            before.get(i).cloned().flatten().filter(|p| !used.contains(p)).unwrap_or_else(|| {
                // A generator that keeps giving the same answer must not hang a
                // save: after a few tries the id is made up here.
                for _ in 0..8 {
                    let p = fresh();
                    if valid_pid(&p) && !used.contains(&p) {
                        return p;
                    }
                }
                let mut n = used.len();
                loop {
                    let p = format!("pid{n:06}");
                    if !used.contains(&p) {
                        return p;
                    }
                    n += 1;
                }
            });
        used.insert(pid.clone());
        block.pid = Some(pid);
    }
    write_blocks(&blocks)
}

/// A body with its paragraph ids taken off, for a test that cares about the words.
#[cfg(test)]
pub fn strip_pids(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some(at) = rest.find(" data-pid=\"") {
        out.push_str(&rest[..at]);
        rest = &rest[at + " data-pid=\"".len()..];
        rest = rest.split_once('"').map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// The inside of one paragraph, as the subset allows it: what the editor keeps
/// of a paragraph's earlier wording (`note_versions`), to be put back into a
/// paragraph by the page. Read like any body and written without the block
/// round it, so it can hold no tag the subset does not.
pub fn sanitise_inner(html: &str) -> String {
    let blocks = parse(&format!("<p>{html}</p>"));
    let mut out = String::new();
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            out.push_str("<br>");
        }
        write_nodes(&block.nodes, &mut out);
    }
    out
}

/// One pass over the allowed entities, so `&amp;lt;` becomes `&lt;` and not `<`.
fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        match ENTITIES.iter().find(|(e, _)| rest.starts_with(e)) {
            Some((e, c)) => {
                out.push(*c);
                rest = &rest[e.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn plain_nodes(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(s) => out.push_str(&decode(s)),
            Node::Br => out.push('\n'),
            Node::Mark(_, children) => plain_nodes(children, out),
        }
    }
}

/// The words of a body, without markup: blocks a blank line apart, line breaks
/// as newlines, entities decoded. For previews, word counts and what the model
/// is shown.
pub fn to_plain(body: &str) -> String {
    let blocks: Vec<String> = parse(body)
        .iter()
        .map(|b| {
            let mut s = String::new();
            plain_nodes(&b.nodes, &mut s);
            s.trim().to_string()
        })
        .filter(|s| !s.is_empty())
        .collect();
    blocks.join("\n\n")
}

/// [`plain_nodes`] without the model's words: what the writer wrote.
fn plain_nodes_mine(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(s) => out.push_str(&decode(s)),
            Node::Br => out.push('\n'),
            Node::Mark(Mark::Ai(_), _) => {}
            Node::Mark(_, children) => plain_nodes_mine(children, out),
        }
    }
}

/// [`to_plain`] with the yellow ink taken out: only the writer's own words.
/// What a title is made from, so the model names the note after what the person
/// thought and not after what it said back.
pub fn to_plain_mine(body: &str) -> String {
    let blocks: Vec<String> = parse(body)
        .iter()
        .map(|b| {
            let mut s = String::new();
            plain_nodes_mine(&b.nodes, &mut s);
            s.trim().to_string()
        })
        .filter(|s| !s.is_empty())
        .collect();
    blocks.join("\n\n")
}

fn markdown_nodes(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(s) => out.push_str(&decode(s)),
            Node::Br => out.push('\n'),
            // A pending change is read as the words now on the page, and accepted
            // words of the model's are the writer's, with nothing to say.
            Node::Mark(Mark::Edit(_) | Mark::Kept, children) => markdown_nodes(children, out),
            Node::Mark(m, children) => {
                let mut inner = String::new();
                markdown_nodes(children, &mut inner);
                let core = inner.trim_matches(' ');
                if core.is_empty() {
                    out.push_str(&inner);
                    continue;
                }
                // Markdown does not read `* word*` as emphasis, so the spaces
                // that sat inside the mark move outside it.
                let lead = &inner[..inner.len() - inner.trim_start_matches(' ').len()];
                let trail = &inner[inner.trim_end_matches(' ').len()..];
                let (open, close) = match m {
                    Mark::Em => ("*", "*"),
                    Mark::Strong => ("**", "**"),
                    Mark::Under => ("<u>", "</u>"),
                    Mark::Highlight => ("==", "=="),
                    Mark::Ai(_) => ("<ai>", "</ai>"),
                    Mark::Kept | Mark::Edit(_) => unreachable!("handled above"),
                };
                out.push_str(lead);
                out.push_str(open);
                out.push_str(core);
                out.push_str(close);
                out.push_str(trail);
            }
        }
    }
}

/// The markdown copy of a note, which the person owns outside the app. The
/// model's words are fenced in `<ai>` so they stay told apart from the
/// person's.
pub fn to_markdown(title: &str, body: &str) -> String {
    let mut blocks: Vec<String> = Vec::new();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if !title.is_empty() {
        blocks.push(format!("# {title}"));
    }
    let mut prev_item = false;
    for block in parse(body) {
        let mut inline = String::new();
        markdown_nodes(&block.nodes, &mut inline);
        let inline = inline.trim_matches(|c| c == ' ' || c == '\n');
        if inline.is_empty() {
            continue;
        }
        let text = match block.kind {
            Kind::Para => inline.replace('\n', "  \n"),
            Kind::H1 => format!("# {}", inline.replace('\n', " ")),
            Kind::H2 => format!("## {}", inline.replace('\n', " ")),
            Kind::H3 => format!("### {}", inline.replace('\n', " ")),
            Kind::Quote => format!("> {}", inline.replace('\n', "  \n> ")),
            Kind::Item => format!("- {}", inline.replace('\n', "  \n  ")),
        };
        let item = block.kind == Kind::Item;
        match blocks.last_mut() {
            // The items of one list sit on consecutive lines, or markdown reads
            // each as a list of its own.
            Some(last) if item && prev_item => {
                last.push('\n');
                last.push_str(&text);
            }
            _ => blocks.push(text),
        }
        prev_item = item;
    }
    if blocks.is_empty() {
        return String::new();
    }
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

/// Where the markdown copies of notes go: `notes`, beside the conversation
/// copies in `md_dir`. One place, so the commands and the bin agree.
pub fn mirror_dir(md_dir: &Path) -> std::path::PathBuf {
    md_dir.with_file_name("notes")
}

/// Write a note's markdown copy to `<dir>/<id>.md`.
///
/// The database is for the app and this is for the person, so a failure to
/// write it is worth a line in the log and nothing more: it must never cost
/// someone a save.
pub fn write_mirror(dir: &Path, id: i64, title: &str, body: &str) {
    let written = std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(dir.join(format!("{id}.md")), to_markdown(title, body)));
    if let Err(e) = written {
        tracing::warn!(error = %e, note = id, "could not write the markdown copy of a note");
    }
}

/// Take a note's markdown copy away, as it goes to the bin. A copy that is
/// already gone is as good as removed.
pub fn remove_mirror(dir: &Path, id: i64) {
    if let Err(e) = std::fs::remove_file(dir.join(format!("{id}.md"))) {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(error = %e, note = id, "could not remove the markdown copy of a note");
        }
    }
}

/// A conversation as a note body: the person's paragraphs as they are, the
/// assistant's marked as the model's. The `bool` is true for an assistant turn.
///
/// Paragraphs are split on blank lines; a single line break inside one stays a
/// line break. Text is escaped, never interpreted.
pub fn conversation_body<'a>(turns: impl IntoIterator<Item = (bool, &'a str)>) -> String {
    fn escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }
    let mut html = String::new();
    for (assistant, text) in turns {
        let text = text.replace("\r\n", "\n");
        let mut lines: Vec<String> = Vec::new();
        let mut flush = |lines: &mut Vec<String>| {
            if lines.is_empty() {
                return;
            }
            let inner = lines.join("<br>");
            lines.clear();
            if assistant {
                html.push_str(&format!("<p><span class=\"ai\">{inner}</span></p>"));
            } else {
                html.push_str(&format!("<p>{inner}</p>"));
            }
        };
        for line in text.split('\n') {
            let line = line.trim();
            if line.is_empty() {
                flush(&mut lines);
            } else {
                lines.push(escape(line));
            }
        }
        flush(&mut lines);
    }
    sanitise(&html)
}

/// What a list row needs of a body, from one read of it: the first `max`
/// characters of the plain text with whitespace collapsed, and the word count.
pub fn summarise(body: &str, max: usize) -> (String, usize) {
    summarise_plain(&to_plain(body), max)
}

/// [`summarise`] for text that is already plain, such as what a person said in
/// a conversation: nothing in it is read as markup.
pub fn summarise_plain(plain: &str, max: usize) -> (String, usize) {
    let mut words = 0;
    let mut preview = String::new();
    let mut full = false;
    for word in plain.split_whitespace() {
        words += 1;
        if !full {
            if !preview.is_empty() {
                preview.push(' ');
            }
            preview.push_str(word);
            full = preview.chars().count() >= max;
        }
    }
    (preview.chars().take(max).collect::<String>().trim_end().to_string(), words)
}

// ---------------------------------------------------------------------------
// Asking the model
// ---------------------------------------------------------------------------

/// What the model hands back for one request. Plain text: paragraphs a blank
/// line apart. The editor decides how it is drawn.
#[derive(Debug, Clone, Serialize)]
pub struct NoteAiReply {
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Continue,
    Ask,
    Reorganise,
    Custom,
}

impl Action {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "continue" => Ok(Self::Continue),
            "ask" => Ok(Self::Ask),
            "reorganise" => Ok(Self::Reorganise),
            "custom" => Ok(Self::Custom),
            other => Err(format!("unknown note action: {other:?}")),
        }
    }
}

const BRIEF: &str = "\
You are a co-author inside someone's private notebook. The notebook holds loose \
fragments of thought; the person is slowly working out ideas they have not \
stated outright. Write in their voice (first person where natural), \
concretely, no flattery, no summaries of what they already said, no headings, \
no lists, no markdown, no preface. Return only the text to insert.";

const CONTINUE: &str = "\
Continue the thinking after the text so far; one to three short paragraphs; \
push the thought one step further than the person did.";

const ASK: &str = "\
Ask ONE probing question about the selection that would help the person \
finish the idea; the question only.";

const REORGANISE: &str = "\
Rewrite the selection so its ideas are in a clearer order and say the same \
things, using only the person's own claims; same voice.";

const CUSTOM: &str = "\
Follow the person's instruction, applied to the selection. Return only the \
text that replaces or follows it.";

const BEFORE_CHARS: usize = 12_000;
const AFTER_CHARS: usize = 3_000;
const SELECTION_CHARS: usize = 6_000;
const PROMPT_CHARS: usize = 1_000;

/// The last `n` characters, cut on a character boundary.
fn tail(s: &str, n: usize) -> &str {
    let total = s.chars().count();
    if total <= n {
        return s;
    }
    let from = s.char_indices().nth(total - n).map_or(s.len(), |(i, _)| i);
    &s[from..]
}

/// The first `n` characters, cut on a character boundary.
fn head(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

fn blank(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// Refuse a request that has nothing to work on, before a model is asked.
pub fn check(
    action: Action,
    before: &str,
    selection: Option<&str>,
    prompt: Option<&str>,
) -> Result<(), String> {
    match action {
        Action::Continue if before.trim().is_empty() => {
            Err("There is nothing to continue yet. Write a few lines first.".into())
        }
        Action::Continue => Ok(()),
        _ if blank(selection).is_none() => Err("Select some text first.".into()),
        Action::Custom if blank(prompt).is_none() => {
            Err("Say what you want done with the selection.".into())
        }
        _ => Ok(()),
    }
}

pub fn system(action: Action) -> String {
    let line = match action {
        Action::Continue => CONTINUE,
        Action::Ask => ASK,
        Action::Reorganise => REORGANISE,
        Action::Custom => CUSTOM,
    };
    format!("{BRIEF}\n\n{line}{}", crate::settings::language_instruction())
}

/// The user turn. The note's text is only ever quoted as material, in a fenced
/// block, never mixed into the instruction.
pub fn request(
    action: Action,
    before: &str,
    selection: Option<&str>,
    after: Option<&str>,
    prompt: Option<&str>,
) -> String {
    let before = tail(before, BEFORE_CHARS).trim();
    let after = head(after.unwrap_or(""), AFTER_CHARS).trim();
    let selection = head(selection.unwrap_or(""), SELECTION_CHARS).trim();
    let prompt = blank(prompt).map(|p| head(p, PROMPT_CHARS));
    let fenced = |label: &str, text: &str| format!("{label}:\n\"\"\"\n{text}\n\"\"\"\n");

    if action == Action::Continue {
        return format!("{}\nWrite what comes next.", fenced("THE NOTE SO FAR", before));
    }
    let mut out = String::new();
    if !before.is_empty() {
        out.push_str(&fenced("THE NOTE BEFORE THE SELECTION", before));
        out.push('\n');
    }
    out.push_str(&fenced("THE SELECTION", selection));
    if !after.is_empty() {
        out.push('\n');
        out.push_str(&fenced("THE NOTE AFTER THE SELECTION", after));
    }
    match (action, prompt) {
        (Action::Custom, Some(p)) => out.push_str(&format!("\nTHE PERSON'S INSTRUCTION: {p}\n")),
        (Action::Ask, Some(p)) => out.push_str(&format!("\nThe person adds: {p}\n")),
        _ => {}
    }
    out
}

/// Take a model's reply down to the text to insert: no wrapping code fence, no
/// quotation marks around the whole of it, no runs of blank lines.
pub fn clean_reply(raw: &str) -> String {
    let mut s = raw.replace("\r\n", "\n").trim().to_string();

    if s.starts_with("```") && s.ends_with("```") && s.len() >= 6 {
        let inner = &s[3..s.len() - 3];
        // The opening fence may carry a language, which is not part of the text.
        let inner = match inner.split_once('\n') {
            Some((first, rest)) if !first.contains(' ') => rest,
            _ => inner,
        };
        s = inner.trim().to_string();
    }

    for (open, close) in [('"', '"'), ('\u{201c}', '\u{201d}'), ('\'', '\'')] {
        let inner = s.strip_prefix(open).and_then(|t| t.strip_suffix(close));
        // Only when the quotes are a wrapper: a reply of two quoted paragraphs
        // has quotes inside, and stripping the outer pair would unbalance them.
        if let Some(inner) = inner.filter(|t| !t.contains(open) && !t.contains(close)) {
            s = inner.trim().to_string();
            break;
        }
    }

    let mut out = String::with_capacity(s.len());
    let mut blank_run = 0;
    for line in s.split('\n') {
        let line = line.trim_end();
        if line.is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
        } else {
            blank_run = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

/// What to offer when the model cannot be asked, or says nothing usable.
const FALLBACK_PROMPTS: [&str; 3] =
    ["Ask me a question about this", "Reorganise this", "What is this really saying?"];

pub fn fallback_prompts() -> Vec<String> {
    FALLBACK_PROMPTS.iter().map(|s| s.to_string()).collect()
}

const SUGGEST_BRIEF: &str = "\
You suggest instructions a writer might give a co-author about a passage they \
have selected in their private notes. Write four, one per line: short (under \
twelve words), specific to this passage, each either a question or a plain \
instruction. No numbering, no bullets, no quotation marks, no preface.";

pub fn suggest_system() -> String {
    format!("{SUGGEST_BRIEF}{}", crate::settings::language_instruction())
}

pub fn suggest_request(selection: &str, context: &str) -> String {
    let selection = head(selection, 3_000).trim();
    let context = tail(context, 3_000).trim();
    let mut out = String::new();
    if !context.is_empty() {
        out.push_str(&format!("THE NOTE AROUND IT:\n\"\"\"\n{context}\n\"\"\"\n\n"));
    }
    out.push_str(&format!("THE SELECTION:\n\"\"\"\n{selection}\n\"\"\"\n"));
    out
}

/// One suggestion per line, with the bullets, numbers and quotes a model adds
/// anyway taken off. A line that is a preface, too long, or a repeat is dropped.
pub fn parse_prompt_lines(raw: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let mut s = line.trim();
        loop {
            let before = s;
            if let Some(c) = s.chars().next().filter(|c| "-*\u{2022}\u{2013}\u{2014}".contains(*c))
            {
                s = s[c.len_utf8()..].trim_start();
            }
            let digits = s.bytes().take_while(u8::is_ascii_digit).count();
            if (1..=2).contains(&digits) {
                if let Some(rest) = s[digits..].strip_prefix(['.', ')', ':']) {
                    s = rest.trim_start();
                }
            }
            if s == before {
                break;
            }
        }
        let s =
            s.trim_matches(|c: char| "\"'`*\u{201c}\u{201d}\u{2018}\u{2019}".contains(c)).trim();
        if s.is_empty() || s.ends_with(':') || s.chars().count() > 80 {
            continue;
        }
        if seen.insert(s.to_lowercase()) {
            out.push(s.to_string());
        }
        if out.len() == 4 {
            break;
        }
    }
    out
}

/// The suggestions to show for a model's reply: its own where it gave any,
/// topped up from the standing three so there are never fewer than three.
pub fn finish_prompts(raw: &str) -> Vec<String> {
    let mut prompts = parse_prompt_lines(raw);
    if prompts.is_empty() {
        return fallback_prompts();
    }
    for fallback in FALLBACK_PROMPTS {
        if prompts.len() >= 3 {
            break;
        }
        if !prompts.iter().any(|p| p.eq_ignore_ascii_case(fallback)) {
            prompts.push(fallback.to_string());
        }
    }
    prompts
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- sanitise ----------------------------------------------------------

    #[test]
    fn the_allowed_subset_passes_through_unchanged() {
        let html =
            "<h1>A</h1><h2>B</h2><h3>C</h3><p>one <em>two</em> <strong>three</strong><br>four</p>\
                    <blockquote>quoted</blockquote><p><span class=\"ai\">machine</span> words</p>";
        assert_eq!(sanitise(html), html);
    }

    #[test]
    fn old_tags_become_their_modern_ones() {
        assert_eq!(
            sanitise("<div>a <i>b</i> <b>c</b></div>"),
            "<p>a <em>b</em> <strong>c</strong></p>"
        );
    }

    #[test]
    fn only_the_ai_span_survives() {
        assert_eq!(
            sanitise("<p><span class=\"ai\" style=\"color:red\">x</span><span class=\"big\">y</span><span>z</span></p>"),
            "<p><span class=\"ai\">x</span>yz</p>"
        );
        assert_eq!(
            sanitise("<p><span class='ai'>x</span></p>"),
            "<p><span class=\"ai\">x</span></p>"
        );
    }

    #[test]
    fn the_models_ink_keeps_its_colour_and_an_unknown_one_is_the_first() {
        assert_eq!(
            sanitise("<p><span class=\"ai ai-3\">x</span><span class=\"ai-2 ai\">y</span></p>"),
            "<p><span class=\"ai ai-3\">x</span><span class=\"ai ai-2\">y</span></p>"
        );
        assert_eq!(
            sanitise("<p><span class=\"ai ai-0\">x</span></p>"),
            "<p><span class=\"ai\">x</span></p>"
        );
        for odd in ["ai-6", "ai-99", "ai-x", "ai-", "ai--1", "ai-300"] {
            assert_eq!(
                sanitise(&format!("<p><span class=\"ai {odd}\">x</span></p>")),
                "<p><span class=\"ai\">x</span></p>",
                "{odd}"
            );
        }
        // The colour is not words: the plain text and the markdown do not mind it.
        assert_eq!(to_plain("<p>a <span class=\"ai ai-4\">b</span></p>"), "a b");
        assert_eq!(to_plain_mine("<p>a <span class=\"ai ai-4\">b</span></p>"), "a");
    }

    #[test]
    fn underline_and_highlight_are_kept_and_nest_with_the_rest() {
        assert_eq!(
            sanitise("<p><u>a</u> <mark>b <strong>c</strong></mark> <span class=\"ai ai-1\"><u>d</u></span></p>"),
            "<p><u>a</u> <mark>b <strong>c</strong></mark> <span class=\"ai ai-1\"><u>d</u></span></p>"
        );
        // Nothing else a pasted page brings along: no style, no colour.
        assert_eq!(
            sanitise("<p><mark style=\"background:red\" onclick=\"x\">a</mark><u class=\"big\">b</u></p>"),
            "<p><mark>a</mark><u>b</u></p>"
        );
        assert_eq!(to_plain("<p><u>a</u> <mark>b</mark></p>"), "a b");
        assert_eq!(to_markdown("", "<p><u>a</u> <mark>b</mark></p>").trim_end(), "<u>a</u> ==b==");
    }

    /// The closing tag of an unkept span must not close the kept one around it.
    #[test]
    fn a_plain_span_inside_an_ai_span_does_not_end_it_early() {
        assert_eq!(
            sanitise("<p><span class=\"ai\">a<span>b</span>c</span>d</p>"),
            "<p><span class=\"ai\">abc</span>d</p>"
        );
    }

    #[test]
    fn a_tracked_change_keeps_its_kind_and_its_original() {
        for kind in edits::Kind::ALL {
            let body = format!(
                "<p>so <span class=\"{}\" data-was=\"kinda unsure\">uncertain</span> now</p>",
                kind.class()
            );
            assert_eq!(sanitise(&body), body);
        }
    }

    #[test]
    fn a_tracked_change_without_an_original_or_of_an_unknown_kind_is_only_its_words() {
        assert_eq!(
            sanitise(concat!(
                "<p><span class=\"chg-clear\">a</span>",
                "<span class=\"chg-clear\" data-was=\"\">b</span>",
                "<span class=\"chg-yellow\" data-was=\"x\">c</span>",
                "<span data-was=\"x\">d</span></p>"
            )),
            "<p>abcd</p>"
        );
    }

    #[test]
    fn the_original_of_a_change_is_escaped_and_nothing_else_is_read() {
        let once = sanitise(
            "<p><span class='chg-fix' onclick=\"evil()\" data-was='say \"hi\" <b>x</b> &amp; &bogus; \u{7}now'>y</span></p>",
        );
        assert_eq!(
            once,
            "<p><span class=\"chg-fix\" data-was=\"say &quot;hi&quot; &lt;b&gt;x&lt;/b&gt; &amp; &amp;bogus; now\">y</span></p>"
        );
        assert_eq!(sanitise(&once), once, "a body that has been through it comes out unchanged");
    }

    #[test]
    fn an_original_too_long_to_be_ours_is_dropped_with_its_change() {
        let long = "x".repeat(MAX_WAS_BYTES + 1);
        assert_eq!(
            sanitise(&format!("<p><span class=\"chg-fix\" data-was=\"{long}\">y</span></p>")),
            "<p>y</p>"
        );
        let fits = "x".repeat(edits::MAX_WAS_CHARS);
        let body = format!("<p><span class=\"chg-fix\" data-was=\"{fits}\">y</span></p>");
        assert_eq!(sanitise(&body), body);
    }

    #[test]
    fn a_change_is_never_inside_ai_ink_or_another_change_and_ink_is_never_inside_one() {
        assert_eq!(
            sanitise(
                "<p><span class=\"ai\">a<span class=\"chg-fix\" data-was=\"x\">b</span></span></p>"
            ),
            "<p><span class=\"ai\">ab</span></p>"
        );
        assert_eq!(
            sanitise(concat!(
                "<p><span class=\"chg-fix\" data-was=\"x\">a",
                "<span class=\"chg-clear\" data-was=\"y\">b</span>",
                "<span class=\"ai\">c</span>d</span>e</p>"
            )),
            "<p><span class=\"chg-fix\" data-was=\"x\">abcd</span>e</p>"
        );
    }

    #[test]
    fn a_change_sits_inside_emphasis_and_emphasis_inside_a_change() {
        let body = "<p><strong>a <span class=\"chg-polish\" data-was=\"b\">c <em>d</em></span></strong></p>";
        assert_eq!(sanitise(body), body);
    }

    #[test]
    fn plain_text_and_markdown_read_the_new_words_not_the_original() {
        let body =
            "<p>so <span class=\"chg-clear\" data-was=\"kinda unsure\">uncertain</span> now</p>";
        assert_eq!(to_plain(body), "so uncertain now");
        assert_eq!(to_markdown("", body), "so uncertain now\n");
    }

    #[test]
    fn accepted_words_keep_their_mark_and_read_as_the_writers_own() {
        let body = "<p>a <span class=\"ai-kept\">b <em>c</em></span> d</p>";
        assert_eq!(sanitise(body), body);
        assert_eq!(to_plain(body), "a b c d");
        assert_eq!(to_plain_mine(body), "a b c d");
        assert_eq!(to_markdown("", body), "a b *c* d\n");
        let inner = "<span class=\"ai-kept\">x</span> y";
        assert_eq!(sanitise_inner(inner), inner);
    }

    #[test]
    fn accepted_words_nest_only_where_they_mean_something() {
        // A later rewrite may land inside words accepted earlier.
        let rewritten =
            "<p><span class=\"ai-kept\">a <span class=\"ai ai-1\">b</span> c</span></p>";
        assert_eq!(sanitise(rewritten), rewritten);
        assert!(!to_plain_mine(rewritten).contains('b'));
        // Inside the model's ink, each other or a tracked change it says nothing.
        assert_eq!(
            sanitise("<p><span class=\"ai\">a <span class=\"ai-kept\">b</span> c</span> d</p>"),
            "<p><span class=\"ai\">a b c</span> d</p>"
        );
        assert_eq!(
            sanitise(
                "<p><span class=\"ai-kept\">a <span class=\"ai-kept\">b</span> c</span> d</p>"
            ),
            "<p><span class=\"ai-kept\">a b c</span> d</p>"
        );
        assert_eq!(
            sanitise(
                "<p><span class=\"chg-fix\" data-was=\"x\"><span class=\"ai-kept\">a</span></span></p>"
            ),
            "<p><span class=\"chg-fix\" data-was=\"x\">a</span></p>"
        );
        assert_eq!(
            sanitise("<p><span class=\"ai ai-kept\">a</span></p>"),
            "<p><span class=\"ai\">a</span></p>"
        );
    }

    #[test]
    fn script_and_style_go_with_their_contents() {
        assert_eq!(
            sanitise(
                "<p>a</p><script>alert('<p>x</p>')</script><style>p { color: red }</style><p>b</p>"
            ),
            "<p>a</p><p>b</p>"
        );
        assert_eq!(sanitise("<p>a</p><SCRIPT>never closed <p>b</p>"), "<p>a</p>");
        assert_eq!(sanitise("<p>a</p></script><p>b</p>"), "<p>a</p><p>b</p>");
    }

    #[test]
    fn other_tags_are_unwrapped_and_attributes_dropped() {
        assert_eq!(
            sanitise("<p onclick=\"evil()\" class=\"x\">see <a href=\"javascript:evil()\">this <small>link</small></a></p>"),
            "<p>see this link</p>"
        );
        assert_eq!(sanitise("<p><font color=red>x</font></p>"), "<p>x</p>");
    }

    #[test]
    fn pasted_lists_do_not_run_together() {
        assert_eq!(sanitise("<ul><li>one</li><li>two</li></ul>"), "<p>one</p><p>two</p>");
        assert_eq!(sanitise("<h5>small</h5>text"), "<p>small</p><p>text</p>");
    }

    #[test]
    fn the_allowed_entities_stay_and_stray_characters_are_escaped() {
        assert_eq!(
            sanitise("<p>a &amp; b &lt; c &gt; d &quot;e&quot; f&#39;s&nbsp;g</p>"),
            "<p>a &amp; b &lt; c &gt; d &quot;e&quot; f&#39;s&nbsp;g</p>"
        );
        assert_eq!(sanitise("<p>5 < 6 & 7</p>"), "<p>5 &lt; 6 &amp; 7</p>");
        assert_eq!(sanitise("<p>&copy; &#x41; &amp</p>"), "<p>&amp;copy; &amp;#x41; &amp;amp</p>");
        assert_eq!(sanitise("<p>x\u{a0}y</p>"), "<p>x&nbsp;y</p>");
        assert_eq!(sanitise("<p>it's \"fine\"</p>"), "<p>it's \"fine\"</p>");
    }

    #[test]
    fn text_at_the_top_level_is_wrapped_in_a_paragraph() {
        assert_eq!(sanitise("just words"), "<p>just words</p>");
        assert_eq!(sanitise("a<br>b"), "<p>a<br>b</p>");
        assert_eq!(sanitise("<em>a</em> b<p>c</p>d"), "<p><em>a</em> b</p><p>c</p><p>d</p>");
    }

    #[test]
    fn empty_paragraphs_go_but_a_blank_line_stays() {
        assert_eq!(sanitise("<p></p><p> </p><p>\n</p><p><em></em></p>"), "");
        assert_eq!(sanitise("<p>a</p><p><br></p><p>b</p>"), "<p>a</p><p><br></p><p>b</p>");
        assert_eq!(sanitise("<h1></h1><blockquote></blockquote>"), "");
    }

    #[test]
    fn unclosed_tags_are_closed_and_stray_closers_ignored() {
        assert_eq!(sanitise("<p>a <em>b <strong>c"), "<p>a <em>b <strong>c</strong></em></p>");
        assert_eq!(sanitise("</em></p>a</strong></div>"), "<p>a</p>");
        assert_eq!(
            sanitise("<p><em><strong>a</em>b</strong></p>"),
            "<p><em><strong>a</strong></em>b</p>"
        );
    }

    #[test]
    fn a_blockquote_holds_the_paragraphs_inside_it() {
        assert_eq!(
            sanitise("<blockquote><p>a</p><p>b</p></blockquote><p>c</p>"),
            "<blockquote>a</blockquote><blockquote>b</blockquote><p>c</p>"
        );
        assert_eq!(sanitise("<blockquote>a</blockquote>b"), "<blockquote>a</blockquote><p>b</p>");
    }

    #[test]
    fn whitespace_is_collapsed_the_way_a_page_would() {
        assert_eq!(
            sanitise("<p>\n    one   two\n  <em> three </em>  \n</p>\n<p>four</p>\n"),
            "<p>one two <em>three</em></p><p>four</p>"
        );
        assert_eq!(sanitise("<p>a<br>  b</p>"), "<p>a<br>b</p>");
    }

    #[test]
    fn comments_and_declarations_are_dropped() {
        assert_eq!(sanitise("<!DOCTYPE html><p>a<!-- <p>no</p> -->b</p><!-- open"), "<p>ab</p>");
    }

    #[test]
    fn hostile_markup_comes_out_inert() {
        for hostile in [
            "<img src=x onerror=alert(1)>",
            "<p><img src=\"x\" onerror=\"alert(1)\">text</p>",
            "<scr<script>ipt>alert(1)</scr</script>ipt>",
            "<svg><script>alert(1)</script></svg>",
            "<a href=\"javascript:alert(1)\">x</a>",
            "<iframe src=\"//evil\"></iframe>",
            "<p onmouseover=alert(1) <b>x</p>",
            "<style>@import 'x'</style><p style=\"x\">y</p>",
            "<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>",
            "<b <i onclick=x>text</i>",
            "<span class=\"ai\" onclick=\"x\">y</span>",
            "<math><mi xlink:href=\"javascript:x\">",
        ] {
            let out = sanitise(hostile);
            assert_only_allowed_tags(&out);
            assert!(!out.contains("href"), "{hostile} -> {out}");
        }
        assert_eq!(sanitise("<img src=x onerror=alert(1)>"), "");
        assert_eq!(sanitise("<scr<script>ipt>alert(1)"), "<p>ipt>alert(1)</p>");
    }

    #[test]
    fn a_tag_that_never_ends_is_text_not_a_tag() {
        assert_eq!(
            sanitise("<p>x <img src=x onerror=alert(1)"),
            "<p>x &lt;img src=x onerror=alert(1)</p>"
        );
        assert_eq!(
            sanitise("<p title=\"never closed>x</p>"),
            "<p>&lt;p title=\"never closed>x</p>"
        );
    }

    #[test]
    fn a_million_open_tags_do_not_take_the_stack() {
        let deep = "<em>".repeat(200_000) + "x";
        let out = sanitise(&deep);
        assert!(out.contains('x') && out.len() < 1_000);
        let spans = "<span>".repeat(200_000) + "x";
        assert_eq!(sanitise(&spans), "<p>x</p>");
        let strays = "<a ".repeat(100_000);
        let _ = sanitise(&strays);
    }

    #[test]
    fn control_characters_are_dropped() {
        assert_eq!(sanitise("<p>a\u{0}b\u{7}c\u{85}d</p>"), "<p>abcd</p>");
    }

    #[test]
    fn sanitising_twice_changes_nothing() {
        let samples = [
            "",
            "plain",
            "<p>a</p>",
            "<p>a &amp; b &amp;amp; c</p>",
            "a < b > c & d",
            "<div><div>x</div><span>y</span></div>",
            "<p><em><strong>a</em>b</strong> c</p>",
            "<p><span class=\"ai\">a<span>b</span> c </span> d</p>",
            "<blockquote><h1>t</h1>u<p>v</p></blockquote>w",
            "<ul><li>a<li>b</ul>",
            "<p> a <br> b <br></p>",
            "<p>x <img onerror=y> <b>z</p>",
            "<p>a&nbsp;&nbsp;b &#39; &quot;</p>",
            "<script>x</script><p>y",
            "<!-- c --><p>d</p>",
            "<p title='a>b'>c</p>",
            "<scr<script>ipt>",
        ];
        for s in samples {
            let once = sanitise(s);
            assert_eq!(sanitise(&once), once, "not idempotent for {s:?}");
            assert_only_allowed_tags(&once);
        }
    }

    /// Random soup made of the pieces that matter, so the properties are checked
    /// on shapes nobody thought to write down.
    #[test]
    fn random_markup_is_always_idempotent_and_safe() {
        let pieces = [
            "<p>",
            "</p>",
            "<div>",
            "</div>",
            "<em>",
            "</em>",
            "<i>",
            "</i>",
            "<b>",
            "</b>",
            "<strong>",
            "</strong>",
            "<span class=\"ai\">",
            "<span>",
            "</span>",
            "<br>",
            "<br/>",
            "<h1>",
            "</h1>",
            "<h2>",
            "<blockquote>",
            "</blockquote>",
            "<ul><li>",
            "</li></ul>",
            "<script>",
            "</script>",
            "<style>",
            "</style>",
            "<!--",
            "-->",
            "<img onerror=x>",
            "<a href=\"x\">",
            "</a>",
            "<p class='",
            "'>",
            "\"",
            "'",
            "<",
            ">",
            "&",
            "&amp;",
            "&lt;",
            "&nbsp;",
            "&#39;",
            "&bogus;",
            " ",
            "  ",
            "\n",
            "\t",
            "a",
            "bc ",
            " d",
            "\u{a0}",
            "é",
            "<scr",
            "ipt>",
            "</",
            "<!",
            "<?x?>",
        ];
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..3_000 {
            let n = (next() % 24) as usize;
            let html: String =
                (0..n).map(|_| pieces[(next() % pieces.len() as u64) as usize]).collect();
            let once = sanitise(&html);
            assert_eq!(sanitise(&once), once, "not idempotent for {html:?}");
            assert_only_allowed_tags(&once);
        }
    }

    fn assert_only_allowed_tags(out: &str) {
        let allowed = [
            "p>",
            "p data-li=\"\">",
            "/p>",
            "h1>",
            "/h1>",
            "h2>",
            "/h2>",
            "h3>",
            "/h3>",
            "blockquote>",
            "/blockquote>",
            "em>",
            "/em>",
            "strong>",
            "/strong>",
            "br>",
            "span class=\"ai\">",
            "/span>",
        ];
        for (i, _) in out.match_indices('<') {
            assert!(allowed.iter().any(|a| out[i + 1..].starts_with(a)), "stray markup in {out:?}");
        }
    }

    // -- to_plain / to_markdown --------------------------------------------

    #[test]
    fn plain_text_has_paragraphs_a_blank_line_apart_and_entities_decoded() {
        let body = "<h1>Title</h1><p>one<br>two &amp; <em>three</em></p><p><br></p><blockquote>q &lt;x&gt;</blockquote>";
        assert_eq!(to_plain(body), "Title\n\none\ntwo & three\n\nq <x>");
        assert_eq!(to_plain(""), "");
        assert_eq!(to_plain("<p>a&nbsp;b &amp;lt;</p>"), "a b &lt;");
    }

    #[test]
    fn the_writers_own_words_leave_out_the_models_yellow_ink() {
        let body = "<p>mine <span class=\"ai\">the model's</span> again</p>\
                    <p><span class=\"ai\">all the model's</span></p>\
                    <p>a <em>kept <span class=\"ai\">nested</span></em> one</p>";
        assert_eq!(to_plain_mine(body), "mine  again\n\na kept  one");
        assert_eq!(
            to_plain(body),
            "mine the model's again\n\nall the model's\n\na kept nested one"
        );
        assert_eq!(to_plain_mine("<p><span class=\"ai\">only the model</span></p>"), "");
        assert_eq!(to_plain_mine(""), "");
    }

    #[test]
    fn plain_text_is_safe_on_unsanitised_input() {
        assert_eq!(to_plain("<script>x</script><div>a</div>b"), "a\n\nb");
    }

    #[test]
    fn markdown_has_a_title_then_blocks_a_blank_line_apart() {
        let body = "<h1>One</h1><h2>Two</h2><h3>Three</h3><p>plain <em>soft</em> <strong>hard</strong></p>\
                    <blockquote>said</blockquote><p>x<br>y</p>";
        assert_eq!(
            to_markdown("My note", body),
            "# My note\n\n# One\n\n## Two\n\n### Three\n\nplain *soft* **hard**\n\n> said\n\nx  \ny\n"
        );
    }

    #[test]
    fn markdown_fences_the_models_words_and_skips_an_empty_title() {
        assert_eq!(
            to_markdown("", "<p>mine <span class=\"ai\">theirs</span> mine again</p>"),
            "mine <ai>theirs</ai> mine again\n"
        );
        assert_eq!(to_markdown("   ", ""), "");
        assert_eq!(to_markdown("Only a title", ""), "# Only a title\n");
    }

    #[test]
    fn markdown_moves_spaces_out_of_a_mark_so_it_still_reads_as_one() {
        assert_eq!(to_markdown("", "<p>a<em> b </em>c</p>"), "a *b* c\n");
        assert_eq!(to_markdown("", "<p>a &amp; b</p>"), "a & b\n");
        assert_eq!(to_markdown("a\nb", ""), "# a b\n");
    }

    #[test]
    fn markdown_quotes_keep_their_line_breaks() {
        assert_eq!(to_markdown("", "<blockquote>a<br>b</blockquote>"), "> a  \n> b\n");
    }

    #[test]
    fn a_list_item_is_a_paragraph_that_says_so_and_keeps_its_id() {
        let body = "<p>one</p><p data-li=\"\" data-pid=\"item01\">two</p><p data-li>three</p>";
        let kept = sanitise(body);
        assert_eq!(
            kept,
            "<p>one</p><p data-li=\"\" data-pid=\"item01\">two</p><p data-li=\"\">three</p>"
        );
        assert_eq!(sanitise(&kept), kept, "idempotent");
        // Only the bare attribute is read: a value, or any other attribute, adds nothing.
        assert_eq!(sanitise("<p data-li=\"x\" onclick=\"y\">a</p>"), "<p data-li=\"\">a</p>");
    }

    #[test]
    fn markdown_writes_a_run_of_items_as_one_list() {
        assert_eq!(
            to_markdown("", "<p>a</p><p data-li=\"\">x</p><p data-li=\"\">y</p><p>b</p>"),
            "a\n\n- x\n- y\n\nb\n"
        );
    }

    #[test]
    fn a_markdown_copy_lands_beside_the_others_and_a_bad_path_is_not_an_error() {
        let dir = std::env::temp_dir().join(format!("aigraph-notes-{}", std::process::id()));
        write_mirror(&dir, 7, "T", "<p>body</p>");
        let written = std::fs::read_to_string(dir.join("7.md")).unwrap();
        assert_eq!(written, "# T\n\nbody\n");
        std::fs::remove_dir_all(&dir).ok();

        // A path that cannot be a directory: logged, not raised.
        let file = std::env::temp_dir().join(format!("aigraph-notes-file-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        write_mirror(&file.join("inside"), 1, "T", "");
        std::fs::remove_file(&file).ok();
    }

    #[test]
    fn a_markdown_copy_can_be_taken_away_and_missing_is_fine() {
        let dir = std::env::temp_dir().join(format!("aigraph-notes-rm-{}", std::process::id()));
        write_mirror(&dir, 3, "T", "<p>body</p>");
        assert!(dir.join("3.md").exists());
        remove_mirror(&dir, 3);
        assert!(!dir.join("3.md").exists());
        remove_mirror(&dir, 3);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_notes_folder_sits_beside_the_transcripts() {
        let md = Path::new("data").join("transcripts");
        assert_eq!(mirror_dir(&md), Path::new("data").join("notes"));
    }

    // -- conversation_body / preview ---------------------------------------

    #[test]
    fn a_conversation_becomes_paragraphs_with_the_models_marked() {
        let body = conversation_body([
            (false, "first line\nsecond line\n\nnew paragraph"),
            (true, "I think a < b & c"),
            (false, "  \n\n"),
            (true, "line one\r\n\r\nline two"),
        ]);
        assert_eq!(
            body,
            "<p>first line<br>second line</p><p>new paragraph</p>\
             <p><span class=\"ai\">I think a &lt; b &amp; c</span></p>\
             <p><span class=\"ai\">line one</span></p><p><span class=\"ai\">line two</span></p>"
        );
        assert_eq!(sanitise(&body), body);
    }

    #[test]
    fn text_that_looks_like_markup_is_text() {
        let body = conversation_body([(false, "<script>alert(1)</script> and <b>bold</b>")]);
        assert_eq!(
            body,
            "<p>&lt;script&gt;alert(1)&lt;/script&gt; and &lt;b&gt;bold&lt;/b&gt;</p>"
        );
        assert_eq!(to_plain(&body), "<script>alert(1)</script> and <b>bold</b>");
    }

    #[test]
    fn a_preview_is_the_start_of_the_text_on_one_line() {
        let body = "<h1>Title</h1><p>one<br>two</p><p>three</p>";
        assert_eq!(summarise(body, 140), ("Title one two three".to_string(), 4));
        assert_eq!(summarise(body, 7).0, "Title o");
        assert_eq!(summarise("", 10), (String::new(), 0));
        let long = format!("<p>{}</p>", "word ".repeat(100));
        let (preview, words) = summarise(&long, 140);
        assert_eq!(words, 100);
        assert_eq!(preview.chars().count(), 139, "cut at 140 characters, then trimmed");
        assert!(preview.starts_with("word word"));
    }

    // -- model prompts -----------------------------------------------------

    #[test]
    fn the_actions_are_told_apart() {
        assert_eq!(Action::parse("continue"), Ok(Action::Continue));
        assert_eq!(Action::parse("ask"), Ok(Action::Ask));
        assert_eq!(Action::parse("reorganise"), Ok(Action::Reorganise));
        assert_eq!(Action::parse("custom"), Ok(Action::Custom));
        assert!(Action::parse("summarise").is_err());
        assert!(Action::parse("").is_err());
    }

    #[test]
    fn each_action_has_its_own_brief_on_top_of_the_shared_one() {
        for action in [Action::Continue, Action::Ask, Action::Reorganise, Action::Custom] {
            let s = system(action);
            assert!(s.contains("co-author inside someone's private notebook"), "{s}");
            assert!(s.contains("Return only the text to insert."), "{s}");
        }
        assert!(system(Action::Continue).contains("one to three short paragraphs"));
        assert!(system(Action::Ask).contains("Ask ONE probing question"));
        assert!(system(Action::Reorganise).contains("using only the person's own claims"));
        assert!(system(Action::Custom).contains("Follow the person's instruction"));
        assert!(!system(Action::Ask).contains("one to three short paragraphs"));
    }

    #[test]
    fn a_continue_request_quotes_the_note_so_far() {
        let r = request(Action::Continue, "my thought so far", None, None, None);
        assert!(r.contains("THE NOTE SO FAR"));
        assert!(r.contains("my thought so far"));
        assert!(!r.contains("THE SELECTION"));
    }

    #[test]
    fn a_selection_request_carries_its_surroundings_and_wording() {
        let r = request(
            Action::Custom,
            "before text",
            Some("picked"),
            Some("after text"),
            Some("make it angrier"),
        );
        assert!(r.contains("THE NOTE BEFORE THE SELECTION") && r.contains("before text"));
        assert!(r.contains("THE SELECTION") && r.contains("picked"));
        assert!(r.contains("THE NOTE AFTER THE SELECTION") && r.contains("after text"));
        assert!(r.contains("THE PERSON'S INSTRUCTION: make it angrier"));

        let ask = request(Action::Ask, "", Some("picked"), None, Some("be gentle"));
        assert!(!ask.contains("BEFORE THE SELECTION") && !ask.contains("AFTER THE SELECTION"));
        assert!(ask.contains("The person adds: be gentle"));

        let plain = request(Action::Reorganise, "b", Some("picked"), None, Some("ignored"));
        assert!(!plain.contains("ignored"));
    }

    #[test]
    fn the_context_is_capped_on_character_boundaries() {
        let before = "é".repeat(20_000);
        let after = "ü".repeat(10_000);
        let selection = "ß".repeat(10_000);
        let r = request(Action::Ask, &before, Some(&selection), Some(&after), None);
        assert_eq!(r.matches('é').count(), 12_000);
        assert_eq!(r.matches('ü').count(), 3_000);
        assert_eq!(r.matches('ß').count(), 6_000);

        // The end of `before` is what is kept, and the start of `after`.
        let marked = format!("{}END", "x".repeat(20_000));
        assert!(request(Action::Continue, &marked, None, None, None).contains("xEND"));
        let marked = format!("START{}", "x".repeat(20_000));
        let r = request(Action::Ask, "", Some("s"), Some(&marked), None);
        assert!(r.contains("START") && r.matches('x').count() == 3_000 - 5);

        assert_eq!(tail("abc", 5), "abc");
        assert_eq!(tail("abcdef", 3), "def");
        assert_eq!(head("abcdef", 3), "abc");
        assert_eq!(head("abc", 5), "abc");
        assert_eq!(tail("", 3), "");
    }

    #[test]
    fn a_request_with_nothing_to_work_on_is_refused() {
        assert!(check(Action::Continue, "  ", None, None).is_err());
        assert!(check(Action::Continue, "text", None, None).is_ok());
        assert!(check(Action::Ask, "text", None, None).is_err());
        assert!(check(Action::Ask, "", Some("  "), None).is_err());
        assert!(check(Action::Ask, "", Some("picked"), None).is_ok());
        assert!(check(Action::Reorganise, "", Some("picked"), None).is_ok());
        assert!(check(Action::Custom, "", Some("picked"), None).is_err());
        assert!(check(Action::Custom, "", Some("picked"), Some("  ")).is_err());
        assert!(check(Action::Custom, "", Some("picked"), Some("shorter")).is_ok());
    }

    #[test]
    fn a_reply_is_taken_down_to_the_text_to_insert() {
        assert_eq!(clean_reply("  hello  "), "hello");
        assert_eq!(clean_reply("\"A quoted reply.\""), "A quoted reply.");
        assert_eq!(clean_reply("\u{201c}Curly.\u{201d}"), "Curly.");
        assert_eq!(clean_reply("```\nfenced\n```"), "fenced");
        assert_eq!(clean_reply("```text\nfenced\nlines\n```"), "fenced\nlines");
        assert_eq!(clean_reply("```\n\"both\"\n```"), "both");
        assert_eq!(clean_reply("a\n\n\n\nb\r\n\r\n\r\nc"), "a\n\nb\n\nc");
        assert_eq!(clean_reply("line  \nnext"), "line\nnext");
        assert_eq!(clean_reply(""), "");
        assert_eq!(clean_reply("```"), "```");
    }

    #[test]
    fn quotes_that_are_not_a_wrapper_are_left_alone() {
        assert_eq!(clean_reply("\"one\"\n\n\"two\""), "\"one\"\n\n\"two\"");
        assert_eq!(clean_reply("He said \"stop\""), "He said \"stop\"");
        assert_eq!(clean_reply("\"Start\" and end"), "\"Start\" and end");
    }

    // -- suggested prompts -------------------------------------------------

    #[test]
    fn suggestions_lose_their_bullets_numbers_and_quotes() {
        let raw = "Here are some ideas:\n1. Ask me a harder question\n2) \"Say it shorter\"\n- *What is missing?*\n\u{2022} Say it shorter\n\n   \n3: Find the contradiction\n5. One more than four";
        assert_eq!(
            parse_prompt_lines(raw),
            vec![
                "Ask me a harder question",
                "Say it shorter",
                "What is missing?",
                "Find the contradiction"
            ]
        );
    }

    #[test]
    fn long_and_repeated_suggestions_are_dropped() {
        let long = "x".repeat(81);
        let ok = "y".repeat(80);
        let raw = format!("{long}\n{ok}\nSame\nsame\nSAME");
        assert_eq!(parse_prompt_lines(&raw), vec![ok, "Same".to_string()]);
        assert!(parse_prompt_lines("").is_empty());
        assert!(parse_prompt_lines("Sorry, I cannot:").is_empty());
    }

    #[test]
    fn four_suggestions_is_the_most_there_are() {
        assert_eq!(parse_prompt_lines("a\nb\nc\nd\ne\nf").len(), 4);
    }

    #[test]
    fn suggestions_are_topped_up_to_three_and_never_empty() {
        assert_eq!(finish_prompts(""), fallback_prompts());
        assert_eq!(finish_prompts("???:\n"), fallback_prompts());
        let one = finish_prompts("Say it plainly");
        assert_eq!(one.len(), 3);
        assert_eq!(one[0], "Say it plainly");
        let two = finish_prompts("Reorganise this\nSay it plainly");
        assert_eq!(two, vec!["Reorganise this", "Say it plainly", "Ask me a question about this"]);
        assert_eq!(finish_prompts("a\nb\nc\nd").len(), 4);
        assert_eq!(fallback_prompts().len(), 3);
    }

    #[test]
    fn the_suggestion_request_quotes_the_selection_and_its_surroundings() {
        let r = suggest_request("picked", "around it");
        assert!(r.contains("picked") && r.contains("around it"));
        assert!(!suggest_request("picked", "  ").contains("THE NOTE AROUND IT"));
        assert!(suggest_system().contains("one per line"));
    }

    // ── paragraph ids ───────────────────────────────────────────────────────

    /// Hands out `a00001`, `a00002`, … so a test can say which id a block got.
    fn counting() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("a{n:05}")
        }
    }

    #[test]
    fn a_valid_pid_is_kept_by_the_sanitiser_and_an_invalid_one_is_dropped() {
        assert_eq!(sanitise("<p data-pid=\"abc123\">x</p>"), "<p data-pid=\"abc123\">x</p>");
        assert_eq!(sanitise("<h2 data-pid=\"h2h2h2\">x</h2>"), "<h2 data-pid=\"h2h2h2\">x</h2>");
        for bad in ["ABC123", "abc12", "abc-123", "a b c 1 2 3", "abcdefghijklmnopq", ""] {
            assert_eq!(sanitise(&format!("<p data-pid=\"{bad}\">x</p>")), "<p>x</p>", "{bad}");
        }
        // Idempotent with ids in it, as without.
        let once = sanitise(
            "<p data-pid=\"abc123\">x <em>y</em></p><blockquote data-pid=\"q12345\">z</blockquote>",
        );
        assert_eq!(sanitise(&once), once);
    }

    #[test]
    fn a_pid_on_something_that_is_not_a_block_is_not_kept() {
        assert_eq!(sanitise("<p>x <span data-pid=\"abc123\">y</span></p>"), "<p>x y</p>");
        assert_eq!(sanitise("<p>x <em data-pid=\"abc123\">y</em></p>"), "<p>x <em>y</em></p>");
    }

    #[test]
    fn a_blockquote_id_goes_to_its_first_line_unless_the_line_has_its_own() {
        assert_eq!(
            sanitise("<blockquote data-pid=\"q12345\">words</blockquote>"),
            "<blockquote data-pid=\"q12345\">words</blockquote>"
        );
        assert_eq!(
            sanitise("<blockquote data-pid=\"q12345\"><p>one</p><p>two</p></blockquote>"),
            "<blockquote data-pid=\"q12345\">one</blockquote><blockquote>two</blockquote>"
        );
        assert_eq!(
            sanitise("<blockquote data-pid=\"q12345\"><p data-pid=\"own123\">one</p></blockquote>"),
            "<blockquote data-pid=\"own123\">one</blockquote>"
        );
        // The id is not left over for the paragraph after the quotation.
        assert_eq!(
            sanitise("<blockquote data-pid=\"q12345\"></blockquote><p>after</p>"),
            "<p>after</p>"
        );
    }

    #[test]
    fn a_pending_split_survives_a_save_and_only_a_valid_id_does() {
        let body = "<p data-pid=\"head01\">one</p>\
                    <p data-pid=\"tail01\" data-split=\"head01\">two <strong>bold</strong></p>\
                    <blockquote data-split=\"head01\">three</blockquote>";
        assert_eq!(sanitise(body), body);
        // Written in the one order whatever order it came in, so a save of what
        // a page hands back is not a change of its own.
        assert_eq!(
            sanitise("<p data-split=\"head01\" data-pid=\"tail01\">two</p>"),
            "<p data-pid=\"tail01\" data-split=\"head01\">two</p>"
        );
        for bad in ["ABC123", "abc12", "x\" onclick=\"alert(1)", ""] {
            assert_eq!(sanitise(&format!("<p data-split='{bad}'>x</p>")), "<p>x</p>", "{bad}");
        }
        // Not read off anything but a block.
        assert_eq!(sanitise("<p>x <em data-split=\"head01\">y</em></p>"), "<p>x <em>y</em></p>");
        // A quotation's goes to its first line, and no further.
        assert_eq!(
            sanitise("<blockquote data-split=\"head01\"><p>one</p><p>two</p></blockquote><p>3</p>"),
            "<blockquote data-split=\"head01\">one</blockquote><blockquote>two</blockquote><p>3</p>"
        );
        // Giving blocks their ids keeps it, and the views never see it.
        let given = assign_pids("<p>one</p><p data-split=\"a00001\">two</p>", counting());
        assert_eq!(
            given,
            "<p data-pid=\"a00001\">one</p><p data-pid=\"a00002\" data-split=\"a00001\">two</p>"
        );
        let plain = "<p data-pid=\"a00001\">one</p><p data-pid=\"a00002\">two</p>";
        assert_eq!(to_plain(&given), to_plain(plain));
        assert_eq!(to_plain_mine(&given), to_plain_mine(plain));
        assert_eq!(to_markdown("T", &given), to_markdown("T", plain));
    }

    #[test]
    fn every_block_gets_an_id_and_the_ones_it_had_stay() {
        let got = assign_pids("<p>one</p><h2 data-pid=\"keep01\">two</h2><p>three</p>", counting());
        assert_eq!(
            got,
            "<p data-pid=\"a00001\">one</p><h2 data-pid=\"keep01\">two</h2><p data-pid=\"a00002\">three</p>"
        );
        // Nothing left to do the second time.
        assert_eq!(assign_pids(&got, counting()), got);
    }

    #[test]
    fn the_first_holder_of_an_id_keeps_it_and_a_copy_is_given_another() {
        let got = assign_pids(
            "<p data-pid=\"same01\">split</p><p data-pid=\"same01\">here</p><p data-pid=\"same01\">too</p>",
            counting(),
        );
        assert_eq!(
            got,
            "<p data-pid=\"same01\">split</p><p data-pid=\"a00001\">here</p><p data-pid=\"a00002\">too</p>"
        );
    }

    #[test]
    fn an_invalid_id_is_replaced_and_a_fresh_one_that_is_taken_is_asked_again() {
        // The generator offers the id the second block already holds, then a bad
        // one, then a good one.
        let mut offers =
            vec!["bad id!".to_string(), "keep01".to_string(), "fresh1".to_string()].into_iter();
        let got =
            assign_pids("<p data-pid=\"keep01\">one</p><p data-pid=\"NOPE\">two</p>", move || {
                offers.next().unwrap()
            });
        assert_eq!(got, "<p data-pid=\"keep01\">one</p><p data-pid=\"fresh1\">two</p>");
    }

    #[test]
    fn a_generator_that_never_varies_cannot_hang_a_save() {
        let got = assign_pids("<p>a</p><p>b</p><p>c</p>", || "samesame".to_string());
        let ids: Vec<&str> =
            got.split("data-pid=\"").skip(1).map(|s| s.split('"').next().unwrap()).collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(ids[0], "samesame");
        assert!(ids.iter().all(|i| valid_pid(i)), "{ids:?}");
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 3, "{ids:?}");
    }

    #[test]
    fn ids_are_given_through_a_messy_body_and_bare_text_too() {
        let got = assign_pids(
            "bare words<div>in a div</div><p><br></p><ul><li>item</li></ul>",
            counting(),
        );
        assert_eq!(
            got,
            "<p data-pid=\"a00001\">bare words</p><p data-pid=\"a00002\">in a div</p>\
             <p data-pid=\"a00003\"><br></p><p data-pid=\"a00004\">item</p>"
        );
        assert_eq!(assign_pids("", counting()), "");
        assert_eq!(assign_pids("   ", counting()), "");
        // A hostile id is not kept, and the markup round it is dropped as ever.
        assert_eq!(
            assign_pids("<p data-pid=\"x\\\"onclick=alert(1)\">hi</p>", counting()),
            "<p data-pid=\"a00001\">hi</p>"
        );
    }

    #[test]
    fn what_a_note_says_does_not_depend_on_its_ids() {
        let plain = "<p>one <em>two</em></p><h2>three</h2><blockquote>four</blockquote>";
        let ided = assign_pids(plain, counting());
        assert_ne!(plain, ided);
        assert_eq!(to_plain(plain), to_plain(&ided));
        assert_eq!(to_markdown("T", plain), to_markdown("T", &ided));
        assert_eq!(summarise(plain, 40), summarise(&ided, 40));
    }

    #[test]
    fn made_ids_are_valid_and_do_not_repeat() {
        let made: Vec<String> = (0..2_000).map(|_| new_pid()).collect();
        assert!(made.iter().all(|p| valid_pid(p)), "{:?}", made.iter().find(|p| !valid_pid(p)));
        let mut unique = made.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), made.len());
    }

    #[test]
    fn the_inside_of_a_paragraph_is_cut_to_the_subset() {
        assert_eq!(
            sanitise_inner("a <strong>b</strong> <script>x()</script>c"),
            "a <strong>b</strong> c"
        );
        assert_eq!(
            sanitise_inner("<span class=\"ai\">new</span> <img src=x onerror=alert(1)>"),
            "<span class=\"ai\">new</span>"
        );
        assert_eq!(sanitise_inner("one</p><p>two"), "one<br>two");
        assert_eq!(sanitise_inner(""), "");
    }
}
