//! Host test fixture: counts events, and misbehaves on demand.
wit_bindgen::generate!({ path: "../../wit", world: "plugin" });

use neil::plugin::host;
use std::sync::atomic::{AtomicU64, Ordering};

static EVENTS: AtomicU64 = AtomicU64::new(0);

struct P;

impl Guest for P {
    fn on_event(ev: Event) -> Result<(), String> {
        let n = EVENTS.fetch_add(1, Ordering::Relaxed) + 1;
        if ev.kind == "ping" {
            host::notify(&format!("pong {n}"), &ev.data_json).map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }

    fn on_command(ctx: CommandContext) -> Result<(), String> {
        match ctx.command.as_str() {
            "count" => host::notify("count", &EVENTS.load(Ordering::Relaxed).to_string())
                .map_err(|e| format!("{e:?}")),
            "fleet" => {
                let f = host::fleet().map_err(|e| format!("{e:?}"))?;
                host::add_inbox_item(None, "fleet", &f.len().to_string()).map_err(|e| format!("{e:?}"))
            }
            "write" => host::request_write("pr_comment", "s1", "{}").map_err(|e| format!("{e:?}")),
            "spam" => {
                for i in 0..100 {
                    if let Err(e) = host::notify("spam", &i.to_string()) {
                        return Err(format!("{e:?}"));
                    }
                }
                Ok(())
            }
            "spin" => {
                let mut x = 0u64;
                loop {
                    x = x.wrapping_add(std::hint::black_box(1));
                }
            }
            // Waits in a host call (`wasi:io/poll` pollable.block on a clock), where fuel
            // and the epoch deadline cannot preempt it.
            "sleep" => {
                std::thread::sleep(std::time::Duration::from_secs(3600));
                Ok(())
            }
            "alloc" => {
                let v: Vec<u8> = vec![1; 512 << 20];
                Err(v.len().to_string())
            }
            "trap" => panic!("boom"),
            // One `memory.grow` far past the host's cap: must trap, not return -1.
            "grow" => {
                let r = core::arch::wasm32::memory_grow(0, 1 << 14);
                Err(format!("grow returned {r}"))
            }
            other => Err(format!("unknown {other}")),
        }
    }

    fn run_step(kind: String, input_json: String) -> Result<String, String> {
        if kind == "raw" {
            // Hands the input back verbatim (any length, control characters included).
            return Ok(input_json);
        }
        Ok(format!("{{\"kind\":\"{kind}\",\"len\":{}}}", input_json.len()))
    }
}

export!(P);
