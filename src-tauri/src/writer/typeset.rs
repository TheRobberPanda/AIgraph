//! A written book, set for print.
//!
//! Not `crate::book`, which lays out a folder's *ideas* with their quotations
//! under them. This sets the prose the book writer produced the way a printed
//! book is set: a title page, a contents page, each chapter opening on a page
//! of its own, justified paragraphs with the first line indented and no space
//! between them, the book's title at the head of each page and the page number
//! at its foot.
//!
//! A4, a serif at twelve points and generous leading — a manuscript you can
//! print on an office printer and read, rather than a report.

use printpdf::{Color, IndirectFontRef, Mm, PdfDocumentReference, PdfLayerReference, Rgb};

use super::Project;
use crate::book::{Metrics, BOLD, MM_PER_PT, REGULAR};
use crate::export::markdown::{self, Block};

/// For the subtitle, the running head and subheadings. Same family and
/// licence as the other two — see `assets/fonts/LICENSE.md`.
const ITALIC: &[u8] = include_bytes!("../../assets/fonts/NotoSerif-Italic.ttf");

const PAGE_W: f32 = 210.0;
const PAGE_H: f32 = 297.0;
const MARGIN_X: f32 = 27.0;
const MARGIN_TOP: f32 = 30.0;
const MARGIN_BOTTOM: f32 = 28.0;
const MEASURE: f32 = PAGE_W - MARGIN_X * 2.0;
const FLOOR: f32 = PAGE_H - MARGIN_BOTTOM;

const BODY_PT: f32 = 12.0;
const BODY_LEAD: f32 = 7.2;
/// The first line of every paragraph but the first after a heading.
const INDENT: f32 = 7.0;
const HEAD_PT: f32 = 8.5;
const FOLIO_PT: f32 = 10.0;
const CHAPTER_PT: f32 = 20.0;

fn ink() -> Color {
    Color::Rgb(Rgb::new(0.0, 0.0, 0.0, None))
}

#[derive(Clone, Copy)]
enum Face {
    Regular = 0,
    Bold = 1,
    Italic = 2,
}

struct Pen<'a> {
    doc: &'a PdfDocumentReference,
    layer: PdfLayerReference,
    fonts: [IndirectFontRef; 3],
    metrics: [Metrics; 3],
    /// Millimetres from the top of the page.
    y: f32,
    /// Pages so far, the title page being the first.
    page: usize,
    /// At the head of every page after a chapter's first; empty for none.
    running: String,
}

impl Pen<'_> {
    fn m(&self, face: Face) -> &Metrics {
        &self.metrics[face as usize]
    }

    /// Text with its top at `y` millimetres from the top of the page.
    fn text(&self, s: &str, pt: f32, x: f32, y: f32, face: Face) {
        if s.is_empty() {
            return;
        }
        self.layer.set_fill_color(ink());
        let baseline = y + pt * MM_PER_PT * 0.78;
        self.layer.use_text(s, pt, Mm(x), Mm(PAGE_H - baseline), &self.fonts[face as usize]);
    }

    /// Lines centred on the page, wrapped to the measure.
    fn centred(&mut self, s: &str, pt: f32, lead: f32, face: Face) {
        for line in self.m(face).wrap(s, pt, MEASURE) {
            let w = self.m(face).width(&line, pt);
            self.text(&line, pt, (PAGE_W - w) / 2.0, self.y, face);
            self.y += lead;
        }
    }

    /// A new page, numbered, with the running head if there is one.
    fn page_break(&mut self) {
        let (page, layer) = self.doc.add_page(Mm(PAGE_W), Mm(PAGE_H), "Page");
        self.layer = self.doc.get_page(page).get_layer(layer);
        self.page += 1;
        self.y = MARGIN_TOP;
        if !self.running.is_empty() {
            let head = self.running.clone();
            let w = self.m(Face::Italic).width(&head, HEAD_PT);
            self.text(&head, HEAD_PT, (PAGE_W - w) / 2.0, MARGIN_TOP - 14.0, Face::Italic);
        }
        let folio = self.page.to_string();
        let w = self.m(Face::Regular).width(&folio, FOLIO_PT);
        self.text(&folio, FOLIO_PT, (PAGE_W - w) / 2.0, FLOOR + 11.0, Face::Regular);
    }

    fn room_for(&mut self, needed: f32) {
        if self.y + needed > FLOOR {
            self.page_break();
        }
    }

    /// Set a paragraph. `first` and `rest` are the indents of its first line
    /// and of the lines after; every line but the last is justified when
    /// `justify` is set.
    #[allow(clippy::too_many_arguments)]
    fn set(
        &mut self,
        text: &str,
        pt: f32,
        lead: f32,
        face: Face,
        first: f32,
        rest: f32,
        justify: bool,
    ) {
        let m = self.m(face);
        let lines: Vec<Vec<(String, f32)>> =
            break_lines(m, text, pt, MEASURE - first, MEASURE - rest)
                .into_iter()
                .map(|l| l.into_iter().map(|w| (w.to_string(), m.width(w, pt))).collect())
                .collect();
        // A paragraph does not leave one line of itself alone at the foot of
        // a page.
        self.room_for(lead * lines.len().min(2) as f32);
        let n = lines.len();
        for (i, words) in lines.into_iter().enumerate() {
            self.room_for(lead);
            let indent = if i == 0 { first } else { rest };
            let x = MARGIN_X + indent;
            if justify && i + 1 < n && words.len() > 1 {
                let natural: f32 = words.iter().map(|(_, w)| w).sum();
                let gap = (MEASURE - indent - natural) / (words.len() - 1) as f32;
                let mut at = x;
                for (word, w) in &words {
                    self.text(word, pt, at, self.y, face);
                    at += w + gap;
                }
            } else {
                let joined = words.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(" ");
                self.text(&joined, pt, x, self.y, face);
            }
            self.y += lead;
        }
    }
}

/// Words broken into lines, the first line `first` wide and the rest `rest`.
/// A word wider than its line still gets a line to itself.
fn break_lines<'t>(
    m: &Metrics,
    text: &'t str,
    pt: f32,
    first: f32,
    rest: f32,
) -> Vec<Vec<&'t str>> {
    let space = m.width(" ", pt);
    let mut lines: Vec<Vec<&str>> = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    let mut w = 0.0;
    for word in text.split_whitespace() {
        let ww = m.width(word, pt);
        let limit = if lines.is_empty() { first } else { rest };
        if !line.is_empty() && w + space + ww > limit {
            lines.push(std::mem::take(&mut line));
            w = 0.0;
        }
        w += if line.is_empty() { ww } else { space + ww };
        line.push(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// A chapter's heading and body. A chapter the model opened with its own
/// `##` heading is called that; otherwise it keeps its outline title.
fn chapter_parts(title: &str, text: &str) -> (String, Vec<Block>) {
    let blocks = markdown::parse(text);
    match blocks.first() {
        Some(Block::Heading { level, text }) if *level <= 2 => (text.clone(), blocks[1..].to_vec()),
        _ => (title.trim().to_string(), blocks),
    }
}

/// Set the written chapters as a book and hand back the PDF.
pub fn render(project: &Project) -> Result<Vec<u8>, String> {
    let chapters: Vec<(String, Vec<Block>)> = project
        .chapters
        .iter()
        .filter(|c| !c.text.trim().is_empty())
        .map(|c| chapter_parts(&c.title, &c.text))
        .collect();
    if chapters.is_empty() {
        return Err("nothing written yet to print".into());
    }
    let title = if project.title.trim().is_empty() { "Untitled" } else { project.title.trim() };

    let font = |e: printpdf::Error| format!("the bundled book font: {e}");
    let (doc, page, layer) = printpdf::PdfDocument::new(title, Mm(PAGE_W), Mm(PAGE_H), "Title");
    let fonts = [
        doc.add_external_font(REGULAR).map_err(font)?,
        doc.add_external_font(BOLD).map_err(font)?,
        doc.add_external_font(ITALIC).map_err(font)?,
    ];
    let metric = |data| Metrics::new(data).map_err(|e| e.to_string());
    let mut pen = Pen {
        doc: &doc,
        layer: doc.get_page(page).get_layer(layer),
        fonts,
        metrics: [metric(REGULAR)?, metric(BOLD)?, metric(ITALIC)?],
        y: 0.0,
        page: 1,
        running: String::new(),
    };

    // The title page.
    pen.y = 92.0;
    pen.centred(title, 26.0, 26.0 * MM_PER_PT * 1.3, Face::Bold);
    if !project.subtitle.trim().is_empty() {
        pen.y += 9.0;
        pen.centred(project.subtitle.trim(), 13.0, 13.0 * MM_PER_PT * 1.6, Face::Italic);
    }
    if !project.author.trim().is_empty() {
        pen.y = pen.y.max(150.0) + 12.0;
        pen.centred(project.author.trim(), 13.0, 8.0, Face::Regular);
    }

    // Held back and filled in last: the contents needs page numbers that only
    // exist once the chapters have been set.
    let per_page = ((FLOOR - MARGIN_TOP - 30.0) / 9.0).floor().max(1.0) as usize;
    let sheets = if chapters.len() > 1 { chapters.len().div_ceil(per_page) } else { 0 };
    let contents: Vec<PdfLayerReference> = (0..sheets)
        .map(|_| {
            pen.page_break();
            pen.layer.clone()
        })
        .collect();

    let mut starts: Vec<(String, usize)> = Vec::new();
    for (name, blocks) in &chapters {
        // A chapter opens a page, lower down, with no running head over it.
        pen.running = String::new();
        pen.page_break();
        pen.running = title.to_string();
        starts.push((name.clone(), pen.page));

        pen.y = MARGIN_TOP + 28.0;
        pen.centred(name, CHAPTER_PT, CHAPTER_PT * MM_PER_PT * 1.3, Face::Bold);
        pen.y += 10.0;

        let mut after_heading = true;
        for block in blocks {
            match block {
                Block::Heading { level, text } => {
                    let (pt, face, before) = if *level <= 2 {
                        (14.0, Face::Bold, 9.0)
                    } else {
                        (BODY_PT, Face::Italic, 6.0)
                    };
                    let lead = pt * MM_PER_PT * 1.4;
                    if pen.y > MARGIN_TOP {
                        pen.y += before;
                    }
                    // Kept with the first lines of what it heads.
                    pen.room_for(lead + BODY_LEAD * 2.0);
                    pen.set(text, pt, lead, face, 0.0, 0.0, false);
                    pen.y += 2.0;
                    after_heading = true;
                }
                Block::Paragraph(text) => {
                    let first = if after_heading { 0.0 } else { INDENT };
                    pen.set(text, BODY_PT, BODY_LEAD, Face::Regular, first, 0.0, true);
                    after_heading = false;
                }
                Block::Bullet(text) => {
                    pen.room_for(BODY_LEAD);
                    pen.text("\u{2022}", BODY_PT, MARGIN_X + INDENT, pen.y, Face::Regular);
                    pen.set(
                        text,
                        BODY_PT,
                        BODY_LEAD,
                        Face::Regular,
                        INDENT + 5.0,
                        INDENT + 5.0,
                        false,
                    );
                    after_heading = false;
                }
            }
        }
    }

    pen.y += 14.0;
    pen.room_for(10.0);
    pen.centred("\u{2014} End \u{2014}", 14.0, 8.0, Face::Regular);

    // Now the contents, on the pages held for it.
    for (sheet, layer) in contents.iter().enumerate() {
        pen.layer = layer.clone();
        pen.y = MARGIN_TOP + 8.0;
        if sheet == 0 {
            pen.centred("Contents", 16.0, 8.0, Face::Bold);
            pen.y += 10.0;
        }
        for (name, folio) in starts.iter().skip(sheet * per_page).take(per_page) {
            let folio = folio.to_string();
            let fw = pen.m(Face::Regular).width(&folio, BODY_PT);
            let lines = pen.m(Face::Regular).wrap(name, BODY_PT, MEASURE - fw - 8.0);
            let mut line = lines[0].clone();
            if lines.len() > 1 {
                line.push('\u{2026}');
            }
            pen.text(&line, BODY_PT, MARGIN_X, pen.y, Face::Regular);
            pen.text(&folio, BODY_PT, PAGE_W - MARGIN_X - fw, pen.y, Face::Regular);
            pen.y += 9.0;
        }
    }

    doc.save_to_bytes().map_err(|e| format!("writing the pdf: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer::Chapter;

    fn project(texts: &[&str]) -> Project {
        Project {
            title: "The Old World".into(),
            subtitle: "Why nothing new is being built".into(),
            author: "Paulo".into(),
            chapters: texts
                .iter()
                .enumerate()
                .map(|(i, t)| Chapter {
                    title: format!("Chapter {i}"),
                    text: t.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_written_book_comes_out_as_a_pdf() {
        let long = "Something has stopped. Not slowed, not stalled temporarily. ".repeat(80);
        let text = format!(
            "## Introduction\n\n{long}\n\n### The question\n\n{long}\n\n- a point\n- another"
        );
        let out = render(&project(&[&text, "Short one.", ""])).unwrap();
        assert!(out.starts_with(b"%PDF"));
        assert!(out.len() > 5000);
    }

    /// Not part of the suite: writes a sample so the setting can be looked at.
    ///
    /// ```text
    /// AIGRAPH_TYPESET_OUT=/tmp/book.pdf cargo test --no-default-features -- --ignored sample_book
    /// ```
    #[test]
    #[ignore = "writes a file"]
    fn sample_book() {
        let out = std::env::var("AIGRAPH_TYPESET_OUT").unwrap_or("/tmp/book.pdf".into());
        let para = "Not slowed, not stalled temporarily, not entered a difficult phase of an otherwise \
                    healthy cycle. Stopped. Ask what has been built in your lifetime that a person could \
                    point at and say: this is new, this belongs to us, this was not here before and now it is.";
        let body = format!("{para}\n\n{para} {para}\n\n### The question\n\n{para}\n\n{para}\n\n");
        let text = format!("## Introduction\n\n{}", body.repeat(4));
        let p = project(&[&text, &body.repeat(3), &body]);
        std::fs::write(&out, render(&p).unwrap()).unwrap();
    }

    #[test]
    fn nothing_written_is_refused() {
        assert!(render(&project(&["", "  "])).is_err());
    }

    #[test]
    fn a_chapter_heading_the_model_wrote_names_the_chapter() {
        let (name, blocks) = chapter_parts("Outline title", "## Its own name\n\nBody.");
        assert_eq!(name, "Its own name");
        assert_eq!(blocks, vec![Block::Paragraph("Body.".into())]);
        assert_eq!(chapter_parts("Outline title", "Body.").0, "Outline title");
    }

    #[test]
    fn lines_fit_their_measure_and_the_first_can_be_shorter() {
        let m = Metrics::new(REGULAR).unwrap();
        let text = "the same short word ".repeat(60);
        let lines = break_lines(&m, &text, BODY_PT, MEASURE - INDENT, MEASURE);
        assert!(lines.len() > 2);
        for (i, l) in lines.iter().enumerate() {
            let w = m.width(&l.join(" "), BODY_PT);
            assert!(w <= if i == 0 { MEASURE - INDENT } else { MEASURE } + 0.01);
        }
    }

    #[test]
    fn polish_is_set_in_every_face() {
        for face in [REGULAR, BOLD, ITALIC] {
            let m = Metrics::new(face).unwrap();
            for c in "ąćęłńóśźż".chars() {
                assert!(m.width(&c.to_string(), BODY_PT) > 0.0, "no glyph for {c}");
            }
        }
    }
}
