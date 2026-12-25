use super::*;
use crate::app::session_actions::{Choice, EntryId, Naming};

const MENU_WIDTH: f32 = 216.;
const SUB_WIDTH: f32 = 190.;

fn menu_height(terminal: bool, grouped: bool) -> f32 {
    280. + if terminal { 32. } else { 0. } + if grouped { 64. } else { 0. }
}

fn positions(
    (x, y): (f32, f32),
    w: f32,
    h: f32,
    terminal: bool,
    grouped: bool,
    tools: usize,
) -> [(f32, f32); 2] {
    let height = menu_height(terminal, grouped);
    let x = x.max(6.).min(w - MENU_WIDTH - 6.);
    let y = y.max(6.).min(h - height - 6.);
    let sx = if x + MENU_WIDTH + SUB_WIDTH < w - 5. {
        x + MENU_WIDTH - 1.
    } else {
        x - SUB_WIDTH + 1.
    };
    let sy = (y + 142. + if grouped { 64. } else { 0. })
        .min(h - 14. - tools.max(1) as f32 * 32.)
        .max(4.);
    [(x, y), (sx.max(4.), sy)]
}

fn menu_frame((x, y): (f32, f32), width: f32) -> Div {
    at(x, y)
        .occlude()
        .flex()
        .flex_col()
        .w(px(width))
        .p(px(4.))
        .rounded(px(9.))
        .border_1()
        .border_color(rgb(theme_edge()))
        .bg(rgb(theme_panel()))
        .shadow_lg()
}

impl NullwaveApp {
    pub(super) fn project_menu_view(&self, shade: Div, w: f32, h: f32, cx: &Context<Self>) -> Div {
        use file_actions::{MenuChoice::*, MenuTarget};
        let Some(context) = &self.project_menu else {
            return shade;
        };
        let Some(project) = self.projects.iter().find(|p| p.instance == context.owner) else {
            return shade;
        };
        let choices = match &context.target {
            MenuTarget::Project => vec![
                (
                    Pin,
                    if self.pinned_projects.contains(&project.root) {
                        "取消固定"
                    } else {
                        "固定项目"
                    },
                ),
                (Reveal, "在访达中显示"),
                (Refresh, "刷新会话列表"),
                (Scheduled, "查看此项目的定时任务"),
                (NewChat, "新建 Codex 工作台会话"),
                (Archive, "移除项目（可在归档中还原）"),
            ],
            MenuTarget::Files => vec![(Independent, "独立窗口打开"), (Open, "在当前窗口打开")],
            MenuTarget::Entry { path, folder, .. } => {
                let mut items = if *folder {
                    vec![(
                        Open,
                        if project.browser.tree.expanded.contains(path) {
                            "折叠文件夹"
                        } else {
                            "展开文件夹"
                        },
                    )]
                } else {
                    vec![(Independent, "在新窗口打开"), (Open, "在当前窗口打开")]
                };
                items.extend([(Reveal, "在访达中显示"), (CopyPath, "复制路径")]);
                items
            }
        };
        let height = 10. + choices.len() as f32 * 32.;
        let origin = (
            context.at.0.min(w - MENU_WIDTH - 6.).max(6.),
            context.at.1.min(h - height - 6.).max(6.),
        );
        let mut menu = menu_frame(origin, MENU_WIDTH);
        for (choice, title) in choices {
            let ink = if matches!(choice, Archive) {
                theme_palette().swatches[4]
            } else {
                theme_text()
            };
            menu = menu.child(
                action(title, title, cx, move |app, window, cx| {
                    app.project_menu_choice(choice, window, cx)
                })
                .h(px(32.))
                .flex_none()
                .px(px(10.))
                .justify_start()
                .child(label(title, 13., ink)),
            );
        }
        shade.child(menu)
    }

    pub(super) fn session_menu_view(
        &mut self,
        shade: Div,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(target) = self.session_menu.target.as_ref() else {
            return shade;
        };
        let Some(i) = target.locate(&self.projects) else {
            return shade;
        };
        let slot = target.slot(&self.projects[i]);
        let terminal = slot.is_some_and(|s| matches!(s.kind, Kind::Cli(..)));
        let local = matches!(target.entry, EntryId::Live(_))
            && slot.and_then(Slot::conversation_id).is_none();
        let mut tools = Vec::new();
        for index in [0, 1, 5, 3, 4, 6, 7] {
            if self.visible & (1 << index) == 0 {
                continue;
            }
            if index == 0 {
                tools.push((index, false, "Codex"));
            }
            tools.push((index, true, TOOLS[index].1));
        }
        let grouped = self.projects[i].group_for(&target.entry).is_some();
        let [origin, sub] = positions(self.session_menu.at, w, h, terminal, grouped, tools.len());
        let mut menu = menu_frame(origin, MENU_WIDTH);
        for (choice, title, icon) in [
            (Choice::Rename, "重命名", "pencil"),
            (Choice::NewGroup, "新建分组…", "folder.badge.plus"),
            (Choice::RenameGroup, "重命名分组…", "pencil"),
            (Choice::Ungroup, "移出分组", "folder"),
            (Choice::Prompts, "提示词足迹", "clock.arrow.circlepath"),
            (
                Choice::CopyId,
                if local {
                    "复制 Nullwave 会话 ID"
                } else {
                    "复制 Session ID"
                },
                "square.on.square",
            ),
            (Choice::Reviews, "发起审查", "sparkles"),
            (Choice::Handoff, "交接至新会话…", "return"),
            (Choice::Split, "移至下方分屏", "rectangle.split.1x2"),
            (Choice::Archive, "归档会话", "archivebox"),
            (Choice::Close, "关闭会话", "xmark"),
        ] {
            if (choice == Choice::Split && !terminal)
                || (!grouped && matches!(choice, Choice::RenameGroup | Choice::Ungroup))
            {
                continue;
            }
            if choice == Choice::Reviews
                || choice == Choice::Split
                || (choice == Choice::Archive && !terminal)
            {
                menu = menu.child(div().h(px(1.)).mx(px(5.)).my(px(3.)).bg(rgb(theme_edge())));
            }
            let reviews = choice == Choice::Reviews;
            menu = menu.child(
                action(title, title, cx, move |app, _, cx| {
                    app.session_choice(choice, cx)
                })
                .h(px(32.))
                .flex_none()
                .gap(px(10.))
                .px(px(10.))
                .on_hover(cx.listener(move |app, over: &bool, _, cx| {
                    if *over && app.session_menu.reviews != reviews {
                        app.session_menu.reviews = reviews;
                        cx.notify();
                    }
                }))
                .when(reviews && self.session_menu.reviews, |d| {
                    d.bg(preferences::surface_ink(theme_accent(), 0.12))
                })
                .child(self.symbol(
                    icon,
                    13,
                    if reviews {
                        theme_accent()
                    } else {
                        theme_text()
                    },
                    15.,
                    window,
                ))
                .child(label(title, 13., theme_text()).flex_1())
                .when(reviews, |d| {
                    d.child(self.symbol("chevron.right", 10, theme_accent(), 12., window))
                }),
            );
        }
        let shade = shade.child(menu);
        if !self.session_menu.reviews {
            return shade;
        }
        let mut second = menu_frame(sub, SUB_WIDTH);
        if tools.is_empty() {
            second = second.child(row().h(px(32.)).px(px(9.)).child(label(
                "没有显示中的 Agent",
                11.,
                theme_muted(),
            )));
        }
        for (tool, cli, name) in tools {
            let available = self.tools[tool].is_some();
            second = second.child(
                action(name, format!("用 {name} 审查"), cx, move |app, _, cx| {
                    if available {
                        app.session_choice(Choice::Review(tool, cli), cx)
                    }
                })
                .h(px(32.))
                .px(px(9.))
                .gap(px(8.))
                .child(self.art.element(
                    Art::Tool(
                        tool,
                        if cli {
                            crate::quartz::dial::COLORS[tool]
                        } else {
                            theme_accent()
                        },
                    ),
                    16.,
                    16.,
                    window,
                ))
                .child(label(name, 13., theme_text()).flex_1())
                .when(!available, |d| {
                    d.opacity(0.55).child(label("未安装", 11., theme_muted()))
                }),
            );
        }
        shade.child(second)
    }

    pub(super) fn rename_view(
        &mut self,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let (title, hint, confirm) = match self.session_menu.naming {
            Naming::Session => ("重命名会话", "会话名称", "保存"),
            Naming::NewGroup => ("新建会话分组", "分组名称", "创建"),
            Naming::RenameGroup(_) => ("重命名分组", "分组名称", "保存"),
        };
        let problem = !self.session_menu.problem.is_empty();
        let enabled = !self.session_menu.saving && !self.session_menu.name.trim().is_empty();
        at(
            (w - 345.) / 2.,
            (h - if problem { 151. } else { 125. }) / 2.,
        )
        .flex()
        .flex_col()
        .occlude()
        .w(px(345.))
        .p(px(16.))
        .gap(px(12.))
        .rounded(px(9.))
        .bg(rgb(theme_panel()))
        .border_1()
        .border_color(theme_highlight(33))
        .child(
            row()
                .gap(px(7.))
                .child(self.symbol("pencil", 13, theme_text(), 17., window))
                .child(label(title, 14., theme_text()).font_weight(Weight::BOLD)),
        )
        .child(
            row()
                .h(px(26.))
                .px(px(7.))
                .rounded(px(6.))
                .bg(rgb(theme_raised()))
                .border_1()
                .border_color(rgb(theme_accent()))
                .child(self.input(Field::SessionTitle, hint, cx)),
        )
        .when(problem, |d| {
            d.child(label(self.session_menu.problem.clone(), 11., AMBER))
        })
        .child(
            row()
                .justify_end()
                .gap(px(8.))
                .child(
                    button("取消", Action::Panel(Panel::Rename), cx)
                        .h(px(24.))
                        .w(px(52.))
                        .bg(theme_highlight(36))
                        .child(label("取消", 13., theme_text())),
                )
                .child(
                    action("save-name", "保存名称", cx, move |a, _, cx| {
                        if enabled {
                            a.save_session_name(cx)
                        }
                    })
                    .h(px(24.))
                    .px(px(13.))
                    .bg(theme_highlight(48))
                    .when(!enabled, |d| d.opacity(0.48))
                    .child(label(
                        if self.session_menu.saving {
                            "保存中…"
                        } else {
                            confirm
                        },
                        13.,
                        if theme_palette().light {
                            theme_text()
                        } else {
                            0xffffff
                        },
                    )),
                ),
        )
    }
}

#[test]
fn review_menu_fits_at_all_four_window_edges() {
    for (w, h) in [(800., 510.), (1340., 824.)] {
        for pt in [(0., 0.), (w, 0.), (w, h), (0., h)] {
            for terminal in [true, false] {
                let [(x, y), (sx, sy)] = positions(pt, w, h, terminal, true, 8);
                assert!(
                    x >= 6.
                        && x + MENU_WIDTH <= w - 6.
                        && y >= 6.
                        && y + menu_height(terminal, true) <= h - 6.
                );
                assert!(sx >= 4. && sx + SUB_WIDTH <= w - 4. && sy >= 4. && sy + 266. <= h - 4.);
                assert!(sx + SUB_WIDTH <= x + 1. || x + MENU_WIDTH <= sx + 1.);
            }
        }
    }
}
