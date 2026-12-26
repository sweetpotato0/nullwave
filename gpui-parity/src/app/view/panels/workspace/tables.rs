use super::*;

pub(super) fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

pub(super) fn table_page() -> Div {
    col().w_full().gap(px(13.)).p(px(20.)).pb(px(24.))
}

fn page_window(total: usize, requested: usize, page_size: usize) -> (usize, usize, usize, usize) {
    let page_size = page_size.max(1);
    let pages = total.div_ceil(page_size).max(1);
    let page = requested.min(pages - 1);
    let start = page * page_size;
    (page, start, (start + page_size).min(total), pages)
}

fn table_pager(
    id: &'static str,
    page: usize,
    pages: usize,
    cx: &Context<NullwaveApp>,
    previous: impl Fn(&mut NullwaveApp, usize) + 'static,
    next: impl Fn(&mut NullwaveApp, usize) + 'static,
) -> Div {
    row()
        .w_full()
        .justify_between()
        .pt(px(3.))
        .child(label(
            format!("第 {} / {} 页", page + 1, pages),
            ROOM_META_SIZE,
            theme_muted(),
        ))
        .child(
            row()
                .gap(px(7.))
                .child(page_button(
                    format!("{id}-previous"),
                    "上一页",
                    page > 0,
                    cx,
                    move |app, _, cx| {
                        previous(app, page.saturating_sub(1));
                        cx.notify();
                    },
                ))
                .child(page_button(
                    format!("{id}-next"),
                    "下一页",
                    page + 1 < pages,
                    cx,
                    move |app, _, cx| {
                        next(app, (page + 1).min(pages - 1));
                        cx.notify();
                    },
                )),
        )
}

pub(super) fn page_title(title: &str, count: usize) -> Div {
    row()
        .w_full()
        .gap(px(9.))
        .pb(px(3.))
        .child(label(title.to_owned(), ROOM_TITLE_SIZE, theme_text()).font_weight(Weight::SEMIBOLD))
        .child(room_pill(count.to_string(), theme_accent()))
}

fn section_title(title: &str, detail: &str) -> Div {
    row()
        .w_full()
        .justify_between()
        .gap(px(10.))
        .child(
            label(title.to_owned(), ROOM_SECTION_SIZE, theme_text()).font_weight(Weight::SEMIBOLD),
        )
        .child(label(detail.to_owned(), ROOM_META_SIZE, theme_muted()))
}

pub(super) fn event_label(event: &str) -> (&'static str, u32) {
    let ink = match event {
        "task.created" | "task.transitioned" | "task.ready" | "task.reopened" => {
            ("任务", theme_accent())
        }
        "task.relation_added" | "task.relation_removed" => ("依赖关系", theme_accent()),
        "task.worktree_bound" | "task.worktree_cleared" => ("工作树", theme_accent()),
        "task.agent_profile_updated"
        | "task.agent_profile_reset"
        | "agent.invited"
        | "agent_template.created" => ("成员", theme_palette().swatches[1]),
        "message.created" | "message.responded" | "message.started" | "message.acknowledged" => {
            ("讨论", theme_palette().swatches[1])
        }
        "message.reopened" | "message.invalidated" => ("消息状态", theme_palette().swatches[3]),
        "artifact.submitted" | "artifact.version_created" => {
            ("产物提交", theme_palette().swatches[1])
        }
        "artifact.reviewed" => ("产物评审", theme_palette().swatches[2]),
        "approval.created" => ("待审批", theme_palette().swatches[3]),
        "approval.resolved" => ("审批完成", theme_palette().swatches[2]),
        "run.queued" | "run.start" => ("运行排队", theme_accent()),
        "run.transitioned" | "run.retried" => ("运行状态", theme_palette().swatches[3]),
        "run.session_attached" => ("会话已连接", theme_palette().swatches[1]),
        "memory.proposed" => ("记忆提议", theme_palette().swatches[3]),
        "memory.resolved" | "memory.revoked" => ("项目记忆", theme_palette().swatches[2]),
        "plugin.updated" | "plugin.version_added" | "plugin.task_scope_updated" => {
            ("能力包", theme_palette().swatches[1])
        }
        "policy.updated" => ("策略更新", theme_palette().swatches[3]),
        "usage.recorded" => ("用量记录", theme_muted()),
        _ => ("工作区活动", theme_muted()),
    };
    ink
}

fn event_detail(event: &Value) -> String {
    let mut parts = Vec::new();
    let title = field(event, "title");
    if !title.is_empty() {
        parts.push(title.to_owned());
    }
    let from = field(event, "from");
    let status = field(event, "status");
    if !from.is_empty() && !status.is_empty() {
        parts.push(format!(
            "{} → {}",
            room::status_title(from),
            room::status_title(status)
        ));
    } else if !status.is_empty() {
        parts.push(room::status_title(status).to_owned());
    }
    let content = field(event, "content");
    if !content.is_empty() {
        parts.push(content.to_owned());
    }
    let reason = field(event, "reason");
    if !reason.is_empty() {
        parts.push(reason.to_owned());
    }
    let metric = field(event, "metric");
    if !metric.is_empty() {
        parts.push(format!(
            "{metric} · {}",
            event["amount"].as_f64().unwrap_or_default()
        ));
    }
    parts.join("  ·  ")
}

fn small_action(
    id: impl Into<gpui::ElementId>,
    title: impl Into<gpui::SharedString>,
    cx: &Context<NullwaveApp>,
    f: impl Fn(&mut NullwaveApp, &mut Window, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    action(id, title, cx, f)
        .h(px(29.))
        .px(px(10.))
        .rounded_full()
        .bg(rgb(theme_raised()))
        .border_1()
        .border_color(rgb(theme_edge()))
}

fn page_button(
    id: impl Into<gpui::ElementId>,
    title: &'static str,
    enabled: bool,
    cx: &Context<NullwaveApp>,
    f: impl Fn(&mut NullwaveApp, &mut Window, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    if enabled {
        action(id, title, cx, f)
            .h(px(29.))
            .px(px(10.))
            .rounded_full()
            .bg(rgb(theme_raised()))
            .border_1()
            .border_color(rgb(theme_edge()))
            .child(label(title, ROOM_META_SIZE, theme_accent()))
    } else {
        action(id, title, cx, |_, _, _| {})
            .h(px(29.))
            .px(px(10.))
            .rounded_full()
            .opacity(0.5)
            .bg(rgb(theme_raised()))
            .border_1()
            .border_color(rgb(theme_edge()))
            .child(label(title, ROOM_META_SIZE, theme_muted()))
    }
}

fn table_header(columns: &[(&str, f32)]) -> Stateful<Div> {
    let mut header = row()
        .id("room-table-header")
        .role(gpui::Role::Row)
        .w_full()
        .h(px(34.))
        .flex_none()
        .gap(px(9.))
        .px(px(12.))
        .bg(rgb(theme_raised()))
        .border_b_1()
        .border_color(rgb(theme_edge()));
    for (title, width) in columns {
        header = header.child(label(*title, ROOM_TINY_SIZE, theme_muted()).w(px(*width)));
    }
    header
}

fn table_row_base(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Row)
        .flex()
        .items_center()
        .w_full()
        .min_w_0()
        .min_h(px(48.))
        .gap(px(9.))
        .px(px(12.))
        .border_b_1()
        .border_color(theme_tint(theme_edge(), 150))
        .hover(|d| d.bg(theme_tint(theme_accent(), 11)))
}

fn content_cell(title: String, detail: String, ink: u32) -> Div {
    col()
        .flex_1()
        .min_w_0()
        .gap(px(3.))
        .child(
            label(title, ROOM_BODY_SIZE, theme_text())
                .font_weight(Weight::MEDIUM)
                .w_full(),
        )
        .when(!detail.is_empty(), |d| {
            d.child(label(detail, ROOM_META_SIZE, ink).w_full())
        })
}

fn kind_label(kind: room::InboxKind) -> (&'static str, u32) {
    match kind {
        room::InboxKind::Approval => ("审批", theme_palette().swatches[3]),
        room::InboxKind::Run => ("运行", theme_palette().swatches[4]),
        room::InboxKind::Message => ("消息", theme_accent()),
        room::InboxKind::Artifact => ("产物", theme_palette().swatches[1]),
        room::InboxKind::Task => ("任务", theme_muted()),
    }
}

impl NullwaveApp {
    pub(super) fn room_compact_tabs(&self, cx: &Context<Self>) -> Stateful<Div> {
        let items = [
            (RoomSection::Tasks, "任务"),
            (RoomSection::Inbox, "收件箱"),
            (RoomSection::Discussion, "讨论"),
            (RoomSection::TaskGraph, "关系"),
            (RoomSection::Agents, "成员"),
            (RoomSection::Artifacts, "产物"),
            (RoomSection::Timeline, "动态"),
            (RoomSection::Memory, "记忆"),
            (RoomSection::Capabilities, "能力"),
        ];
        let mut tabs = row()
            .id("room-compact-tabs")
            .w_full()
            .flex_none()
            .gap(px(5.))
            .px(px(9.))
            .py(px(7.))
            .overflow_x_scroll()
            .border_b_1()
            .border_color(rgb(theme_edge()));
        for (section, title) in items {
            let selected = self.room_section == section;
            let title = if section == RoomSection::Inbox {
                format!("{title} {}", self.room.unread())
            } else {
                title.to_owned()
            };
            tabs = tabs.child(
                action(
                    ("room-compact-tab", section as usize),
                    title.clone(),
                    cx,
                    move |app, _, cx| app.room_navigate(section, cx),
                )
                .flex_none()
                .h(px(31.))
                .px(px(11.))
                .rounded_full()
                .when(selected, |d| {
                    d.bg(theme_tint(theme_accent(), 31))
                        .border_1()
                        .border_color(theme_tint(theme_accent(), 82))
                })
                .when(!selected, |d| d.bg(rgb(theme_raised())))
                .child(label(
                    title,
                    ROOM_META_SIZE,
                    if selected {
                        theme_accent()
                    } else {
                        theme_muted()
                    },
                )),
            );
        }
        tabs
    }

    pub(super) fn room_inbox(&self, width: f32, cx: &Context<Self>) -> Div {
        let total = self.room.inbox_rows().count();
        let page_size = if width < 700. { 12 } else { 20 };
        let pages = total.div_ceil(page_size).max(1);
        let start = self.room.inbox_page * page_size;
        let end = (start + page_size).min(total);
        let rows = self
            .room
            .inbox_rows()
            .skip(start)
            .take(end.saturating_sub(start))
            .cloned()
            .collect::<Vec<_>>();
        let mut controls = row().w_full().gap(px(7.)).flex_wrap();
        let unread_only = self.room.inbox_unread_only;
        controls = controls.child(
            small_action("room-inbox-unread", "筛选未读", cx, move |a, _, cx| {
                a.room.inbox_unread_only = !a.room.inbox_unread_only;
                a.room.inbox_page = 0;
                cx.notify();
            })
            .when(unread_only, |d| {
                d.border_color(theme_tint(theme_accent(), 130))
                    .bg(theme_tint(theme_accent(), 24))
            })
            .child(label(
                if unread_only {
                    "● 未读"
                } else {
                    "○ 全部"
                },
                ROOM_META_SIZE,
                if unread_only {
                    theme_accent()
                } else {
                    theme_muted()
                },
            )),
        );
        let newest = self.room.inbox_newest;
        controls = controls.child(
            small_action("room-inbox-order", "切换时间排序", cx, |a, _, cx| {
                a.room.inbox_newest = !a.room.inbox_newest;
                a.room.inbox_page = 0;
                cx.notify();
            })
            .child(label(
                if newest {
                    "最近优先"
                } else {
                    "优先事项"
                },
                ROOM_META_SIZE,
                theme_muted(),
            )),
        );
        controls = controls.child(
            small_action(
                "room-inbox-clear",
                "清除已读消息与失败运行",
                cx,
                |a, _, cx| {
                    a.room.clear_read();
                    cx.notify();
                },
            )
            .child(label("清理已读", ROOM_META_SIZE, theme_muted())),
        );
        let mut table = col()
            .id("room-inbox-table")
            .role(gpui::Role::Table)
            .w_full()
            .flex_none()
            .rounded(px(11.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(theme_edge()))
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(rgb(theme_panel()), 0.),
                gpui::linear_color_stop(rgb(blend(theme_panel(), theme_raised(), 0.48)), 1.),
            ));
        table = table.child(table_header(&[
            ("类型", 58.),
            ("事项", 200.),
            ("状态", 78.),
            ("时间", 94.),
        ]));
        if rows.is_empty() {
            table = table
                .child(label("当前筛选下没有待处理事项", ROOM_BODY_SIZE, theme_muted()).p(px(22.)));
        }
        for item in rows {
            let key = item.key.clone();
            let expanded = self.room.inbox_expanded.contains(&key);
            let (kind, kind_ink) = kind_label(item.kind);
            let task_title = item
                .task_id
                .as_deref()
                .and_then(|id| self.collaboration.iter().find(|task| task.id == id))
                .map(|task| task.title.clone())
                .unwrap_or_else(|| "工作区".into());
            let unread = !self.room.inbox_read.contains(&key);
            let mut line = table_row_base(format!("room-inbox-row-{}", item.key))
                .when(unread, |d| d.bg(theme_tint(theme_accent(), 7)))
                .child(room_status_pill(kind, kind_ink).w(px(58.)))
                .child(content_cell(
                    item.title.clone(),
                    task_title,
                    if unread { theme_text() } else { theme_muted() },
                ))
                .child(room_status_pill(room::status_title(&item.status), kind_ink).w(px(78.)))
                .child(
                    label(
                        room::local_date(&item.created_at, false),
                        ROOM_TINY_SIZE,
                        theme_muted(),
                    )
                    .font_family(MONO)
                    .w(px(94.)),
                )
                .child(label(
                    if expanded { "⌃" } else { "⌄" },
                    ROOM_META_SIZE,
                    theme_muted(),
                ));
            let toggle_key = key.clone();
            line = line.on_click(cx.listener(move |app, _, _, cx| {
                if !app.room.inbox_expanded.remove(&toggle_key) {
                    app.room.inbox_expanded.insert(toggle_key.clone());
                }
                cx.notify();
            }));
            table = table.child(line);
            if expanded {
                let mut detail = col()
                    .w_full()
                    .gap(px(8.))
                    .px(px(78.))
                    .py(px(10.))
                    .bg(rgb(theme_panel()))
                    .child(label(item.detail.clone(), ROOM_BODY_SIZE, theme_text()).w_full());
                if let Some(task_id) = item.task_id.as_ref() {
                    let id = task_id.clone();
                    detail = detail.child(
                        small_action(
                            format!("inbox-task-{}", item.key),
                            "打开关联任务",
                            cx,
                            move |a, _, cx| a.room_show_task(&id, cx),
                        )
                        .child(label(
                            "打开任务讨论 ↗",
                            ROOM_META_SIZE,
                            theme_accent(),
                        )),
                    );
                }
                if item.kind == room::InboxKind::Approval && item.urgency == 0 {
                    let id = item.object_id.clone();
                    let approve_id = id.clone();
                    detail = detail.child(
                        row()
                            .gap(px(7.))
                            .child(
                                small_action(
                                    format!("inbox-approve-{id}"),
                                    "批准",
                                    cx,
                                    move |a, _, cx| a.room_approval_by_id(&approve_id, true, cx),
                                )
                                .child(label(
                                    "批准",
                                    ROOM_META_SIZE,
                                    theme_success(),
                                )),
                            )
                            .child(
                                small_action(
                                    format!("inbox-reject-{id}"),
                                    "拒绝",
                                    cx,
                                    move |a, _, cx| a.room_approval_by_id(&id, false, cx),
                                )
                                .child(label(
                                    "拒绝",
                                    ROOM_META_SIZE,
                                    theme_palette().swatches[4],
                                )),
                            ),
                    );
                }
                if item.kind == room::InboxKind::Run
                    && let Some(run) = self
                        .collaboration_snapshot
                        .as_ref()
                        .and_then(|snapshot| {
                            snapshot.dock.iter().find(|run| run.id == item.object_id)
                        })
                        .cloned()
                    && run.thread.is_some()
                {
                    detail = detail.child(
                        small_action(
                            format!("inbox-run-{}", item.object_id),
                            "打开关联工作会话",
                            cx,
                            move |a, _, cx| a.room_show_run(&run, cx),
                        )
                        .child(label(
                            "打开工作会话 ↗",
                            ROOM_META_SIZE,
                            theme_accent(),
                        )),
                    );
                }
                if item.kind == room::InboxKind::Message {
                    if let Some(task_id) = item.task_id.clone() {
                        let message_id = item.object_id.clone();
                        detail = detail.child(
                            small_action(
                                format!("inbox-reply-{}", item.object_id),
                                "回复此消息",
                                cx,
                                move |a, _, cx| {
                                    a.room_show_task(&task_id, cx);
                                    a.room_reply_to_id = Some(message_id.clone());
                                    a.focus(Field::RoomMessage);
                                    cx.notify();
                                },
                            )
                            .child(label(
                                "回复此消息 ↩",
                                ROOM_META_SIZE,
                                theme_accent(),
                            )),
                        );
                    }
                }
                if item.kind == room::InboxKind::Artifact {
                    let artifact_id = item.object_id.clone();
                    let task_id = item.task_id.clone();
                    detail = detail.child(
                        small_action(
                            format!("inbox-artifact-{}", item.object_id),
                            "查看产物",
                            cx,
                            move |a, _, cx| {
                                if let Some(task_id) = task_id.as_deref() {
                                    a.room_show_task(task_id, cx);
                                }
                                a.room.open_artifact = Some(artifact_id.clone());
                                a.room_navigate(RoomSection::Artifacts, cx);
                                a.refresh_room(cx);
                            },
                        )
                        .child(label(
                            "打开产物详情 ↗",
                            ROOM_META_SIZE,
                            theme_accent(),
                        )),
                    );
                }
                let read_key = item.key.clone();
                detail = detail.child(
                    small_action(
                        format!("inbox-read-{}", item.key),
                        if unread {
                            "标记已读"
                        } else {
                            "标记未读"
                        },
                        cx,
                        move |a, _, cx| {
                            if !a.room.inbox_read.remove(&read_key) {
                                a.room.inbox_read.insert(read_key.clone());
                            }
                            cx.notify();
                        },
                    )
                    .child(label(
                        if unread {
                            "标记已读"
                        } else {
                            "标记未读"
                        },
                        ROOM_META_SIZE,
                        theme_accent(),
                    )),
                );
                if item.dismissible() {
                    let dismiss_key = item.key.clone();
                    detail = detail.child(
                        small_action(
                            format!("inbox-dismiss-{}", item.key),
                            "从收件箱清除",
                            cx,
                            move |a, _, cx| {
                                a.room.inbox_dismissed.insert(dismiss_key.clone());
                                a.room.inbox_expanded.remove(&dismiss_key);
                                a.room.inbox_page = 0;
                                cx.notify();
                            },
                        )
                        .child(label(
                            "清除此项",
                            ROOM_META_SIZE,
                            theme_muted(),
                        )),
                    );
                }
                table = table.child(detail);
            }
        }
        let mut pager = row().w_full().justify_between().pt(px(3.)).child(label(
            format!(
                "{}–{} / {} 项",
                if total == 0 { 0 } else { start + 1 },
                end,
                total
            ),
            ROOM_META_SIZE,
            theme_muted(),
        ));
        let prev = self.room.inbox_page;
        pager = pager.child(
            row()
                .gap(px(7.))
                .child(page_button(
                    "room-inbox-prev",
                    "上一页",
                    prev > 0,
                    cx,
                    |a, _, cx| {
                        a.room.inbox_page = a.room.inbox_page.saturating_sub(1);
                        cx.notify();
                    },
                ))
                .child(label(
                    format!("{} / {}", prev + 1, pages),
                    ROOM_TINY_SIZE,
                    theme_muted(),
                ))
                .child(page_button(
                    "room-inbox-next",
                    "下一页",
                    prev + 1 < pages,
                    cx,
                    move |a, _, cx| {
                        a.room.inbox_page = (a.room.inbox_page + 1).min(pages - 1);
                        cx.notify();
                    },
                )),
        );
        table_page()
            .child(page_title("收件箱", total))
            .child(section_title(
                "需要关注",
                "审批、Agent 请求、失败运行与产物评审",
            ))
            .child(controls)
            .child(table)
            .child(pager)
    }

    pub(super) fn room_graph(&self, width: f32, cx: &Context<Self>) -> Div {
        let Some(task_id) = self.room_task_id.as_deref() else {
            return table_page().child(page_title("任务关系", 0)).child(label(
                "先从项目任务中选择一个任务。",
                ROOM_BODY_SIZE,
                theme_muted(),
            ));
        };
        let snapshot = self.collaboration_snapshot.as_ref();
        let relations = snapshot.map_or(&[][..], |s| s.relations.as_slice());
        let related = relations
            .iter()
            .filter(|relation| {
                field(relation, "fromTaskId") == task_id || field(relation, "toTaskId") == task_id
            })
            .collect::<Vec<_>>();
        let page_size = if width < 720. { 12 } else { 20 };
        let (page, start, end, pages) =
            page_window(related.len(), self.room.relation_page, page_size);
        let mut table = col()
            .id("room-task-relations-table")
            .role(gpui::Role::Table)
            .w_full()
            .rounded(px(11.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(theme_edge()));
        table = table.child(table_header(&[
            ("关系", 112.),
            ("关联任务", 250.),
            ("说明", 230.),
            ("状态", 82.),
        ]));
        for relation in related.iter().skip(start).take(end - start) {
            let from_id = field(relation, "fromTaskId");
            let to_id = field(relation, "toTaskId");
            let other_id = if from_id == task_id { to_id } else { from_id };
            let other = self.collaboration.iter().find(|task| task.id == other_id);
            let title = other.map_or_else(
                || "关联任务不在当前加载范围".into(),
                |task| task.title.clone(),
            );
            let status = other.map_or("未知", |task| task.status.as_str());
            let (status, ink) = status_text(status);
            let id = other_id.to_owned();
            table = table.child(
                table_row_base(format!("room-relation-{}", field(relation, "id")))
                    .child(
                        room_status_pill(
                            relation_title(field(relation, "relationType")),
                            theme_accent(),
                        )
                        .w(px(112.)),
                    )
                    .child(
                        action(
                            format!("room-relation-open-{id}"),
                            title.clone(),
                            cx,
                            move |a, _, cx| a.room_show_task(&id, cx),
                        )
                        .flex_1()
                        .justify_start()
                        .child(label(title, ROOM_BODY_SIZE, theme_text())),
                    )
                    .child(
                        label(
                            relation_detail(field(relation, "relationType")),
                            ROOM_META_SIZE,
                            theme_muted(),
                        )
                        .w(px(230.)),
                    )
                    .child(room_status_pill(status, ink).w(px(82.))),
            );
        }
        if related.is_empty() {
            table = table.child(
                label(
                    "当前任务还没有显式关系，可在任务执行时添加依赖、评审或交接关系。",
                    ROOM_BODY_SIZE,
                    theme_muted(),
                )
                .p(px(18.)),
            );
        }
        let mut ancestry = Vec::new();
        let mut cursor = self
            .collaboration
            .iter()
            .find(|task| task.id == task_id)
            .and_then(|task| task.parent_id.clone());
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = cursor {
            if !seen.insert(id.clone()) {
                break;
            }
            let Some(task) = self.collaboration.iter().find(|task| task.id == id) else {
                break;
            };
            ancestry.push((task.id.clone(), task.title.clone(), task.status.clone()));
            cursor = task.parent_id.clone();
        }
        let mut hierarchy = col()
            .w_full()
            .gap(px(3.))
            .rounded(px(11.))
            .p(px(12.))
            .bg(rgb(theme_panel()))
            .border_1()
            .border_color(rgb(theme_edge()))
            .child(section_title("父级任务", "沿层级查看项目目标"));
        if ancestry.is_empty() {
            hierarchy = hierarchy
                .child(label("当前任务位于顶层", ROOM_BODY_SIZE, theme_muted()).pt(px(7.)));
        }
        for (id, title, state) in ancestry.into_iter().rev() {
            hierarchy = hierarchy.child(
                action(
                    format!("room-parent-task-{id}"),
                    title.clone(),
                    cx,
                    move |a, _, cx| a.room_show_task(&id, cx),
                )
                .justify_start()
                .h(px(34.))
                .px(px(8.))
                .child(label(
                    format!("⌁  {title}  ·  {}", room::status_title(&state)),
                    ROOM_BODY_SIZE,
                    theme_text(),
                )),
            );
        }
        table_page()
            .child(page_title("任务关系", related.len()))
            .child(hierarchy)
            .child(table)
            .child(table_pager(
                "room-relations-pager",
                page,
                pages,
                cx,
                |app, page| app.room.relation_page = page,
                |app, page| app.room.relation_page = page,
            ))
    }

    pub(super) fn room_members(&self, width: f32, cx: &Context<Self>) -> Div {
        let agents = self
            .collaboration_snapshot
            .as_ref()
            .map_or(&[][..], |s| s.agents.as_slice());
        let page_size = if width < 720. { 12 } else { 20 };
        let (page, start, end, pages) = page_window(agents.len(), self.room.member_page, page_size);
        let mut table = col()
            .id("room-members-table")
            .role(gpui::Role::Table)
            .w_full()
            .rounded(px(11.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(theme_edge()));
        table = table.child(table_header(&[
            ("成员", 210.),
            ("角色与能力", 240.),
            ("状态", 88.),
            ("工作会话", 124.),
        ]));
        for (index, agent) in agents.iter().enumerate().skip(start).take(end - start) {
            let id = field(agent, "id").to_owned();
            let name = if field(agent, "name").is_empty() {
                "成员"
            } else {
                field(agent, "name")
            };
            let role = field(agent, "role");
            let capability = field(agent, "capability");
            let status = field(agent, "status");
            let (_, ink) = status_text(status);
            let run = self
                .collaboration_snapshot
                .as_ref()
                .and_then(|s| s.runs.iter().rev().find(|run| field(run, "agentId") == id));
            let thread = run
                .and_then(|run| run["input"]["sessionThreadId"].as_str())
                .map(str::to_owned);
            let mut row = table_row_base(format!("room-agent-row-{id}"))
                .child(content_cell(name.into(), String::new(), theme_muted()).w(px(210.)))
                .child(content_cell(role.into(), capability.into(), theme_muted()).w(px(240.)))
                .child(
                    room_status_pill(
                        if status.is_empty() {
                            "空闲"
                        } else {
                            room::status_title(status)
                        },
                        ink,
                    )
                    .w(px(88.)),
                );
            if let Some(thread) = thread {
                let agent_id = id.clone();
                row = row.child(
                    small_action(
                        format!("room-agent-session-{id}"),
                        "打开工作会话",
                        cx,
                        move |a, _, cx| a.room_open_thread(agent_id.clone(), thread.clone(), cx),
                    )
                    .child(label("打开 ↗", ROOM_META_SIZE, theme_accent()))
                    .w(px(124.)),
                );
            } else {
                row = row.child(label("暂无", ROOM_META_SIZE, theme_muted()).w(px(124.)));
            }
            if self.room_task_id.is_some() {
                row = row.child(
                    small_action(
                        format!("room-agent-edit-{id}"),
                        "编辑任务内角色",
                        cx,
                        move |a, _, cx| a.act(Action::RoomProfileEdit(index), cx),
                    )
                    .child(label("编辑", ROOM_META_SIZE, theme_muted())),
                );
            }
            table = table.child(row);
        }
        if agents.is_empty() {
            table = table
                .child(label("当前项目还没有协作成员。", ROOM_BODY_SIZE, theme_muted()).p(px(20.)));
        }
        table_page()
            .child(page_title("协作成员", agents.len()))
            .child(section_title("项目成员", "成员配置与当前任务角色相互独立"))
            .child(table)
            .child(table_pager(
                "room-members-pager",
                page,
                pages,
                cx,
                |app, page| app.room.member_page = page,
                |app, page| app.room.member_page = page,
            ))
    }

    pub(super) fn room_artifacts(&self, width: f32, cx: &Context<Self>) -> Div {
        let artifacts = self
            .collaboration_snapshot
            .as_ref()
            .map_or(&[][..], |s| s.artifacts.as_slice());
        let page_size = if width < 720. { 10 } else { 16 };
        let (page_index, start, end, pages) =
            page_window(artifacts.len(), self.room.artifact_page, page_size);
        let mut page = table_page()
            .child(page_title("共享产物", artifacts.len()))
            .child(section_title(
                "项目交付",
                "按版本审阅需求、代码、测试与发布记录",
            ))
            .child(input_box(
                self,
                Field::RoomReviewComment,
                "填写评审意见（可选）",
                34.,
                cx,
            ));
        for (index, artifact) in artifacts.iter().enumerate().skip(start).take(end - start) {
            let id = field(artifact, "id").to_owned();
            let title = if field(artifact, "title").is_empty() {
                "未命名产物"
            } else {
                field(artifact, "title")
            };
            let status = field(artifact, "status");
            let (status, ink) = status_text(status);
            let expanded = self.room_artifact_details.contains_key(&id);
            let mut card = col()
                .w_full()
                .gap(px(7.))
                .p(px(13.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(rgb(theme_panel()), 0.),
                    gpui::linear_color_stop(rgb(blend(theme_panel(), theme_raised(), 0.52)), 1.),
                ));
            card = card.child(
                row()
                    .w_full()
                    .gap(px(9.))
                    .child(content_cell(
                        title.into(),
                        format!(
                            "{}  ·  第 {} 版",
                            artifact_type(field(artifact, "artifactType")),
                            artifact["latestVersion"].as_i64().unwrap_or(1)
                        ),
                        theme_muted(),
                    ))
                    .child(room_status_pill(status, ink))
                    .child(
                        small_action(
                            format!("artifact-open-{id}"),
                            "展开产物",
                            cx,
                            move |a, _, cx| a.act(Action::RoomArtifactLoad(index), cx),
                        )
                        .child(label(
                            if expanded { "收起" } else { "查看内容" },
                            ROOM_META_SIZE,
                            theme_accent(),
                        )),
                    ),
            );
            if let Some(task) = self
                .collaboration
                .iter()
                .find(|task| task.id == field(artifact, "taskId"))
            {
                card = card.child(label(
                    format!("所属任务  {}", task.title),
                    ROOM_META_SIZE,
                    theme_muted(),
                ));
            }
            if expanded {
                let detail = &self.room_artifact_details[&id];
                let version = detail["versions"].as_array().and_then(|items| items.last());
                if let Some(version) = version {
                    card = card.child(self.room_body(
                        &format!("artifact-{id}"),
                        field(version, "content"),
                        cx,
                    ));
                }
                if status == "pending_review" {
                    let approved = index;
                    let changed = index;
                    card = card.child(
                        row()
                            .gap(px(7.))
                            .child(
                                small_action(
                                    format!("artifact-accept-{id}"),
                                    "接受产物",
                                    cx,
                                    move |a, _, cx| {
                                        a.act(Action::RoomArtifactReview(approved, "accepted"), cx)
                                    },
                                )
                                .child(label(
                                    "接受",
                                    ROOM_META_SIZE,
                                    theme_success(),
                                )),
                            )
                            .child(
                                small_action(
                                    format!("artifact-request-changes-{id}"),
                                    "要求修改",
                                    cx,
                                    move |a, _, cx| {
                                        a.act(
                                            Action::RoomArtifactReview(
                                                changed,
                                                "changes_requested",
                                            ),
                                            cx,
                                        )
                                    },
                                )
                                .child(label(
                                    "要求修改",
                                    ROOM_META_SIZE,
                                    theme_palette().swatches[3],
                                )),
                            ),
                    );
                }
            }
            page = page.child(card);
        }
        if artifacts.is_empty() {
            page = page.child(room_surface(
                col().w_full().p(px(19.)).child(label(
                    "暂无共享产物",
                    ROOM_BODY_SIZE,
                    theme_muted(),
                )),
                None,
            ));
        }
        page.child(table_pager(
            "room-artifacts-pager",
            page_index,
            pages,
            cx,
            |app, page| app.room.artifact_page = page,
            |app, page| app.room.artifact_page = page,
        ))
    }

    pub(super) fn room_memories(&self, width: f32, cx: &Context<Self>) -> Div {
        let Some(snapshot) = self.collaboration_snapshot.as_ref() else {
            return table_page().child(page_title("项目记忆", 0));
        };
        let pending = snapshot
            .memories
            .iter()
            .enumerate()
            .filter(|(_, value)| field(value, "status") == "proposed")
            .collect::<Vec<_>>();
        let active = snapshot
            .long_term_memories
            .iter()
            .enumerate()
            .collect::<Vec<_>>();
        let page_size = if width < 720. { 8 } else { 12 };
        let (pending_page, pending_start, pending_end, pending_pages) =
            page_window(pending.len(), self.room.memory_pending_page, page_size);
        let (active_page, active_start, active_end, active_pages) =
            page_window(active.len(), self.room.memory_active_page, page_size);
        let mut page = table_page()
            .child(page_title("项目记忆", pending.len() + active.len()))
            .child(section_title("待确认提议", "确认后才会进入长期项目上下文"));
        if pending.is_empty() {
            page = page.child(label("没有待确认的记忆提议", ROOM_META_SIZE, theme_muted()));
        }
        for (index, value) in pending
            .into_iter()
            .skip(pending_start)
            .take(pending_end - pending_start)
        {
            let id = field(value, "id");
            let mut card = col()
                .w_full()
                .gap(px(7.))
                .p(px(12.))
                .rounded(px(9.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(rgb(theme_panel()))
                .child(
                    label(
                        field(value, "content").to_owned(),
                        ROOM_BODY_SIZE,
                        theme_text(),
                    )
                    .w_full(),
                )
                .child(
                    row()
                        .gap(px(7.))
                        .child(room_pill(
                            scope_title(field(value, "scope")),
                            theme_accent(),
                        ))
                        .child(room_pill("待评审", theme_palette().swatches[3])),
                );
            let accept = index;
            let reject = index;
            card = card.child(
                row()
                    .gap(px(7.))
                    .child(
                        small_action(
                            format!("memory-accept-{id}"),
                            "接受记忆",
                            cx,
                            move |a, _, cx| {
                                a.act(Action::RoomMemoryResolve(accept, "accepted"), cx)
                            },
                        )
                        .child(label(
                            "接受并保存",
                            ROOM_META_SIZE,
                            theme_success(),
                        )),
                    )
                    .child(
                        small_action(
                            format!("memory-reject-{id}"),
                            "拒绝记忆",
                            cx,
                            move |a, _, cx| {
                                a.act(Action::RoomMemoryResolve(reject, "rejected"), cx)
                            },
                        )
                        .child(label(
                            "拒绝",
                            ROOM_META_SIZE,
                            theme_palette().swatches[4],
                        )),
                    ),
            );
            page = page.child(card);
        }
        page = page.child(table_pager(
            "room-memory-pending-pager",
            pending_page,
            pending_pages,
            cx,
            |app, page| app.room.memory_pending_page = page,
            |app, page| app.room.memory_pending_page = page,
        ));
        page = page.child(section_title("已保存记忆", "Agent 可在后续任务中引用"));
        if active.is_empty() {
            page = page.child(label("还没有启用的项目记忆", ROOM_META_SIZE, theme_muted()));
        }
        for (index, value) in active
            .into_iter()
            .skip(active_start)
            .take(active_end - active_start)
        {
            let id = field(value, "id");
            let mut card = col()
                .w_full()
                .gap(px(6.))
                .p(px(12.))
                .rounded(px(9.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(rgb(theme_panel()))
                .child(
                    label(
                        field(value, "content").to_owned(),
                        ROOM_BODY_SIZE,
                        theme_text(),
                    )
                    .w_full(),
                )
                .child(
                    row()
                        .gap(px(7.))
                        .child(room_pill(
                            scope_title(field(value, "scope")),
                            theme_accent(),
                        ))
                        .child(room_status_pill(
                            room::status_title(field(value, "status")),
                            theme_success(),
                        ))
                        .child(
                            label(
                                room::local_date(field(value, "updatedAt"), false),
                                ROOM_TINY_SIZE,
                                theme_muted(),
                            )
                            .font_family(MONO),
                        ),
                );
            card = card.child(
                small_action(
                    format!("memory-revoke-{id}"),
                    "撤销长期记忆",
                    cx,
                    move |a, _, cx| a.act(Action::RoomMemoryRevoke(index), cx),
                )
                .child(label("撤销", ROOM_META_SIZE, theme_palette().swatches[3])),
            );
            page = page.child(card);
        }
        page.child(table_pager(
            "room-memory-active-pager",
            active_page,
            active_pages,
            cx,
            |app, page| app.room.memory_active_page = page,
            |app, page| app.room.memory_active_page = page,
        ))
    }

    pub(super) fn room_timeline(&self, width: f32, cx: &Context<Self>) -> Div {
        let Some(snapshot) = self.collaboration_snapshot.as_ref() else {
            return table_page().child(page_title("活动时间线", 0));
        };
        let mut page = table_page().child(page_title(
            "活动时间线",
            snapshot.events.len() + snapshot.runs.len(),
        ));
        let include_runs = self.room.timeline_runs;
        let include_project = self.room.timeline_project;
        let toggle_runs = small_action(
            "timeline-toggle-runs",
            "显示运行记录",
            cx,
            |a, _, cx| {
                a.room.timeline_runs = !a.room.timeline_runs;
                a.room.timeline_page = 0;
                cx.notify();
            },
        )
        .child(label(
            if include_runs {
                "✓ 运行记录"
            } else {
                "＋ 运行记录"
            },
            ROOM_META_SIZE,
            if include_runs {
                theme_accent()
            } else {
                theme_muted()
            },
        ));
        let toggle_project = small_action(
            "timeline-toggle-project",
            "显示项目级活动",
            cx,
            |a, _, cx| {
                a.room.timeline_project = !a.room.timeline_project;
                a.room.timeline_page = 0;
                cx.notify();
            },
        )
        .child(label(
            if include_project {
                "✓ 项目活动"
            } else {
                "＋ 项目活动"
            },
            ROOM_META_SIZE,
            if include_project {
                theme_accent()
            } else {
                theme_muted()
            },
        ));
        page = page.child(row().gap(px(7.)).child(toggle_runs).child(toggle_project));
        let task = self.room_task_id.as_deref().unwrap_or_default();
        let mut events = snapshot
            .events
            .iter()
            .filter(|event| {
                include_project
                    || field(event, "taskId") == task
                    || field(event, "toTaskId") == task
            })
            .cloned()
            .collect::<Vec<_>>();
        if include_runs {
            for run in &snapshot.history {
                events.push(json!({"id":format!("run:{}",field(run,"id")),"eventType":"run.transitioned","createdAt":field(run,"finishedAt").to_owned().if_empty(field(run,"createdAt")),"taskId":field(run,"taskId"),"agentId":field(run,"agentId"),"status":field(run,"status"),"title":field(run,"id"),"content":field(run,"content"),"attempt":run["attempt"]}));
            }
        }
        events.sort_by_cached_key(|event| {
            std::cmp::Reverse(room::timestamp(field(event, "createdAt")))
        });
        let total = events.len();
        let page_size = if width < 720. { 20 } else { 36 };
        let pages = total.div_ceil(page_size).max(1);
        let selected = self.room.timeline_page.min(pages - 1);
        let start = selected * page_size;
        let end = (start + page_size).min(total);
        let mut table = col()
            .id("room-timeline-table")
            .role(gpui::Role::Table)
            .w_full()
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(theme_edge()));
        table = table.child(table_header(&[
            ("活动", 108.),
            ("内容", 220.),
            ("任务", 200.),
            ("时间", 104.),
        ]));
        for event in events.into_iter().skip(start).take(page_size) {
            let (name, ink) = event_label(field(&event, "eventType"));
            let task_title = if field(&event, "taskId").is_empty() {
                "项目级活动".to_owned()
            } else {
                self.collaboration
                    .iter()
                    .find(|t| t.id == field(&event, "taskId"))
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| "任务已归档或尚未加载".into())
            };
            let detail = event_detail(&event);
            let time = field(&event, "createdAt");
            let task_id = field(&event, "taskId").to_owned();
            let row = table_row_base(format!("timeline-{}", field(&event, "id")))
                .child(room_status_pill(name, ink).w(px(108.)))
                .child(content_cell(detail, String::new(), theme_muted()).w(px(220.)))
                .child(if task_id.is_empty() {
                    div()
                        .w(px(200.))
                        .child(label(task_title, ROOM_META_SIZE, theme_muted()))
                } else {
                    div().w(px(200.)).child(
                        action(
                            format!("timeline-task-{task_id}"),
                            task_title.clone(),
                            cx,
                            move |a, _, cx| a.room_show_task(&task_id, cx),
                        )
                        .justify_start()
                        .child(label(
                            task_title,
                            ROOM_META_SIZE,
                            theme_text(),
                        )),
                    )
                })
                .child(
                    label(room::local_date(time, false), ROOM_TINY_SIZE, theme_muted())
                        .font_family(MONO)
                        .w(px(104.)),
                );
            table = table.child(row);
        }
        let prev = selected;
        page = page.child(table).child(
            row()
                .w_full()
                .justify_between()
                .pt(px(2.))
                .child(label(
                    format!(
                        "{}–{} / {} 条",
                        if total == 0 { 0 } else { start + 1 },
                        end,
                        total
                    ),
                    ROOM_META_SIZE,
                    theme_muted(),
                ))
                .child(
                    row()
                        .gap(px(6.))
                        .child(page_button(
                            "timeline-prev",
                            "上一页",
                            prev > 0,
                            cx,
                            |a, _, cx| {
                                a.room.timeline_page = a.room.timeline_page.saturating_sub(1);
                                cx.notify();
                            },
                        ))
                        .child(label(
                            format!("{} / {}", prev + 1, pages),
                            ROOM_TINY_SIZE,
                            theme_muted(),
                        ))
                        .child(page_button(
                            "timeline-next",
                            "下一页",
                            prev + 1 < pages,
                            cx,
                            move |a, _, cx| {
                                a.room.timeline_page = (a.room.timeline_page + 1).min(pages - 1);
                                cx.notify();
                            },
                        )),
                ),
        );
        if total == 0 {
            page = page.child(label("当前范围没有活动", ROOM_BODY_SIZE, theme_muted()));
        }
        page
    }

    pub(super) fn room_packages(&self, width: f32, cx: &Context<Self>) -> Div {
        let Some(snapshot) = self.collaboration_snapshot.as_ref() else {
            return table_page().child(page_title("内部能力包", 0));
        };
        let task_selected = self.room_task_id.is_some();
        let page_size = if width < 720. { 8 } else { 12 };
        let (page_index, start, end, pages) =
            page_window(snapshot.plugins.len(), self.room.package_page, page_size);
        let mut page = table_page()
            .child(page_title("内部能力包", snapshot.plugins.len()))
            .child(section_title(
                "能力与策略",
                "控制项目默认权限，并可对当前任务进一步收窄",
            ));
        if snapshot.plugins.is_empty() {
            page = page.child(label(
                "当前项目尚未登记能力包",
                ROOM_BODY_SIZE,
                theme_muted(),
            ));
        }
        for (index, plugin) in snapshot
            .plugins
            .iter()
            .enumerate()
            .skip(start)
            .take(end - start)
        {
            let id = field(plugin, "id");
            let manifest = &plugin["manifest"];
            let name = if field(manifest, "name").is_empty() {
                id
            } else {
                field(manifest, "name")
            };
            let version = field(manifest, "version");
            let enabled = plugin["enabled"].as_bool().unwrap_or(false);
            let expanded = self.room.expanded_rows.contains(id);
            let mut card = col()
                .w_full()
                .gap(px(8.))
                .p(px(13.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(rgb(theme_panel()), 0.),
                    gpui::linear_color_stop(rgb(blend(theme_panel(), theme_raised(), 0.5)), 1.),
                ));
            let expand_id = id.to_owned();
            card = card.child(
                row()
                    .w_full()
                    .gap(px(8.))
                    .child(content_cell(
                        name.to_owned(),
                        format!(
                            "{id}  ·  v{}",
                            if version.is_empty() {
                                "未知"
                            } else {
                                version
                            }
                        ),
                        theme_muted(),
                    ))
                    .child(room_status_pill(
                        if enabled { "已启用" } else { "已停用" },
                        if enabled {
                            theme_success()
                        } else {
                            theme_muted()
                        },
                    ))
                    .child(
                        small_action(
                            format!("plugin-expand-{id}"),
                            "展开能力配置",
                            cx,
                            move |a, _, cx| {
                                if !a.room.expanded_rows.remove(&expand_id) {
                                    a.room.expanded_rows.insert(expand_id.clone());
                                }
                                cx.notify();
                            },
                        )
                        .child(label(
                            if expanded { "收起⌃" } else { "配置⌄" },
                            ROOM_META_SIZE,
                            theme_accent(),
                        )),
                    ),
            );
            let toggle = index;
            card = card.child(
                small_action(
                    format!("plugin-enabled-{id}"),
                    if enabled {
                        "停用能力包"
                    } else {
                        "启用能力包"
                    },
                    cx,
                    move |a, _, cx| a.act(Action::RoomPluginEnabled(toggle, !enabled), cx),
                )
                .child(label(
                    if enabled {
                        "停用项目能力"
                    } else {
                        "启用项目能力"
                    },
                    ROOM_META_SIZE,
                    if enabled {
                        theme_palette().swatches[3]
                    } else {
                        theme_success()
                    },
                )),
            );
            if expanded {
                let capabilities = manifest["capabilities"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let selected = plugin["taskCapabilities"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                card = card.child(section_title(
                    "能力清单",
                    format!("{} 项", capabilities.len()).as_str(),
                ));
                let mut capability_row = row().w_full().flex_wrap().gap(px(6.));
                for (cap_index, value) in capabilities.iter().enumerate() {
                    let value = value.as_str().unwrap_or_default().to_owned();
                    let active = selected.iter().any(|item| item.as_str() == Some(&value));
                    let plug = index;
                    let capability = cap_index;
                    let title = capability_title(&value);
                    capability_row = capability_row.child(
                        small_action(
                            format!("plugin-capability-{id}-{capability}"),
                            title.clone(),
                            cx,
                            move |a, _, cx| {
                                a.act(Action::RoomPluginCapability(plug, capability, !active), cx)
                            },
                        )
                        .when(active, |d| {
                            d.bg(theme_tint(theme_accent(), 24))
                                .border_color(theme_tint(theme_accent(), 92))
                        })
                        .child(label(
                            format!("{}  {title}", if active { "✓" } else { "＋" }),
                            ROOM_META_SIZE,
                            if active {
                                theme_accent()
                            } else {
                                theme_muted()
                            },
                        )),
                    );
                }
                card = card.child(capability_row);
                let dependencies = manifest["dependencies"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if !dependencies.is_empty() {
                    card = card.child(label(
                        format!(
                            "依赖  {}",
                            dependencies
                                .iter()
                                .map(|v| field(v, "id"))
                                .collect::<Vec<_>>()
                                .join("、")
                        ),
                        ROOM_META_SIZE,
                        theme_muted(),
                    ));
                }
                if task_selected {
                    let task_enabled = plugin["taskEnabled"].as_bool().unwrap_or(false);
                    let toggle = index;
                    card = card.child(
                        small_action(
                            format!("plugin-task-enabled-{id}"),
                            "切换当前任务范围",
                            cx,
                            move |a, _, cx| {
                                a.act(Action::RoomPluginTaskEnabled(toggle, !task_enabled), cx)
                            },
                        )
                        .child(label(
                            if task_enabled {
                                "✓ 当前任务已启用"
                            } else {
                                "将能力提供给当前任务"
                            },
                            ROOM_META_SIZE,
                            if task_enabled {
                                theme_success()
                            } else {
                                theme_muted()
                            },
                        )),
                    );
                }
                let versions = plugin["versions"].as_array().cloned().unwrap_or_default();
                let available = versions
                    .iter()
                    .filter(|v| field(v, "version") != version)
                    .count();
                if available > 0 {
                    let rollback = index;
                    card = card.child(
                        small_action(
                            format!("plugin-rollback-{id}"),
                            "回滚能力包版本",
                            cx,
                            move |a, _, cx| a.act(Action::RoomPluginRollback(rollback), cx),
                        )
                        .child(label(
                            format!("回滚到上一版本 · {available} 个历史版本"),
                            ROOM_META_SIZE,
                            theme_palette().swatches[3],
                        )),
                    );
                }
            }
            page = page.child(card);
        }
        page.child(table_pager(
            "room-packages-pager",
            page_index,
            pages,
            cx,
            |app, page| app.room.package_page = page,
            |app, page| app.room.package_page = page,
        ))
    }
}

fn relation_title(value: &str) -> &'static str {
    match value {
        "depends_on" => "依赖于",
        "provides_information" => "提供信息",
        "requests_review" => "请求评审",
        "challenges" => "提出质疑",
        "blocks" => "阻塞",
        "handoff" => "交接",
        "supersedes" => "取代",
        "reopens" => "重新打开",
        "merges" => "合并",
        _ => "关联",
    }
}
fn relation_detail(value: &str) -> &'static str {
    match value {
        "depends_on" => "目标任务完成后继续",
        "provides_information" => "为目标提供上下文",
        "requests_review" => "等待评审结果",
        "challenges" => "需回应此项质疑",
        "blocks" => "前置条件尚未解除",
        "handoff" => "工作已交接",
        "supersedes" => "以新任务替换",
        "reopens" => "恢复此前任务",
        "merges" => "整合相关工作",
        _ => "任务间关系",
    }
}
fn artifact_type(value: &str) -> &'static str {
    match value {
        "requirement" => "需求",
        "architecture" => "架构",
        "code_change" => "代码改动",
        "test_report" => "测试报告",
        "security_report" => "安全报告",
        "research" => "研究",
        "release" => "发布",
        "retrospective" => "复盘",
        _ => "通用产物",
    }
}
fn scope_title(value: &str) -> &'static str {
    match value {
        "project" => "整个项目",
        "task" => "当前任务",
        "agent" => "指定成员",
        _ => "项目范围",
    }
}
fn capability_title(value: &str) -> String {
    match value {
        "task.create_child" => "创建子任务",
        "agent.invite" => "邀请协作成员",
        "message.send" => "发送协作消息",
        "message.claim" => "领取消息",
        "message.release" => "释放消息",
        "message.respond" => "回复消息",
        "message.acknowledge" => "确认消息",
        "artifact.submit" => "提交共享产物",
        "artifact.review" => "评审产物",
        "artifact.read" => "读取产物",
        "memory.propose" => "提议项目记忆",
        "collaboration.read" => "读取协作信息",
        "worktree.bind" => "绑定工作树",
        "worktree.create" => "创建工作树",
        "worktree.cleanup" => "清理工作树",
        "action.request" => "请求授权",
        _ => return value.replace(['.', '_'], " "),
    }
    .to_owned()
}

trait EmptyFallback {
    fn if_empty<'a>(&'a self, fallback: &'a str) -> &'a str;
}
impl EmptyFallback for str {
    fn if_empty<'a>(&'a self, fallback: &'a str) -> &'a str {
        if self.is_empty() { fallback } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::page_window;

    #[test]
    fn list_pages_clamp_to_real_rows_and_keep_empty_lists_valid() {
        assert_eq!(page_window(0, 8, 12), (0, 0, 0, 1));
        assert_eq!(page_window(25, 1, 12), (1, 12, 24, 3));
        assert_eq!(page_window(25, 99, 12), (2, 24, 25, 3));
        assert_eq!(page_window(5, 0, 0), (0, 0, 1, 5));
    }
}
