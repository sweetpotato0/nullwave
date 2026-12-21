//! Read-only terminal identity and usage lookups. Keep statements short-lived
//! so neither Git nor reading a rollout pins a SQLite read transaction.
use super::{check, Git, GitResult};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

fn database(home: &Path) -> GitResult<Connection> {
    let path = fs::read_dir(home)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name
                .to_str()?
                .strip_prefix("state_")?
                .strip_suffix(".sqlite")?;
            if !version.bytes().all(|b| b.is_ascii_digit()) || !entry.file_type().ok()?.is_file() {
                return None;
            }
            Some((version.parse::<u64>().ok()?, entry.path()))
        })
        .max()
        .ok_or("未找到会话索引")?
        .1;
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_millis(100))?;
    Ok(db)
}

#[derive(Serialize, Default)]
pub(super) struct Identity {
    id: String,
    path: Option<PathBuf>,
    model: Option<String>,
    effort: Option<String>,
    total: Option<i64>,
    created: Option<i64>,
    updated: Option<i64>,
}

fn belongs(cwd: &Path, git: &Git<'_>, roots: &mut Option<Vec<PathBuf>>) -> bool {
    if !cwd.is_absolute() {
        return false;
    }
    let Ok(cwd) = cwd.canonicalize() else {
        return false;
    };
    cwd.starts_with(git.dir)
        || roots
            .get_or_insert_with(|| git.layout().map(|l| l.roots).unwrap_or_default())
            .iter()
            .any(|root| cwd.starts_with(root))
}

fn log_path(home: &Path, path: &Path, id: &str) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let path = path.canonicalize().ok()?;
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if !name.ends_with(&format!("{id}.jsonl")) || !path.is_file() {
        return None;
    }
    ["sessions", "archived_sessions"]
        .into_iter()
        .any(|dir| path.starts_with(home.join(dir)))
        .then_some(path)
}

pub(super) fn by_prefix(
    home: &Path,
    project: &Path,
    prefix: &str,
    metrics: bool,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Option<Identity>> {
    if !matches!(prefix.len(), 29 | 36)
        || !prefix.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Ok(None);
    }
    let home = home.canonicalize()?;
    let (cwd, mut identity) = {
        let db = database(&home)?;
        let sql = if metrics {
            "SELECT id,cwd,rollout_path,model,reasoning_effort,tokens_used,created_at,updated_at FROM threads WHERE id GLOB ? LIMIT 2"
        } else {
            "SELECT id,cwd FROM threads WHERE id GLOB ? LIMIT 2"
        };
        let mut stmt = db.prepare(sql)?;
        let mut rows = stmt.query([format!("{prefix}*")])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let id = row.get::<_, String>(0)?.to_ascii_lowercase();
        let cwd = row.get::<_, String>(1)?;
        let mut identity = Identity {
            id,
            ..Default::default()
        };
        if metrics {
            identity.path = row.get::<_, Option<String>>(2)?.map(PathBuf::from);
            identity.model = row.get(3)?;
            identity.effort = row.get(4)?;
            identity.total = row.get::<_, Option<i64>>(5)?.filter(|&n| n >= 0);
            identity.created = row.get(6)?;
            identity.updated = row.get(7)?;
        }
        // Reject collisions before checking project membership.
        if Uuid::parse_str(&identity.id).is_err() || rows.next()?.is_some() {
            return Ok(None);
        }
        (PathBuf::from(cwd), identity)
    };
    check(cancel)?;
    let project = project.canonicalize()?;
    if metrics {
        // Badge usage must belong to this precise project.
        if !cwd.is_absolute() || cwd.canonicalize()? != project {
            return Ok(None);
        }
        identity.path = identity
            .path
            .and_then(|p| log_path(&home, &p, &identity.id));
    } else if !belongs(
        &cwd,
        &Git {
            dir: &project,
            cancel,
        },
        &mut None,
    ) {
        return Ok(None);
    }
    Ok(Some(identity))
}

pub(super) fn latest(
    home: &Path,
    project: &Path,
    known: &HashSet<String>,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Option<String>> {
    if known.is_empty() {
        return Ok(None);
    }
    let candidates = {
        let db = database(&home.canonicalize()?)?;
        let mut stmt = db.prepare("SELECT id,cwd,updated_at FROM threads WHERE source='cli' AND archived=0 ORDER BY updated_at DESC LIMIT 50")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?.to_ascii_lowercase(),
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        rows.filter_map(Result::ok).collect::<Vec<_>>()
    };
    let project = project.canonicalize()?;
    let git = Git {
        dir: &project,
        cancel,
    };
    let mut roots = None;
    let mut newest = None;
    for (id, cwd, updated) in candidates {
        check(cancel)?;
        if newest.as_ref().is_some_and(|&(_, t)| t > updated) {
            break;
        }
        if known.contains(&id)
            && Uuid::parse_str(&id).is_ok()
            && belongs(Path::new(&cwd), &git, &mut roots)
        {
            if newest.is_some() {
                return Ok(None);
            }
            newest = Some((id, updated));
        }
    }
    Ok(newest.map(|(id, _)| id))
}

#[derive(Deserialize)]
struct ClaudeRow<'a> {
    #[serde(rename = "sessionId")]
    id: &'a str,
    cwd: PathBuf,
}

// Only a matching session and working directory may select --resume.
// Inspect at most the first 2 MiB of a matching file, off the UI actor.
pub(super) fn has_claude(
    home: &Path,
    project: &Path,
    id: &str,
    cancel: &dyn Fn() -> bool,
) -> GitResult<bool> {
    if Uuid::parse_str(id)?.to_string() != id {
        return Ok(false);
    }
    let project = project.canonicalize()?;
    let name = format!("{id}.jsonl");
    for dir in fs::read_dir(home.join("projects"))?.filter_map(Result::ok) {
        check(cancel)?;
        if !dir.file_type().is_ok_and(|ty| ty.is_dir()) {
            continue;
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.path().join(&name))
        else {
            continue;
        };
        if !file.metadata()?.is_file() {
            continue;
        }
        let mut reader = BufReader::new(file.take(2 * 1024 * 1024));
        let mut line = Vec::new();
        loop {
            line.clear();
            check(cancel)?;
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            if line.len() > 1024 * 1024 {
                continue;
            }
            if let Ok(row) = serde_json::from_slice::<ClaudeRow>(&line) {
                if row.id == id && row.cwd.is_absolute() {
                    return Ok(row.cwd.canonicalize()? == project);
                }
            }
        }
    }
    Ok(false)
}
