use super::super::{
    schedule::{self, Agent, Command, Frequency, Run, Status, Task, Trigger},
    scheduling::Menu,
};
use super::*;
use jiff::tz::TimeZone;
use std::path::Path;

fn project(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn tint(color: u32, alpha: u8) -> gpui::Rgba {
    rgba((color << 8) | u32::from(alpha))
}
fn status_color(s: Status) -> u32 {
    match s {
        Status::Running | Status::Succeeded => theme_accent(),
        Status::Failed => AMBER,
        _ => theme_muted(),
    }
}
fn result(r: &Run) -> String {
    let summary = r
        .summary
        .chars()
        .take(72)
        .collect::<String>()
        .replace(['\n', '\t'], " ");
    if summary.trim().is_empty() {
        r.status.title().into()
    } else {
        format!("{} · {}", r.status.title(), summary.trim())
    }
}
fn duration(r: &Run) -> String {
    r.finished_at
        .map(|t| format!("{:.1}s", (t - r.started_at).max(0.)))
        .unwrap_or_else(|| {
            if r.status == Status::Running {
                "进行中"
            } else {
                "—"
            }
            .into()
        })
}
fn switch(on: bool) -> Div {
    let track = if on { theme_success() } else { theme_edge() };
    let thumb = if theme_palette().light {
        theme_raised()
    } else {
        0xffffff
    };
    row()
        .w(px(30.))
        .h(px(17.))
        .rounded_full()
        .bg(rgb(track))
        .border_1()
        .border_color(if on {
            theme_tint(track, 235)
        } else {
            theme_tint(theme_muted(), 110)
        })
        .px(px(2.))
        .when(on, |d| d.justify_end())
        .child(div().size(px(13.)).rounded_full().bg(rgb(thumb)))
}
fn cell(width: f32) -> Div {
    row().w(px(width)).flex_none().overflow_hidden().pr(px(6.))
}
fn choice(
    id: &'static str,
    menu: Menu,
    value: impl Into<gpui::SharedString>,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    action(id, id, cx, move |a, w, _| {
        let p = w.mouse_position();
        a.schedule.menu = Some((menu, p.x.into(), p.y.into()));
    })
    .flex_1()
    .h(px(28.))
    .px(px(6.))
    .gap(px(5.))
    .justify_between()
    .child(label(value, 11.5, theme_text()))
    .child(label("⌄", 11., theme_muted()).flex_none())
}
fn field(title: &'static str, content: impl IntoElement) -> Div {
    col()
        .flex_1()
        .flex_shrink_0()
        .gap(px(7.))
        .child(label(title, 11., theme_muted()).font_weight(Weight::MEDIUM))
        .child(
            row()
                .w_full()
                .min_h(px(31.))
                .px(px(8.))
                .bg(tint(theme_panel(), 160))
                .rounded(px(7.))
                .text_size(px(12.))
                .child(content),
        )
}
fn heading(text: &'static str) -> Div {
    label(text, 11., theme_muted())
        .font_weight(Weight::MEDIUM)
        .flex_none()
}
fn separator() -> Div {
    div()
        .h(px(1.))
        .w_full()
        .bg(tint(theme_edge(), 185))
        .flex_none()
}
fn metadata(title: &'static str, value: impl Into<gpui::SharedString>) -> Div {
    col()
        .flex_1()
        .gap(px(4.))
        .child(label(title, 10., theme_muted()))
        .child(label(value, 12., theme_text()))
}
fn effort(raw: Option<&str>) -> &'static str {
    match raw {
        Some("low") => "低",
        Some("medium") => "中",
        Some("high") => "高",
        Some("xhigh") => "极高",
        _ => "跟随项目设置",
    }
}
fn open_detail(a: &mut NullwaveApp, id: Uuid, tab: ScheduleTab) {
    a.schedule_tab = tab;
    a.schedule.detail = Some(id);
    a.schedule.selected = Some(id);
    a.schedule.menu = None;
}
fn dismiss(a: &mut NullwaveApp) {
    a.schedule.dismiss();
    a.focus(Field::None);
}
fn modal(width: f32, height: f32, w: f32, h: f32, cx: &Context<NullwaveApp>, sheet: Div) -> Div {
    let width = width.min(w - 32.);
    let height = height.min(h - 32.);
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(rgba(0x00000060))
        .child(div().absolute().inset_0().on_mouse_down(
            MouseButton::Left,
            cx.listener(|a, _, _, cx| {
                dismiss(a);
                cx.stop_propagation();
                cx.notify()
            }),
        ))
        .child(
            sheet
                .absolute()
                .occlude()
                .left(px((w - width) / 2.))
                .top(px((h - height) / 2.))
                .w(px(width))
                .h(px(height))
                .rounded(px(14.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .overflow_hidden()
                .bg(rgb(theme_base()))
                .shadow_lg(),
        )
}
fn run_button(id: Uuid, run: Option<Uuid>, cx: &Context<NullwaveApp>) -> Stateful<Div> {
    let (title, ink) = if run.is_some() {
        ("■  停止", AMBER)
    } else {
        ("▶  立即运行", theme_accent())
    };
    action(
        (gpui::ElementId::from("run-task"), id.to_string()),
        title,
        cx,
        move |a, _, _| {
            a.schedule_command(match run {
                Some(r) => Command::Stop(r),
                None => Command::Start(Some(id)),
            })
        },
    )
    .h(px(27.))
    .rounded(px(6.))
    .bg(tint(ink, 26))
    .border_1()
    .border_color(tint(ink, 64))
    .px(px(8.))
    .child(label(title, 10.5, ink).font_weight(Weight::MEDIUM))
}
impl NullwaveApp {
    pub(super) fn schedule_page(
        &mut self,
        mut shade: Div,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let l = Layout::new(self, w, h);
        let width = l.width;
        let narrow = width < 1180.;
        let tasks = self.schedule_tab == ScheduleTab::Tasks;
        let paths = self.schedule_paths();
        let can_create = !paths.is_empty();
        let title=col().gap(px(5.)).child(label("定时任务",19.,theme_text()).font_weight(Weight::SEMIBOLD)).child(label("在本地项目上下文按 Cron 调度后台 Agent 检查与构建审计，支持任务 / 执行记录双视图与项目范围筛选。",11.5,theme_muted()));
        let mut tabs = row()
            .flex_none()
            .gap(px(3.))
            .p(px(3.))
            .rounded(px(8.))
            .border_1()
            .border_color(tint(theme_edge(), 200))
            .bg(tint(theme_panel(), 185));
        for (tab, name) in [
            (ScheduleTab::Tasks, "任务"),
            (ScheduleTab::Runs, "执行记录"),
        ] {
            let selected = self.schedule_tab == tab;
            tabs = tabs.child(
                action(name, name, cx, move |a, _, _| {
                    a.schedule_tab = tab;
                    a.schedule.selected = None;
                })
                .h(px(25.))
                .px(px(10.))
                .rounded(px(6.))
                .when(selected, |d| {
                    d.bg(tint(theme_accent(), 31))
                        .border_1()
                        .border_color(tint(theme_accent(), 73))
                })
                .child(
                    label(
                        name,
                        11.,
                        if selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    )
                    .font_weight(Weight::MEDIUM),
                ),
            );
        }
        let scope = self
            .schedule
            .scope
            .as_deref()
            .map(project)
            .unwrap_or_else(|| "全部项目".into());
        let controls = row()
            .gap(px(8.))
            .flex_none()
            .child(tabs)
            .child(
                row()
                    .w(px(if narrow { 170. } else { 156. }))
                    .flex_none()
                    .h(px(31.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(tint(theme_edge(), 218))
                    .bg(tint(theme_panel(), 148))
                    .pl(px(8.))
                    .child(self.art.element(
                        Art::Symbol("folder", 10, theme_muted()),
                        14.,
                        14.,
                        window,
                    ))
                    .child(choice("筛选项目", Menu::Scope, scope, cx)),
            )
            .when(narrow, |d| d.child(div().flex_1()))
            .child(
                action("scheduled-task-create", "新建任务", cx, |a, _, _| {
                    a.edit_schedule(None)
                })
                .flex_none()
                .h(px(31.))
                .px(px(12.))
                .bg(tint(theme_accent(), 43))
                .rounded(px(7.))
                .border_1()
                .border_color(tint(theme_accent(), 102))
                .when(!can_create, |d| d.opacity(0.45))
                .child(label("＋  新建任务", 11.5, theme_text()).font_weight(Weight::SEMIBOLD)),
            )
            .child(
                action("schedule-run-all", "立即检查全部", cx, |a, _, _| {
                    a.schedule_command(Command::Start(None))
                })
                .flex_none()
                .gap(px(5.))
                .h(px(31.))
                .px(px(10.))
                .bg(tint(theme_panel(), 150))
                .rounded(px(7.))
                .border_1()
                .border_color(tint(theme_edge(), 218))
                .child(self.art.element(
                    Art::Symbol("arrow.clockwise", 11, theme_muted()),
                    14.,
                    15.,
                    window,
                ))
                .child(label("立即检查全部", 11., theme_muted())),
            )
            .child(
                button("关闭定时任务", Action::Panel(Panel::Scheduled), cx)
                    .w(px(29.))
                    .h(px(28.))
                    .child(label("×", 19., theme_muted())),
            );
        let header = col().flex_none().px(px(24.)).py(px(17.)).gap(px(13.));
        let header = if narrow {
            header.child(title).child(
                div()
                    .id("task-controls")
                    .overflow_x_scroll()
                    .child(controls.min_w(px(565.))),
            )
        } else {
            header.child(row().gap(px(20.)).child(title.flex_1()).child(controls))
        };
        let mut page = col()
            .absolute()
            .occlude()
            .left(px(w - width - 6.))
            .top(px(44.))
            .w(px(width))
            .h(px(h - 78.))
            .bg(rgb(theme_base()))
            .rounded(px(13.))
            .border_1()
            .border_color(rgb(theme_edge()))
            .overflow_hidden()
            .child(header);
        if !self.schedule.problem.is_empty() && self.schedule.form.is_none() {
            page = page.child(
                label(self.schedule.problem.clone(), 11., AMBER)
                    .px(px(22.))
                    .pb(px(9.))
                    .flex_none(),
            )
        }
        let content_width = (width - 50.).max(800.);
        let inner = content_width - 38.;
        let (names, fractions): (&[&str], &[f32]) = if tasks {
            (
                &[
                    "任务名称",
                    "Cron 频率",
                    "项目 / Agent",
                    "上次结果",
                    "启用",
                    "操作",
                ],
                &[0.21, 0.15, 0.20, 0.24, 0.08, 0.12],
            )
        } else {
            (
                &["任务名称", "项目", "执行时间", "耗时", "结果"],
                &[0.28, 0.22, 0.19, 0.12, 0.19],
            )
        };
        let sizes = fractions.iter().map(|n| inner * n).collect::<Vec<_>>();
        let mut headings = row()
            .h(px(35.))
            .px(px(8.))
            .flex_none()
            .border_b_1()
            .border_color(tint(theme_edge(), 195));
        for (i, name) in names.iter().enumerate() {
            headings = headings.child(
                cell(sizes[i])
                    .when(i == names.len() - 1, |d| d.justify_end().pr_0())
                    .when(tasks && i == 4, |d| d.justify_center().pr_0())
                    .child(label(*name, 10.5, theme_muted()).font_weight(Weight::MEDIUM)),
            )
        }
        let mut rows = col()
            .id(if tasks { "task-rows" } else { "run-rows" })
            .flex_1()
            .overflow_y_scroll();
        let visible = |p: &Path| self.schedule.scope.as_ref().is_none_or(|s| s == p);
        let mut count = 0;
        if tasks {
            for t in self
                .schedule
                .data
                .tasks
                .iter()
                .filter(|t| visible(&t.project_path))
            {
                rows = rows.child(self.schedule_task_row(t, &sizes, cx));
                count += 1;
            }
        } else {
            let zone = TimeZone::system();
            for r in self
                .schedule
                .data
                .runs
                .iter()
                .filter(|r| visible(&r.project_path))
            {
                rows = rows.child(self.schedule_run_row(r, &sizes, &zone, cx));
                count += 1;
            }
        }
        if count == 0 {
            rows = rows.child(
                col()
                    .items_center()
                    .justify_center()
                    .min_h(px(258.))
                    .gap(px(11.))
                    .child(self.art.element(
                        Art::Symbol(
                            if tasks {
                                "calendar.badge.plus"
                            } else {
                                "clock.arrow.circlepath"
                            },
                            24,
                            theme_accent(),
                        ),
                        40.,
                        34.,
                        window,
                    ))
                    .child(
                        label(
                            if tasks {
                                "还没有定时任务"
                            } else {
                                "暂无执行记录"
                            },
                            13.,
                            theme_text(),
                        )
                        .font_weight(Weight::MEDIUM),
                    )
                    .when(tasks, |d| {
                        d.child(
                            action("schedule-first", "创建第一个任务", cx, |a, _, _| {
                                a.edit_schedule(None)
                            })
                            .h(px(29.))
                            .rounded(px(6.))
                            .bg(tint(theme_accent(), 46))
                            .border_1()
                            .border_color(tint(theme_accent(), 89))
                            .px(px(12.))
                            .when(!can_create, |d| d.opacity(0.45))
                            .child(
                                label("＋  创建第一个任务", 11., theme_text())
                                    .font_weight(Weight::SEMIBOLD),
                            ),
                        )
                    }),
            );
        }
        let table = col()
            .flex_none()
            .h_full()
            .w(px(content_width))
            .p(px(10.))
            .rounded(px(10.))
            .bg(tint(theme_panel(), 92))
            .border_1()
            .border_color(tint(theme_edge(), 190))
            .child(headings)
            .child(rows);
        page = page.child(separator()).child(
            div()
                .id("task-horizontal")
                .flex_1()
                .min_h_0()
                .overflow_x_scroll()
                .px(px(24.))
                .py(px(18.))
                .child(table),
        );
        shade = shade.child(page);
        if let Some(form) = &self.schedule.form {
            shade = shade.child(modal(520., 560., w, h, cx, self.schedule_editor(form, cx)))
        } else if let Some(id) = self.schedule.detail {
            if let Some(task) = self.schedule.data.task(id) {
                shade = shade.child(modal(560., 640., w, h, cx, self.task_detail(task, cx)))
            } else if let Some(run) = self.schedule.data.run(id) {
                shade = shade.child(modal(560., 640., w, h, cx, self.run_detail(run, cx)))
            }
        }
        if let Some(id) = self.schedule.deleting
            && let Some(t) = self.schedule.data.task(id)
        {
            shade = shade.child(modal(
                360.,
                158.,
                w,
                h,
                cx,
                col()
                    .p(px(21.))
                    .gap(px(14.))
                    .child(
                        label(format!("删除“{}”？", t.name), 15., theme_text())
                            .font_weight(Weight::SEMIBOLD),
                    )
                    .child(label(
                        "删除后将停止后续计划，已有执行记录会保留。",
                        12.,
                        theme_muted(),
                    ))
                    .child(div().flex_1())
                    .child(
                        row()
                            .justify_end()
                            .gap(px(10.))
                            .child(chip("取消", cx, |a, _, _| a.schedule.deleting = None))
                            .child(
                                chip("删除任务", cx, move |a, _, _| {
                                    a.schedule.close();
                                    a.schedule_command(Command::Delete(id))
                                })
                                .bg(rgb(0xb93840)),
                            ),
                    ),
            ));
        }
        if let Some((menu, x, y)) = self.schedule.menu {
            shade = shade.child(self.schedule_menu(menu, x, y, w, h, cx))
        }
        shade
    }
    fn schedule_task_row(&self, t: &Task, w: &[f32], cx: &Context<Self>) -> Div {
        let id = t.id;
        let running = self.schedule.data.running(id);
        let latest = running.or_else(|| self.schedule.data.runs.iter().find(|r| r.task_id == id));
        let summary = if running.is_some() {
            "执行中".into()
        } else {
            latest.map(result).unwrap_or_else(|| "尚未运行".into())
        };
        row()
            .flex_none()
            .h(px(48.))
            .px(px(8.))
            .border_b_1()
            .border_color(tint(theme_edge(), 108))
            .when(self.schedule.selected == Some(id), |d| {
                d.bg(tint(theme_accent(), 12))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |a, e: &gpui::MouseDownEvent, _, cx| {
                    a.schedule.menu =
                        Some((Menu::Task(id), e.position.x.into(), e.position.y.into()));
                    cx.notify()
                }),
            )
            .child(
                cell(w[0]).child(
                    action(
                        (gpui::ElementId::from("schedule-task"), id.to_string()),
                        format!("查看任务详情 {}", t.name),
                        cx,
                        move |a, _, _| open_detail(a, id, ScheduleTab::Tasks),
                    )
                    .w_full()
                    .h(px(47.))
                    .pl(px(4.))
                    .justify_start()
                    .child(label(t.name.clone(), 12., theme_text()).font_weight(Weight::MEDIUM)),
                ),
            )
            .child(
                cell(w[1]).child(
                    label(t.schedule.description(true), 10.5, theme_accent()).font_family(MONO),
                ),
            )
            .child(cell(w[2]).child(label(
                format!("{} · {}", project(&t.project_path), t.agent.title()),
                11.,
                theme_muted(),
            )))
            .child(
                cell(w[3]).child(
                    label(
                        summary,
                        10.5,
                        latest.map_or(theme_muted(), |r| status_color(r.status)),
                    )
                    .font_family(MONO),
                ),
            )
            .child(
                cell(w[4]).pr_0().justify_center().child(
                    action(
                        (gpui::ElementId::from("task-enable"), id.to_string()),
                        format!("{}{}", if t.enabled() { "暂停" } else { "恢复" }, t.name),
                        cx,
                        move |a, _, _| a.schedule_command(Command::Toggle(id)),
                    )
                    .when(t.completed_at.is_some(), |d| d.opacity(0.4))
                    .child(switch(t.enabled())),
                ),
            )
            .child(
                cell(w[5])
                    .pr_0()
                    .justify_end()
                    .child(run_button(id, running.map(|r| r.id), cx)),
            )
    }
    fn schedule_run_row(&self, r: &Run, w: &[f32], zone: &TimeZone, cx: &Context<Self>) -> Div {
        let id = r.id;
        let ink = status_color(r.status);
        row()
            .flex_none()
            .h(px(47.))
            .px(px(8.))
            .border_b_1()
            .border_color(tint(theme_edge(), 108))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |a, e: &gpui::MouseDownEvent, _, cx| {
                    a.schedule.menu =
                        Some((Menu::Run(id), e.position.x.into(), e.position.y.into()));
                    cx.notify()
                }),
            )
            .child(
                cell(w[0]).child(
                    action(
                        (gpui::ElementId::from("schedule-run"), id.to_string()),
                        format!("查看执行详情 {}", r.task_name),
                        cx,
                        move |a, _, _| open_detail(a, id, ScheduleTab::Runs),
                    )
                    .justify_start()
                    .gap(px(7.))
                    .w_full()
                    .h(px(46.))
                    .child(label(
                        match r.status {
                            Status::Running => "↻",
                            Status::Succeeded => "✓",
                            Status::Failed => "⚠",
                            Status::Skipped => "↪",
                            Status::Cancelled => "■",
                        },
                        11.,
                        ink,
                    ))
                    .child(label(r.task_name.clone(), 11.5, theme_text())),
                ),
            )
            .child(cell(w[1]).child(label(project(&r.project_path), 10.5, theme_muted())))
            .child(
                cell(w[2]).child(
                    label(schedule::date_text(r.started_at, zone), 10., theme_muted())
                        .font_family(MONO),
                ),
            )
            .child(cell(w[3]).child(label(duration(r), 10., theme_muted()).font_family(MONO)))
            .child(
                cell(w[4])
                    .pr_0()
                    .justify_end()
                    .child(label(result(r), 10.5, ink)),
            )
    }

    fn schedule_editor(&self, f: &scheduling::EditorForm, cx: &Context<Self>) -> Div {
        let task = &f.task;
        let s = &task.schedule;
        let header = row()
            .flex_none()
            .h(px(58.))
            .px(px(20.))
            .justify_between()
            .child(
                label(
                    if f.creating {
                        "新建定时任务"
                    } else {
                        "编辑定时任务"
                    },
                    17.,
                    theme_text(),
                )
                .font_weight(Weight::SEMIBOLD),
            )
            .child(
                action(
                    "task-editor-close",
                    "关闭任务编辑器",
                    cx,
                    |a, _, _| dismiss(a),
                )
                .size(px(28.))
                .child(label("×", 19., theme_muted())),
            );
        let mut fields = col()
            .gap(px(13.))
            .p(px(16.))
            .text_size(px(12.))
            .child(field(
                "任务名称",
                row().w_full().h(px(31.)).child(self.input(
                    Field::ScheduleName,
                    "例如：每日依赖安全检查",
                    cx,
                )),
            ))
            .child(
                row()
                    .gap(px(12.))
                    .flex_none()
                    .child(field(
                        "执行计划",
                        row()
                            .gap(px(4.))
                            .w_full()
                            .child(
                                choice("重复频率", Menu::Frequency, s.frequency.title(), cx)
                                    .w(px(88.))
                                    .flex_none(),
                            )
                            .child(
                                choice("小时", Menu::Hour, format!("{:02}", s.hour), cx)
                                    .font_family(MONO),
                            )
                            .child(label(":", 12., theme_text()))
                            .child(
                                choice("分钟", Menu::Minute, format!("{:02}", s.minute), cx)
                                    .font_family(MONO),
                            ),
                    ))
                    .child(field(
                        "项目",
                        choice("项目", Menu::Project, project(&task.project_path), cx),
                    )),
            );
        if s.frequency == Frequency::Weekly {
            let mut days = row().w_full().gap(px(5.));
            for (day, name) in schedule::DAYS {
                let selected = s.weekdays.contains(&day);
                days = days.child(
                    action(
                        ("task-day", day as usize),
                        format!("星期{name}"),
                        cx,
                        move |a, _, _| {
                            if let Some(form) = &mut a.schedule.form {
                                let days = &mut form.task.schedule.weekdays;
                                if !days.remove(&day) {
                                    days.insert(day);
                                }
                            }
                        },
                    )
                    .flex_1()
                    .h(px(29.))
                    .bg(rgb(if selected {
                        theme_accent()
                    } else {
                        theme_base()
                    }))
                    .child(label(
                        name,
                        12.,
                        if selected { theme_base() } else { theme_text() },
                    )),
                );
            }
            fields = fields.child(field("执行日", days));
        } else if s.frequency == Frequency::Once {
            let mut date = row()
                .gap(px(10.))
                .child(label(f.date.to_string(), 12., theme_text()).font_family(MONO));
            for (name, delta) in [("前一天", -1), ("后一天", 1), ("前一月", -2), ("后一月", 2)]
            {
                date = date.child(
                    chip(name, cx, move |a, _, _| {
                        if let Some(f) = &mut a.schedule.form {
                            let next = match delta {
                                -1 => f.date.yesterday(),
                                1 => f.date.tomorrow(),
                                -2 => f.date.checked_sub(jiff::Span::new().months(1)),
                                _ => f.date.checked_add(jiff::Span::new().months(1)),
                            };
                            if let Ok(d) = next {
                                f.date = d;
                            }
                        }
                    })
                    .text_color(rgb(theme_accent())),
                );
            }
            fields = fields.child(field("执行日期", date));
        }
        let draft = f.draft();
        let preview = draft.schedule.next(schedule::now()).and_then(|t| {
            draft
                .schedule
                .zone()
                .ok()
                .map(|z| schedule::date_text(t, &z))
        });
        fields = fields
            .child(field(
                "Agent",
                choice("选择 Agent", Menu::Agent, task.agent.title(), cx),
            ))
            .child(field(
                "执行指令",
                row().w_full().h(px(104.)).p(px(7.)).child(self.input(
                    Field::SchedulePrompt,
                    "输入执行指令…",
                    cx,
                )),
            ))
            .child(
                row()
                    .gap(px(7.))
                    .px(px(10.))
                    .h(px(30.))
                    .flex_none()
                    .border_1()
                    .border_color(tint(theme_edge(), 190))
                    .rounded(px(6.))
                    .bg(tint(theme_panel(), 128))
                    .child(label("◷", 14., theme_accent()))
                    .when_some(preview.clone(), |d, next| {
                        d.child(label("下次运行", 10.5, theme_muted()))
                            .child(label(next, 10.5, theme_text()))
                            .child(div().flex_1())
                            .child(label(
                                draft.schedule.description(false),
                                10.5,
                                theme_muted(),
                            ))
                    })
                    .when(preview.is_none(), |d| {
                        d.child(label(
                            if s.frequency == Frequency::Weekly {
                                "请至少选择一个有效的星期。"
                            } else {
                                "请选择未来的执行时间"
                            },
                            11.,
                            AMBER,
                        ))
                    }),
            )
            .child(
                action("task-advanced", "更多设置", cx, |a, _, _| {
                    if let Some(f) = &mut a.schedule.form {
                        f.advanced = !f.advanced
                    }
                })
                .justify_start()
                .h(px(20.))
                .flex_none()
                .child(
                    label(
                        if f.advanced {
                            "⌄  更多设置"
                        } else {
                            "›  更多设置"
                        },
                        12.,
                        theme_text(),
                    )
                    .font_weight(Weight::MEDIUM),
                ),
            );
        if f.advanced {
            fields = fields
                .child(field(
                    "时区",
                    choice("时区", Menu::Zone, s.time_zone_identifier.clone(), cx),
                ))
                .child(
                    row()
                        .gap(px(12.))
                        .flex_none()
                        .child(field(
                            "模型",
                            row().w_full().h(px(31.)).child(self.input(
                                Field::ScheduleModel,
                                "留空以跟随项目设置",
                                cx,
                            )),
                        ))
                        .when(task.agent == Agent::Codex, |d| {
                            d.child(field(
                                "推理强度",
                                choice(
                                    "推理强度",
                                    Menu::Effort,
                                    effort(task.effort.as_deref()),
                                    cx,
                                ),
                            ))
                        }),
                )
                .child(
                    action(
                        "task-new-thread",
                        "每次运行开启新会话",
                        cx,
                        |a, _, _| {
                            if let Some(f) = &mut a.schedule.form {
                                f.task.new_conversation = !f.task.new_conversation
                            }
                        },
                    )
                    .justify_start()
                    .gap(px(10.))
                    .h(px(25.))
                    .flex_none()
                    .child(label("每次运行开启新会话", 12., theme_text()))
                    .child(switch(task.new_conversation)),
                )
                .child(
                    row()
                        .gap(px(12.))
                        .flex_none()
                        .child(field(
                            "通知",
                            choice("通知", Menu::Notification, task.notification.title(), cx),
                        ))
                        .child(field(
                            "错过执行时间时",
                            choice(
                                "错过计划",
                                Menu::Missed,
                                task.missed_run_behavior.title(),
                                cx,
                            ),
                        )),
                );
        }
        let save = if f.creating {
            "创建任务"
        } else {
            "保存修改"
        };
        col()
            .child(header)
            .child(separator())
            .child(
                div()
                    .id("task-editor-scroll")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(fields),
            )
            .child(separator())
            .child(
                row()
                    .flex_none()
                    .px(px(20.))
                    .h(px(52.))
                    .gap(px(9.))
                    .child(label(self.schedule.problem.clone(), 11., AMBER).flex_1())
                    .child(
                        chip("取消", cx, |a, _, _| dismiss(a))
                            .bg(rgb(theme_raised()))
                            .px(px(12.)),
                    )
                    .child(
                        chip(save, cx, |a, _, _| a.save_schedule())
                            .bg(rgb(theme_accent()))
                            .text_color(rgb(theme_base()))
                            .px(px(12.))
                            .when(f.saving, |d| d.opacity(0.5)),
                    ),
            )
    }
    fn task_detail(&self, t: &Task, cx: &Context<Self>) -> Div {
        let id = t.id;
        let running = self.schedule.data.running(id);
        let enabled = t.enabled();
        let state = if running.is_some() {
            "运行中"
        } else if t.completed_at.is_some() {
            "已结束"
        } else if enabled {
            "已启用"
        } else {
            "已暂停"
        };
        let mut pane = col()
            .gap(px(13.))
            .px(px(30.))
            .py(px(25.))
            .child(
                row()
                    .gap(px(12.))
                    .child(
                        label(t.name.clone(), 20., theme_text())
                            .font_weight(Weight::SEMIBOLD)
                            .flex_1(),
                    )
                    .child(
                        action("schedule-more", "任务操作", cx, move |a, w, _| {
                            let p = w.mouse_position();
                            a.schedule.menu = Some((Menu::Task(id), p.x.into(), p.y.into()))
                        })
                        .w(px(26.))
                        .h(px(24.))
                        .child("•••"),
                    )
                    .child(chip("×", cx, |a, _, _| dismiss(a))),
            )
            .child(
                row()
                    .gap(px(6.))
                    .child(label(
                        format!("●  {state}"),
                        11.,
                        if enabled || running.is_some() {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    ))
                    .child(label(
                        format!("·  {}", project(&t.project_path)),
                        11.,
                        theme_muted(),
                    )),
            )
            .child(
                row()
                    .gap(px(8.))
                    .pb(px(10.))
                    .child(run_button(id, running.map(|r| r.id), cx))
                    .when(t.completed_at.is_none(), |d| {
                        d.child(
                            chip(
                                if enabled {
                                    "暂停计划"
                                } else {
                                    "恢复计划"
                                },
                                cx,
                                move |a, _, _| a.schedule_command(Command::Toggle(id)),
                            )
                            .bg(rgb(theme_panel())),
                        )
                    })
                    .when(running.is_none(), |d| {
                        d.child(
                            chip("编辑", cx, move |a, _, _| a.edit_schedule(Some(id)))
                                .bg(rgb(theme_panel())),
                        )
                    }),
            )
            .child(heading("下次执行"));
        if enabled
            && let Some(next) = t.schedule.next(schedule::now())
            && let Ok(zone) = t.schedule.zone()
        {
            let date = schedule::date_text(next, &zone);
            let (day, time) = date.rsplit_once(' ').unwrap_or((&date, ""));
            pane = pane
                .child(
                    row()
                        .gap(px(10.))
                        .child(label(day.to_owned(), 17., theme_text()))
                        .child(label(time.to_owned(), 25., theme_accent()).font_family(MONO)),
                )
                .child(label(
                    format!(
                        "{}  ·  {}",
                        t.schedule.description(false),
                        t.schedule.time_zone_identifier
                    ),
                    11.,
                    theme_muted(),
                ));
        } else {
            pane = pane.child(label(
                if t.is_paused {
                    "计划已暂停"
                } else if t.completed_at.is_some() {
                    "此任务已完成"
                } else {
                    "暂无后续运行时间"
                },
                13.,
                theme_muted(),
            ))
        }
        pane = pane
            .child(separator())
            .child(
                row()
                    .justify_between()
                    .child(heading("执行指令"))
                    .child(chip("复制指令", cx, move |a, _, cx| {
                        if let Some(t) = a.schedule.data.task(id) {
                            cx.write_to_clipboard(ClipboardItem::new_string(t.prompt.clone()))
                        }
                    })),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(21.))
                    .child(t.prompt.clone()),
            )
            .child(separator())
            .child(heading("运行设置"))
            .child(
                row()
                    .child(metadata("Agent", t.agent.title()))
                    .child(metadata(
                        "模型",
                        t.model.clone().unwrap_or_else(|| "跟随项目设置".into()),
                    )),
            )
            .child(
                row()
                    .when(t.agent == Agent::Codex, |d| {
                        d.child(metadata("推理强度", effort(t.effort.as_deref())))
                    })
                    .child(metadata(
                        "会话",
                        if t.new_conversation {
                            "每次新建"
                        } else {
                            "复用专属会话"
                        },
                    )),
            )
            .child(
                row()
                    .child(metadata("通知", t.notification.title()))
                    .child(metadata("错过计划", t.missed_run_behavior.title())),
            );
        let mut runs = self
            .schedule
            .data
            .runs
            .iter()
            .filter(|r| r.task_id == t.id)
            .take(5)
            .peekable();
        if runs.peek().is_some() {
            pane = pane.child(separator()).child(heading("最近执行"));
        }
        for r in runs {
            let rid = r.id;
            pane = pane.child(
                action(
                    (gpui::ElementId::from("recent-run"), rid.to_string()),
                    "查看执行详情",
                    cx,
                    move |a, _, _| open_detail(a, rid, ScheduleTab::Runs),
                )
                .h(px(25.))
                .justify_between()
                .child(label(
                    schedule::date_text(r.started_at, &TimeZone::system()),
                    11.,
                    theme_text(),
                ))
                .child(label(
                    format!("{}  ›", r.status.title()),
                    11.,
                    status_color(r.status),
                )),
            );
        }
        col().child(
            div()
                .id("task-detail")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(pane),
        )
    }
    fn run_detail(&self, r: &Run, cx: &Context<Self>) -> Div {
        let id = r.id;
        let zone = TimeZone::system();
        let active = r.status == Status::Running;
        let ink = status_color(r.status);
        let trigger = match r.trigger {
            Trigger::Manual => "手动运行",
            Trigger::Scheduled => "定时执行",
            Trigger::CatchUp => "补执行",
        };
        let mut pane =
            col()
                .px(px(30.))
                .py(px(25.))
                .gap(px(13.))
                .child(
                    row()
                        .justify_between()
                        .child(
                            label(r.task_name.clone(), 20., theme_text())
                                .font_weight(Weight::SEMIBOLD),
                        )
                        .child(chip("×", cx, |a, _, _| dismiss(a))),
                )
                .child(div().w(px(28.)).h(px(2.)).bg(rgb(ink)))
                .child(
                    row()
                        .gap(px(8.))
                        .child(label(r.status.title(), 11., ink))
                        .child(label(trigger, 11., theme_muted()))
                        .when(active, |d| {
                            d.child(
                                chip("停止运行", cx, move |a, _, _| {
                                    a.schedule_command(Command::Stop(id))
                                })
                                .text_color(rgb(AMBER)),
                            )
                        }),
                )
                .child(
                    row()
                        .justify_between()
                        .child(heading(if active {
                            "当前进度"
                        } else {
                            "执行结果"
                        }))
                        .child(chip("复制结果", cx, move |a, _, cx| {
                            if let Some(r) = a.schedule.data.run(id) {
                                cx.write_to_clipboard(ClipboardItem::new_string(r.summary.clone()))
                            }
                        })),
                )
                .child(div().text_size(px(13.)).line_height(px(21.)).child(
                    if r.summary.is_empty() {
                        "本次执行暂无摘要。".into()
                    } else {
                        r.summary.clone()
                    },
                ));
        if let Some(error) = &r.error {
            pane = pane.child(separator()).child(heading("失败原因")).child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(AMBER))
                    .child(error.clone()),
            )
        }
        pane = pane.child(separator()).child(heading("运行信息"));
        for (k, v) in [
            ("项目", project(&r.project_path)),
            ("Agent", r.agent.title().into()),
            ("触发方式", trigger.into()),
            ("开始", schedule::date_text(r.started_at, &zone)),
            (
                "结束",
                r.finished_at
                    .map(|t| schedule::date_text(t, &zone))
                    .unwrap_or_default(),
            ),
            ("耗时", duration(r)),
            ("显示时区", zone.iana_name().unwrap_or("UTC").into()),
        ] {
            if !v.is_empty() {
                pane = pane.child(metadata(k, v).flex_none())
            }
        }
        if r.conversation_id.is_some() {
            pane = pane.child(separator()).child(
                row().child(
                    chip("打开执行会话", cx, move |a, _, cx| {
                        a.open_execution(id, cx)
                    })
                    .h(px(29.))
                    .bg(tint(theme_accent(), 26))
                    .text_color(rgb(theme_accent())),
                ),
            )
        }
        col().child(
            div()
                .id("execution-detail")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(pane),
        )
    }
    fn schedule_menu(&self, menu: Menu, x: f32, y: f32, w: f32, h: f32, cx: &Context<Self>) -> Div {
        use Menu::*;
        let paths = self.schedule_paths().into_iter().collect::<Vec<_>>();
        let options: Vec<String> = match menu {
            Scope | Project => std::iter::once("全部项目".to_owned())
                .filter(|_| menu == Scope)
                .chain(paths.iter().map(|p| project(p)))
                .collect(),
            Hour | Minute => (0..if menu == Hour { 24 } else { 60 })
                .map(|n| format!("{n:02}"))
                .collect(),
            Zone => self.schedule.zones.clone(),
            _ => match menu {
                Frequency => vec!["每天", "工作日", "每周", "仅一次"],
                Agent => vec!["Codex", "Claude Code"],
                Effort => vec!["跟随项目设置", "低", "中", "高", "极高"],
                Notification => vec!["仅重要更新", "每次完成后", "不通知"],
                Missed => vec!["跳过，等待下次执行", "恢复后补执行一次"],
                Task(id) if self.schedule.data.running(id).is_some() => {
                    vec!["查看任务详情", "复制任务"]
                }
                Task(_) => vec!["查看任务详情", "编辑任务", "复制任务", "删除任务"],
                Run(id)
                    if self
                        .schedule
                        .data
                        .run(id)
                        .is_some_and(|r| r.conversation_id.is_some()) =>
                {
                    vec!["查看执行详情", "打开执行会话"]
                }
                Run(_) => vec!["查看执行详情"],
                _ => vec![],
            }
            .into_iter()
            .map(str::to_owned)
            .collect(),
        };
        let width = match menu {
            Hour | Minute => 80.,
            Zone => 275.,
            Scope | Project => 218.,
            _ => 178.,
        };
        let height = (options.len() as f32 * 27. + 10.).min(285.);
        let mut list = col()
            .id("schedule-picker")
            .overflow_y_scroll()
            .p(px(4.))
            .h(px(height))
            .w(px(width))
            .absolute()
            .occlude()
            .left(px(x.min(w - width - 8.)))
            .top(px((y + 6.).min(h - height - 8.)))
            .bg(rgb(theme_raised()))
            .rounded(px(9.))
            .shadow_lg()
            .border_1()
            .border_color(rgb(theme_edge()));
        for (i, name) in options.into_iter().enumerate() {
            let path = paths
                .get(i.saturating_sub(usize::from(menu == Scope)))
                .cloned();
            let danger = name == "删除任务";
            let text = name.clone();
            list = list.child(
                action(("schedule-option", i), name.clone(), cx, move |a, _, cx| {
                    a.schedule.menu = None;
                    match menu {
                        Scope => {
                            a.schedule.scope = if i == 0 { None } else { path.clone() };
                            a.schedule.selected = None;
                        }
                        Task(id) => match text.as_str() {
                            "编辑任务" => a.edit_schedule(Some(id)),
                            "复制任务" => {
                                a.schedule.close();
                                a.schedule_command(Command::Copy(id))
                            }
                            "删除任务" => a.schedule.deleting = Some(id),
                            _ => open_detail(a, id, ScheduleTab::Tasks),
                        },
                        Run(id) => {
                            if i == 0 {
                                open_detail(a, id, ScheduleTab::Runs)
                            } else {
                                a.open_execution(id, cx)
                            }
                        }
                        _ => {
                            if let Some(f) = &mut a.schedule.form {
                                let t = &mut f.task;
                                match menu {
                                    Project => {
                                        if let Some(p) = &path {
                                            t.project_path = p.clone()
                                        }
                                    }
                                    Frequency => {
                                        t.schedule.frequency = [
                                            schedule::Frequency::Daily,
                                            schedule::Frequency::Weekdays,
                                            schedule::Frequency::Weekly,
                                            schedule::Frequency::Once,
                                        ][i]
                                    }
                                    Hour => t.schedule.hour = i as i8,
                                    Minute => t.schedule.minute = i as i8,
                                    Zone => t.schedule.time_zone_identifier = text.clone(),
                                    Agent => {
                                        t.agent =
                                            [schedule::Agent::Codex, schedule::Agent::Claude][i]
                                    }
                                    Effort => {
                                        t.effort = [
                                            None,
                                            Some("low"),
                                            Some("medium"),
                                            Some("high"),
                                            Some("xhigh"),
                                        ][i]
                                            .map(str::to_owned)
                                    }
                                    Notification => {
                                        t.notification = [
                                            schedule::Notification::Important,
                                            schedule::Notification::Always,
                                            schedule::Notification::Never,
                                        ][i]
                                    }
                                    Missed => {
                                        t.missed_run_behavior =
                                            [schedule::Missed::Skip, schedule::Missed::CatchUp][i]
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                })
                .flex_none()
                .h(px(27.))
                .px(px(8.))
                .justify_start()
                .child(label(
                    name,
                    12.,
                    if danger { 0xf87171 } else { theme_text() },
                )),
            );
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(div().absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                cx.listener(|a, _, _, cx| {
                    a.schedule.menu = None;
                    cx.stop_propagation();
                    cx.notify()
                }),
            ))
            .child(list)
    }
}
