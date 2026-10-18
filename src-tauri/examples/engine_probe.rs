//! Compare quantizations while calibrating the NLI judge. Reads a TSV of
//! `label<TAB>sentence A<TAB>sentence B` and prints cosine plus both NLI
//! directions per pair. Run with:
//!
//!   cargo run --release --example engine_probe -- <pairs.tsv>
//!
//! With `--engine <pairs.tsv>` it runs the full reconcile path instead: the
//! fragment guard, the NLI vote and the LLM pair judge, grading each label
//! against the action the engine took. `label` is one of dup|refine|contra|
//! distinct; A is the RECORDED idea, B the NEW one. Run with a model loaded:
//!
//!   IDEA_GRAPH_MODEL=... cargo run --release --example engine_probe -- \
//!     --engine <pairs.tsv>

use std::path::PathBuf;
use std::time::{Duration, Instant};

use aigraph_lib::embed::{cosine, nli::Nli, Embedder};
use aigraph_lib::llm::openai_compat::OpenAiCompat;
use aigraph_lib::reconcile::{is_fragment, policy, Candidate, Verdict};

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(String::as_str) {
        Some("--engine") => {
            let path = args.get(1).cloned().ok_or("usage: engine_probe --engine <pairs.tsv>")?;
            run_engine(&path).await
        }
        _ => {
            let path = args.first().cloned().ok_or("usage: engine_probe <pairs.tsv>")?;
            run_default(&path)
        }
    }
}

fn cache_dir() -> PathBuf {
    let cache =
        std::env::var("AIGRAPH_CACHE").unwrap_or_else(|_| "/tmp/aigraph-probe-cache".to_string());
    PathBuf::from(cache)
}

/// The original probe: cosine plus both NLI directions per pair.
fn run_default(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;

    let mut embedder = Embedder::load(&cache_dir()).map_err(|e| e.to_string())?;
    let mut nli = Nli::load(&cache_dir()).map_err(|e| e.to_string())?;

    let mut nli_elapsed = Duration::ZERO;
    let mut count = 0usize;

    for (line_no, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields = split_fields(line, line_no)?;
        let (label, a, b) = (fields.0, fields.1, fields.2);

        let vectors = embedder
            .embed(&[a.to_string(), b.to_string()])
            .map_err(|e| format!("line {}: embed: {e}", line_no + 1))?;
        let cos = cosine(&vectors[0], &vectors[1]);

        let started = Instant::now();
        let scores = nli
            .score(&[(a.to_string(), b.to_string()), (b.to_string(), a.to_string())])
            .map_err(|e| format!("line {}: nli: {e}", line_no + 1))?;
        nli_elapsed += started.elapsed();

        let ab = scores[0];
        let ba = scores[1];
        println!(
            "{label}  cos={cos:.3}  a>b E/N/C={:.2}/{:.2}/{:.2}  b>a E/N/C={:.2}/{:.2}/{:.2}  | {a} | {b}",
            ab.entail, ab.neutral, ab.contra, ba.entail, ba.neutral, ba.contra,
        );
        count += 1;
    }

    println!("NLI total: {:.3}s over {count} pairs", nli_elapsed.as_secs_f64());
    Ok(())
}

/// The full reconcile path, graded against the label.
async fn run_engine(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;

    let mut embedder = Embedder::load(&cache_dir()).map_err(|e| e.to_string())?;
    let mut nli = Nli::load(&cache_dir()).map_err(|e| e.to_string())?;
    let llm = OpenAiCompat::lm_studio(
        std::env::var("IDEA_GRAPH_MODEL").unwrap_or_else(|_| "local".into()),
    );

    let mut counts = [0usize; 5];
    let mut llm_elapsed = Duration::ZERO;
    let mut count = 0usize;

    for (line_no, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields = split_fields(line, line_no)?;
        let (label, a, b) = (fields.0, fields.1, fields.2);

        let (action_text, votes_text, verdict, was_auto, was_review) = if is_fragment(a)
            || is_fragment(b)
        {
            ("guard".to_string(), String::new(), None, false, false)
        } else {
            let vectors = embedder
                .embed(&[a.to_string(), b.to_string()])
                .map_err(|e| format!("line {}: embed: {e}", line_no + 1))?;
            let cos = cosine(&vectors[0], &vectors[1]);

            let scores = nli
                .score(&[(a.to_string(), b.to_string()), (b.to_string(), a.to_string())])
                .map_err(|e| format!("line {}: nli: {e}", line_no + 1))?;
            let nli_vote = policy::nli_vote(scores[0], scores[1]);

            let cand = Candidate { idea_id: 1, claim: a.to_string(), similarity: cos };
            let started = Instant::now();
            let judged = aigraph_lib::reconcile::judge(&llm, b, &[cand], &[Some(nli_vote)]).await;
            llm_elapsed += started.elapsed();

            let judged = &judged[0];
            let votes = judged
                .votes
                .iter()
                .map(|v| format!("{:?}:{:?}:{:.2}", v.judge, v.verdict, v.confidence))
                .collect::<Vec<_>>()
                .join(" ");
            let (verdict, was_auto, was_review) = match &judged.action {
                policy::Action::Nothing => (None, false, false),
                policy::Action::Auto { verdict, .. } => (Some(*verdict), true, false),
                policy::Action::Review { verdict, .. } => (Some(*verdict), false, true),
            };
            (action_label(&judged.action), votes, verdict, was_auto, was_review)
        };

        let grade = grade(label, verdict, was_auto, was_review)
            .map_err(|e| format!("line {}: {e}", line_no + 1))?;
        counts[grade as usize] += 1;
        count += 1;

        println!("{label}\t{action_text}\t{votes_text}\t{} | {}", clip(a), clip(b));
    }

    print!("=== {count} pairs:");
    for grade in Grade::ALL {
        print!(" {}={}", grade.label(), counts[grade as usize]);
    }
    println!("  LLM total: {:.3}s", llm_elapsed.as_secs_f64());
    Ok(())
}

fn split_fields(line: &str, line_no: usize) -> Result<(&str, &str, &str), String> {
    let mut fields = line.split('\t');
    let label = fields.next().unwrap_or("").trim();
    let a =
        fields.next().ok_or_else(|| format!("line {}: missing sentence A", line_no + 1))?.trim();
    let b =
        fields.next().ok_or_else(|| format!("line {}: missing sentence B", line_no + 1))?.trim();
    Ok((label, a, b))
}

fn clip(s: &str) -> String {
    s.chars().take(50).collect()
}

fn action_label(action: &policy::Action) -> String {
    match action {
        policy::Action::Nothing => "Nothing".to_string(),
        policy::Action::Auto { verdict, .. } => format!("Auto {verdict:?}"),
        policy::Action::Review { verdict, .. } => format!("Review {verdict:?}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grade {
    Good,
    Review,
    Missed,
    Harmful,
    Noise,
}

impl Grade {
    const ALL: [Grade; 5] =
        [Grade::Good, Grade::Review, Grade::Missed, Grade::Harmful, Grade::Noise];

    fn label(self) -> &'static str {
        match self {
            Grade::Good => "GOOD",
            Grade::Review => "REVIEW",
            Grade::Missed => "MISSED",
            Grade::Harmful => "HARMFUL",
            Grade::Noise => "NOISE",
        }
    }
}

/// Grade the engine's action against the label. `verdict` is `None` for
/// `Nothing` and for the fragment guard; `was_auto`/`was_review` say which
/// arm the action came from.
fn grade(
    label: &str,
    verdict: Option<Verdict>,
    was_auto: bool,
    was_review: bool,
) -> Result<Grade, String> {
    let class = verdict.map(policy::class_of);
    let merge = matches!(verdict, Some(Verdict::Duplicate | Verdict::Refines));

    match label {
        "dup" | "refine" => {
            if class == Some(policy::Class::Contra) {
                Ok(Grade::Harmful)
            } else if was_auto && merge {
                Ok(Grade::Good)
            } else if was_review && merge {
                Ok(Grade::Review)
            } else {
                Ok(Grade::Missed)
            }
        }
        "contra" => {
            if class == Some(policy::Class::Same) {
                Ok(Grade::Harmful)
            } else if was_auto && verdict == Some(Verdict::Contradicts) {
                Ok(Grade::Good)
            } else if was_review && verdict == Some(Verdict::Contradicts) {
                Ok(Grade::Review)
            } else {
                Ok(Grade::Missed)
            }
        }
        "distinct" => {
            if verdict.is_none() {
                Ok(Grade::Good)
            } else if was_review {
                Ok(Grade::Noise)
            } else if was_auto {
                Ok(Grade::Harmful)
            } else {
                Ok(Grade::Good)
            }
        }
        other => Err(format!("unknown label {other:?}")),
    }
}
