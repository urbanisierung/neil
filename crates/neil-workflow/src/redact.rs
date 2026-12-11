//! Per-run redactor: neil's pattern redactor plus every secret the run resolved.
use neil_runner::Redactor;
use serde_json::Value;
use std::sync::Mutex;
use zeroize::Zeroizing;

#[derive(Default)]
pub struct RunRedactor {
    base: Redactor,
    exact: Mutex<Vec<Zeroizing<String>>>,
}

impl RunRedactor {
    pub fn add(&self, secret: &str) {
        if secret.is_empty() {
            return;
        }
        // Also mask it outside this run (logs, events, web).
        neil_runner::register_secret(secret);
        let mut v = self.exact.lock().expect("lock");
        v.push(Zeroizing::new(secret.to_string()));
        neil_core::sort::by_key(&mut *v, |s| std::cmp::Reverse(s.len()));
    }
    pub fn redact(&self, s: &str) -> String {
        let mut out = s.to_string();
        for e in self.exact.lock().expect("lock").iter() {
            if out.contains(e.as_str()) {
                out = out.replace(e.as_str(), "[REDACTED]");
            }
        }
        self.base.redact(&out)
    }
    pub fn redact_json(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.redact(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.redact_json(x)),
            Value::Object(o) => o.values_mut().for_each(|x| self.redact_json(x)),
            _ => {}
        }
    }
}
