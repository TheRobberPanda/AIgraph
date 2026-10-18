//! A second, independent judge for reconciliation: a small multilingual NLI
//! cross-encoder (mDeBERTa-v3 XNLI, int8, ~340MB) that says, for an ordered
//! pair of sentences, whether the first entails, contradicts, or is neutral to
//! the second. Runs on the CPU. Deterministic and offline, so it does not fail
//! the same way the language model does.

use std::path::Path;

#[cfg(not(target_os = "android"))]
use ndarray::Array2;
#[cfg(not(target_os = "android"))]
use ort::ep::CPU;
#[cfg(not(target_os = "android"))]
use ort::session::Session;
#[cfg(not(target_os = "android"))]
use ort::value::Value;
#[cfg(not(target_os = "android"))]
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

pub const NLI_REPO: &str = "Xenova/mDeBERTa-v3-base-xnli-multilingual-nli-2mil7";
pub const NLI_FILE: &str = "onnx/model_quantized.onnx";

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NliScores {
    pub entail: f32,
    pub neutral: f32,
    pub contra: f32,
}

#[derive(Debug, thiserror::Error)]
pub enum NliError {
    #[error("nli model: {0}")]
    Model(String),
}

/// No NLI judge on a phone: the ONNX runtime has no Android build. The phone
/// keeps ideas unmerged and the desktop decides when the two sync.
/// Uninhabited, so the methods below are provably never reached.
#[cfg(target_os = "android")]
pub enum Nli {}

#[cfg(target_os = "android")]
impl Nli {
    pub fn load(_cache_dir: &Path) -> Result<Self, NliError> {
        Err(NliError::Model("not available on the phone".into()))
    }

    pub fn score(&mut self, _pairs: &[(String, String)]) -> Result<Vec<NliScores>, NliError> {
        match *self {}
    }
}

#[cfg(not(target_os = "android"))]
pub struct Nli {
    session: Session,
    tokenizer: Tokenizer,
    idx_entail: usize,
    idx_neutral: usize,
    idx_contra: usize,
    need_token_type_ids: bool,
}

#[cfg(not(target_os = "android"))]
impl Nli {
    pub fn load(cache_dir: &Path) -> Result<Self, NliError> {
        // Overridable only to compare quantizations while calibrating; the app always uses NLI_FILE.
        let file = std::env::var("AIGRAPH_NLI_FILE").unwrap_or_else(|_| NLI_FILE.to_string());

        let map = |what: &str| {
            let what = what.to_string();
            move |e: hf_hub::api::sync::ApiError| NliError::Model(format!("{what}: {e}"))
        };

        let api = hf_hub::api::sync::ApiBuilder::new()
            .with_cache_dir(cache_dir.to_path_buf())
            .with_progress(false)
            .build()
            .map_err(|e| NliError::Model(format!("huggingface api: {e}")))?;
        let repo = api.model(NLI_REPO.to_string());

        let config_path = repo.get("config.json").map_err(map("config.json"))?;
        let tokenizer_path = repo.get("tokenizer.json").map_err(map("tokenizer.json"))?;
        let tokenizer_config_path =
            repo.get("tokenizer_config.json").map_err(map("tokenizer_config.json"))?;
        let model_path = repo.get(&file).map_err(map(&file))?;

        let config: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&config_path)
                .map_err(|e| NliError::Model(format!("read config.json: {e}")))?,
        )
        .map_err(|e| NliError::Model(format!("parse config.json: {e}")))?;

        // Label order differs between models, never hard-code it.
        let id2label = config
            .get("id2label")
            .and_then(|v| v.as_object())
            .ok_or_else(|| NliError::Model("config.json has no id2label".into()))?;
        let mut idx_entail = None;
        let mut idx_neutral = None;
        let mut idx_contra = None;
        for (key, value) in id2label {
            let index: usize = key
                .parse()
                .map_err(|_| NliError::Model(format!("id2label key is not a number: {key}")))?;
            let label = value.as_str().unwrap_or("").to_lowercase();
            if label.contains("entail") {
                idx_entail = Some(index);
            } else if label.contains("neutral") {
                idx_neutral = Some(index);
            } else if label.contains("contradict") {
                idx_contra = Some(index);
            }
        }
        let idx_entail = idx_entail.ok_or_else(|| NliError::Model("no entailment label".into()))?;
        let idx_neutral = idx_neutral.ok_or_else(|| NliError::Model("no neutral label".into()))?;
        let idx_contra =
            idx_contra.ok_or_else(|| NliError::Model("no contradiction label".into()))?;

        let pad_id = config["pad_token_id"].as_u64().unwrap_or(0) as u32;
        let tokenizer_config: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&tokenizer_config_path)
                .map_err(|e| NliError::Model(format!("read tokenizer_config.json: {e}")))?,
        )
        .map_err(|e| NliError::Model(format!("parse tokenizer_config.json: {e}")))?;
        let pad_token = tokenizer_config["pad_token"].as_str().unwrap_or("[PAD]").to_string();

        let mut tokenizer = Tokenizer::from_file(&tokenizer_path)
            .map_err(|e| NliError::Model(format!("load tokenizer: {e}")))?;
        tokenizer
            .with_padding(Some(PaddingParams {
                strategy: PaddingStrategy::BatchLongest,
                pad_token,
                pad_id,
                ..Default::default()
            }))
            .with_truncation(Some(TruncationParams { max_length: 256, ..Default::default() }))
            .map_err(|e| NliError::Model(format!("tokenizer config: {e}")))?;

        let session = Session::builder()
            .map_err(|e| NliError::Model(e.to_string()))?
            .with_execution_providers([CPU::default().build()])
            .map_err(|e| NliError::Model(e.to_string()))?
            .with_intra_threads(crate::embed::cpu_threads())
            .map_err(|e| NliError::Model(e.to_string()))?
            .commit_from_file(&model_path)
            .map_err(|e| NliError::Model(e.to_string()))?;

        let need_token_type_ids =
            session.inputs().iter().any(|input| input.name() == "token_type_ids");

        Ok(Self { session, tokenizer, idx_entail, idx_neutral, idx_contra, need_token_type_ids })
    }

    /// Softmaxed scores for each (premise, hypothesis) pair, in order.
    pub fn score(&mut self, pairs: &[(String, String)]) -> Result<Vec<NliScores>, NliError> {
        if pairs.is_empty() {
            return Ok(Vec::new());
        }
        let mut scores = Vec::with_capacity(pairs.len());
        for batch in pairs.chunks(16) {
            let encodings = self
                .tokenizer
                .encode_batch(batch.to_vec(), true)
                .map_err(|e| NliError::Model(format!("tokenize: {e}")))?;
            let length = encodings
                .first()
                .ok_or_else(|| NliError::Model("tokenizer returned no encodings".into()))?
                .len();
            let size = batch.len();

            let mut ids = Vec::with_capacity(size * length);
            let mut mask = Vec::with_capacity(size * length);
            let mut type_ids = Vec::with_capacity(size * length);
            for encoding in &encodings {
                ids.extend(encoding.get_ids().iter().map(|x| *x as i64));
                mask.extend(encoding.get_attention_mask().iter().map(|x| *x as i64));
                type_ids.extend(encoding.get_type_ids().iter().map(|x| *x as i64));
            }

            let shape = |v: Vec<i64>, what: &str| {
                Array2::from_shape_vec((size, length), v)
                    .map_err(|e| NliError::Model(format!("{what} shape: {e}")))
            };
            let ids = shape(ids, "input_ids")?;
            let mask = shape(mask, "attention_mask")?;
            let type_ids = shape(type_ids, "token_type_ids")?;

            let mut inputs = ort::inputs![
                "input_ids" => Value::from_array(ids).map_err(|e| NliError::Model(e.to_string()))?,
                "attention_mask" => Value::from_array(mask).map_err(|e| NliError::Model(e.to_string()))?,
            ];
            if self.need_token_type_ids {
                inputs.push((
                    "token_type_ids".into(),
                    Value::from_array(type_ids).map_err(|e| NliError::Model(e.to_string()))?.into(),
                ));
            }

            let outputs = self.session.run(inputs).map_err(|e| NliError::Model(e.to_string()))?;
            let logits = outputs
                .get("logits")
                .ok_or_else(|| NliError::Model("no logits output".into()))?
                .try_extract_array::<f32>()
                .map_err(|e| NliError::Model(format!("extract logits: {e}")))?;

            for row in logits.rows() {
                let row: Vec<f32> = row.iter().copied().collect();
                let probs = softmax(&row);
                scores.push(NliScores {
                    entail: probs[self.idx_entail],
                    neutral: probs[self.idx_neutral],
                    contra: probs[self.idx_contra],
                });
            }
        }
        Ok(scores)
    }
}

#[cfg(not(target_os = "android"))]
fn softmax(row: &[f32]) -> Vec<f32> {
    let max = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let exps: Vec<f32> = row.iter().map(|v| (v - max).exp()).collect();
    let sum: f32 = exps.iter().sum();
    if sum == 0.0 {
        return vec![0.0; row.len()];
    }
    exps.iter().map(|e| e / sum).collect()
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn softmax_sums_to_one_and_preserves_order() {
        let probs = softmax(&[2.0, 1.0, 0.0]);
        assert!((probs.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(probs[0] > probs[1] && probs[1] > probs[2]);
    }

    #[test]
    #[ignore = "downloads a model"]
    fn contradiction_and_entailment_are_recognized() {
        let dir = std::env::temp_dir().join("aigraph-nli-test");
        let mut nli = Nli::load(&dir).expect("load nli");
        let pairs = vec![
            (
                "Remote work makes teams more productive.".to_string(),
                "Remote work makes teams less productive.".to_string(),
            ),
            (
                "The main thing slowing this system down is latency.".to_string(),
                "Latency is the real bottleneck in this system.".to_string(),
            ),
        ];
        let scores = nli.score(&pairs).expect("score");
        assert!(scores[0].contra > 0.5, "expected contradiction: {:?}", scores[0]);
        assert!(scores[1].entail > scores[1].neutral, "expected entailment: {:?}", scores[1]);
    }
}
