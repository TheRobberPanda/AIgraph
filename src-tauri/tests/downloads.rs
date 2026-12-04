//! Pausing, resuming and cancelling a real download, against a small HTTP
//! server on this machine that supports `Range` and can be told to go slowly.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use aigraph_lib::downloads::{self, State};
use aigraph_lib::stt::model::{download_to, ModelError};

struct Server {
    url: String,
    /// The `Range` header of each request that carried one, in order.
    ranges: Arc<Mutex<Vec<String>>>,
    /// How many requests arrived.
    requests: Arc<Mutex<usize>>,
}

/// Serves `body` at any path except `/missing`. `chunk_pause` slows the
/// sending so a test has time to act mid-transfer.
fn serve(body: Vec<u8>, etag: &'static str, chunk_pause: Duration) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file.bin", listener.local_addr().unwrap());
    let ranges = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::new(Mutex::new(0usize));
    let (seen, count) = (ranges.clone(), requests.clone());
    let body = Arc::new(body);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (body, seen, count) = (body.clone(), seen.clone(), count.clone());
            thread::spawn(move || {
                let _ = answer(stream, &body, etag, chunk_pause, &seen, &count);
            });
        }
    });
    Server { url, ranges, requests }
}

fn answer(
    mut stream: TcpStream,
    body: &[u8],
    etag: &str,
    chunk_pause: Duration,
    seen: &Mutex<Vec<String>>,
    count: &Mutex<usize>,
) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    *count.lock().unwrap() += 1;
    let head = String::from_utf8_lossy(&head).to_string();
    let header = |name: &str| {
        head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    };
    if head.contains("GET /missing") {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    }

    let range = header("Range")
        .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
    if let Some(r) = header("Range") {
        seen.lock().unwrap().push(r);
    }
    // A range is honoured only when the validator still matches, as HTTP says.
    let honour = header("If-Range").map_or(true, |v| v == etag);
    let (status, from) = match range {
        Some(n) if honour && n < body.len() => ("206 Partial Content", n),
        _ => ("200 OK", 0),
    };
    let mut reply = format!(
        "HTTP/1.1 {status}\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len() - from
    );
    if from > 0 {
        reply.push_str(&format!(
            "Content-Range: bytes {from}-{}/{}\r\n",
            body.len() - 1,
            body.len()
        ));
    }
    reply.push_str("\r\n");
    stream.write_all(reply.as_bytes())?;
    for chunk in body[from..].chunks(32 * 1024) {
        stream.write_all(chunk)?;
        thread::sleep(chunk_pause);
    }
    Ok(())
}

fn body_of(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 % 251) as u8).collect()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aigraph-dl-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

type Outcome = Result<(), ModelError>;

fn start(url: &str, dest: &PathBuf) -> thread::JoinHandle<Outcome> {
    let (url, dest) = (url.to_string(), dest.clone());
    thread::spawn(move || download_to(&url, &dest, "test file", 0, &|_| {}))
}

fn row(dest: &PathBuf) -> Option<downloads::Item> {
    let id = dest.to_string_lossy();
    downloads::list().into_iter().find(|i| i.id == id)
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn size(path: &PathBuf) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn partial_of(dest: &PathBuf) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".partial");
    PathBuf::from(name)
}

#[test]
fn a_whole_file_arrives_and_leaves_nothing_behind() {
    let dir = scratch("whole");
    let dest = dir.join("file.bin");
    let body = body_of(300_000);
    let server = serve(body.clone(), "\"v1\"", Duration::ZERO);

    start(&server.url, &dest).join().unwrap().unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert!(!partial_of(&dest).exists());
    assert!(!downloads::validator_path(&partial_of(&dest)).exists());
    assert!(row(&dest).is_none(), "off the list once it is done");
}

#[test]
fn pausing_keeps_the_bytes_and_resuming_asks_only_for_the_rest() {
    let dir = scratch("pause");
    let dest = dir.join("file.bin");
    let partial = partial_of(&dest);
    let body = body_of(8_000_000);
    let server = serve(body.clone(), "\"v1\"", Duration::from_millis(4));
    let id = dest.to_string_lossy().to_string();

    let worker = start(&server.url, &dest);
    wait_for("the first megabyte", || size(&partial) > 1_000_000);

    downloads::pause(&id);
    assert_eq!(row(&dest).unwrap().state, State::Paused);

    // Parked: the file stops growing, and the command that asked for it has not
    // returned.
    thread::sleep(Duration::from_millis(300));
    let held = size(&partial);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(size(&partial), held, "no bytes arrive while paused");
    assert!(held > 0 && (held as usize) < body.len());
    assert!(!worker.is_finished());

    downloads::resume(&id);
    worker.join().unwrap().unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), body, "the pieces join into the file");
    let ranges = server.ranges.lock().unwrap().clone();
    assert_eq!(ranges.len(), 1, "one reconnect, with a range: {ranges:?}");
    let from: u64 = ranges[0].trim_start_matches("bytes=").trim_end_matches('-').parse().unwrap();
    assert_eq!(from, held, "it asked for exactly what was missing");
    assert!(row(&dest).is_none());
}

#[test]
fn cancelling_deletes_what_was_saved_and_says_so() {
    let dir = scratch("cancel");
    let dest = dir.join("file.bin");
    let partial = partial_of(&dest);
    let server = serve(body_of(8_000_000), "\"v1\"", Duration::from_millis(4));
    let id = dest.to_string_lossy().to_string();

    let worker = start(&server.url, &dest);
    wait_for("some bytes", || size(&partial) > 500_000);
    downloads::cancel(&id);

    let outcome = worker.join().unwrap();
    assert!(matches!(outcome, Err(ModelError::Cancelled)), "{outcome:?}");
    assert_eq!(outcome.unwrap_err().to_string(), downloads::CANCELLED);
    assert!(!partial.exists());
    assert!(!downloads::validator_path(&partial).exists());
    assert!(!dest.exists());
    assert!(row(&dest).is_none());
}

#[test]
fn a_paused_download_can_be_cancelled_without_resuming_it() {
    let dir = scratch("pause-cancel");
    let dest = dir.join("file.bin");
    let partial = partial_of(&dest);
    let server = serve(body_of(8_000_000), "\"v1\"", Duration::from_millis(4));
    let id = dest.to_string_lossy().to_string();

    let worker = start(&server.url, &dest);
    wait_for("some bytes", || size(&partial) > 500_000);
    downloads::pause(&id);
    thread::sleep(Duration::from_millis(200));
    downloads::cancel(&id);

    assert!(matches!(worker.join().unwrap(), Err(ModelError::Cancelled)));
    assert!(!partial.exists());
    assert!(row(&dest).is_none());
}

#[test]
fn an_earlier_partial_is_carried_on_when_the_server_confirms_it() {
    let dir = scratch("earlier");
    let dest = dir.join("file.bin");
    let partial = partial_of(&dest);
    let body = body_of(200_000);
    let server = serve(body.clone(), "\"v1\"", Duration::ZERO);
    std::fs::write(&partial, &body[..70_000]).unwrap();
    std::fs::write(downloads::validator_path(&partial), "\"v1\"").unwrap();

    start(&server.url, &dest).join().unwrap().unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(server.ranges.lock().unwrap().as_slice(), ["bytes=70000-"]);
}

#[test]
fn a_partial_of_a_changed_file_is_started_over() {
    let dir = scratch("changed");
    let dest = dir.join("file.bin");
    let partial = partial_of(&dest);
    let body = body_of(200_000);
    let server = serve(body.clone(), "\"v2\"", Duration::ZERO);
    // Left by a download of the file as it was: different bytes, old validator.
    std::fs::write(&partial, vec![7u8; 70_000]).unwrap();
    std::fs::write(downloads::validator_path(&partial), "\"v1\"").unwrap();

    start(&server.url, &dest).join().unwrap().unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), body, "none of the stale bytes survive");
}

#[test]
fn a_partial_nobody_can_vouch_for_is_not_trusted() {
    let dir = scratch("unvouched");
    let dest = dir.join("file.bin");
    let body = body_of(100_000);
    let server = serve(body.clone(), "\"v1\"", Duration::ZERO);
    // No validator beside it, so there is no telling what it is a piece of.
    std::fs::write(partial_of(&dest), vec![9u8; 30_000]).unwrap();

    start(&server.url, &dest).join().unwrap().unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert!(server.ranges.lock().unwrap().is_empty(), "no range was asked for");
}

#[test]
fn a_failed_download_stays_listed_until_cancelled() {
    let dir = scratch("failed");
    let dest = dir.join("file.bin");
    let server = serve(body_of(10), "\"v1\"", Duration::ZERO);
    let missing = server.url.replace("file.bin", "missing");

    let outcome = start(&missing, &dest).join().unwrap();
    assert!(matches!(outcome, Err(ModelError::Network(_))), "{outcome:?}");

    let item = row(&dest).expect("the failure is on the list");
    assert_eq!(item.state, State::Failed);
    assert!(item.error.is_some());
    assert_eq!(*server.requests.lock().unwrap(), 1);

    downloads::cancel(&item.id);
    assert!(row(&dest).is_none());
}

#[test]
fn the_same_file_cannot_be_started_twice_at_once() {
    let dir = scratch("twice");
    let dest = dir.join("file.bin");
    let partial = partial_of(&dest);
    let server = serve(body_of(8_000_000), "\"v1\"", Duration::from_millis(4));
    let id = dest.to_string_lossy().to_string();

    let first = start(&server.url, &dest);
    wait_for("some bytes", || size(&partial) > 100_000);

    let second = start(&server.url, &dest).join().unwrap();
    assert!(matches!(second, Err(ModelError::Busy(_))), "{second:?}");

    downloads::cancel(&id);
    assert!(matches!(first.join().unwrap(), Err(ModelError::Cancelled)));
}
