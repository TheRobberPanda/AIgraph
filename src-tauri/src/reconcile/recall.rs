//! Who a new idea gets compared against.
//!
//! Three channels — embedding similarity, shared content words, and recency —
//! because one cosine misses the pairs that matter. e5 cosines sit high, so a
//! keyword or recent idea is often the real match while a high-cosine stranger
//! is noise.

use std::collections::{HashMap, HashSet};

use crate::embed::cosine;
use crate::store::PoolIdea;

use super::Candidate;

/// e5 cosines sit high: on real data random pairs have median 0.795, 99th pct 0.862.
pub const COS_FLOOR: f32 = 0.80;
pub const COS_TOP: usize = 10;
pub const KEYWORD_TOP: usize = 3;
pub const RECENT_HOURS: i64 = 48;
pub const RECENT_TOP: usize = 4;

/// English and Spanish filler, so a keyword channel is not just function words.
const STOPWORDS: &[&str] = &[
    "that", "this", "with", "have", "from", "they", "their", "there", "what", "when", "will",
    "would", "about", "which", "because", "been", "into", "more", "than", "them", "then", "just",
    "like", "only", "also", "very", "some", "such", "your", "these", "those", "were", "being",
    "gonna", "think", "want", "really", "thing", "things", "para", "pero", "como", "porque",
    "esto", "esta", "este", "todo", "cuando", "donde", "tiene", "hacer", "sobre", "entre", "desde",
    "hasta", "tambien", "muy", "algo", "ellos", "ellas", "nada", "siempre", "nunca", "solo",
    "puede", "quiero", "creo",
];

/// The words worth matching on: long enough to carry meaning, not filler.
fn content_words(s: &str) -> HashSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_lowercase())
        .filter(|w| w.chars().count() >= 4 && !STOPWORDS.contains(&w.as_str()))
        .collect()
}

/// Candidates from three channels, unioned and deduped by id, best first.
///
/// `skip` excludes ideas already decided for this new one; `now` bounds the
/// recency channel.
pub fn recall(
    new_claim: &str,
    new_vec: &[f32],
    pool: &[PoolIdea],
    now: chrono::DateTime<chrono::Utc>,
    skip: &dyn Fn(i64) -> bool,
) -> Vec<Candidate> {
    let live: Vec<&PoolIdea> = pool.iter().filter(|p| !skip(p.id)).collect();
    let mut chosen: HashMap<i64, Candidate> = HashMap::new();

    let candidate = |p: &PoolIdea, sim: f32| Candidate {
        idea_id: p.id,
        claim: p.claim.clone(),
        similarity: sim,
    };

    // Channel 1: nearest embeddings.
    let mut by_cos: Vec<(f32, &PoolIdea)> = live
        .iter()
        .map(|p| (cosine(new_vec, &p.vec), *p))
        .filter(|(c, _)| *c >= COS_FLOOR)
        .collect();
    by_cos.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (cos, p) in by_cos.into_iter().take(COS_TOP) {
        chosen.insert(p.id, candidate(p, cos));
    }

    // Channel 2: shared content words — no cosine floor, that is the point.
    let new_words = content_words(new_claim);
    let mut by_kw: Vec<(usize, f32, &PoolIdea)> = live
        .iter()
        .map(|p| {
            let shared = new_words.intersection(&content_words(&p.claim)).count();
            (shared, cosine(new_vec, &p.vec), *p)
        })
        .filter(|(shared, _, _)| *shared >= 2)
        .collect();
    by_kw.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    for (_, cos, p) in by_kw.into_iter().take(KEYWORD_TOP) {
        chosen.entry(p.id).or_insert_with(|| candidate(p, cos));
    }

    // Channel 3: recently said things, a little looser on similarity.
    let mut by_recent: Vec<(f32, &PoolIdea)> = live
        .iter()
        .filter(|p| {
            chrono::DateTime::parse_from_rfc3339(&p.created_at)
                .map(|t| (now - t.with_timezone(&chrono::Utc)).num_hours().abs() < RECENT_HOURS)
                .unwrap_or(false)
        })
        .map(|p| (cosine(new_vec, &p.vec), *p))
        .filter(|(c, _)| *c >= COS_FLOOR - 0.03)
        .collect();
    by_recent.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (cos, p) in by_recent.into_iter().take(RECENT_TOP) {
        chosen.entry(p.id).or_insert_with(|| candidate(p, cos));
    }

    let mut out: Vec<Candidate> = chosen.into_values().collect();
    out.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    fn idea(id: i64, claim: &str, vec: Vec<f32>, created: chrono::DateTime<Utc>) -> PoolIdea {
        PoolIdea {
            id,
            claim: claim.into(),
            title: format!("t{id}"),
            created_at: created.to_rfc3339(),
            vec,
        }
    }

    fn pool() -> (Vec<PoolIdea>, chrono::DateTime<Utc>, chrono::DateTime<Utc>) {
        let now = Utc::now();
        let old = now - Duration::days(7);
        let pool = vec![
            idea(1, "unrelated wording alpha beta", vec![1.0, 0.0, 0.0], old),
            idea(2, "quantum physics", vec![0.0, 1.0, 0.0], old),
            idea(3, "unrelated wording gamma delta", vec![0.79, 0.613, 0.0], now),
        ];
        (pool, now, old)
    }

    #[test]
    fn each_channel_contributes() {
        let (pool, now, _) = pool();
        let out =
            recall("quantum physics explains reality", &[1.0, 0.0, 0.0], &pool, now, &|_| false);
        let ids: Vec<i64> = out.iter().map(|c| c.idea_id).collect();
        assert!(ids.contains(&1), "cosine channel: {ids:?}");
        assert!(ids.contains(&2), "keyword channel: {ids:?}");
        assert!(ids.contains(&3), "recent channel: {ids:?}");
    }

    #[test]
    fn results_are_sorted_by_similarity() {
        let (pool, now, _) = pool();
        let out =
            recall("quantum physics explains reality", &[1.0, 0.0, 0.0], &pool, now, &|_| false);
        let sims: Vec<f32> = out.iter().map(|c| c.similarity).collect();
        assert!(sims.windows(2).all(|w| w[0] >= w[1]), "not sorted: {sims:?}");
    }

    #[test]
    fn skip_is_honored() {
        let (pool, now, _) = pool();
        let out =
            recall("quantum physics explains reality", &[1.0, 0.0, 0.0], &pool, now, &|id| id == 2);
        assert!(!out.iter().any(|c| c.idea_id == 2), "skipped idea reappeared");
    }

    #[test]
    fn one_idea_qualifying_twice_stays_one_candidate() {
        let now = Utc::now();
        let pool = vec![idea(1, "quantum physics", vec![1.0, 0.0, 0.0], now)];
        let out =
            recall("quantum physics explains reality", &[1.0, 0.0, 0.0], &pool, now, &|_| false);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].idea_id, 1);
    }

    #[test]
    fn content_words_drops_stopwords_and_short_words() {
        let words = content_words("The THIS Think quantum physics");
        assert_eq!(words, HashSet::from(["quantum".to_string(), "physics".to_string()]));
    }
}
