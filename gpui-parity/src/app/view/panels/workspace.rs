use super::*;
use crate::app::room::Filter;
use workbench_core::collaboration::store::RoomRun;

// Collaboration room type scale. Keeping the scale in one place makes the
// hierarchy intentional and prevents metadata from competing with content.
const ROOM_TITLE_SIZE: f32 = 21.;
const ROOM_SECTION_SIZE: f32 = 16.;
const ROOM_BODY_SIZE: f32 = 15.;
const ROOM_META_SIZE: f32 = 13.;
const ROOM_TINY_SIZE: f32 = 12.;

fn relative_luminance(color: u32) -> f32 {
    let channel = |shift| {
        let value = ((color >> shift) & 0xffu32) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(foreground: u32, background: u32) -> f32 {
    let (lighter, darker) = {
        let foreground = relative_luminance(foreground);
        let background = relative_luminance(background);
        if foreground >= background {
            (foreground, background)
        } else {
            (background, foreground)
        }
    };
    (lighter + 0.05) / (darker + 0.05)
}

fn contrast_text(backgrounds: &[u32]) -> u32 {
    let minimum_contrast = |foreground| {
        backgrounds
            .iter()
            .map(|background| contrast_ratio(foreground, *background))
            .fold(f32::INFINITY, f32::min)
    };
    let dark = 0x141923;
    let light = 0xffffff;
    if minimum_contrast(dark) >= minimum_contrast(light) {
        dark
    } else {
        light
    }
}

fn task_button_backgrounds(accent: u32, success: u32, text: u32, light_theme: bool) -> [u32; 4] {
    let shade = |color| {
        if light_theme {
            blend(color, 0x000000, 0.16)
        } else {
            color
        }
    };
    [
        shade(accent),
        shade(blend(accent, success, 0.34)),
        shade(blend(accent, text, 0.12)),
        shade(blend(accent, success, 0.42)),
    ]
}

/// Shared visual language for the collaboration room.  The room deliberately
/// uses a restrained two-tone gradient instead of a different fill for every
/// card.  This keeps the hierarchy readable in light and dark themes while
/// still giving the shell a little depth.
fn room_surface(surface: Div, accent: Option<u32>) -> Div {
    let tint = accent.unwrap_or(theme_edge());
    let amount = if accent.is_some() { 0.085 } else { 0.035 };
    surface
        .rounded(px(11.))
        .bg(gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(rgb(blend(theme_panel(), tint, amount)), 0.),
            gpui::linear_color_stop(rgb(blend(theme_panel(), theme_raised(), 0.68)), 1.),
        ))
        .border_1()
        .border_color(rgb(if accent.is_some() {
            blend(theme_edge(), tint, 0.35)
        } else {
            theme_edge()
        }))
        .hover(|d| d.border_color(rgb(blend(theme_edge(), tint, 0.5))))
}

fn room_pill(value: impl Into<gpui::SharedString>, ink: u32) -> Div {
    label(value, ROOM_META_SIZE, ink)
        .font_weight(Weight::MEDIUM)
        .px(px(8.))
        .py(px(3.))
        .rounded_full()
        .bg(rgba((ink << 8) | 0x1e))
}

fn room_status_pill(value: impl Into<gpui::SharedString>, ink: u32) -> Div {
    room_pill(value, ink)
        .border_1()
        .border_color(rgba((ink << 8) | 0x48))
}

fn room_excerpt(value: &Value) -> String {
    let content = value["content"].as_str().unwrap_or_default();
    content[..content.floor_char_boundary(320.min(content.len()))].to_owned()
}

mod tables;
use tables::*;

fn status_text(status: &str) -> (&'static str, u32) {
    let ink = match status {
        "failed" | "interrupted" | "rejected" | "revoked" => theme_palette().swatches[4],
        "waiting_user" | "waiting" | "blocked" | "pending_review" | "pending" | "proposed"
        | "changes_requested" | "indeterminate" => theme_palette().swatches[3],
        "accepted" | "completed" | "approved" | "active" | "available" | "ready" => theme_success(),
        "running" | "busy" | "collaborating" | "converging" | "in_progress" => theme_accent(),
        _ => theme_muted(),
    };
    (room::status_title(status), ink)
}
impl NullwaveApp {
    fn room_tabs(&self, cx: &Context<Self>) -> Div {
        let mut tabs = col()
            .w_full()
            .flex_none()
            .gap(px(7.))
            .px(px(9.))
            .py(px(10.));
        let add_group = |tabs: Div,
                         title: &'static str,
                         sections: &[(RoomSection, &'static str)]|
         -> Div {
            let group_id = format!("room-nav-{title}");
            let collapsed = self.room.collapsed_sections.contains(&group_id);
            let toggle_id = group_id.clone();
            let mut group = col().w_full().flex_none().gap(px(1.)).child(
                action(
                    gpui::SharedString::from(format!("room-nav-group-{title}")),
                    format!("{}导航分组", if collapsed { "展开" } else { "收起" }),
                    cx,
                    move |app, _, cx| {
                        if !app.room.collapsed_sections.remove(&toggle_id) {
                            app.room.collapsed_sections.insert(toggle_id.clone());
                        }
                        cx.notify();
                    },
                )
                .justify_start()
                .w_full()
                .px(px(4.))
                .pb(px(3.))
                .child(label(title, ROOM_META_SIZE, theme_muted()).font_weight(Weight::SEMIBOLD))
                .child(div().flex_1())
                .child(label(
                    if collapsed { "›" } else { "⌄" },
                    ROOM_TINY_SIZE,
                    theme_accent(),
                )),
            );
            if !collapsed {
                for &(section, name) in sections {
                    let active = self.room_section == section;
                    let title = if section == RoomSection::Inbox {
                        format!("收件箱  {}", self.room.unread())
                    } else {
                        name.to_owned()
                    };
                    group = group.child(
                        action(
                            ("room-section", section as usize),
                            title.clone(),
                            cx,
                            move |a, _, cx| a.room_navigate(section, cx),
                        )
                        .justify_start()
                        .w_full()
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .when(active, |d| {
                            d.bg(gpui::linear_gradient(
                                90.,
                                gpui::linear_color_stop(theme_tint(theme_accent(), 48), 0.),
                                gpui::linear_color_stop(theme_tint(theme_accent(), 20), 1.),
                            ))
                            .border_1()
                            .border_color(theme_tint(theme_accent(), 80))
                        })
                        .child(label(
                            title,
                            14.,
                            if active { theme_accent() } else { theme_text() },
                        )),
                    );
                }
            }
            tabs.child(group)
        };
        tabs = add_group(
            tabs,
            "工作区",
            &[
                (RoomSection::Tasks, "任务总览"),
                (RoomSection::Inbox, "收件箱"),
            ],
        );
        tabs = add_group(
            tabs,
            "当前任务",
            &[
                (RoomSection::Discussion, "讨论"),
                (RoomSection::TaskGraph, "任务关系"),
                (RoomSection::Artifacts, "共享产物"),
                (RoomSection::Timeline, "活动时间线"),
            ],
        );
        tabs = add_group(
            tabs,
            "工作区管理",
            &[
                (RoomSection::Agents, "成员与角色"),
                (RoomSection::Memory, "项目记忆"),
                (RoomSection::Capabilities, "能力包"),
            ],
        );
        tabs
    }
    fn room_header(
        &self,
        project: String,
        compact: bool,
        can_inspect: bool,
        agents: bool,
        cx: &Context<Self>,
    ) -> Div {
        let task = self
            .room_task_id
            .as_deref()
            .and_then(|id| self.collaboration.iter().find(|t| t.id == id));
        let detail = !matches!(
            self.room_section,
            RoomSection::Tasks | RoomSection::Inbox | RoomSection::Memory
        );
        let [task_start, task_end, task_hover_start, task_hover_end] = task_button_backgrounds(
            theme_accent(),
            theme_success(),
            theme_text(),
            theme_palette().light,
        );
        let new_task_text =
            contrast_text(&[task_start, task_end, task_hover_start, task_hover_end]);
        row()
            .w_full()
            .flex_none()
            .h(px(58.))
            .gap(px(7.))
            .px(px(9.))
            .py(px(7.))
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(rgb(blend(theme_base(), theme_accent(), 0.045)), 0.),
                gpui::linear_color_stop(rgb(blend(theme_base(), theme_raised(), 0.76)), 1.),
            ))
            .border_b_1()
            .border_color(rgb(theme_edge()))
            .when(!compact, |d| {
                d.child(label(project, ROOM_META_SIZE, theme_muted()).max_w(px(150.)))
                    .child(label("/", ROOM_BODY_SIZE, theme_muted()))
            })
            .child(
                action("room-home", "返回协作室概览", cx, |a, _, cx| {
                    a.room_navigate(RoomSection::Tasks, cx)
                })
                .flex_none()
                .px(px(9.))
                .h(px(34.))
                .rounded_full()
                .bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(theme_tint(theme_accent(), 45), 0.),
                    gpui::linear_color_stop(theme_tint(theme_accent(), 17), 1.),
                ))
                .border_1()
                .border_color(theme_tint(theme_accent(), 75))
                .child(
                    label("协作室", ROOM_SECTION_SIZE, theme_accent())
                        .font_weight(Weight::SEMIBOLD),
                ),
            )
            .when_some(task.filter(|_| detail), |d, t| {
                let mut d = d.child(label("/", ROOM_BODY_SIZE, theme_muted()));
                if let Some(parent) = t.parent_id.clone().filter(|_| !compact) {
                    let name = self
                        .collaboration
                        .iter()
                        .find(|r| r.id == parent)
                        .map(|r| r.title.as_str())
                        .unwrap_or("父任务")
                        .to_owned();
                    d = d
                        .child(
                            action(
                                "room-parent",
                                format!("打开父任务 {name}"),
                                cx,
                                move |a, _, cx| a.room_show_task(&parent, cx),
                            )
                            .max_w(px(130.))
                            .child(label(
                                name,
                                ROOM_BODY_SIZE,
                                theme_muted(),
                            )),
                        )
                        .child(label("/", ROOM_BODY_SIZE, theme_muted()));
                }
                let id = t.id.clone();
                d.child(
                    action(
                        "room-current-task",
                        "返回任务讨论",
                        cx,
                        move |a, _, cx| a.room_show_task(&id, cx),
                    )
                    .min_w_0()
                    .child(label(
                        t.title.clone(),
                        ROOM_SECTION_SIZE,
                        theme_text(),
                    )),
                )
            })
            .when_some(
                task.filter(|_| detail && !compact && self.room_section != RoomSection::Discussion),
                |d, t| {
                    let (status, ink) = status_text(&t.status);
                    let runs = self
                        .collaboration_snapshot
                        .as_ref()
                        .map(|snapshot| {
                            snapshot
                                .dock
                                .iter()
                                .filter(|run| run.task_id == t.id)
                                .count()
                        })
                        .unwrap_or_default();
                    d.child(room_status_pill(
                        if runs > 0 {
                            format!("{status} · {runs} 个运行")
                        } else {
                            status.to_owned()
                        },
                        ink,
                    ))
                },
            )
            .child(div().flex_1())
            .when(self.room_section == RoomSection::Discussion, |d| {
                d.child(self.room_task_controls(compact, cx))
            })
            .when(
                self.room_section == RoomSection::Discussion && can_inspect,
                |d| {
                    d.child(
                        action(
                            "room-inspector-toggle",
                            if self.room.inspector_collapsed {
                                "打开右侧检查器"
                            } else {
                                "收起右侧检查器"
                            },
                            cx,
                            |app, _, cx| {
                                app.room.inspector_collapsed = !app.room.inspector_collapsed;
                                cx.notify();
                            },
                        )
                        .h(px(26.))
                        .px(px(7.))
                        .rounded_full()
                        .hover(|d| d.bg(theme_tint(theme_accent(), 18)))
                        .child(label(
                            if self.room.inspector_collapsed {
                                "检查器"
                            } else {
                                "收起"
                            },
                            ROOM_META_SIZE,
                            theme_muted(),
                        )),
                    )
                },
            )
            .when(agents && task.is_some() && detail, |d| {
                d.child(
                    action("room-run-agent-menu", "启动成员", cx, |a, _, cx| {
                        a.act(Action::RoomToggleAgentMenu, cx)
                    })
                    .h(px(26.))
                    .px(px(7.))
                    .flex_none()
                    .child(label("启动成员", ROOM_BODY_SIZE, theme_accent())),
                )
            })
            .child(
                action("room-invite", "邀请成员", cx, |a, _, cx| {
                    a.act(Action::RoomInvite, cx)
                })
                .h(px(26.))
                .flex_none()
                .px(px(6.))
                .child(label("邀请", ROOM_BODY_SIZE, theme_text())),
            )
            .child(
                action_base("room-create-header", "新建任务", cx, |a, _, cx| {
                    a.act(Action::RoomNew, cx)
                })
                .flex_none()
                .h(px(27.))
                .px(px(9.))
                .rounded_full()
                .bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(rgb(task_start), 0.),
                    gpui::linear_color_stop(rgb(task_end), 1.),
                ))
                .border_1()
                .border_color(rgb(blend(theme_accent(), theme_text(), 0.24)))
                .hover(|d| {
                    d.bg(gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(rgb(task_hover_start), 0.),
                        gpui::linear_color_stop(rgb(task_hover_end), 1.),
                    ))
                    .border_color(rgb(blend(
                        theme_accent(),
                        theme_text(),
                        0.36,
                    )))
                })
                .child(
                    label("＋ 新建任务", ROOM_BODY_SIZE, new_task_text).font_weight(Weight::MEDIUM),
                ),
            )
    }
    fn room_task_rows(&self, home: bool, cx: &Context<Self>) -> Div {
        let mut tree = col().w_full().flex_none().when(home, |d| {
            d.rounded(px(11.))
                .bg(rgb(theme_panel()))
                .border_1()
                .border_color(rgb(theme_edge()))
                .overflow_hidden()
        });
        let filtering = !self.room.query.trim().is_empty() || self.room.filter != Filter::All;
        let candidates = self.room.quick_open_candidates.as_ref();
        let nodes = room::tree(
            &self.collaboration,
            &self.room.collapsed,
            &self.room.query,
            self.room.filter,
        )
        .into_iter()
        .filter(|node| {
            candidates.is_none_or(|ids| {
                self.collaboration
                    .get(node.index)
                    .is_some_and(|task| ids.iter().any(|id| id == &task.id))
            })
        })
        .collect::<Vec<_>>();
        let has_nodes = !nodes.is_empty();
        if nodes.is_empty() && !self.room.loading {
            tree = tree.child(
                label(
                    if filtering {
                        "没有匹配的任务"
                    } else if self.project().is_none() {
                        "请先打开项目"
                    } else {
                        "还没有任务，点击右上角新建"
                    },
                    ROOM_BODY_SIZE,
                    theme_muted(),
                )
                .py(px(12.)),
            );
        }
        for n in nodes {
            let task = &self.collaboration[n.index];
            let id = task.id.clone();
            let (status, ink) = status_text(&task.status);
            let selected = !home
                && Some(&id) == self.room_task_id.as_ref()
                && self.room_section != RoomSection::Tasks;
            let focused = self.room.task_cursor.as_deref() == Some(id.as_str());
            let mut line = row()
                .w_full()
                .flex_none()
                .h(px(if home { 56. } else { 36. }))
                .gap(px(3.))
                .pl(px(4. + n.depth.min(if home { 10 } else { 5 }) as f32 * 10.))
                .pr(px(5.))
                .when(home, |d| {
                    d.border_b_1()
                        .border_color(theme_tint(theme_edge(), 170))
                        .px(px(12.))
                        .pl(px(12. + n.depth.min(10) as f32 * 12.))
                })
                .when(!home, |d| d.rounded(px(6.)))
                .when(selected || focused, |d| {
                    d.bg(theme_tint(theme_accent(), 26))
                })
                .hover(|d| d.bg(theme_tint(theme_accent(), 16)));
            if n.has_children && !filtering {
                let folded = self.room.collapsed.contains(&id);
                let key = id.clone();
                line = line.child(
                    action(
                        gpui::SharedString::from(format!("room-fold-{home}-{id}")),
                        format!(
                            "{}子任务 {}",
                            if folded { "展开" } else { "收起" },
                            task.title
                        ),
                        cx,
                        move |a, _, _| {
                            if a.collaboration.iter().any(|r| r.id == key)
                                && !a.room.collapsed.remove(&key)
                            {
                                a.room.collapsed.insert(key.clone());
                            }
                        },
                    )
                    .size(px(16.))
                    .flex_none()
                    .child(label(if folded { "›" } else { "⌄" }, 13., theme_muted()))
                    .when(folded, |d| {
                        d.child(label(
                            format!("{}", n.child_count),
                            ROOM_TINY_SIZE,
                            theme_muted(),
                        ))
                    }),
                );
            } else {
                line = line.child(div().w(px(16.)).flex_none());
            }
            let mut body = col().gap(px(2.)).flex_1().min_w_0().child(
                label(
                    task.title.clone(),
                    if home {
                        ROOM_SECTION_SIZE
                    } else {
                        ROOM_BODY_SIZE
                    },
                    if selected {
                        theme_accent()
                    } else {
                        theme_text()
                    },
                )
                .w_full(),
            );
            if home {
                body = body.child(label(
                    sidebar_row::single_line(&task.objective),
                    ROOM_META_SIZE,
                    theme_muted(),
                ));
            }
            let key = gpui::SharedString::from(format!("room-task-{home}-{id}"));
            tree = tree.child(
                line.child(
                    action(
                        key,
                        format!("{} · {} · 第 {} 层", task.title, status, n.depth + 1),
                        cx,
                        move |app, _, cx| app.room_show_task(&id, cx),
                    )
                    .justify_start()
                    .gap(px(5.))
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .child(body)
                    .child(
                        row()
                            .flex_none()
                            .gap(px(5.))
                            .px(px(6.))
                            .py(px(3.))
                            .rounded_full()
                            .bg(rgba((ink << 8) | 0x1b))
                            .child(div().size(px(5.)).rounded_full().bg(rgb(ink)))
                            .child(label(status, ROOM_META_SIZE, ink)),
                    ),
                ),
            );
        }
        if self.room_loading_more_tasks {
            tree = tree.child(label("正在加载任务…", ROOM_BODY_SIZE, theme_muted()));
        } else if self.room.cursor.is_some() {
            tree = tree.child(
                action(
                    ("room-load-more-tasks", home as usize),
                    "加载更多任务",
                    cx,
                    |app, _, cx| app.act(Action::RoomLoadMoreTasks, cx),
                )
                .h(px(30.))
                .child(label("加载更多任务", ROOM_BODY_SIZE, theme_accent())),
            );
        }
        if !home && has_nodes {
            tree = tree.child(
                label(
                    "↑ ↓ 选择任务 · Return 打开 · ⌘K 搜索",
                    ROOM_META_SIZE,
                    theme_muted(),
                )
                .pt(px(4.))
                .px(px(4.)),
            );
        }
        tree
    }
    fn room_filters(&self, cx: &Context<Self>) -> Div {
        row()
            .w_full()
            .flex_none()
            .gap(px(4.))
            .child(div().flex_1().min_w_0().child(input_box(
                self,
                Field::RoomSearch,
                "搜索已加载任务",
                32.,
                cx,
            )))
            .child(
                action("room-filter", "切换任务状态筛选", cx, |a, _, _| {
                    a.room.filter = a.room.filter.next()
                })
                .px(px(5.))
                .h(px(28.))
                .child(label(
                    format!("{}⌄", self.room.filter.title()),
                    ROOM_META_SIZE,
                    theme_accent(),
                )),
            )
    }
    fn room_navigation(&self, width: f32, cx: &Context<Self>) -> Div {
        let mut nav = col()
            .w(px(width))
            .h_full()
            .flex_none()
            .gap(px(8.))
            .border_r_1()
            .border_color(rgb(theme_edge()))
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(
                    rgb(blend(theme_palette().side, theme_accent(), 0.025)),
                    0.,
                ),
                gpui::linear_color_stop(rgb(blend(theme_palette().side, theme_base(), 0.38)), 1.),
            ))
            .child(
                div()
                    .id("room-navigation")
                    .max_h(gpui::relative(0.67))
                    .overflow_y_scroll()
                    .child(self.room_tabs(cx)),
            );
        if self.room_section != RoomSection::Tasks {
            nav = nav
                .child(div().px(px(8.)).child(self.room_filters(cx)))
                .child(
                    div()
                        .id("room-tree")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(6.))
                        .child(self.room_task_rows(false, cx)),
                );
        } else {
            nav = nav
                .child(
                    div().px(px(14.)).child(
                        label("最近活动", ROOM_SECTION_SIZE, theme_text())
                            .font_weight(Weight::SEMIBOLD),
                    ),
                )
                .child(
                    div()
                        .id("room-activity")
                        .overflow_y_scroll()
                        .min_h_0()
                        .flex_1()
                        .px(px(12.))
                        .children(
                            self.collaboration_snapshot
                                .iter()
                                .flat_map(|s| s.events.iter().rev().take(12))
                                .map(|v| {
                                    let (name, ink) = event_label(field(v, "eventType"));
                                    row()
                                        .h(px(34.))
                                        .justify_between()
                                        .child(room_pill(name, ink))
                                        .child(
                                            label(
                                                room::local_date(field(v, "createdAt"), true),
                                                ROOM_TINY_SIZE,
                                                theme_muted(),
                                            )
                                            .font_family(MONO),
                                        )
                                }),
                        ),
                );
        }
        nav
    }
    fn room_home(&self, cx: &Context<Self>) -> Div {
        let mut stats = row().w_full().gap(px(5.)).flex_wrap();
        for (i, filter) in [
            Filter::All,
            Filter::Planning,
            Filter::Running,
            Filter::Pending,
            Filter::Failed,
            Filter::Done,
            Filter::Closed,
        ]
        .into_iter()
        .enumerate()
        {
            let count = self
                .collaboration
                .iter()
                .filter(|t| filter.matches(&t.status))
                .count();
            let title = format!("{} {}", filter.title(), count);
            stats = stats.child(
                action(("room-count", i), title.clone(), cx, move |a, _, _| {
                    a.room.filter = filter
                })
                .px(px(7.))
                .h(px(26.))
                .rounded_full()
                .border_1()
                .border_color(rgb(theme_edge()))
                .when(filter == self.room.filter, |d| {
                    d.bg(gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(theme_tint(theme_accent(), 43), 0.),
                        gpui::linear_color_stop(theme_tint(theme_accent(), 17), 1.),
                    ))
                })
                .when(filter != self.room.filter, |d| d.bg(rgb(theme_raised())))
                .child(label(title, ROOM_BODY_SIZE, theme_text())),
            );
        }
        table_page()
            .child(page_title(
                if self.room.cursor.is_some() {
                    "已加载任务"
                } else {
                    "项目任务"
                },
                self.collaboration.len(),
            ))
            .child(self.room_filters(cx))
            .child(stats)
            .child(self.room_task_rows(true, cx))
    }
    fn room_task_controls(&self, compact: bool, cx: &Context<Self>) -> Div {
        let mut controls = row().flex_none().gap(px(4.));
        let Some(t) = self
            .collaboration
            .iter()
            .find(|t| Some(&t.id) == self.room_task_id.as_ref())
        else {
            return controls;
        };
        let id = t.id.clone();
        let pending = self.room.pending.contains(&format!("task:{id}"));
        let mut add = |name: &'static str, op: Option<RoomTransition>| {
            let key = id.clone();
            let glyph = match name {
                "开始" | "恢复" => "▶",
                "暂停" => "Ⅱ",
                "取消任务" => "×",
                _ => "…",
            };
            let ink = if name == "取消任务" {
                theme_palette().swatches[4]
            } else {
                theme_text()
            };
            controls = std::mem::replace(&mut controls, row()).child(
                action(name, name, cx, move |app, _, cx| {
                    if pending {
                        return;
                    }
                    if !app.room_task_id.as_ref().is_some_and(|id| *id == key) {
                        return;
                    }
                    match op {
                        Some(op) => app.room_transition_by_id(&key, op, cx),
                        None => app.room_start_task_id(key.clone(), None, cx),
                    }
                })
                .h(px(27.))
                .px(px(if compact { 6. } else { 9. }))
                .rounded_full()
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(rgb(theme_raised()))
                .when(pending, |d| d.opacity(0.6))
                .child(label(
                    if pending {
                        "…"
                    } else if compact {
                        glyph
                    } else {
                        name
                    },
                    ROOM_META_SIZE,
                    ink,
                )),
            );
        };
        match t.status.as_str() {
            "planning" => {
                add("开始", None);
                add("暂停", Some(RoomTransition::Pause));
            }
            "paused" | "failed" => add("恢复", Some(RoomTransition::Resume)),
            "collaborating" | "waiting_user" | "blocked" | "converging" => {
                add("暂停", Some(RoomTransition::Pause))
            }
            _ => {}
        }
        if !matches!(t.status.as_str(), "completed" | "cancelled") {
            add("取消任务", Some(RoomTransition::Cancel));
        }
        controls
    }
    fn room_run_row(&self, run: &RoomRun, selected: bool, cx: &Context<Self>) -> Div {
        let live = self.room_live_slot(run).is_some();
        let (status, ink) = if run.status == "running" && live {
            ("运行中 · 已验证", theme_accent())
        } else if !live && run.status == "running" {
            ("运行中 · 未确认", AMBER)
        } else {
            status_text(&run.status)
        };
        let id = run.task_id.clone();
        let title = format!("{} · {} · 第 {} 次", run.name, run.title, run.attempt);
        let mut line = row()
            .w_full()
            .flex_none()
            .h(px(32.))
            .gap(px(8.))
            .px(px(10.))
            .rounded(px(7.))
            .when(selected, |d| {
                d.bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(theme_tint(theme_accent(), 34), 0.),
                    gpui::linear_color_stop(theme_tint(theme_accent(), 12), 1.),
                ))
                .border_1()
                .border_color(theme_tint(theme_accent(), 90))
            })
            .when(!selected, |d| {
                d.hover(|s| s.bg(theme_tint(theme_accent(), 16)))
            })
            .child(room_status_pill(status, ink).min_w(px(72.)))
            .child(
                action(
                    gpui::SharedString::from(format!("room-run-task-{}", run.id)),
                    title.clone(),
                    cx,
                    move |a, _, cx| a.room_show_task(&id, cx),
                )
                .flex_1()
                .min_w_0()
                .justify_start()
                .child(label(title, ROOM_BODY_SIZE, theme_text())),
            );
        let expanded = self.room.expanded_runs.contains(&run.id);
        let expand_id = run.id.clone();
        line = line.child(
            action(
                gpui::SharedString::from(format!("room-run-expand-{}", run.id)),
                if expanded {
                    "收起运行摘要"
                } else {
                    "展开运行摘要"
                },
                cx,
                move |app, _, cx| {
                    if !app.room.expanded_runs.remove(&expand_id) {
                        app.room.expanded_runs.insert(expand_id.clone());
                    }
                    cx.notify();
                },
            )
            .size(px(23.))
            .child(label(
                if expanded { "⌃" } else { "⌄" },
                ROOM_META_SIZE,
                theme_muted(),
            )),
        );
        if let Some(reason) = run.reason.as_ref() {
            line = line.child(label(reason.clone(), ROOM_META_SIZE, AMBER).max_w(px(150.)));
        }
        if run.thread.as_ref().is_some_and(|t| !t.is_empty()) {
            let r = run.clone();
            line = line.child(
                action(
                    gpui::SharedString::from(format!("room-run-open-{}", run.id)),
                    "打开工作会话",
                    cx,
                    move |app, _, cx| app.room_show_run(&r, cx),
                )
                .px(px(6.))
                .h(px(25.))
                .child(label("工作会话 ↗", ROOM_BODY_SIZE, theme_accent())),
            );
        }
        if live && !matches!(run.status.as_str(), "failed" | "interrupted") {
            let r = run.clone();
            line = line.child(
                action(
                    gpui::SharedString::from(format!("room-run-stop-{}", run.id)),
                    "停止当前运行",
                    cx,
                    move |a, _, cx| a.room_stop_run(&r, cx),
                )
                .px(px(6.))
                .h(px(25.))
                .child(label("停止", ROOM_BODY_SIZE, AMBER)),
            );
        }
        if matches!(run.status.as_str(), "failed" | "interrupted") {
            let r = run.clone();
            line = line.child(
                action(
                    gpui::SharedString::from(format!("room-run-dismiss-{}", run.id)),
                    "隐藏失败运行",
                    cx,
                    move |app, _, cx| app.room_dismiss_run(&r, cx),
                )
                .px(px(5.))
                .h(px(25.))
                .child(label("隐藏", ROOM_META_SIZE, theme_muted())),
            );
        }
        if expanded {
            let detail = run
                .reason
                .clone()
                .unwrap_or_else(|| "暂无运行输出摘要，打开工作会话查看完整记录".into());
            col().w_full().gap(px(3.)).child(line).child(
                room_surface(col().w_full().gap(px(4.)).px(px(12.)).py(px(8.)), Some(ink))
                    .child(
                        label(
                            format!(
                                "运行 {} · Agent {} · 第 {} 次",
                                run.id, run.agent_id, run.attempt
                            ),
                            ROOM_META_SIZE,
                            theme_muted(),
                        )
                        .font_family(MONO),
                    )
                    .child(label(detail, ROOM_BODY_SIZE, theme_text())),
            )
        } else {
            col().w_full().child(line)
        }
    }
    fn room_run_dock(&self, cx: &Context<Self>) -> Div {
        let mut runs = self
            .collaboration_snapshot
            .as_ref()
            .map_or_else(Vec::new, |s| {
                s.dock
                    .iter()
                    .filter(|run| !self.room.dismissed_runs.contains(&run.id))
                    .cloned()
                    .collect()
            });
        // The store already puts attention rows first.  Re-apply the same
        // stable policy after local liveness evidence is known, so a running
        // row that cannot be verified never jumps above a real failure.
        runs.sort_by(|a, b| {
            let rank = |run: &RoomRun, live: bool| match run.status.as_str() {
                "failed" | "interrupted" => 0,
                "waiting" | "blocked" => 1,
                "running" if !live => 2,
                "running" => 3,
                _ => 4,
            };
            rank(a, self.room_live_slot(a).is_some())
                .cmp(&rank(b, self.room_live_slot(b).is_some()))
                .then_with(|| a.task_id.cmp(&b.task_id))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut counts = [0; 4];
        for r in &runs {
            counts[match r.status.as_str() {
                "failed" | "interrupted" => 2,
                "blocked" | "waiting" => 1,
                "running" if self.room_live_slot(r).is_none() => 3,
                _ => 0,
            }] += 1;
        }
        let toggle = format!(
            "{}  运行总览    活动 {}    等待 {}    失败 {}    未确认 {}{}",
            if self.room.dock_open { "⌄" } else { "⌃" },
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            if runs.len() == 1001 {
                " · 已达显示上限"
            } else {
                ""
            }
        );
        let mut dock = col()
            .w_full()
            .flex_none()
            .border_t_1()
            .border_color(rgb(theme_edge()))
            .bg(rgb(theme_panel()))
            .child(
                action("room-dock", toggle.clone(), cx, |a, _, cx| {
                    a.room.dock_open = !a.room.dock_open;
                    if a.room.dock_open && a.room.dock_cursor.is_none() {
                        a.room.dock_cursor = a
                            .collaboration_snapshot
                            .as_ref()
                            .and_then(|snapshot| {
                                snapshot
                                    .dock
                                    .iter()
                                    .find(|run| !a.room.dismissed_runs.contains(&run.id))
                            })
                            .map(|run| run.id.clone());
                    }
                    cx.notify();
                })
                .justify_start()
                .w_full()
                .h(px(37.))
                .px(px(14.))
                .gap(px(9.))
                .aria_expanded(self.room.dock_open)
                .child(
                    label(
                        if self.room.dock_open {
                            "⌄  运行总览"
                        } else {
                            "⌃  运行总览"
                        },
                        14.,
                        theme_text(),
                    )
                    .font_weight(Weight::MEDIUM),
                )
                .children(
                    [
                        ("活动", theme_accent()),
                        ("等待", theme_palette().swatches[3]),
                        ("失败", theme_palette().swatches[4]),
                        ("未确认", theme_muted()),
                    ]
                    .into_iter()
                    .zip(counts)
                    .map(|((title, ink), count)| {
                        room_pill(
                            format!("{title} {count}"),
                            if count > 0 { ink } else { theme_muted() },
                        )
                    }),
                )
                .when(runs.len() == 1001, |d| {
                    d.child(label("已达显示上限", ROOM_META_SIZE, theme_muted()))
                }),
            );
        if self.room.dock_open {
            if runs.is_empty() {
                dock = dock.child(
                    label("没有活动运行或失败记录", ROOM_BODY_SIZE, theme_muted()).p(px(9.)),
                );
            } else {
                let cursor = self.room.dock_cursor.clone();
                let mut rows = col().w_full().gap(px(2.));
                for run in &runs {
                    rows = rows.child(self.room_run_row(
                        run,
                        cursor.as_deref() == Some(run.id.as_str()),
                        cx,
                    ));
                }
                dock = dock.child(
                    div()
                        .id("room-dock-runs")
                        .w_full()
                        .max_h(px(270.))
                        .overflow_y_scroll()
                        .child(rows),
                );
            }
        }
        dock
    }
    fn room_body(&self, id: &str, body: &str, cx: &Context<Self>) -> Div {
        let (slice, n, count) =
            room::page(body, self.room.pages.get(id).copied().unwrap_or_default());
        let mut content = col().w_full().gap(px(4.));
        // Parsing is intentionally performed by `room_prepare_page_docs` on a
        // background executor.  Falling back to a plain text slice keeps the
        // initial frame responsive for large messages and artifacts.  The
        // next notification replaces this slice with the full interactive
        // Markdown reader.
        if let Some(document) = self.room.page_docs.get(&(id.to_owned(), n)) {
            let reader = reading::Reader {
                selection: None,
                app: cx.weak_entity(),
                data: document.clone(),
                style: self.typography.clone(),
                size: self.font_size.max(11.),
                wrap: true,
                file: false,
                inspector: false,
                hit: None,
            };
            content = content.child(
                col()
                    .id(gpui::SharedString::from(format!(
                        "room-body-markdown-{id}-{n}"
                    )))
                    .w_full()
                    .children((0..document.lines.len()).map(|i| reader.row(i, self, cx))),
            );
        } else {
            content = content.child(
                col()
                    .w_full()
                    .gap(px(4.))
                    .child(
                        div()
                            .w_full()
                            .whitespace_normal()
                            .text_size(px(ROOM_BODY_SIZE))
                            .line_height(px(18.))
                            .text_color(rgb(theme_text()))
                            .child(slice.to_owned()),
                    )
                    .when(
                        count > 1 || self.room.page_loading.contains(&(id.to_owned(), n)),
                        |d| {
                            d.child(label(
                                "正在后台渲染 Markdown…",
                                ROOM_META_SIZE,
                                theme_muted(),
                            ))
                        },
                    ),
            );
        }
        if count > 1 {
            let mut pager = row().gap(px(8.)).child(label(
                format!("第 {} / {} 段", n + 1, count),
                ROOM_META_SIZE,
                theme_muted(),
            ));
            for (enabled, title, target) in [
                (n > 0, "上一段", n.saturating_sub(1)),
                (n + 1 < count, "下一段", n + 1),
                (n + 1 < count, "末段", count - 1),
            ] {
                if enabled {
                    let key = id.to_owned();
                    pager = pager.child(
                        action(
                            gpui::SharedString::from(format!("room-page-{id}-{title}")),
                            title,
                            cx,
                            move |a, _, _| {
                                a.room.pages.insert(key.clone(), target);
                            },
                        )
                        .h(px(24.))
                        .child(label(
                            title,
                            ROOM_META_SIZE,
                            theme_accent(),
                        )),
                    );
                }
            }
            content = content.child(pager);
        }
        content
    }
    fn room_content(&self, value: &Value, cx: &Context<Self>) -> Div {
        let id = value["id"].as_str().unwrap_or_default();
        let mut result = col().w_full().gap(px(5.));
        if let Some(data) = self.room.docs.get(id) {
            let reader = reading::Reader {
                selection: None,
                app: cx.weak_entity(),
                data: data.clone(),
                style: self.typography.clone(),
                size: self.font_size.max(11.),
                wrap: true,
                file: false,
                inspector: false,
                hit: None,
            };
            result = result.child(
                col()
                    .id(gpui::SharedString::from(format!("room-body-{id}")))
                    .w_full()
                    .children((0..data.lines.len()).map(|i| reader.row(i, self, cx))),
            );
        } else if let Some(data) = self.room.page_docs.get(&(
            id.to_owned(),
            self.room.pages.get(id).copied().unwrap_or_default(),
        )) {
            // A long message is parsed one bounded page at a time. Reader is
            // still used here so tables, code fences, links and images have
            // the same interaction as a short Markdown message.
            let reader = reading::Reader {
                selection: None,
                app: cx.weak_entity(),
                data: data.clone(),
                style: self.typography.clone(),
                size: self.font_size.max(11.),
                wrap: true,
                file: false,
                inspector: false,
                hit: None,
            };
            result = result.child(
                col()
                    .id(gpui::SharedString::from(format!("room-body-page-{id}")))
                    .w_full()
                    .children((0..data.lines.len()).map(|i| reader.row(i, self, cx))),
            );
        } else {
            result =
                result.child(self.room_body(id, value["content"].as_str().unwrap_or_default(), cx));
        }
        let key = id.to_owned();
        result.child(
            action(
                gpui::SharedString::from(format!("copy-room-{id}")),
                "复制完整消息",
                cx,
                move |a, _, cx| {
                    if let Some(raw) = a
                        .collaboration_snapshot
                        .as_ref()
                        .and_then(|s| s.messages.iter().find(|m| m["id"] == key))
                        .and_then(|v| v["content"].as_str())
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(raw.to_owned()));
                        a.notice = "已复制完整消息".into();
                    }
                },
            )
            .justify_start()
            .h(px(18.))
            .child(label("复制原文", ROOM_META_SIZE, theme_muted())),
        )
    }
    pub(super) fn room_workspace(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let discussion = self.room_section == RoomSection::Discussion;
        if discussion && let Some(previous) = self.room_prepend_height.take() {
            let handle = self.room_scroll.clone();
            cx.on_next_frame(window, move |_, _, cx| {
                let mut offset = handle.offset();
                offset.y -= handle.max_offset().y - previous;
                handle.set_offset(offset);
                cx.notify();
            });
        }
        if discussion {
            self.room_prepare_page_docs(cx);
        } else if self.room_section == RoomSection::Artifacts {
            let sources = self
                .room_artifact_details
                .iter()
                .filter_map(|(id, detail)| {
                    detail["versions"]
                        .as_array()?
                        .last()?
                        .get("content")
                        .and_then(Value::as_str)
                        .map(|content| (id.clone(), content.to_owned()))
                })
                .collect::<Vec<_>>();
            self.room_prepare_sources(sources, cx);
        }
        let compact = width < 680.;
        let left_width = if width < 760. { 186. } else { 218. };
        let right_width = 242.;
        let inspector = width >= 960. && discussion && !self.room.inspector_collapsed;
        let table_width = width - if compact { 0. } else { left_width } - 42.;
        let inbox = self
            .collaboration_snapshot
            .as_ref()
            .map_or(0, |s| s.approvals.len());
        let page_size = if table_width < 700. { 12 } else { 20 };
        let inbox_count = self.room.inbox_rows().count();
        self.room.inbox_page = self
            .room
            .inbox_page
            .min(inbox_count.div_ceil(page_size).max(1) - 1);
        let has_agents = self
            .collaboration_snapshot
            .as_ref()
            .is_some_and(|s| !s.agents.is_empty());
        let text = |value: &serde_json::Value, key: &str, fallback: &str| {
            value[key].as_str().unwrap_or(fallback).to_owned()
        };
        let left = self.room_navigation(left_width, cx);
        let project_name = self
            .project()
            .map(|project| project.name.clone())
            .unwrap_or_else(|| "未选择项目".into());
        let header = self.room_header(project_name, compact, width >= 960., has_agents, cx);
        let mut center;
        let hash = self.symbol("number", 14, theme_muted(), 17., window);
        let empty_icon = self.symbol(
            if self.room_task_id.is_some() {
                "bubble.left.and.bubble.right"
            } else {
                "number"
            },
            25,
            theme_accent(),
            31.,
            window,
        );
        let snapshot = self.collaboration_snapshot.as_ref();
        let task = snapshot.and_then(|s| {
            s.tasks
                .iter()
                .find(|t| Some(t.id.as_str()) == self.room_task_id.as_deref())
        });
        let mut discussion_composer = None;
        let mut channel_header = None;
        match self.room_section {
            RoomSection::Tasks => {
                center = self.room_home(cx);
            }
            RoomSection::Inbox => {
                center = self.room_inbox(table_width, cx);
            }
            RoomSection::Discussion => {
                let title = task.map_or("选择一个协作任务", |t| t.title.as_str());
                let status = task.map(|t| match t.status.to_string().as_str() {
                    "planning" => "待规划",
                    "collaborating" => "协作中",
                    "waiting_user" => "等待用户",
                    "blocked" => "被阻塞",
                    "converging" => "收敛中",
                    "completed" => "已完成",
                    "paused" => "已暂停",
                    "failed" => "失败",
                    _ => "已取消",
                });
                let detail = task.map_or_else(
                    || "在项目里讨论目标，@Agent 参与工作".to_owned(),
                    |t| {
                        format!(
                            "{} · {} · {}",
                            status.unwrap_or_default(),
                            if t.kind.to_string() == "formal" {
                                "正式任务"
                            } else {
                                "探索任务"
                            },
                            if t.objective.is_empty() {
                                "暂无任务说明"
                            } else {
                                &t.objective
                            }
                        )
                    },
                );
                channel_header = Some(
                    row()
                        .flex_none()
                        .w_full()
                        .h(px(62.5))
                        .gap(px(10.))
                        .px(px(22.))
                        .border_b_1()
                        .border_color(rgb(theme_edge()))
                        .child(hash)
                        .when(true, |d| {
                            d.child(
                                col()
                                    .flex_1()
                                    .gap(px(3.))
                                    .child(
                                        label(title.to_owned(), ROOM_TITLE_SIZE, theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(detail, ROOM_META_SIZE, theme_muted())),
                            )
                        })
                        .when_some(status, |d, s| d.child(room_status_pill(s, theme_accent()))),
                );
                center = col().w_full().gap(px(3.)).px(px(22.)).py(px(12.));
                if self.room_loading_more_messages {
                    center = center.child(
                        label("正在加载更早的消息…", ROOM_META_SIZE, theme_muted())
                            .w_full()
                            .text_center()
                            .py(px(8.)),
                    );
                } else if self.room_has_more_messages {
                    center = center.child(
                        action(
                            "room-load-earlier-messages",
                            "加载更早的消息",
                            cx,
                            |app, _, cx| app.act(Action::RoomLoadEarlier, cx),
                        )
                        .w_full()
                        .justify_center()
                        .py(px(9.))
                        .child(label(
                            "加载更早的消息",
                            ROOM_META_SIZE,
                            theme_accent(),
                        )),
                    );
                }
                if self.room_task_id.is_none() {
                    center = col().w_full().h_full().justify_center().items_center().gap(px(9.)).child(empty_icon)
                        .child(div().max_w_full().text_size(px(ROOM_TITLE_SIZE)).line_height(px(17.)).font_weight(Weight::SEMIBOLD).child("先创建一个协作任务"))
                        .child(div().max_w_full().text_size(px(ROOM_BODY_SIZE)).line_height(px(14.)).text_color(rgb(theme_muted())).child("每个任务有自己的消息时间线，Agent 的工作会话可以从消息中打开。"));
                } else if let Some(messages) = snapshot.map(|s| &s.messages) {
                    if messages.is_empty() {
                        center = center.child(
                            col()
                                .items_center()
                                .justify_center()
                                .gap(px(8.))
                                .min_h(px(260.))
                                .child(empty_icon)
                                .child(
                                    label(
                                        format!("这是 #{title} 的开始"),
                                        ROOM_TITLE_SIZE,
                                        theme_text(),
                                    )
                                    .font_weight(Weight::SEMIBOLD),
                                )
                                .child(label(
                                    "发消息、引用回复，或 @ 一位 Agent 让他加入协作。",
                                    ROOM_META_SIZE,
                                    theme_muted(),
                                )),
                        );
                    }
                    let by_id = messages
                        .iter()
                        .filter_map(|m| Some((m["id"].as_str()?, m)))
                        .collect::<std::collections::HashMap<_, _>>();
                    for (index, value) in messages.iter().enumerate().rev() {
                        let sender_id = text(value, "senderId", "system");
                        let agent = snapshot.and_then(|snapshot| {
                            snapshot
                                .agents
                                .iter()
                                .find(|agent| agent["id"].as_str() == Some(sender_id.as_str()))
                        });
                        let sender_name = if sender_id == "user" {
                            "你".to_owned()
                        } else if sender_id == "system" {
                            "系统".to_owned()
                        } else {
                            agent.map_or(sender_id.clone(), |agent| text(agent, "name", "Agent"))
                        };
                        let sender_role = agent.map(|agent| text(agent, "role", ""));
                        let recipient_id = text(value, "recipientId", "");
                        let recipient = snapshot
                            .and_then(|snapshot| {
                                snapshot.agents.iter().find(|agent| {
                                    agent["id"].as_str() == Some(recipient_id.as_str())
                                })
                            })
                            .map_or(recipient_id, |agent| text(agent, "name", "Agent"));
                        let expected_action = text(value, "expectedAction", "");
                        let reply_to = text(value, "replyToId", "");
                        let parent = by_id.get(reply_to.as_str()).copied();
                        let thread_id = value["sessionThreadId"].as_str().map(str::to_owned);
                        let mut body = col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(5.))
                            .child(
                                row()
                                    .items_center()
                                    .gap(px(7.))
                                    .child(
                                        label(sender_name.clone(), ROOM_BODY_SIZE, theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .when_some(
                                        sender_role.filter(|role| !role.is_empty()),
                                        |d, role| {
                                            d.child(label(role, ROOM_META_SIZE, theme_muted()))
                                        },
                                    )
                                    .child(
                                        label(
                                            collaboration_message_type(text(
                                                value,
                                                "messageType",
                                                "progress",
                                            )),
                                            ROOM_META_SIZE,
                                            theme_accent(),
                                        )
                                        .px(px(5.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(rgba((theme_accent() << 8) | 0x1a)),
                                    )
                                    .child(label(
                                        collaboration_message_time(text(value, "createdAt", "")),
                                        ROOM_META_SIZE,
                                        theme_muted(),
                                    ))
                                    .when(!recipient.is_empty(), |d| {
                                        d.child(label(
                                            format!("发给 {recipient}"),
                                            ROOM_TINY_SIZE,
                                            AMBER,
                                        ))
                                    })
                                    .child(div().flex_1())
                                    .when(!thread_id.is_none(), |d| {
                                        d.child(
                                            action(
                                                ("room-message-open-session", index),
                                                "打开关联的 Agent 工作会话",
                                                cx,
                                                move |app, _, cx| {
                                                    app.act(Action::RoomOpenSession(index), cx)
                                                },
                                            )
                                            .child(label("↗", ROOM_BODY_SIZE, theme_accent())),
                                        )
                                    }),
                            )
                            .child(self.room_content(value, cx));
                        if let Some(parent) = parent {
                            body = body.child(
                                col()
                                    .w_full()
                                    .gap(px(2.))
                                    .px(px(7.))
                                    .py(px(5.))
                                    .rounded(px(5.))
                                    .bg(rgb(theme_raised()))
                                    .child(label(
                                        format!("回复 {}", text(parent, "senderId", "你")),
                                        ROOM_META_SIZE,
                                        theme_accent(),
                                    ))
                                    .child(label(
                                        room_excerpt(parent),
                                        ROOM_META_SIZE,
                                        theme_muted(),
                                    )),
                            );
                        }
                        let mentioned = value["mentionedAgentIds"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(serde_json::Value::as_str)
                            .filter_map(|agent_id| {
                                snapshot
                                    .and_then(|snapshot| {
                                        snapshot
                                            .agents
                                            .iter()
                                            .find(|agent| agent["id"].as_str() == Some(agent_id))
                                    })
                                    .map(|agent| text(agent, "name", "Agent"))
                            })
                            .collect::<Vec<_>>();
                        if !mentioned.is_empty() {
                            body = body.child(label(
                                mentioned
                                    .iter()
                                    .map(|name| format!("@{name}"))
                                    .collect::<Vec<_>>()
                                    .join("  "),
                                ROOM_META_SIZE,
                                theme_accent(),
                            ));
                        }
                        if !expected_action.is_empty() {
                            body = body.child(label(
                                format!("↳ {expected_action}"),
                                ROOM_META_SIZE,
                                AMBER,
                            ));
                        }
                        let mut actions = row().gap(px(12.));
                        actions = actions.child(
                            action(
                                ("room-message-reply", index),
                                "引用回复",
                                cx,
                                move |app, _, cx| app.act(Action::RoomReply(index), cx),
                            )
                            .child(label(
                                "↩ 引用回复",
                                ROOM_META_SIZE,
                                theme_muted(),
                            )),
                        );
                        if thread_id.is_some() {
                            actions = actions.child(
                                action(
                                    ("room-message-open-session-link", index),
                                    format!("打开 {sender_name} 的工作会话"),
                                    cx,
                                    move |app, _, cx| app.act(Action::RoomOpenSession(index), cx),
                                )
                                .child(label(
                                    "↗ 打开工作会话",
                                    ROOM_META_SIZE,
                                    theme_accent(),
                                )),
                            );
                        }
                        body = body.child(actions);
                        let avatar_color = if sender_id == "user" {
                            0x6ee7b7
                        } else {
                            theme_accent()
                        };
                        let message_width =
                            (width - left_width - if inspector { right_width } else { 0. } - 56.)
                                .clamp(320., 760.);
                        let message = row()
                            .w_full()
                            .justify_end()
                            .when(sender_id != "user", |d| d.justify_start())
                            .child(
                                row()
                                    .flex_none()
                                    .w_full()
                                    .max_w(px(message_width))
                                    .items_start()
                                    .gap(px(10.))
                                    .px(px(8.))
                                    .py(px(9.))
                                    .rounded(px(11.))
                                    .border_1()
                                    .border_color(rgba((avatar_color << 8) | 0x26))
                                    .when(sender_id == "user", |d| {
                                        d.bg(gpui::linear_gradient(
                                            90.,
                                            gpui::linear_color_stop(
                                                theme_tint(theme_accent(), 34),
                                                0.,
                                            ),
                                            gpui::linear_color_stop(
                                                theme_tint(theme_accent(), 13),
                                                1.,
                                            ),
                                        ))
                                    })
                                    .when(sender_id != "user", |d| {
                                        d.bg(gpui::linear_gradient(
                                            90.,
                                            gpui::linear_color_stop(
                                                rgba((theme_raised() << 8) | 0x46),
                                                0.,
                                            ),
                                            gpui::linear_color_stop(
                                                rgba((theme_panel() << 8) | 0x24),
                                                1.,
                                            ),
                                        ))
                                    })
                                    .child(
                                        div()
                                            .size(px(30.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .bg(rgba((avatar_color << 8) | 0x24))
                                            .child(label(
                                                sender_name
                                                    .chars()
                                                    .next()
                                                    .unwrap_or('A')
                                                    .to_string(),
                                                12.,
                                                avatar_color,
                                            )),
                                    )
                                    .child(body),
                            );
                        center = center.child(message);
                    }
                }
                if self.room_task_id.is_some() {
                    let mut composer = col()
                        .w_full()
                        .flex_none()
                        .gap(px(6.))
                        .px(px(18.))
                        .pt(px(9.))
                        .pb(px(13.))
                        .bg(gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(
                                rgb(blend(theme_base(), theme_accent(), 0.035)),
                                0.,
                            ),
                            gpui::linear_color_stop(
                                rgb(blend(theme_base(), theme_raised(), 0.38)),
                                1.,
                            ),
                        ))
                        .border_t_1()
                        .border_color(rgba((theme_edge() << 8) | 184));
                    if let Some(reply_id) = self.room_reply_to_id.as_deref()
                        && let Some(reply) = snapshot.and_then(|snapshot| {
                            snapshot
                                .messages
                                .iter()
                                .find(|message| message["id"].as_str() == Some(reply_id))
                        })
                    {
                        let sender_id = text(reply, "senderId", "user");
                        let sender = if sender_id == "user" {
                            "你".to_owned()
                        } else {
                            snapshot
                                .and_then(|snapshot| {
                                    snapshot.agents.iter().find(|agent| {
                                        agent["id"].as_str() == Some(sender_id.as_str())
                                    })
                                })
                                .map_or(sender_id, |agent| text(agent, "name", "Agent"))
                        };
                        composer = composer.child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(px(8.))
                                .px(px(11.))
                                .py(px(7.))
                                .rounded(px(8.))
                                .bg(rgb(theme_raised()))
                                .child(label("↩", ROOM_META_SIZE, theme_accent()))
                                .child(
                                    col()
                                        .flex_1()
                                        .gap(px(2.))
                                        .child(label(
                                            format!("回复 {sender}"),
                                            ROOM_META_SIZE,
                                            theme_accent(),
                                        ))
                                        .child(label(
                                            room_excerpt(reply),
                                            ROOM_META_SIZE,
                                            theme_muted(),
                                        )),
                                )
                                .child(chip("×", cx, |app, _, cx| {
                                    app.room_reply_to_id = None;
                                    cx.notify();
                                })),
                        );
                    }
                    if self.room_mention_picker_open {
                        let query = self.room_mention_query.to_lowercase();
                        let matches = snapshot
                            .map(|snapshot| {
                                snapshot
                                    .agents
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, agent)| {
                                        query.is_empty()
                                            || text(agent, "name", "")
                                                .to_lowercase()
                                                .contains(&query)
                                            || text(agent, "role", "")
                                                .to_lowercase()
                                                .contains(&query)
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let mut picker = col()
                            .w_full()
                            .flex_none()
                            .id("room-mention-picker")
                            .overflow_y_scroll()
                            .max_h(px(180.))
                            .gap(px(3.))
                            .p(px(7.))
                            .rounded(px(7.))
                            .bg(rgb(theme_raised()))
                            .child(label(
                                if query.is_empty() {
                                    "选择要通知的 Agent"
                                } else {
                                    "匹配的 Agent"
                                },
                                ROOM_META_SIZE,
                                theme_muted(),
                            ));
                        if matches.is_empty() {
                            picker = picker.child(
                                label("没有匹配的 Agent", ROOM_META_SIZE, theme_muted()).p(px(7.)),
                            );
                        }
                        for (index, agent) in matches {
                            let agent_id = text(agent, "id", "");
                            let selected = self.room_mentions.contains(&agent_id);
                            let name = text(agent, "name", "Agent");
                            let role = text(agent, "role", "开发");
                            picker = picker.child(
                                action(
                                    ("room-mention-agent", index),
                                    format!("通知 {name}"),
                                    cx,
                                    move |app, _, cx| app.act(Action::RoomMention(index), cx),
                                )
                                .justify_start()
                                .h(px(29.))
                                .px(px(7.))
                                .rounded(px(5.))
                                .when(selected, |d| d.bg(rgba((theme_accent() << 8) | 0x1c)))
                                .child(
                                    div()
                                        .size(px(21.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .bg(rgba((theme_accent() << 8) | 0x1f))
                                        .child(label(
                                            name.chars().next().unwrap_or('A').to_string(),
                                            ROOM_META_SIZE,
                                            theme_accent(),
                                        )),
                                )
                                .child(label(name, ROOM_META_SIZE, theme_text()))
                                .child(label(role, ROOM_TINY_SIZE, theme_muted()).flex_1())
                                .when(selected, |d| d.child(label("✓", ROOM_META_SIZE, 0x6ee7b7))),
                            );
                        }
                        composer = composer.child(picker);
                    }
                    let lines = self
                        .room_message
                        .lines()
                        .count()
                        .max(self.room_message.chars().count().div_ceil(68))
                        .clamp(1, 5);
                    let input_height = (34. + (lines.saturating_sub(1) as f32 * 16.)).min(98.);
                    let mut editor = row()
                        .items_end()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(10.))
                        .bg(gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(
                                rgb(blend(theme_panel(), theme_accent(), 0.08)),
                                0.,
                            ),
                            gpui::linear_color_stop(
                                rgb(blend(theme_panel(), theme_raised(), 0.7)),
                                1.,
                            ),
                        ))
                        .border_1()
                        .border_color(rgb(theme_edge()))
                        .child(
                            div()
                                .h(px(input_height))
                                .flex_1()
                                .min_w_0()
                                .child(self.input(
                                    Field::RoomMessage,
                                    "发送到任务，输入 @ 选择 Agent",
                                    cx,
                                )),
                        );
                    editor = editor.child(
                        action("room-mention-toggle", "提及 Agent", cx, |app, _, cx| {
                            app.act(Action::RoomToggleMention, cx)
                        })
                        .size(px(27.))
                        .rounded(px(7.))
                        .child(label(
                            "@",
                            ROOM_TITLE_SIZE,
                            theme_accent(),
                        )),
                    );
                    editor = editor.child(
                        action(
                            "room-send-message",
                            "发送讨论消息",
                            cx,
                            |app, _, cx| app.act(Action::RoomSend, cx),
                        )
                        .size(px(27.))
                        .rounded(px(7.))
                        .bg(rgb(theme_accent()))
                        .child(label("↑", 13., theme_base()).font_weight(Weight::BOLD)),
                    );
                    composer = composer.child(editor).child(
                        row()
                            .gap(px(5.))
                            .child(label(
                                "消息会按时间出现在协作讨论",
                                ROOM_META_SIZE,
                                theme_muted(),
                            ))
                            .when(!self.room_mentions.is_empty(), |d| {
                                d.child(label(
                                    format!("· 将通知 {} 位 Agent", self.room_mentions.len()),
                                    ROOM_META_SIZE,
                                    theme_accent(),
                                ))
                            })
                            .child(div().flex_1())
                            .child(label(
                                "Return 发送 · ⇧ Return 换行",
                                ROOM_META_SIZE,
                                theme_muted(),
                            )),
                    );
                    discussion_composer = Some(composer);
                }
            }
            RoomSection::TaskGraph => center = self.room_graph(table_width, cx),
            RoomSection::Agents => center = self.room_members(table_width, cx),
            RoomSection::Artifacts => center = self.room_artifacts(table_width, cx),
            RoomSection::Memory => center = self.room_memories(table_width, cx),
            RoomSection::Timeline => center = self.room_timeline(table_width, cx),
            RoomSection::Capabilities => center = self.room_packages(table_width, cx),
        }
        let mut right = col().w_full().gap(px(13.)).p(px(14.));
        let heading = |title: &'static str, count: usize, ink: u32| {
            row()
                .justify_between()
                .child(label(title, ROOM_BODY_SIZE, theme_text()).font_weight(Weight::SEMIBOLD))
                .child(label(count.to_string(), ROOM_META_SIZE, ink).font_family(MONO))
        };
        let rule = || div().h(px(1.)).w_full().bg(rgb(theme_edge()));
        if discussion {
            let agents = snapshot.map_or(&[][..], |s| s.agents.as_slice());
            right = right.child(heading("成员", agents.len(), theme_muted()));
            for (index, agent) in agents.iter().enumerate() {
                let name = text(agent, "name", "Agent");
                let agent_id = text(agent, "id", "");
                let run = snapshot.and_then(|s| {
                    s.runs
                        .iter()
                        .filter(|r| {
                            r["taskId"].as_str() == self.room_task_id.as_deref()
                                && r["agentId"] == agent_id
                        })
                        .max_by_key(|r| r["createdAt"].as_str().unwrap_or_default())
                });
                let mut member = row()
                    .gap(px(8.))
                    .child(
                        row()
                            .size(px(27.))
                            .flex_none()
                            .justify_center()
                            .rounded_full()
                            .bg(rgba((theme_accent() << 8) | 36))
                            .child(label(
                                name.chars().take(1).collect::<String>(),
                                ROOM_META_SIZE,
                                theme_accent(),
                            )),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(px(2.))
                            .child(
                                label(name, ROOM_META_SIZE, theme_text())
                                    .font_weight(Weight::MEDIUM),
                            )
                            .child(label(
                                text(agent, "role", ""),
                                ROOM_TINY_SIZE,
                                theme_muted(),
                            )),
                    );
                if task.is_some() {
                    member = member.child(
                        action(
                            ("edit-channel-agent", index),
                            "仅编辑当前频道角色",
                            cx,
                            move |a, _, cx| a.act(Action::RoomProfileEdit(index), cx),
                        )
                        .size(px(18.))
                        .child(self.art.element(
                            Art::Symbol("pencil", 12, theme_muted()),
                            14.,
                            14.,
                            window,
                        )),
                    );
                }
                if let Some(run) = run {
                    member = member.child(div().size(px(5.)).rounded_full().bg(rgb(
                        if run["status"] == "running" {
                            0x4ade80
                        } else {
                            theme_muted()
                        },
                    )));
                    if let Some(id) = run["input"]["sessionThreadId"].as_str().map(str::to_owned) {
                        member = member.child(
                            action(
                                ("agent-thread", index),
                                "打开工作会话",
                                cx,
                                move |a, _, cx| {
                                    a.room_open_thread(agent_id.clone(), id.clone(), cx)
                                },
                            )
                            .child(self.art.element(
                                Art::Symbol("arrow.up.right.square", 12, theme_accent()),
                                16.,
                                16.,
                                window,
                            )),
                        );
                    }
                }
                right = right.child(member);
            }
            right = right.child(rule());
            if let Some(t) = task {
                right = right
                    .child(
                        label("任务详情", ROOM_BODY_SIZE, theme_text())
                            .font_weight(Weight::SEMIBOLD),
                    )
                    .child(
                        div()
                            .text_color(rgb(theme_muted()))
                            .text_size(px(ROOM_META_SIZE))
                            .child(if t.objective.is_empty() {
                                "还没有任务说明".to_string()
                            } else {
                                t.objective.clone()
                            }),
                    );
                for (count, description) in [
                    (t.success_conditions.len(), "项成功条件"),
                    (t.required_artifacts.len(), "种必需产物"),
                ] {
                    if count > 0 {
                        right = right.child(label(
                            format!("{count} {description}"),
                            ROOM_META_SIZE,
                            theme_muted(),
                        ));
                    }
                }
            }
            right = right
                .child(rule())
                .child(heading("待处理事项", inbox, AMBER));
            if let Some(snapshot) = snapshot
                && !snapshot.usage.is_empty()
            {
                right = right.child(rule()).child(
                    label("工作区用量", ROOM_BODY_SIZE, theme_text()).font_weight(Weight::SEMIBOLD),
                );
                for usage in snapshot.usage.iter().take(6) {
                    right = right.child(label(
                        format!(
                            "{}  {:.2} {}",
                            text(usage, "metric", "用量"),
                            usage["amount"].as_f64().unwrap_or_default(),
                            text(usage, "unit", "")
                        ),
                        ROOM_META_SIZE,
                        theme_muted(),
                    ));
                }
            }
        } else {
            right = right.child(
                label("人工收件箱", ROOM_SECTION_SIZE, theme_text()).font_weight(Weight::SEMIBOLD),
            );
        }
        if inbox == 0 {
            right = right.child(label(
                if discussion {
                    "暂无人工审批"
                } else {
                    "没有待处理事项"
                },
                ROOM_META_SIZE,
                theme_muted(),
            ));
        }
        if let Some(snapshot) = snapshot {
            for (index, value) in snapshot
                .approvals
                .iter()
                .enumerate()
                .filter(|(_, v)| {
                    !discussion || v["taskId"].as_str() == self.room_task_id.as_deref()
                })
                .take(8)
            {
                let approval_id = text(value, "id", "");
                let approve_id = approval_id.clone();
                let reject_id = approval_id.clone();
                let pending = self
                    .room
                    .pending
                    .contains(&format!("approval:{approval_id}"));
                right = right.child(
                    room_surface(col().gap(px(5.)).p(px(9.)), Some(AMBER))
                        .child(label(
                            text(value, "title", "需要确认的操作"),
                            ROOM_META_SIZE,
                            theme_text(),
                        ))
                        .child(label(
                            text(value, "detail", ""),
                            ROOM_META_SIZE,
                            theme_muted(),
                        ))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(
                                    action(
                                        ("room-approve", index),
                                        if pending { "处理中…" } else { "批准" },
                                        cx,
                                        move |app, _, cx| {
                                            if !pending {
                                                app.room_approval_by_id(&approve_id, true, cx);
                                            }
                                        },
                                    )
                                    .px(px(7.))
                                    .when(pending, |d| d.opacity(0.6))
                                    .child(label(
                                        "批准",
                                        ROOM_META_SIZE,
                                        0x6ee7b7,
                                    )),
                                )
                                .child(
                                    action(
                                        ("room-reject", index),
                                        if pending { "处理中…" } else { "拒绝" },
                                        cx,
                                        move |app, _, cx| {
                                            if !pending {
                                                app.room_approval_by_id(&reject_id, false, cx);
                                            }
                                        },
                                    )
                                    .px(px(7.))
                                    .when(pending, |d| d.opacity(0.6))
                                    .child(label(
                                        "拒绝",
                                        ROOM_META_SIZE,
                                        0xf87171,
                                    )),
                                ),
                        ),
                );
            }
        }
        let center = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .id(("room-main-scroll", self.room_section as usize))
            .overflow_y_scroll()
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(rgb(blend(theme_base(), theme_accent(), 0.018)), 0.),
                gpui::linear_color_stop(rgb(blend(theme_base(), theme_raised(), 0.18)), 1.),
            ))
            .when(discussion, |d| {
                d.track_scroll(&self.room_scroll).on_scroll(cx.listener(
                    |app, _event: &gpui::ScrollEvent, _window, cx| {
                        // Messages are stored newest-first. Reaching the top
                        // requests the next older page and preserves the
                        // current anchor after the rows are prepended.
                        if app.room_scroll.offset().y >= px(-4.)
                            && app.room_has_more_messages
                            && !app.room_loading_more_messages
                        {
                            app.room_load_earlier_messages(cx);
                        }
                    },
                ))
            })
            .child(center);
        let main = col()
            .min_w_0()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .when_some(channel_header, |d, header| d.child(header))
            .child(center)
            .when_some(discussion_composer, |d, composer| d.child(composer));
        let right = div()
            .w(px(right_width))
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(rgb(theme_edge()))
            .id("room-inbox-scroll")
            .overflow_y_scroll()
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(rgb(blend(theme_panel(), theme_accent(), 0.022)), 0.),
                gpui::linear_color_stop(rgb(blend(theme_panel(), theme_base(), 0.34)), 1.),
            ))
            .child(right);
        let mut page = col().size_full().child(header);
        if self.room.loading && self.collaboration_snapshot.is_none() {
            page = page.child(label("正在读取协作室…", ROOM_BODY_SIZE, theme_muted()).p(px(8.)));
        }
        if let Some(error) = self.room.error.as_ref() {
            page = page.child(
                row()
                    .flex_none()
                    .px(px(12.))
                    .h(px(30.))
                    .gap(px(8.))
                    .child(label(error.clone(), ROOM_BODY_SIZE, AMBER).flex_1())
                    .child(
                        action("room-retry", "重新加载", cx, |a, _, cx| {
                            a.refresh_room(cx)
                        })
                        .child(label(
                            "重试",
                            ROOM_BODY_SIZE,
                            theme_accent(),
                        )),
                    ),
            );
        }
        if compact {
            page = page.child(self.room_compact_tabs(cx));
        }
        if self.room_agent_menu {
            let mut menu = row()
                .w_full()
                .flex_none()
                .items_center()
                .gap(px(7.))
                .px(px(17.))
                .py(px(7.))
                .bg(rgb(theme_raised()))
                .border_b_1()
                .border_color(rgb(theme_edge()))
                .flex_wrap()
                .child(label("选择成员", ROOM_META_SIZE, theme_muted()));
            if let Some(agents) = snapshot.map(|snapshot| &snapshot.agents) {
                for (index, agent) in agents.iter().enumerate() {
                    let name = text(agent, "name", "Agent");
                    let role = text(agent, "role", "开发");
                    menu = menu.child(
                        action(
                            ("room-run-agent", index),
                            format!("以 {name} 启动任务"),
                            cx,
                            move |app, _, cx| app.act(Action::RoomStartAgent(index), cx),
                        )
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .bg(gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(
                                rgb(blend(theme_panel(), theme_accent(), 0.08)),
                                0.,
                            ),
                            gpui::linear_color_stop(
                                rgb(blend(theme_panel(), theme_raised(), 0.7)),
                                1.,
                            ),
                        ))
                        .border_1()
                        .border_color(rgb(theme_edge()))
                        .child(label(
                            format!("{name} · {role}"),
                            ROOM_META_SIZE,
                            theme_text(),
                        )),
                    );
                }
            }
            page = page.child(menu);
        }
        let columns = row()
            .w_full()
            .flex_1()
            .min_h_0()
            .when(!compact, |d| d.child(left))
            .child(main)
            .when(inspector, |d| d.child(right));
        page.child(columns).child(self.room_run_dock(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_task_label_contrasts_with_normal_and_hover_gradients_in_every_theme() {
        for theme in THEMES {
            let backgrounds =
                task_button_backgrounds(theme.accent, theme.swatches[2], theme.text, theme.light);
            let ink = contrast_text(&backgrounds);
            for background in backgrounds {
                assert!(
                    contrast_ratio(ink, background) >= 4.5,
                    "{} has insufficient task-button contrast against #{background:06x}",
                    theme.name
                );
            }
        }
    }
}
