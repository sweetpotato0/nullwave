use super::*;
use crate::app::{
    activity::{Activity, Counts},
    new_project::Start,
};
use crate::quartz::artwork::Artwork;

enum Channel<'a> {
    Live(&'a Slot, bool),
    Saved(&'a History),
}

pub(super) fn relative_time(row: &History) -> String {
    let Some(date) = row.metadata.get("updatedAt").and_then(Value::as_f64) else {
        return String::new();
    };
    let elapsed = (jiff::Timestamp::now().as_second() as f64 - 978_307_200. - date).max(0.) as u64;
    match elapsed {
        0..60 => "刚刚".into(),
        60..3600 => format!("{} 分钟前", elapsed / 60),
        3600..86400 => format!("{} 小时前", elapsed / 3600),
        86400..172800 => "昨天".into(),
        172800..604800 => format!("{} 天前", elapsed / 86400),
        604800..2592000 => format!("{} 周前", elapsed / 604800),
        2592000..31536000 => format!("{} 个月前", elapsed / 2592000),
        _ => format!("{} 年前", elapsed / 31536000),
    }
}

fn preview(channel: &Channel, color: u32, font: &typography::Typography, points: f32) -> Div {
    let mut header = row().h(px(10.)).gap(px(5.));
    for tint in [theme_palette().swatches[4], AMBER, color] {
        header = header.child(div().rounded_full().size(px(6.)).bg(rgb(tint)));
    }
    let header = header.child(
        label("SESSION PREVIEW", 8., theme_muted())
            .font_family(MONO)
            .font_weight(Weight::SEMIBOLD),
    );
    let size = (points * 0.64).clamp(10., 12.);
    let (selected, live) = match channel {
        Channel::Live(_, selected) => (*selected, true),
        Channel::Saved(_) => (false, false),
    };
    let mut body = col()
        .w_full()
        .h(px(168.))
        .gap(px(4.))
        .font_family(font.family())
        .overflow_hidden();
    match channel {
        Channel::Saved(item) => {
            let model = item
                .metadata
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("Codex");
            body = body
                .child(label(item.title.clone(), size, theme_text()).font_weight(Weight::SEMIBOLD))
                .child(label(model.to_owned(), size, color))
                .child(label(
                    "历史会话 · 点击打开完整记录",
                    size * 0.88,
                    theme_muted(),
                ));
        }
        Channel::Live(slot, _) => {
            let tool = match &slot.kind {
                Kind::Chat(c) if !c.messages.is_empty() => {
                    for (i, (role, text)) in c.messages.iter().enumerate().rev().take(5).rev() {
                        let user = role == "你";
                        let mut contents = col().flex_1().gap(px(4.));
                        if let Some(parts) = c.source_parts.get(&i).filter(|p| !p.images.is_empty())
                        {
                            contents = contents.child(
                                row().h(px(54.)).gap(px(5.)).overflow_hidden().children(
                                    parts.images.iter().take(4).map(|image| {
                                        let (w, h) = image.dimensions;
                                        gpui::img(image.preview.clone())
                                            .flex_none()
                                            .rounded(px(9.))
                                            .h(px(54.))
                                            .w(px(54. * (w as f32 / h as f32).clamp(0.55, 3.)))
                                            .object_fit(gpui::ObjectFit::Cover)
                                    }),
                                ),
                            );
                        }
                        body = body.child(
                            row()
                                .flex_none()
                                .gap(px(7.))
                                .px(px(if user { 12. } else { 2. }))
                                .py(px(if user { 6. } else { 1. }))
                                .when(user, |d| {
                                    d.rounded(px(9.))
                                        .bg(rgb(theme_raised()))
                                        .border_1()
                                        .border_color(rgba((theme_accent() << 8) | 80))
                                })
                                .child(label(if user { "›" } else { "•" }, size, theme_accent()))
                                .child(
                                    contents
                                        .min_w_0()
                                        .flex_1()
                                        .text_size(px(size))
                                        .line_height(px(font.line(size)))
                                        .line_clamp(3)
                                        .child(text.chars().take(1400).collect::<String>()),
                                ),
                        );
                    }
                    None
                }
                Kind::Chat(c) => Some(c.agent.title()),
                Kind::Cli(index, t) => {
                    let text = t.as_ref().map(|t| t.contents()).unwrap_or_default();
                    let lines: Vec<_> = text
                        .lines()
                        .rev()
                        .filter(|s| !s.trim().is_empty())
                        .take(8)
                        .collect();
                    for (i, s) in lines.iter().enumerate().rev() {
                        body = body.child(label(
                            s.trim().chars().take(375).collect::<String>(),
                            size,
                            if i == 0 { color } else { theme_text() },
                        ));
                    }
                    lines.is_empty().then_some(TOOLS[*index].1)
                }
            };
            if let Some(tool) = tool {
                body = body
                    .child(label(tool, size, color).font_weight(Weight::SEMIBOLD))
                    .child(label("等待第一条消息…", size, theme_muted()));
            }
        }
    }
    col()
        .flex_none()
        .w_full()
        .gap(px(7.))
        .p(px(11.))
        .rounded(px(11.))
        .border_1()
        .border_color(preferences::surface_ink(theme_edge(), 0.82))
        .bg(rgb(if !live {
            theme_panel()
        } else if selected {
            blend(theme_panel(), color, 0.015)
        } else {
            blend(theme_panel(), color, 0.004)
        }))
        .child(header)
        .child(body)
}

fn overview_card(
    channel: Channel,
    project: Uuid,
    art: &mut Artwork,
    font: &typography::Typography,
    points: f32,
    window: &mut Window,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    let (title, tool, status, footer, id, selected) = match &channel {
        Channel::Live(slot, active) => {
            let (tool, model) = match &slot.kind {
                Kind::Chat(c) => (
                    if c.agent == schedule::Agent::Claude {
                        Start::Terminal(1)
                    } else {
                        Start::Workbench
                    },
                    c.reported_model
                        .clone()
                        .or_else(|| c.model.clone())
                        .unwrap_or_default(),
                ),
                Kind::Cli(i, _) => (Start::Terminal(*i), String::new()),
            };
            (
                slot.label().chars().take(256).collect::<String>(),
                tool,
                slot.activity(),
                model,
                slot.id.to_string(),
                *active,
            )
        }
        Channel::Saved(h) => (
            h.title.clone(),
            Start::Workbench,
            Activity::Dormant,
            relative_time(h),
            h.id.clone(),
            false,
        ),
    };
    let live = matches!(channel, Channel::Live(..));
    let tint = status.color();
    let icon = if live {
        Art::Tool(tool.index(), tool.tint())
    } else {
        Art::Symbol("clock.arrow.circlepath", 16, theme_muted())
    };
    let mut head = row()
        .w_full()
        .h(px(22.))
        .flex_none()
        .gap(px(9.))
        .child(art.element(icon, 22., 22., window))
        .child(
            label(title.clone(), 14., theme_text())
                .flex_1()
                .font_weight(Weight::SEMIBOLD),
        );
    if tool.index() == 0 {
        let symbol = if tool == Start::Workbench {
            "rectangle.split.2x1"
        } else {
            "terminal"
        };
        head = head
            .child(art.element(Art::Symbol(symbol, 10, tool.tint()), 12., 12., window))
            .child(
                label(tool.title(), 10., tool.tint())
                    .font_family(MONO)
                    .font_weight(Weight::SEMIBOLD),
            );
    }
    head = head.child(art.element(
        Art::Symbol("arrow.up.right", 10, theme_muted()),
        11.,
        11.,
        window,
    ));
    let preview = preview(&channel, tint, font, points);
    let state = if live { status.label() } else { "历史会话" };
    let slot_id = match channel {
        Channel::Live(s, _) => Some(s.id),
        _ => None,
    };
    action_base(
        format!("overview-{project}-{live}-{id}"),
        format!("打开会话 {title}，{state}"),
        cx,
        move |app, _, cx| {
            let Some(i) = app.projects.iter().position(|p| p.instance == project) else {
                return;
            };
            if let Some(slot) = slot_id {
                if app.projects[i].slot(slot).is_some() {
                    app.open_slot(i, slot, cx);
                }
            } else if let Some(j) = app.projects[i].history.iter().position(|h| h.id == id) {
                app.resume(i, j, cx);
            }
        },
    )
    .aria_selected(selected)
    .relative()
    .justify_start()
    .items_start()
    .flex_col()
    .flex_1()
    .h(px(317.))
    .p(px(15.))
    .gap(px(13.))
    .rounded_tl(px(19.))
    .rounded_bl(px(13.))
    .rounded_tr(px(16.))
    .rounded_br(px(22.))
    .bg(rgb(theme_panel()))
    .border_1()
    .border_color(rgb(if selected { tint } else { theme_edge() }))
    .shadow(vec![
        gpui::BoxShadow::new(
            px(0.),
            px(5.),
            preferences::surface_ink(tint, if selected { 0.12 } else { 0.04 }).into(),
        )
        .blur_radius(px(7.)),
    ])
    .hover(|style| {
        style
            .border_color(preferences::surface_ink(tint, 0.62))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(5.), preferences::surface_ink(tint, 0.20).into())
                    .blur_radius(px(14.)),
            ])
    })
    .when(selected || status == Activity::Running, |d| {
        d.child(
            div()
                .absolute()
                .inset(px(-5.))
                .rounded(px(20.))
                .border_1()
                .border_color(rgba((tint << 8) | 60)),
        )
    })
    .child(head)
    .child(preview)
    .child(div().flex_1().min_h(px(3.)))
    .child(
        row()
            .w_full()
            .flex_none()
            .gap(px(7.))
            .font_family(MONO)
            .when(live, |d| {
                d.child(
                    row()
                        .size(px(12.))
                        .justify_center()
                        .when(status == Activity::Running, |v| {
                            v.child(art.element(
                                Art::Symbol("arrow.triangle.2.circlepath", 11, tint),
                                12.,
                                12.,
                                window,
                            ))
                        })
                        .when(status != Activity::Running, |v| {
                            v.child(div().size(px(5.)).rounded_full().bg(rgb(tint)))
                        }),
                )
            })
            .child(label(state, 10., tint))
            .child(div().flex_1())
            .child(label(footer, 10., theme_muted())),
    )
}

impl NullwaveApp {
    pub(super) fn overview_page(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let Counts {
            all,
            running,
            approvals,
            responses,
            done,
        } = Counts::for_projects(&self.projects);
        let cards = [
            (
                OverviewFilter::All,
                "全部",
                all,
                "全部会话与历史",
                "square.grid.2x2",
                theme_accent(),
            ),
            (
                OverviewFilter::Running,
                "运行中",
                running,
                "实时执行中",
                "waveform.path",
                theme_palette().swatches[2],
            ),
            (
                OverviewFilter::Waiting,
                "待处理",
                approvals + responses,
                "待确认或待回答",
                "hand.raised",
                AMBER,
            ),
            (
                OverviewFilter::Done,
                "已完成",
                done,
                "已完成与历史会话",
                "checkmark.circle",
                theme_muted(),
            ),
        ];
        let columns = ((width / 420.) as usize).clamp(1, 4);
        let card_width = ((width - 44. - 16. * (columns - 1) as f32) / columns as f32).max(1.);
        let mut any_visible = false;
        let mut page = col()
            .w_full()
            .flex_none()
            .gap(px(18.))
            .px(px(21.))
            .py(px(19.));
        page = page.child(
            row()
                .items_end()
                .h(px(33.))
                .flex_none()
                .mb(px(-4.))
                .gap(px(9.))
                .child(label("会话总览", 28., theme_text()).font_weight(Weight::BOLD))
                .child(label(all.to_string(), 17., theme_accent()).font_family(MONO)),
        );
        let mut filters = row()
            .w_full()
            .id("overview-filters")
            .overflow_x_scroll()
            .gap(px(10.));
        for (filter_index, (filter, title, count, detail, icon, tint)) in
            cards.into_iter().enumerate()
        {
            let selected = self.overview_filter == filter;
            filters = filters.child(
                action(
                    ("overview-filter", filter_index),
                    title,
                    cx,
                    move |app, _, cx| {
                        app.overview_filter = filter;
                        app.overview_scroll.set_offset(Default::default());
                        cx.notify();
                    },
                )
                .aria_selected(selected)
                .flex_1()
                .flex_col()
                .items_start()
                .relative()
                .gap(px(9.))
                .min_w(px(132.))
                .h(px(65.))
                .px(px(10.))
                .rounded_tl(px(15.))
                .rounded_bl(px(10.))
                .rounded_br(px(17.))
                .rounded_tr(px(12.))
                .when(selected, |d| d.bg(preferences::surface_ink(tint, 0.09)))
                .when(!selected, |d| {
                    d.bg(preferences::surface_ink(theme_panel(), 0.76))
                })
                .border_1()
                .border_color(rgba(if selected {
                    (tint << 8) | 122
                } else {
                    (theme_edge() << 8) | 217
                }))
                .child(
                    row()
                        .gap(px(7.))
                        .w_full()
                        .child(self.symbol(icon, 11, tint, 14., window))
                        .child(label(title, 11., theme_muted()).flex_1())
                        .child(label(
                            count.to_string(),
                            18.,
                            if selected { tint } else { theme_text() },
                        )),
                )
                .child(label(
                    if filter == OverviewFilter::Waiting {
                        format!("待确认 {approvals}  ·  待回答 {responses}")
                    } else {
                        detail.to_owned()
                    },
                    10.5,
                    if selected {
                        theme_text()
                    } else {
                        theme_muted()
                    },
                ))
                .child(
                    div()
                        .absolute()
                        .left(px(10.))
                        .bottom(px(4.))
                        .h(px(2.))
                        .w(px(if selected { 24. } else { 12. }))
                        .rounded_full()
                        .bg(rgba((tint << 8) | if selected { 230 } else { 107 })),
                ),
            );
        }
        page = page.child(filters);
        let filter = self.overview_filter;
        // Keep the same scroll geometry for every project, but never construct
        // previews, image controls or text layouts for rows far out of view.
        let viewport = (f32::from(window.viewport_size().height) - 78.).max(1.);
        let mut top = 149. + f32::from(self.overview_scroll.offset().y);
        for (pi, project) in self.projects.iter().enumerate() {
            let mut cards: Vec<_> = project
                .slots
                .iter()
                .filter(|slot| slot.activity().matches(filter))
                .map(|slot| {
                    Channel::Live(
                        slot,
                        self.current == Some(pi) && project.selected == Some(slot.id),
                    )
                })
                .collect();
            if Activity::Completed.matches(filter) {
                cards.extend(
                    project
                        .saved_indices()
                        .map(|i| Channel::Saved(&project.history[i])),
                );
            }
            if cards.is_empty() {
                continue;
            }
            any_visible = true;
            let mut group = col()
                .w_full()
                .flex_none()
                .child(
                    row()
                        .gap(px(7.))
                        .mb(px(9.))
                        .h(px(16.))
                        .child(self.art.element(
                            Art::Symbol("folder", 13, theme_text()),
                            16.,
                            16.,
                            window,
                        ))
                        .child(
                            label(project.name.clone(), 13., theme_text())
                                .font_weight(Weight::SEMIBOLD),
                        )
                        .child(label(project.branch.clone(), 11., theme_muted()).font_family(MONO)),
                )
                .child(div().h(px(1.)).bg(rgb(theme_edge())));
            // Project header, separator, then 16pt before the first row.
            top += 26.;
            let mut cards = cards.into_iter().peekable();
            let mut margin = 16.;
            let mut skipped = 0.;
            while cards.peek().is_some() {
                top += margin;
                if top + 317. < -100. || top > viewport + 100. {
                    skipped += margin + 317.;
                    for _ in 0..columns {
                        cards.next();
                    }
                } else {
                    if skipped > 0. {
                        group = group.child(div().flex_none().h(px(skipped)));
                        skipped = 0.;
                    }
                    let mut line = row().mt(px(margin)).gap(px(16.)).w_full().flex_none();
                    for _ in 0..columns {
                        line = if let Some(channel) = cards.next() {
                            line.child(
                                overview_card(
                                    channel,
                                    project.instance,
                                    &mut self.art,
                                    &self.typography,
                                    self.font_size,
                                    window,
                                    cx,
                                )
                                .flex_none()
                                .w(px(card_width)),
                            )
                        } else {
                            line.child(div().w(px(card_width)))
                        };
                    }
                    group = group.child(line);
                }
                top += 317.;
                margin = 18.;
            }
            if skipped > 0. {
                group = group.child(div().flex_none().h(px(skipped)));
            }
            top += 18.;
            page = page.child(group);
        }
        if !any_visible {
            page = page
                .child(
                    self.art
                        .element(Art::Signal, (width - 44.).max(1.), 120., window),
                )
                .child(label(
                    if filter == OverviewFilter::All {
                        "暂无已打开的会话"
                    } else {
                        "当前状态下没有会话"
                    },
                    14.,
                    theme_muted(),
                ));
        }
        page.child(
            row().child(
                button("新建 Codex 会话", Action::NewChat, cx)
                    .h(px(35.))
                    .px(px(12.))
                    .gap(px(7.))
                    .rounded(px(8.))
                    .bg(preferences::surface_ink(theme_accent(), 0.025))
                    .border_1()
                    .border_color(rgb(theme_edge()))
                    .child(
                        self.art
                            .element(Art::Tool(0, theme_accent()), 16., 16., window),
                    )
                    .child(
                        label("新建 Codex 会话", 13., theme_text()).font_weight(Weight::SEMIBOLD),
                    ),
            ),
        )
    }
}
