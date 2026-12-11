//! GPUI file workspace.
//!
//! The view intentionally keeps file browsing, Git changes and the editor in one
//! entity. This makes project switching cheap for the caller and gives the main
//! window one stable event source for `@` references.

use crate::{appearance::{Colors, Prefs}, input::{InputEvent, InputMode, TextInput}};
use gpui::{
    div, rgb, ClipboardItem, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    IntoElement, MouseButton, MouseMoveEvent, ParentElement, Render, Styled,
    StyledText, Subscription, Task, Window, px, prelude::*,
};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A file or line range sent to the conversation composer by an `@` action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileReferenceEvent {
    pub path: PathBuf,
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
}

/// The two views shown in the file panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesTab {
    Files,
    Git,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileAction {
    Preview,
    Browse,
    Format,
    Reference,
    CopyName,
    CopyRelative,
    CopyAbsolute,
    Reveal,
    Open,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TreeEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
    depth: usize,
    status: Option<GitStatus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GitStatus {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

/// A project file browser and editor.
pub struct FileWorkspace {
    project: PathBuf,
    colors: Colors,
    entries: Vec<TreeEntry>,
    git_entries: Vec<TreeEntry>,
    git_diff: String,
    git_status: HashMap<PathBuf, GitStatus>,
    expanded: HashSet<PathBuf>,
    selected: Option<PathBuf>,
    tab: FilesTab,
    show_hidden: bool,
    editor: Entity<TextInput>,
    editor_subscription: Option<Subscription>,
    content: String,
    original_content: String,
    language: &'static str,
    dirty: bool,
    editing: bool,
    formatting: bool,
    word_wrap: bool,
    file_size: f32,
    tree_width: f32,
    resizing_tree: bool,
    resize_origin: f32,
    width_origin: f32,
    selected_range: Option<std::ops::Range<usize>>,
    hovered_path: Option<PathBuf>,
    context_menu: Option<PathBuf>,
    markdown_source: bool,
    font_family: String,
    font_size: f32,
    line_height: f32,
    font_weight: FontWeight,
    tracking: f32,
    tab_size: usize,
    index_zoom: f32,
    error: Option<String>,
    refresh_task: Option<Task<()>>,
    refresh_id: u64,
}

impl EventEmitter<FileReferenceEvent> for FileWorkspace {}

impl FileWorkspace {
    /// Creates a file workspace with its own editor entity.
    pub fn new(project: PathBuf, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| TextInput::new(InputMode::Editor, "选择文件开始编辑", cx));
        let mut workspace = Self {
            project: normalize_project(project),
            colors: Prefs::default().colors(),
            entries: Vec::new(),
            git_entries: Vec::new(),
            git_diff: String::new(),
            git_status: HashMap::new(),
            expanded: HashSet::new(),
            selected: None,
            tab: FilesTab::Files,
            show_hidden: false,
            editor: editor.clone(),
            editor_subscription: None,
            content: String::new(),
            original_content: String::new(),
            language: "text",
            dirty: false,
            editing: false,
            formatting: false,
            word_wrap: true,
            file_size: 15.,
            tree_width: 254.,
            resizing_tree: false,
            resize_origin: 0.,
            width_origin: 254.,
            selected_range: None,
            hovered_path: None,
            context_menu: None,
            markdown_source: false,
            font_family: "SF Mono".to_owned(),
            font_size: 15.,
            line_height: 1.2,
            font_weight: FontWeight::NORMAL,
            tracking: 0.,
            tab_size: 4,
            index_zoom: 1.,
            error: None,
            refresh_task: None,
            refresh_id: 0,
        };
        workspace.expanded.insert(workspace.project.clone());
        workspace.refresh_async(cx);
        let subscription = cx.subscribe(&editor, |this, _, event, cx| {
            match event {
                InputEvent::Changed => {
                    this.dirty = true;
                    this.content = this.editor.read(cx).text().to_owned();
                    cx.notify();
                }
                InputEvent::SelectionChanged => {
                    this.selected_range = this.editor.read(cx).selection_range();
                    cx.notify();
                }
                InputEvent::Submit(_) => {}
            }
        });
        workspace.editor_subscription = Some(subscription);
        workspace
    }

    /// Changes the root project and refreshes both tree and Git state.
    pub fn set_project(&mut self, project: PathBuf, cx: &mut Context<Self>) {
        self.project = normalize_project(project);
        self.expanded.clear();
        self.expanded.insert(self.project.clone());
        self.selected = None;
        self.git_diff.clear();
        self.content.clear();
        self.original_content.clear();
        self.selected_range = None;
        self.editing = false;
        self.context_menu = None;
        self.editor.update(cx, |editor, cx| {
            editor.set_read_only(true, cx);
            editor.set_text(String::new(), cx);
        });
        self.dirty = false;
        self.refresh_async(cx);
        cx.notify();
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    pub fn set_colors(&mut self, colors: Colors, cx: &mut Context<Self>) {
        self.colors = colors;
        cx.notify();
    }

    pub fn set_preferences(&mut self, prefs: &Prefs, cx: &mut Context<Self>) {
        self.colors = prefs.colors();
        self.font_family = prefs.font_family().to_owned();
        self.font_size = prefs.font_size;
        self.line_height = prefs.line_height;
        self.font_weight = prefs.gpui_font_weight();
        self.tracking = prefs.tracking;
        self.tab_size = prefs.tab_size;
        self.word_wrap = prefs.word_wrap;
        cx.notify();
    }

    pub fn editor(&self) -> &Entity<TextInput> {
        &self.editor
    }

    pub fn selected_file(&self) -> Option<&Path> {
        self.selected.as_deref()
    }

    pub fn tab(&self) -> FilesTab {
        self.tab
    }

    pub fn set_tab(&mut self, tab: FilesTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.context_menu = None;
        self.selected_range = None;
        if tab == FilesTab::Git {
            if let Some(path) = self.selected.clone() {
                if self.git_entries.iter().any(|entry| entry.path == path) {
                    self.select_git_file(path, cx);
                }
            } else if let Some(entry) = self.git_entries.first() {
                self.select_git_file(entry.path.clone(), cx);
            }
        } else if self.selected.is_some() {
            self.language = self.selected.as_deref().map(language_for).unwrap_or("text");
            self.git_diff.clear();
        }
        cx.notify();
    }

    /// Reloads the directory tree and `git status` output.
    pub fn refresh(&mut self) {
        self.error = None;
        self.git_status = read_git_status(&self.project);
        self.entries = collect_tree(&self.project, &self.expanded, self.show_hidden, &self.git_status);
        self.git_entries = collect_git_entries(&self.project, &self.git_status);
    }

    /// Reloads project data on the background executor and applies only the latest scan.
    pub fn refresh_async(&mut self, cx: &mut Context<Self>) {
        self.refresh_id = self.refresh_id.wrapping_add(1);
        let refresh_id = self.refresh_id;
        let project = self.project.clone();
        let expanded = self.expanded.clone();
        let show_hidden = self.show_hidden;
        self.error = None;
        let scan = cx.background_spawn(async move {
            scan_project(project.clone(), expanded, show_hidden)
        });
        self.refresh_task = Some(cx.spawn(async move |entity, cx| {
            let (project, git_status, entries, git_entries) = scan.await;
            let _ = entity.update(cx, |this, cx| {
                if this.refresh_id != refresh_id || this.project != project {
                    return;
                }
                this.git_status = git_status;
                this.entries = entries;
                this.git_entries = git_entries;
                cx.notify();
            });
        }));
    }

    fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        self.refresh_async(cx);
        cx.notify();
    }

    fn toggle_directory(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.expanded.insert(path.to_path_buf()) {
            self.expanded.remove(path);
        }
        self.refresh_async(cx);
        cx.notify();
    }

    fn select_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
            self.toggle_directory(&path, cx);
            return;
        }
        if self.dirty {
            self.error = Some("当前文件有未保存修改，请先保存后再切换文件".to_owned());
            cx.notify();
            return;
        }
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            self.error = Some(format!("{} 是符号链接，不能直接编辑", path.display()));
            cx.notify();
            return;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                self.error = Some(format!("无法读取 {}: {error}", path.display()));
                cx.notify();
                return;
            }
        };
        if metadata.file_type().is_symlink() {
            self.error = Some(format!("{} 是符号链接，不能直接编辑", path.display()));
            cx.notify();
            return;
        }
        if metadata.len() > 1024 * 1024 {
            self.error = Some(format!("{} 超过 1 MiB，不能在编辑器中打开", path.display()));
            cx.notify();
            return;
        }
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.error = Some(format!("无法读取 {}: {error}", path.display()));
                cx.notify();
                return;
            }
        };
        if bytes.contains(&0) {
            self.error = Some(format!("{} 是二进制文件，无法在文本编辑器中打开", path.display()));
            cx.notify();
            return;
        }
        if bytes.len() > 1024 * 1024 {
            self.error = Some(format!("{} 超过 1 MiB，不能在编辑器中打开", path.display()));
            cx.notify();
            return;
        }
        let content = match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(_) => {
                self.error = Some(format!("{} 不是 UTF-8 文本文件", path.display()));
                cx.notify();
                return;
            }
        };
        self.language = language_for(&path);
        self.selected = Some(path);
        self.content = content.clone();
        self.original_content = content.clone();
        self.dirty = false;
        self.editing = false;
        self.selected_range = None;
        self.markdown_source = false;
        self.git_diff.clear();
        self.editor.update(cx, |editor, cx| editor.set_read_only(true, cx));
        self.error = None;
        let language = self.language.to_owned();
        self.editor.update(cx, |editor, cx| {
            editor.set_highlighter(language, syntax_highlights, cx);
            editor.set_read_only(true, cx);
            editor.set_text(content, cx);
        });
        cx.notify();
    }

    fn select_git_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.dirty {
            self.error = Some("当前文件有未保存修改，请先保存后再切换文件".to_owned());
            cx.notify();
            return;
        }
        self.selected = Some(path.clone());
        self.editing = false;
        self.selected_range = None;
        self.error = None;
        self.language = "diff";
        self.git_diff.clear();
        let project = self.project.clone();
        let path_for_diff = path.clone();
        let task = cx.background_spawn(async move { read_git_diff(&project, &path_for_diff) });
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| {
                if this.selected.as_ref() != Some(&path) || this.tab != FilesTab::Git {
                    return;
                }
                match result {
                    Ok(diff) => this.git_diff = diff,
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else { return };
        let content = self.editor.read(cx).text().to_owned();
        if content.len() > 1024 * 1024 || content.as_bytes().contains(&0) {
            self.error = Some("编辑内容超过 1 MiB 或含有二进制数据。".to_owned());
            cx.notify();
            return;
        }
        let current_matches = fs::read(&path)
            .is_ok_and(|current| current == self.original_content.as_bytes());
        if !current_matches || fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            self.error = Some("文件已被其他程序修改，请重新载入后再保存。".to_owned());
            cx.notify();
            return;
        }
        match atomic_write(&path, content.as_bytes()) {
            Ok(()) => {
                self.content = content;
                self.original_content = self.content.clone();
                self.dirty = false;
                self.editing = false;
                self.editor.update(cx, |editor, cx| editor.set_read_only(true, cx));
                self.refresh_async(cx);
                self.error = None;
            }
            Err(error) => self.error = Some(format!("无法保存 {}: {error}", path.display())),
        }
        cx.notify();
    }

    fn format_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else { return };
        if self.tab == FilesTab::Git || self.formatting {
            return;
        }
        let text = self.editor.read(cx).text().to_owned();
        self.formatting = true;
        let language = self.language.to_owned();
        let format_path = path.clone();
        let task = cx.background_spawn(async move { format_source(&language, &format_path, &text) });
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.formatting = false;
                if this.selected.as_ref() != Some(&path) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(formatted) => {
                        if formatted != this.editor.read(cx).text() {
                            this.editor.update(cx, |editor, cx| editor.set_text(formatted, cx));
                            this.content = this.editor.read(cx).text().to_owned();
                            this.dirty = true;
                        }
                        this.editing = true;
                        this.editor.update(cx, |editor, cx| editor.set_read_only(false, cx));
                        this.error = None;
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn edit_file(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return;
        }
        let language = self.language.to_owned();
        let source = self.content.clone();
        self.editor.update(cx, |editor, cx| {
            editor.set_highlighter(language, syntax_highlights, cx);
            editor.set_read_only(false, cx);
            editor.set_text(source, cx);
        });
        self.selected_range = None;
        self.editing = true;
        self.editor.update(cx, |editor, cx| editor.set_read_only(false, cx));
        self.error = None;
        cx.notify();
    }

    fn discard_edits(&mut self, cx: &mut Context<Self>) {
        self.content.clone_from(&self.original_content);
        self.editor.update(cx, |editor, cx| editor.set_text(self.content.clone(), cx));
        self.dirty = false;
        self.editing = false;
        self.editor.update(cx, |editor, cx| editor.set_read_only(true, cx));
        self.selected_range = None;
        self.error = None;
        cx.notify();
    }

    fn perform_file_action(&mut self, action: FileAction, path: PathBuf, cx: &mut Context<Self>) {
        self.context_menu = None;
        match action {
            FileAction::Preview => self.select_file(path, cx),
            FileAction::Browse => {
                if path.is_dir() {
                    self.expanded.insert(path);
                    self.refresh_async(cx);
                }
            }
            FileAction::Format => {
                let requested = path.clone();
                self.select_file(path, cx);
                if self.selected.as_ref() == Some(&requested) && self.error.is_none() {
                    self.edit_file(cx);
                    self.format_file(cx);
                }
            }
            FileAction::Reference => {
                if path.is_dir() {
                    return;
                }
                self.select_file(path, cx);
                self.emit_full_reference(cx);
            }
            FileAction::CopyName => {
                if let Some(name) = path.file_name() {
                    cx.write_to_clipboard(ClipboardItem::new_string(name.to_string_lossy().into_owned()));
                }
            }
            FileAction::CopyRelative => {
                let relative = path.strip_prefix(&self.project).unwrap_or(path.as_path());
                cx.write_to_clipboard(ClipboardItem::new_string(relative.to_string_lossy().into_owned()));
            }
            FileAction::CopyAbsolute => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.to_string_lossy().into_owned()));
            }
            FileAction::Reveal => {
                let _ = Command::new("open").arg("-R").arg(path).spawn();
            }
            FileAction::Open => {
                let _ = Command::new("open").arg(path).spawn();
            }
        }
    }

    fn emit_reference(&mut self, start_line: usize, end_line: usize, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else { return };
        let relative = path
            .strip_prefix(&self.project)
            .unwrap_or(path.as_path())
            .to_string_lossy()
            .replace(' ', "\\ ");
        let text = if start_line == 0 {
            format!("@{relative}")
        } else {
            let start = start_line.max(1);
            let end = end_line.max(start);
            format!("@{relative}#L{start}-L{end}")
        };
        cx.emit(FileReferenceEvent {
            path,
            start_line,
            end_line,
            text,
        });
    }

    fn emit_full_reference(&mut self, cx: &mut Context<Self>) {
        self.emit_reference(0, 0, cx);
    }

    fn emit_path_reference(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.selected = Some(path.to_path_buf());
        self.emit_full_reference(cx);
    }

    fn tree_row(
        entry: TreeEntry,
        selected: bool,
        expanded: bool,
        hovered: bool,
        colors: Colors,
        workspace: Entity<FileWorkspace>,
    ) -> impl IntoElement {
        let path = entry.path.clone();
        let indent = px((entry.depth as f32) * 14.0);
        let marker = if entry.is_dir {
            if expanded { "▾" } else { "▸" }
        } else {
            file_glyph(&entry.name)
        };
        let name_color = file_color(&entry.name);
        let status = entry.status.map(git_status_mark);
        let group = SharedRowId::new("hover", &path);
        let is_directory = entry.is_dir;
        let click_path = path.clone();
        div()
            .id(SharedRowId::new("file", &path))
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(indent)
            .pr(px(8.))
            .h(px(28.))
            .cursor_pointer()
            .rounded(px(6.))
            .bg(if selected { colors.accent.opacity(0.14) } else { rgb(0x00000000).into() })
            .hover(move |style| style.bg(colors.raised))
            .on_click({
                let workspace = workspace.clone();
                move |_, _, cx| {
                    workspace.update(cx, |this, cx| {
                        this.context_menu = None;
                        this.hovered_path = Some(click_path.clone());
                        if this.tab == FilesTab::Git {
                            this.select_git_file(click_path.clone(), cx);
                        } else {
                            this.select_file(click_path.clone(), cx);
                        }
                    });
                }
            })
            .on_mouse_down(MouseButton::Right, {
                let workspace = workspace.clone();
                move |_, _, cx| {
                    workspace.update(cx, |this, cx| {
                        this.context_menu = Some(path.clone());
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            })
            .on_hover({
                let workspace = workspace.clone();
                let path = entry.path.clone();
                move |inside, _, cx| {
                    workspace.update(cx, |this, cx| {
                        if *inside {
                            this.hovered_path = Some(path.clone());
                        } else if this.hovered_path.as_ref() == Some(&path) {
                            this.hovered_path = None;
                        }
                        cx.notify();
                    });
                }
            })
            .child(div().w(px(16.)).text_color(if entry.is_dir { colors.accent } else { name_color }).child(marker))
            .child(div().flex_1().truncate().text_color(name_color).child(entry.name.clone()))
            .when_some(status, |row, status| row.child(div().text_color(git_status_color(entry.status.unwrap())).child(status)))
            .when(!is_directory, |row| {
                let path = entry.path.clone();
                row.child(
                    div()
                        .id(SharedRowId::new("reference", &entry.path))
                        .px(px(6.))
                        .text_color(colors.blue)
                        .font_weight(FontWeight::BOLD)
                        .opacity(if hovered || selected { 1. } else { 0. })
                        .group_hover(group, |style| style.opacity(1.))
                        .on_click({
                            let workspace = workspace.clone();
                            move |_, _, cx| {
                                workspace.update(cx, |this, cx| this.emit_path_reference(&path, cx));
                            }
                        })
                        .child("@"),
                )
            })
    }

    fn context_menu(
        path: PathBuf,
        is_directory: bool,
        colors: Colors,
        workspace: Entity<FileWorkspace>,
    ) -> impl IntoElement {
        let actions: &[(FileAction, &str, &str)] = if is_directory {
            &[
                (FileAction::Browse, "▸", "展开目录"),
                (FileAction::CopyName, "▢", "复制名称"),
                (FileAction::CopyRelative, "⌘", "复制项目相对路径"),
                (FileAction::CopyAbsolute, "⌖", "复制路径"),
                (FileAction::Reveal, "⌕", "在 Finder 中显示"),
            ]
        } else {
            &[
                (FileAction::Preview, "◫", "快速预览"),
                (FileAction::Format, "✣", "格式化文件"),
                (FileAction::Reference, "@", "引用文件"),
                (FileAction::CopyName, "▢", "复制名称"),
                (FileAction::CopyRelative, "⌘", "复制项目相对路径"),
                (FileAction::CopyAbsolute, "⌖", "复制路径"),
                (FileAction::Reveal, "⌕", "在 Finder 中显示"),
                (FileAction::Open, "↗", "用默认应用打开"),
            ]
        };
        div()
            .absolute()
            .top(px(42.))
            .left(px(260.))
            .w(px(226.))
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(colors.edge)
            .bg(colors.panel)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(actions.iter().map(|(action, icon, label)| {
                let path = path.clone();
                let workspace = workspace.clone();
                div()
                    .id(SharedRowId::label(label))
                    .h(px(28.))
                    .px(px(9.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(colors.text)
                    .hover(move |style| style.bg(colors.accent.opacity(0.14)))
                    .child(div().w(px(14.)).text_color(colors.dim).child(*icon))
                    .child(*label)
                    .on_click(move |_, _, cx| {
                        workspace.update(cx, |this, cx| this.perform_file_action(*action, path.clone(), cx));
                        cx.stop_propagation();
                    })
            }))
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = if self.tab == FilesTab::Files {
            self.entries.clone()
        } else {
            self.git_entries.clone()
        };
        let empty = rows.is_empty();
        let workspace = cx.entity();
        div()
            .id("files-tree-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(8.))
            .children(rows.into_iter().map(|entry| {
                let selected = self.selected.as_deref() == Some(entry.path.as_path());
                let expanded = self.expanded.contains(&entry.path);
                let hovered = self.hovered_path.as_deref() == Some(entry.path.as_path());
                Self::tree_row(entry, selected, expanded, hovered, self.colors, workspace.clone())
            }))
            .when(empty, |column| {
                column.child(
                    div()
                        .p(px(16.))
                        .text_color(rgb(0x6f8f8a))
                        .child(if self.tab == FilesTab::Files { "目录为空" } else { "没有 Git 改动" }),
                )
            })
    }

    fn render_editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_name = self
            .selected
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("未选择文件")
            .to_owned();
        let selected_path = self.selected.clone();
        let workspace = cx.entity();
        let line_count = if self.tab == FilesTab::Git {
            self.git_diff.lines().count().max(1)
        } else {
            self.editor.read(cx).text().lines().count().max(1)
        };
        let c = self.colors;
        let copy_text = self.current_copy_text(cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .border_1()
            .border_color(c.edge)
            .rounded(px(8.))
            .bg(c.base)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(38.))
                    .px(px(12.))
                    .border_b_1()
                    .border_color(c.edge)
                    .child(div().flex_1().truncate().text_color(c.text).child(selected_name))
                    .when(!self.language.is_empty(), |bar| bar.child(div().text_size(px(11.)).text_color(c.dim).child(self.language)))
                    .when(self.dirty, |bar| bar.child(div().text_color(c.amber).child("●")))
                    .when(self.selected.is_some() && self.tab == FilesTab::Files, |bar| bar.child(toolbar_button(if self.editing { "✓" } else { "✎" }, if self.editing { "退出编辑" } else { "编辑文件" }, {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| {
                                if this.editing { this.discard_edits(cx) } else { this.edit_file(cx) }
                            });
                        }
                    })))
                    .when(self.selected.is_some() && self.tab == FilesTab::Files, |bar| bar.child(toolbar_button(if self.formatting { "…" } else { "✣" }, if self.formatting { "正在格式化" } else { "格式化文件" }, {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| this.format_file(cx));
                        }
                    })))
                    .when_some(copy_text, |bar, text| bar.child(toolbar_button("▢", "复制内容", {
                        move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                    })))
                    .when(self.selected.is_some() && self.tab == FilesTab::Files, |bar| bar.child(toolbar_button("−", "缩小字号", {
                        let workspace = workspace.clone();
                        move |_, _, cx| workspace.update(cx, |this, cx| { this.file_size = (this.file_size - 1.).max(9.); cx.notify(); })
                    })))
                    .when(self.selected.is_some() && self.tab == FilesTab::Files, |bar| bar.child(div().text_size(px(10.)).text_color(c.dim).child(format!("{}", self.file_size.round() as u32))))
                    .when(self.selected.is_some() && self.tab == FilesTab::Files, |bar| bar.child(toolbar_button("+", "放大字号", {
                        let workspace = workspace.clone();
                        move |_, _, cx| workspace.update(cx, |this, cx| { this.file_size = (this.file_size + 1.).min(28.); cx.notify(); })
                    })))
                    .when(self.selected.is_some(), |bar| bar.child(toolbar_button("@", "引用文件", {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| this.emit_full_reference(cx));
                        }
                    })))
                    .when(self.editing && self.dirty, |bar| bar.child(toolbar_button("✓", "保存文件", {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| this.save(cx));
                        }
                    })))
                    .when(self.tab == FilesTab::Files, |bar| bar.child(toolbar_button(if self.word_wrap { "↵" } else { "⇥" }, if self.word_wrap { "关闭折行" } else { "开启折行" }, {
                        let workspace = workspace.clone();
                        move |_, _, cx| workspace.update(cx, |this, cx| { this.word_wrap = !this.word_wrap; cx.notify(); })
                    }))),
            )
            .when(self.selected.is_some(), |body| {
                body.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .overflow_scroll()
                        .p(px(10.))
                        .text_size(px(self.file_size))
                        .line_height(px(self.file_size * self.line_height))
                        .font_family(self.font_family.clone())
                        .font_weight(self.font_weight)
                        .child(if self.editing { self.editor.clone().into_any_element() } else { self.render_preview().into_any_element() })
                        .when_some(self.selection_lines(cx), |view, lines| {
                            let path = self.selected.as_ref().unwrap().clone();
                            let filename = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                            view.child(div().absolute().top(px(10.)).right(px(12.)).flex().items_center().gap(px(8.))
                                .p(px(7.)).rounded(px(8.)).border_1().border_color(c.blue.opacity(0.35)).bg(c.panel)
                                .shadow_lg().child(div().flex().flex_col().text_size(px(10.)).child(filename)
                                    .child(div().text_color(c.dim).child(if lines.0 == lines.1 { format!("L{}", lines.0) } else { format!("L{}-L{}", lines.0, lines.1) })))
                                .child(toolbar_button("@", "引用选中行", {
                                    let workspace = workspace.clone();
                                    move |_, _, cx| workspace.update(cx, |this, cx| {
                                        this.emit_reference(lines.0, lines.1, cx);
                                        this.selected_range = None;
                                    })
                                })))
                        }),
                )
            })
            .when(self.selected.is_none(), |body| {
                body.child(
                    div()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .text_color(c.dim)
                        .child("从左侧选择文件"),
                )
            })
            .when(selected_path.is_some(), |body| {
                body.child(
                    div()
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .justify_end()
                        .px(px(10.))
                        .text_size(px(11.))
                        .text_color(c.dim)
                        .child(format!("{line_count} 行 · 选择文本后可引用")),
                )
            })
            .when_some(self.error.clone(), |body, error| {
                body.child(div().px(px(10.)).pb(px(8.)).text_color(c.amber).child(error))
            })
    }

    fn current_copy_text(&self, cx: &Context<Self>) -> Option<String> {
        if self.tab == FilesTab::Git {
            return (!self.git_diff.is_empty()).then(|| self.git_diff.clone());
        }
        if self.selected.is_none() || self.content.is_empty() {
            return None;
        }
        Some(if self.editing { self.editor.read(cx).text().to_owned() } else { self.content.clone() })
    }

    fn render_preview(&self) -> gpui::AnyElement {
        if self.tab == FilesTab::Git {
            let mut highlights = Vec::new();
            let mut offset = 0;
            for line in self.git_diff.split_inclusive('\n') {
                let style = if line.starts_with('+') && !line.starts_with("+++") {
                    Some(HighlightStyle { color: Some(rgb(0x8be4a6).into()), ..Default::default() })
                } else if line.starts_with('-') && !line.starts_with("---") {
                    Some(HighlightStyle { color: Some(rgb(0xf2839a).into()), ..Default::default() })
                } else if line.starts_with("@@") {
                    Some(HighlightStyle { color: Some(self.colors.blue), ..Default::default() })
                } else {
                    None
                };
                if let Some(style) = style {
                    let end = offset + line.trim_end_matches('\n').len();
                    if end > offset {
                        highlights.push((offset..end, style));
                    }
                }
                offset += line.len();
            }
            return div()
                .flex_1()
                .min_h_0()
                .child(StyledText::new(self.git_diff.clone()).with_highlights(highlights))
                .into_any_element();
        }
        self.editor.clone().into_any_element()
    }

    fn selection_lines(&self, cx: &Context<Self>) -> Option<(usize, usize)> {
        let range = self.selected_range.as_ref()?;
        let source = self.editor.read(cx).text();
        if range.start >= range.end || range.end > source.len() {
            return None;
        }
        let start = source[..range.start].bytes().filter(|byte| *byte == b'\n').count() + 1;
        let end = source[..range.end].bytes().filter(|byte| *byte == b'\n').count() + 1;
        Some((start, end.max(start)))
    }
}

impl Render for FileWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = cx.entity();
        let colors = self.colors;
        let project_name = self
            .project
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("项目");
        div()
            .id("file-workspace")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .gap(px(8.))
            .p(px(10.))
            .bg(colors.base)
            .text_color(colors.text)
            .on_click(cx.listener(|this, _, _, cx| {
                if this.context_menu.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.resizing_tree && event.pressed_button == Some(MouseButton::Left) {
                    let delta = f32::from(event.position.x) - this.resize_origin;
                    this.tree_width = (this.width_origin + delta).clamp(150., 440.);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.resizing_tree {
                    this.resizing_tree = false;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(38.))
                    .child(div().font_weight(FontWeight::BOLD).text_color(colors.accent).child("文件浏览"))
                    .child(div().text_color(colors.dim).child(project_name.to_owned()))
                    .child(div().flex_1())
                    .child(tab_button("文件", self.tab == FilesTab::Files, {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| this.set_tab(FilesTab::Files, cx));
                        }
                    }))
                    .child(tab_button("Git", self.tab == FilesTab::Git, {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| this.set_tab(FilesTab::Git, cx));
                        }
                    }))
                    .child(toolbar_button("◌", "显示或隐藏文件", {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| this.toggle_hidden(cx));
                        }
                    }))
                    .child(toolbar_button("↻", "刷新文件树", {
                        let workspace = workspace.clone();
                        move |_, _, cx| {
                            workspace.update(cx, |this, cx| {
                                this.refresh();
                                cx.notify();
                            });
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(self.tree_width))
                            .flex_shrink_0()
                            .min_h_0()
                            .border_1()
                            .border_color(colors.edge)
                            .rounded(px(8.))
                            .bg(colors.panel)
                            .child(
                                div()
                                    .h(px(34.))
                                    .px(px(12.))
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .text_color(colors.dim)
                                    .child(if self.tab == FilesTab::Files {
                                        format!("项目文件 · {} 项", self.entries.len())
                                    } else {
                                        format!("Git 改动 · {} 项", self.git_entries.len())
                                    }),
                            )
                            .child(self.render_tree(cx)),
                    )
                    .child(
                        div()
                            .id("file-tree-resize-handle")
                            .w(px(6.))
                            .flex_shrink_0()
                            .cursor_pointer()
                            .rounded(px(3.))
                            .bg(colors.edge.opacity(if self.resizing_tree { 0.95 } else { 0.5 }))
                            .hover(|style| style.bg(colors.blue.opacity(0.8)))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                this.resizing_tree = true;
                                this.resize_origin = f32::from(event.position.x);
                                this.width_origin = this.tree_width;
                                cx.stop_propagation();
                                cx.notify();
                            }))
                    )
                    .child(self.render_editor(cx)),
            )
            .when_some(self.context_menu.clone(), |root, path| {
                let is_directory = path.is_dir();
                root.child(Self::context_menu(path, is_directory, colors, workspace.clone()))
            })
    }
}

fn normalize_project(path: PathBuf) -> PathBuf {
    if path.is_dir() { path } else { path.parent().unwrap_or(Path::new(".")).to_path_buf() }
}

fn collect_tree(root: &Path, expanded: &HashSet<PathBuf>, show_hidden: bool, statuses: &HashMap<PathBuf, GitStatus>) -> Vec<TreeEntry> {
    let mut output = Vec::new();
    collect_tree_inner(root, root, 0, expanded, show_hidden, statuses, &mut output);
    output
}

fn collect_tree_inner(root: &Path, dir: &Path, depth: usize, expanded: &HashSet<PathBuf>, show_hidden: bool, statuses: &HashMap<PathBuf, GitStatus>, output: &mut Vec<TreeEntry>) {
    let mut children: Vec<_> = fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).collect();
    children.sort_by_key(|entry| {
        let is_directory = entry.file_type().is_ok_and(|file_type| file_type.is_dir());
        (!is_directory, entry.file_name())
    });
    for child in children {
        let path = child.path();
        let name = child.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') { continue; }
        let is_dir = child.file_type().is_ok_and(|file_type| file_type.is_dir());
        output.push(TreeEntry { path: path.clone(), name, is_dir, depth, status: status_for(&path, statuses) });
        if is_dir && expanded.contains(&path) {
            collect_tree_inner(root, &path, depth + 1, expanded, show_hidden, statuses, output);
        }
    }
}

fn collect_git_entries(project: &Path, statuses: &HashMap<PathBuf, GitStatus>) -> Vec<TreeEntry> {
    let mut entries: Vec<_> = statuses
        .iter()
        .map(|(path, status)| TreeEntry {
            path: path.clone(),
            name: path
                .strip_prefix(project)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned(),
            is_dir: false,
            depth: 0,
            status: Some(*status),
        })
        .collect();
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    entries
}

fn scan_project(
    project: PathBuf,
    expanded: HashSet<PathBuf>,
    show_hidden: bool,
) -> (PathBuf, HashMap<PathBuf, GitStatus>, Vec<TreeEntry>, Vec<TreeEntry>) {
    let git_status = read_git_status(&project);
    let entries = collect_tree(&project, &expanded, show_hidden, &git_status);
    let git_entries = collect_git_entries(&project, &git_status);
    (project, git_status, entries, git_entries)
}

fn read_git_status(project: &Path) -> HashMap<PathBuf, GitStatus> {
    let output = Command::new("git").args(["-C", project.to_string_lossy().as_ref(), "status", "--porcelain=v1", "--untracked-files=all"]).output();
    let Ok(output) = output else { return HashMap::new() };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut result = HashMap::new();
    for line in text.lines() {
        if line.len() < 4 { continue; }
        let code = &line[..2];
        let path = line[3..].split(" -> ").last().unwrap_or(&line[3..]);
        let status = match code {
            "??" => GitStatus::Untracked,
            c if c.contains('U') => GitStatus::Conflicted,
            c if c.contains('D') => GitStatus::Deleted,
            c if c.contains('R') => GitStatus::Renamed,
            c if c.contains('A') => GitStatus::Added,
            _ => GitStatus::Modified,
        };
        result.insert(project.join(path), status);
    }
    result
}

fn status_for(path: &Path, statuses: &HashMap<PathBuf, GitStatus>) -> Option<GitStatus> {
    statuses.iter().find_map(|(changed, status)| {
        if changed == path || changed.starts_with(path) { Some(*status) } else { None }
    })
}

fn atomic_write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "file path has no name")
    })?;
    let permissions = fs::metadata(path).ok().map(|metadata| metadata.permissions());
    let mut temporary = None;
    for _ in 0..8 {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temporary_name = format!(".{}.nullwave-{}-{sequence}.tmp", name.to_string_lossy(), std::process::id());
        let temporary_path = parent.join(temporary_name);
        match OpenOptions::new().write(true).create_new(true).open(&temporary_path) {
            Ok(mut file) => {
                if let Some(permissions) = permissions.clone() {
                    file.set_permissions(permissions)?;
                }
                let result = file.write_all(contents).and_then(|()| file.sync_all());
                drop(file);
                if let Err(error) = result {
                    let _ = fs::remove_file(&temporary_path);
                    return Err(error);
                }
                temporary = Some(temporary_path);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let temporary = temporary.ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::AlreadyExists, "could not allocate a temporary file")
    })?;
    match fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(temporary);
            Err(error)
        }
    }
}

fn read_git_diff(project: &Path, path: &Path) -> Result<String, String> {
    let relative = path.strip_prefix(project).unwrap_or(path);
    let output = Command::new("git")
        .arg("-C")
        .arg(project)
        .args(["diff", "--no-ext-diff", "--no-color", "HEAD", "--"])
        .arg(relative)
        .output()
        .map_err(|error| format!("无法读取 Git 差异: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let diff = String::from_utf8_lossy(&output.stdout).into_owned();
    if !diff.is_empty() {
        return Ok(diff);
    }
    if read_git_status(project).get(path) == Some(&GitStatus::Untracked) {
        let source = fs::read_to_string(path).map_err(|error| format!("无法读取 {}: {error}", path.display()))?;
        let mut diff = format!("diff --git a/{0} b/{0}\nnew file mode 100644\n--- /dev/null\n+++ b/{0}\n@@ -0,0 +1,{1} @@\n", relative.display(), source.lines().count());
        for line in source.lines() {
            diff.push('+');
            diff.push_str(line);
            diff.push('\n');
        }
        return Ok(diff);
    }
    Ok(String::new())
}

fn language_for(path: &Path) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default() {
        "rs" => "rust", "swift" => "swift", "ts" | "tsx" => "typescript", "js" | "jsx" => "javascript",
        "py" => "python", "go" => "go", "json" => "json", "toml" => "toml", "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown", "css" => "css", "html" | "htm" => "html", "sh" | "zsh" => "shell",
        _ => "text",
    }
}

fn file_glyph(name: &str) -> &'static str {
    match Path::new(name).extension().and_then(|extension| extension.to_str()).unwrap_or_default() {
        "rs" => "◆", "swift" => "◆", "py" => "◇", "js" | "ts" => "◇", "md" => "§", "json" | "toml" => "≡", _ => "·",
    }
}

fn file_color(name: &str) -> gpui::Hsla {
    match Path::new(name).extension().and_then(|extension| extension.to_str()).unwrap_or_default() {
        "rs" => rgb(0xf08c6c).into(), "swift" => rgb(0xf0a66b).into(), "py" => rgb(0x7fcf88).into(),
        "js" | "ts" | "tsx" => rgb(0xe9cf77).into(), "md" => rgb(0x8db8ff).into(), "json" | "toml" => rgb(0xc9a7ff).into(),
        "css" | "html" => rgb(0x72d9dc).into(), _ => rgb(0xc5d8d1).into(),
    }
}

fn git_status_mark(status: GitStatus) -> &'static str {
    match status { GitStatus::Added | GitStatus::Untracked => "A", GitStatus::Deleted => "D", GitStatus::Renamed => "R", GitStatus::Conflicted => "U", GitStatus::Modified => "M" }
}

fn git_status_color(status: GitStatus) -> gpui::Hsla {
    match status { GitStatus::Deleted => rgb(0xf2839a).into(), GitStatus::Conflicted => rgb(0xf2bd73).into(), GitStatus::Added | GitStatus::Untracked => rgb(0x8be4a6).into(), _ => rgb(0xedd27c).into() }
}

fn format_source(language: &str, path: &Path, source: &str) -> Result<String, String> {
    if language == "json" {
        let value = serde_json::from_str::<serde_json::Value>(source)
            .map_err(|error| format!("文件不是有效的 JSON，无法格式化: {error}"))?;
        let mut formatted = serde_json::to_string_pretty(&value)
            .map_err(|error| format!("无法格式化 JSON: {error}"))?;
        formatted.push('\n');
        return Ok(formatted);
    }
    let formatted = match language {
        "python" => format_python(source, path),
        "rust" => run_formatter("rustfmt", &["--emit", "stdout", "--edition", "2024"], source),
        _ => None,
    };
    let normalized = formatted.unwrap_or_else(|| normalize_source(source));
    Ok(normalized)
}

fn format_python(source: &str, path: &Path) -> Option<String> {
    let filename = path.to_string_lossy().into_owned();
    let attempts: [(&str, Vec<String>); 3] = [
        ("ruff", vec!["format".into(), "--stdin-filename".into(), filename, "-".into()]),
        ("black", vec!["--quiet".into(), "--code".into(), "-".into()]),
        ("python3", vec!["-c".into(), "import ast,sys; print(ast.unparse(ast.parse(sys.stdin.read())))".into()]),
    ];
    attempts.iter().find_map(|(program, args)| run_formatter(program, args, source))
}

fn run_formatter(program: &str, arguments: &[impl AsRef<std::ffi::OsStr>], source: &str) -> Option<String> {
    use std::io::Write;
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(source.as_bytes()).ok()?;
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let formatted = String::from_utf8(output.stdout).ok()?;
    (!formatted.is_empty()).then(|| normalize_source(&formatted))
}

fn normalize_source(source: &str) -> String {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let mut result = normalized
        .split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    while result.ends_with("\n\n") {
        result.pop();
    }
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

fn syntax_highlights(source: &str, language: &str) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    if language == "markdown" {
        return crate::input::markdown_highlights(source);
    }

    let mut highlights = Vec::new();
    for (line_offset, line) in source.split_inclusive('\n').map(|line| line.trim_end_matches('\n')).scan(0usize, |offset, line| {
        let current = (*offset, line); *offset += line.len() + 1; Some(current)
    }) {
        let comment = match language { "rust" | "swift" | "python" | "javascript" | "typescript" | "go" | "shell" => line.find("//").or_else(|| if language == "python" || language == "shell" { line.find('#') } else { None }), "css" | "html" => line.find("<!--"), _ => None };
        if let Some(index) = comment { highlights.push((line_offset + index..line_offset + line.len(), HighlightStyle { color: Some(rgb(0x638d82).into()), ..Default::default() })); }
        let keywords = match language { "rust" => &["fn", "let", "pub", "struct", "impl", "use", "match", "async", "await"][..], "python" => &["def", "class", "import", "from", "return", "if", "else", "for", "in"][..], "swift" => &["func", "let", "var", "struct", "class", "import", "if", "else"][..], "javascript" | "typescript" => &["const", "let", "function", "return", "import", "export", "if", "else"][..], _ => &[][..] };
        for keyword in keywords {
            let mut cursor = 0;
            while let Some(index) = line[cursor..].find(keyword) {
                let start = cursor + index;
                let end = start + keyword.len();
                if line.as_bytes().get(start.wrapping_sub(1)).is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_') && line.as_bytes().get(end).is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_') {
                    highlights.push((line_offset + start..line_offset + end, HighlightStyle { color: Some(rgb(0xdca9ff).into()), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }));
                }
                cursor = end;
            }
        }
    }
    highlights.sort_by_key(|(range, _)| range.start);
    highlights
}

fn toolbar_button(label: &'static str, help: &'static str, on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static) -> impl IntoElement {
    div().id(SharedRowId::label(help)).px(px(7.)).py(px(4.)).rounded(px(5.)).cursor_pointer().text_size(px(11.)).text_color(rgb(0x9cebd4)).hover(|style| style.bg(rgb(0x1d4b42))).on_click(on_click).child(label)
}

fn tab_button(label: &'static str, active: bool, on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static) -> impl IntoElement {
    div().id(SharedRowId::label(label)).px(px(9.)).py(px(5.)).rounded(px(6.)).cursor_pointer().text_size(px(11.)).text_color(if active { rgb(0x94f7cb) } else { rgb(0x70968b) }).bg(if active { rgb(0x173d34) } else { rgb(0x00000000) }).on_click(on_click).child(label)
}

struct SharedRowId;
impl SharedRowId {
    fn label(value: &str) -> String { format!("files-{value}") }
    fn new(prefix: &str, path: &Path) -> String { format!("files-{prefix}-{}", path.to_string_lossy()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages_and_colors() {
        assert_eq!(language_for(Path::new("main.rs")), "rust");
        assert_eq!(language_for(Path::new("view.tsx")), "typescript");
        assert_eq!(language_for(Path::new("README.md")), "markdown");
        assert_ne!(file_color("main.rs"), file_color("main.py"));
    }

    #[test]
    fn status_parser_marks_untracked_files() {
        let mut statuses = HashMap::new();
        statuses.insert(PathBuf::from("/tmp/project/new.rs"), GitStatus::Untracked);
        assert_eq!(status_for(Path::new("/tmp/project"), &statuses), Some(GitStatus::Untracked));
    }

    #[test]
    fn json_formatter_sorts_keys_and_ends_with_a_newline() {
        let formatted = format_source("json", Path::new("settings.json"), r#"{"z":1,"a":2}"#).unwrap();
        assert_eq!(formatted, "{\n  \"a\": 2,\n  \"z\": 1\n}\n");
    }
}
