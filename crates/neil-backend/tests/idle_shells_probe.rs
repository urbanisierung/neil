#![cfg(target_os = "linux")]
//! Perf probe for session terminals (docs/design/session-terminals-eval.md, "Performance"):
//! 4 sessions x 4 idle shells with Neil's history hooks, each drained by its own task the way
//! the GUI does. Gate: the idle CPU and the wakeups (context switches) of this process do
//! not change in a measurable way against the same window with no shells.
//!
//! Ignored by default (it idles for `PROBE_SECS`, default 10 s, twice):
//! `cargo test -p neil-backend --test idle_shells_probe -- --ignored --nocapture`
use neil_backend::*;
use neil_core::ids::SessionId;
use std::time::Duration;

/// CPU ticks (user + system) of this process.
fn cpu_ticks() -> u64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let rest = &s[s.rfind(')').unwrap() + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // fields 14 and 15 of stat (utime, stime), counted from `state` = field 3
    f[11].parse::<u64>().unwrap() + f[12].parse::<u64>().unwrap()
}

/// Context switches (voluntary + not) of every thread of this process.
fn switches() -> u64 {
    let mut n = 0;
    for t in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        let Ok(s) = std::fs::read_to_string(t.path().join("status")) else {
            continue;
        };
        for l in s.lines() {
            if l.starts_with("voluntary_ctxt_switches")
                || l.starts_with("nonvoluntary_ctxt_switches")
            {
                n += l.split_whitespace().last().unwrap().parse::<u64>().unwrap();
            }
        }
    }
    n
}

async fn window(secs: u64) -> (f64, f64) {
    let (c0, w0) = (cpu_ticks(), switches());
    tokio::time::sleep(Duration::from_secs(secs)).await;
    let (c1, w1) = (cpu_ticks(), switches());
    let hz = 100.0; // USER_HZ on Linux
    let cpu_pct = (c1 - c0) as f64 / hz / secs as f64 * 100.0;
    let wake = (w1 - w0) as f64 / secs as f64;
    (cpu_pct, wake)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "perf probe: idles for PROBE_SECS twice"]
async fn sixteen_idle_shells_cost_nothing_measurable() {
    let secs: u64 = std::env::var("PROBE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let tmp = std::env::temp_dir().join(format!("neil-probe-{}", std::process::id()));
    let (home, data) = (tmp.join("home"), tmp.join("data"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let env: Vec<(String, String)> = vec![
        ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
        ("HOME".into(), home.display().to_string()),
    ];
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (base_cpu, base_wake) = window(secs).await;

    let host = PtyHost::new();
    let mut ids = vec![];
    for s in 0..4 {
        for _ in 0..4 {
            let ms = manual_shell(
                Some("/bin/bash"),
                env.clone(),
                Some(&data),
                &format!("probe-{s}"),
                &new_nonce(),
                true,
            )
            .unwrap();
            assert!(ms.history);
            let id = SessionId::new();
            let mut sp = host
                .spawn_command(
                    &id,
                    shell_builder(&ms.line, &home),
                    PtySize {
                        rows: 40,
                        cols: 200,
                    },
                )
                .unwrap();
            tokio::spawn(async move { while sp.output.recv().await.is_some() {} });
            ids.push(id);
        }
    }
    // Let the shells start and print their first prompt.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let (cpu, wake) = window(secs).await;
    for id in &ids {
        let _ = host.terminate(id);
    }
    let _ = std::fs::remove_dir_all(&tmp);
    println!(
        "idle probe ({secs} s): no shells cpu {base_cpu:.2} % wakeups {base_wake:.1}/s; 16 shells cpu {cpu:.2} % wakeups {wake:.1}/s"
    );
    assert!(
        cpu - base_cpu < 0.5,
        "idle CPU rose by {:.2} %",
        cpu - base_cpu
    );
    assert!(
        wake - base_wake < 2.0,
        "wakeups rose by {:.1}/s",
        wake - base_wake
    );
}
