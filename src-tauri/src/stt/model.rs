//! Fetching and locating the speech models.
//!
//! Parakeet is ~487MB and Silero VAD under 1MB. Neither ships with the app —
//! bundling half a gigabyte into an installer for a feature not everyone uses
//! would be rude, and the licence terms differ from ours. They are downloaded on
//! first use, with progress, into the app data directory.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::downloads::{self, Want};

const PARAKEET_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2";
const PARAKEET_DIR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
const VAD_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx";

/// Roughly how big the download is, for the progress display. The server's
/// `Content-Length` is preferred when present; this is only a fallback so the
/// bar isn't blank.
const PARAKEET_APPROX_BYTES: u64 = 487_200_000;

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("network: {0}")]
    Network(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("the downloaded archive is missing {0}")]
    Incomplete(String),
    /// The person cancelled it. Not a failure to report, only to stop on.
    #[error("{}", downloads::CANCELLED)]
    Cancelled,
    /// The same file is already being fetched.
    #[error("{0}")]
    Busy(String),
}

pub type Result<T> = std::result::Result<T, ModelError>;

/// Where the model files live once installed.
#[derive(Debug, Clone)]
pub struct ModelPaths {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub tokens: PathBuf,
    pub vad: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgress {
    pub what: String,
    pub received: u64,
    pub total: u64,
}

pub struct Models {
    root: PathBuf,
}

impl Models {
    pub fn new(app_data_dir: &Path) -> Self {
        Self { root: app_data_dir.join("models") }
    }

    pub fn paths(&self) -> ModelPaths {
        let d = self.root.join(PARAKEET_DIR);
        ModelPaths {
            encoder: d.join("encoder.int8.onnx"),
            decoder: d.join("decoder.int8.onnx"),
            joiner: d.join("joiner.int8.onnx"),
            tokens: d.join("tokens.txt"),
            vad: self.root.join("silero_vad.onnx"),
        }
    }

    /// Are all the pieces present? Checked file by file, because a download
    /// interrupted halfway leaves a directory that exists but cannot be loaded.
    pub fn is_installed(&self) -> bool {
        let p = self.paths();
        [&p.encoder, &p.decoder, &p.joiner, &p.tokens, &p.vad].iter().all(|f| f.exists())
    }

    /// Download whatever is missing.
    pub fn ensure(
        &self,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<ModelPaths> {
        std::fs::create_dir_all(&self.root)?;
        let paths = self.paths();

        if !paths.vad.exists() {
            download(VAD_URL, &paths.vad, "voice detector", 0, on_progress)?;
        }

        if !paths.encoder.exists() || !paths.tokens.exists() {
            let archive = self.root.join("parakeet.tar.bz2");
            download(PARAKEET_URL, &archive, "speech model", PARAKEET_APPROX_BYTES, on_progress)?;
            extract(&archive, &self.root)?;
            // The archive is dead weight once unpacked; ~487MB is worth reclaiming.
            std::fs::remove_file(&archive).ok();
        }

        for (file, name) in [
            (&paths.encoder, "encoder"),
            (&paths.decoder, "decoder"),
            (&paths.joiner, "joiner"),
            (&paths.tokens, "tokens"),
        ] {
            if !file.exists() {
                return Err(ModelError::Incomplete(name.to_string()));
            }
        }
        Ok(paths)
    }
}

/// Fetch one file with progress. Public so the embedded model can reuse it
/// rather than growing a second, subtly different downloader.
pub fn download_to(
    url: &str,
    dest: &Path,
    what: &str,
    approx_total: u64,
    on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<()> {
    download(url, dest, what, approx_total, on_progress)
}

/// Where a file is kept while it is incomplete: beside its destination, so the
/// rename that finishes it never crosses a disk. Appended to the whole name,
/// not swapped for the extension, so `x.tar.gz` and `x.tar.bz2` cannot share a
/// partial now that partials are resumed rather than overwritten.
fn partial_for(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".partial");
    PathBuf::from(name)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        // Per read, not for the whole transfer. A server that goes quiet
        // mid-file is reconnected to; without this it held the thread, and any
        // pause or cancel waiting on the thread, for ever.
        .timeout_read(Duration::from_secs(20))
        .build()
}

/// Reconnects in a row that brought no new bytes before the download gives up.
const MAX_IDLE_RECONNECTS: u32 = 3;
/// Reconnects, with or without progress, before the download gives up. A server
/// that drops the line at the same place every time would otherwise be tried
/// for ever, since each attempt does get somewhere.
const MAX_RECONNECTS: u32 = 30;

/// The size in a `Content-Range` header: `bytes 100-999/1000` or `bytes */1000`.
fn range_total(header: &str) -> Option<u64> {
    header.rsplit('/').next()?.trim().parse().ok()
}

/// Why a stretch of reading ended.
enum Stretch {
    /// The person asked to pause or cancel.
    Asked,
    /// The server closed the connection.
    Closed,
    /// The connection went quiet or broke.
    Broke,
}

fn download(
    url: &str,
    dest: &Path,
    what: &str,
    approx_total: u64,
    on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<()> {
    let partial = partial_for(dest);
    if let Some(parent) = partial.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let handle = downloads::begin(&dest.to_string_lossy(), what, approx_total, &partial)
        .map_err(ModelError::Busy)?;
    let outcome = fetch(url, dest, &partial, what, approx_total, on_progress, &handle);
    match &outcome {
        Ok(()) => handle.done(),
        Err(ModelError::Cancelled) => {
            downloads::discard(&partial);
            handle.done();
        }
        // The partial stays: asking for the file again carries on from it.
        Err(e) => handle.fail(&e.to_string()),
    }
    outcome
}

/// Fetch into the partial file, then rename it into place. An interrupted
/// download must not leave a truncated file that `is_installed` would happily
/// accept.
///
/// What is already in the partial is kept when the server can confirm it is a
/// piece of the same file (an `ETag` or `Last-Modified` saved beside it, sent
/// back as `If-Range`). A server that does not support ranges, or says the file
/// has changed, answers with the whole thing, and the partial starts over.
fn fetch(
    url: &str,
    dest: &Path,
    partial: &Path,
    what: &str,
    approx_total: u64,
    on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    handle: &downloads::Handle,
) -> Result<()> {
    let agent = agent();
    let tag_file = downloads::validator_path(partial);
    let report = |received: u64, total: u64| {
        on_progress(DownloadProgress { what: what.to_string(), received, total });
        handle.progress(received, total);
    };

    let mut validator = std::fs::read_to_string(&tag_file)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut have = match (&validator, std::fs::metadata(partial)) {
        (Some(_), Ok(meta)) => meta.len(),
        _ => 0,
    };
    let mut buf = vec![0u8; 1 << 16];
    let (mut idle, mut reconnects) = (0u32, 0u32);

    let total = loop {
        // Paused: the connection is already closed, so waiting costs nothing.
        match handle.want() {
            Want::Run => {}
            Want::Pause => {
                if handle.park() == Want::Cancel {
                    return Err(ModelError::Cancelled);
                }
            }
            Want::Cancel => return Err(ModelError::Cancelled),
        }

        let mut request = agent.get(url).set("Accept-Encoding", "identity");
        if have > 0 {
            request = request.set("Range", &format!("bytes={have}-"));
            if let Some(v) = &validator {
                request = request.set("If-Range", v);
            }
        }
        let response = match request.call() {
            Ok(r) => r,
            // Asked for bytes past the end. Either everything is already here,
            // or the partial is not a piece of this file.
            Err(ureq::Error::Status(416, r)) if have > 0 => {
                if r.header("Content-Range").and_then(range_total) == Some(have) {
                    break have;
                }
                downloads::discard(partial);
                (have, validator) = (0, None);
                continue;
            }
            Err(e) => return Err(ModelError::Network(e.to_string())),
        };

        let resumed = have > 0 && response.status() == 206;
        if !resumed {
            have = 0;
        }
        let length = response.header("Content-Length").and_then(|v| v.parse::<u64>().ok());
        let known = if resumed {
            response.header("Content-Range").and_then(range_total).or(length.map(|n| n + have))
        } else {
            length
        };
        let total = known.unwrap_or(approx_total);
        if !resumed {
            validator = response
                .header("ETag")
                .or_else(|| response.header("Last-Modified"))
                .map(str::to_string);
            match &validator {
                Some(v) => std::fs::write(&tag_file, v)?,
                None => {
                    let _ = std::fs::remove_file(&tag_file);
                }
            }
        }
        let mut out = if resumed {
            std::fs::OpenOptions::new().append(true).open(partial)?
        } else {
            std::fs::File::create(partial)?
        };
        // Said at once, so a resumed download shows where it picked up.
        report(have, total);

        let started_at = have;
        let mut reader = response.into_reader();
        let mut last_reported = have;
        let stretch = loop {
            if handle.want() != Want::Run {
                break Stretch::Asked;
            }
            match reader.read(&mut buf) {
                Ok(0) => break Stretch::Closed,
                Ok(n) => {
                    out.write_all(&buf[..n])?;
                    have += n as u64;
                    // About every megabyte rather than every chunk: the UI
                    // cannot use a thousand events a second.
                    if have - last_reported > 1 << 20 {
                        last_reported = have;
                        report(have, total);
                    }
                }
                Err(_) => break Stretch::Broke,
            }
        };
        drop(reader);
        drop(out);

        match stretch {
            // Brought up to date before waiting, so a paused row shows the
            // bytes actually saved rather than the last megabyte mark.
            Stretch::Asked => handle.progress(have, total),
            // Closed at the length it promised, or with no length promised.
            Stretch::Closed if known.is_none() || have >= total => break have,
            Stretch::Closed | Stretch::Broke => {
                idle = if have > started_at { 0 } else { idle + 1 };
                reconnects += 1;
                if idle >= MAX_IDLE_RECONNECTS || reconnects > MAX_RECONNECTS {
                    return Err(ModelError::Network(format!(
                        "the connection kept dropping after {have} bytes"
                    )));
                }
            }
        }
    };

    std::fs::rename(partial, dest)?;
    let _ = std::fs::remove_file(&tag_file);
    report(total, total);
    Ok(())
}

/// Download a `.tar.bz2` and unpack it, leaving no archive behind.
///
/// Shared with the voice download, which is the same shape as the speech
/// model's — same host, same packaging, same progress channel.
pub fn fetch_archive(
    url: &str,
    into: &Path,
    what: &str,
    approx_total: u64,
    on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<()> {
    std::fs::create_dir_all(into)?;
    let archive = into.join(format!("{what}.tar.bz2"));
    download(url, &archive, what, approx_total, on_progress)?;
    let out = extract(&archive, into);
    let _ = std::fs::remove_file(&archive);
    out
}

fn extract(archive: &Path, into: &Path) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let decompressed = bzip2::read::BzDecoder::new(file);
    tar::Archive::new(decompressed).unpack(into)?;
    Ok(())
}
