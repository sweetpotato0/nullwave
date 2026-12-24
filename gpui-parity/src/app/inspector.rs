//! Per-project inspector. The editor in the Files workspace is never reused
//! for a transient conversation preview.
use super::*;
mod sources;
mod status;
pub(super) use sources::{Parts, Reference, Target};
pub(super) use status::{Handoff, Usage};

#[derive(Default)]
pub(super) struct Inspector {
    pub owner: Option<Uuid>,
    pub sources: Option<Arc<Vec<Reference>>>,
    pub sources_open: bool,
    pub preview: Option<Preview>,
    pub show_preview: bool,
    pub changes: Option<Result<(usize, u64, u64), String>>,
    pub branch: String,
    pub root: PathBuf,
    sources_request: Revision,
    preview_request: Revision,
    usage_request: Revision,
}

pub(super) struct Preview {
    pub reference: Reference,
    pub document: Option<Arc<Document>>,
    pub problem: Option<String>,
    pub scroll: gpui::UniformListScrollHandle,
    pub reading: Option<gpui::ListState>,
}

impl Inspector {
    pub fn cancel(&mut self) {
        self.preview_request.cancel();
        self.sources_request.cancel();
        self.usage_request.cancel();
    }
    pub fn visible(&self, selected: Option<Uuid>) -> bool {
        self.owner.is_some()
            && self.owner == selected
            && (self.sources_open || self.preview.is_some())
    }
    pub fn select_owner(&mut self, id: Uuid, root: PathBuf) {
        if self.owner != Some(id) || self.root != root {
            *self = Self {
                owner: Some(id),
                root,
                ..Default::default()
            };
        }
    }
    pub fn close(&mut self, preview: bool) {
        if preview {
            self.preview_request.cancel();
            self.preview = None;
            self.show_preview = false;
        } else {
            self.sources_open = false;
            self.show_preview = self.preview.is_some();
        }
    }
}

pub(super) fn split(available: f32, fraction: f32, stacked: bool) -> (f32, f32) {
    let space = (available - 8.).max(0.);
    let (minimum, trailing) = if stacked {
        (280f32.min(space * 0.42), 240f32.min(space * 0.40))
    } else {
        (360f32.min(space * 0.44), 320f32.min(space * 0.40))
    };
    let leading = (space * fraction).clamp(minimum, space - trailing);
    (leading, space - leading)
}

impl NullwaveApp {
    pub(super) fn active_owner(&self) -> Option<(Uuid, Uuid)> {
        let p = self.project()?;
        Some((p.instance, p.active()?.id))
    }
    fn inspector_owner(&mut self) -> Option<(Uuid, Uuid)> {
        let p = self.project_mut()?;
        let slot = p.active()?;
        let id = slot.id;
        let root = slot.execution_root.as_ref().unwrap_or(&p.root).clone();
        p.inspector.select_owner(id, root);
        Some((p.instance, id))
    }
    pub(super) fn sync_inspector(&mut self, cx: &mut Context<Self>) {
        let Some(_) = self.inspector_owner() else {
            return;
        };
        let state = &self.project().unwrap().inspector;
        let reload = state
            .preview
            .as_ref()
            .filter(|v| {
                matches!(v.reference.target, Target::File(..))
                    && v.document.is_none()
                    && v.problem.is_none()
            })
            .map(|v| v.reference.clone());
        let usage_pending = state.usage_request.0.is_some();
        if state.sources_open {
            self.refresh_sources(cx);
        }
        if let Some(reference) = reload {
            self.open_reference(reference, cx);
        }
        if !usage_pending
            && self
                .chat()
                .is_some_and(|c| c.id.is_some() && c.disk_usage.is_none())
        {
            self.refresh_session_usage(cx);
        }
    }
    pub(super) fn load_summary(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.inspector_owner() else {
            self.panel = None;
            return;
        };
        self.refresh_sources(cx);
        let p = self.project_mut().unwrap();
        p.inspector.changes = None;
        p.inspector.branch = if p.inspector.root == p.root {
            p.branch.clone()
        } else {
            String::new()
        };
        let root = p.inspector.root.clone();
        let token = self.panel_revision.next();
        let check = token.clone();
        let worker = cx.background_spawn(async move {
            let cancel = || check.load(Ordering::Acquire);
            let stats = core_git::change_summary(&root, &cancel).map_err(|e| e.to_string());
            let branch = workbench_core::branch(&root, &cancel).unwrap_or_default();
            (stats, branch)
        });
        cx.spawn(async move |app, cx| {
            let (summary, branch) = worker.await;
            let _ = app.update(cx, |app, cx| {
                if app.panel == Some(Panel::Summary)
                    && app.active_owner() == Some(owner)
                    && app.panel_revision.accepts(&token)
                {
                    let p = app.project_mut().unwrap();
                    if p.inspector.root == p.root {
                        p.branch = branch.clone();
                    }
                    p.inspector.branch = branch;
                    p.inspector.changes = Some(summary);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn refresh_sources(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.inspector_owner() else {
            return;
        };
        let p = self.project_mut().unwrap();
        let root = p.inspector.root.clone();
        let token = p.inspector.sources_request.next();
        let prompts = p.active().unwrap().prompts();
        let check = token.clone();
        let task = cx.background_spawn(async move {
            sources::collect(&root, prompts, &|| check.load(Ordering::Acquire))
        });
        cx.spawn(async move |app, cx| {
            let sources = task.await;
            let _ = app.update(cx, |app, cx| {
                if app.active_owner() == Some(owner)
                    && let Some(p) = app.project_mut()
                    && p.inspector.sources_request.accepts(&token)
                {
                    p.inspector.sources = Some(Arc::new(sources));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn show_sources(&mut self, cx: &mut Context<Self>) {
        self.panel = None;
        self.panel_revision.cancel();
        if self.inspector_owner().is_none() {
            return;
        }
        let p = self.project_mut().unwrap();
        p.files = false;
        p.inspector.sources_open = true;
        p.inspector.show_preview = false;
        if p.inspector.sources.is_none() {
            self.refresh_sources(cx);
        }
        cx.notify();
    }
    pub(super) fn open_reference(&mut self, reference: Reference, cx: &mut Context<Self>) {
        if let Target::Image(image) = reference.target {
            self.show_gallery(vec![image].into(), 0, cx);
            return;
        }
        if let Target::Web(url) = &reference.target {
            cx.open_url(url);
            return;
        }
        let Some(owner) = self.inspector_owner() else {
            return;
        };
        self.panel = None;
        self.panel_revision.cancel();
        let p = self.project_mut().unwrap();
        p.files = false;
        let state = &mut p.inspector;
        state.preview_request.cancel();
        let target = reference.target.clone();
        state.show_preview = true;
        state.preview = Some(Preview {
            reference,
            document: None,
            problem: None,
            scroll: Default::default(),
            reading: None,
        });
        cx.notify();
        let Target::File(path, line) = target else {
            return;
        };
        let root = state.root.clone();
        let token = state.preview_request.next();
        let check = token.clone();
        let task = cx.background_spawn(async move {
            files::preview_cancellable(&root, &path, false, &|| check.load(Ordering::Acquire))
        });
        cx.spawn(async move |app, cx| {
            let document = task.await;
            let _ = app.update(cx, |app, cx| {
                if app.active_owner() != Some(owner) {
                    return;
                }
                let state = &mut app.project_mut().unwrap().inspector;
                if !state.preview_request.accepts(&token) {
                    return;
                }
                let Some(tab) = state.preview.as_mut() else {
                    return;
                };
                match document {
                    Ok(doc) => {
                        if let Some(n) = line {
                            tab.scroll.scroll_to_item(
                                n.saturating_sub(1).min(doc.starts.len().saturating_sub(1)),
                                gpui::ScrollStrategy::Center,
                            );
                        } else {
                            tab.reading = doc.reading_state();
                        }
                        tab.document = Some(Arc::new(doc));
                    }
                    Err(e) => tab.problem = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn inspect_link(&mut self, url: &str, relative: bool, cx: &mut Context<Self>) {
        if self.inspector_owner().is_none() {
            return;
        }
        let inspector = &self.project().unwrap().inspector;
        let doc = inspector
            .preview
            .as_ref()
            .filter(|_| relative)
            .and_then(|v| v.document.as_ref())
            .map(|v| v.path.as_path());
        match file_link::resolve(&inspector.root, doc, url) {
            Ok((path, line)) => {
                let title = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let detail = inspector.root.join(&path).display().to_string();
                self.open_reference(
                    Reference {
                        title,
                        detail,
                        target: Target::File(path, line),
                    },
                    cx,
                );
            }
            Err(e) => self.notice = e.to_string(),
        }
        cx.notify();
    }
    pub(super) fn choose_sources(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.active_owner() else {
            return;
        };
        self.panel = None;
        self.panel_revision.cancel();
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添加文件或图片".into()),
        });
        cx.spawn(async move |app, cx| {
            let Ok(Ok(Some(paths))) = request.await else {
                return;
            };
            let _ = app.update(cx, |app, cx| {
                if app.active_owner() != Some(owner) {
                    return;
                }
                let (images, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| {
                    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                        matches!(
                            s.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "gif" | "webp"
                        )
                    })
                });
                let Some(chat) = app.chat_mut() else { return };
                if files.len() > 64 || chat.images.len() + images.len() > 8 {
                    app.notice = "每次最多选择 64 个文件，草稿最多附加 8 张图片".into();
                } else if let Ok(refs) = files
                    .iter()
                    .map(|p| composer::reference(p))
                    .collect::<Result<Vec<_>>>()
                {
                    let refs = refs.join(" ");
                    if chat.draft.len() + refs.len() + 2 > 65536 {
                        app.notice = "文件引用超过草稿上限".into();
                    } else {
                        if !refs.is_empty() {
                            if !chat.draft.is_empty() && !chat.draft.ends_with(char::is_whitespace)
                            {
                                chat.draft.push(' ');
                            }
                            chat.draft.push_str(&refs);
                            chat.draft.push(' ');
                        }
                        app.project_mut().unwrap().files = false;
                        app.focus(Field::Composer);
                        app.selection = usize::MAX..usize::MAX;
                        app.add_images(images, cx);
                    }
                } else {
                    app.notice = "文件名无法插入草稿".into();
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_are_bound_to_a_single_project_and_slot() {
        let mut state = Inspector::default();
        let first = Uuid::new_v4();
        state.select_owner(first, "/a".into());
        state.sources_open = true;
        let ticket = state.sources_request.next();
        assert!(state.visible(Some(first)));
        state.select_owner(first, "/b".into());
        assert!(!state.visible(Some(first)));
        assert!(ticket.load(Ordering::Acquire));
        let ticket = state.preview_request.next();
        state.select_owner(Uuid::new_v4(), "/b".into());
        assert!(!state.preview_request.accepts(&ticket));
    }
    #[test]
    fn both_split_axes_preserve_the_trailing_minimum() {
        for stacked in [false, true] {
            for extent in [0., 210., 542., 1082., 1512.] {
                for f in [-1., 0.55, 4.] {
                    let (a, b) = split(extent, f, stacked);
                    assert!(a >= 0. && b >= 0. && (a + b - (extent - 8.).max(0.)).abs() < 0.01);
                    assert!(b + 0.01 >= (if stacked { 240f32 } else { 320. }).min((a + b) * 0.40));
                }
            }
        }
    }
    #[test]
    fn git_counts_use_tracked_lines_and_include_untracked_files() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let git = |args: &[&str]| {
            std::process::Command::new("/usr/bin/git")
                .current_dir(repo.path())
                .args(args)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .output()
        };
        assert!(git(&["init", "-q"])?.status.success());
        std::fs::write(repo.path().join("文档.md"), "one\ntwo\n")?;
        assert!(git(&["add", "--", "文档.md"])?.status.success());
        std::fs::write(repo.path().join("new"), "ignored lines\n")?;
        assert_eq!(
            core_git::change_summary(repo.path(), &|| false).unwrap(),
            (2, 2, 0)
        );
        assert!(core_git::change_summary(repo.path(), &|| true).is_err());
        Ok(())
    }
}
