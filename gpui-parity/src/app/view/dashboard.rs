use super::panels::compact_count;
use super::*;
use crate::app::usage::{Bucket, Group, Menu, Stats};
use gpui::{canvas, fill, linear_color_stop, linear_gradient, relative};
use jiff::{Timestamp, ToSpan, tz::TimeZone};
use std::{cell::Cell, path::Path, rc::Rc};

const MINT: u32 = 0x4ade80;
const VIOLET: u32 = 0xa78bfa;
fn tint(color: u32, alpha: u8) -> gpui::Rgba {
    rgba((color << 8) | u32::from(alpha))
}
fn sub(s: impl Into<gpui::SharedString>) -> Div {
    label(s, 10., theme_muted())
}
fn title(s: &'static str) -> Div {
    label(s, 14., theme_text()).font_weight(Weight::SEMIBOLD)
}
fn panel() -> Div {
    col()
        .flex_none()
        .gap(px(9.))
        .p(px(15.))
        .bg(rgb(theme_panel()))
        .border_1()
        .border_color(rgb(theme_edge()))
        .rounded(px(12.))
}
fn dot(color: u32, d: f32) -> Div {
    div().flex_none().size(px(d)).rounded_full().bg(rgb(color))
}
fn segment(
    text: &'static str,
    selected: bool,
    cx: &Context<NullwaveApp>,
    on: impl Fn(&mut NullwaveApp) + 'static,
) -> Stateful<Div> {
    action(text, text, cx, move |app, _, _| on(app))
        .h(px(20.))
        .px(px(6.))
        .rounded(px(7.))
        .when(selected, |d| d.bg(rgb(theme_edge())))
        .child(
            label(
                text,
                10.,
                if selected {
                    theme_text()
                } else {
                    theme_muted()
                },
            )
            .when(selected, |d| d.font_weight(Weight::SEMIBOLD)),
        )
}
fn control(
    name: &'static str,
    cx: &Context<NullwaveApp>,
    on: impl Fn(&mut NullwaveApp, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    action(name, name, cx, move |app, _, cx| on(app, cx))
        .h(px(25.))
        .px(px(8.))
        .gap(px(5.))
        .rounded(px(7.))
        .border_1()
        .border_color(rgb(theme_edge()))
        .bg(rgb(theme_panel()))
}
fn count(n: u64) -> String {
    let s = n.to_string();
    let mut result = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(c);
    }
    result
}
fn part_colors() -> [gpui::Rgba; 5] {
    [
        rgb(theme_accent()),
        tint(theme_accent(), 173),
        rgb(VIOLET),
        rgb(MINT),
        rgb(theme_muted()),
    ]
}
fn date(stamp: f64) -> String {
    let Ok(timestamp) = Timestamp::from_second(stamp as i64) else {
        return "—".into();
    };
    let t = timestamp.to_zoned(TimeZone::system());
    format!(
        "{}年{}月{}日 {:02}:{:02}",
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minute()
    )
}
fn hit_bucket(offset: f32, width: f32, count: i32) -> i32 {
    ((offset / width.max(1.) * count as f32).floor() as i32).clamp(0, (count - 1).max(0))
}
impl NullwaveApp {
    fn usage_project(&self, path: &Path) -> String {
        let name = path.file_name().unwrap_or(path.as_os_str());
        if self
            .projects
            .iter()
            .filter(|p| p.root.file_name() == Some(name))
            .count()
            > 1
            && let Some(parent) = path.parent().and_then(Path::file_name)
        {
            return format!("{}/{}", parent.to_string_lossy(), name.to_string_lossy());
        }
        name.to_string_lossy().into_owned()
    }
    fn usage_menu(
        &mut self,
        kind: Menu,
        align_left: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let project = kind == Menu::Project;
        let is_model = kind == Menu::Model;
        let all = if project {
            "全部项目"
        } else if is_model {
            "全部模型"
        } else {
            "全部 Agent"
        };
        let selected = if project {
            self.usage
                .filter
                .project
                .as_ref()
                .map(|p| self.usage_project(p))
        } else if is_model {
            self.usage.filter.model.clone()
        } else {
            self.usage.filter.agent.clone()
        };
        let mut container = div().relative().flex_none().child(
            control(all, cx, move |app, _| {
                app.usage.menu = (app.usage.menu != Some(kind)).then_some(kind);
            })
            .min_w(px(86.))
            .max_w(px(if align_left { 132. } else { 168. }))
            .child(
                label(selected.unwrap_or_else(|| all.into()), 12., theme_accent())
                    .font_weight(Weight::MEDIUM),
            )
            .child(self.symbol("chevron.down", 9, theme_accent(), 10., window)),
        );
        if self.usage.menu == Some(kind) {
            let mut options = vec![(all.to_owned(), None, None, None)];
            if project {
                options.extend(self.projects.iter().map(|p| {
                    (
                        self.usage_project(&p.root),
                        Some(p.root.clone()),
                        None,
                        None,
                    )
                }));
            } else if is_model {
                options.extend(
                    self.usage
                        .stats
                        .models
                        .iter()
                        .map(|m| (m.clone(), None, Some(m.clone()), None)),
                );
            } else {
                options.extend(
                    self.usage
                        .stats
                        .agents
                        .iter()
                        .map(|agent| (agent.clone(), None, None, Some(agent.clone()))),
                );
            }
            let mut list = col()
                .id("usage-filter-menu")
                .overflow_y_scroll()
                .occlude()
                .p(px(4.))
                .w(px(210.))
                .max_h(px(224.))
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(rgb(theme_raised()))
                .shadow_lg()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.usage.menu = None;
                    cx.notify();
                }));
            for (id, (name, root, model, agent)) in options.into_iter().enumerate() {
                let active = if project {
                    root == self.usage.filter.project
                } else if is_model {
                    model == self.usage.filter.model
                } else {
                    agent == self.usage.filter.agent
                };
                list = list.child(
                    action(("usage-option", id), name.clone(), cx, move |app, _, cx| {
                        if project {
                            app.usage.filter.project = root.clone();
                        } else if is_model {
                            app.usage.filter.model = model.clone();
                        } else {
                            app.usage.filter.agent = agent.clone();
                        }
                        app.filter_usage(cx);
                    })
                    .h(px(25.))
                    .px(px(8.))
                    .flex_none()
                    .justify_start()
                    .child(label(if active { "✓" } else { "" }, 12., theme_accent()).w(px(18.)))
                    .child(label(name, 12., theme_text())),
                );
            }
            container = container.child(gpui::deferred(
                div()
                    .absolute()
                    .top(px(28.))
                    .when(align_left && project, |d| d.left_0())
                    .when(!(align_left && project), |d| d.right_0())
                    .child(list),
            ));
        }
        container
    }
    fn usage_filters(&mut self, width: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let mut tabs = row().h(px(25.)).gap(px(14.)).flex_none();
        for (index, (period, text)) in [
            (UsagePeriod::Overview, "概览"),
            (UsagePeriod::Today, "今天"),
            (UsagePeriod::Yesterday, "昨天"),
            (UsagePeriod::SevenDays, "7 天"),
            (UsagePeriod::ThirtyDays, "30 天"),
            (UsagePeriod::Year, "1 年"),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = self.usage.filter.period == period;
            tabs = tabs.child(
                action(("usage-period", index), text, cx, move |app, _, cx| {
                    app.usage.filter.period = period;
                    app.filter_usage(cx);
                })
                .flex_col()
                .gap(px(6.))
                .child(
                    label(
                        text,
                        13.,
                        if selected {
                            theme_text()
                        } else {
                            theme_muted()
                        },
                    )
                    .font_weight(Weight::MEDIUM),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(2.))
                        .when(selected, |d| d.bg(rgb(theme_accent()))),
                ),
            );
        }
        let narrow = width
            < if self.usage.filter.model.is_some()
                || self.usage.filter.project.is_some()
                || self.usage.filter.agent.is_some()
            {
                615.
            } else {
                432.
            };
        let menus = row()
            .gap(px(6.))
            .child(self.usage_menu(Menu::Project, narrow, window, cx))
            .child(self.usage_menu(Menu::Model, narrow, window, cx))
            .child(self.usage_menu(Menu::Agent, narrow, window, cx));
        let controls = if narrow {
            col().gap(px(8.)).items_start()
        } else {
            row().justify_between()
        };
        col()
            .gap(px(5.))
            .flex_none()
            .child(controls.child(tabs).child(menus))
            .child(div().h(px(1.)).bg(rgb(theme_edge())))
    }
    fn usage_kpis(&mut self, stats: &Stats, width: f32, window: &mut Window) -> Div {
        let m = &stats.total;
        let cards = [
            (
                "arrow.up.right.circle.fill",
                "请求次数",
                count(m.count),
                if stats.unmetered_agents.is_empty() {
                    "本周期已记录请求".to_string()
                } else {
                    format!(
                        "{} 的请求明细不可用",
                        stats
                            .unmetered_agents
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("、")
                    )
                },
                theme_accent(),
            ),
            (
                "circle.hexagongrid.fill",
                "累计 Token",
                if m.count > 0 {
                    compact_count(m.total)
                } else {
                    "—".into()
                },
                if stats.unmetered_agents.is_empty() {
                    "输入、缓存与输出总量".into()
                } else {
                    "仅汇总提供 Token 明细的来源".into()
                },
                VIOLET,
            ),
            (
                "square.3.layers.3d.fill",
                "活跃会话",
                stats.active.to_string(),
                format!("{} 个活跃日期", stats.days),
                MINT,
            ),
            (
                "gauge.with.dots.needle.67percent",
                "缓存命中率",
                m.hit().unwrap_or_else(|| "—".into()),
                "缓存读取 / 输入 Token".into(),
                AMBER,
            ),
        ];
        let mut grid = col().flex_none().gap(px(9.)).pt(px(4.));
        let columns = if width < 650. { 2 } else { 4 };
        let card_width = (width - (columns - 1) as f32 * 9.) / columns as f32;
        for chunk in cards.chunks(columns) {
            let mut line = row().gap(px(9.)).w_full().flex_none();
            for (icon, text, value, note, color) in chunk {
                let color = *color;
                line = line.child(
                    col()
                        .relative()
                        .w(px(card_width))
                        .h(px(114.))
                        .p(px(13.))
                        .gap(px(10.))
                        .child(at(0., 0.).child(self.art.element(
                            Art::Metric(theme_panel(), color),
                            card_width,
                            114.,
                            window,
                        )))
                        .child(
                            row()
                                .gap(px(8.))
                                .child(
                                    row()
                                        .justify_center()
                                        .size(px(27.))
                                        .rounded(px(8.))
                                        .bg(tint(color, 31))
                                        .child(self.symbol(icon, 12, color, 18., window)),
                                )
                                .child(
                                    label(*text, 11., theme_muted())
                                        .font_weight(Weight::MEDIUM)
                                        .flex_1(),
                                )
                                .child(dot(color, 4.).opacity(0.72)),
                        )
                        .child(
                            label(value.clone(), 25., theme_text())
                                .line_height(px(29.))
                                .font_weight(Weight::SEMIBOLD),
                        )
                        .child(label(note.clone(), 9.5, theme_muted())),
                );
            }
            grid = grid.child(line);
        }
        grid
    }
    fn usage_trend(&self, stats: &Arc<Stats>, width: f32, tall: bool, cx: &Context<Self>) -> Div {
        let range = &stats.range;
        let heading = col()
            .gap(px(3.))
            .child(title(if range.hourly {
                "小时分布"
            } else {
                "每日记录"
            }))
            .child(sub(if range.hourly {
                "本地自然日的每小时记录"
            } else {
                "点击柱状图，查看当天数据"
            }));
        let measure = self.usage.measure;
        let composition = self.usage.composition;
        let mut selector = row()
            .gap(px(3.))
            .border_1()
            .border_color(rgb(theme_edge()))
            .rounded(px(7.));
        for (m, text) in [
            (UsageMeasure::Requests, "请求数"),
            (UsageMeasure::Tokens, "Tokens"),
            (UsageMeasure::Sessions, "活跃会话"),
        ] {
            selector = selector.child(segment(text, measure == m, cx, move |app| {
                app.usage.measure = m
            }));
        }
        let toggle = if composition {
            "单色显示"
        } else {
            "Token 构成"
        };
        let controls = row().gap(px(7.)).child(selector).child(
            control("切换 Token 构成", cx, |a, _| {
                a.usage.composition = !a.usage.composition;
                if a.usage.composition {
                    a.usage.measure = UsageMeasure::Tokens;
                }
            })
            .child(label(toggle, 11., theme_text())),
        );
        let header = if width < 414. {
            col().items_start().gap(px(7.))
        } else {
            row().justify_between()
        };
        let value = move |b: &Bucket| match measure {
            UsageMeasure::Requests => b.meter.count,
            UsageMeasure::Tokens => b.meter.total,
            UsageMeasure::Sessions => b.sessions as u64,
        };
        let maximum = stats.buckets.values().map(value).max().unwrap_or_default();
        let max_label = if maximum == 0 {
            "—".into()
        } else if measure == UsageMeasure::Tokens {
            compact_count(maximum)
        } else {
            count(maximum)
        };
        let y_axis = col()
            .h_full()
            .justify_between()
            .items_end()
            .font_family(MONO)
            .child(label(max_label, 9., theme_muted()))
            .child(label("0", 9., theme_muted()));
        let selected = self.usage.selection;
        let data = stats.clone();
        let n = range.count;
        let geometry = Rc::new(Cell::new((0f32, 0f32)));
        let geo = geometry.clone();
        let chart = canvas(
            move |bounds, _, _| geo.set((bounds.origin.x.into(), bounds.size.width.into())),
            move |bounds, _, window, _| {
                let w: f32 = bounds.size.width.into();
                let h: f32 = bounds.size.height.into();
                let mut rect =
                    |x: f32, y: f32, width: f32, height: f32, color: gpui::Rgba, radius: f32| {
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    bounds.origin + point(px(x), px(y)),
                                    size(px(width), px(height)),
                                ),
                                color,
                            )
                            .corner_radii(px(radius)),
                        );
                    };
                for tick in 0..4 {
                    for x in (0..w as usize).step_by(7) {
                        rect(
                            x as f32,
                            tick as f32 * (h - 1.) / 3.,
                            3.,
                            0.8,
                            rgb(theme_edge()),
                            0.,
                        );
                    }
                }
                let unit = w / n.max(1) as f32;
                let bar = (unit * 0.72).clamp(1., 23.);
                for (index, bucket) in &data.buckets {
                    let v = value(bucket);
                    if v == 0 {
                        continue;
                    }
                    let height = (h - 5.) * v as f32 / maximum as f32;
                    let x = (*index as f32 + 0.5) * unit - bar / 2.;
                    let parts = bucket.meter.parts();
                    if measure == UsageMeasure::Tokens
                        && composition
                        && parts[0].is_some()
                        && parts[3].is_some()
                    {
                        let mut bottom = h;
                        for (part, color) in parts.into_iter().zip(part_colors()) {
                            let part_h = (height * part.unwrap_or(0) as f32 / v as f32).min(bottom);
                            bottom -= part_h;
                            if part_h > 0. {
                                rect(x, bottom, bar, part_h, color, 0.);
                            }
                        }
                    } else {
                        let color = match measure {
                            UsageMeasure::Requests => MINT,
                            UsageMeasure::Tokens => theme_accent(),
                            UsageMeasure::Sessions => VIOLET,
                        };
                        rect(x, h - height, bar, height, rgb(color), 2f32.min(bar / 2.));
                    }
                }
                if let Some(index) = selected.filter(|i| (0..n).contains(i)) {
                    for y in (0..h as usize).step_by(4) {
                        rect((index as f32 + 0.5) * unit, y as f32, 1., 2., rgb(MINT), 0.);
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let graph = row()
            .id("usage-chart")
            .relative()
            .flex_1()
            .h_full()
            .justify_center()
            .cursor_pointer()
            .overflow_hidden()
            .child(chart)
            .when(maximum == 0, |d| {
                d.child(sub(if measure == UsageMeasure::Requests {
                    "此周期暂无请求记录"
                } else {
                    "此周期暂无记录"
                }))
            })
            .on_click(cx.listener(move |app, e: &gpui::ClickEvent, _, cx| {
                let (left, w) = geometry.get();
                app.usage.selection = Some(hit_bucket(f32::from(e.position().x) - left, w, n));
                cx.notify();
            }));
        let mut result = panel()
            .gap(px(8.))
            .min_h(px(if tall { 354. } else { 237. }))
            .child(header.child(heading).child(controls))
            .child(
                row()
                    .h(px(if tall { 244. } else { 146. }))
                    .gap(px(6.))
                    .child(y_axis)
                    .child(graph),
            )
            .child(
                row()
                    .justify_between()
                    .child(sub(range.label(0)))
                    .child(sub(range.label(n - 1))),
            );
        if let Some(i) = selected {
            let b = stats.buckets.get(&i);
            let tokens = b
                .filter(|b| b.meter.count > 0)
                .map_or_else(|| "—".into(), |b| compact_count(b.meter.total));
            result = result.child(sub(format!(
                "{}  ·  {} 次请求  ·  {} 个会话  ·  {} Tokens",
                range.label(i),
                count(b.map_or(0, |b| b.meter.count)),
                b.map_or(0, |b| b.sessions),
                tokens
            )));
        }
        result
    }
    fn usage_distribution(
        &mut self,
        stats: &Stats,
        tall: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let project = self.usage.group == UsageGroup::Project;
        let agent = self.usage.group == UsageGroup::Agent;
        let rows = if project {
            &stats.by_project
        } else if agent {
            &stats.by_agent
        } else {
            &stats.by_model
        };
        let all = self.usage.show_all;
        let more = if all { "收起" } else { "查看全部" };
        let mut result = panel()
            .gap(px(12.))
            .min_h(px(if tall { 354. } else { 212. }))
            .child(
                row()
                    .gap(px(2.))
                    .child(segment("按模型", !project && !agent, cx, |a| {
                        a.usage.group = UsageGroup::Model
                    }))
                    .child(segment("按项目", project, cx, |a| {
                        a.usage.group = UsageGroup::Project
                    }))
                    .child(segment("按 Agent", agent, cx, |a| {
                        a.usage.group = UsageGroup::Agent
                    }))
                    .child(div().flex_1())
                    .child(
                        action("usage-all", more, cx, |a, _, _| {
                            a.usage.show_all = !a.usage.show_all
                        })
                        .child(label(more, 10., theme_accent())),
                    ),
            );
        if rows.is_empty() {
            return result.child(sub("当前筛选暂无记录"));
        }
        let score = |item: &Group| {
            if agent && stats.unmetered_agents.contains(&item.name) {
                item.data.sessions as u64
            } else {
                item.data.meter.count
            }
        };
        let peak = rows.iter().map(score).max().unwrap_or(1).max(1);
        for item in rows.iter().take(if all { rows.len() } else { 4 }) {
            let meter = item.data.meter;
            let name = if project {
                self.usage_project(Path::new(&item.name))
            } else {
                item.name.clone()
            };
            let value = score(item);
            let unavailable = meter.count == 0
                && item.data.sessions > 0
                && (agent && stats.unmetered_agents.contains(&item.name));
            result = result.child(
                col()
                    .gap(px(7.))
                    .flex_none()
                    .child(
                        row()
                            .gap(px(6.))
                            .child(self.symbol(
                                if project {
                                    "folder"
                                } else if agent {
                                    "cpu"
                                } else {
                                    "sparkles"
                                },
                                11,
                                theme_text(),
                                14.,
                                window,
                            ))
                            .child(label(name, 11., theme_text()).flex_1())
                            .child(
                                label(format!("{} 次请求", count(meter.count)), 10., theme_text())
                                    .font_weight(Weight::SEMIBOLD),
                            ),
                    )
                    .child(label(
                        if unavailable {
                            format!("{} 个活跃会话 · 请求/Token 明细不可用", item.data.sessions)
                        } else {
                            format!(
                                "{} Tokens  ·  {} 个会话",
                                compact_count(meter.total),
                                item.data.sessions
                            )
                        },
                        9.,
                        theme_muted(),
                    ))
                    .child(
                        div().h(px(4.)).rounded_full().bg(rgb(theme_edge())).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(relative(value as f32 / peak as f32))
                                .bg(linear_gradient(
                                    90.,
                                    linear_color_stop(rgb(theme_accent()), 0.),
                                    linear_color_stop(rgb(MINT), 1.),
                                )),
                        ),
                    ),
            );
        }
        result
    }
    fn usage_composition(&self, stats: &Stats) -> Div {
        let m = stats.total;
        let badge = |text: String, color| {
            label(text, 10., color)
                .font_weight(Weight::MEDIUM)
                .px(px(8.))
                .py(px(4.))
                .rounded_full()
                .bg(tint(color, 25))
        };
        let mut heading = row()
            .gap(px(8.))
            .child(title("Token 构成").flex_1())
            .child(badge(format!("{} 次请求", count(m.count)), theme_accent()));
        if let Some(hit) = m.hit() {
            heading = heading.child(badge(format!("缓存 {hit}"), MINT));
        }
        let mut bar = row()
            .h(px(14.))
            .bg(rgb(theme_edge()))
            .rounded(px(3.))
            .overflow_hidden();
        let mut details = Vec::new();
        for ((name, part), color) in ["输入", "缓存读取", "缓存写入", "输出", "其他"]
            .into_iter()
            .zip(m.parts())
            .zip(part_colors())
        {
            let value = match part {
                Some(n) if m.total > 0 => {
                    let share = n as f64 / m.total as f64;
                    if n > 0 {
                        bar = bar.child(
                            div()
                                .flex_none()
                                .h_full()
                                .w(relative(share.min(1.) as f32))
                                .bg(color),
                        );
                    }
                    format!("{} ({:.1}%)", compact_count(n), share * 100.)
                }
                Some(n) => compact_count(n),
                None => "—".into(),
            };
            details.push(
                row()
                    .gap(px(8.))
                    .h(px(20.))
                    .child(div().size(px(7.)).rounded(px(2.)).bg(color))
                    .child(label(name, 11., theme_muted()).flex_1())
                    .child(label(value, 11., theme_muted())),
            );
        }
        panel()
            .min_h(px(270.))
            .child(heading)
            .child(sub("输入、缓存与输出的 Token 分布"))
            .child(bar)
            .children(details)
    }
    fn usage_quota(&mut self, stats: &Stats, window: &mut Window) -> Div {
        let mut card = panel().min_h(px(270.)).child(
            row()
                .justify_between()
                .child(title("账号配额"))
                .child(sub("当前快照，与上方历史日期独立")),
        );
        if let Some((stamp, windows)) = &stats.quota {
            card = card.child(sub(format!("最近一次 Codex 快照 · {}", date(*stamp))));
            for q in windows {
                card = card
                    .child(
                        row()
                            .justify_between()
                            .child(label(format!("Codex · {}", q.name), 11., theme_text()))
                            .child(label(format!("已用 {:.0}%", q.used), 11., theme_text())),
                    )
                    .child(
                        div().h(px(5.)).rounded_full().bg(rgb(theme_edge())).child(
                            div()
                                .rounded_full()
                                .h_full()
                                .w(relative(q.used.clamp(0., 100.) as f32 / 100.))
                                .bg(rgb(MINT)),
                        ),
                    );
                if let Some(reset) = q.reset {
                    card = card.child(sub(format!("重置 {}", date(reset))));
                }
            }
        } else {
            card = card.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(self.symbol("gauge.medium", 15, theme_muted(), 21., window))
                    .child(sub("当前没有可核对的账号配额快照")),
            );
        }
        card
    }
    fn usage_heatmap(&self, stats: &Stats, width: f32, cx: &Context<Self>) -> Div {
        let colors = [theme_edge(), 0x324f31, 0x557b41, 0x7ba94d, theme_accent()];
        let mut heading = row()
            .gap(px(8.))
            .child(title("每日请求活动"))
            .when(width >= 425., |d| d.child(sub("按本地自然日查看请求量")))
            .child(div().flex_1())
            .child(sub("少"));
        for color in colors {
            heading = heading.child(div().size(px(9.)).rounded(px(2.)).bg(rgb(color)));
        }
        let last = stats.range.last;
        let first = last.tomorrow().unwrap() - 1.year();
        let start = first - i32::from(first.weekday().to_sunday_zero_offset()).days();
        let days = start.until(last).unwrap().get_days() + 1;
        let unit = (width - 45.) / ((days + 6) / 7) as f32;
        let peak = stats
            .buckets
            .values()
            .map(|b| b.meter.count)
            .max()
            .unwrap_or(1)
            .max(1);
        let mut cells = div().relative().w_full().h(px(135.));
        for (i, name) in ["日", "一", "二", "三", "四", "五", "六"]
            .into_iter()
            .enumerate()
        {
            cells = cells.child(at(0., 25. + i as f32 * 16.).child(label(name, 8., theme_muted())));
        }
        let offset = stats.range.day_index(start);
        for day in start.until(first).unwrap().get_days()..days {
            let index = offset + day;
            let x = 13. + (day / 7) as f32 * unit;
            let y = 23. + (day % 7) as f32 * 16.;
            let d = start + day.days();
            if day % 7 == 0 && (d.day() <= 7 || day <= 7) {
                cells = cells.child(at(x, 0.).child(label(
                    format!("{} 月", d.month()),
                    8.,
                    theme_muted(),
                )));
            }
            let n = stats.buckets.get(&index).map_or(0, |b| b.meter.count);
            let level = (n * 4).div_ceil(peak) as usize;
            cells = cells.child(
                at(x, y).child(
                    action(
                        ("usage-day", day as usize),
                        format!("{d} · {n} 次请求"),
                        cx,
                        move |app, _, _| app.usage.selection = Some(index),
                    )
                    .w(px((unit - 3.).max(1.)))
                    .h(px(13.))
                    .rounded(px(1.5))
                    .bg(rgb(colors[level]))
                    .when(self.usage.selection == Some(index), |d| {
                        d.border_1().border_color(rgb(theme_text()))
                    }),
                ),
            );
        }
        panel()
            .gap(px(10.))
            .child(heading.child(sub("多")))
            .child(cells)
    }
    pub(super) fn usage_page(
        &mut self,
        frame: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let width = (frame - if frame < 540. { 24. } else { 48. }).clamp(1., 1432.);
        let wide = width >= 830.;
        let stats = self.usage.stats.clone();
        let header = row()
            .h(px(36.))
            .flex_none()
            .gap(px(10.))
            .child(label("用量分析", 30., theme_text()).font_weight(Weight::BOLD))
            .child(
                row()
                    .px(px(8.))
                    .gap(px(5.))
                    .child(dot(if stats.rows == 0 { theme_muted() } else { MINT }, 6.))
                    .child(label(format!("{} 个会话", stats.rows), 11., theme_muted())),
            )
            .child(div().flex_1())
            .child(
                control("刷新用量", cx, |a, cx| a.refresh_usage(cx))
                    .child(self.symbol("arrow.clockwise", 11, theme_text(), 13., window))
                    .child(label("刷新", 11., theme_text())),
            );
        let overview = self.usage.filter.period == UsagePeriod::Overview;
        let unmetered_note = stats
            .unmetered_agents
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("、");
        let start = if overview {
            "All".to_owned()
        } else {
            stats.range.start.to_string()
        };
        let line = row()
            .h(px(16.))
            .mt(px(3.))
            .gap(px(8.))
            .flex_none()
            .child(dot(if stats.partial { AMBER } else { MINT }, 5.))
            .child(sub(format!("{start} – {}", stats.range.last)))
            .when(stats.partial, |d| d.child(sub("部分记录")))
            .when(!unmetered_note.is_empty(), |d| {
                d.child(sub(format!("{} 仅提供会话活动", unmetered_note)))
            })
            .child(div().flex_1())
            .when(self.usage.loading, |d| {
                d.child(
                    row()
                        .gap(px(4.))
                        .child(self.symbol(
                            "arrow.triangle.2.circlepath",
                            9,
                            theme_muted(),
                            11.,
                            window,
                        ))
                        .child(sub("读取中…")),
                )
            })
            .child(sub(format!(
                "{} / {} 个会话已计入",
                stats.known, stats.active
            )));
        let mut page = col()
            .w(px(width))
            .flex_none()
            .mx_auto()
            .gap(px(20.))
            .py(px(28.))
            .child(header)
            .child(self.usage_filters(width, window, cx))
            .child(line)
            .child(self.usage_kpis(&stats, width, window));
        let chart_w = if wide { (width - 20.) * 0.578 } else { width };
        let trend = self.usage_trend(&stats, chart_w, wide, cx);
        let distribution = self.usage_distribution(&stats, wide, window, cx);
        if wide {
            page = page.child(
                row()
                    .items_start()
                    .gap(px(20.))
                    .flex_none()
                    .child(trend.w(px(chart_w)))
                    .child(distribution.w(px(width - chart_w - 20.))),
            );
        } else {
            page = page.child(trend).child(distribution);
        }
        let parts = self.usage_composition(&stats);
        let quota = self.usage_quota(&stats, window);
        if width >= 600. {
            let gap = if wide { 20. } else { 12. };
            let w = (width - gap) / 2.;
            page = page.child(
                row()
                    .items_start()
                    .gap(px(gap))
                    .flex_none()
                    .child(parts.w(px(w)))
                    .child(quota.w(px(w))),
            );
        } else {
            page = page.child(parts).child(quota);
        }
        if overview {
            page = page.child(self.usage_heatmap(&stats, width, cx));
        }
        page
    }
}
#[test]
fn chart_clicks_include_empty_buckets_and_clamp_to_last_column() {
    assert_eq!(hit_bucket(0., 230., 23), 0);
    assert_eq!(hit_bucket(110., 230., 23), 11);
    assert_eq!(hit_bucket(230., 230., 23), 22);
    assert_eq!(hit_bucket(-1., 0., 1), 0);
}
