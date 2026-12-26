mod appearance;
mod image_gallery;
mod reading;
mod references;
mod resources;
mod scheduled;
mod session_menu;
mod session_tools;
mod sidebar_row;
mod wechat_card;
use super::*;
use crate::quartz::artwork::{PROJECT_CHILD_INSET, PopupKind};
use gpui::{CursorStyle, Div, FontWeight as Weight, Role, Stateful, uniform_list};

fn blend(base: u32, tint: u32, amount: f32) -> u32 {
    [16u32, 8, 0]
        .into_iter()
        .map(|shift| {
            let component = |value: u32| ((value >> shift) & 255) as f32;
            ((component(base) * (1. - amount) + component(tint) * amount).round() as u32) << shift
        })
        .sum()
}
fn compact_tokens(value: u64) -> String {
    let (scale, suffix) = match value {
        0..1000 => return value.to_string(),
        1000..1_000_000 => (1000, "k"),
        1_000_000..1_000_000_000 => (1_000_000, "M"),
        _ => (1_000_000_000, "B"),
    };
    let n = value as f64 / scale as f64;
    if n < 10. && n.fract() != 0. {
        format!("{n:.1}{suffix}")
    } else {
        format!("{n:.0}{suffix}")
    }
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}

fn backdrop_glow(x: f32, y: f32, width: f32, height: f32, color: u32, opacity: u8) -> Div {
    at(x, y)
        .w(px(width))
        .h(px(height))
        .rounded_full()
        .opacity(0.78)
        .bg(gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(rgba((color << 8) | u32::from(opacity)), 0.),
            gpui::linear_color_stop(rgba((color << 8) | 0), 1.),
        ))
}

pub(super) fn backdrop_scene(scene: &str, width: f32, height: f32, phase: f32) -> Div {
    if scene == "纯净深色" || width <= 0. || height <= 0. {
        return div();
    }
    let phase = phase.rem_euclid(1.);
    let (a, b, c) = match scene {
        "星轨回廊" => (0x819bff, 0x54d5ff, 0xb880ff),
        "轨道环" => (0x68d9f4, 0x9b7bff, 0x54e3c5),
        "霓虹地平线" => (0xfc68d0, 0x5f88ff, 0x3fe6d0),
        "流星跃迁" => (0x7dc6ff, 0xb38aff, 0x58e5df),
        _ => (0x5ae5ee, 0x628cff, 0xa76dff),
    };
    let mut layer = div().absolute().inset_0().overflow_hidden();
    let wide = width.max(1.);
    let tall = height.max(1.);
    match scene {
        "星轨回廊" => {
            let cx = wide * 0.78;
            let cy = tall * 0.34;
            for (i, (rx, ry, color)) in [(0.18, 0.28, a), (0.27, 0.42, b), (0.37, 0.57, c)]
                .into_iter()
                .enumerate()
            {
                layer = layer.child(
                    at(cx - wide * rx, cy - tall * ry)
                        .w(px(wide * rx * 2.))
                        .h(px(tall * ry * 2.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba((color << 8) | if i == 0 { 35 } else { 20 })),
                );
            }
            let angle = phase * std::f32::consts::TAU;
            let x = cx + angle.cos() * wide * 0.18 - 2.;
            let y = cy + angle.sin() * tall * 0.28 - 2.;
            layer = layer.child(
                at(x, y)
                    .size(px(4.))
                    .rounded_full()
                    .bg(rgba((a << 8) | 150)),
            );
        }
        "轨道环" => {
            let cx = wide * 0.79;
            let cy = tall * 0.58;
            for (rx, ry, color) in [(0.15, 0.23, a), (0.25, 0.38, b), (0.34, 0.52, c)] {
                layer = layer.child(
                    at(cx - wide * rx, cy - tall * ry)
                        .w(px(wide * rx * 2.))
                        .h(px(tall * ry * 2.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba((color << 8) | 24)),
                );
            }
            let angle = phase * std::f32::consts::TAU;
            layer = layer.child(
                at(
                    cx + angle.cos() * wide * 0.25 - 3.,
                    cy + angle.sin() * tall * 0.38 - 3.,
                )
                .size(px(6.))
                .rounded_full()
                .bg(rgba((a << 8) | 180)),
            );
        }
        "霓虹地平线" => {
            layer = layer
                .child(backdrop_glow(
                    wide * (0.42 + phase * 0.16),
                    tall * 0.60,
                    wide * 0.58,
                    tall * 0.38,
                    a,
                    17,
                ))
                .child(
                    at(0., tall * 0.78)
                        .w(px(wide))
                        .h(px(1.5))
                        .bg(gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(rgba((b << 8) | 0), 0.),
                            gpui::linear_color_stop(rgba((a << 8) | 100), 1.),
                        )),
                );
        }
        "流星跃迁" => {
            for i in 0..6 {
                let progress = (phase + i as f32 * 0.173).rem_euclid(1.);
                let x = wide * (0.40 + progress * 0.55);
                let y = tall * (0.10 + i as f32 * 0.13);
                let length = wide * (0.08 + (i % 3) as f32 * 0.035);
                layer = layer
                    .child(backdrop_glow(x - length, y, length, 1.4, b, 46))
                    .child(
                        at(x - 2., y - 1.5)
                            .size(px(3.))
                            .rounded_full()
                            .bg(rgba((a << 8) | 170)),
                    );
            }
        }
        _ => {
            layer = layer
                .child(backdrop_glow(
                    wide * 0.42,
                    -tall * 0.10,
                    wide * 0.58,
                    tall * 0.54,
                    a,
                    25,
                ))
                .child(backdrop_glow(
                    wide * 0.70,
                    tall * 0.24,
                    wide * 0.35,
                    tall * 0.54,
                    b,
                    19,
                ))
                .child(backdrop_glow(
                    wide * 0.16,
                    tall * 0.62,
                    wide * 0.40,
                    tall * 0.30,
                    c,
                    14,
                ));
        }
    }
    layer
}

fn at(x: f32, y: f32) -> Div {
    div().absolute().left(px(x)).top(px(y))
}
fn label(s: impl Into<gpui::SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.22).ceil()))
        .text_color(rgb(color))
        .truncate()
        .child(s.into())
}
fn action(
    id: impl Into<gpui::ElementId>,
    name: impl Into<gpui::SharedString>,
    cx: &Context<NullwaveApp>,
    f: impl Fn(&mut NullwaveApp, &mut Window, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    action_base(id, name, cx, f).hover(|s| s.bg(theme_tint(theme_accent(), 22)))
}
fn action_base(
    id: impl Into<gpui::ElementId>,
    name: impl Into<gpui::SharedString>,
    cx: &Context<NullwaveApp>,
    f: impl Fn(&mut NullwaveApp, &mut Window, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .cursor_pointer()
        .justify_center()
        .rounded(px(5.))
        .active(|s| s.bg(theme_tint(theme_accent(), 49)))
        .on_click(cx.listener(move |app, _, window, cx| {
            window.focus(&app.focus, cx);
            app.commit_collaboration_budget(cx);
            f(app, window, cx);
            cx.stop_propagation();
            cx.notify();
        }))
}
fn button(name: &'static str, a: Action, cx: &Context<NullwaveApp>) -> Stateful<Div> {
    action(name, name, cx, move |app, _, cx| app.act(a, cx))
        .gap(px(6.))
        .flex_none()
}
fn chip(
    name: &'static str,
    cx: &Context<NullwaveApp>,
    f: impl Fn(&mut NullwaveApp, &mut Window, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    action(name, name, cx, f)
        .px(px(7.))
        .h(px(24.))
        .text_size(px(11.))
        .flex_none()
        .child(name)
}
fn divider(which: Drag, cx: &Context<NullwaveApp>) -> Div {
    divider_axis(which, which != Drag::Split, cx)
}
fn divider_axis(which: Drag, vertical: bool, cx: &Context<NullwaveApp>) -> Div {
    row()
        .flex_none()
        .justify_center()
        .cursor(if vertical {
            CursorStyle::ResizeColumn
        } else {
            CursorStyle::ResizeRow
        })
        .when(vertical, |d| d.w(px(8.)).h_full())
        .when(!vertical, |d| d.h(px(8.)).w_full())
        .when(matches!(which, Drag::LensCommits | Drag::LensFiles), |d| {
            d.occlude()
                .child(div().h_full().w(px(1.)).bg(rgb(0x393939)))
        })
        .when(
            !matches!(which, Drag::Sidebar | Drag::LensCommits | Drag::LensFiles),
            |d| {
                d.child(
                    div()
                        .bg(theme_tint(theme_edge(), 179))
                        .when(vertical, |d| d.h_full().w(px(1.)))
                        .when(!vertical, |d| d.w_full().h(px(1.))),
                )
                .child(
                    div()
                        .absolute()
                        .rounded_full()
                        .bg(theme_tint(theme_muted(), 140))
                        .when(vertical, |d| d.w(px(3.)).h(px(25.)))
                        .when(!vertical, |d| d.h(px(3.)).w(px(25.))),
                )
            },
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |a, e: &gpui::MouseDownEvent, window, cx| {
                if e.click_count == 2 {
                    match which {
                        Drag::Sidebar => {
                            a.side_width = 244.;
                            if a.data.is_some() {
                                store::set_index_width(244.);
                            }
                        }
                        Drag::Tree => {
                            a.tree_width = 211.;
                            if !a.isolated {
                                store::set_number("nullwave.fileTreeWidth", 211.);
                            }
                        }
                        Drag::Split => a.split_height = 215.,
                        Drag::LensCommits | Drag::LensFiles => {
                            if let Some(p) = a.project_mut() {
                                if which == Drag::LensCommits {
                                    p.browser.lens.left = 0.;
                                } else {
                                    p.browser.lens.middle = 0.;
                                }
                            }
                        }
                        Drag::Inspector => {
                            if vertical {
                                a.inspector_fraction = 0.55;
                            } else {
                                a.inspector_top = 0.55;
                            }
                            a.drag = Some(Drag::Inspector);
                            a.finish_drag();
                        }
                    }
                } else {
                    if matches!(which, Drag::LensCommits | Drag::LensFiles)
                        && let Some(p) = a.project_mut()
                    {
                        let size = window.viewport_size();
                        let width = gitlens::sheet_size(
                            GitLensView::Graph,
                            size.width.into(),
                            size.height.into(),
                        )
                        .0;
                        p.browser.lens.begin_resize(
                            which == Drag::LensCommits,
                            width,
                            e.position.x.into(),
                        );
                    }
                    a.drag = Some(which)
                }
                cx.notify()
            }),
        )
}
impl NullwaveApp {
    fn top(&mut self, w: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let has_slot = self.project().and_then(Project::active).is_some();
        use crate::quartz::artwork::Toolbar;
        let counts = self.status_counts();
        let layout = Toolbar::new(w, has_slot, counts);
        let brand = !has_slot;
        let art = Art::Top {
            sidebar: self.sidebar,
            brand,
            counts,
            reading: self.telemetry,
        };
        let bar = row()
            .w_full()
            .flex_none()
            .relative()
            .h(px(44.))
            .child(self.art.region(art, w, 44., (0., 0.), self.aurora, window))
            .child(div().absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                move |e, window, _| {
                    // Interactive controls sit above the titlebar drag surface.
                    let x = f32::from(e.position.x);
                    if x >= layout.status - 2.
                        || (layout.sidebar - 2. ..=layout.sidebar + 29.).contains(&x)
                        || (x - w / 2.).abs() <= layout.center_width / 2.
                    {
                        return;
                    }
                    if e.click_count == 2 {
                        window.zoom_window()
                    } else {
                        window.start_window_move()
                    }
                },
            ));
        let badge = button("本机资源与进程", Action::Panel(Panel::Resources), cx)
            .aria_selected(self.panel == Some(Panel::Resources))
            .rounded_full()
            .w(px(layout.status_width))
            .h(px(30.));
        let mut bar = bar.child(at(layout.status, 7.).child(badge));
        let mut x = layout.status + layout.status_width;
        for alert in activity::Alert::ALL {
            let count = alert.count(counts);
            if count == 0 {
                continue;
            }
            let ink = alert.ink();
            let width = Toolbar::alert_width(count);
            let target = action(
                alert.label(),
                format!("{count} 个{}会话", alert.label()),
                cx,
                move |app, _, cx| {
                    if let Some((project, id)) = alert.first(&app.projects) {
                        app.open_slot(project, id, cx);
                    }
                },
            )
            .w(px(width))
            .h(px(27.))
            .gap(px(4.))
            .rounded_full()
            .border_1()
            .border_color(preferences::surface_ink(ink, 0.32))
            .bg(preferences::surface_ink(ink, 0.11))
            .child(
                self.art
                    .element(Art::Symbol(alert.symbol(), 10, ink), 12., 12., window),
            )
            .child(
                label(count.to_string(), 10., ink)
                    .font_family(MONO)
                    .font_weight(Weight::SEMIBOLD),
            );
            bar = bar.child(at(x + 4., 8.5).child(target));
            x += width + 4.;
        }
        let available = layout.center_width;
        let center = if has_slot {
            self.session_badge(available, window, cx)
        } else {
            button("工作空间", Action::Home, cx)
                .rounded_full()
                .w(px(107.5))
                .h(px(30.))
        };
        bar.child(
            at(layout.sidebar, 8.5).child(
                button("显示或隐藏项目索引", Action::Sidebar, cx)
                    .size(px(27.))
                    .rounded_full(),
            ),
        )
        .child(
            at(w / 2. - available / 2., 7.)
                .flex()
                .w(px(available))
                .justify_center()
                .child(center),
        )
        .child(
            at(layout.command, 8.5).child(
                button("命令", Action::Panel(Panel::Commands), cx)
                    .w(px(layout.command_width))
                    .h(px(27.)),
            ),
        )
        .child(
            at(layout.more, 8.5).child(
                action("more-actions", "更多操作", cx, |app, w, cx| {
                    app.more_actions(w, cx)
                })
                .w(px(24.))
                .h(px(27.)),
            ),
        )
        .when(has_slot, |d| {
            d.child(
                at(layout.summary, 7.5).child(
                    button("摘要", Action::Panel(Panel::Summary), cx)
                        .size(px(29.))
                        .rounded_full()
                        .child(self.symbol(
                            "list.bullet",
                            14,
                            if self.panel == Some(Panel::Summary) {
                                theme_accent()
                            } else {
                                theme_text()
                            },
                            18.,
                            window,
                        )),
                ),
            )
        })
    }
    fn sidebar(
        &mut self,
        w: f32,
        h: f32,
        running: usize,
        animating: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let compact = h < 550.;
        let d = if compact { 50. } else { 64. };
        let dy = if compact { 43. } else { 0. };
        let mid = w / 2.;
        let off = ((w - 20.).min(280.) + 8.) / 4.;
        let hint = self.filter.is_empty() && self.field != Field::Filter;

        let mut top = 270. - dy + f32::from(self.index_scroll.offset().y);
        let s = self.scale as f32 / 100.;
        let filter = self.filter.to_lowercase();
        let mut list = col()
            .id("projects")
            .absolute()
            .left(px(8.))
            .right(px(8.))
            .top(px(267. - dy))
            .bottom(px(80.))
            .overflow_y_scroll()
            .track_scroll(&self.index_scroll)
            .gap(px(8.));

        let mut ordered: Vec<_> = self.projects.iter().enumerate().collect();
        let scheduled_threads: std::collections::HashSet<String> = self
            .schedule
            .data
            .tasks
            .iter()
            .filter_map(|task| task.conversation_id.as_deref())
            .chain(
                self.schedule
                    .data
                    .runs
                    .iter()
                    .filter_map(|run| run.conversation_id.as_deref()),
            )
            .map(str::to_ascii_lowercase)
            .collect();
        if !self.pinned_projects.is_empty() {
            ordered.sort_by_cached_key(|(_, p)| {
                self.pinned_projects
                    .iter()
                    .position(|root| root == &p.root)
                    .unwrap_or(usize::MAX)
            });
        }
        for (i, p) in ordered {
            let owner = p.instance;
            let selected = self.current == Some(i);
            let active_room_project =
                self.panel == Some(Panel::Room) && self.room_project.as_ref() == Some(&p.root);
            let show = filter.is_empty() || p.name.to_lowercase().contains(&filter);
            if !show
                && !p
                    .retained
                    .gpui_session_groups
                    .iter()
                    .any(|g| g.name.to_lowercase().contains(&filter))
                && !p.slots.iter().any(|s| {
                    s.collaboration_run.is_none()
                        && !matches!(&s.kind, Kind::Chat(chat) if chat.title.starts_with("定时 · "))
                        && !s
                            .conversation_id()
                            .is_some_and(|id| scheduled_threads.contains(&id.to_ascii_lowercase()))
                        && s.label().to_lowercase().contains(&filter)
                })
                && !p.history.iter().any(|r| {
                    !scheduled_threads.contains(&r.id.to_ascii_lowercase())
                        && !r.title.starts_with("定时 · ")
                        && r.title.to_lowercase().contains(&filter)
                })
            {
                continue;
            }
            // Keep the border inside the existing insets so row virtualization
            // and drag targets continue to use the same vertical coordinates.
            let mut section = col()
                .flex_none()
                .px(px(1.))
                .py(px(2.))
                .rounded(px(12.))
                .border_1()
                .border_color(if selected {
                    theme_tint(theme_accent(), 64)
                } else {
                    theme_highlight(24)
                })
                .bg(gpui::linear_gradient(
                    138.,
                    gpui::linear_color_stop(
                        theme_tint(theme_accent(), if selected { 31 } else { 14 }),
                        0.,
                    ),
                    gpui::linear_color_stop(theme_highlight(if selected { 13 } else { 7 }), 1.),
                ));
            let expanded = !p.folded || !filter.is_empty();
            let mut alerts = row().absolute().right(px(92.)).h(px(34. * s)).gap(px(5.));
            let mut alert_width = 0.;
            for alert in activity::Alert::ALL {
                let count = alert.count(p.counts());
                if count == 0 {
                    continue;
                }
                let ink = alert.ink();
                alert_width += if count >= 10 { 27. } else { 22. };
                alerts = alerts.child(
                    row()
                        .gap(px(2.))
                        .child(self.art.element(
                            Art::Symbol(alert.symbol(), 8, ink),
                            10.,
                            10.,
                            window,
                        ))
                        .child(
                            label(count.min(99).to_string(), 8., ink)
                                .font_family(MONO)
                                .font_weight(Weight::BOLD),
                        ),
                );
            }
            let project_row = crate::quartz::artwork::ProjectRow {
                alert_width,
                pinned: self.pinned_projects.contains(&p.root),
                name: p.name.clone(),
                branch: p.branch.clone(),
                selected,
                expanded,
                files: selected && p.files,
                room: active_room_project,
            };
            let height = 34. * s;
            let header_visible = top < h - 16. && top + height > 267. - dy - 64.;
            top += height + 14.;
            let header = col()
                .relative()
                .h(px(height))
                .flex_none()
                .when(header_visible, |v| {
                    v.child(at(0., 0.).child(self.art.element(
                        Art::Project(project_row, self.scale),
                        w - 20.,
                        height,
                        window,
                    )))
                    .when(alert_width > 0., |d| d.child(alerts))
                })
                .child(
                    row()
                        .h(px(34. * s))
                        .pr(px(4.))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |app, e, _, cx| {
                                app.project_menu_at(
                                    owner,
                                    file_actions::MenuTarget::Project,
                                    e,
                                    cx,
                                );
                            }),
                        )
                        .child(
                            action_base(
                                format!("project-fold-{owner}"),
                                if expanded {
                                    "折叠项目"
                                } else {
                                    "展开项目"
                                },
                                cx,
                                move |app, _, _| {
                                    if let Some(project) = app
                                        .projects
                                        .iter_mut()
                                        .find(|project| project.instance == owner)
                                    {
                                        project.folded = !project.folded;
                                    }
                                },
                            )
                            .w(px(24. * s))
                            .h(px(28.))
                            .flex_none()
                            .rounded(px(5.))
                            .hover(|d| d.bg(theme_tint(theme_text(), 17))),
                        )
                        .child(
                            sidebar_row::drop_target(
                                action(("project", i), p.name.clone(), cx, move |a, _, cx| {
                                    if a.current != Some(i) {
                                        a.select(i, cx);
                                        a.resume_selected(cx);
                                    }
                                }),
                                p.instance,
                                None,
                                cx,
                            )
                            .flex_1()
                            .h_full(),
                        )
                        .child(
                            action_base(("files", i), "打开项目文件", cx, move |a, w, cx| {
                                if a.current == Some(i) {
                                    a.toggle_files(w, cx);
                                } else {
                                    a.select(i, cx);
                                    if !a.projects[i].files {
                                        a.act(Action::Files, cx);
                                    }
                                }
                            })
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |app, e, _, cx| {
                                    app.project_menu_at(
                                        owner,
                                        file_actions::MenuTarget::Files,
                                        e,
                                        cx,
                                    );
                                }),
                            )
                            .w(px(23. * s))
                            .h(px(28.))
                            .rounded(px(6.))
                            .hover(|d| d.bg(theme_tint(theme_text(), 17))),
                        )
                        .child(
                            action_base(
                                format!("project-room-{owner}"),
                                "打开此项目的协作室",
                                cx,
                                move |a, _, cx| a.room_open_project(owner, cx),
                            )
                            .w(px(23. * s))
                            .h(px(28.))
                            .rounded(px(6.))
                            .when(active_room_project, |d| {
                                d.bg(theme_tint(theme_accent(), 24))
                            })
                            .hover(|d| d.bg(theme_tint(theme_text(), 17))),
                        )
                        .child(
                            action(("plus", i), "启动工具", cx, move |a, window, cx| {
                                a.select(i, cx);
                                a.act(Action::Panel(Panel::Tools), cx);
                                let point = window.mouse_position();
                                a.wheel_origin = Some((point.x.into(), point.y.into()))
                            })
                            .w(px(29.))
                            .h(px(28.)),
                        ),
                );
            section = section.child(header);
            if expanded {
                use sidebar::Row;
                let summaries: std::collections::HashMap<_, _> =
                    p.history.iter().map(|r| (r.id.as_str(), r)).collect();
                let loading = p.history_request.0.is_some() && p.history.is_empty();
                if loading || p.history_error {
                    top += 28.;
                    section = section.child(
                        row()
                            .flex_none()
                            .h(px(26.))
                            .mt(px(2.))
                            .pl(px(PROJECT_CHILD_INSET + 27.))
                            .when(loading, |v| {
                                v.child(label("正在读取会话列表…", 11., theme_muted()))
                            })
                            .when(p.history_error, |v| {
                                v.child(
                                    action(
                                        ("history-retry", i),
                                        "会话列表读取失败，重试",
                                        cx,
                                        move |a, _, cx| a.discover_history(i, cx),
                                    )
                                    .child(label(
                                        "↻  会话列表读取失败，重试",
                                        11.,
                                        AMBER,
                                    )),
                                )
                            }),
                    );
                }
                let mut unnamed = 0;
                let mut skipped = 0.;
                for block in p.sidebar_blocks_excluding(&scheduled_threads) {
                    let (group, entries) = match block {
                        sidebar::Block::Session(entry) => (None, vec![entry]),
                        sidebar::Block::Group(i, entries) => {
                            (Some(&p.retained.gpui_session_groups[i]), entries)
                        }
                    };
                    let show_all =
                        show || group.is_some_and(|g| g.name.to_lowercase().contains(&filter));
                    let mut rows = Vec::new();
                    for entry in entries {
                        if loading
                            && matches!(entry, Row::Live(i) if matches!(p.slots[i].kind,Kind::Cli(_,None)))
                        {
                            continue;
                        }
                        let (active, name, summary) = match entry {
                            Row::Live(i) => {
                                let slot = &p.slots[i];
                                let summary = slot
                                    .conversation_id()
                                    .and_then(|id| summaries.get(id).copied());
                                let n = if let Some(row) = summary.filter(|row| {
                                    !row.title.trim().is_empty()
                                        && (matches!(slot.kind, Kind::Cli(0, _))
                                            || matches!(&slot.kind, Kind::Chat(c) if c.title.trim().is_empty()))
                                }) {
                                    std::borrow::Cow::Borrowed(row.title.as_str())
                                } else if matches!(&slot.kind, Kind::Chat(c) if c.title.trim().is_empty()) {
                                    unnamed += 1;
                                    std::borrow::Cow::Owned(format!("新会话 {unnamed}"))
                                } else {
                                    std::borrow::Cow::Borrowed(slot.label())
                                };
                                (
                                    selected && !p.files && p.selected == Some(slot.id),
                                    n,
                                    summary,
                                )
                            }
                            Row::Saved(j) => (
                                false,
                                std::borrow::Cow::Borrowed(p.history[j].title.as_str()),
                                Some(&p.history[j]),
                            ),
                        };
                        if show_all || name.to_lowercase().contains(&filter) {
                            rows.push((entry, active, name, summary));
                        }
                    }
                    if rows.is_empty() {
                        continue;
                    }
                    let expanded = group.is_none_or(|g| !g.collapsed || !filter.is_empty());
                    let header = if group.is_some() { 28. * s + 5. } else { 0. };
                    let bottom = if group.is_some() { 4. } else { 0. };
                    let row_height = 43. * s;
                    let height = header
                        + bottom
                        + if expanded {
                            (row_height + 2.) * rows.len() as f32
                        } else {
                            0.
                        };
                    let mut y = top - 14.;
                    top += height;
                    if y + height < 291. - dy - 64. || y > h - 80. + 64. {
                        skipped += height;
                        continue;
                    }
                    if skipped > 0. {
                        section = section.child(div().flex_none().h(px(skipped)));
                        skipped = 0.;
                    }
                    // A group shares one rounded surface. Long groups still
                    // instantiate session rows only around the viewport.
                    let mut container = None;
                    let mut content = if let Some(g) = group {
                        container = Some(section);
                        col()
                            .flex_none()
                            .ml(px(PROJECT_CHILD_INSET))
                            .mr(px(2.))
                            .mt(px(4.))
                            .pb(px(3.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(theme_tint(theme_accent(), 56))
                            .bg(gpui::linear_gradient(
                                132.,
                                gpui::linear_color_stop(theme_tint(theme_accent(), 22), 0.),
                                gpui::linear_color_stop(theme_highlight(10), 1.),
                            ))
                            .child(sidebar_row::group_header(
                                p.instance,
                                g,
                                expanded,
                                rows.len(),
                                s,
                                &mut self.art,
                                window,
                                cx,
                            ))
                    } else {
                        section
                    };
                    y += header;
                    if expanded {
                        let mut gap = 0.;
                        for (entry, active, name, summary) in rows {
                            y += 2.;
                            if y + row_height < 291. - dy - 64. || y > h - 80. + 64. {
                                gap += row_height + 2.;
                            } else {
                                if gap > 0. {
                                    content = content.child(div().flex_none().h(px(gap)));
                                    gap = 0.;
                                }
                                content = content.child(
                                    sidebar_row::SessionRow {
                                        project: p,
                                        row: entry,
                                        active,
                                        grouped: group.is_some(),
                                        title: sidebar_row::single_line(&name),
                                        width: w,
                                        scale: s,
                                        middle: 44. + y + row_height / 2.,
                                        summary,
                                    }
                                    .render(
                                        &mut self.art,
                                        window,
                                        cx,
                                    ),
                                );
                            }
                            y += row_height;
                        }
                        if gap > 0. {
                            content = content.child(div().flex_none().h(px(gap)));
                        }
                    }
                    section = if let Some(parent) = container {
                        parent.child(content)
                    } else {
                        content
                    };
                }
                if skipped > 0. {
                    section = section.child(div().flex_none().h(px(skipped)));
                }
            }
            list = list.child(section);
        }
        let live_fields = self.native_chrome()
            && self
                .art
                .labels
                .update(window, w, h, hint, self.scale, self.art.modal);
        let art = Art::Side {
            live_fields,
            projects: self.projects.len(),
            hint: !live_fields && hint,
            zoom: if live_fields { 100 } else { self.scale },
        };
        let mut side = col().relative().w(px(w)).flex_none().h_full().child(
            at(0., 0.).child(
                self.art
                    .region(art, w + 8., h, (0., 44.), self.aurora, window),
            ),
        );
        let activity_top = 113. - dy;
        side = side.child(at(0., activity_top).child(self.art.region(
            Art::Activity {
                running: running.min(99),
                animating,
                height: h + 78.,
            },
            w,
            50.,
            (0., activity_top + 44.),
            self.aurora,
            window,
        )));
        for (i, (name, panel)) in [("会话总览", Panel::Overview), ("用量分析", Panel::Usage)]
            .into_iter()
            .enumerate()
        {
            let x = [mid - off, mid + off, mid][i];
            let y = if compact { 32. } else { 45. };
            side = side.child(
                at(x - d / 2., y - d / 2.).child(
                    button(name, Action::Panel(panel), cx)
                        .size(px(d))
                        .rounded_full(),
                ),
            );
        }
        side = side
            .child(
                at(w - 39., 195. - dy)
                    .child(button("新建项目", Action::Create, cx).w(px(29.)).h(px(28.))),
            )
            .child(
                at(10., 229. - dy)
                    .right(px(10.))
                    .h(px(28.))
                    .rounded(px(5.))
                    .when(self.field == Field::Filter, |d| {
                        d.border_1().border_color(rgb(theme_accent()))
                    })
                    .flex()
                    .items_center()
                    .pl(px(29.))
                    .pr(px(5.))
                    .text_size(px(11.5))
                    .child(self.input(Field::Filter, "筛选项目或会话", cx))
                    .when(!self.filter.is_empty(), |d| {
                        d.child(chip("×", cx, |a, _, _| a.filter.clear()))
                    }),
            )
            .child(list)
            .child(
                at(10., h - 79.)
                    .right(px(10.))
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(button("上一会话", Action::Step(-1), cx).size(px(24.)))
                    .child(button("下一会话", Action::Step(1), cx).size(px(24.)))
                    .child(div().flex_1())
                    .child(
                        action(
                            "zoom-index",
                            format!("项目与会话列表缩放 {}%", self.scale),
                            cx,
                            |a, window, cx| a.index_zoom(window, cx),
                        )
                        .w(px(55.))
                        .h(px(22.)),
                    ),
            );
        for (i, (name, panel)) in [("定时任务", Panel::Scheduled), ("归档项目", Panel::Archive)]
            .into_iter()
            .enumerate()
        {
            let width = (w - 25.) / 2.;
            side = side.child(
                at(9. + i as f32 * (width + 7.), h - 49.).child(
                    button(name, Action::Panel(panel), cx)
                        .w(px(width))
                        .h(px(40.))
                        .rounded_full(),
                ),
            )
        }
        side
    }
    pub(super) fn resume(&mut self, i: usize, j: usize, cx: &mut Context<Self>) {
        if let Some(id) = self.projects.get_mut(i).and_then(|p| p.resume_history(j)) {
            self.open_slot(i, id, cx);
        }
    }
    fn strip(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        let size = window.viewport_size();
        let path = self.project().map(|p| {
            let path = launch::display(&p.root);
            let available = f32::from(size.width) - if p.selected.is_some() { 300. } else { 160. };
            if path.chars().count() as f32 * 6.2 > available {
                p.name.clone()
            } else {
                path
            }
        });
        let space = path
            .as_ref()
            .map_or(52., |s| s.chars().count() as f32 * 6.3);
        let mut strip = row()
            .relative()
            .w_full()
            .h(px(34.))
            .flex_none()
            .pl(px(138.))
            .gap(px(11.))
            .child(at(0., 0.).child(self.art.region(
                Art::Strip(path),
                size.width.into(),
                34.,
                (0., f32::from(size.height) - 34.),
                self.aurora,
                window,
            )))
            .child(at(12., 4.).child(button("分屏终端", Action::Split, cx).w(px(106.)).h(px(26.))));
        strip = strip.child(div().w(px(space)));
        strip
            .when(!self.notice.is_empty(), |d| {
                d.child(label(self.notice.clone(), 11., AMBER).flex_1())
            })
            .child(div().flex_1())
            .when(self.project().and_then(Project::active).is_some(), |d| {
                d.child(
                    button("聚焦会话", Action::Focus, cx)
                        .mr(px(12.))
                        .h(px(25.))
                        .child(label("聚焦会话  ⌘1", 11., theme_text())),
                )
            })
    }
}

mod browser;
mod dashboard;
mod dialogs;
mod launch;
mod lens;
mod overview;
mod panels;
mod preferences;
mod project_launcher;
mod sessions;

#[derive(Clone, Copy)]
struct Layout {
    side: f32,
    width: f32,
    height: f32,
    bottom: f32,
    tree: f32,
}
fn tree_width(width: f32, desired: f32) -> f32 {
    let min = (width * 0.27).clamp(96., 140.);
    let max = (width * 0.49).min(410.).min(width - 306.).max(min);
    desired.clamp(min, max)
}
impl Layout {
    fn new(app: &NullwaveApp, w: f32, h: f32) -> Self {
        let side = if app.sidebar {
            app.side_width.clamp(176., (w - 540.).clamp(176., 540.))
        } else {
            0.
        };
        let width = (w - side - if app.sidebar { 14. } else { 6. }).max(1.);
        let total = (h - 78.).max(1.);
        let bottom = if app.project().is_some_and(|p| p.split_open) {
            app.split_height.clamp(110., (total - 190.).max(110.))
        } else {
            0.
        };
        let height = (total - bottom - if bottom > 0. { 8. } else { 0. }).max(1.);
        let tree = tree_width(width, app.tree_width);
        Self {
            side,
            width,
            height,
            bottom,
            tree,
        }
    }
}

impl NullwaveApp {
    fn covers_workspace(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel::Overview | Panel::Usage | Panel::Room | Panel::Scheduled)
        )
    }
    fn backdrop_motion(&self, window: &Window) -> bool {
        self.aurora
            && !self.still
            && window.is_visible()
            && !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }
    fn native_chrome(&self) -> bool {
        theme_index() == 0 && !self.files_only
    }
    // The shade's first child is its outside-click target. The following
    // children are the actual surfaces, including the session review submenu.
    fn mask_panels(&self, shade: Div, skip: usize, cx: &Context<Self>) -> Div {
        if !self.native_chrome() || self.art.popup.active() {
            return shade;
        }
        let entity = cx.weak_entity();
        let menus = self.panel == Some(Panel::SessionMenu);
        shade.on_children_prepainted(move |bounds, _, cx| {
            let panels = bounds.get(skip..).unwrap_or_default();
            let panels = &panels[..panels.len().min(if menus { 2 } else { 1 })];
            let _ = entity.update(cx, |a, _| a.art.exclude_overlay(panels));
        })
    }
}

impl Render for NullwaveApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.appearance.render(window);
        self.update_input_caret(window, cx);
        if self.settings_window == Some(window.window_handle()) {
            return col()
                .relative()
                .size_full()
                .bg(rgb(theme_base()))
                .text_color(rgb(theme_text()))
                .text_size(px(13.))
                .line_height(px(17.))
                .track_focus(&self.focus)
                .on_action(cx.listener(|a, _: &Quit, _, cx| a.quit(cx)))
                .on_action(cx.listener(|a, _: &CloseTab, w, cx| {
                    a.close_preferences(cx);
                    w.remove_window();
                }))
                .on_key_down(cx.listener(|a, e: &gpui::KeyDownEvent, w, cx| {
                    let key = &e.keystroke;
                    if key.key == "escape"
                        && a.marked.is_empty()
                        && (a.agent_menu.is_some()
                            || a.typography.picking
                            || a.wechat_guide
                            || a.wechat.popup != wechat::Popup::None)
                    {
                        a.agent_menu = None;
                        a.typography.picking = false;
                        a.wechat_guide = false;
                        a.wechat.popup = wechat::Popup::None;
                        a.focus(Field::None);
                        cx.notify();
                    } else if (key.key == "escape" && a.marked.is_empty())
                        || (key.modifiers.platform && key.key == "w")
                    {
                        a.close_preferences(cx);
                        w.remove_window();
                    } else if key.key == "enter" && a.wechat.popup == wechat::Popup::Create {
                        a.confirm_wechat_create(cx);
                    } else if matches!(
                        a.field,
                        Field::CollaborationBudget(_)
                            | Field::FontSearch
                            | Field::WeChatCode
                            | Field::WeChatMessage
                    ) && (!key.modifiers.platform
                        || matches!(key.key.as_str(), "a" | "v" | "c" | "x"))
                    {
                        a.key(e, w, cx);
                    }
                }))
                .child(
                    div()
                        .absolute()
                        .right(px(0.))
                        .top(px(0.))
                        .child(self.art.element(
                            Art::SettingsGlow(theme_base(), theme_accent()),
                            (f32::from(window.viewport_size().width) - 225.).max(1.),
                            f32::from(window.viewport_size().height),
                            window,
                        )),
                )
                .child(self.settings_page(window, cx));
        }
        let size = window.viewport_size();
        let w = f32::from(size.width);
        let h = f32::from(size.height);
        let l = if self.files_only {
            Layout {
                side: 0.,
                width: w,
                height: h,
                bottom: 0.,
                tree: tree_width(w, self.tree_width),
            }
        } else {
            Layout::new(self, w, h)
        };
        self.art.modal = matches!(
            self.panel,
            Some(
                Panel::NewProject
                    | Panel::Handoff
                    | Panel::Rename
                    | Panel::Commands
                    | Panel::Tools
                    | Panel::Archive
                    | Panel::Settings
                    | Panel::Prompts
            )
        );
        let launch = self
            .project()
            .is_none_or(|p| !p.files && p.active().is_none());
        let popup = match self.panel {
            Some(Panel::Tools) => Some(PopupKind::Wheel),
            Some(Panel::Commands) => Some(PopupKind::Commands),
            _ => None,
        };
        self.art.popup.prepare(window, popup);
        let native = self.native_chrome();
        let covered = self.covers_workspace() && self.gallery.is_none();
        let keep_header = launch && native && !covered;
        if !self.sidebar || !native {
            self.art.labels.clear();
        }
        let tidal = self.aurora && self.backdrop_name == "潮汐流线";
        let motion = self.backdrop_motion(window);
        let native_glow = self.art.update_backdrop(
            window,
            self.aurora && (native || tidal),
            keep_header,
            tidal.then_some(motion),
        );
        let backdrop_motion = motion && !tidal && self.backdrop_name != "光学极光";
        if backdrop_motion && !self.backdrop_frame_pending {
            self.backdrop_frame_pending = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(75))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.backdrop_frame_pending = false;
                    if app.aurora && !app.still {
                        app.backdrop_phase = (app.backdrop_phase + 0.012).rem_euclid(1.);
                        cx.notify();
                    }
                });
            })
            .detach();
        } else if self.still {
            self.backdrop_phase = 0.;
        }
        if !self.lens_open() && (self.panel.is_none() || self.art.popup.active()) {
            self.art.exclude_overlay(&[]);
        }
        let mut root = col()
            .relative()
            .size_full()
            .bg(rgb(theme_base()))
            .overflow_hidden()
            .text_color(rgb(theme_text()))
            .text_size(px(13.))
            .line_height(px(17.))
            .track_focus(&self.focus)
            .on_action(cx.listener(|a, _: &Quit, _, cx| a.quit(cx)))
            .on_action(cx.listener(|a, _: &Save, w, cx| {
                if !a.lens_open() {
                    a.save(w, cx)
                }
            }))
            .on_action(cx.listener(|a, _: &FindInFile, w, cx| a.find_document(w, cx)))
            .on_action(cx.listener(|a, _: &FindNext, _, cx| {
                if !a.lens_open() {
                    a.step_find(1, cx)
                }
            }))
            .on_action(cx.listener(|a, _: &FindPrevious, _, cx| {
                if !a.lens_open() {
                    a.step_find(-1, cx)
                }
            }))
            .on_action(cx.listener(|a, _: &ToggleFiles, w, cx| {
                if !a.lens_open() {
                    a.toggle_files(w, cx)
                }
            }))
            .on_action(cx.listener(|a, _: &OpenByName, w, cx| {
                if !a.lens_open() {
                    a.file_search(false, w, cx)
                }
            }))
            .on_action(cx.listener(|a, _: &SearchContent, w, cx| {
                if !a.lens_open() {
                    a.file_search(true, w, cx)
                }
            }))
            .on_action(cx.listener(|a, _: &GoToDefinition, w, cx| a.go_to_definition(w, cx)))
            .on_action(
                cx.listener(|a, _: &FindReferences, w, cx| a.find_references_at_cursor(w, cx)),
            )
            .capture_action(cx.listener(|a, _: &CloseTab, w, cx| {
                if a.lens_open() {
                    a.dismiss_lens();
                    cx.notify();
                } else if a.gallery.take().is_some() {
                    cx.notify();
                } else if a.project().is_some_and(|p| p.files) {
                    a.close_files(w, cx);
                } else if a.current.is_some() {
                    a.act(Action::CloseTab, cx);
                }
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_up(MouseButton::Left, cx.listener(|a, _, _, _| a.finish_drag()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|a, _, _, _| a.finish_drag()))
            .on_mouse_move(cx.listener(move |a, e: &gpui::MouseMoveEvent, window, cx| {
                a.drag_composer(e, window, cx);
                let x = f32::from(e.position.x);
                let y = f32::from(e.position.y);
                match a.drag {
                    Some(Drag::Sidebar) => {
                        a.side_width = (x - 4.).clamp(176., (w - 540.).clamp(176., 540.))
                    }
                    Some(Drag::Split) => {
                        a.split_height = (h - y - 38.).clamp(110., (h - 268.).max(110.))
                    }
                    Some(Drag::Inspector) => {
                        if a.inspector_stacked {
                            let space = (l.height - 8.).max(1.);
                            a.inspector_top =
                                inspector::split(l.height, (y - 48.) / space, true).0 / space;
                        } else {
                            let space = (l.width - 8.).max(1.);
                            a.inspector_fraction =
                                inspector::split(l.width, (x - w + l.width + 2.) / space, false).0
                                    / space;
                        }
                    }
                    Some(which @ (Drag::LensCommits | Drag::LensFiles)) => {
                        if let Some(p) = a
                            .project_mut()
                            .filter(|p| p.browser.gitlens_view == GitLensView::Graph)
                        {
                            let lens = &mut p.browser.lens;
                            let width = gitlens::sheet_size(GitLensView::Graph, w, h).0;
                            lens.resize(which == Drag::LensCommits, width, x);
                        }
                    }
                    Some(Drag::Tree) => {
                        a.tree_width = tree_width(
                            l.width,
                            x - w + l.width + if a.files_only { -4. } else { 2. },
                        )
                    }
                    None => return,
                }
                cx.notify();
            }));
        root = self.selection_events(root, cx);
        if self.aurora && !tidal && self.backdrop_name != "光学极光" {
            root = root.child(backdrop_scene(
                &self.backdrop_name,
                w,
                h,
                self.backdrop_phase,
            ));
        }
        if self.files_only {
            root = root.child(self.browser(l, window, cx));
            if !self.notice.is_empty() {
                root = root.child(
                    at(12., h - 35.)
                        .rounded(px(7.))
                        .p(px(6.))
                        .bg(rgb(theme_panel()))
                        .child(label(self.notice.clone(), 12., AMBER)),
                );
            }
            root = root.children(self.lens_overlay(w, h, window, cx));
            if self.panel == Some(Panel::ProjectMenu) {
                root = root.child(self.overlay(Panel::ProjectMenu, w, h, window, cx));
            }
            return self.gallery_overlay(root, w, h, cx);
        }
        for (i, project) in self.projects.iter_mut().enumerate() {
            project.sync_status(self.current == Some(i));
        }
        self.art.animate_status = self.main_visible
            && !self.still
            && !self.lens_open()
            && self.gallery.is_none()
            && (self.panel.is_none()
                || self.covers_workspace()
                || self.panel == Some(Panel::Resources))
            && !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        root = root.child(self.top(w, window, cx));
        if let Some(old) = self.visible_chat.take() {
            old.store(false, Ordering::Release);
        }
        if let Some(chat) = self.project().filter(|p| !p.files).and_then(Project::chat) {
            chat.visible.store(self.main_visible, Ordering::Release);
            self.visible_chat = Some(chat.visible.clone());
        }
        let mut middle = row().w_full().h(px((h - 78.).max(1.))).flex_none();
        // Read the live slot state for the compositor animation. The overview
        // index remains the source for badges and filters, while this signal
        // must react immediately to app-server turn transitions.
        let running = self
            .projects
            .iter()
            .flat_map(|project| &project.slots)
            .filter(|slot| slot.activity() == activity::Activity::Running)
            .count();
        let animating = self.sidebar && running > 0 && self.art.animate_status;
        self.art.update_beam(window, l.side, animating);
        if self.sidebar {
            middle = middle
                .child(self.sidebar(l.side, h - 78., running, animating, window, cx))
                .child(divider(Drag::Sidebar, cx));
        }
        if covered {
            // The opaque detail fills the entire working column. Retain the
            // slot, editor, list handles and drafts while its view is hidden.
            let main = div()
                .w(px(l.width))
                .h_full()
                .rounded(px(13.))
                .bg(rgb(theme_base()));
            root = root.child(middle.child(main)).child(self.strip(window, cx));
            return root.child(self.overlay(self.panel.unwrap(), w, h, window, cx));
        }
        let split = self.project().and_then(|p| p.split);
        let inspecting = self
            .project()
            .is_some_and(|p| !p.files && p.inspector.visible(p.selected));
        let stacked = self.inspector_stacked;
        let (lead, tail) = if stacked {
            inspector::split(l.height, self.inspector_top, true)
        } else {
            inspector::split(l.width, self.inspector_fraction, false)
        };
        let main_width = if inspecting && !stacked {
            lead
        } else {
            l.width
        };
        let main_height = if inspecting && stacked {
            lead
        } else {
            l.height
        };
        let content = if self.project().is_some_and(|p| p.files) {
            self.browser(l, window, cx)
        } else {
            match self.project().and_then(Project::active) {
                None => self.launcher(l, window, cx),
                Some(Slot {
                    id,
                    kind: Kind::Cli(..),
                    ..
                }) => self.console(*id, main_width, main_height, false, cx),
                Some(Slot {
                    kind: Kind::Chat(_),
                    ..
                }) => self.conversation(window, cx),
            }
        };
        let box_frame = |height| {
            col()
                .relative()
                .flex_none()
                .w_full()
                .h(px(height))
                .rounded(px(13.))
                .overflow_hidden()
        };
        let outline = || {
            div()
                .absolute()
                .inset_0()
                .border_1()
                .rounded(px(13.))
                .border_color(rgb(theme_edge()))
        };
        let primary = box_frame(main_height)
            .w(px(main_width))
            .child(content)
            .children(self.activity_preview_view(main_height, window, cx))
            .when(!launch && !self.project().is_some_and(|p| p.files), |d| {
                d.child(outline())
            });
        let surface = if inspecting {
            let trailing = self
                .inspector_view(window, cx)
                .when(stacked, |d| d.h(px(tail)).w_full())
                .when(!stacked, |d| d.w(px(tail)).h_full());
            let group = if stacked { col() } else { row() };
            group
                .w_full()
                .h(px(l.height))
                .flex_none()
                .child(primary)
                .child(divider_axis(Drag::Inspector, !stacked, cx))
                .child(trailing)
        } else {
            primary
        };
        let mut main = col().w(px(l.width)).flex_none().h_full().child(surface);
        if l.bottom > 0.
            && let Some(id) = split
        {
            main = main.child(divider(Drag::Split, cx)).child(
                box_frame(l.bottom)
                    .child(self.console(id, l.width, l.bottom, true, cx))
                    .child(outline()),
            );
        }
        root = root.child(middle.child(main)).child(self.strip(window, cx));
        if self.aurora {
            root = root.child(at(w - 6., 44.).child(self.art.region(
                Art::Margin,
                6.,
                h - 78.,
                (w - 6., 44.),
                true,
                window,
            )))
        }
        if self.aurora && !tidal && !native_glow && !launch {
            root = root.child(
                at(w - l.width - 6., 44.)
                    .w(px(l.width))
                    .h(px(h - 78.))
                    .overflow_hidden()
                    .child(at(6. + l.width - w, -44.).child(self.art.element(
                        Art::Aurora,
                        w,
                        h,
                        window,
                    ))),
            )
        }
        root = root.children(self.lens_overlay(w, h, window, cx));
        if let Some(panel) = self.panel {
            root = root.child(self.overlay(panel, w, h, window, cx));
        }
        root = root
            .drag_over::<session_tools::InspectorTabDrag>(|style, _, window, _| {
                let viewport = f32::from(window.viewport_size().width);
                let pointer = f32::from(window.mouse_position().x);
                if pointer >= viewport * 0.55 {
                    style.border_r_2().border_color(rgb(theme_accent()))
                } else {
                    style
                }
            })
            .on_drop(
                cx.listener(|app, _: &session_tools::InspectorTabDrag, window, cx| {
                    let viewport = f32::from(window.viewport_size().width);
                    let pointer = f32::from(window.mouse_position().x);
                    if app.inspector_stacked && pointer >= viewport * 0.55 {
                        app.inspector_stacked = false;
                        if !app.isolated {
                            store::set_string("nullwave.conversationSplitAxis", "sideBySide");
                        }
                        cx.notify();
                    }
                }),
            );
        self.gallery_overlay(root, w, h, cx)
    }
}
impl NullwaveApp {
    fn gallery_overlay(&mut self, mut root: Div, w: f32, h: f32, cx: &Context<Self>) -> Div {
        if self.gallery.as_ref().is_some_and(|g| !g.visible(self)) {
            self.gallery = None;
        }
        if let Some(gallery) = &self.gallery {
            root = root.child(image_gallery::popover(gallery, w, h, cx));
        }
        root
    }
}
