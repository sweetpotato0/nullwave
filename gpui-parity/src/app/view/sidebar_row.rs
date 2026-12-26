use super::*;
use crate::app::{
    activity::Activity,
    session_actions::{EntryId, Target},
    sidebar::Row,
};
use gpui::{linear_color_stop, linear_gradient};

// GPUI truncates at the available width, but explicit line breaks would
// still create multiple baselines inside this fixed-height sidebar row.
pub(super) fn single_line(text: &str) -> String {
    let mut line = String::new();
    for word in text[..text.floor_char_boundary(2048)].split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    line
}

fn date_width(side: f32, scale: f32, selected: bool) -> f32 {
    let arrow = if selected { 20. * scale } else { 0. };
    let available = side - 22. - 41. * scale - 17. - arrow;
    (available - 5. - 36. * scale).clamp(0., 52. * scale)
}

struct DragLabel(String);
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        label(self.0.clone(), 12., theme_text())
            .p(px(8.))
            .max_w(px(230.))
            .rounded(px(7.))
            .bg(rgb(theme_raised()))
            .shadow_md()
    }
}

pub(super) fn drop_target(
    d: Stateful<Div>,
    project: Uuid,
    row: Option<(EntryId, f32)>,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    let middle = row.as_ref().map(|r| r.1);
    d.drag_over::<Target>(move |s, _, w, _| {
        let before = middle.is_some_and(|y| f32::from(w.mouse_position().y) < y);
        if before {
            s.border_t_2()
        } else {
            s.border_b_2()
        }
        .border_color(rgb(theme_accent()))
    })
    .on_drop(cx.listener(move |app, dragged: &Target, w, cx| {
        let before = middle.is_some_and(|y| f32::from(w.mouse_position().y) < y);
        app.notice = sidebar::move_entry(
            &mut app.projects,
            dragged,
            project,
            row.as_ref().map(|r| &r.0),
            before,
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
        cx.stop_propagation();
        cx.notify();
    }))
}

pub(super) fn group_header(
    project: Uuid,
    group: &store::SessionGroup,
    expanded: bool,
    count: usize,
    scale: f32,
    art: &mut Artwork,
    window: &mut Window,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    let id = group.id;
    let accent = theme_accent();
    action(
        format!("session-group-{project}-{id}"),
        format!("{}，{} 个会话", group.name, count),
        cx,
        move |app, _, _| {
            if let Some(g) = app
                .projects
                .iter_mut()
                .find(|p| p.instance == project)
                .and_then(|p| {
                    p.retained
                        .gpui_session_groups
                        .iter_mut()
                        .find(|g| g.id == id)
                })
            {
                g.collapsed = !g.collapsed;
            }
        },
    )
    .h(px(28. * scale))
    .flex_none()
    .justify_start()
    .px(px(7.))
    .gap(px(6.))
    .rounded(px(8.))
    .bg(linear_gradient(
        90.,
        linear_color_stop(rgb(blend(theme_panel(), accent, 0.045)), 0.),
        linear_color_stop(rgb(blend(theme_panel(), theme_raised(), 0.72)), 1.),
    ))
    .border_1()
    .border_color(rgb(theme_edge()))
    .drag_over::<Target>(move |s, _, _, _| s.bg(theme_tint(accent, 62)))
    .on_drop(cx.listener(move |app, dragged: &Target, _, cx| {
        app.notice = sidebar::drop_into_group(&mut app.projects, dragged, project, id)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        cx.stop_propagation();
        cx.notify();
    }))
    .child(art.element(
        Art::Symbol(
            if expanded {
                "chevron.down"
            } else {
                "chevron.right"
            },
            9,
            accent,
        ),
        10.,
        12.,
        window,
    ))
    .child(
        label(single_line(&group.name), 12. * scale, accent)
            .font_weight(Weight::SEMIBOLD)
            .line_clamp(1)
            .flex_1()
            .min_w_0(),
    )
    .child(
        label(count.to_string(), 10. * scale, theme_muted())
            .font_family(MONO)
            .flex_none(),
    )
}

pub(super) struct SessionRow<'a> {
    pub project: &'a Project,
    pub row: Row,
    pub active: bool,
    pub grouped: bool,
    pub title: String,
    pub scale: f32,
    pub width: f32,
    pub middle: f32,
    pub summary: Option<&'a History>,
}

impl SessionRow<'_> {
    pub fn render(
        self,
        art: &mut Artwork,
        window: &mut Window,
        cx: &Context<NullwaveApp>,
    ) -> Stateful<Div> {
        let Self {
            project,
            row: entry,
            active,
            grouped,
            title,
            scale: s,
            width,
            middle,
            summary,
        } = self;
        let default_model = summary.and_then(|h| h.metadata.get("model")?.as_str());
        let (id, status, tool, cli, model) = match entry {
            Row::Live(i) => {
                let slot = &project.slots[i];
                let (tool, cli, model) = match &slot.kind {
                    Kind::Chat(c) => (
                        usize::from(c.agent == schedule::Agent::Claude),
                        false,
                        c.reported_model
                            .as_deref()
                            .or(c.model.as_deref())
                            .or(default_model)
                            .unwrap_or(c.agent.title()),
                    ),
                    Kind::Cli(tool, _) => (
                        *tool,
                        *tool == 0,
                        default_model.unwrap_or(if *tool == 0 { "Codex" } else { TOOLS[*tool].1 }),
                    ),
                };
                (EntryId::Live(slot.id), slot.activity(), tool, cli, model)
            }
            Row::Saved(i) => (
                EntryId::Saved(project.history[i].id.clone()),
                Activity::Dormant,
                0,
                false,
                default_model.unwrap_or("Codex"),
            ),
        };
        let target = Target {
            project: project.instance,
            entry: id.clone(),
        };
        let open = target.clone();
        let menu = target.clone();
        let icon = match entry {
            Row::Live(i)
                if status != Activity::Running
                    && matches!(&project.slots[i].kind, Kind::Chat(c) if c.read_only) =>
            {
                "lock.fill"
            }
            Row::Live(i) if matches!(&project.slots[i].kind, Kind::Chat(c) if c.connecting) => {
                "arrow.triangle.2.circlepath"
            }
            _ => match status {
                Activity::Approval => "hand.raised.fill",
                Activity::Login => "ellipsis.circle.fill",
                Activity::Response => "questionmark.bubble.fill",
                Activity::Running => "arrow.triangle.2.circlepath",
                Activity::Completed | Activity::Exited => "checkmark.circle.fill",
                Activity::Failed | Activity::Interrupted => "exclamationmark.triangle.fill",
                Activity::Dormant => "clock",
                Activity::Ready => "checkmark.circle",
            },
        };
        let accent = if cli {
            crate::quartz::dial::COLORS[0]
        } else {
            theme_accent()
        };
        let tint = if tool == 0 {
            accent
        } else {
            crate::quartz::dial::COLORS[tool]
        };
        let state_ink = if icon == "lock.fill" {
            theme_muted()
        } else if matches!(status, Activity::Failed | Activity::Interrupted) {
            AMBER
        } else {
            status.color()
        };
        let badge = row()
            .flex_none()
            .w(px(34. * s))
            .gap(px(3. * s))
            .child(if icon == "arrow.triangle.2.circlepath" {
                art.running_mark(state_ink, 12. * s, window)
            } else {
                art.element(
                    Art::Symbol(
                        icon,
                        (if matches!(
                            status,
                            Activity::Completed | Activity::Exited | Activity::Login
                        ) {
                            11.
                        } else {
                            10.
                        } * s)
                            .round() as u8,
                        state_ink,
                    ),
                    12. * s,
                    12. * s,
                    window,
                )
                .into_any_element()
            })
            .child(
                row()
                    .size(px(18. * s))
                    .justify_center()
                    .when(cli, |d| {
                        d.rounded(px(3. * s)).border_1().border_color(rgb(tint))
                    })
                    .child(art.element(
                        Art::Tool(tool, tint),
                        if cli { 13. * s } else { 17. * s },
                        if cli { 13. * s } else { 17. * s },
                        window,
                    )),
            );
        let model = single_line(model);
        let inset = if grouped { 3. } else { PROJECT_CHILD_INSET };
        let width = width - PROJECT_CHILD_INSET - if grouped { 9. } else { 0. };
        let date_space = date_width(width, s, active);
        let date = summary
            .filter(|_| date_space >= 20. * s)
            .map(overview::relative_time)
            .filter(|d| !d.is_empty());
        let caption = row()
            .h(px((15. * s).ceil()))
            .flex_none()
            .overflow_hidden()
            .w_full()
            .gap(px(5.))
            .child(
                label(title.clone(), 12. * s, theme_text())
                    .min_w_0()
                    .line_clamp(1)
                    .flex_1()
                    .when(active, |v| v.font_weight(Weight::SEMIBOLD)),
            )
            .when_some(date, |d, text| {
                d.child(
                    label(text, 8. * s, theme_muted())
                        .max_w(px(date_space))
                        .line_clamp(1)
                        .font_family(MONO)
                        .flex_none(),
                )
            });
        let a = action_base(
            format!("sidebar-{}-{id:?}", project.instance),
            format!("{title}，{model}，{}", status.label()),
            cx,
            move |app, _, cx| {
                let Some(i) = open.locate(&app.projects) else {
                    return;
                };
                if let Some(slot) = open.slot(&app.projects[i]) {
                    let id = slot.id;
                    app.open_slot(i, id, cx);
                } else if let EntryId::Saved(id) = &open.entry
                    && let Some(j) = app.projects[i].history.iter().position(|h| &h.id == id)
                {
                    app.resume(i, j, cx);
                }
            },
        )
        .aria_selected(active)
        .relative()
        .flex_none()
        .h(px(43. * s))
        .ml(px(inset))
        .w(px((width - 22.).max(0.)))
        .overflow_hidden()
        .mr(px(2.))
        .mt(px(2.))
        .pl(px(7. * s - f32::from(active)))
        .pr(px(if active { 5. * s - 1. } else { 8. }))
        .justify_start()
        .gap(px(9.))
        .rounded(px(7.))
        .when(active, |d| {
            d.hover(|s| s.bg(theme_tint(theme_accent(), 22)))
        })
        .when(!active, |d| {
            d.hover(|s| {
                s.bg(theme_tint(theme_text(), 12))
                    .border_1()
                    .border_color(theme_tint(theme_edge(), 150))
            })
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |app, e: &gpui::MouseDownEvent, _, cx| {
                app.session_menu_at(menu.clone(), (e.position.x.into(), e.position.y.into()));
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .on_drag(target, move |_, _, _, cx| {
            cx.new(|_| DragLabel(title.clone()))
        })
        .when(active, |d| {
            d.bg(linear_gradient(
                90.,
                linear_color_stop(rgb(blend(theme_panel(), accent, 0.14)), 0.),
                linear_color_stop(rgb(blend(theme_panel(), theme_raised(), 0.76)), 1.),
            ))
            .border_1()
            .border_color(preferences::surface_ink(accent, 0.42))
            .child(
                at(-1., 10. * s)
                    .w(px(2.5))
                    .h(px(22. * s))
                    .rounded_full()
                    .bg(rgb(accent))
                    .shadow(vec![
                        gpui::BoxShadow::new(
                            px(0.),
                            px(0.),
                            preferences::surface_ink(accent, 0.65).into(),
                        )
                        .blur_radius(px(4.)),
                    ]),
            )
        })
        .child(badge)
        .child(
            col()
                .flex_1()
                .gap(px(4.))
                .overflow_hidden()
                .when(active, |v| v.mr(px((5. * s - 1.).max(0.))))
                .child(caption)
                .child(
                    label(model, 9. * s, theme_muted())
                        .w_full()
                        .flex_none()
                        .h(px((11. * s).ceil()))
                        .line_clamp(1)
                        .font_family(MONO),
                ),
        )
        .when(active, |d| {
            d.child(art.element(
                Art::Symbol("chevron.right", 10, accent),
                10. * s,
                12. * s,
                window,
            ))
        });
        drop_target(a, project.instance, Some((id, middle)), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_titles_do_not_displace_the_model_or_date() {
        assert_eq!(
            single_line("\r\n 标题\t  测试\n\n摘要\u{2028}补充"),
            "标题 测试 摘要 补充"
        );
        assert!(single_line(&"字\n".repeat(30000)).len() <= 2048);
        for scale in [0.85_f32, 1., 1.15, 1.30] {
            assert!((15. * scale).ceil() + (11. * scale).ceil() + 4. < 43. * scale - 2.);
            assert!(date_width(176., scale, true) <= date_width(244., scale, true));
            assert!(date_width(244. - PROJECT_CHILD_INSET, scale, true) >= 40. * scale);
        }
    }
}
