use super::{history, terminal, Git, GitResult, Project, Scanner, OUTPUT_LIMIT};
use crate::search;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase")]
enum Request {
    Roots {
        project: PathBuf,
    },
    Branch {
        project: PathBuf,
    },
    Directories {
        command: history::Command,
        cwd: Option<PathBuf>,
    },
    LiveDirectories {
        command: Option<history::Command>,
        cwd: Option<String>,
        changes: Vec<String>,
    },
    Scan {
        projects: Vec<Project>,
        events: Option<Vec<PathBuf>>,
    },
    HistoryDirectories {
        directories: Vec<PathBuf>,
        candidates: Vec<Option<PathBuf>>,
    },
    SearchFiles {
        project: PathBuf,
        query: String,
    },
    SearchContent {
        project: PathBuf,
        query: String,
    },
    CodexThread {
        home: PathBuf,
        project: PathBuf,
        prefix: String,
        metrics: bool,
    },
    LatestCodex {
        home: PathBuf,
        project: PathBuf,
        known: HashSet<String>,
    },
    ClaudeTranscript {
        home: PathBuf,
        project: PathBuf,
        id: String,
    },
}

#[derive(Serialize)]
struct SearchHit {
    line: usize,
    text: String,
}

#[derive(Serialize)]
struct SearchGroup {
    path: String,
    hits: Vec<SearchHit>,
}

#[derive(Default, Serialize)]
struct SearchResults {
    groups: Vec<SearchGroup>,
    count: usize,
}

// Hits for each file arrive together. Preserve traversal order and avoid
// filtering the entire result set on every SwiftUI disclosure update.
fn search_content(
    project: PathBuf,
    query: &str,
    cancel: &dyn Fn() -> bool,
) -> GitResult<SearchResults> {
    let mut result = SearchResults::default();
    search::visit_content(
        &project.canonicalize()?,
        query,
        cancel,
        |path, line, text| {
            if result.groups.last().is_none_or(|group| group.path != path) {
                result.groups.push(SearchGroup {
                    path: path.to_owned(),
                    hits: Vec::new(),
                });
            }
            result.groups.last_mut().unwrap().hits.push(SearchHit {
                line,
                text: text.to_owned(),
            });
            result.count += 1;
        },
    )?;
    Ok(result)
}

// thread/list scopes history to exact project and worktree roots. Resolve
// aliases once per distinct path per page instead of once per row and root.
fn history_directories(
    directories: Vec<PathBuf>,
    candidates: Vec<Option<PathBuf>>,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<usize>> {
    let mut allowed = HashSet::new();
    for dir in directories {
        super::check(cancel)?;
        if dir.is_absolute() {
            if let Ok(root) = dir.canonicalize() {
                allowed.insert(root);
            }
        }
    }
    let mut seen = HashMap::new();
    let mut indices = Vec::new();
    for (index, path) in candidates.into_iter().enumerate() {
        super::check(cancel)?;
        let Some(path) = path.filter(|p| p.is_absolute()) else {
            continue;
        };
        if *seen
            .entry(path)
            .or_insert_with_key(|p| p.canonicalize().is_ok_and(|cwd| allowed.contains(&cwd)))
        {
            indices.push(index);
        }
    }
    Ok(indices)
}

fn execute(
    request: Request,
    cache: Option<&Mutex<Scanner>>,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    let result = match request {
        Request::SearchFiles { project, query } => serde_json::to_vec(&search::matched_paths(
            &project.canonicalize()?,
            &query,
            cancel,
        )?)?,
        Request::SearchContent { project, query } => {
            serde_json::to_vec(&search_content(project, &query, cancel)?)?
        }
        Request::HistoryDirectories {
            directories,
            candidates,
        } => serde_json::to_vec(&history_directories(directories, candidates, cancel)?)?,
        Request::CodexThread {
            home,
            project,
            prefix,
            metrics,
        } => serde_json::to_vec(&terminal::by_prefix(
            &home, &project, &prefix, metrics, cancel,
        )?)?,
        Request::LatestCodex {
            home,
            project,
            known,
        } => serde_json::to_vec(&terminal::latest(&home, &project, &known, cancel)?)?,
        Request::ClaudeTranscript { home, project, id } => {
            serde_json::to_vec(&terminal::has_claude(&home, &project, &id, cancel)?)?
        }
        Request::Roots { project } => serde_json::to_vec(
            &Git {
                dir: &project,
                cancel,
            }
            .layout()?
            .roots,
        )?,
        Request::Branch { project } => serde_json::to_vec(
            &Git {
                dir: &project,
                cancel,
            }
            .branch()?,
        )?,
        Request::Directories { command, cwd } => {
            serde_json::to_vec(&history::directories(&command, cwd.as_deref()))?
        }
        Request::LiveDirectories {
            command,
            cwd,
            changes,
        } => {
            let mut cache = cache
                .ok_or("缺少会话缓存")?
                .lock()
                .map_err(|_| "会话缓存不可用")?;
            serde_json::to_vec(&cache.live.record(command, cwd.as_deref(), &changes))?
        }
        Request::Scan { projects, events } => {
            let mut cache = cache
                .ok_or("缺少 Worktree 缓存")?
                .lock()
                .map_err(|_| "Worktree 缓存不可用")?;
            let result = cache.scan(&projects, events.as_deref(), cancel)?;
            serde_json::to_vec(&result)?
        }
    };
    if result.len() > OUTPUT_LIMIT {
        return Err("项目查询结果过长。".into());
    }
    Ok(result)
}

#[no_mangle]
pub extern "C" fn nw_scanner_create() -> *mut c_void {
    Box::into_raw(Box::new(Mutex::new(Scanner::default()))).cast()
}

/// # Safety
/// Release a scanner exactly once after its final request has returned.
#[no_mangle]
pub unsafe extern "C" fn nw_scanner_free(cache: *mut c_void) {
    if !cache.is_null() {
        drop(unsafe { Box::from_raw(cache.cast::<Mutex<Scanner>>()) });
    }
}

/// # Safety
/// See WorkbenchCore.h. Input and optional scanner must remain live for the
/// duration of the call. The receiver synchronously copies the borrowed JSON.
#[no_mangle]
pub unsafe extern "C" fn nw_project_query(
    cache: *mut c_void,
    data: *const u8,
    len: usize,
    cancelled: extern "C" fn() -> bool,
    context: *mut c_void,
    receive: extern "C" fn(*mut c_void, *const u8, usize),
) -> bool {
    if data.is_null() || len > OUTPUT_LIMIT || cancelled() {
        return false;
    }
    let input = unsafe { std::slice::from_raw_parts(data, len) };
    let scanner = unsafe { cache.cast::<Mutex<Scanner>>().as_ref() };
    let Ok(request) = serde_json::from_slice(input) else {
        return false;
    };
    let output = match execute(request, scanner, &|| cancelled()) {
        Ok(output) => output,
        Err(error) => {
            let message = error.to_string();
            if message.len() <= 65536 {
                receive(context, message.as_ptr(), message.len());
            }
            return false;
        }
    };
    receive(context, output.as_ptr(), output.len());
    true
}
