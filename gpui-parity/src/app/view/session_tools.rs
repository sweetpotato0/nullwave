use super::*;
use crate::app::file_actions::Pending;
use crate::app::inspector::{Reference, Target};

pub(super) struct InspectorTabDrag;

struct InspectorTabGhost(String);
impl Render for InspectorTabGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        label(self.0.clone(), 12., theme_text())
            .px(px(9.))
            .py(px(6.))
            .max_w(px(220.))
            .rounded(px(7.))
            .bg(rgb(theme_raised()))
            .border_1()
            .border_color(rgb(theme_edge()))
            .shadow_md()
    }
}

fn short(value: Option<u64>) -> String {
    value.map(compact_tokens).unwrap_or_else(|| "—".into())
}
fn rule() -> Div {
    div()
        .h(px(1.))
        .mx(px(18.))
        .flex_none()
        .bg(preferences::surface_ink(theme_edge(), 0.72))
}
fn metric(title: &'static str, value: String, color: u32) -> Div {
    col()
        .flex_1()
        .gap(px(3.))
        .child(label(title, 11., theme_muted()))
        .child(label(value, 17., color).font_weight(Weight::SEMIBOLD))
}
fn context_tint(fraction: f32) -> u32 {
    if fraction >= 0.9 {
        theme_palette().swatches[4]
    } else if fraction >= 0.7 {
        AMBER
    } else {
        theme_accent()
    }
}
fn tool_name(i: usize) -> &'static str {
    if i == 0 { "Codex" } else { TOOLS[i].1 }
}
fn dot(tint: u32) -> Div {
    div().flex_none().size(px(6.)).rounded_full().bg(rgb(tint))
}
fn context_ring(fraction: f32) -> impl IntoElement {
    let ink = context_tint(fraction);
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            let start = -std::f32::consts::FRAC_PI_2;
            for (portion, color) in [(1., theme_edge()), (fraction.clamp(0., 1.), ink)] {
                if portion == 0. {
                    continue;
                }
                let mut arc = gpui::PathBuilder::stroke(px(2.));
                let steps = (48. * portion).ceil() as usize;
                for i in 0..=steps {
                    let t = start + std::f32::consts::TAU * portion * i as f32 / steps as f32;
                    let v = center + point(px(7. * t.cos()), px(7. * t.sin()));
                    if i == 0 {
                        arc.move_to(v);
                    } else {
                        arc.line_to(v);
                    }
                }
                if let Ok(path) = arc.build() {
                    w.paint_path(path, rgb(color));
                }
            }
        },
    )
    .size(px(16.))
    .flex_none()
}
fn split_rule() -> Div {
    div()
        .flex_none()
        .w(px(1.))
        .h(px(15.))
        .bg(preferences::surface_ink(theme_muted(), 0.24))
}
impl NullwaveApp {
    pub(super) fn more_actions(&self, w: &Window, cx: &mut Context<Self>) {
        let owner = self.active_owner();
        let mut items = vec![];
        if owner.is_some() {
            items.extend([
                ("提示词足迹  ⌘D", Panel::Prompts),
                ("交接会话", Panel::Handoff),
            ]);
        }
        items.push(("设置…  ⌘,", Panel::Settings));
        self.popup_options(
            w,
            cx,
            usize::MAX,
            items.iter().map(|p| p.0.to_string()).collect(),
            move |app, i, cx| {
                if app.active_owner() == owner {
                    app.act(Action::Panel(items[i].1), cx);
                }
            },
        );
    }

    pub(super) fn session_badge(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let slot = self.project().and_then(Project::active).unwrap();
        let (tool, source) = slot.tool();
        let usage = slot.metrics();
        let state = slot.activity();
        let tint = match state {
            activity::Activity::Ready | activity::Activity::Completed => {
                theme_palette().swatches[2]
            }
            _ => state.color(),
        };
        let fraction = usage.fraction();
        let open = self.panel == Some(Panel::SessionUsage);
        let mut badge = button("会话用量明细", Action::Panel(Panel::SessionUsage), cx)
            .rounded_full()
            .bg(preferences::surface_ink(theme_raised(), 0.84))
            .border_1()
            .border_color(rgb(if open { theme_accent() } else { theme_edge() }))
            .h(px(30.))
            .max_w(px(width))
            .overflow_hidden()
            .px(px(12.))
            .gap(px(6.))
            .child(
                row()
                    .justify_center()
                    .w(px(12.))
                    .flex_none()
                    .when(state != activity::Activity::Running, |d| d.child(dot(tint)))
                    .when(state == activity::Activity::Running, |d| {
                        d.child(self.art.running_mark(tint, 12., window))
                    }),
            )
            .child(
                self.art
                    .element(Art::Tool(tool, theme_accent()), 15., 15., window),
            )
            .child(
                label(
                    usage.model.unwrap_or_else(|| source.to_owned()),
                    13.,
                    theme_text(),
                )
                .font_weight(Weight::BOLD)
                .max_w(px(if usage.total.is_some() { 135. } else { 165. }))
                .min_w_0(),
            );
        if let Some(effort) = usage.effort {
            badge = badge.child(
                label(effort.to_uppercase(), 9., theme_accent())
                    .font_weight(Weight::BOLD)
                    .px(px(4.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(preferences::surface_ink(theme_accent(), 0.48)),
            );
        }
        if let Some(total) = usage.total {
            let prefix = if usage.estimated { "~" } else { "" };
            badge = badge.child(split_rule()).child(
                label(
                    format!("# {prefix}{}", compact_tokens(total)),
                    11.,
                    theme_text(),
                )
                .font_family(MONO)
                .flex_none(),
            );
        }
        if let Some(f) = fraction {
            badge = badge.child(split_rule()).child(context_ring(f)).child(
                label(format!("{:.0}%", f * 100.), 11., context_tint(f))
                    .font_family(MONO)
                    .flex_none(),
            );
        }
        badge
    }
    pub(super) fn session_usage_view(
        &mut self,
        w: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(p) = self.project() else {
            return div();
        };
        let Some(slot) = p.active() else { return div() };
        let (tool, source) = slot.tool();
        let native = matches!(&slot.kind,Kind::Chat(c) if c.agent==schedule::Agent::Codex);
        let usage = slot.metrics();
        let state = slot.activity();
        let folder = slot
            .execution_root
            .as_ref()
            .unwrap_or(&p.root)
            .display()
            .to_string();
        let prompts = slot.prompt_count();
        let title = usage.model.as_deref().unwrap_or(source).to_owned();
        let shows_context = native || usage.window.is_some() || usage.used().is_some();
        let mut card = col()
            .absolute()
            .occlude()
            .top(px(45.))
            .left(px((w - 364.) / 2.))
            .w(px(364.))
            .bg(rgb(theme_panel()))
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(theme_edge()))
            .shadow_lg()
            .child(
                row()
                    .px(px(18.))
                    .gap(px(10.))
                    .h(px(68.))
                    .child(
                        row()
                            .size(px(32.))
                            .justify_center()
                            .rounded(px(9.))
                            .bg(preferences::surface_ink(theme_accent(), 0.07))
                            .child(self.art.element(
                                Art::Tool(tool, theme_accent()),
                                20.,
                                20.,
                                window,
                            )),
                    )
                    .child(
                        col()
                            .gap(px(4.))
                            .flex_1()
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(
                                        label(title, 15., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .when_some(usage.effort.as_ref(), |d, s| {
                                        d.child(
                                            label(s.to_uppercase(), 11., theme_accent())
                                                .font_weight(Weight::BOLD),
                                        )
                                    }),
                            )
                            .child(label(usage.elapsed(source), 12., theme_muted())),
                    )
                    .child(dot(state.color()))
                    .child(label(state.label(), 12., state.color()).font_weight(Weight::SEMIBOLD)),
            )
            .child(rule());
        if native || usage.total.is_some() {
            let total = short(usage.total);
            card = card
                .child(
                    row()
                        .h(px(76.))
                        .px(px(18.))
                        .gap(px(16.))
                        .child(
                            col()
                                .flex_1()
                                .gap(px(3.))
                                .child(label("会话 Tokens", 11., theme_muted()))
                                .child(
                                    label(
                                        if usage.estimated && usage.total.is_some() {
                                            format!("~{total}")
                                        } else {
                                            total
                                        },
                                        23.,
                                        theme_text(),
                                    )
                                    .font_weight(Weight::SEMIBOLD),
                                )
                                .child(
                                    div()
                                        .w(px(20.))
                                        .h(px(2.))
                                        .bg(preferences::surface_ink(theme_accent(), 0.48)),
                                ),
                        )
                        .child(split_rule().h(px(40.)))
                        .child(
                            col()
                                .flex_1()
                                .gap(px(4.))
                                .child(label("当前模型", 11., theme_muted()))
                                .child(
                                    label(
                                        usage.model.clone().unwrap_or_else(|| "—".into()),
                                        13.,
                                        theme_text(),
                                    )
                                    .font_weight(Weight::SEMIBOLD),
                                ),
                        ),
                )
                .child(rule());
        }
        if !native {
            card = card
                .child(
                    row()
                        .h(px(34.))
                        .px(px(18.))
                        .gap(px(8.))
                        .child(self.symbol("folder", 12, theme_muted(), 15., window))
                        .child(label(folder, 12., theme_muted())),
                )
                .child(rule());
        }
        let handoff = || {
            button("交接", Action::Panel(Panel::Handoff), cx)
                .px(px(6.))
                .h(px(19.))
                .rounded(px(5.))
                .border_1()
                .border_color(preferences::surface_ink(theme_accent(), 0.42))
                .bg(preferences::surface_ink(theme_accent(), 0.10))
                .child(label("交接", 10., theme_text()))
        };
        let mut metrics = row().px(px(18.)).h(px(59.));
        if native || usage.hit().is_some() {
            metrics = metrics.child(metric(
                "缓存比",
                usage.hit().map_or_else(|| "—".into(), |n| format!("{n}%")),
                theme_palette().swatches[2],
            ));
        }
        let prompt = if tool == 2 {
            "输入记录  ›"
        } else {
            "提示词  ›"
        };
        metrics = metrics.child(
            button(prompt, Action::Panel(Panel::Prompts), cx)
                .flex_1()
                .child(metric(
                    prompt,
                    format!("{prompts} 条"),
                    theme_palette().swatches[0],
                )),
        );
        if native || usage.window.is_some() {
            metrics = metrics.child(metric("模型窗口", short(usage.window), theme_accent()));
        }
        if !shows_context {
            metrics = metrics.child(handoff());
        }
        card = card.child(metrics);
        if shows_context {
            let mut caption = row()
                .gap(px(6.))
                .child(label("上下文", 12., theme_muted()))
                .child(handoff());
            let used = usage.used();
            let context = match (used, usage.window) {
                (Some(a), Some(b)) => format!("{} / {}", compact_tokens(a), compact_tokens(b)),
                (None, Some(b)) => format!("上限 {}", compact_tokens(b)),
                (Some(a), _) => compact_tokens(a),
                _ => String::new(),
            };
            caption = caption
                .child(label(context, 12., theme_text()))
                .child(div().flex_1());
            if let Some((used, limit)) = used.zip(usage.window) {
                caption = caption.child(label(
                    format!("余 {}", compact_tokens(limit.saturating_sub(used))),
                    12.,
                    theme_palette().swatches[2],
                ));
            }
            if let Some(f) = usage.fraction() {
                caption = caption.child(label(format!("{:.0}%", f * 100.), 12., context_tint(f)));
            }
            card = card.child(rule()).child(
                col()
                    .px(px(18.))
                    .justify_center()
                    .h(px(57.))
                    .gap(px(8.))
                    .child(caption)
                    .when_some(usage.fraction(), |d, f| {
                        d.child(
                            div().h(px(5.)).rounded_full().bg(rgb(theme_edge())).child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(context_tint(f)))
                                    .w(gpui::relative(f)),
                            ),
                        )
                    }),
            );
        }
        if tool == 0 || usage.last.is_some() {
            let last = usage.last.as_ref();
            let read = last.and_then(|l| l.cached).and_then(|v| v.try_into().ok());
            let output = last.and_then(|l| l.output).and_then(|v| v.try_into().ok());
            card = card.child(rule()).child(
                row()
                    .px(px(18.))
                    .gap(px(9.))
                    .h(px(45.))
                    .when(native || read.is_some(), |d| {
                        d.child(label(
                            format!("读缓存  {}", short(read)),
                            12.,
                            theme_muted(),
                        ))
                    })
                    .when(native || output.is_some(), |d| {
                        d.child(label(
                            format!("输出  {}", short(output)),
                            12.,
                            theme_muted(),
                        ))
                    })
                    .child(div().flex_1())
                    .when(tool == 0, |d| {
                        d.child(
                            button("查看用量", Action::Panel(Panel::Usage), cx)
                                .child(self.symbol("arrow.right", 11, theme_accent(), 13., window))
                                .child(label("打开 Dashboard", 12., theme_accent())),
                        )
                    }),
            );
        }
        card
    }

    pub(super) fn handoff_view(
        &mut self,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let width = 570f32.min(w - 40.);
        let height = 450f32.min(h - 40.);
        let name = self
            .project()
            .and_then(|p| Some(format!("{}  ·  {}", p.active()?.label(), p.name)))
            .unwrap_or_default();
        let tool = self.handoff.tool;
        let tools = self.handoff_tools();
        let enabled = tools.contains(&tool)
            && self.tools[tool].is_some()
            && !self.handoff.brief.trim().is_empty();
        let picker = if tools.is_empty() {
            "没有显示中的 Agent".into()
        } else {
            format!(
                "{}{}  ⌄",
                tool_name(tool),
                if self.tools[tool].is_some() {
                    ""
                } else {
                    " · 未安装"
                }
            )
        };
        at((w - width) / 2., (h - height) / 2.)
            .flex()
            .flex_col()
            .occlude()
            .w(px(width))
            .h(px(height))
            .p(px(18.))
            .gap(px(13.))
            .rounded(px(12.))
            .bg(rgb(theme_raised()))
            .text_color(rgb(theme_text()))
            .border_1()
            .border_color(theme_highlight(36))
            .child(
                row()
                    .gap(px(7.))
                    .child(self.symbol("arrow.turn.down.right", 13, theme_text(), 17., window))
                    .child(label("交接至新会话", 14., theme_text()).font_weight(Weight::BOLD))
                    .child(div().flex_1())
                    .child(
                        button("关闭交接", Action::Panel(Panel::Handoff), cx)
                            .size(px(19.))
                            .child("×"),
                    ),
            )
            .child(label(name, 13., theme_muted()).line_height(px(15.)))
            .child(
                row().gap(px(14.)).child("接手工具").child(
                    action("recipient", "选择接手工具", cx, move |app, w, cx| {
                        if tools.is_empty() {
                            return;
                        }
                        let names = tools
                            .iter()
                            .map(|&i| {
                                format!(
                                    "{}{}",
                                    tool_name(i),
                                    if app.tools[i].is_some() {
                                        ""
                                    } else {
                                        " · 未安装"
                                    }
                                )
                            })
                            .collect();
                        let index = tools.iter().position(|&i| i == tool).unwrap_or_default();
                        let ids = tools.clone();
                        let owner = app.active_owner();
                        app.popup_options(w, cx, index, names, move |app, i, _| {
                            if app.active_owner() == owner
                                && app.panel == Some(Panel::Handoff)
                                && app.tools[ids[i]].is_some()
                            {
                                app.handoff.tool = ids[i];
                                app.handoff.problem.clear();
                            }
                        })
                    })
                    .bg(theme_highlight(36))
                    .w(px(162.))
                    .h(px(24.))
                    .child(picker),
                ),
            )
            .child(label("交接内容", 13., theme_text()).font_weight(Weight::MEDIUM))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .p(px(8.))
                    .bg(rgb(theme_base()))
                    .text_size(px(12.))
                    .line_height(px(15.))
                    .font_family(MONO)
                    .rounded(px(6.))
                    .child(self.input(Field::Handoff, "交接内容", cx)),
            )
            .child(
                row()
                    .gap(px(10.))
                    .child(label(self.handoff.problem.clone(), 11., AMBER).flex_1())
                    .child(
                        button("取消", Action::Panel(Panel::Handoff), cx)
                            .px(px(12.))
                            .h(px(24.))
                            .bg(theme_highlight(36))
                            .child("取消"),
                    )
                    .child(
                        action("send-handoff", "创建并交接", cx, move |app, _, cx| {
                            if enabled {
                                app.submit_handoff(cx)
                            }
                        })
                        .w(px(89.))
                        .h(px(24.))
                        .child(label("创建并交接", 11., theme_base()))
                        .bg(rgb(theme_accent()))
                        .when(!enabled, |d| d.opacity(0.45)),
                    ),
            )
    }
}

fn source_row(
    item: &Reference,
    i: usize,
    compact: bool,
    art: &mut Artwork,
    window: &mut Window,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    let target = item.clone();
    let address = item.detail.clone();
    let mut description =
        col()
            .flex_1()
            .gap(px(3.))
            .child(
                label(item.title.clone(), 13., theme_text()).font_weight(if compact {
                    Weight::NORMAL
                } else {
                    Weight::MEDIUM
                }),
            );
    if !compact && !item.detail.is_empty() {
        description = description.child(label(item.detail.clone(), 12., theme_muted()));
    }
    let icon = match &item.target {
        Target::File(path, _) => art
            .element(browser::file_icon(path), 18., 18., window)
            .into_any_element(),
        Target::Web(_) => art
            .element(Art::Symbol("globe", 13, theme_accent()), 18., 18., window)
            .into_any_element(),
        Target::Image(image) => gpui::img(image.preview.clone())
            .size(px(18.))
            .object_fit(gpui::ObjectFit::Contain)
            .into_any_element(),
    };
    action(
        (
            if compact {
                "recent-source"
            } else {
                "all-sources"
            },
            i,
        ),
        item.title.clone(),
        cx,
        move |app, _, cx| app.open_reference(target.clone(), cx),
    )
    .w_full()
    .flex_col()
    .items_start()
    .flex_none()
    .gap(px(11.))
    .px(px(7.))
    .py(px(if compact { 5. } else { 14. }))
    .child(row().gap(px(9.)).w_full().child(icon).child(description))
    .when(!compact, |d| {
        d.child(label("已附加到对话", 12., theme_muted()).pl(px(27.)))
    })
    .when(!address.is_empty(), |d| {
        d.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |app, _, w, cx| {
                let text = address.clone();
                app.popup_options(
                    w,
                    cx,
                    usize::MAX,
                    vec!["复制地址".into()],
                    move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text)),
                );
                cx.stop_propagation();
            }),
        )
    })
}

impl NullwaveApp {
    fn sources_view(&mut self, compact: bool, window: &mut Window, cx: &Context<Self>) -> Div {
        let rows = self.project().and_then(|p| p.inspector.sources.clone());
        let Some(items) = rows.as_ref().filter(|r| !r.is_empty()) else {
            return col()
                .p(px(7.))
                .justify_center()
                .when(compact, |d| d.h(px(30.)))
                .when(!compact, |d| d.flex_1().items_center())
                .child(label(
                    if rows.is_none() {
                        "正在读取来源…"
                    } else {
                        "暂无来源"
                    },
                    12.,
                    theme_muted(),
                ));
        };
        if compact {
            return col().gap(px(1.)).children(
                items
                    .iter()
                    .take(3)
                    .enumerate()
                    .map(|(i, r)| source_row(r, i, true, &mut self.art, window, cx)),
            );
        }
        let items = items.clone();
        col().flex_1().p(px(7.)).child(
            uniform_list(
                "conversation-sources",
                items.len(),
                cx.processor(move |app, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|i| {
                            div()
                                .border_b_1()
                                .border_color(rgb(theme_edge()))
                                .child(source_row(&items[i], i, false, &mut app.art, window, cx))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full(),
        )
    }
    pub(super) fn summary_view(&mut self, h: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let Some(p) = self.project() else {
            return div();
        };
        let owner = self.active_owner();
        let state = &p.inspector;
        let can_add = p
            .chat()
            .is_some_and(|c| c.agent == schedule::Agent::Codex && c.writable());
        let mut name = state
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if !state.branch.is_empty() {
            name.push_str(" · ");
            name.push_str(&state.branch);
        }
        let stats = state.changes.clone();
        let changes = match stats {
            Some(Ok((n, _, _))) => format!("{n} 个文件"),
            Some(Err(_)) => "Git 不可用".into(),
            None => "正在读取…".into(),
        };
        let mut branch = row()
            .gap(px(7.))
            .h(px(26.))
            .w_full()
            .child(self.art.element(
                Art::Symbol("arrow.triangle.branch", 12, theme_text()),
                18.,
                18.,
                window,
            ))
            .child(label(name, 13., theme_text()).flex_1());
        if let Some(Ok((_, a, d))) = stats {
            branch = branch
                .child(label(format!("+{a}"), 13., theme_palette().swatches[2]))
                .child(label(format!("-{d}"), 13., theme_palette().swatches[4]));
        }
        let header = action(
            "summary-changes",
            "在文件中查看 Git 改动",
            cx,
            move |app, w, cx| {
                if app.active_owner() != owner {
                    return;
                }
                app.panel = None;
                app.panel_revision.cancel();
                if let Some(p) = app.project_mut() {
                    if p.inspector.root != p.root {
                        app.notice = "此会话使用独立工作树，请在该工作树中查看改动".into();
                        return;
                    }
                    p.files = true;
                    p.browser.collapsed = false;
                    let action = Pending::List(Source::Changes);
                    if !app.request_file_action(action.clone(), w, cx) {
                        app.perform_pending(action, w, cx);
                    }
                }
            },
        )
        .flex_col()
        .w_full()
        .gap(px(7.))
        .p(px(7.))
        .flex_none()
        .child(
            row()
                .w_full()
                .justify_between()
                .child(label("变更", 12., theme_muted()))
                .child(label(changes, 12., theme_muted())),
        )
        .child(branch);
        let mut line = row()
            .h(px(24.))
            .mt(px(5.))
            .pl(px(7.))
            .justify_between()
            .child(label("来源", 12., theme_muted()));
        if can_add {
            line = line.child(
                action("summary-add", "添加文件或图片", cx, |a, _, cx| {
                    a.choose_sources(cx)
                })
                .size(px(24.))
                .child(self.symbol("plus", 12, theme_muted(), 14., window)),
            );
        }
        col()
            .absolute()
            .right(px(8.))
            .top(px(40.))
            .w(px(308.))
            .max_h(px(h - 46.))
            .occlude()
            .p(px(11.))
            .gap(px(4.))
            .rounded(px(13.))
            .bg(rgb(theme_panel()))
            .shadow_lg()
            .border_1()
            .border_color(rgb(theme_edge()))
            .child(header)
            .child(div().h(px(1.)).mx(px(7.)).bg(rgb(theme_edge())))
            .child(line)
            .child(self.sources_view(true, window, cx))
            .child(
                action("summary-sources", "查看全部来源", cx, |a, _, cx| {
                    a.show_sources(cx)
                })
                .h(px(28.))
                .gap(px(9.))
                .px(px(7.))
                .child(self.symbol("link", 13, theme_muted(), 18., window))
                .child(label("查看全部", 13., theme_muted()).flex_1())
                .child(self.symbol(
                    "chevron.right",
                    10,
                    theme_muted(),
                    12.,
                    window,
                )),
            )
    }
    pub(super) fn inspector_view(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        let state = &self.projects[self.current.unwrap()].inspector;
        let mut tabs = row()
            .h(px(37.))
            .flex_none()
            .gap(px(3.))
            .px(px(4.))
            .border_b_1()
            .border_color(rgb(theme_edge()));
        let mut titles = vec![];
        if state.sources_open {
            titles.push((false, "来源".to_owned()));
        }
        if let Some(tab) = &state.preview {
            titles.push((true, tab.reference.title.clone()));
        }
        for (preview, title) in titles {
            let selected = state.show_preview == preview;
            tabs = tabs.child(
                row()
                    .rounded(px(6.))
                    .h(px(28.))
                    .gap(px(1.))
                    .when(selected, |d| {
                        d.bg(rgb(theme_raised()))
                            .border_b_2()
                            .border_color(rgb(theme_accent()))
                    })
                    .child(
                        action(
                            ("inspector-tab", preview as usize),
                            title.clone(),
                            cx,
                            move |app, _, _| {
                                if let Some(p) = app.project_mut() {
                                    p.inspector.show_preview = preview;
                                }
                            },
                        )
                        .aria_selected(selected)
                        .on_drag(InspectorTabDrag, {
                            let title = title.clone();
                            move |_, _, _, cx| cx.new(|_| InspectorTabGhost(title.clone()))
                        })
                        .pl(px(8.))
                        .pr(px(3.))
                        .gap(px(6.))
                        .max_w(px(174.))
                        .h_full()
                        .child(self.art.element(
                            Art::Symbol(
                                if preview { "doc.text" } else { "link" },
                                11,
                                theme_muted(),
                            ),
                            14.,
                            14.,
                            window,
                        ))
                        .child(label(
                            title.clone(),
                            12.,
                            if selected {
                                theme_text()
                            } else {
                                theme_muted()
                            },
                        )),
                    )
                    .child(
                        action(
                            ("close-inspector-tab", preview as usize),
                            format!("关闭 {title}"),
                            cx,
                            move |app, _, _| {
                                if let Some(p) = app.project_mut() {
                                    p.inspector.close(preview);
                                }
                            },
                        )
                        .flex_none()
                        .w(px(20.))
                        .h(px(24.))
                        .child("×"),
                    ),
            );
        }
        let mut body = col()
            .flex_none()
            .overflow_hidden()
            .bg(rgb(theme_panel()))
            .child(tabs);
        if !state.show_preview {
            return body.child(self.sources_view(false, window, cx));
        }
        let Some(tab) = &state.preview else {
            return body;
        };
        let Target::File(path, line) = &tab.reference.target else {
            return body;
        };
        let path = path.clone();
        let selected = *line;
        let copy = tab.reference.detail.clone();
        let mut bar = row()
            .h(px(37.))
            .px(px(9.))
            .gap(px(6.))
            .flex_none()
            .child(label(tab.reference.title.clone(), 12., theme_text()).flex_1());
        bar = bar.child(chip("复制路径", cx, move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
        }));
        if self.project().is_some_and(|p| p.root == state.root) {
            bar = bar.child(chip("在文件中打开", cx, move |app, w, cx| {
                let request = Pending::Link(path.clone(), selected, None);
                if let Some(p) = app.project_mut() {
                    p.files = true;
                }
                if !app.request_file_action(request.clone(), w, cx) {
                    app.perform_pending(request, w, cx);
                }
            }));
        }
        body = body.child(bar);
        let Some(doc) = tab.document.clone() else {
            return body.child(
                label(
                    tab.problem.clone().unwrap_or_else(|| "正在读取…".into()),
                    12.,
                    theme_muted(),
                )
                .p(px(12.)),
            );
        };
        body = body.bg(rgb(theme_base()));
        if let Some(image) = &doc.image {
            return body.child(
                gpui::img(image.clone())
                    .flex_1()
                    .w_full()
                    .object_fit(gpui::ObjectFit::Contain),
            );
        }
        if let (Some(data), Some(state)) = (doc.reading.clone(), tab.reading.clone()) {
            let reader = reading::Reader {
                selection: None,
                data,
                app: cx.weak_entity(),
                style: self.typography.clone(),
                size: self.font_size,
                wrap: true,
                file: true,
                inspector: true,
                hit: None,
            };
            return body.child(
                gpui::list(
                    state,
                    cx.processor(move |app, i, _, cx| reader.row(i, app, cx).into_any_element()),
                )
                .flex_1()
                .w_full(),
            );
        }
        let font = self.typography.family();
        let size = self.font_size;
        let height = self.typography.line(size);
        let indent = " ".repeat(self.tab_size);
        body.child(
            uniform_list(
                "inspected-code",
                doc.starts.len(),
                cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
                    range
                        .map(|i| {
                            row()
                                .h(px(height))
                                .gap(px(8.))
                                .font_family(font.clone())
                                .text_size(px(size))
                                .line_height(px(height))
                                .when(selected == Some(i + 1), |d| {
                                    d.bg(preferences::surface_ink(theme_accent(), 0.12))
                                })
                                .child(
                                    label((i + 1).to_string(), size * 0.78, theme_muted())
                                        .w(px(42.))
                                        .text_right()
                                        .flex_none(),
                                )
                                .child(div().whitespace_nowrap().child(reading::source_line(
                                    doc.line(i),
                                    doc.starts[i],
                                    &indent,
                                    &doc.syntax,
                                    None,
                                )))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&tab.scroll)
            .flex_1()
            .w_full()
            .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained),
        )
    }
}
