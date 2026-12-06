//! The model the app runs itself.
//!
//! # Why a subprocess rather than linked-in bindings
//!
//! The obvious approach is a Rust binding to llama.cpp, compiled into the
//! binary. This runs `llama-server` as a child process and talks to it over
//! its OpenAI-compatible HTTP API instead, for four reasons that all point the
//! same way:
//!
//! 1. **The quantisation moves faster than the bindings.** Bonsai's `Q1_0`
//!    needs a llama.cpp newer than the one any published Rust binding vendors.
//!    A downloaded binary can be updated on its own; a vendored submodule
//!    cannot without waiting for the crate.
//! 2. **The GPU backend matrix stays out of our build.** CUDA, ROCm, Vulkan and
//!    Metal builds already exist upstream, prebuilt. Linking in would mean
//!    owning all of them, which is the largest cost of embedding a model at
//!    all.
//! 3. **A crash stays a crash of the model, not of the app.** Loading a large
//!    model on a contended card is exactly where this falls over, and in-process
//!    that takes the session down with it.
//! 4. **The provider already exists.** `llama-server` speaks the same API as LM
//!    Studio, so [`crate::llm::openai_compat`] drives it unchanged.
//!
//! What the person sees is unaffected: nothing to install, the app fetches and
//! runs it.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::settings::Runtime;
use crate::stt::model::DownloadProgress;

/// Where the weights come from. Apache 2.0, so they can be built on freely.
pub const REPO: &str = "prism-ml/Bonsai-27B-gguf";
pub const FILE: &str = "Bonsai-27B-Q1_0.gguf";
/// Roughly 3.8 GB. Only used to show a sensible bar before the server
/// reports a real Content-Length.
const APPROX_BYTES: u64 = 3_800_000_000;

/// Loopback only. The server is ours and must not be reachable from off the
/// machine — this is a local-first app and the whole point is that nothing
/// leaves it.
const HOST: &str = "127.0.0.1";
const PORT: u16 = 8127;

fn url_for(repo: &str, file: &str) -> String {
    format!("https://huggingface.co/{repo}/resolve/main/{file}?download=true")
}

/// One model on Hugging Face, as the search returns it.
#[derive(Debug, Clone, Serialize)]
pub struct RemoteModel {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
    pub last_modified: Option<String>,
    /// Parameter count, from the GGUF header.
    pub params: Option<u64>,
    /// Longest context the weights were trained for.
    pub context: Option<u64>,
    pub architecture: Option<String>,
}

/// The search's JSON, before it is flattened into a `RemoteModel`.
#[derive(serde::Deserialize)]
struct HubModel {
    id: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    likes: u64,
    #[serde(default, rename = "lastModified")]
    last_modified: Option<String>,
    #[serde(default)]
    gguf: Option<HubGguf>,
}

#[derive(serde::Deserialize)]
struct HubGguf {
    #[serde(default)]
    total: Option<u64>,
    #[serde(default)]
    context_length: Option<u64>,
    #[serde(default)]
    architecture: Option<String>,
}

/// One GGUF inside a repository.
#[derive(Debug, Clone, Serialize)]
pub struct RemoteFile {
    pub path: String,
    pub size: u64,
}

/// Search Hugging Face for GGUF repositories.
///
/// Live rather than a list baked into the app: a hardcoded catalogue is out of
/// date the week after it ships, and this is a field that moves monthly.
///
/// `sort` is one of the picker's orders; anything else is most downloaded.
/// The `gguf` expansion is what carries the parameter count and context
/// window, so the list can show them without opening each repository.
pub async fn search(query: &str, sort: &str) -> Result<Vec<RemoteModel>, String> {
    let sort = match sort {
        "trending" => "trendingScore",
        "likes" => "likes",
        "updated" => "lastModified",
        _ => "downloads",
    };
    let mut url = format!(
        "https://huggingface.co/api/models?filter=gguf&sort={sort}&direction=-1&limit=60\
         &expand[]=downloads&expand[]=likes&expand[]=lastModified&expand[]=gguf"
    );
    if !query.trim().is_empty() {
        url.push_str(&format!("&search={}", urlencode(query.trim())));
    }
    let found = reqwest::get(&url)
        .await
        .map_err(|e| e.to_string())?
        .json::<Vec<HubModel>>()
        .await
        .map_err(|e| e.to_string())?;
    Ok(found
        .into_iter()
        .map(|m| {
            let g =
                m.gguf.unwrap_or(HubGguf { total: None, context_length: None, architecture: None });
            RemoteModel {
                id: m.id,
                downloads: m.downloads,
                likes: m.likes,
                last_modified: m.last_modified,
                params: g.total,
                context: g.context_length,
                architecture: g.architecture,
            }
        })
        .collect())
}

/// The GGUF files in one repository, largest last.
///
/// Quantisations are what actually differ here, and the size is the number
/// that decides whether a machine can run it — so both are surfaced rather
/// than making someone guess from the filename.
pub async fn files(repo: &str) -> Result<Vec<RemoteFile>, String> {
    #[derive(serde::Deserialize)]
    struct Entry {
        path: String,
        #[serde(default)]
        size: u64,
    }
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main?recursive=true");
    let entries: Vec<Entry> = reqwest::get(&url)
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let mut out: Vec<RemoteFile> = entries
        .into_iter()
        .filter(|e| e.path.to_lowercase().ends_with(".gguf"))
        // The vision tower and the speculative drafter ship alongside the
        // weights and are not themselves runnable, so they are not offered.
        .filter(|e| !e.path.to_lowercase().contains("mmproj"))
        .map(|e| RemoteFile { path: e.path, size: e.size })
        .collect();
    out.sort_by_key(|f| f.size);
    Ok(out)
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct EmbeddedStatus {
    /// The weights are on disk.
    pub model_ready: bool,
    /// A `llama-server` we can run was found.
    pub server_ready: bool,
    /// Where that server came from, for the UI to explain.
    pub server_path: Option<String>,
    /// Which build was installed, if it was installed by us.
    pub server_build: Option<String>,
    /// The flavours with a working install, and the one that would run now.
    pub flavours: Vec<String>,
    pub flavour: Option<String>,
    /// Whether a vendor-neutral GPU build exists for this platform.
    pub vulkan_available: bool,
    /// Whether a prebuilt CUDA `llama-server` exists for this platform.
    pub cuda_available: bool,
    /// Linux with an Nvidia card but no toolkit: the app can install the
    /// toolkit itself and then build, from one button.
    pub cuda_setup_available: bool,
    /// It is running now and answering.
    pub running: bool,
    /// The GGUF the running server was started with, when this app started it.
    pub running_file: Option<String>,
    /// Every GGUF already on disk, so one of several can be chosen.
    pub downloaded: Vec<String>,
    /// Bytes on disk for each of `downloaded`, in the same order.
    pub downloaded_bytes: Vec<u64>,
    /// The longest context each of `downloaded` was trained for, in the same
    /// order; 0 where the file's header does not say.
    pub downloaded_contexts: Vec<u64>,
    pub download_gb: f32,
    pub host: String,
}

pub struct Embedded {
    root: PathBuf,
    child: Option<std::process::Child>,
    /// The tail of the server's own output, kept so a failure can say why.
    log: Option<Arc<Mutex<VecDeque<String>>>>,
    /// Which GGUF `child` is serving.
    file: Option<String>,
    /// Trained context read from each file's header, keyed by name and checked
    /// against the file's size, so the status poll does not reopen every model.
    contexts: std::collections::HashMap<String, (u64, Option<u64>)>,
}

impl Drop for Embedded {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Embedded {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            root: app_data_dir.join("llm"),
            child: None,
            log: None,
            file: None,
            contexts: Default::default(),
        }
    }

    pub fn model_path(&self) -> PathBuf {
        self.root.join(FILE)
    }

    /// Where a chosen file lands. Flattened to the basename: a repo path with
    /// directories in it would otherwise put weights in surprising places.
    pub fn path_for(&self, file: &str) -> PathBuf {
        let name = file.rsplit('/').next().unwrap_or(file);
        self.root.join(name)
    }

    /// Every GGUF already downloaded, so more than one can be kept.
    pub fn downloaded(&self) -> Vec<String> {
        let Ok(dir) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut out: Vec<String> = dir
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.to_lowercase().ends_with(".gguf"))
            .collect();
        out.sort();
        out
    }

    /// Fetch any GGUF, not only the one the app suggests.
    pub fn download_file(
        &self,
        repo: &str,
        file: &str,
        approx: u64,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<(), String> {
        let dest = self.path_for(file);
        if dest.is_file() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        crate::stt::model::download_to(&url_for(repo, file), &dest, file, approx, on_progress)
            .map_err(|e| e.to_string())
    }

    pub fn host(&self) -> String {
        format!("http://{HOST}:{PORT}")
    }

    /// Fetch a `llama-server` build and unpack it beside the weights.
    ///
    /// Two flavours, because "the GPU matrix is too expensive to own" turned
    /// out to have one honest exception: the Vulkan build is a single archive
    /// that works across AMD, Nvidia and Intel. CUDA and ROCm would each be
    /// another matrix; Vulkan is one more file. Anything beyond that is still
    /// someone putting their own `llama-server` on PATH, which is preferred
    /// over ours.
    pub fn install_server(
        &self,
        flavour: &str,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<(), String> {
        // Resolved at install time rather than pinned to a build chosen when
        // this was written. The whole reason this app drives a subprocess
        // instead of linking a binding is that quantisations move faster than
        // releases do — pinning would reintroduce exactly the problem, and it
        // did: the pinned build could not read the model it was fetched for.
        let tag = latest_build().unwrap_or_else(|| PINNED_BUILD.to_string());
        // Linux publishes no prebuilt CUDA archive. Rather than leave the
        // button off, build one here from the same tagged source — the machine
        // already has the toolkit, or the option would not have been offered.
        if flavour == "cuda" && cfg!(target_os = "linux") {
            return self.build_cuda_from_source(&tag, on_progress);
        }
        let asset = server_asset(&tag, flavour).ok_or(
            "no prebuilt llama-server for this platform — build llama.cpp and put llama-server on PATH",
        )?;
        // Built beside the live one and swapped in at the end, rather than
        // unpacked over the top.
        //
        // Two reasons, both learned on Windows. A CPU build laid on top of a
        // Vulkan one leaves both sets of libraries side by side and the binary
        // loads whichever the loader finds first — which is what "the GPU
        // install did nothing" looks like. And clearing the old directory in
        // place is exactly the operation Windows refuses when a DLL from the
        // server that just exited is still held open: the failure was
        // swallowed, so the new archive landed on top of the old one and the
        // install "succeeded" into a mixture of two builds.
        //
        // Staged, a failure anywhere leaves the working install untouched.
        let dir = self.flavour_dir(flavour);
        let staging = dir.with_extension("new");
        wipe(&staging)?;
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let archive = staging.join(&asset);
        crate::stt::model::download_to(
            &format!("https://github.com/ggml-org/llama.cpp/releases/download/{tag}/{asset}"),
            &archive,
            "llama-server",
            SERVER_APPROX_BYTES,
            on_progress,
        )
        .map_err(|e| e.to_string())?;
        let out = unpack(&archive, &staging);
        let _ = std::fs::remove_file(&archive);
        out?;
        // The archives nest everything under a build directory. The binary
        // loads its libraries from beside itself, so the whole directory it
        // came in moves up together — picking out files by extension missed
        // `libllama-common.so.0`, and the server would not start.
        flatten(&staging)?;

        // CUDA on Windows needs its runtime DLLs, which ship as their own
        // archive. Unpacked into the same directory, beside the binary that
        // loads them.
        if flavour == "cuda" {
            if let Some(runtime) = cuda_runtime_asset() {
                let rt = staging.join(&runtime);
                crate::stt::model::download_to(
                    &format!(
                        "https://github.com/ggml-org/llama.cpp/releases/download/{tag}/{runtime}"
                    ),
                    &rt,
                    "the CUDA runtime",
                    SERVER_APPROX_BYTES,
                    on_progress,
                )
                .map_err(|e| e.to_string())?;
                let out = unpack(&rt, &staging);
                let _ = std::fs::remove_file(&rt);
                out?;
                flatten(&staging)?;
            }
        }

        let bin = staging.join(server_name());
        if !bin.is_file() {
            let _ = std::fs::remove_dir_all(&staging);
            return Err("the archive did not contain a llama-server".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::write(staging.join("build.txt"), format!("{tag} · {flavour}"))
            .map_err(|e| e.to_string())?;

        // The swap. Everything above can fail without costing the install that
        // is already working; from here on it is two filesystem operations.
        wipe(&dir)?;
        std::fs::rename(&staging, &dir).map_err(|e| {
            format!("the new engine could not be moved into place: {e} — try again in a moment")
        })?;
        // A fresh install becomes the running choice, as it always did — the
        // picker can move off it afterwards.
        let _ = self.set_preferred_flavour(flavour);
        Ok(())
    }

    /// Build a CUDA `llama-server` from source, on the machine.
    ///
    /// Linux is the one hole in llama.cpp's prebuilt matrix — there is a
    /// Vulkan archive for every vendor, and no CUDA one at all. Where the
    /// toolkit is present this fetches the tagged source, configures it with
    /// `GGML_CUDA=ON`, and compiles it into the engine directory the same way
    /// a downloaded archive would land there. The whole build runs in a
    /// scratch directory, so an interrupted compile never leaves a broken
    /// `llama-server` looking installed.
    fn build_cuda_from_source(
        &self,
        tag: &str,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<(), String> {
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (tag, on_progress);
            Err("building a CUDA llama-server from source is only supported on Linux".into())
        }
        #[cfg(target_os = "linux")]
        {
            use std::process::Command;

            let nvcc = find_nvcc().ok_or("the CUDA install needs the CUDA toolkit (nvcc)")?;
            if which_on_path("cmake").is_none() {
                return Err(
                    "the CUDA install needs cmake and the CUDA toolkit (nvcc) on PATH".into()
                );
            }

            let work = self.root.join("engine-build");
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;

            let archive = work.join("llama-src.tar.gz");
            crate::stt::model::download_to(
                &format!("https://github.com/ggml-org/llama.cpp/archive/refs/tags/{tag}.tar.gz"),
                &archive,
                "llama.cpp source",
                40_000_000,
                on_progress,
            )
            .map_err(|e| e.to_string())?;

            let unpacked = work.join("src");
            std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
            unpack(&archive, &unpacked)?;
            let _ = std::fs::remove_file(&archive);

            // The tarball nests everything under `llama.cpp-<tag>`.
            let source = std::fs::read_dir(&unpacked)
                .map_err(|e| e.to_string())?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .find(|p| p.is_dir())
                .ok_or("the source archive was empty")?;

            // The UI watches this channel for the readout; "compiling" is not
            // a byte count, so it is a word rather than a percentage.
            on_progress(DownloadProgress { what: "compiling".into(), received: 0, total: 0 });

            let build = work.join("build");
            let jobs =
                std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).to_string();
            let configure = Command::new("cmake")
                .arg("-S")
                .arg(&source)
                .arg("-B")
                .arg(&build)
                .arg("-DCMAKE_BUILD_TYPE=Release")
                .arg(format!("-DCMAKE_CUDA_COMPILER={}", nvcc.display()))
                .arg("-DGGML_CUDA=ON")
                // Only this machine's card. The default is every architecture
                // CUDA supports, which multiplies the compile for kernels that
                // will never run here.
                .arg("-DCMAKE_CUDA_ARCHITECTURES=native")
                .arg("-DLLAMA_CURL=OFF")
                .arg("-DLLAMA_BUILD_TESTS=OFF")
                .arg("-DLLAMA_BUILD_EXAMPLES=OFF")
                .arg("-DLLAMA_BUILD_SERVER=ON")
                .output()
                .map_err(|e| format!("could not run cmake: {e}"))?;
            if !configure.status.success() {
                return Err(format!(
                    "cmake could not configure the CUDA build:\n{}",
                    tail_of(&configure.stderr)
                ));
            }

            let compile = Command::new("cmake")
                .arg("--build")
                .arg(&build)
                .arg("--config")
                .arg("Release")
                .arg("-j")
                .arg(&jobs)
                .output()
                .map_err(|e| format!("could not run the compiler: {e}"))?;
            if !compile.status.success() {
                return Err(format!("the CUDA build failed:\n{}", tail_of(&compile.stderr)));
            }

            let dir = self.flavour_dir("cuda");
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            copy_dir_contents(&build.join("bin"), &dir)?;

            let bin = dir.join(server_name());
            if !bin.is_file() {
                return Err("the build finished but produced no llama-server".into());
            }
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755));
            }
            std::fs::write(dir.join("build.txt"), format!("{tag} · cuda (built here)"))
                .map_err(|e| e.to_string())?;
            let _ = std::fs::remove_dir_all(&work);
            Ok(())
        }
    }

    /// Where an engine we installed lives. Its own directory, apart from the
    /// weights, so replacing it never touches a multi-gigabyte download. Each
    /// flavour gets its own — cuda, vulkan, cpu — so an installed one survives
    /// installing another, and the picker below can move between them. The
    /// flat `engine/` directory is the legacy single-flavour layout.
    fn engine_dir(&self) -> PathBuf {
        self.root.join("engine")
    }

    fn flavour_dir(&self, flavour: &str) -> PathBuf {
        self.engine_dir().join(flavour)
    }

    /// The flavour the person picked, kept in a marker file beside the engine
    /// directories — a setting would drag the whole Settings struct into it
    /// for one string.
    fn preferred_flavour(&self) -> Option<String> {
        std::fs::read_to_string(self.root.join("engine.preferred"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    /// Run the engine of this flavour from now on. Also used by the install,
    /// which makes its own flavour the running choice.
    pub fn set_preferred_flavour(&self, flavour: &str) -> Result<(), String> {
        std::fs::write(self.root.join("engine.preferred"), flavour).map_err(|e| e.to_string())
    }

    /// Every flavour we have a working install for, oldest (the flat legacy
    /// layout) under whatever its build.txt says.
    pub fn installed_flavours(&self) -> Vec<String> {
        let mut out = Vec::new();
        let flat = self.engine_dir().join(server_name());
        if flat.is_file() {
            // Read the build note directly — server_build() asks
            // current_flavour(), which asks us: a loop.
            let note =
                std::fs::read_to_string(self.engine_dir().join("build.txt")).unwrap_or_default();
            let name = note
                .split('·')
                .nth(1)
                .unwrap_or("cpu")
                .split_whitespace()
                .next()
                .unwrap_or("cpu")
                .to_string();
            out.push(name);
        }
        for f in ["cuda", "vulkan", "cpu"] {
            if self.flavour_dir(f).join(server_name()).is_file() && !out.iter().any(|x| x == f) {
                out.push(f.to_string());
            }
        }
        out
    }

    /// The flavour that would run now: the pick, else the legacy flat layout,
    /// else the first installed.
    pub fn current_flavour(&self) -> Option<String> {
        let installed = self.installed_flavours();
        if let Some(pick) = self.preferred_flavour() {
            if installed.contains(&pick) {
                return Some(pick);
            }
        }
        installed.first().cloned()
    }

    /// Which build is installed, for the UI to name.
    pub fn server_build(&self) -> Option<String> {
        let mut own = self.engine_dir().join("build.txt");
        if !own.is_file() {
            if let Some(f) = self.current_flavour() {
                own = self.flavour_dir(&f).join("build.txt");
            }
        }
        std::fs::read_to_string(own).ok()
    }

    /// A `llama-server` to drive, if there is one.
    ///
    /// Whatever is on PATH first, then ours — someone who has built llama.cpp
    /// themselves has a GPU build, and ours is deliberately CPU-only.
    pub fn server_binary(&self) -> Option<PathBuf> {
        if let Some(found) = which_on_path("llama-server") {
            return Some(found);
        }
        if let Some(f) = self.current_flavour() {
            let own = self.flavour_dir(&f).join(server_name());
            if own.is_file() {
                return Some(own);
            }
        }
        let legacy = self.engine_dir().join(server_name());
        legacy.is_file().then_some(legacy)
    }

    /// The longest context a downloaded file was trained for, if its header
    /// says. Remembered per file for as long as the file is the same size.
    fn trained_context_of(&mut self, file: &str) -> Option<u64> {
        let path = self.root.join(file);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if let Some((was, found)) = self.contexts.get(file) {
            if *was == size {
                return *found;
            }
        }
        let found = trained_context(&path);
        self.contexts.insert(file.to_string(), (size, found));
        found
    }

    pub fn status(&mut self) -> EmbeddedStatus {
        let server = self.server_binary();
        let downloaded = self.downloaded();
        let downloaded_contexts =
            downloaded.iter().map(|f| self.trained_context_of(f).unwrap_or(0)).collect();
        EmbeddedStatus {
            model_ready: self.model_path().is_file(),
            server_ready: server.is_some(),
            server_path: server.map(|p| p.display().to_string()),
            server_build: self.server_build(),
            flavours: self.installed_flavours(),
            flavour: self.current_flavour(),
            vulkan_available: vulkan_available(),
            cuda_available: cuda_available(),
            cuda_setup_available: cuda_setup_available(),
            running: self.is_running(),
            running_file: if self.child.is_some() { self.file.clone() } else { None },
            downloaded_bytes: self
                .downloaded()
                .iter()
                .map(|f| std::fs::metadata(self.root.join(f)).map(|m| m.len()).unwrap_or(0))
                .collect(),
            downloaded,
            downloaded_contexts,
            download_gb: APPROX_BYTES as f32 / 1e9,
            host: self.host(),
        }
    }

    /// Still alive? `try_wait` rather than a flag, so a server that died on its
    /// own is not reported as running.
    ///
    /// A server we did not start counts too. The app can be killed — closed
    /// while frozen, logged out, crashed — and `Drop` does not run then, so the
    /// server outlives it and keeps the port. The next launch would try to
    /// bind a port its own orphan was holding and report a failure that reads
    /// like a broken install. Finding it and using it is the honest answer:
    /// it is our process, running our model, on our port.
    pub fn is_running(&mut self) -> bool {
        if let Some(c) = self.child.as_mut() {
            if matches!(c.try_wait(), Ok(None)) {
                return true;
            }
            self.child = None;
        }
        self.adopted()
    }

    /// Is a server from a previous run still up on our port?
    ///
    /// The port is the answer, not the pid file. Port 8127 on loopback is this
    /// app's by convention and nothing else is expected there — and requiring
    /// a pid file meant a server started before that file existed, or after it
    /// was cleaned away, was invisible. That is exactly the case that produced
    /// the failure: an orphan holding the port that the app could not see.
    fn adopted(&self) -> bool {
        port_answering()
    }

    /// The process to signal when stopping one we did not start.
    ///
    /// The pid file first, since we wrote it. Failing that, the process table
    /// — a `llama-server` whose command line names our port is ours, because
    /// nothing else would be asked to listen there.
    fn orphan_pid(&self) -> Option<u32> {
        if let Some(pid) =
            std::fs::read_to_string(self.pid_path()).ok().and_then(|p| p.trim().parse::<u32>().ok())
        {
            if is_llama_server(pid) {
                return Some(pid);
            }
        }
        find_server_on_port()
    }

    fn pid_path(&self) -> PathBuf {
        self.engine_dir().join("server.pid")
    }

    /// Fetch the weights. Resumable only in the sense that a failed attempt
    /// leaves no usable file behind — see the `.partial` rename in `stt::model`.
    pub fn download(
        &self,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<(), String> {
        let dest = self.model_path();
        if dest.is_file() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        crate::stt::model::download_to(&url_for(REPO, FILE), &dest, FILE, APPROX_BYTES, on_progress)
            .map_err(|e| e.to_string())
    }

    /// Start the server, or do nothing if it is already up.
    ///
    /// The runtime settings become flags here. That is the whole reason they
    /// are settings: they are the ones that decide whether a 27B model is
    /// pleasant or painful on a given machine.
    pub fn start(&mut self, rt: &Runtime, file: Option<&str>) -> Result<(), String> {
        if self.is_running() {
            return Ok(());
        }
        let model = match file {
            Some(f) => self.path_for(f),
            None => self.model_path(),
        };
        if !model.is_file() {
            return Err("the model has not been downloaded yet".into());
        }
        let bin = self
            .server_binary()
            .ok_or("no llama-server found — install one below, or put llama-server on PATH")?;

        let mut cmd = super::quiet_command(&bin);
        // The binary loads its libraries from beside itself, but "beside" is
        // only found automatically for the loader's default paths — an install
        // that keeps its `.so`s in a `lib/` subdir (as some builds do) died
        // with "cannot open shared object file" before this said where they
        // live. Both spellings are offered; the loader ignores what is not
        // there.
        if let Some(dir) = bin.parent() {
            let lib = dir.join("lib");
            cmd.env("LD_LIBRARY_PATH", format!("{}:{}", dir.display(), lib.display()));
        }
        // Never more context than the weights were trained for. The cache is
        // sized for every token of it, so a 256K setting left over from a
        // bigger model asked an 8B for tens of gigabytes of card and pushed the
        // whole machine into swap.
        let context = fit_context(rt.context_length, trained_context(&model));
        cmd.arg("-m")
            .arg(&model)
            .arg("--host")
            .arg(HOST)
            .arg("--port")
            .arg(PORT.to_string())
            .arg("-c")
            .arg(context.to_string())
            .arg("-ngl")
            .arg(rt.gpu_layers.to_string())
            .arg("--parallel")
            .arg(rt.parallel.max(1).to_string())
            .arg("--batch-size")
            .arg(rt.batch_size.max(32).to_string())
            .arg("--ubatch-size")
            .arg(rt.ubatch_size.max(32).min(rt.batch_size.max(32)).to_string())
            .arg("--temp")
            .arg(rt.temperature.to_string())
            .arg("--top-p")
            .arg(rt.top_p.to_string())
            .arg("--top-k")
            .arg(rt.top_k.to_string())
            .arg("--repeat-penalty")
            .arg(rt.repeat_penalty.to_string())
            .stdout(Stdio::null())
            // Kept rather than discarded. A server that refuses to start says
            // exactly why on stderr, and sending that to /dev/null is how a
            // rejected flag became "it does not work" with nothing to go on.
            .stderr(Stdio::piped());

        // Zero means "decide from the machine", which is llama.cpp's own
        // behaviour when the flag is absent — so absence is how we say it.
        if rt.threads > 0 {
            cmd.arg("-t").arg(rt.threads.to_string());
        }
        // Long form and an explicit value: the short `-fa` took no argument in
        // older builds and takes on/off/auto in current ones, so the spelling
        // that works everywhere is the one that says what it means.
        cmd.arg("--flash-attn").arg(if rt.flash_attention { "on" } else { "off" });
        if rt.mlock {
            cmd.arg("--mlock");
        }
        cmd.arg(if rt.kv_unified { "--kv-unified" } else { "--no-kv-unified" });
        // Counters for the readout. `/slots` reports the prompt but says
        // nothing about generation, which is where the time actually goes.
        cmd.arg("--metrics");
        // Thinking off at the server, so it is off for anything that forgets
        // to ask — and off for the tokens nobody sees, which on a local model
        // are the ones that cost the minutes. Chat still turns it back on per
        // request when the setting says to.
        cmd.arg("--reasoning").arg("off");
        // llama.cpp's flag is the negative one. Off by default there, so it is
        // only passed when the setting says to keep the cache on the CPU.
        if !rt.kv_cache_on_gpu {
            cmd.arg("--no-kv-offload");
        }
        // A quantised cache needs flash attention; without it llama-server
        // refuses to start, so the setting is dropped rather than obeyed.
        let kv = if rt.flash_attention { rt.kv_cache_type.flag() } else { "f16" };
        cmd.arg("--cache-type-k").arg(kv).arg("--cache-type-v").arg(kv);
        if rt.cache_reuse > 0 {
            cmd.arg("--cache-reuse").arg(rt.cache_reuse.to_string());
        }
        // Speculative decoding, when a draft model is chosen and on disk. Same
        // GPU treatment as the main model: a draft left on the CPU guesses
        // slower than the big model would have written.
        if !rt.draft_model.is_empty() {
            let draft = self.path_for(&rt.draft_model);
            if !draft.is_file() {
                return Err(format!("the draft model {} is not downloaded", rt.draft_model));
            }
            if draft == model {
                return Err("the draft model is the model itself — choose a smaller one".into());
            }
            // Named explicitly: current builds default the type to none, and a
            // draft model loaded without it takes the VRAM and does nothing.
            cmd.arg("--spec-type")
                .arg("draft-simple")
                .arg("--model-draft")
                .arg(&draft)
                .arg("--gpu-layers-draft")
                .arg(rt.gpu_layers.to_string())
                // Renamed upstream; the old `--draft-max` is now refused outright.
                .arg("--spec-draft-n-max")
                .arg(rt.draft_max.max(1).to_string());
        }

        let mut child = cmd.spawn().map_err(|e| format!("could not start llama-server: {e}"))?;
        let _ = std::fs::create_dir_all(self.engine_dir());
        let _ = std::fs::write(self.pid_path(), child.id().to_string());

        // Drained on a thread so a full pipe cannot block the server, keeping
        // only the tail — enough to say what went wrong, not a log file.
        let log = Arc::new(Mutex::new(VecDeque::<String>::new()));
        if let Some(err) = child.stderr.take() {
            let log = log.clone();
            std::thread::spawn(move || {
                for line in BufRead::lines(BufReader::new(err)).map_while(Result::ok) {
                    let mut l = log.lock().unwrap();
                    if l.len() == 40 {
                        l.pop_front();
                    }
                    l.push_back(line);
                }
            });
        }

        // Give it long enough to reject its own arguments. A bad flag or a
        // model the build cannot read kills it in well under a second, and
        // reporting that here is the difference between an error and silence.
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            if let Ok(Some(status)) = child.try_wait() {
                let tail = log.lock().unwrap().iter().cloned().collect::<Vec<_>>();
                return Err(explain(&tail, status.code()));
            }
        }

        self.child = Some(child);
        self.log = Some(log);
        self.file = model.file_name().map(|n| n.to_string_lossy().into_owned());
        Ok(())
    }

    /// What the server last said, for a failure the UI wants to show.
    pub fn last_output(&self) -> Vec<String> {
        self.log.as_ref().map(|l| l.lock().unwrap().iter().cloned().collect()).unwrap_or_default()
    }

    /// Stop the server, and confirm it is actually gone.
    ///
    /// Used to be `let _ =` on both the kill and the wait — which reported
    /// success whether or not the process died, and closing the app is
    /// exactly the moment nobody is still watching to notice it didn't. A
    /// stuck server keeps its model loaded in RAM and VRAM until something
    /// else needs that memory and fails to get it, which is a much worse
    /// place to discover this than here.
    pub fn stop(&mut self) -> Result<(), String> {
        if let Some(mut c) = self.child.take() {
            // `Child::kill` is SIGKILL, not the SIGTERM the orphan path below
            // sends — but there is no socket left to close cleanly if the
            // process this is signaling is about to be orphaned by the app
            // exiting anyway, so an immediate, certain death is the right
            // trade here.
            let killed = c.kill();
            let waited = c.wait();
            let _ = std::fs::remove_file(self.pid_path());
            return match waited {
                Ok(_) => Ok(()),
                Err(e) => match killed {
                    Err(ke) => Err(format!("could not signal the model's process: {ke}")),
                    Ok(()) => {
                        Err(format!("signalled the model but could not confirm it stopped: {e}"))
                    }
                },
            };
        }
        // Nothing of ours in this process, but possibly one from a previous
        // run. Stopping has to reach that too, or the button says "stop" and
        // the model stays loaded.
        let Some(pid) = self.orphan_pid() else { return Ok(()) };

        kill(pid);
        if !wait_for_death(pid) {
            // It ignored SIGTERM. One more, harder, chance before giving up.
            hard_kill(pid);
        }
        let _ = std::fs::remove_file(self.pid_path());
        if wait_for_death(pid) {
            Ok(())
        } else {
            Err(format!(
                "the model's process (pid {pid}) did not stop. It may still be                  holding its memory — you may need to end it yourself."
            ))
        }
    }
}

/// The context length a GGUF was trained for, read from its header.
///
/// The metadata is a run of typed key/value pairs at the head of the file, so
/// this reads only until it meets `<architecture>.context_length` and skips
/// the rest (the tokenizer's arrays are by far the largest part) by seeking.
/// `None` for anything that does not parse: the caller then trusts the setting.
pub fn trained_context(path: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};

    fn take<const N: usize>(r: &mut impl Read) -> Option<[u8; N]> {
        let mut b = [0u8; N];
        r.read_exact(&mut b).ok()?;
        Some(b)
    }
    fn skip(r: &mut (impl Read + Seek), n: u64) -> Option<()> {
        // A short skip is read through the buffer: a seek would throw it away,
        // and the tokenizer is a hundred thousand short strings.
        if n <= 4096 {
            let mut scratch = [0u8; 4096];
            return r.read_exact(&mut scratch[..usize::try_from(n).ok()?]).ok();
        }
        r.seek(SeekFrom::Current(i64::try_from(n).ok()?)).ok().map(|_| ())
    }
    // Bytes of each fixed-size value type, by its GGUF type number.
    fn width(kind: u32) -> Option<u64> {
        Some(match kind {
            0 | 1 | 7 => 1,
            2 | 3 => 2,
            4..=6 => 4,
            10..=12 => 8,
            _ => return None,
        })
    }
    fn skip_value(r: &mut (impl Read + Seek), kind: u32) -> Option<()> {
        match kind {
            8 => {
                let n = u64::from_le_bytes(take(r)?);
                skip(r, n)
            }
            9 => {
                let inner = u32::from_le_bytes(take(r)?);
                let count = u64::from_le_bytes(take(r)?);
                if let Some(w) = width(inner) {
                    return skip(r, w.checked_mul(count)?);
                }
                for _ in 0..count {
                    skip_value(r, inner)?;
                }
                Some(())
            }
            k => skip(r, width(k)?),
        }
    }

    let mut r = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    if &take::<4>(&mut r)? != b"GGUF" {
        return None;
    }
    let version = u32::from_le_bytes(take(&mut r)?);
    if !(2..=3).contains(&version) {
        return None;
    }
    let _tensors = u64::from_le_bytes(take(&mut r)?);
    let pairs = u64::from_le_bytes(take(&mut r)?);
    for _ in 0..pairs.min(1 << 20) {
        let len = u64::from_le_bytes(take(&mut r)?);
        if len > 1 << 16 {
            return None;
        }
        let mut key = vec![0u8; len as usize];
        r.read_exact(&mut key).ok()?;
        let kind = u32::from_le_bytes(take(&mut r)?);
        if key.ends_with(b".context_length") {
            return match kind {
                4 => Some(u32::from_le_bytes(take(&mut r)?) as u64),
                10 => Some(u64::from_le_bytes(take(&mut r)?)),
                _ => None,
            };
        }
        skip_value(&mut r, kind)?;
    }
    None
}

/// The context to ask the server for: what was chosen, but no more than the
/// weights were trained for.
fn fit_context(chosen: u32, trained: Option<u64>) -> u32 {
    match trained {
        Some(t) if t >= 512 => chosen.min(u32::try_from(t).unwrap_or(u32::MAX)),
        _ => chosen,
    }
}

/// Poll briefly for a pid to actually disappear, rather than trusting a signal
/// send to mean a process death.
#[cfg(unix)]
fn wait_for_death(pid: u32) -> bool {
    for _ in 0..15 {
        if !is_llama_server(pid) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    !is_llama_server(pid)
}

#[cfg(not(unix))]
fn wait_for_death(_pid: u32) -> bool {
    true
}

/// Used only when the release list cannot be reached. Not a pin — see
/// `install_server` for why pinning is the wrong answer here.
const PINNED_BUILD: &str = "b10612";
/// Roughly 20 MB compressed, for the bar before Content-Length arrives.
const SERVER_APPROX_BYTES: u64 = 20_000_000;

pub fn server_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// The newest `bNNNN` release upstream has published.
fn latest_build() -> Option<String> {
    let body: String =
        ureq::get("https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10")
            .set("User-Agent", "aigraph")
            .call()
            .ok()?
            .into_string()
            .ok()?;
    let releases: Vec<serde_json::Value> = serde_json::from_str(&body).ok()?;
    releases
        .iter()
        .filter_map(|r| r.get("tag_name")?.as_str())
        .find(|t| t.starts_with('b') && t[1..].chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
}

/// Whether this platform has a Vulkan build to offer.
pub fn vulkan_available() -> bool {
    server_asset("b0", "vulkan").is_some()
}

/// The prebuilt asset for this machine, if upstream publishes one.
///
/// Linux and macOS ship `.tar.gz`, Windows `.zip` — upstream's choice, not
/// ours, and [`unpack`] reads both.
/// Which CUDA build to fetch on Windows.
///
/// 12.4 rather than the newest. The newer archives want a newer driver, and a
/// download that installs and then refuses to start is worse than one that is
/// half a version behind — anyone who wants the newest can build it and put
/// it on PATH, which is preferred over ours anyway.
const WIN_CUDA: &str = "12.4";

/// The CUDA runtime, shipped separately from the build that needs it.
///
/// llama.cpp's Windows CUDA archive contains the binary and nothing else; the
/// DLLs it links against are in a second archive. Fetching only the first
/// gives a `llama-server.exe` that dies on launch for a missing DLL, which
/// looks like a broken install rather than a missing dependency.
pub fn cuda_runtime_asset() -> Option<String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some(format!("cudart-llama-bin-win-cuda-{WIN_CUDA}-x64.zip")),
        _ => None,
    }
}

/// Whether a CUDA build exists for this platform at all.
///
/// Windows gets a prebuilt archive. Linux has none upstream, so there the
/// option means "build one here" — and is only real when the toolkit to do it
/// is already on the machine. Vulkan still gets most of the way there on every
/// vendor, and a self-built CUDA `llama-server` on PATH is used ahead of ours.
pub fn cuda_available() -> bool {
    if server_asset("b0", "cuda").is_some() {
        return true;
    }
    cfg!(target_os = "linux") && find_nvcc().is_some() && which_on_path("cmake").is_some()
}

/// `nvcc`, on PATH or where the distributions put it without adding it there —
/// Arch's `cuda` lands in `/opt/cuda`, NVIDIA's own packages in `/usr/local/cuda`.
fn find_nvcc() -> Option<PathBuf> {
    which_on_path("nvcc").or_else(|| {
        ["/usr/local/cuda/bin/nvcc", "/opt/cuda/bin/nvcc"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
    })
}

/// An Nvidia card with its driver loaded.
fn nvidia_present() -> bool {
    Path::new("/proc/driver/nvidia/version").is_file() || which_on_path("nvidia-smi").is_some()
}

/// Whether the one-button CUDA setup applies: Linux, an Nvidia card, a
/// package manager we know, and no toolkit yet.
pub fn cuda_setup_available() -> bool {
    cfg!(target_os = "linux")
        && !cuda_available()
        && nvidia_present()
        && which_on_path("pkexec").is_some()
        && toolkit_install_script().is_some()
}

/// The install line for this distribution, run as root.
///
/// Debian and Ubuntu (and Mint, Pop) carry the toolkit in their own archive.
/// Arch carries it too. Fedora and openSUSE only have it once NVIDIA's
/// repository is added, which is a decision about someone's system this app
/// should not make for them — so there the install fails and says so.
fn toolkit_install_script() -> Option<&'static str> {
    // Which manager by which distribution, not by what happens to be on PATH:
    // a Fedora box can have apt installed (someone added a Debian repo), and
    // handing that system to apt-get fails before a package is even named.
    if std::path::Path::new("/etc/fedora-release").exists()
        || std::path::Path::new("/etc/redhat-release").exists()
    {
        which_on_path("dnf").map(|_| "dnf install -y cuda-toolkit cmake gcc-c++")
    } else if std::path::Path::new("/etc/SUSE-brand").exists()
        || std::path::Path::new("/etc/SuSE-release").exists()
    {
        which_on_path("zypper")
            .map(|_| "zypper --non-interactive install cuda-toolkit cmake gcc-c++")
    } else if std::path::Path::new("/etc/debian_version").exists() {
        // A third-party repository failing its signature must not stop the
        // install — `update` is only a cache refresh; `install` still works
        // from the cached lists.
        which_on_path("apt-get").map(|_| {
            "apt-get update || true; DEBIAN_FRONTEND=noninteractive apt-get install -y nvidia-cuda-toolkit cmake build-essential"
        })
    } else if std::path::Path::new("/etc/arch-release").exists() {
        which_on_path("pacman").map(|_| "pacman -S --needed --noconfirm cuda cmake base-devel")
    } else if which_on_path("apt-get").is_some() {
        Some("apt-get update || true; DEBIAN_FRONTEND=noninteractive apt-get install -y nvidia-cuda-toolkit cmake build-essential")
    } else if which_on_path("pacman").is_some() {
        Some("pacman -S --needed --noconfirm cuda cmake base-devel")
    } else if which_on_path("dnf").is_some() {
        Some("dnf install -y cuda-toolkit cmake gcc-c++")
    } else if which_on_path("zypper").is_some() {
        Some("zypper --non-interactive install cuda-toolkit cmake gcc-c++")
    } else {
        None
    }
}

/// Install the CUDA toolkit and cmake through the system package manager.
///
/// `pkexec` asks for the password in the desktop's own dialog; the app never
/// sees it.
pub fn install_cuda_toolkit() -> Result<(), String> {
    let script = toolkit_install_script()
        .ok_or("no supported package manager found (apt, pacman, dnf or zypper)")?;
    let out = std::process::Command::new("pkexec")
        .arg("sh")
        .arg("-c")
        .arg(script)
        .output()
        .map_err(|e| format!("could not run pkexec: {e}"))?;
    match out.status.code() {
        Some(0) => {}
        // pkexec's own codes for a dismissed or refused password dialog.
        Some(126) | Some(127) => return Err("the password prompt was cancelled".into()),
        _ => {
            return Err(format!(
                "installing the CUDA toolkit failed. On Fedora and openSUSE, add NVIDIA's CUDA repository first.\n{}",
                tail_of(&out.stderr)
            ))
        }
    }
    if find_nvcc().is_none() || which_on_path("cmake").is_none() {
        return Err("the packages installed, but nvcc or cmake still cannot be found".into());
    }
    Ok(())
}

fn server_asset(tag: &str, flavour: &str) -> Option<String> {
    let arch = std::env::consts::ARCH;
    if flavour == "cuda" {
        return match (std::env::consts::OS, arch) {
            ("windows", "x86_64") => Some(format!("llama-{tag}-bin-win-cuda-{WIN_CUDA}-x64.zip")),
            _ => None,
        };
    }
    let gpu = flavour == "vulkan";
    Some(match (std::env::consts::OS, arch, gpu) {
        ("linux", "x86_64", false) => format!("llama-{tag}-bin-ubuntu-x64.tar.gz"),
        ("linux", "x86_64", true) => format!("llama-{tag}-bin-ubuntu-vulkan-x64.tar.gz"),
        ("linux", "aarch64", false) => format!("llama-{tag}-bin-ubuntu-arm64.tar.gz"),
        ("linux", "aarch64", true) => format!("llama-{tag}-bin-ubuntu-vulkan-arm64.tar.gz"),
        // Metal is in the ordinary macOS build; there is no separate one, and
        // no Vulkan build either.
        ("macos", "aarch64", false) => format!("llama-{tag}-bin-macos-arm64.tar.gz"),
        ("macos", "x86_64", false) => format!("llama-{tag}-bin-macos-x64.tar.gz"),
        ("windows", "x86_64", false) => format!("llama-{tag}-bin-win-cpu-x64.zip"),
        ("windows", "x86_64", true) => format!("llama-{tag}-bin-win-vulkan-x64.zip"),
        _ => return None,
    })
}

/// Unpack a release archive, `.tar.gz` or `.zip` depending on the platform.
fn unpack(archive: &Path, into: &Path) -> Result<(), String> {
    let name = archive.file_name().unwrap_or_default().to_string_lossy();
    if name.ends_with(".zip") {
        return unzip(archive, into);
    }
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let gz = flate2::read::GzDecoder::new(file);
    tar::Archive::new(gz).unpack(into).map_err(|e| e.to_string())
}

/// Unpack a zip, refusing any entry whose path climbs out of the destination —
/// an archive is untrusted input even from a release page we chose.
fn unzip(archive: &Path, into: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else { continue };
        let dest = into.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Move the whole directory the server arrived in up to the top.
///
/// Everything that came with it moves, not a chosen list: the binary loads its
/// libraries from beside itself, and picking files out by extension missed
/// `libllama-common.so.0` — a versioned suffix ends in a digit, not in `.so`.
/// The archive knows what belongs together; we do not need to.
fn flatten(root: &Path) -> Result<(), String> {
    let Some(home) = find_server(root, 0) else {
        return Ok(());
    };
    if home == root {
        return Ok(());
    }
    let entries = std::fs::read_dir(&home).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let dest = root.join(entry.file_name());
        let _ = std::fs::rename(entry.path(), &dest);
    }
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}

/// Remove a directory and everything in it, with patience.
///
/// Patience because of Windows. A process that has just exited can keep its
/// binary and DLLs locked for a moment afterwards, and Defender takes its own
/// look at every freshly written DLL while holding it open — so the first
/// `remove_dir_all` after stopping the server fails with "access is denied"
/// far more often than it has any right to. A few seconds of retries turns
/// that from a failed install into a slightly slow one. What it must never do
/// is fail quietly: an engine directory that was not cleared is how two builds
/// end up on top of each other.
fn wipe(dir: &Path) -> Result<(), String> {
    const TRIES: u32 = 6;
    for attempt in 0..TRIES {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if attempt + 1 == TRIES => {
                return Err(format!(
                    "could not clear {}: {e}. Something still has a file in there open — \
                     close the app, wait a moment, and try again.",
                    dir.display()
                ));
            }
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(250 * u64::from(attempt + 1)));
            }
        }
    }
    Ok(())
}

/// The directory holding `llama-server`, wherever the archive put it.
fn find_server(dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth > 4 {
        return None;
    }
    if dir.join(server_name()).is_file() {
        return Some(dir.to_path_buf());
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_server(&path, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Is anything listening on our port?
fn port_answering() -> bool {
    use std::net::{SocketAddr, TcpStream};
    let addr: SocketAddr = format!("{HOST}:{PORT}").parse().expect("loopback address");
    TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(250)).is_ok()
}

/// A running `llama-server` told to listen on our port, if there is one.
#[cfg(unix)]
fn find_server_on_port() -> Option<u32> {
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(cmdline) = std::fs::read_to_string(format!("/proc/{pid}/cmdline")) else { continue };
        if cmdline.contains("llama-server") && cmdline.contains(&PORT.to_string()) {
            return Some(pid);
        }
    }
    None
}

#[cfg(not(unix))]
fn find_server_on_port() -> Option<u32> {
    None
}

/// Is this pid a live `llama-server`?
#[cfg(unix)]
fn is_llama_server(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/cmdline"))
        .map(|c| c.contains("llama-server"))
        .unwrap_or(false)
}

/// Elsewhere, take the pid file's word for it. A stale pid whose number has
/// been reused is possible in theory; the port check above already makes it
/// unlikely, and the alternative is a platform-specific process listing for a
/// case that resolves itself the moment someone presses stop.
#[cfg(not(unix))]
fn is_llama_server(_pid: u32) -> bool {
    true
}

#[cfg(unix)]
fn hard_kill(pid: u32) {
    // SAFETY: same pid, already verified as our llama-server, that just
    // proved it will not go quietly.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[cfg(not(unix))]
fn hard_kill(pid: u32) {
    let _ = super::quiet_command("taskkill").args(["/PID", &pid.to_string(), "/F"]).status();
}

#[cfg(unix)]
fn kill(pid: u32) {
    // SAFETY: `kill` with a pid we recorded ourselves and just verified is a
    // llama-server. SIGTERM so it can close its socket rather than leaving it
    // in TIME_WAIT for the next launch to trip over.
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
}

#[cfg(not(unix))]
fn kill(pid: u32) {
    let _ = super::quiet_command("taskkill").args(["/PID", &pid.to_string(), "/F"]).status();
}

/// Turn the server's parting words into something worth reading.
///
/// llama.cpp says what is wrong perfectly clearly and then says forty more
/// lines about backends. The two failures that actually happen get named; for
/// anything else the tail is better than a bare exit code.
fn explain(tail: &[String], code: Option<i32>) -> String {
    let joined = tail.join("\n");
    if joined.contains("invalid argument") {
        let arg = tail.iter().find(|l| l.contains("invalid argument")).cloned().unwrap_or_default();
        return format!(
            "this llama-server does not understand one of the settings — {arg}. \
             Installing the current build usually fixes it."
        );
    }
    if joined.contains("OutOfDeviceMemory") || joined.contains("out of memory") {
        return "the graphics card does not have room for this. Close whatever \
                else is using it — another model loaded in LM Studio or Ollama \
                holds its memory until it is unloaded — or lower the context, \
                which is what most of it goes on."
            .into();
    }
    if joined.contains("invalid ggml type") || joined.contains("failed to load model") {
        return "this llama-server is too old to read that model. Install the current \
                build, or pick a model in a quantisation it understands."
            .into();
    }
    let last: Vec<&String> = tail.iter().rev().take(6).rev().collect();
    if last.is_empty() {
        return format!("llama-server exited immediately (code {})", code.unwrap_or(-1));
    }
    format!(
        "llama-server exited immediately:\n{}",
        last.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n")
    )
}

/// The last few lines of a command's stderr, for a build failure worth reading.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn tail_of(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().rev().take(15).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join("\n")
}

/// Move everything out of one directory into another, leaving the source.
///
/// A CMake build drops `llama-server` and every shared library it loads beside
/// it into `bin/`. They have to travel together: the binary resolves its
/// libraries from its own directory, so taking only the executable gives a
/// server that cannot start.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn copy_dir_contents(from: &Path, into: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        let dest = into.join(entry.file_name());
        if path.is_dir() {
            std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            copy_dir_contents(&path, &dest)?;
        } else {
            std::fs::copy(&path, &dest).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Look for a binary on PATH without pulling in a crate for it.
fn which_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let candidate = dir.join(name);
        candidate.is_file().then_some(candidate)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header with a string, an array of strings and then the context length,
    /// so the skipping is what is tested as much as the reading.
    fn header(ctx_kind: u32, ctx: u64) -> Vec<u8> {
        fn key(out: &mut Vec<u8>, k: &str) {
            out.extend((k.len() as u64).to_le_bytes());
            out.extend(k.as_bytes());
        }
        let mut b = b"GGUF".to_vec();
        b.extend(3u32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.extend(3u64.to_le_bytes());
        key(&mut b, "general.architecture");
        b.extend(8u32.to_le_bytes());
        b.extend(4u64.to_le_bytes());
        b.extend(b"qwen");
        key(&mut b, "tokenizer.tokens");
        b.extend(9u32.to_le_bytes());
        b.extend(8u32.to_le_bytes());
        b.extend(2u64.to_le_bytes());
        for t in ["ab", "cde"] {
            b.extend((t.len() as u64).to_le_bytes());
            b.extend(t.as_bytes());
        }
        key(&mut b, "qwen.context_length");
        b.extend(ctx_kind.to_le_bytes());
        if ctx_kind == 4 {
            b.extend((ctx as u32).to_le_bytes());
        } else {
            b.extend(ctx.to_le_bytes());
        }
        b
    }

    fn file(name: &str, bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("aigraph-gguf-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn the_trained_context_is_read_past_strings_and_arrays() {
        let a = file("u32.gguf", &header(4, 65_536));
        let b = file("u64.gguf", &header(10, 262_144));
        assert_eq!(trained_context(&a), Some(65_536));
        assert_eq!(trained_context(&b), Some(262_144));
        let _ = std::fs::remove_file(a);
        let _ = std::fs::remove_file(b);
    }

    #[test]
    fn anything_else_has_no_trained_context() {
        let p = file("junk.gguf", b"not a model at all");
        assert_eq!(trained_context(&p), None);
        assert_eq!(trained_context(Path::new("no/such/file.gguf")), None);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn the_context_never_exceeds_what_the_model_was_trained_for() {
        assert_eq!(fit_context(262_144, Some(65_536)), 65_536);
        assert_eq!(fit_context(32_768, Some(65_536)), 32_768);
        assert_eq!(fit_context(262_144, None), 262_144);
    }
}
