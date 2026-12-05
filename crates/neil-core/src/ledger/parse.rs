//! Transcript usage parser (plan §4.2). Reads only: `type`, `timestamp`, `isSidechain`,
//! `version`, `message.id`, `message.model`, `message.usage.*`. Never `message.content`.
use super::Tokens;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::BufRead;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Sums for one (local day, model, sidechain).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaySum {
    /// Local date `YYYY-MM-DD`.
    pub day: String,
    /// Empty when the message names none.
    pub model: String,
    pub sidechain: bool,
    pub tokens: Tokens,
    pub messages: u64,
}

/// Sums for one (UTC hour, model); feeds the limit forecasts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourSum {
    /// Unix seconds at the start of the hour (UTC).
    pub hour: i64,
    pub model: String,
    pub tokens: Tokens,
    pub messages: u64,
}

/// What reading one file found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileStats {
    /// Lines that did not parse (or had no usable timestamp).
    pub skipped: u64,
    /// Last `version` seen in the file.
    pub cli_version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub sums: Vec<DaySum>,
    pub skipped: u64,
    pub cli_version: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
    version: Option<String>,
    message: Option<Msg>,
}

#[derive(Deserialize)]
struct Msg {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
}

#[derive(Deserialize)]
struct CacheCreation {
    ephemeral_5m_input_tokens: Option<u64>,
    ephemeral_1h_input_tokens: Option<u64>,
}

impl Usage {
    fn tokens(&self) -> Tokens {
        let (w5, w1) = match &self.cache_creation {
            Some(c) => (
                c.ephemeral_5m_input_tokens.unwrap_or(0),
                c.ephemeral_1h_input_tokens.unwrap_or(0),
            ),
            None => (self.cache_creation_input_tokens.unwrap_or(0), 0),
        };
        Tokens {
            input: self.input_tokens.unwrap_or(0),
            output: self.output_tokens.unwrap_or(0),
            cache_read: self.cache_read_input_tokens.unwrap_or(0),
            cache_write_5m: w5,
            cache_write_1h: w1,
        }
    }
}

/// `YYYY-MM-DD` of a Unix time in a zone `offset_secs` east of UTC.
pub fn day_string(unix: i64, offset_secs: i32) -> Option<String> {
    let t = OffsetDateTime::from_unix_timestamp(unix.checked_add(i64::from(offset_secs))?).ok()?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        t.year(),
        u8::from(t.month()),
        t.day()
    ))
}

struct Entry {
    hour: i64,
    day: String,
    model: String,
    sidechain: bool,
    tokens: Tokens,
}

/// Collects messages across the files of one session, one usage per `message.id`
/// (the last one read wins), so overlapping files do not double count.
pub struct Accumulator {
    offset_secs: i32,
    by_id: BTreeMap<String, Entry>,
    /// Messages without an id are all counted.
    anon: Vec<Entry>,
}

impl Accumulator {
    /// `offset_secs`: the local zone, east of UTC, used to cut days.
    pub fn new(offset_secs: i32) -> Self {
        Self {
            offset_secs,
            by_id: BTreeMap::new(),
            anon: vec![],
        }
    }

    /// Read one transcript. `sidechain`: the file is a sub-agent file (every message counts
    /// as sidechain even if a line does not say so).
    pub fn read(&mut self, r: impl BufRead, sidechain: bool) -> FileStats {
        let mut st = FileStats::default();
        for line in r.split(b'\n') {
            let Ok(line) = line else {
                st.skipped += 1;
                continue;
            };
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let Ok(l) = serde_json::from_slice::<Line>(&line) else {
                st.skipped += 1;
                continue;
            };
            if let Some(v) = l.version.filter(|v| !v.is_empty()) {
                st.cli_version = Some(v);
            }
            if l.kind.as_deref() != Some("assistant") {
                continue;
            }
            let unix = l
                .timestamp
                .as_deref()
                .and_then(|t| OffsetDateTime::parse(t, &Rfc3339).ok())
                .map(|t| t.unix_timestamp());
            let day = unix.and_then(|u| day_string(u, self.offset_secs));
            let (Some(day), Some(unix), Some(m)) = (day, unix, l.message) else {
                st.skipped += 1;
                continue;
            };
            let e = Entry {
                hour: unix.div_euclid(3600) * 3600,
                day,
                model: m.model.unwrap_or_default(),
                sidechain: sidechain || l.is_sidechain.unwrap_or(false),
                tokens: m.usage.map(|u| u.tokens()).unwrap_or_default(),
            };
            match m.id.filter(|i| !i.is_empty()) {
                Some(id) => {
                    self.by_id.insert(id, e);
                }
                None => self.anon.push(e),
            }
        }
        st
    }

    /// Sums per (day, model, sidechain), ordered.
    pub fn finish(self) -> Vec<DaySum> {
        self.finish_with_hours().0
    }

    /// Day sums and sums per (UTC hour, model), both ordered.
    pub fn finish_with_hours(self) -> (Vec<DaySum>, Vec<HourSum>) {
        let mut hours: BTreeMap<(i64, String), HourSum> = BTreeMap::new();
        let mut m: BTreeMap<(String, String, bool), DaySum> = BTreeMap::new();
        for e in self.by_id.into_values().chain(self.anon) {
            let h = hours
                .entry((e.hour, e.model.clone()))
                .or_insert_with(|| HourSum {
                    hour: e.hour,
                    model: e.model.clone(),
                    tokens: Tokens::default(),
                    messages: 0,
                });
            h.messages += 1;
            h.tokens.input += e.tokens.input;
            h.tokens.output += e.tokens.output;
            h.tokens.cache_read += e.tokens.cache_read;
            h.tokens.cache_write_5m += e.tokens.cache_write_5m;
            h.tokens.cache_write_1h += e.tokens.cache_write_1h;
            let s = m
                .entry((e.day.clone(), e.model.clone(), e.sidechain))
                .or_insert_with(|| DaySum {
                    day: e.day,
                    model: e.model,
                    sidechain: e.sidechain,
                    tokens: Tokens::default(),
                    messages: 0,
                });
            s.messages += 1;
            s.tokens.input += e.tokens.input;
            s.tokens.output += e.tokens.output;
            s.tokens.cache_read += e.tokens.cache_read;
            s.tokens.cache_write_5m += e.tokens.cache_write_5m;
            s.tokens.cache_write_1h += e.tokens.cache_write_1h;
        }
        (m.into_values().collect(), hours.into_values().collect())
    }
}

/// Parse one transcript on its own.
pub fn parse(r: impl BufRead, offset_secs: i32) -> Parsed {
    let mut a = Accumulator::new(offset_secs);
    let st = a.read(r, false);
    Parsed {
        sums: a.finish(),
        skipped: st.skipped,
        cli_version: st.cli_version,
    }
}

/// Most characters [`first_prompt`] returns (the caller redacts and cuts further).
pub const FIRST_PROMPT_RAW: usize = 600;

#[derive(Deserialize)]
struct PromptLine {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
    #[serde(rename = "isMeta")]
    is_meta: Option<bool>,
    message: Option<PromptMsg>,
}

#[derive(Deserialize)]
struct PromptMsg {
    content: Option<serde_json::Value>,
}

/// The text of the first real user prompt of a transcript, cut to [`FIRST_PROMPT_RAW`]
/// characters, unredacted. Tool results, meta lines, sub-agent lines and slash-command or
/// hook wrappers (`<command-name>`, `Caveat:`) are skipped. Stops at the first match.
pub fn first_prompt(r: impl BufRead) -> Option<String> {
    for line in r.split(b'\n').map_while(Result::ok) {
        let Ok(l) = serde_json::from_slice::<PromptLine>(&line) else {
            continue;
        };
        if l.kind.as_deref() != Some("user")
            || l.is_meta == Some(true)
            || l.is_sidechain == Some(true)
        {
            continue;
        }
        let text = match l.message?.content? {
            serde_json::Value::String(s) => s,
            serde_json::Value::Array(a) => a
                .iter()
                .find_map(|p| {
                    (p.get("type")?.as_str()? == "text")
                        .then(|| p.get("text")?.as_str().map(String::from))?
                })
                .unwrap_or_default(),
            _ => continue,
        };
        let t = text.trim();
        if t.is_empty() || t.starts_with('<') || t.starts_with("Caveat:") {
            continue;
        }
        return Some(t.chars().take(FIRST_PROMPT_RAW).collect());
    }
    None
}

#[cfg(test)]
mod first_prompt_tests {
    use super::first_prompt;

    #[test]
    fn skips_meta_tool_results_and_wrappers() {
        let t = concat!(
            r#"{"type":"summary"}"#,
            "\n",
            r#"{"type":"user","isMeta":true,"message":{"content":"meta"}}"#,
            "\n",
            r#"{"type":"user","message":{"content":"<command-name>/x</command-name>"}}"#,
            "\n",
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"x"}]}}"#,
            "\n",
            r#"{"type":"user","message":{"content":[{"type":"text","text":"  fix the login bug "}]}}"#,
            "\n",
            r#"{"type":"user","message":{"content":"later"}}"#,
            "\n",
        );
        assert_eq!(
            first_prompt(t.as_bytes()).as_deref(),
            Some("fix the login bug")
        );
        assert_eq!(first_prompt(&b"not json\n"[..]), None);
    }

    #[test]
    fn cut_to_the_raw_limit() {
        let t = format!(
            r#"{{"type":"user","message":{{"content":"{}"}}}}"#,
            "a".repeat(2000)
        );
        assert_eq!(
            first_prompt(t.as_bytes()).unwrap().chars().count(),
            super::FIRST_PROMPT_RAW
        );
    }
}
