//! Project-local GitLens sheets. Selecting a different revision, file or project
//! invalidates the outstanding Git operation without disturbing the source tab.
use super::*;
use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path};

#[derive(Clone)]
pub(super) struct Edge {
    pub from: usize,
    pub to: usize,
    pub color: usize,
}
#[derive(Clone)]
pub(super) struct Track {
    pub lane: usize,
    pub color: usize,
    pub incoming: Vec<Edge>,
    pub outgoing: Vec<Edge>,
}

pub(super) fn topology(commits: &[GitCommit]) -> Vec<Track> {
    let mut tracks: Vec<(&str, usize)> = vec![];
    let mut next = 0;
    let mut rows = Vec::with_capacity(commits.len());
    for commit in commits {
        let before = tracks.clone();
        let lane = tracks
            .iter()
            .position(|t| t.0 == commit.hash)
            .unwrap_or_else(|| {
                tracks.push((&commit.hash, next));
                next += 1;
                tracks.len() - 1
            });
        let color = tracks.remove(lane).1;
        let incoming = before
            .iter()
            .enumerate()
            .map(|(i, t)| Edge {
                from: i,
                to: i,
                color: t.1,
            })
            .collect();
        let mut outgoing = vec![];
        // Bound lanes for very wide graphs and pathological octopus merges.
        for (i, hash) in commit.parents.split_ascii_whitespace().take(64).enumerate() {
            if tracks.len() >= 64 || tracks.iter().any(|t| t.0 == hash) {
                continue;
            }
            if i == 0 {
                tracks.insert(lane.min(tracks.len()), (hash, color));
            } else {
                tracks.push((hash, next));
                next += 1;
            }
        }
        for (from, t) in before.iter().enumerate().filter(|(i, _)| *i != lane) {
            if let Some(to) = tracks.iter().position(|item| item.0 == t.0) {
                outgoing.push(Edge {
                    from,
                    to,
                    color: t.1,
                });
            }
        }
        for hash in commit.parents.split_ascii_whitespace().take(64) {
            if let Some(to) = tracks.iter().position(|item| item.0 == hash) {
                outgoing.push(Edge {
                    from: lane,
                    to,
                    color: tracks[to].1,
                });
            }
        }
        rows.push(Track {
            lane,
            color,
            incoming,
            outgoing,
        });
    }
    rows
}

#[derive(Default)]
pub(super) struct Lens {
    pub tracks: Arc<Vec<Track>>,
    pub files: Arc<Vec<(String, PathBuf)>>,
    pub selected: Option<usize>,
    pub file: Option<usize>,
    pub query: String,
    pub selection: Option<(usize, usize)>,
    pub prior: GitLensView,
    pub comparison: Option<Arc<Document>>,
    pub comparison_scroll: gpui::UniformListScrollHandle,
    pub graph_width: usize,
    pub refresh_selection: Option<String>,
    pub snapshot: Option<Arc<Document>>,
    pub show_snapshot: bool,
    pub loading: bool,
    pub left: f32,
    pub middle: f32,
    pub drag_start: (f32, f32),
    pub scroll: gpui::UniformListScrollHandle,
    pub file_scroll: gpui::UniformListScrollHandle,
    pub content_scroll: gpui::UniformListScrollHandle,
    pub request: Revision,
}
impl Lens {
    pub fn widths(&self, w: f32) -> (f32, f32) {
        let left = if self.left == 0. { 260. } else { self.left }.clamp(220., (w - 480.).max(220.));
        let middle = if self.middle == 0. { 250. } else { self.middle }
            .clamp(180., (w - left - 300.).max(180.));
        (left, middle)
    }
    pub fn begin_resize(&mut self, commits: bool, w: f32, pointer: f32) {
        let (left, middle) = self.widths(w);
        self.drag_start = (pointer, if commits { left } else { middle });
    }
    pub fn resize(&mut self, commits: bool, w: f32, pointer: f32) {
        let (left, middle) = self.widths(w);
        let width = self.drag_start.1 + (pointer - self.drag_start.0);
        if commits {
            // Leave the diff visible even if a previous drag widened the file list.
            let limit = (w - middle - 360.)
                .max(self.drag_start.1)
                .min(w - middle - 300.);
            self.left = width.clamp(220., limit.max(220.));
        } else {
            self.middle = width.clamp(180., (w - left - 300.).max(180.));
        }
    }
    pub fn invalidate_comparison(&mut self) {
        self.request.cancel();
        self.comparison = None;
        self.selection = None;
        self.loading = false;
    }
}
impl Browser {
    pub fn close_lens(&mut self) {
        self.blame_popup = None;
        self.gitlens_view = GitLensView::None;
        self.gitlens_commits = Arc::default();
        self.gitlens_document = None;
        self.gitlens_problem.clear();
        self.gitlens_base.clear();
        self.gitlens_head.clear();
        self.lens = Lens::default();
    }
    pub fn copy_lens_selection(&self) -> Option<String> {
        let doc = self.lens_content()?;
        let (a, b) = self.lens.selection?;
        let from = *doc.starts.get(a.min(b))?;
        let to = doc
            .starts
            .get(a.max(b) + 1)
            .copied()
            .unwrap_or(doc.text.len());
        Some(doc.text[from..to].to_owned())
    }
    pub fn selected_commit(&self) -> Option<&GitCommit> {
        self.gitlens_commits.get(self.lens.selected?)
    }
    pub fn lens_content(&self) -> Option<&Arc<Document>> {
        match self.gitlens_view {
            GitLensView::Compare => self.lens.comparison.as_ref(),
            GitLensView::History if self.lens.show_snapshot => self.lens.snapshot.as_ref(),
            _ => self.gitlens_document.as_ref(),
        }
    }
}
pub(super) fn sheet_size(view: GitLensView, w: f32, h: f32) -> (f32, f32) {
    let (width, height): (f32, f32) = match view {
        GitLensView::Graph => (980., 640.),
        GitLensView::History => (720., 480.),
        _ => (780., 520.),
    };
    (width.min((w - 24.).max(1.)), height.min((h - 32.).max(1.)))
}
pub(super) fn date(text: &str, short: bool) -> String {
    text.parse::<i64>()
        .ok()
        .and_then(|s| jiff::Timestamp::from_second(s).ok())
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime(if short { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M" })
                .to_string()
        })
        .unwrap_or_default()
}
fn changed_paths(bytes: &[u8]) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    if bytes.is_empty() {
        return Ok(out);
    }
    let mut fields = bytes
        .strip_suffix(&[0])
        .ok_or_else(|| anyhow::anyhow!("提交文件列表不完整"))?
        .split(|&b| b == 0);
    while let Some(status) = fields.next() {
        ensure!(
            status.len() == 1 && status[0].is_ascii_uppercase() && out.len() < 32768,
            "提交文件列表无效或过长"
        );
        let path = PathBuf::from(OsStr::from_bytes(
            fields
                .next()
                .ok_or_else(|| anyhow::anyhow!("提交文件路径缺失"))?,
        ));
        files::validate(&path)?;
        out.push((String::from_utf8_lossy(status).into_owned(), path));
    }
    Ok(out)
}
enum Job {
    List { graph: bool, path: Option<PathBuf> },
    Inspect { hash: String, path: Option<PathBuf> },
    File { hash: String, path: PathBuf },
    Compare { base: String, head: String },
}
enum Loaded {
    Commits(Vec<GitCommit>, Vec<Track>),
    Detail {
        document: Document,
        snapshot: Option<Document>,
        files: Vec<(String, PathBuf)>,
    },
    Diff(Document),
}
fn git<T>(result: core_git::GitResult<T>) -> Result<T> {
    result.map_err(|e| anyhow::anyhow!("{e}"))
}
fn document(bytes: Vec<u8>) -> Document {
    Document::new(
        PathBuf::new(),
        true,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}
impl Job {
    fn load(self, root: &Path, cancel: &dyn Fn() -> bool) -> Result<Loaded> {
        ensure!(!cancel(), "已取消");
        Ok(match self {
            Job::List { graph, path } => {
                let bytes = if graph {
                    git(core_git::graph_cancellable(root, cancel))?
                } else {
                    git(core_git::history_cancellable(
                        root,
                        path.as_deref()
                            .ok_or_else(|| anyhow::anyhow!("未选择文件"))?,
                        cancel,
                    ))?
                };
                let rows = parse_gitlens_commits(&bytes, graph)?;
                let tracks = if graph { topology(&rows) } else { vec![] };
                Loaded::Commits(rows, tracks)
            }
            Job::Inspect {
                hash,
                path: Some(path),
            } => {
                let detail = git(core_git::commit_diff_cancellable(root, &hash, None, cancel))?;
                let snapshot = core_git::snapshot_cancellable(root, &hash, &path, cancel)
                    .ok()
                    .map(document);
                Loaded::Detail {
                    document: document(detail),
                    snapshot,
                    files: vec![],
                }
            }
            Job::Inspect { hash, path: None } => {
                let files = changed_paths(&git(core_git::changed_files_cancellable(
                    root, &hash, cancel,
                ))?)?;
                let path = files.first().map(|(_, p)| p.as_path());
                let detail = git(core_git::commit_diff_cancellable(root, &hash, path, cancel))?;
                Loaded::Detail {
                    document: document(detail),
                    snapshot: None,
                    files,
                }
            }
            Job::File { hash, path } => Loaded::Diff(document(git(
                core_git::commit_diff_cancellable(root, &hash, Some(&path), cancel),
            )?)),
            Job::Compare { base, head } => Loaded::Diff(document(git(
                core_git::compare_cancellable(root, &base, &head, None, cancel),
            )?)),
        })
    }
}

impl NullwaveApp {
    pub(super) fn lens_open(&self) -> bool {
        self.project()
            .is_some_and(|p| p.files && p.browser.gitlens_view != GitLensView::None)
    }
    pub(super) fn dismiss_lens(&mut self) {
        if let Some(p) = self.project_mut() {
            let b = &mut p.browser;
            if b.gitlens_view == GitLensView::Compare {
                b.lens.invalidate_comparison();
                b.gitlens_view = b.lens.prior;
                b.lens.selection = None;
                b.gitlens_problem.clear();
            } else {
                b.close_lens();
            }
        }
        self.drag = None;
        self.focus(Field::None);
    }
    pub(super) fn load_blame(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut().filter(|p| p.files) else {
            return;
        };
        let b = &mut p.browser;
        let Some(doc) = b
            .document
            .as_ref()
            .filter(|d| !d.diff && !d.is_library() && d.image.is_none())
        else {
            return;
        };
        if b.blame.is_some()
            || b.blaming.0.is_some()
            || !store::flag("nullwave.plugin.gitLens.enabled", false)
            || !store::flag("nullwave.plugin.gitLens.blame", true)
        {
            return;
        }
        let token = b.blaming.next();
        let cancel = token.clone();
        let owner = p.instance;
        let root = p.root.clone();
        let path = doc.path.clone();
        let file = Arc::downgrade(doc);
        let task = cx.background_spawn(async move {
            core_git::blame_cancellable(&root, &path, &|| cancel.load(Ordering::Acquire))
                .ok()
                .filter(|_| !cancel.load(Ordering::Acquire))
                .map(|bytes| Arc::new(parse_git_blame(&bytes)))
        });
        cx.spawn(async move |this, cx| {
            let lines = task.await;
            let _ = this.update(cx, |a, cx| {
                let Some(p) = a.project_mut().filter(|p| p.instance == owner && p.files) else {
                    return;
                };
                let b = &mut p.browser;
                if b.blaming.accepts(&token) {
                    b.blaming.cancel();
                    if b.document
                        .as_ref()
                        .is_some_and(|d| std::sync::Weak::ptr_eq(&Arc::downgrade(d), &file))
                    {
                        b.blame = lines;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    fn load_lens(&mut self, job: Job, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        let owner = p.instance;
        let root = p.root.clone();
        let b = &mut p.browser;
        b.gitlens_problem.clear();
        b.lens.selection = None;
        if b.gitlens_view == GitLensView::Compare {
            b.lens.comparison = None;
            b.lens.comparison_scroll = Default::default();
        } else {
            b.gitlens_document = None;
            b.lens.content_scroll = Default::default();
        }
        b.lens.loading = true;
        let token = b.lens.request.next();
        let cancel = token.clone();
        let task =
            cx.background_spawn(async move { job.load(&root, &|| cancel.load(Ordering::Acquire)) });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |a, cx| {
                let Some(p) = a.project_mut().filter(|p| {
                    p.instance == owner && p.files && p.browser.lens.request.accepts(&token)
                }) else {
                    return;
                };
                let b = &mut p.browser;
                b.lens.loading = false;
                match loaded {
                    Ok(Loaded::Commits(rows, tracks)) => {
                        b.lens.graph_width = tracks
                            .iter()
                            .map(|t| {
                                t.incoming
                                    .len()
                                    .max(t.lane + 1)
                                    .max(t.outgoing.iter().map(|e| e.to + 1).max().unwrap_or(0))
                            })
                            .max()
                            .unwrap_or(1);
                        b.lens.tracks = Arc::new(tracks);
                        b.gitlens_commits = Arc::new(rows);
                        if !b.gitlens_commits.is_empty() {
                            let index = b
                                .lens
                                .refresh_selection
                                .take()
                                .and_then(|hash| {
                                    b.gitlens_commits.iter().position(|c| c.hash == hash)
                                })
                                .unwrap_or(0);
                            b.lens
                                .scroll
                                .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
                            a.gitlens_commit_diff(index, cx);
                        }
                    }
                    Ok(Loaded::Detail {
                        document,
                        snapshot,
                        files,
                    }) => {
                        b.gitlens_document = Some(Arc::new(document));
                        b.lens.snapshot = snapshot.map(Arc::new);
                        b.lens.file = (!files.is_empty()).then_some(0);
                        b.lens.files = Arc::new(files);
                    }
                    Ok(Loaded::Diff(d)) if b.gitlens_view == GitLensView::Compare => {
                        b.lens.comparison = Some(Arc::new(d))
                    }
                    Ok(Loaded::Diff(d)) => b.gitlens_document = Some(Arc::new(d)),
                    Err(e) => b.gitlens_problem = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn gitlens_history(&mut self, graph: bool, cx: &mut Context<Self>) {
        let key = if graph { "graph" } else { "history" };
        if !store::flag("nullwave.plugin.gitLens.enabled", false)
            || !store::flag(&format!("nullwave.plugin.gitLens.{key}"), true)
        {
            self.notice = "GitLens 功能已停用".into();
            return;
        }
        let Some(p) = self.project_mut().filter(|p| p.files) else {
            return;
        };
        let b = &mut p.browser;
        let path = b
            .document
            .as_ref()
            .filter(|d| !d.is_library())
            .map(|doc| doc.path.clone());
        if !graph && path.is_none() {
            self.notice = "先打开一个文件再查看提交历史".into();
            return;
        }
        if graph && b.gitlens_view == GitLensView::Graph {
            b.lens.refresh_selection = b.selected_commit().map(|c| c.hash.clone());
        } else {
            b.close_lens();
        }
        b.gitlens_view = if graph {
            GitLensView::Graph
        } else {
            GitLensView::History
        };
        b.gitlens_commits = Arc::default();
        b.lens.selected = None;
        b.lens.snapshot = None;
        b.lens.show_snapshot = false;
        b.lens.files = Arc::default();
        b.lens.scroll = Default::default();
        self.focus(Field::None);
        self.load_lens(Job::List { graph, path }, cx);
    }
    pub(super) fn gitlens_commit_diff(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else {
            return;
        };
        let b = &mut p.browser;
        let Some(c) = b.gitlens_commits.get(index) else {
            return;
        };
        let hash = c.hash.clone();
        let path = match b.gitlens_view {
            GitLensView::Graph => None,
            GitLensView::History => b.document.as_ref().map(|d| d.path.clone()),
            _ => return,
        };
        b.lens.selected = Some(index);
        b.lens.snapshot = None;
        b.lens.files = Arc::default();
        b.lens.file = None;
        b.lens.file_scroll = Default::default();
        self.load_lens(Job::Inspect { hash, path }, cx);
    }
    pub(super) fn gitlens_file(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        let Some(c) = b.lens.selected.and_then(|i| b.gitlens_commits.get(i)) else {
            return;
        };
        let Some((_, path)) = b.lens.files.get(index) else {
            return;
        };
        b.lens.file = Some(index);
        let job = Job::File {
            hash: c.hash.clone(),
            path: path.clone(),
        };
        self.load_lens(job, cx);
    }
    pub(super) fn gitlens_compare(&mut self, cx: &mut Context<Self>) {
        if !store::flag("nullwave.plugin.gitLens.enabled", false)
            || !store::flag("nullwave.plugin.gitLens.compare", true)
        {
            self.notice = "GitLens 提交比较已停用".into();
            return;
        }
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        let Some(commit) = b.selected_commit() else {
            return;
        };
        if b.lens.loading || b.gitlens_view == GitLensView::Compare {
            return;
        }
        b.gitlens_base = commit.hash.clone();
        b.lens.prior = b.gitlens_view;
        b.gitlens_head = "HEAD".into();
        b.gitlens_view = GitLensView::Compare;
        self.focus(Field::GitLensHead);
        self.gitlens_compare_run(cx);
    }
    pub(super) fn gitlens_compare_run(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        if b.gitlens_view != GitLensView::Compare {
            return;
        }
        let base = b.gitlens_base.trim().to_owned();
        let head = b.gitlens_head.trim().to_owned();
        if base.is_empty() || head.is_empty() {
            b.lens.invalidate_comparison();
            b.gitlens_problem = "请填写两个提交引用".into();
            return;
        }
        self.load_lens(Job::Compare { base, head }, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_drag_respects_the_grab_point_and_preserves_the_diff() {
        let mut lens = Lens::default();
        lens.begin_resize(false, 980., 507.);
        lens.resize(false, 980., 507.);
        assert_eq!(lens.widths(980.), (260., 250.));
        lens.resize(false, 980., 527.);
        assert_eq!(lens.widths(980.), (260., 270.));
        lens.begin_resize(true, 980., 262.);
        lens.resize(true, 980., 650.);
        assert_eq!(lens.widths(980.), (350., 270.));
        assert_eq!(lens.widths(700.), (220., 180.));
        lens.begin_resize(false, 980., 619.);
        lens.resize(false, 980., 920.);
        assert_eq!(lens.widths(980.), (350., 330.));
    }
    #[test]
    fn changed_paths_keep_raw_names_and_reject_traversal() {
        let rows = changed_paths(b"M\0folder/a\nb\0A\0\xff\0").unwrap();
        assert_eq!(rows[1].1.as_os_str().as_bytes(), b"\xff");
        assert!(changed_paths(b"M\0../escape\0").is_err());
        assert!(changed_paths(b"M\0no-end").is_err());
    }
    #[test]
    fn branch_tracks_converge_on_shared_parent() {
        let commits = [
            ("merge", "left right"),
            ("left", "base"),
            ("right", "base"),
            ("base", ""),
        ]
        .map(|(h, p)| GitCommit {
            hash: h.into(),
            parents: p.into(),
            author: String::new(),
            timestamp: String::new(),
            summary: String::new(),
            decorations: String::new(),
        });
        let rows = topology(&commits);
        assert_eq!(rows[0].outgoing.len(), 2);
        assert_eq!(rows[2].lane, 1);
        assert!(rows[2].outgoing.iter().any(|e| e.from == 1 && e.to == 0));
        assert_eq!(rows[3].incoming.len(), 1);
        assert!(rows[3].outgoing.is_empty());
    }
}
