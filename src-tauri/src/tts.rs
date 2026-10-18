//! Reading a reply out in a downloaded voice.
//!
//! The machine's own speech is the default and stays the fallback: it needs no
//! download and it honours whatever voice and rate someone has already tuned,
//! which for anyone who relies on speech is usually the right answer. This is
//! the other option — a Piper VITS voice, run through the sherpa-onnx runtime
//! the dictation model already brings in, so it costs a voice file and no new
//! toolchain.
//!
//! Synthesis is offline and whole-utterance: the text goes in, samples come
//! out, and they are played through the same audio stack `cpal` already gives
//! us for capture. Nothing streams, because a reply short enough to be spoken
//! is short enough to synthesise in one go.

use std::path::{Path, PathBuf};
#[cfg(not(target_os = "android"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(not(target_os = "android"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::stt::model::{DownloadProgress, ModelError};

/// The voices on offer: a few Piper VITS English voices, each a handful of
/// megabytes, run offline through the sherpa-onnx runtime the dictation model
/// already brings in. All but one are American; `alba` is British. MIT, like
/// Piper itself.
struct VoiceDef {
    id: &'static str,
    name: &'static str,
    /// The release asset's name, which is also the directory it unpacks to.
    dir: &'static str,
    /// The `.onnx` inside that directory.
    model: &'static str,
    approx_bytes: u64,
}

const VOICES: &[VoiceDef] = &[
    VoiceDef {
        id: "libritts_r",
        name: "LibriTTS — clear, neutral",
        dir: "vits-piper-en_US-libritts_r-medium",
        model: "en_US-libritts_r-medium.onnx",
        approx_bytes: 78_000_000,
    },
    VoiceDef {
        id: "amy",
        name: "Amy — warm, small",
        dir: "vits-piper-en_US-amy-low",
        model: "en_US-amy-low.onnx",
        approx_bytes: 20_000_000,
    },
    VoiceDef {
        id: "lessac",
        name: "Lessac — even",
        dir: "vits-piper-en_US-lessac-medium",
        model: "en_US-lessac-medium.onnx",
        approx_bytes: 63_000_000,
    },
    VoiceDef {
        id: "ryan",
        name: "Ryan — lower",
        dir: "vits-piper-en_US-ryan-medium",
        model: "en_US-ryan-medium.onnx",
        approx_bytes: 63_000_000,
    },
    VoiceDef {
        id: "alba",
        name: "Alba — Scottish",
        dir: "vits-piper-en_GB-alba-medium",
        model: "en_GB-alba-medium.onnx",
        approx_bytes: 63_000_000,
    },
];

const URL_BASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models";

/// The voice a stored id names, falling back to the first for an id from an
/// older settings file or a hand-edited one.
fn voice_def(id: &str) -> &'static VoiceDef {
    VOICES.iter().find(|v| v.id == id).unwrap_or(&VOICES[0])
}

pub struct Voices {
    root: PathBuf,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct VoiceStatus {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub download_mb: u32,
}

impl Voices {
    pub fn new(app_data_dir: &Path) -> Self {
        Self { root: app_data_dir.join("models") }
    }

    fn dir(&self, v: &VoiceDef) -> PathBuf {
        self.root.join(v.dir)
    }

    fn model(&self, v: &VoiceDef) -> PathBuf {
        self.dir(v).join(v.model)
    }

    fn is_installed(&self, v: &VoiceDef) -> bool {
        self.model(v).is_file() && self.dir(v).join("tokens.txt").is_file()
    }

    fn status(&self, v: &VoiceDef) -> VoiceStatus {
        VoiceStatus {
            id: v.id.into(),
            name: v.name.into(),
            installed: self.is_installed(v),
            download_mb: (v.approx_bytes / 1_000_000) as u32,
        }
    }

    /// The one the person chose, for reading replies aloud and for the simple
    /// status the older callers ask for.
    pub fn status_of(&self, id: &str) -> VoiceStatus {
        self.status(voice_def(id))
    }

    /// Every voice on offer, each saying whether it is already on disk.
    pub fn list(&self) -> Vec<VoiceStatus> {
        VOICES.iter().map(|v| self.status(v)).collect()
    }

    pub fn install(
        &self,
        id: &str,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<(), ModelError> {
        let v = voice_def(id);
        if self.is_installed(v) {
            return Ok(());
        }
        let url = format!("{URL_BASE}/{}.tar.bz2", v.dir);
        crate::stt::model::fetch_archive(&url, &self.root, v.dir, v.approx_bytes, on_progress)?;
        if !self.is_installed(v) {
            return Err(ModelError::Incomplete(v.dir.into()));
        }
        Ok(())
    }

    /// Speak, blocking until the last sample has been played.
    ///
    /// The voice is loaded once and kept. It used to be built per sentence,
    /// which was fine for reading a reply out now and then — but a call reads
    /// every reply a sentence at a time, and the load came before every one
    /// of them, as a gap in the middle of the answer.
    ///
    /// Not on the phone: no sherpa-onnx there. The phone's own voice, which the
    /// frontend already falls back to, is the only one.
    #[cfg(target_os = "android")]
    pub fn speak(&self, _text: &str, _speed: f32, _id: &str) -> Result<(), String> {
        Err("the downloaded voice is not available on the phone".into())
    }

    #[cfg(target_os = "android")]
    pub fn warm(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    pub fn speak(&self, text: &str, speed: f32, id: &str) -> Result<(), String> {
        let asked = STOP.load(Ordering::SeqCst);
        let (samples, rate) = self.synth(text, speed, id)?;
        if STOP.load(Ordering::SeqCst) != asked {
            return Ok(());
        }
        play(&samples, rate, asked)
    }

    /// Mono samples and their rate for `text` in voice `id`, without playing
    /// them. The lock is held only while synthesising, so playback does not
    /// keep the next sentence from being prepared.
    #[cfg(not(target_os = "android"))]
    pub fn synth(&self, text: &str, speed: f32, id: &str) -> Result<(Vec<f32>, u32), String> {
        let v = voice_def(id);
        let mut slot = LOADED.lock().map_err(|e| e.to_string())?;
        self.load_into(&mut slot, v)?;
        let tts = slot.1.as_mut().ok_or("the voice did not load")?;
        let t = std::time::Instant::now();
        let audio = tts.create(text, 0, speed.clamp(0.5, 2.0)).map_err(|e| e.to_string())?;
        tracing::info!(
            synth_ms = t.elapsed().as_millis() as u64,
            chars = text.chars().count(),
            audio_ms = audio.samples.len() as u64 * 1000 / audio.sample_rate.max(1) as u64,
            "voice: synthesised a sentence"
        );
        Ok((audio.samples, audio.sample_rate))
    }

    /// Load the voice now, so the first sentence of a call does not wait on it.
    #[cfg(not(target_os = "android"))]
    pub fn warm(&self, id: &str) -> Result<(), String> {
        let v = voice_def(id);
        let mut slot = LOADED.lock().map_err(|e| e.to_string())?;
        self.load_into(&mut slot, v)
    }

    #[cfg(not(target_os = "android"))]
    fn load_into(
        &self,
        slot: &mut (Option<&'static str>, Option<sherpa_rs::tts::VitsTts>),
        v: &VoiceDef,
    ) -> Result<(), String> {
        use sherpa_rs::tts::{VitsTts, VitsTtsConfig};

        // Already the one asked for: keep it. A different one replaces it, so
        // switching voice in Settings takes effect on the next sentence.
        if slot.0 == Some(v.id) && slot.1.is_some() {
            return Ok(());
        }
        if !self.is_installed(v) {
            return Err("the voice has not been downloaded yet".into());
        }
        let t = std::time::Instant::now();
        *slot = (
            Some(v.id),
            Some(VitsTts::new(VitsTtsConfig {
                model: self.model(v).to_string_lossy().to_string(),
                tokens: self.dir(v).join("tokens.txt").to_string_lossy().to_string(),
                data_dir: self.dir(v).join("espeak-ng-data").to_string_lossy().to_string(),
                length_scale: 1.0,
                noise_scale: 0.667,
                noise_scale_w: 0.8,
                ..Default::default()
            })),
        );
        tracing::info!(load_ms = t.elapsed().as_millis() as u64, voice = v.id, "voice: loaded");
        Ok(())
    }
}

/// The downloaded voice, once loaded, and which one it is. Only one is kept:
/// switching voices replaces it rather than holding several in memory.
#[cfg(not(target_os = "android"))]
static LOADED: Mutex<(Option<&'static str>, Option<sherpa_rs::tts::VitsTts>)> =
    Mutex::new((None, None));

/// Bumped by [`stop`]; a sentence playing when it changes goes quiet.
static STOP: AtomicU64 = AtomicU64::new(0);

/// Cut off whatever the downloaded voice is saying, and anything it was about
/// to say, so "Stop reading" is silence now rather than at the end of the reply.
pub fn stop() {
    STOP.fetch_add(1, Ordering::SeqCst);
}

/// Play mono f32 samples at the rate they were produced.
///
/// Resampled by repetition to whatever the device actually offers. Crude, and
/// audible only as a very slight roughness — the alternative is a resampling
/// dependency for one feature that speaks at 22 kHz into a 48 kHz device.
#[cfg(not(target_os = "android"))]
fn play(samples: &[f32], sample_rate: u32, asked: u64) -> Result<(), String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no audio output device")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let out_rate = config.sample_rate() as f64;
    let channels = config.channels() as usize;
    let step = sample_rate as f64 / out_rate;

    let source: Arc<Vec<f32>> = Arc::new(samples.to_vec());
    let cursor = Arc::new(Mutex::new(0.0f64));
    let done = Arc::new(Mutex::new(false));

    let (src, cur, fin) = (source.clone(), cursor.clone(), done.clone());
    let stream = device
        .build_output_stream(
            config.config(),
            move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let mut pos = cur.lock().unwrap();
                for frame in out.chunks_mut(channels) {
                    let i = *pos as usize;
                    let v = if i < src.len() {
                        *pos += step;
                        src[i]
                    } else {
                        *fin.lock().unwrap() = true;
                        0.0
                    };
                    for s in frame.iter_mut() {
                        *s = v;
                    }
                }
            },
            move |e| tracing::warn!(error = %e, "speech playback"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;

    // Wall-clock bounded rather than waiting only on the flag: a device that
    // stops calling back would otherwise hang the task forever.
    let expected = samples.len() as f64 / sample_rate as f64;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(expected + 2.0);
    while !*done.lock().unwrap()
        && std::time::Instant::now() < deadline
        && STOP.load(Ordering::SeqCst) == asked
    {
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    Ok(())
}
