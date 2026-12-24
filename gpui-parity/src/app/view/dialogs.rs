use super::*;
use std::path::Path;

fn project_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn tool_title(id: &str) -> &str {
    if id == "codex" {
        return "Codex";
    }
    TOOLS
        .iter()
        .find(|tool| tool.0 == id)
        .map_or(id, |tool| tool.1)
}
fn terminal_title(tab: &store::Tab) -> String {
    tab.name
        .as_deref()
        .unwrap_or_else(|| tool_title(&tab.tool))
        .to_owned()
}
fn section(title: &'static str) -> Div {
    label(title, 11., theme_muted())
        .font_weight(Weight::SEMIBOLD)
        .font_family(MONO)
        .px(px(2.))
        .pt(px(3.))
        .flex_none()
}
struct ArchiveRow {
    title: String,
    subtitle: String,
    icon: &'static str,
    color: u32,
    restore: Action,
    delete: Action,
}
impl NullwaveApp {
    pub(super) fn symbol(
        &mut self,
        name: &'static str,
        points: u8,
        color: u32,
        size: f32,
        window: &mut Window,
    ) -> impl IntoElement + use<> {
        self.art
            .element(Art::Symbol(name, points, color), size, size, window)
    }
    fn archive_row(
        &mut self,
        item: ArchiveRow,
        index: usize,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let ArchiveRow {
            title,
            subtitle,
            icon,
            color,
            restore,
            delete,
        } = item;
        row()
            .gap(px(10.))
            .p(px(8.))
            .flex_none()
            .rounded(px(10.))
            .border_1()
            .border_color(rgba((theme_edge() << 8) | 217))
            .bg(rgb(blend(theme_panel(), theme_base(), 0.77)))
            .child(
                row()
                    .flex_none()
                    .justify_center()
                    .size(px(28.))
                    .rounded(px(8.))
                    .bg(rgba((color << 8) | 31))
                    .child(self.symbol(icon, 14, color, 24., window)),
            )
            .child(
                col()
                    .flex_1()
                    .gap(px(3.))
                    .child(label(title, 12., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(subtitle, 10., theme_muted()).font_family(MONO)),
            )
            .child(
                action((icon, index), "还原", cx, move |app, _, cx| {
                    app.act(restore, cx)
                })
                .flex_none()
                .w(px(50.))
                .h(px(24.))
                .rounded(px(6.))
                .bg(theme_highlight(41))
                .child(label("还原", 13., theme_text())),
            )
            .child(
                action(
                    format!("trash-{icon}-{index}"),
                    "永久删除",
                    cx,
                    move |app, _, cx| app.act(delete, cx),
                )
                .flex_none()
                .size(px(28.))
                .rounded(px(8.))
                .bg(rgba(0xff453a1a))
                .child(self.symbol("trash", 12, 0xff453a, 20., window)),
            )
    }
    pub(super) fn archive_panel(
        &mut self,
        shade: Div,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let threads = self.archived_threads();
        let terminals = self.archived_terminals();
        let count = threads.len() + terminals.len();
        let green = theme_accent();
        let width = (w - 40.).min(500.);
        let height = 520.;
        let header = row()
            .gap(px(10.))
            .flex_none()
            .h(px(19.))
            .child(self.symbol("archivebox.fill", 13, green, 16., window))
            .child(label("归档", 16., theme_text()).font_weight(Weight::BOLD))
            .child(div().flex_1())
            .when(self.current.is_some(), |d| {
                d.child(chip("归档当前项目", cx, |a, _, cx| {
                    a.act(Action::ArchiveProject, cx)
                }))
            })
            .child(
                label(
                    format!("项目 {} · 会话 {count}", self.archives.len()),
                    10.,
                    theme_muted(),
                )
                .font_family(MONO),
            )
            .child(
                button("关闭归档", Action::Panel(Panel::Archive), cx)
                    .size(px(16.))
                    .child(self.symbol("xmark", 12, theme_text(), 16., window)),
            );
        let mut rows = col()
            .id("archive-list")
            .overflow_y_scroll()
            .flex_1()
            .gap(px(12.));
        if self.archives.is_empty() && count == 0 {
            rows = rows.child(
                col()
                    .items_center()
                    .gap(px(9.))
                    .py(px(30.))
                    .child(self.symbol("archivebox", 27, theme_muted(), 28., window))
                    .child(label("暂无归档", 14., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "移除项目或归档会话后，会在这里保留并支持还原。",
                        11.,
                        theme_muted(),
                    )),
            );
        }
        if !self.archives.is_empty() {
            rows = rows.child(section("已归档项目"));
        }
        for i in 0..self.archives.len() {
            let path = &self.archives[i].path;
            rows = rows.child(self.archive_row(
                ArchiveRow {
                    title: project_name(path),
                    subtitle: path.display().to_string(),
                    icon: "folder.fill",
                    color: green,
                    restore: Action::ArchiveRestoreProject(i),
                    delete: Action::ArchiveDeleteProject(i),
                },
                i,
                window,
                cx,
            ));
        }
        if !threads.is_empty() {
            rows = rows.child(section("已归档会话"));
        }
        for (i, item) in threads.into_iter().enumerate() {
            rows = rows.child(self.archive_row(
                ArchiveRow {
                    title: item.row.title,
                    subtitle: project_name(&item.project),
                    icon: "bubble.left.and.bubble.right.fill",
                    color: theme_accent(),
                    restore: Action::ArchiveRestoreThread(i),
                    delete: Action::ArchiveDeleteThread(i),
                },
                i,
                window,
                cx,
            ));
        }
        if !terminals.is_empty() {
            rows = rows.child(section("已归档终端"));
        }
        for (i, item) in terminals.into_iter().enumerate() {
            rows = rows.child(self.archive_row(
                ArchiveRow {
                    title: terminal_title(&item.tab),
                    subtitle: format!(
                        "{} · {}",
                        project_name(&item.project),
                        tool_title(&item.tab.tool)
                    ),
                    icon: "terminal.fill",
                    color: AMBER,
                    restore: Action::ArchiveRestoreTerminal(i),
                    delete: Action::ArchiveDeleteTerminal(i),
                },
                i,
                window,
                cx,
            ));
        }
        let shade = shade.child(
            col()
                .absolute()
                .left(px((w - width) / 2.))
                .top(px(((h - height) / 2.).max(20.)))
                .w(px(width))
                .h(px(height))
                .occlude()
                .p(px(19.))
                .gap(px(14.))
                .rounded(px(16.))
                .bg(rgb(theme_panel()))
                .border_1()
                .border_color(rgb(theme_edge()))
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(-12.), rgba(0x00000059).into())
                        .blur_radius(px(28.)),
                ])
                .child(header)
                .child(rows),
        );
        let Some(target) = &self.archive_delete else {
            return shade;
        };
        let title = match target {
            ArchiveDeleteTarget::Project(path) => project_name(path),
            ArchiveDeleteTarget::Thread(item) => item.row.title.clone(),
            ArchiveDeleteTarget::Terminal(item) => terminal_title(&item.tab),
        };
        shade.child(row().absolute().inset_0().occlude().justify_center().bg(rgba(0x00000064)).child(
            col().w(px(340.)).gap(px(14.)).rounded(px(16.)).p(px(20.)).bg(rgb(theme_raised())).shadow_lg()
                .child(label(format!("永久删除“{title}”？"),14.,theme_text()).font_weight(Weight::BOLD))
                .child(div().text_size(px(12.)).child("此操作会从归档中移除该项目或会话，无法通过归档还原。项目目录和源文件不会删除。"))
                .child(row().justify_end().gap(px(8.)).child(chip("取消",cx,|a,_,cx|a.act(Action::ArchiveCancelDelete,cx)))
                    .child(chip("永久删除",cx,|a,_,cx|a.act(Action::ArchiveConfirmDelete,cx)).bg(rgb(0xc93832)).text_color(rgb(0xffffff))))))
    }
    fn fill_prompt(
        &mut self,
        owner: Uuid,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self
            .project()
            .and_then(Project::active)
            .filter(|s| s.id == owner)
        else {
            return;
        };
        if text.len() > 65536 {
            self.notice = "提示词超过 64 KiB，无法回填".into();
            return;
        }
        match &slot.kind {
            Kind::Chat(c) if !c.writable() => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                self.panel = None;
                self.notice = "已复制提示词".into();
            }
            Kind::Chat(c) if !c.draft.is_empty() && c.draft != text => {
                let previous = c.draft.clone();
                let replacement = text.to_owned();
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    "替换当前草稿？",
                    Some("当前会话有未发送的内容。"),
                    &[
                        gpui::PromptButton::cancel("保留草稿"),
                        gpui::PromptButton::new("替换草稿"),
                    ],
                    cx,
                );
                let request = self.panel_revision.next();
                cx.spawn(async move |this, cx| {
                    if let Ok(1) = answer.await {
                        let _ = this.update(cx, |app, cx| {
                            if app.panel == Some(Panel::Prompts)
                                && app.panel_revision.accepts(&request)
                                && let Some(p) = app.project_mut()
                                && p.recall_draft(owner, &previous, replacement)
                            {
                                app.finish_recall(Field::Composer, cx);
                            }
                        });
                    }
                })
                .detach();
            }
            Kind::Chat(_) => {
                let project = self.project_mut().unwrap();
                project.chat_mut().unwrap().draft = text.to_owned();
                self.finish_recall(Field::Composer, cx);
            }
            Kind::Cli(tool, _) => {
                let shell = TOOLS[*tool].0 == "shell";
                let Some(t) = self.terminal_mut(owner) else {
                    return;
                };
                if let Err(err) = t.paste_prompt(text, shell) {
                    self.notice = err.to_string();
                    return;
                }
                self.finish_recall(Field::Terminal(owner), cx);
            }
        }
    }

    fn finish_recall(&mut self, field: Field, cx: &mut Context<Self>) {
        if let Some(project) = self.project_mut() {
            project.files = false;
            project.browser.cancel();
        }
        self.panel = None;
        self.panel_revision.cancel();
        self.notice.clear();
        self.focus(field);
        self.selection = usize::MAX..usize::MAX;
        cx.notify();
    }

    pub(super) fn prompt_drawer(&mut self, w: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let slot = self.project().and_then(Project::active);
        let owner = slot.map(|s| s.id);
        let (name, prompts) = match slot.map(|s| &s.kind) {
            Some(Kind::Chat(chat)) => (
                chat.agent.title(),
                chat.messages
                    .iter()
                    .filter(|(role, _)| role == "你")
                    .map(|(_, text)| text.clone())
                    .collect::<Vec<_>>(),
            ),
            Some(Kind::Cli(tool, term)) => (
                tool_title(TOOLS[*tool].0),
                term.iter().flat_map(|t| t.prompts()).cloned().collect(),
            ),
            None => ("Codex", Vec::new()),
        };
        let mut drawer = col()
            .absolute()
            .occlude()
            .right(px(9.))
            .top(px(45.))
            .bottom(px(9.))
            .w(px(385f32.min(w * 0.42)))
            .p(px(12.))
            .gap(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme_highlight(33))
            .bg(preferences::surface_ink(theme_panel(), 0.98))
            .child(
                row()
                    .gap(px(8.))
                    .child(self.symbol("clock.arrow.circlepath", 13, theme_text(), 17., window))
                    .child(label("Prompts", 13., theme_text()).font_weight(Weight::BOLD))
                    .child(label(prompts.len().to_string(), 13., theme_muted()))
                    .child(div().flex_1())
                    .child(
                        button("关闭提示词足迹", Action::Panel(Panel::Prompts), cx)
                            .size(px(16.))
                            .child(self.symbol("xmark", 12, theme_text(), 16., window)),
                    ),
            )
            .child(label(format!("{name} · 当前会话"), 10., theme_muted()))
            .child(div().h(px(1.)).bg(rgb(theme_edge())).flex_none());
        if prompts.is_empty() {
            drawer = drawer.child(label("当前会话还没有提示词", 13., theme_muted()));
        }
        let mut list = col()
            .id("prompt-history")
            .overflow_y_scroll()
            .flex_1()
            .gap(px(8.));
        for (i, text) in prompts.into_iter().enumerate() {
            let Some(owner) = owner else { break };
            let fill = text.clone();
            let copy = text.clone();
            list = list.child(
                action(
                    ("fill-prompt", i),
                    if self.chat().is_some_and(|c| !c.writable()) {
                        "复制提示词"
                    } else {
                        "填回输入框"
                    },
                    cx,
                    move |app, w, cx| {
                        app.fill_prompt(owner, &fill, w, cx);
                    },
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |app, _, w, cx| {
                        let copy = copy.clone();
                        app.popup_options(
                            w,
                            cx,
                            usize::MAX,
                            vec!["复制".into()],
                            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy)),
                        );
                        cx.stop_propagation();
                    }),
                )
                .flex_col()
                .items_start()
                .flex_none()
                .w_full()
                .gap(px(6.))
                .p(px(10.))
                .bg(theme_highlight(14))
                .child(label(format!("#{}", i + 1), 10., theme_muted()).font_family(MONO))
                .child(div().w_full().line_clamp(6).child(text)),
            );
        }
        drawer.child(list)
    }
}

impl Project {
    fn recall_draft(&mut self, owner: Uuid, previous: &str, replacement: String) -> bool {
        if self.selected != Some(owner) || replacement.len() > 65536 {
            return false;
        }
        let Some(c) = self.chat_mut() else {
            return false;
        };
        if c.draft != previous {
            return false;
        }
        c.draft = replacement;
        true
    }
}

#[test]
fn replacing_a_prompt_never_clobbers_a_new_draft_or_another_slot() {
    let mut project = Project::new("/example".into());
    let slot = Slot::new(Kind::Chat(Chat {
        draft: "第一条".into(),
        ..Default::default()
    }));
    let owner = slot.id;
    project.slots.push(slot);
    project.selected = Some(owner);
    assert!(!project.recall_draft(Uuid::new_v4(), "第一条", "别的会话".into()));
    assert!(!project.recall_draft(owner, "旧草稿", "覆盖".into()));
    assert_eq!(project.chat_mut().unwrap().draft, "第一条");
    assert!(project.recall_draft(owner, "第一条", "从历史回填".into()));
    assert_eq!(project.chat_mut().unwrap().draft, "从历史回填");
}
