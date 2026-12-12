//! Review of a local session's work (S3, `docs/REVIEW.md`): what changed in its working
//! folder against the merge base with the default branch, file by file, and the notes the
//! user writes on it, sent back to the session as one prompt.
//!
//! Read-only by construction: only the shapes `git_merge_base`, `git_diff_stat`,
//! `git_diff_file` and `git_status` run (no optional locks, no external diff, no textconv,
//! no fetch). Every call BLOCKS on a child process: a job thread only, never the UI loop.
//! Nothing is written to the repository; notes live in memory until sent.
use neil_runner::shape::CommitSha;
use neil_runner::{BranchName, Exec, Redactor, RelPath, Runner, RunnerError, SafeDir, Shape};
use std::collections::BTreeMap;

/// Most files a review lists; the rest are counted, not shown.
pub const MAX_FILES: usize = 400;
/// Most bytes of one file's diff; a larger one is named, not shown.
pub const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
/// Base candidates, first that has a merge base with `HEAD` wins. Local refs only: no fetch.
pub const BASES: &[&str] = &[
    "origin/HEAD",
    "origin/main",
    "origin/master",
    "main",
    "master",
];
/// Most bytes of the note prompt (one line to the session).
pub const MAX_PROMPT: usize = 4000;

/// One changed file: `+add −del`, or binary (named only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStat {
    pub path: String,
    pub add: u64,
    pub del: u64,
    pub binary: bool,
    /// Not tracked yet (`git status` `??`): listed, no diff against the base.
    pub untracked: bool,
}

impl FileStat {
    /// What "seen" remembers of the file: a change of it makes the file unseen again.
    pub fn mark(&self) -> (u64, u64, bool) {
        (self.add, self.del, self.binary)
    }
}

/// What a review shows: the base and the changed files (at most [`MAX_FILES`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewSet {
    /// The merge-base commit (full id).
    pub base: String,
    /// The ref it was found from (`origin/main`, `main`, …).
    pub base_name: String,
    pub files: Vec<FileStat>,
    /// Changed files in all, before the cap.
    pub total: usize,
}

impl ReviewSet {
    /// More files changed than are listed.
    pub fn capped(&self) -> bool {
        self.total > self.files.len()
    }
    pub fn added(&self) -> u64 {
        self.files.iter().map(|f| f.add).sum()
    }
    pub fn deleted(&self) -> u64 {
        self.files.iter().map(|f| f.del).sum()
    }
}

/// The diff of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileDiff {
    /// The unified diff, line by line.
    Text(Vec<String>),
    /// Binary: named only.
    Binary,
    /// Over [`MAX_FILE_BYTES`]: named only (`o` opens the folder).
    TooLarge,
    /// Not tracked: no diff against the base.
    Untracked,
}

fn why(e: RunnerError) -> String {
    match e {
        RunnerError::Exit { stderr, .. } => stderr.lines().next().unwrap_or("git failed").into(),
        e => e.to_string(),
    }
}

/// `git diff --numstat -z` output: files (capped) and the count before the cap.
pub fn parse_numstat(out: &str) -> (Vec<FileStat>, usize) {
    let mut files = Vec::new();
    let mut total = 0;
    for rec in out.split('\0').filter(|r| !r.trim().is_empty()) {
        let mut it = rec.splitn(3, '\t');
        let (Some(a), Some(d), Some(p)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        total += 1;
        if files.len() >= MAX_FILES {
            continue;
        }
        let binary = a == "-" && d == "-";
        files.push(FileStat {
            path: p.trim_start_matches('\n').to_string(),
            add: a.parse().unwrap_or(0),
            del: d.parse().unwrap_or(0),
            binary,
            untracked: false,
        });
    }
    (files, total)
}

/// Untracked paths of `git status --porcelain=v1` (`?? path`). Quoted paths (special
/// characters) are left out: they could not be named back to git safely.
pub fn parse_untracked(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.strip_prefix("?? "))
        .filter(|p| !p.starts_with('"') && !p.ends_with('/'))
        .map(str::to_string)
        .collect()
}

/// The base and changed files of the work in `dir`. BLOCKS (git children): a job only.
pub async fn load<E: Exec>(r: &Runner<E>, dir: &SafeDir) -> Result<ReviewSet, String> {
    let mut found = None;
    for b in BASES {
        let Ok(name) = BranchName::new(b) else {
            continue;
        };
        let shape = Shape::GitMergeBase {
            dir: dir.clone(),
            base: name,
        };
        if let Ok(o) = r.run(shape).await
            && let Ok(sha) = CommitSha::new(o.stdout.trim())
        {
            found = Some((sha, (*b).to_string()));
            break;
        }
    }
    let Some((base, base_name)) = found else {
        return Err(
            "no base found: none of origin/HEAD, origin/main, main, master \
             shares history with this folder"
                .into(),
        );
    };
    let o = r
        .run(Shape::GitDiffStat {
            dir: dir.clone(),
            base: base.clone(),
        })
        .await
        .map_err(why)?;
    let (mut files, mut total) = parse_numstat(&o.stdout);
    if let Ok(s) = r.run(Shape::GitStatus { dir: dir.clone() }).await {
        for p in parse_untracked(&s.stdout) {
            if files.iter().any(|f| f.path == p) {
                continue;
            }
            total += 1;
            if files.len() < MAX_FILES {
                files.push(FileStat {
                    path: p,
                    add: 0,
                    del: 0,
                    binary: false,
                    untracked: true,
                });
            }
        }
    }
    Ok(ReviewSet {
        base: base.to_string(),
        base_name,
        files,
        total,
    })
}

/// The diff of `path` against `base`. BLOCKS (a git child): a job only.
pub async fn load_file<E: Exec>(
    r: &Runner<E>,
    dir: &SafeDir,
    base: &str,
    f: &FileStat,
) -> Result<FileDiff, String> {
    if f.untracked {
        return Ok(FileDiff::Untracked);
    }
    if f.binary {
        return Ok(FileDiff::Binary);
    }
    let base = CommitSha::new(base).map_err(|e| e.to_string())?;
    let path = RelPath::new(&f.path).map_err(|e| e.to_string())?;
    let o = match r
        .run(Shape::GitDiffFile {
            dir: dir.clone(),
            base,
            path,
        })
        .await
    {
        Ok(o) => o,
        // Past the runner's own output cap: as too large.
        Err(RunnerError::Io(m)) if m.contains("output exceeds") => return Ok(FileDiff::TooLarge),
        Err(e) => return Err(why(e)),
    };
    if o.stdout.len() > MAX_FILE_BYTES {
        return Ok(FileDiff::TooLarge);
    }
    if o.stdout.lines().any(|l| l.starts_with("Binary files")) {
        return Ok(FileDiff::Binary);
    }
    Ok(FileDiff::Text(
        o.stdout.lines().map(str::to_string).collect(),
    ))
}

/// One review note: on `path`, at `line` of the new file, the user's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub path: String,
    pub line: u32,
    pub text: String,
}

/// The one prompt the notes become: `Review notes: path:line note; …`. Only the notes'
/// paths, lines and texts go in (nothing else from the diff), on one line, redacted, at
/// most [`MAX_PROMPT`] bytes (the notes past it are left for the next send). `None` when
/// there is nothing to send. Returns the prompt and how many notes it holds.
pub fn note_prompt(notes: &[Note], redactor: &Redactor) -> Option<(String, usize)> {
    let one = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .filter(|c| !matches!(c, '\u{2028}' | '\u{2029}'))
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut out = String::from("Review notes:");
    let mut n = 0;
    for x in notes {
        let text = one(&x.text);
        if text.is_empty() {
            continue;
        }
        let item = redactor.redact(&format!(" {}:{} {};", one(&x.path), x.line, text));
        if out.len() + item.len() > MAX_PROMPT {
            break;
        }
        out.push_str(&item);
        n += 1;
    }
    (n > 0).then(|| (out.trim_end_matches(';').to_string(), n))
}

/// Files of `files` not seen since they last changed (`seen`: path → mark when looked at).
pub fn unseen(files: &[FileStat], seen: &BTreeMap<String, (u64, u64, bool)>) -> usize {
    files
        .iter()
        .filter(|f| seen.get(&f.path) != Some(&f.mark()))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(p: &str, a: u64, d: u64) -> FileStat {
        FileStat {
            path: p.into(),
            add: a,
            del: d,
            binary: false,
            untracked: false,
        }
    }

    #[test]
    fn numstat_reads_text_and_binary_and_caps() {
        let (v, n) = parse_numstat("3\t1\tsrc/a.rs\0-\t-\tlogo.png\0");
        assert_eq!(n, 2);
        assert_eq!(v[0], f("src/a.rs", 3, 1));
        assert!(v[1].binary);
        let many: String = (0..450).map(|i| format!("1\t0\tf{i}\0")).collect();
        let (v, n) = parse_numstat(&many);
        assert_eq!((v.len(), n), (MAX_FILES, 450));
    }

    #[test]
    fn untracked_skips_quoted_and_dirs() {
        let v = parse_untracked(" M a.rs\n?? new.rs\n?? \"we ird\"\n?? dir/\n");
        assert_eq!(v, vec!["new.rs".to_string()]);
    }

    #[test]
    fn prompt_is_one_line_with_path_line_and_text_only() {
        let notes = vec![
            Note {
                path: "src/a.rs".into(),
                line: 12,
                text: "rename\nthis".into(),
            },
            Note {
                path: "b.rs".into(),
                line: 3,
                text: "  ".into(),
            },
            Note {
                path: "b.rs".into(),
                line: 4,
                text: "why?".into(),
            },
        ];
        let (p, n) = note_prompt(&notes, &Redactor::default()).unwrap();
        assert_eq!(p, "Review notes: src/a.rs:12 rename this; b.rs:4 why?");
        assert_eq!(n, 2);
        assert!(neil_runner::sanitize_line(&p).is_ok());
        assert!(note_prompt(&[], &Redactor::default()).is_none());
    }

    #[test]
    fn prompt_is_redacted_and_bounded() {
        let tok = format!("ghp_{}", "a".repeat(36));
        let notes = vec![Note {
            path: "a.rs".into(),
            line: 1,
            text: format!("token {tok}"),
        }];
        let (p, _) = note_prompt(&notes, &Redactor::default()).unwrap();
        assert!(!p.contains(&tok), "{p}");
        let long: Vec<Note> = (0..200)
            .map(|i| Note {
                path: format!("f{i}.rs"),
                line: 1,
                text: "x".repeat(60),
            })
            .collect();
        let (p, n) = note_prompt(&long, &Redactor::default()).unwrap();
        assert!(p.len() <= MAX_PROMPT && n < 200);
    }

    #[test]
    fn unseen_counts_changed_since_seen() {
        let files = vec![f("a", 1, 0), f("b", 2, 0)];
        let mut seen = BTreeMap::new();
        assert_eq!(unseen(&files, &seen), 2);
        seen.insert("a".into(), (1, 0, false));
        assert_eq!(unseen(&files, &seen), 1);
        seen.insert("b".into(), (1, 0, false));
        assert_eq!(unseen(&files, &seen), 1, "b changed since");
    }
}
