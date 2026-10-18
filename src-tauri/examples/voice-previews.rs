//! Render the sample line Settings plays for each voice, so a voice can be
//! heard before it is downloaded. Needs every voice on disk in the app's own
//! data folder (Settings › Voice & dictation downloads them). Run with:
//!
//!   cargo run --example voice-previews -- ~/.local/share/app.aigraph ../public/voices

use std::path::PathBuf;

use aigraph_lib::tts::Voices;

/// What each sample says. Kept in step with `voicePreviewLine` in Settings.
fn line(name: &str) -> String {
    let who = name.split(" — ").next().unwrap_or(name);
    format!("Hello, I'm {who}. This is how I'll read your replies.")
}

/// 16-bit PCM mono WAV: every webview plays it, no codec needed.
fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let data = PathBuf::from(args.next().ok_or("usage: voice-previews <app data dir> <out dir>")?);
    let out = PathBuf::from(args.next().ok_or("usage: voice-previews <app data dir> <out dir>")?);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let voices = Voices::new(&data);
    for v in voices.list() {
        if !v.installed {
            return Err(format!("{} is not downloaded", v.id));
        }
        let (samples, rate) = voices.synth(&line(&v.name), 1.0, &v.id)?;
        let path = out.join(format!("{}.wav", v.id));
        std::fs::write(&path, wav(&samples, rate)).map_err(|e| e.to_string())?;
        println!("{}", path.display());
    }
    Ok(())
}
