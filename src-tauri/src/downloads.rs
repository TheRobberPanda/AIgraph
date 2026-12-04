//! Every download the app makes, as one list that can be paused, resumed and
//! cancelled.
//!
//! The downloads themselves still happen in [`crate::stt::model::download_to`],
//! on whatever blocking thread the command that wanted the file started. This
//! module is the shared notice board they all pin themselves to: a download
//! registers when it starts, reports how far it has got, and looks here between
//! chunks to see whether the person has asked it to wait or to stop.
//!
//! Pausing keeps the command that started the download alive. The thread drops
//! its connection and sleeps until it is told to go on or give up, so nothing
//! upstream (the UI awaiting a command, an installer awaiting a file) has to
//! know a pause happened. Resuming reconnects with a `Range` request from the
//! bytes already on disk.
//!
//! A download that fails is kept in the list, marked failed, with the partial
//! file left on disk: asking for the same file again picks it up where it
//! stopped. Cancelling a failed one forgets it and deletes the partial.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;

/// The event carrying the whole list, sent whenever it changes.
pub const EVENT: &str = "downloads:changed";

/// What a cancelled download reports to whoever was waiting for the file. The
/// interface compares against this text to stay quiet about it, because the
/// person asked for it.
pub const CANCELLED: &str = "download cancelled";

/// Progress is announced at most this often. Chunks arrive far faster than a
/// screen can use.
const ANNOUNCE_EVERY: Duration = Duration::from_millis(250);

const RUN: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Paused,
    Failed,
}

/// One row of the list, as the interface sees it.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    /// Where the finished file will be: unique per file, so it names the row.
    pub id: String,
    /// What to call it: the file's name, or "speech model".
    pub what: String,
    pub received: u64,
    /// Zero when the server did not say and no estimate was given.
    pub total: u64,
    pub state: State,
    /// Why it stopped, for a failed one.
    pub error: Option<String>,
}

/// What the downloading thread has been asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Run,
    Pause,
    Cancel,
}

struct Control {
    want: AtomicU8,
    gate: Mutex<()>,
    wake: Condvar,
}

struct Entry {
    item: Item,
    control: Arc<Control>,
    partial: PathBuf,
}

struct Registry {
    entries: Vec<Entry>,
    last_announced: Option<Instant>,
}

static REGISTRY: Mutex<Registry> =
    Mutex::new(Registry { entries: Vec::new(), last_announced: None });
static NOTIFY: OnceLock<Box<dyn Fn(Vec<Item>) + Send + Sync>> = OnceLock::new();

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    // A download thread that panicked must not take the list down with it.
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Say where to send the list when it changes. Called once, at start-up; a
/// second call is ignored.
pub fn set_notifier(f: impl Fn(Vec<Item>) + Send + Sync + 'static) {
    let _ = NOTIFY.set(Box::new(f));
}

/// Send the list out. Throttled unless `force`: a state change should show at
/// once, a progress tick need not.
fn announce(force: bool) {
    let items = {
        let mut reg = registry();
        let now = Instant::now();
        if !force && reg.last_announced.is_some_and(|t| now.duration_since(t) < ANNOUNCE_EVERY) {
            return;
        }
        reg.last_announced = Some(now);
        snapshot(&reg)
    };
    if let Some(notify) = NOTIFY.get() {
        notify(items);
    }
}

fn snapshot(reg: &Registry) -> Vec<Item> {
    reg.entries.iter().map(|e| e.item.clone()).collect()
}

/// Everything listed now, oldest first.
pub fn list() -> Vec<Item> {
    snapshot(&registry())
}

fn control_of(id: &str) -> Option<Arc<Control>> {
    registry().entries.iter().find(|e| e.item.id == id).map(|e| e.control.clone())
}

fn ask(id: &str, want: u8, state: State) {
    let Some(control) = control_of(id) else { return };
    {
        let mut reg = registry();
        let Some(entry) = reg.entries.iter_mut().find(|e| e.item.id == id) else { return };
        // A failed row has no thread listening; only cancelling means anything
        // for it, and that is handled by the caller.
        if entry.item.state == State::Failed {
            return;
        }
        entry.item.state = state;
    }
    control.want.store(want, Ordering::SeqCst);
    // Taking the gate first means a waiter cannot check the flag, find it
    // unchanged, and then miss this notification before it sleeps.
    drop(control.gate.lock().unwrap_or_else(|e| e.into_inner()));
    control.wake.notify_all();
    announce(true);
}

/// Hold a download where it is. The file stays on disk.
pub fn pause(id: &str) {
    ask(id, PAUSE, State::Paused);
}

/// Carry on a paused download from the bytes already saved.
pub fn resume(id: &str) {
    ask(id, RUN, State::Running);
}

/// Stop a download and delete what it had saved. A failed one has no thread to
/// stop, so it is simply forgotten.
pub fn cancel(id: &str) {
    let failed_partial = {
        let mut reg = registry();
        match reg.entries.iter().position(|e| e.item.id == id) {
            Some(i) if reg.entries[i].item.state == State::Failed => {
                Some(reg.entries.remove(i).partial)
            }
            _ => None,
        }
    };
    match failed_partial {
        Some(partial) => {
            discard(&partial);
            announce(true);
        }
        // Left in the list until the thread notices and removes itself, so the
        // row does not vanish while bytes are still arriving.
        None => ask(id, CANCEL, State::Running),
    }
}

/// Remove a partial file and the validator kept beside it.
pub fn discard(partial: &Path) {
    let _ = std::fs::remove_file(partial);
    let _ = std::fs::remove_file(validator_path(partial));
}

/// Where the partial's `ETag` is kept. A partial with no validator is never
/// resumed: bytes from a file that has since changed upstream would splice into
/// a corrupt one.
pub fn validator_path(partial: &Path) -> PathBuf {
    let mut name = partial.as_os_str().to_owned();
    name.push(".etag");
    PathBuf::from(name)
}

/// A download's claim on its row. Dropping it without saying how it ended
/// removes the row, so a panic cannot leave a download listed forever.
pub struct Handle {
    id: String,
    control: Arc<Control>,
    settled: bool,
}

/// List a download that is about to start. Fails if the same file is already
/// being fetched: two writers on one partial would corrupt it.
pub fn begin(id: &str, what: &str, total: u64, partial: &Path) -> Result<Handle, String> {
    let control =
        Arc::new(Control { want: AtomicU8::new(RUN), gate: Mutex::new(()), wake: Condvar::new() });
    {
        let mut reg = registry();
        if let Some(i) = reg.entries.iter().position(|e| e.item.id == id) {
            if reg.entries[i].item.state != State::Failed {
                return Err(format!("{what} is already downloading"));
            }
            reg.entries.remove(i);
        }
        reg.entries.push(Entry {
            item: Item {
                id: id.to_string(),
                what: what.to_string(),
                received: 0,
                total,
                state: State::Running,
                error: None,
            },
            control: control.clone(),
            partial: partial.to_path_buf(),
        });
    }
    announce(true);
    Ok(Handle { id: id.to_string(), control, settled: false })
}

impl Handle {
    pub fn want(&self) -> Want {
        match self.control.want.load(Ordering::SeqCst) {
            PAUSE => Want::Pause,
            CANCEL => Want::Cancel,
            _ => Want::Run,
        }
    }

    pub fn progress(&self, received: u64, total: u64) {
        {
            let mut reg = registry();
            if let Some(e) = reg.entries.iter_mut().find(|e| e.item.id == self.id) {
                e.item.received = received;
                e.item.total = total;
            }
        }
        announce(false);
    }

    /// Sleep while paused. Returns what the download should do next: `Run` to
    /// reconnect, or `Cancel`.
    pub fn park(&self) -> Want {
        // The row's byte count was brought up to date just before this; say so
        // now rather than leave it to the throttle.
        announce(true);
        let mut gate = self.control.gate.lock().unwrap_or_else(|e| e.into_inner());
        while self.want() == Want::Pause {
            // Timed, so a lost wake-up costs half a second, never the download.
            gate = self
                .control
                .wake
                .wait_timeout(gate, Duration::from_millis(500))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        self.want()
    }

    /// Finished, or cancelled: the row goes.
    pub fn done(mut self) {
        self.settled = true;
        self.remove();
    }

    /// Stopped by an error: the row stays, saying why.
    pub fn fail(mut self, error: &str) {
        self.settled = true;
        {
            let mut reg = registry();
            if let Some(e) = reg.entries.iter_mut().find(|e| e.item.id == self.id) {
                e.item.state = State::Failed;
                e.item.error = Some(error.to_string());
            }
        }
        announce(true);
    }

    fn remove(&self) {
        registry().entries.retain(|e| e.item.id != self.id);
        announce(true);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.settled {
            self.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The registry is process-wide, so every test names its own ids and looks
    // only at those.
    fn row(id: &str) -> Option<Item> {
        list().into_iter().find(|i| i.id == id)
    }

    #[test]
    fn a_download_is_listed_until_it_is_done() {
        let handle = begin("t-listed", "a file", 100, Path::new("t-listed.partial")).unwrap();
        handle.progress(40, 100);
        let item = row("t-listed").expect("listed while running");
        assert_eq!((item.received, item.total, item.state), (40, 100, State::Running));
        handle.done();
        assert!(row("t-listed").is_none(), "gone once finished");
    }

    #[test]
    fn the_same_file_cannot_be_fetched_twice_at_once() {
        let first = begin("t-twice", "a file", 0, Path::new("t-twice.partial")).unwrap();
        assert!(begin("t-twice", "a file", 0, Path::new("t-twice.partial")).is_err());
        first.done();
        begin("t-twice", "a file", 0, Path::new("t-twice.partial")).unwrap().done();
    }

    #[test]
    fn pause_then_resume_changes_what_the_thread_is_told() {
        let handle = begin("t-pause", "a file", 0, Path::new("t-pause.partial")).unwrap();
        assert_eq!(handle.want(), Want::Run);

        pause("t-pause");
        assert_eq!(handle.want(), Want::Pause);
        assert_eq!(row("t-pause").unwrap().state, State::Paused);

        // A paused thread asleep in `park` is released by resume.
        let waiter = std::thread::spawn(move || {
            let next = handle.park();
            (next, handle)
        });
        std::thread::sleep(Duration::from_millis(50));
        resume("t-pause");
        let (next, handle) = waiter.join().unwrap();
        assert_eq!(next, Want::Run);
        assert_eq!(row("t-pause").unwrap().state, State::Running);
        handle.done();
    }

    #[test]
    fn cancelling_a_paused_download_wakes_it_to_stop() {
        let handle = begin("t-cancel", "a file", 0, Path::new("t-cancel.partial")).unwrap();
        pause("t-cancel");
        let waiter = std::thread::spawn(move || {
            let next = handle.park();
            (next, handle)
        });
        std::thread::sleep(Duration::from_millis(50));
        cancel("t-cancel");
        let (next, handle) = waiter.join().unwrap();
        assert_eq!(next, Want::Cancel);
        handle.done();
        assert!(row("t-cancel").is_none());
    }

    #[test]
    fn a_failed_download_stays_listed_and_cancel_forgets_it() {
        let dir = std::env::temp_dir().join(format!("aigraph-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let partial = dir.join("failed.partial");
        std::fs::write(&partial, b"half").unwrap();

        begin("t-failed", "a file", 10, &partial).unwrap().fail("network: gone");
        let item = row("t-failed").expect("a failure stays on the list");
        assert_eq!(item.state, State::Failed);
        assert_eq!(item.error.as_deref(), Some("network: gone"));

        // Pausing a row nothing is running for changes nothing.
        pause("t-failed");
        assert_eq!(row("t-failed").unwrap().state, State::Failed);

        cancel("t-failed");
        assert!(row("t-failed").is_none());
        assert!(!partial.exists(), "the partial goes with it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dropped_handle_does_not_leave_a_ghost_row() {
        drop(begin("t-ghost", "a file", 0, Path::new("t-ghost.partial")).unwrap());
        assert!(row("t-ghost").is_none());
    }
}
