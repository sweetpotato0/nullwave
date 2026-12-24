//! Sidebar worktree data. The application owns a scanner per sidebar and
//! submits one batch on a background worker. All cached paths originate from
//! Git's registered worktrees, never directly from an agent command.
mod bridge;
mod history;
mod terminal;
#[cfg(test)]
mod tests;

use crate::git::{command, read_git, GitResult};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
const MAIN_REFS: [&str; 4] = [
    "refs/heads/main",
    "refs/remotes/origin/main",
    "refs/heads/master",
    "refs/remotes/origin/master",
];

fn check(cancel: &dyn Fn() -> bool) -> GitResult<()> {
    if cancel() {
        Err("已取消".into())
    } else {
        Ok(())
    }
}

struct Git<'a> {
    dir: &'a Path,
    cancel: &'a dyn Fn() -> bool,
}

/// Resolve the same branch label used by the sidebar query protocol.
pub fn branch(dir: &Path, cancel: &dyn Fn() -> bool) -> GitResult<String> {
    Git { dir, cancel }.branch()
}

impl Git<'_> {
    fn run(&self, args: &[&str]) -> GitResult<Vec<u8>> {
        read_git(command(self.dir).args(args), OUTPUT_LIMIT, self.cancel)
    }

    fn line(&self, args: &[&str]) -> GitResult<String> {
        let mut text =
            String::from_utf8(read_git(command(self.dir).args(args), 16384, self.cancel)?)?;
        if text.ends_with('\n') {
            text.pop();
        }
        Ok(text)
    }

    fn branch(&self) -> GitResult<String> {
        self.line(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .or_else(|_| {
                self.line(&["rev-parse", "--verify", "--short", "HEAD"])
                    .map(|id| format!("HEAD · {id}"))
            })
    }

    fn layout(&self) -> GitResult<Layout> {
        if !self.dir.is_absolute() {
            return Err("项目路径必须为绝对路径。".into());
        }
        let root = PathBuf::from(self.line(&["rev-parse", "--show-toplevel"])?).canonicalize()?;
        let common = self.common()?;
        let registry = common.join("worktrees");
        let mut stamps = vec![stamp(&registry), stamp(&root.join(".git"))];
        let list = self.run(&["worktree", "list", "--porcelain", "-z"])?;
        let mut roots = Vec::new();
        let mut seen = HashSet::new();
        for entry in list
            .split(|&b| b == 0)
            .filter_map(|s| s.strip_prefix(b"worktree "))
        {
            check(self.cancel)?;
            let Ok(path) = std::str::from_utf8(entry) else {
                continue;
            };
            let path = Path::new(path);
            if !path.is_absolute() || !path.is_dir() {
                continue;
            }
            let Ok(candidate) = path.canonicalize() else {
                continue;
            };
            if candidate == root || !seen.insert(candidate.clone()) {
                continue;
            }
            let git = Git {
                dir: &candidate,
                cancel: self.cancel,
            };
            // A stale registry entry can point at another repository.
            if git.common().ok().as_ref() == Some(&common) {
                stamps.push(stamp(&candidate.join(".git")));
                roots.push(candidate);
            }
        }
        check(self.cancel)?;
        Ok(Layout {
            root,
            common,
            roots,
            stamps,
        })
    }

    fn common(&self) -> GitResult<PathBuf> {
        let path = self.line(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        Ok(Path::new(&path).canonicalize()?)
    }

    fn refs(&self) -> GitResult<Vec<String>> {
        let mut args = vec!["for-each-ref", "--format=%(refname)%00%(objectname)"];
        args.extend(MAIN_REFS);
        let mut refs = Vec::new();
        for row in self.run(&args)?.split(|&b| b == b'\n') {
            let Some(i) = row.iter().position(|&b| b == 0) else {
                continue;
            };
            if !MAIN_REFS.iter().any(|name| name.as_bytes() == &row[..i]) {
                continue;
            }
            let id = std::str::from_utf8(&row[i + 1..])?;
            if valid_oid(id) && !refs.iter().any(|r| r == id) {
                refs.push(id.to_owned());
            }
        }
        Ok(refs)
    }

    fn merge(&self, head: &str, refs: &[String]) -> GitResult<(MergeState, Option<usize>)> {
        if refs.is_empty() || !valid_oid(head) {
            return Ok((MergeState::Unknown, None));
        }
        if refs.iter().any(|id| id == head) {
            return Ok((MergeState::Merged, Some(0)));
        }
        let mut pending = 0;
        for reference in refs {
            // rev-list also answers the ancestor question. Never materialize
            // both complete trees just to recognize a squash merge.
            let count: usize = self
                .line(&["rev-list", "--count", &format!("{reference}..{head}")])?
                .parse()?;
            if count == 0 || self.same_changes(head, reference)? {
                return Ok((MergeState::Merged, Some(0)));
            }
            pending = pending.max(count);
        }
        Ok((MergeState::Pending, Some(pending)))
    }

    fn same_changes(&self, head: &str, reference: &str) -> GitResult<bool> {
        let Ok(base) = self.line(&["merge-base", reference, head]) else {
            check(self.cancel)?;
            return Ok(false);
        };
        if !valid_oid(&base) {
            return Ok(false);
        }
        let diff = |a: &str, b: &str| {
            self.run(&[
                "diff",
                "--name-only",
                "-z",
                "--no-renames",
                "--no-textconv",
                "--no-ext-diff",
                a,
                b,
                "--",
            ])
        };
        let names = diff(&base, head)?;
        if names.is_empty() {
            return Ok(true);
        }
        if base == reference {
            return Ok(false);
        }
        let changed: HashSet<_> = names.split(|&b| b == 0).filter(|s| !s.is_empty()).collect();
        Ok(!diff(head, reference)?
            .split(|&b| b == 0)
            .any(|path| changed.contains(path)))
    }

    fn inspect(&self, refs: &[String], previous: Option<&Comparison>) -> GitResult<Comparison> {
        let data = self.run(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "--no-ahead-behind",
            "-z",
            "--untracked-files=all",
        ])?;
        let (head, branch, changed) = status(&data);
        let (state, pending) = if let Some(old) = previous.filter(|old| {
            old.head == head && old.refs == refs && old.snapshot.merge_state != MergeState::Unknown
        }) {
            (old.snapshot.merge_state, old.snapshot.pending_commits)
        } else {
            self.merge(head, refs)
                .unwrap_or((MergeState::Unknown, None))
        };
        check(self.cancel)?;
        Ok(Comparison {
            head: head.to_owned(),
            refs: refs.to_owned(),
            snapshot: Snapshot {
                root: self.dir.to_owned(),
                branch: branch.map(str::to_owned),
                changed_files: Some(changed),
                pending_commits: pending,
                merge_state: state,
            },
        })
    }
}

fn valid_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn status(data: &[u8]) -> (&str, Option<&str>, usize) {
    let mut records = data.split(|&b| b == 0);
    let (mut head, mut branch, mut changed) = ("", None, 0);
    while let Some(record) = records.next() {
        if let Some(id) = record.strip_prefix(b"# branch.oid ") {
            head = std::str::from_utf8(id).unwrap_or("");
        } else if let Some(name) = record.strip_prefix(b"# branch.head ") {
            branch = std::str::from_utf8(name)
                .ok()
                .filter(|s| *s != "(detached)");
        } else if !record.is_empty() && record[0] != b'#' {
            changed += 1;
            if record.starts_with(b"2 ") {
                records.next();
            } // original name of a rename
        }
    }
    (head, branch, changed)
}

// Registry directory timestamps change on worktree add/remove. For a move,
// also check the linked .git identities. Ordinary commits and log appends do
// not invalidate the topology. Only cache successful discoveries.
type Stamp = Option<(u64, u64, i64, i64)>;
fn stamp(path: &Path) -> Stamp {
    fs::symlink_metadata(path)
        .ok()
        .map(|m| (m.dev(), m.ino(), m.mtime(), m.mtime_nsec()))
}

struct Layout {
    root: PathBuf,
    common: PathBuf,
    roots: Vec<PathBuf>,
    stamps: Vec<Stamp>,
}

impl Layout {
    fn valid(&self) -> bool {
        self.stamps[0] == stamp(&self.common.join("worktrees"))
            && self.stamps[1] == stamp(&self.root.join(".git"))
            && self
                .roots
                .iter()
                .zip(&self.stamps[2..])
                .all(|(p, s)| *s == stamp(&p.join(".git")))
    }
}

#[derive(Deserialize)]
struct Project {
    project: PathBuf,
    sessions: Vec<Session>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    id: String,
    directories: Vec<PathBuf>,
    rollout_path: Option<PathBuf>,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug, Default)]
#[serde(rename_all = "camelCase")]
enum MergeState {
    Merged,
    Pending,
    #[default]
    Unknown,
}

#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    root: PathBuf,
    branch: Option<String>,
    changed_files: Option<usize>,
    pending_commits: Option<usize>,
    merge_state: MergeState,
}

struct Comparison {
    head: String,
    refs: Vec<String>,
    snapshot: Snapshot,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Results {
    snapshots: Vec<Snapshot>,
    session_roots: HashMap<String, PathBuf>,
    watch_roots: HashSet<PathBuf>,
}

#[derive(Default)]
struct Scanner {
    live: history::Hints,
    layouts: HashMap<PathBuf, Layout>,
    rollouts: HashMap<PathBuf, history::Rollout>,
    comparisons: HashMap<PathBuf, Comparison>,
}

impl Scanner {
    fn scan(
        &mut self,
        projects: &[Project],
        events: Option<&[PathBuf]>,
        cancel: &dyn Fn() -> bool,
    ) -> GitResult<Results> {
        let mut results = Results::default();
        let mut active = HashSet::new();
        let mut files = HashSet::new();
        let mut inspected = HashSet::new();
        for request in projects {
            check(cancel)?;
            let project = &request.project;
            if request.sessions.is_empty() {
                continue;
            }
            let git = Git {
                dir: project,
                cancel,
            };
            active.insert(project.as_path());
            if !self.layouts.get(project).is_some_and(Layout::valid) {
                self.layouts.remove(project);
                let Ok(layout) = git.layout() else {
                    continue;
                };
                self.layouts.insert(project.clone(), layout);
            }
            let layout = &self.layouts[project];
            results.watch_roots.insert(layout.common.clone());
            results.watch_roots.insert(layout.root.clone());
            if layout.roots.is_empty() {
                continue;
            }

            let mut needed = HashSet::new();
            let mut resolved = HashMap::new();
            for session in &request.sessions {
                check(cancel)?;
                let mut hints = &[][..];
                if let Some(path) = &session.rollout_path {
                    if path.is_absolute() {
                        if let Some(dir) = path.parent() {
                            results.watch_roots.insert(dir.to_owned());
                        }
                        files.insert(path.as_path());
                        let cache = self.rollouts.entry(path.clone()).or_default();
                        hints = cache
                            .update(
                                path,
                                session.directories.first().map(PathBuf::as_path),
                                cancel,
                            )
                            .unwrap_or_default();
                    }
                }
                let mut first = None;
                for dir in session.directories.iter().chain(hints).rev() {
                    if !dir.is_absolute() {
                        continue;
                    }
                    let dir = resolved
                        .entry(dir.clone())
                        .or_insert_with(|| dir.canonicalize().unwrap_or_else(|_| dir.clone()));
                    if let Some(root) = layout.roots.iter().find(|r| dir.starts_with(r)) {
                        first.get_or_insert(root);
                        needed.insert(root);
                    }
                }
                if let Some(root) = first {
                    results
                        .session_roots
                        .insert(session.id.clone(), root.clone());
                }
            }
            let mut refs = None;
            for root in layout.roots.iter().filter(|root| needed.contains(root)) {
                check(cancel)?;
                if !inspected.insert(root.clone()) {
                    continue;
                }
                results.watch_roots.insert(root.clone());
                let old = self.comparisons.get(root);
                if let Some(previous) = old.filter(|_| {
                    events.is_some_and(|paths| {
                        !paths.contains(root)
                            && !paths.contains(&layout.common)
                            && !paths.contains(&layout.root)
                    })
                }) {
                    results.snapshots.push(previous.snapshot.clone());
                    continue;
                }
                let refs = refs.get_or_insert_with(|| git.refs().unwrap_or_default());
                match (Git { dir: root, cancel }).inspect(refs, old) {
                    Ok(comparison) => {
                        results.snapshots.push(comparison.snapshot.clone());
                        self.comparisons.insert(root.clone(), comparison);
                    }
                    Err(_) => {
                        self.comparisons.remove(root);
                        results.snapshots.push(Snapshot {
                            root: root.clone(),
                            ..Default::default()
                        });
                    }
                }
            }
        }
        check(cancel)?;
        self.layouts.retain(|p, _| active.contains(p.as_path()));
        self.rollouts.retain(|p, _| files.contains(p.as_path()));
        self.comparisons.retain(|p, _| inspected.contains(p));
        Ok(results)
    }
}
