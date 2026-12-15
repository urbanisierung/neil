//! Blocking audit B1 and B10: a session's output never waits for Neil, and stopping a
//! session never waits for a sub-process.
#![cfg(unix)]
use neil_backend::*;
use neil_core::ids::SessionId;
use std::time::{Duration, Instant};
use tokio::time::timeout;

fn sh(host: &PtyHost, id: &SessionId, script: &str) -> SpawnedSession {
    let mut c = portable_pty::CommandBuilder::new("/bin/sh");
    c.args(["-c", script]);
    host.spawn_command(id, c, PtySize { rows: 24, cols: 80 })
        .unwrap()
}

/// 16 MB of output that nobody reads: the program must still finish. Before the fix the
/// reader parked on the full channel after about 1 MB and the program blocked on write.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unread_output_never_blocks_the_program() {
    let host = PtyHost::new();
    let id = SessionId::new();
    let t = Instant::now();
    let s = sh(
        &host,
        &id,
        "head -c 16777216 /dev/zero | tr '\\0' x; exit 7",
    );
    let st = timeout(Duration::from_secs(60), s.exit)
        .await
        .expect("the program blocked on its own output")
        .unwrap();
    assert_eq!(st.code, Some(7));
    eprintln!("16 MB unread: exited after {:?}", t.elapsed());
    drop(s.output);
}

/// A flooding session (well above 50 MB/s when the reader keeps up) does not slow another
/// session's round trip, read or unread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flooding_session_does_not_stall_another() {
    let host = PtyHost::new();
    let flood_id = SessionId::new();
    let flood = sh(
        &host,
        &flood_id,
        "while :; do head -c 1048576 /dev/zero | tr '\\0' y; done",
    );
    let id = SessionId::new();
    let mut s = sh(&host, &id, r#"read x; printf "got:%s" "$x"; read y"#);
    // Let the flood fill every buffer first.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let t = Instant::now();
    host.write(&id, b"ping\r").unwrap();
    let mut acc = String::new();
    timeout(Duration::from_secs(5), async {
        while !acc.contains("got:ping") {
            match s.output.recv().await {
                Some(b) => acc.push_str(&String::from_utf8_lossy(&b)),
                None => break,
            }
        }
    })
    .await
    .expect("the quiet session was stalled by the flood");
    eprintln!("round trip beside a flood: {:?}", t.elapsed());
    assert!(t.elapsed() < Duration::from_secs(2));
    // Writes to the flooding session never block either.
    let t = Instant::now();
    for _ in 0..1000 {
        let _ = host.write(&flood_id, b"x");
    }
    assert!(t.elapsed() < Duration::from_millis(200));
    // Stopping returns at once (B10: no `ps` on the caller's thread).
    let t = Instant::now();
    host.terminate(&flood_id).unwrap();
    host.terminate(&id).unwrap();
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    let _ = timeout(Duration::from_secs(10), flood.exit).await;
}

/// Output read while the consumer is slow arrives in order and complete when it fits the
/// buffer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_consumer_gets_everything_in_order() {
    let host = PtyHost::new();
    let id = SessionId::new();
    let mut s = sh(&host, &id, "seq 1 200000; stty -echo; exit 0");
    tokio::time::sleep(Duration::from_millis(1500)).await; // the program finishes alone
    let mut acc = Vec::new();
    timeout(Duration::from_secs(20), async {
        while let Some(b) = s.output.recv().await {
            acc.extend_from_slice(&b);
        }
    })
    .await
    .expect("output ends");
    let text = String::from_utf8_lossy(&acc).replace('\r', "");
    let nums: Vec<u32> = text.lines().filter_map(|l| l.trim().parse().ok()).collect();
    assert_eq!(nums.len(), 200_000);
    assert!(nums.windows(2).all(|w| w[1] == w[0] + 1));
}
