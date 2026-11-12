//! A made document read the way its file will be written.
//!
//! Mirrors `export/markdown.rs` and the deck writer in `export/ooxml.rs`: the
//! same `# Title` rule, a slide per heading, the same six lines before a
//! slide continues. The deck on screen has to be the deck that gets saved, or
//! the preview is a promise the file breaks.

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading { level: usize, text: String },
    Para(String),
    Bullet(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slide {
    pub head: String,
    /// (text, is a bullet).
    pub lines: Vec<(String, bool)>,
}

/// Lines a slide holds before the rest is continued on the next one.
pub const LINES_PER_SLIDE: usize = 6;

/// The inline marks a slide cannot carry come off; the words stay.
pub fn plain(text: &str) -> String {
    // `[words](target)` and `[words]` both become `words`.
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|c| open + c) else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..close]);
        rest = &rest[close + 1..];
        if rest.starts_with('(') {
            if let Some(end) = rest.find(')') {
                rest = &rest[end + 1..];
            }
        }
    }
    out.push_str(rest);
    out.chars().filter(|c| !matches!(c, '*' | '_' | '`')).collect::<String>().trim().to_string()
}

/// `## Title` as (level capped at 3, text).
fn heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    line[hashes..].strip_prefix(' ').map(|text| (hashes.min(3), text))
}

/// `- item`, `* item`, `+ item`, `1. item` or `1) item`.
fn bullet(line: &str) -> Option<&str> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
        return Some(rest.trim_start());
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=3).contains(&digits) {
        return None;
    }
    let rest = &line[digits..];
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")).map(str::trim_start)
}

/// Markdown read into headings, paragraphs and bullets.
pub fn parse_blocks(md: &str) -> Vec<Block> {
    fn flush(para: &mut Vec<&str>, out: &mut Vec<Block>) {
        if para.is_empty() {
            return;
        }
        let text = plain(&para.join(" "));
        para.clear();
        if !text.is_empty() {
            out.push(Block::Para(text));
        }
    }

    let mut out = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    let mut fenced = false;
    for raw in md.split('\n') {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            flush(&mut para, &mut out);
            fenced = !fenced;
            continue;
        }
        if fenced {
            if !trimmed.is_empty() {
                out.push(Block::Para(trimmed.to_string()));
            }
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut para, &mut out);
            continue;
        }
        if let Some((level, text)) = heading(trimmed) {
            flush(&mut para, &mut out);
            let text = plain(text);
            if !text.is_empty() {
                out.push(Block::Heading { level, text });
            }
            continue;
        }
        if let Some(item) = bullet(trimmed) {
            flush(&mut para, &mut out);
            let text = plain(item);
            if !text.is_empty() {
                out.push(Block::Bullet(text));
            }
            continue;
        }
        // A rule: three or more of - * _ and nothing else.
        if trimmed.len() >= 3 && trimmed.chars().all(|c| matches!(c, '-' | '*' | '_')) {
            flush(&mut para, &mut out);
            continue;
        }
        para.push(trimmed);
    }
    flush(&mut para, &mut out);
    out
}

/// A deck: the title slide's words, then one slide per heading.
pub fn to_deck(md: &str, fallback: &str) -> (String, Vec<Slide>) {
    let mut blocks = parse_blocks(md);
    let mut title = fallback.trim().to_string();
    if let Some(Block::Heading { level: 1, text }) = blocks.first() {
        title = text.clone();
        blocks.remove(0);
    }

    let mut grouped: Vec<Slide> = Vec::new();
    for b in blocks {
        let line = match b {
            Block::Heading { text, .. } => {
                grouped.push(Slide { head: text, lines: Vec::new() });
                continue;
            }
            Block::Para(text) => (text, false),
            Block::Bullet(text) => (text, true),
        };
        match grouped.last_mut() {
            Some(last) => last.lines.push(line),
            // Anything before the first heading is its own opening slide.
            None => grouped.push(Slide { head: String::new(), lines: vec![line] }),
        }
    }

    let mut slides = Vec::new();
    for s in grouped {
        if s.lines.len() <= LINES_PER_SLIDE {
            slides.push(s);
            continue;
        }
        for (i, chunk) in s.lines.chunks(LINES_PER_SLIDE).enumerate() {
            slides.push(Slide {
                head: if i == 0 { s.head.clone() } else { format!("{} (cont.)", s.head) },
                lines: chunk.to_vec(),
            });
        }
    }
    (title, slides)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_marks_come_off_and_words_stay() {
        assert_eq!(plain("**Bold** [link](http://x) and [ref] `code`"), "Bold link and ref code");
    }

    #[test]
    fn a_deck_is_a_slide_per_heading_and_long_ones_continue() {
        let md = "# Talk\n\nopening line\n\n## One\n- a\n- b\n\n## Two\n".to_string()
            + &(1..=8).map(|n| format!("{n}. item {n}\n")).collect::<String>();
        let (title, slides) = to_deck(&md, "fallback");
        assert_eq!(title, "Talk");
        let heads: Vec<&str> = slides.iter().map(|s| s.head.as_str()).collect();
        assert_eq!(heads, ["", "One", "Two", "Two (cont.)"]);
        assert_eq!(slides[1].lines, [("a".to_string(), true), ("b".to_string(), true)]);
        assert_eq!(slides[3].lines.len(), 2);
    }
}
