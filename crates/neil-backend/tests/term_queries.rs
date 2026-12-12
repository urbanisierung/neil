#![cfg(unix)]
//! The terminal answers the queries a program writes (DA1, CPR, OSC 11, DECRQM, ...),
//! checked against a fake program that puts its terminal in raw mode, asks, and prints what
//! came back hex-encoded.
use neil_backend::*;
use neil_core::ids::SessionId;
use std::time::Duration;
use tokio::time::timeout;

/// Asks each query in turn and prints `A<i>=<hex of the reply>;` (empty: no reply within
/// 400 ms), then `END`.
const ASKER: &str = r#"
import os, select, sys, termios, tty
tty.setraw(0)
qs = [bytes.fromhex(h) for h in sys.argv[1:]]
for i, q in enumerate(qs):
    os.write(1, q)
    got = b""
    while True:
        r, _, _ = select.select([0], [], [], 0.4)
        if not r:
            break
        got += os.read(0, 4096)
    os.write(1, ("A%d=%s;" % (i, got.hex())).encode())
os.write(1, b"END")
"#;

async fn ask(queries: &[&[u8]]) -> Vec<Vec<u8>> {
    let host = PtyHost::new();
    let id = SessionId::new();
    let mut c = portable_pty::CommandBuilder::new("python3");
    c.arg("-c");
    c.arg(ASKER);
    for q in queries {
        c.arg(hex(q));
    }
    let mut s = host
        .spawn_command(&id, c, PtySize { rows: 24, cols: 80 })
        .unwrap();
    let mut out = Vec::new();
    timeout(Duration::from_secs(20), async {
        while !out.ends_with(b"END") {
            match s.output.recv().await {
                Some(b) => out.extend_from_slice(&b),
                None => break,
            }
        }
    })
    .await
    .expect("timeout");
    let text = String::from_utf8_lossy(&out).into_owned();
    (0..queries.len())
        .map(|i| {
            let tag = format!("A{i}=");
            let at = text
                .find(&tag)
                .unwrap_or_else(|| panic!("no {tag} in {text:?}"));
            let rest = &text[at + tag.len()..];
            unhex(&rest[..rest.find(';').unwrap()])
        })
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn show(v: &[Vec<u8>]) -> Vec<String> {
    v.iter()
        .map(|b| String::from_utf8_lossy(b).replace('\x1b', "^["))
        .collect()
}

#[tokio::test]
async fn answers_what_claude_asks_at_startup() {
    // The startup probes of claude 2.1.335 (captured), each closed by DA1.
    let got = ask(&[
        b"\x1b]11;?\x07\x1b[c",
        b"\x1b[>0q\x1b[?u\x1b[c",
        b"\x1b[?2026$p\x1b[c",
        b"\x1b[16t\x1b[?1016$p\x1b[c",
    ])
    .await;
    let v = env!("CARGO_PKG_VERSION");
    let want: Vec<Vec<u8>> = vec![
        b"\x1b]11;rgb:1e1e/1e1e/1e1e\x07\x1b[?62;22c".to_vec(),
        // no kitty keyboard protocol: no reply to `CSI ? u`, DA1 tells the program so
        format!("\x1bP>|neil({v})\x1b\\\x1b[?62;22c").into_bytes(),
        // synchronized output is supported and off (DECRQM 2 = reset)
        b"\x1b[?2026;2$y\x1b[?62;22c".to_vec(),
        // no cell size in pixels to give; SGR-pixel mouse not recognised
        b"\x1b[?1016;0$y\x1b[?62;22c".to_vec(),
    ];
    assert_eq!(show(&got), show(&want));
}

#[tokio::test]
async fn answers_status_cursor_size_modes_and_colours() {
    let got = ask(&[
        b"\x1b[5n",
        b"\x1b[2J\x1b[5;7H\x1b[6n",
        b"\x1b[>c",
        b"\x1b[18t",
        b"\x1b[?2004h\x1b[?2004$p\x1b[?2004l\x1b[?2004$p",
        b"\x1b]10;?\x1b\\",
        b"\x1b[4$p",
    ])
    .await;
    let want: Vec<&[u8]> = vec![
        b"\x1b[0n",
        b"\x1b[5;7R",
        b"\x1b[>0;0;0c",
        b"\x1b[8;24;80t",
        b"\x1b[?2004;1$y\x1b[?2004;2$y",
        b"\x1b]10;rgb:d8d8/d8d8/d8d8\x1b\\",
        b"\x1b[4;0$y",
    ];
    let want: Vec<Vec<u8>> = want.into_iter().map(<[u8]>::to_vec).collect();
    assert_eq!(show(&got), show(&want));
}

#[tokio::test]
async fn no_reply_for_queries_inside_strings() {
    let got = ask(&[
        // a string ends only at its terminator or another ESC: inside one, a query is text
        b"\x1b]0;title [6n \xc2\x9b6n\x07",
        b"\x1bP>|[c [5n\x1b\\",
        b"\x1b_Ga=q;[5n\x1b\\",
        b"plain ^[[6n text",
    ])
    .await;
    assert!(got.iter().all(Vec::is_empty), "{:?}", show(&got));
}
