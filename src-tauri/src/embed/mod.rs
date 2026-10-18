//! Local sentence embeddings.
//!
//! Used to shortlist which existing ideas a new idea might duplicate or refine,
//! so reconciliation never compares all pairs.
//!
//! **Deliberately independent of the chat provider.** Embeddings could be had
//! from whatever server is running — LM Studio and Ollama both expose an
//! embeddings endpoint — but then every model switch would invalidate every
//! stored vector, because vectors from different models aren't comparable. The
//! app has a model picker and expects people to use it, so tying the graph's
//! structure to that choice would mean rebuilding the graph each time. A small
//! fixed local model keeps vectors stable for the life of the database.

use std::path::Path;

pub mod nli;

#[cfg(not(target_os = "android"))]
use fastembed::{EmbeddingModel, TextEmbedding, TextInitOptions};

/// Recorded alongside every vector. If this ever changes, stored vectors are no
/// longer comparable with new ones and everything must be re-embedded — hence
/// pinning it here rather than leaving it implicit.
pub const MODEL_ID: &str = "multilingual-e5-small";
pub const DIMS: usize = 384;

/// Local models run on the CPU by default, on half the cores, so a reconcile
/// never starves the chat or the speech models.
pub fn cpu_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get() / 2).unwrap_or(2).max(1)
}

#[derive(Debug, thiserror::Error)]
pub enum EmbedError {
    #[error("embedding model: {0}")]
    Model(String),
}

/// No embedder on a phone: the ONNX runtime has no Android build. Ideas read
/// on the phone are reconciled when it next syncs with the desktop, which does
/// have one — so the vectors stay from the one fixed model, as above.
/// Uninhabited, so the methods below are provably never reached.
#[cfg(target_os = "android")]
pub enum Embedder {}

#[cfg(target_os = "android")]
impl Embedder {
    pub fn load(_cache_dir: &Path) -> Result<Self, EmbedError> {
        Err(EmbedError::Model("not available on the phone; merged on the desktop at sync".into()))
    }

    pub fn embed(&mut self, _texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        match *self {}
    }

    pub fn embed_one(&mut self, _text: &str) -> Result<Vec<f32>, EmbedError> {
        match *self {}
    }
}

#[cfg(not(target_os = "android"))]
pub struct Embedder {
    model: TextEmbedding,
}

#[cfg(not(target_os = "android"))]
impl Embedder {
    /// Load the model, downloading it (~470MB) on first use.
    pub fn load(cache_dir: &Path) -> Result<Self, EmbedError> {
        let model = TextEmbedding::try_new(
            TextInitOptions::new(EmbeddingModel::MultilingualE5Small)
                .with_cache_dir(cache_dir.to_path_buf())
                .with_execution_providers(vec![ort::ep::CPU::default().build()])
                .with_intra_threads(cpu_threads())
                .with_show_download_progress(false),
        )
        .map_err(|e| EmbedError::Model(e.to_string()))?;
        Ok(Self { model })
    }

    pub fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        // e5 models are trained with an asymmetric "query: " / "passage: "
        // prefix. Without it the vectors land in the wrong place and recall
        // silently degrades, so every input gets the query prefix here.
        let prefixed: Vec<String> = texts.iter().map(|t| format!("query: {t}")).collect();
        self.model.embed(prefixed, None).map_err(|e| EmbedError::Model(e.to_string()))
    }

    pub fn embed_one(&mut self, text: &str) -> Result<Vec<f32>, EmbedError> {
        Ok(self.embed(&[text.to_string()])?.remove(0))
    }
}

/// The closest vectors in `pool` to `query`: at least `min`, best first, at
/// most `k`. Stable, so ties keep the pool's order. Chat recall ranks with
/// this.
pub fn nearest(query: &[f32], pool: &[(i64, Vec<f32>)], min: f32, k: usize) -> Vec<(i64, f32)> {
    let mut scored: Vec<(i64, f32)> = pool
        .iter()
        .map(|(id, v)| (*id, cosine(query, v)))
        .filter(|(_, score)| *score >= min)
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.truncate(k);
    scored
}

/// Cosine similarity.
///
/// fastembed returns normalized vectors, so this is a dot product — but the
/// normalization is not re-checked here, and a caller storing vectors from
/// elsewhere would silently get wrong numbers. Hence the explicit division.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom == 0.0 {
        return 0.0;
    }
    (dot / denom).clamp(-1.0, 1.0)
}

/// Pack a vector for SQLite. Little-endian f32, which `unpack` reverses.
pub fn pack(vec: &[f32]) -> Vec<u8> {
    vec.iter().flat_map(|f| f.to_le_bytes()).collect()
}

pub fn unpack(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_vectors_are_one() {
        let v = vec![0.3, -0.4, 0.5];
        assert!((cosine(&v, &v) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn opposite_vectors_are_minus_one() {
        assert!((cosine(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn orthogonal_vectors_are_zero() {
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    }

    #[test]
    fn magnitude_does_not_affect_similarity() {
        // The whole point of cosine: direction matters, length does not.
        assert!((cosine(&[1.0, 2.0], &[10.0, 20.0]) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn mismatched_or_empty_vectors_are_not_similar() {
        assert_eq!(cosine(&[1.0, 2.0], &[1.0]), 0.0);
        assert_eq!(cosine(&[], &[]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0, "zero vector, no division by zero");
    }

    #[test]
    fn packing_round_trips() {
        let v = vec![0.1, -0.25, 1e-7, 12345.6];
        assert_eq!(unpack(&pack(&v)), v);
    }
}

#[cfg(test)]
mod nearest_tests {
    use super::nearest;

    #[test]
    fn nearest_keeps_the_closest_above_the_floor_best_first() {
        let pool = vec![
            (1, vec![1.0, 0.0]),
            (2, vec![0.0, 1.0]),
            (3, vec![0.9, 0.1]),
            (4, vec![0.7, 0.7]),
        ];
        let got = nearest(&[1.0, 0.0], &pool, 0.5, 2);
        let ids: Vec<i64> = got.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![1, 3], "best first, capped at k");
        assert!(
            nearest(&[1.0, 0.0], &pool, 0.5, 10).iter().all(|(id, _)| *id != 2),
            "below the floor is dropped"
        );
    }
}
