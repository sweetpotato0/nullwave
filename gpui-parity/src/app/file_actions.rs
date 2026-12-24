use super::*;
use gpui::Focusable;
use std::{ops::Range, path::Path};
use workbench_core::formatter::format_text;

#[derive(Clone)]
pub(super) enum Pending {
    CloseWindow,
    ClosePane,
    Preview(PathBuf, Option<usize>, Option<usize>, Option<String>),
    Link(PathBuf, Option<usize>, Option<usize>),
    List(Source),
    Reference(PathBuf),
}

#[derive(Default)]
pub(super) struct Find {
    pub visible: bool,
    pub query: String,
    pub case_sensitive: bool,
    pub whole: bool,
    pub regex: bool,
    pub index: usize,
    pub hits: Vec<Range<usize>>,
    pub invalid: bool,
    pub requested_line: Option<usize>,
    revision: Revision,
    snapshot: Option<Arc<str>>,
}

fn matches(
    text: &str,
    query: &str,
    case: bool,
    whole: bool,
    regex: bool,
    cancel: &AtomicBool,
) -> Result<Vec<Range<usize>>> {
    if query.is_empty() {
        return Ok(vec![]);
    }
    let pattern = if regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    let expression = regex::RegexBuilder::new(&pattern)
        .case_insensitive(!case)
        .size_limit(1024 * 1024)
        .dfa_size_limit(1024 * 1024)
        .build()?;
    let is_word = |c: char| c == '_' || c.is_alphanumeric();
    let mut hits = Vec::new();
    for m in expression.find_iter(text) {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        if m.is_empty()
            || (whole
                && (text[..m.start()].chars().next_back().is_some_and(is_word)
                    || text[m.end()..].chars().next().is_some_and(is_word)))
        {
            continue;
        }
        hits.push(m.range());
        if hits.len() == 10_000 {
            break;
        }
    }
    Ok(hits)
}

fn utf16_selection(text: &str, hit: Range<usize>) -> (usize, usize) {
    let start = text[..hit.start].encode_utf16().count();
    let length = text[hit].encode_utf16().count();
    (start, length)
}

fn match_index_on_line(starts: &[usize], hits: &[Range<usize>], line: usize) -> Option<usize> {
    hits.iter().position(|hit| {
        starts
            .partition_point(|start| *start <= hit.start)
            .saturating_sub(1)
            + 1
            == line
    })
}

impl Browser {
    fn reader(&self) -> Option<&Arc<markdown::Reading>> {
        if self.markdown_source || self.editor.is_some() {
            return None;
        }
        self.document.as_ref()?.reading.as_ref()
    }
    pub fn shown(&self) -> Option<&Arc<Document>> {
        self.document.as_ref()
    }
    fn reveal_match(&mut self, step: isize) {
        let f = &mut self.find;
        if f.hits.is_empty() {
            return;
        }
        f.index = (f.index as isize + step).rem_euclid(f.hits.len() as isize) as usize;
        let hit = f.hits[f.index].clone();
        let Some(text) = &f.snapshot else { return };
        if let Some(editor) = &self.editor {
            if editor.value() == text.as_ref() {
                let (start, length) = utf16_selection(text, hit);
                editor.select(start, length);
            }
        } else if let Some(reader) = self.reader() {
            let index = reader.index(hit.start);
            self.line = Some(reader.lines[index].source);
            self.column = None;
            if let Some(state) = &self.reading_view {
                state.scroll_to_reveal_item(index);
            }
        } else if let Some(doc) = &self.document {
            let i = doc
                .starts
                .partition_point(|start| *start <= hit.start)
                .saturating_sub(1);
            self.line = Some(i + 1);
            self.column = None;
            self.scroll.scroll_to_item(i, gpui::ScrollStrategy::Center);
            if let Some(wrapped) = &self.wrapped {
                wrapped.scroll_to(gpui::ListOffset {
                    item_ix: i,
                    offset_in_item: px(0.),
                });
            }
        }
    }
}

impl NullwaveApp {
    pub(super) fn set_language_server_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.language_server.enabled() == enabled {
            return;
        }
        store::set_flag(lsp::PREFERENCE, enabled);
        self.language_server.set_enabled(enabled);
        if !enabled && let Some(project) = self.project_mut() {
            project.browser.navigation.cancel();
        }
        cx.notify();
    }

    pub(super) fn activate_language_server(
        &mut self,
        root: &Path,
        language: lsp::Language,
        cx: &mut Context<Self>,
    ) {
        let Some((generation, events)) = self.language_server.activate(root, language) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Ok(status) = events.recv().await {
                let terminal = matches!(status, lsp::Status::Failed(_));
                let keep_watching = this
                    .update(cx, |app, cx| {
                        if !app.language_server.apply_status(generation, status.clone()) {
                            return false;
                        }
                        if let lsp::Status::Failed(error) = &status {
                            app.notice = error.clone();
                        }
                        cx.notify();
                        !terminal
                    })
                    .unwrap_or(false);
                if !keep_watching {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn go_to_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project().filter(|project| project.files) else {
            return;
        };
        let Some(document) = project.browser.document.clone() else {
            self.notice = "请先在文件浏览器中打开 Rust、Go 或 Python 源文件".into();
            cx.notify();
            return;
        };
        let Some(language) = lsp::Language::for_path(&document.path).filter(|_| !document.diff)
        else {
            self.notice = "代码跳转支持 Rust、Go 和 Python 源文件".into();
            cx.notify();
            return;
        };
        let root = project.root.clone();
        let instance = project.instance;
        let source_path = document.path.clone();
        let draft = project.browser.editor.as_ref().map(Editor::value);
        let text = draft.clone().unwrap_or_else(|| document.text.to_string());
        let (line, character) = if let Some(editor) = &project.browser.editor {
            let (line, character) =
                lsp::position_at_utf16_offset(&text, editor.selection_location());
            (line.saturating_add(1), character)
        } else {
            let line = project
                .browser
                .line
                .unwrap_or(1)
                .min(document.starts.len().max(1));
            let source_line = document.line(line.saturating_sub(1));
            let character = project.browser.column.map_or_else(
                || {
                    source_line
                        .char_indices()
                        .find(|(_, character)| !character.is_whitespace())
                        .map_or(0, |(byte, _)| source_line[..byte].encode_utf16().count())
                },
                |column| column.saturating_sub(1),
            );
            (line, character)
        };
        if !self.language_server.enabled() {
            self.notice = "请在设置的插件页面启用语言服务器".into();
            cx.notify();
            return;
        }
        self.activate_language_server(&root, language, cx);
        let receiver =
            match self
                .language_server
                .definition(source_path.clone(), text, line, character)
            {
                Ok(receiver) => receiver,
                Err(error) => {
                    self.notice = error;
                    cx.notify();
                    return;
                }
            };
        let token = self
            .project_mut()
            .expect("project checked above")
            .browser
            .navigation
            .next();
        self.notice = "正在查找定义…".into();
        let project_document = document;
        cx.spawn_in(window, async move |this, cx| {
            let result = receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err("语言服务器请求已取消".into()));
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(index) = app
                    .projects
                    .iter()
                    .position(|project| project.instance == instance)
                else {
                    return;
                };
                let project = &app.projects[index];
                if app.current != Some(index)
                    || !project.files
                    || !project.browser.navigation.accepts(&token)
                    || !project
                        .browser
                        .document
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &project_document))
                    || project.browser.editor.as_ref().map(Editor::value) != draft
                {
                    return;
                }
                match result {
                    Ok(Some(definition)) => app.perform_pending(
                        Pending::Link(
                            definition.path,
                            Some(definition.line),
                            Some(definition.character),
                        ),
                        window,
                        cx,
                    ),
                    Ok(None) => {
                        app.notice = "未找到定义，或项目索引仍在加载。请稍后重试".into()
                    }
                    Err(error) => app.notice = error,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn open_file_window(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let root = p.root.clone();
        if let Some(handle) = self.file_windows.get(&root)
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let bounds = Bounds::centered(None, size(px(1040.), px(720.)), cx);
        let title = format!("文件 · {}", p.name);
        let project = root.clone();
        let parent = cx.weak_entity();
        let task = cx.open_window(
            WindowOptions {
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(680.), px(420.))),
                use_display_p3: false,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let mut app = Self::empty(window, cx);
                    app.files_only = true;
                    app.file_owner = Some(parent);
                    app.font_size = store::number("oneFontSize", 18.).clamp(10., 26.);
                    app.typography = typography::Typography::load();
                    let mut p = Project::new(project);
                    p.files = true;
                    app.projects.push(p);
                    app.current = Some(0);
                    app.branch(0, cx);
                    app.list(Source::Root, cx);
                    let weak = cx.weak_entity();
                    window.on_window_should_close(cx, move |_window, cx| {
                        weak.update_in(cx, |app, window, cx| {
                            if app.project().is_some_and(|p| p.browser.dirty()) {
                                app.request_file_action(Pending::CloseWindow, window, cx);
                                false
                            } else {
                                true
                            }
                        })
                        .unwrap_or(true)
                    });
                    app
                })
            },
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(handle) => {
                        app.file_windows.insert(root, handle);
                    }
                    Err(e) => app.notice = format!("无法打开文件窗口 · {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn perform_pending(
        &mut self,
        pending: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pending {
            Pending::CloseWindow => window.remove_window(),
            Pending::ClosePane => self.act(Action::Files, cx),
            Pending::Preview(path, line, column, query) => {
                self.preview(path, line, column, query, cx)
            }
            Pending::Link(path, line, column) => {
                self.focus(Field::None);
                if let Some(project) = self.project_mut() {
                    project.files = true;
                    let b = &mut project.browser;
                    b.quick_open = false;
                    b.query.clear();
                    b.collapsed = false;
                    b.tree.hidden |= path.iter().any(|s| s.to_string_lossy().starts_with('.'));
                    b.tree.expanded.extend(
                        path.ancestors()
                            .skip(1)
                            .filter(|d| !d.as_os_str().is_empty())
                            .map(PathBuf::from),
                    );
                    b.reveal = Some(path.clone());
                }
                self.list(Source::Root, cx);
                self.preview(path, line, column, None, cx);
            }
            Pending::List(source) => {
                self.focus(Field::None);
                if let Some(p) = self.project_mut() {
                    p.browser.query.clear();
                    p.browser.collapsed = false;
                    p.browser.quick_open = false;
                }
                self.list(source, cx)
            }
            Pending::Reference(path) => self.reference_file(path, cx),
        }
    }

    pub(super) fn open_markdown_link(
        &mut self,
        url: &str,
        from_document: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if url.starts_with("https://") || url.starts_with("http://") {
            if let Ok(url) = reqwest::Url::parse(url) {
                cx.open_url(url.as_str());
            }
            return;
        }
        if !from_document
            && self
                .project()
                .is_some_and(|p| !p.files && p.active().is_some())
        {
            self.inspect_link(url, false, cx);
            return;
        }
        let Some(p) = self.project_mut() else { return };
        let doc = p
            .browser
            .document
            .as_ref()
            .filter(|_| from_document)
            .map(|d| d.path.as_path());
        match file_link::resolve(&p.root, doc, url) {
            Ok((path, line)) => {
                // A chat can have a suspended editor in this project. Make it
                // visible before asking for a decision about its draft.
                p.files = true;
                let action = Pending::Link(path, line, None);
                if !self.request_file_action(action.clone(), window, cx) {
                    self.perform_pending(action, window, cx);
                }
            }
            Err(e) => self.notice = e.to_string(),
        }
        cx.notify();
    }
    pub(in crate::app) fn request_file_action(
        &mut self,
        pending: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.project() else {
            return false;
        };
        if p.browser.pending_action.is_some() || p.browser.saving {
            return true;
        }
        if !p.browser.dirty() {
            return false;
        }
        let instance = p.instance;
        let document = p.browser.document.clone();
        let draft = p.browser.editor.as_ref().map(Editor::value);
        self.project_mut().unwrap().browser.pending_action = Some(pending);
        let answers = [
            gpui::PromptButton::cancel("继续编辑"),
            gpui::PromptButton::new("保存"),
            gpui::PromptButton::new("放弃修改"),
        ];
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "放弃未保存的修改？",
            Some("切换文件前可以保存当前内容，或确认放弃当前修改。"),
            &answers,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await.unwrap_or(0);
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(index) = app.projects.iter().position(|p| p.instance == instance) else {
                    return;
                };
                let p = &mut app.projects[index];
                if app.current != Some(index)
                    || !p.files
                    || !document
                        .as_ref()
                        .zip(p.browser.document.as_ref())
                        .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
                    || p.browser.editor.as_ref().map(Editor::value) != draft
                {
                    p.browser.pending_action = None;
                    return;
                }
                if p.browser.pending_action.is_none() {
                    return;
                }
                if choice == 1 {
                    app.save(window, cx);
                    return;
                }
                let Some(action) = app.projects[index].browser.pending_action.take() else {
                    return;
                };
                if choice != 2 {
                    cx.notify();
                    return;
                }
                let browser = &mut app.projects[index].browser;
                browser.editor = None;
                browser.find = Default::default();
                app.perform_pending(action, window, cx);
                cx.notify();
            });
        })
        .detach();
        true
    }

    pub fn edit_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let b = &p.browser;
        let Some(d) = &b.document else { return };
        if b.saving || d.diff || (d.image.is_some() && d.text.is_empty()) || b.editor.is_some() {
            return;
        }
        match Editor::new(
            &d.text,
            self.font_size * b.zoom as f32 / 100.,
            self.word_wrap,
            self.tab_size,
            &self.typography,
            window,
            cx,
        ) {
            Ok(editor) => {
                self.focus(Field::None);
                let b = &mut self.project_mut().unwrap().browser;
                b.editor = Some(editor);
                b.find = Default::default();
            }
            Err(e) => self.notice = e.to_string(),
        }
    }

    pub fn exit_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        if b.saving {
            return;
        }
        b.formatting.cancel();
        if !b.dirty() {
            b.editor = None;
            b.find = Default::default();
            return;
        }
        let snapshot = b.editor.as_ref().unwrap().value();
        let doc = b.document.clone().unwrap();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "放弃未保存的修改？",
            Some("退出编辑后将丢失当前草稿。"),
            &[
                gpui::PromptButton::cancel("继续编辑"),
                gpui::PromptButton::new("放弃修改"),
            ],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if let Ok(1) = answer.await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(p) = app.project_mut()
                        && !p.browser.saving
                        && p.browser
                            .document
                            .as_ref()
                            .is_some_and(|d| Arc::ptr_eq(d, &doc))
                        && p.browser
                            .editor
                            .as_ref()
                            .is_some_and(|e| e.value() == snapshot)
                    {
                        p.browser.editor = None;
                        p.browser.find = Default::default();
                        app.focus(Field::None);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn format_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice.clear();
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        let Some(doc) = b.document.clone() else {
            return;
        };
        if doc.diff || b.saving || (doc.image.is_some() && doc.text.is_empty()) {
            return;
        }
        let token = b.formatting.next();
        let cancel = token.clone();
        let draft = b.editor.as_ref().map(Editor::value);
        let task = cx.background_spawn(async move {
            let result = format_text(&doc.path, draft.as_deref().unwrap_or(&doc.text), &|| {
                cancel.load(Ordering::Acquire)
            });
            (doc, draft, result)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (doc, draft, result) = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(p) = app.project_mut() else { return };
                let b = &mut p.browser;
                if !p.files
                    || !b.formatting.accepts(&token)
                    || b.saving
                    || !b.document.as_ref().is_some_and(|d| Arc::ptr_eq(d, &doc))
                {
                    return;
                }
                b.formatting.cancel();
                if draft != b.editor.as_ref().map(Editor::value) {
                    app.notice = "草稿已更改，未应用格式化结果".into();
                } else {
                    match result {
                        Ok(formatted) => {
                            app.edit_document(window, cx);
                            if let Some(p) = app.project_mut()
                                && let Some(editor) = &p.browser.editor
                            {
                                p.browser.find = Default::default();
                                editor.replace(&formatted);
                                window.focus(&editor.view.focus_handle(cx), cx);
                            }
                        }
                        Err(e) => app.notice = e,
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn copy_document(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        let Some(doc) = b.shown() else { return };
        let text = b
            .editor
            .as_ref()
            .map(Editor::value)
            .unwrap_or_else(|| doc.text.to_string());
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        b.copied = true;
        let token = b.copying.next();
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1150))
                .await;
            let _ = app.update(cx, |app, cx| {
                if let Some(p) = app
                    .projects
                    .iter_mut()
                    .find(|p| p.browser.copying.accepts(&token))
                {
                    p.browser.copied = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn toggle_wrap(&mut self) {
        self.word_wrap = !self.word_wrap;
        if !self.isolated {
            store::set_flag("nullwave.fileWordWrap", self.word_wrap);
        }
        for p in &self.projects {
            if let Some(state) = &p.browser.reading_view {
                state.remeasure();
            }
            if let Some(editor) = &p.browser.editor {
                editor.set_wrap(self.word_wrap);
            }
        }
    }
    pub fn document_zoom(&mut self, delta: i32) {
        let Some(p) = self.project() else { return };
        let zoom = if delta == 0 {
            100
        } else {
            (p.browser.zoom + delta).clamp(60, 180)
        };
        if !self.isolated {
            store::set_integer("nullwave.filePreviewZoom", zoom as usize);
        }
        for p in &mut self.projects {
            p.browser.zoom = zoom;
            if let Some(state) = &p.browser.reading_view {
                state.remeasure();
            }
            if let Some(state) = &p.browser.wrapped {
                state.remeasure();
            }
            if let Some(editor) = &p.browser.editor {
                editor.zoom(self.font_size * zoom as f32 / 100.);
            }
        }
    }
    pub fn preview_menu(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let b = &p.browser;
        let doc = b.shown().cloned();
        let mut options = Vec::new();
        if b.editor.is_none() && doc.as_ref().is_some_and(|d| d.reading.is_some()) {
            options.push(if b.markdown_source {
                "显示阅读视图"
            } else {
                "显示 Markdown 源码"
            });
        }
        if b.editor.is_some() || doc.as_ref().is_none_or(|d| d.image.is_none()) {
            options.push(if self.word_wrap {
                "关闭折行"
            } else {
                "开启折行"
            });
        }
        if doc.is_some() {
            options.push("复制项目相对路径");
        }
        let instance = p.instance;
        self.popup_options(
            window,
            cx,
            usize::MAX,
            options.iter().map(|s| s.to_string()).collect(),
            move |app, index, cx| {
                let Some(p) = app.project_mut().filter(|p| p.instance == instance) else {
                    return;
                };
                match options[index] {
                    "复制项目相对路径" => {
                        if let Some(d) = doc {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                d.path.display().to_string(),
                            ));
                        }
                    }
                    "关闭折行" | "开启折行" => app.toggle_wrap(),
                    _ => {
                        if doc
                            .as_ref()
                            .zip(p.browser.shown())
                            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
                        {
                            p.browser.markdown_source = !p.browser.markdown_source;
                            if p.browser.find.visible {
                                app.find_matches(cx);
                            }
                        }
                    }
                }
            },
        );
    }

    pub fn locate_file(&mut self, cx: &mut Context<Self>) {
        self.focus(Field::None);
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        b.collapsed = false;
        if let Some(doc) = &b.document {
            b.reveal = Some(doc.path.clone());
            for dir in doc
                .path
                .ancestors()
                .skip(1)
                .filter(|d| !d.as_os_str().is_empty())
            {
                b.tree.expanded.insert(dir.to_owned());
            }
            if doc
                .path
                .iter()
                .any(|s| s.to_string_lossy().starts_with('.'))
            {
                b.tree.hidden = true;
            }
        } else if !b.entries.is_empty() {
            b.reveal = Some(b.entries[0].path.clone());
        }
        b.query.clear();
        let source = if b.source == Source::Changes {
            Source::Changes
        } else {
            Source::Root
        };
        self.list(source, cx);
    }
    pub fn find_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut().filter(|p| p.files) else {
            return;
        };
        let b = &mut p.browser;
        if b.gitlens_view != GitLensView::None
            || b.document
                .as_ref()
                .is_none_or(|d| d.diff || (d.image.is_some() && b.editor.is_none()))
        {
            return;
        }
        b.find.visible = true;
        b.find.requested_line = None;
        let query_len = b.find.query.len();
        self.focus(Field::DocumentFind);
        self.selection = 0..query_len;
        window.focus(&self.focus, cx);
        self.find_matches(cx);
        cx.notify();
    }
    pub fn find_matches(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        let b = &mut p.browser;
        let Some(doc) = b.document.clone() else {
            return;
        };
        let reader = b.reader().cloned();
        let f = &mut b.find;
        f.hits.clear();
        f.invalid = false;
        f.index = 0;
        f.snapshot = None;
        f.revision.cancel();
        if f.query.is_empty() {
            return;
        }
        let token = f.revision.next();
        let cancel = token.clone();
        let (case, whole, re, query) = (f.case_sensitive, f.whole, f.regex, f.query.clone());
        let text: Arc<str> = b
            .editor
            .as_ref()
            .map(|e| Arc::from(e.value()))
            .unwrap_or_else(|| {
                reader
                    .as_ref()
                    .map_or_else(|| doc.text.clone(), |r| r.text.clone())
            });
        let task = cx.background_spawn(async move {
            let hits = matches(&text, &query, case, whole, re, &cancel);
            (hits, text)
        });
        cx.spawn(async move |this, cx| {
            let (hits, text) = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(p) = app.project_mut() else { return };
                let b = &mut p.browser;
                if !p.files
                    || !b.find.revision.accepts(&token)
                    || !b.find.visible
                    || b.editor
                        .as_ref()
                        .is_some_and(|e| e.value() != text.as_ref())
                {
                    return;
                }
                b.find.invalid = hits.is_err();
                b.find.hits = hits.unwrap_or_default();
                b.find.index = b
                    .find
                    .requested_line
                    .take()
                    .and_then(|line| match_index_on_line(&doc.starts, &b.find.hits, line))
                    .unwrap_or(0);
                b.find.snapshot = Some(text);
                b.reveal_match(0);
                cx.notify();
            });
        })
        .detach();
    }
    pub fn step_find(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(p) = self
            .project_mut()
            .filter(|p| p.files && p.browser.find.visible)
        {
            let b = &mut p.browser;
            if let Some(editor) = &b.editor
                && b.find.snapshot.as_deref() != Some(&editor.value())
            {
                self.find_matches(cx);
            } else {
                b.reveal_match(step);
            }
            cx.notify();
        }
    }
    pub fn toggle_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project().is_some_and(|p| p.files) {
            self.close_files(window, cx);
        } else {
            self.act(Action::Files, cx);
        }
    }
    pub fn file_search(&mut self, contents: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.act(Action::Find(contents), cx);
    }
    pub fn file_key(
        &mut self,
        k: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let field = self.field;
        let key = k.key.as_str();
        let Some(p) = self.project_mut().filter(|p| p.files) else {
            return false;
        };
        let b = &mut p.browser;
        if key == "escape" && b.blame_popup.take().is_some() {
            cx.notify();
            return true;
        }
        if b.gitlens_view != GitLensView::None {
            match key {
                "escape" => self.dismiss_lens(),
                "a" if k.modifiers.platform && field == Field::None => {
                    b.lens.selection = b
                        .lens_content()
                        .map(|d| (0, d.starts.len().saturating_sub(1)));
                }
                "c" if k.modifiers.platform && field == Field::None => {
                    if let Some(text) = b.copy_lens_selection() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                }
                "enter" if b.gitlens_view == GitLensView::Compare => self.gitlens_compare_run(cx),
                "up" | "down"
                    if matches!(b.gitlens_view, GitLensView::History | GitLensView::Graph)
                        && !b.gitlens_commits.is_empty() =>
                {
                    let index = b.lens.selected.unwrap_or(0);
                    let index = if key == "up" {
                        index.saturating_sub(1)
                    } else {
                        (index + 1).min(b.gitlens_commits.len() - 1)
                    };
                    b.lens
                        .scroll
                        .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
                    self.gitlens_commit_diff(index, cx);
                }
                _ if !k.modifiers.platform
                    || matches!(key, "a" | "v" | "c" | "x" | "left" | "right") =>
                {
                    return false;
                }
                _ => {}
            }
            cx.notify();
            return true;
        }
        if k.modifiers.platform {
            return false;
        }
        if field == Field::DocumentFind {
            match key {
                "enter" => self.step_find(if k.modifiers.shift { -1 } else { 1 }, cx),
                "escape" => {
                    b.find = Default::default();
                    self.focus(Field::None);
                }
                _ => return false,
            }
        } else if matches!(field, Field::Find | Field::None) {
            match key {
                "escape" if b.quick_open => {
                    b.quick_open = false;
                    b.query.clear();
                    self.focus(Field::None);
                    self.list(Source::Root, cx);
                }

                "escape" if b.find.visible => b.find = Default::default(),
                "up" | "down"
                    if !b.entries.is_empty() && (field == Field::Find || b.cursor.is_some()) =>
                {
                    let index = b.cursor.map_or(0, |i| {
                        if key == "up" {
                            i.saturating_sub(1)
                        } else {
                            (i + 1).min(b.entries.len() - 1)
                        }
                    });
                    b.cursor = Some(index);
                    b.tree_scroll
                        .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
                }
                "enter"
                    if !b.entries.is_empty() && (field == Field::Find || b.cursor.is_some()) =>
                {
                    let index = b.cursor.unwrap_or(0);
                    self.open_entry(index, false, window, cx);
                }
                _ => return false,
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }
    pub fn close_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files_only {
            if !self.request_file_action(Pending::CloseWindow, window, cx) {
                window.remove_window();
            }
        } else if !self.request_file_action(Pending::ClosePane, window, cx) {
            self.act(Action::Files, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn document_find_handles_unicode_regex_words_and_limits() {
        let stop = AtomicBool::new(false);
        let text = "前缀a A a aa a-1";
        let found = matches(text, "a", false, true, false, &stop).unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(&text[found[0].clone()], "A");
        assert_eq!(
            matches(text, "a+", true, true, true, &stop).unwrap().len(),
            3
        );
        assert!(matches(text, "(", false, false, true, &stop).is_err());
        assert_eq!(
            matches(&"a".repeat(12000), "a", true, false, false, &stop)
                .unwrap()
                .len(),
            10000
        );
        stop.store(true, Ordering::Release);
        assert!(
            matches(text, "a", false, false, false, &stop)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn editor_match_selection_uses_utf16_length() {
        let text = "a😀b";
        assert_eq!(utf16_selection(text, 1..5), (1, 2));
        assert_eq!(utf16_selection(text, 5..6), (3, 1));
    }

    #[test]
    fn content_search_keeps_the_clicked_hit_active_after_opening() {
        let starts = [0, 4, 10];
        let hits = [0..1, 5..6, 11..12];
        assert_eq!(match_index_on_line(&starts, &hits, 2), Some(1));
        assert_eq!(match_index_on_line(&starts, &hits, 3), Some(2));
        assert_eq!(match_index_on_line(&starts, &hits, 4), None);
    }
}
