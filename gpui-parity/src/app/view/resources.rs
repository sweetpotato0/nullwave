use super::*;
use gpui::{PathBuilder, canvas, fill};
use meter::Reading;

fn memory(bytes: u64) -> String {
    let n = bytes as f64;
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1048576 => format!("{:.0} KiB", n / 1024.),
        1048576..1073741824 => format!("{:.0} MiB", n / 1048576.),
        _ if bytes % 1073741824 == 0 => format!("{} GiB", bytes / 1073741824),
        _ => format!("{:.1} GiB", n / 1073741824.),
    }
}
fn cell(value: String, width: f32, ink: u32) -> Div {
    label(value, 11., ink)
        .w(px(width))
        .flex_none()
        .text_right()
        .font_family(MONO)
}
fn field(name: impl Into<gpui::SharedString>, value: String) -> Div {
    col()
        .gap(px(2.))
        .flex_1()
        .child(label(name, 10., theme_muted()))
        .child(label(value, 11., theme_text()).font_weight(Weight::SEMIBOLD))
}
pub(super) fn card_x(bar: &crate::quartz::artwork::Toolbar, w: f32) -> f32 {
    (bar.status + bar.status_width / 2. - 215.).clamp(8., (w - 438.).max(8.))
}
impl NullwaveApp {
    fn meter_metric(&self, memory_metric: bool, tint: u32) -> Div {
        let latest = self.telemetry.unwrap_or_default();
        let (name, value, detail) = if memory_metric {
            (
                "内存",
                latest.used.map(memory).unwrap_or_else(|| "—".into()),
                if latest.total == 0 {
                    String::new()
                } else {
                    format!("共 {}", memory(latest.total))
                },
            )
        } else {
            (
                "CPU",
                latest
                    .cpu
                    .map(|v| format!("{v:.1}%"))
                    .unwrap_or_else(|| "—".into()),
                "最近 60 秒".into(),
            )
        };
        let last = self.monitor.history.back().map(|(t, _)| *t);
        let mut lower = 1f32;
        let mut upper = 0f32;
        let samples: Vec<_> = self
            .monitor
            .history
            .iter()
            .map(|(t, s)| {
                let y = if memory_metric {
                    if s.total == 0 {
                        return None;
                    }
                    s.used? as f32 / s.total as f32
                } else {
                    s.cpu? as f32 / 100.
                };
                let y = y.clamp(0., 1.);
                lower = lower.min((y - 0.02).max(0.));
                upper = upper.max((y + 0.02).min(1.));
                Some((1. - last?.duration_since(*t).as_secs_f32() / 60., y))
            })
            .collect();
        let chart = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let width = f32::from(b.size.width);
                let at = |x: f32, y: f32| b.origin + point(px(x), px(y));
                w.paint_quad(fill(
                    Bounds::new(at(0., 21.), size(px(width), px(0.7))),
                    preferences::surface_ink(tint, 0.22),
                ));
                let mut first = true;
                let mut line = PathBuilder::stroke(px(1.5));
                let mut area = PathBuilder::fill();
                let mut start = None;
                let mut last = None;
                for sample in &samples {
                    if let Some((t, v)) = sample {
                        let point = at(
                            1.5 + (width - 3.) * t,
                            21. - 19. * (v - lower) / (upper - lower),
                        );
                        if first {
                            line.move_to(point);
                            area.move_to(point);
                            start = Some(point.x);
                            first = false;
                        } else {
                            line.line_to(point);
                            area.line_to(point);
                        }
                        last = Some(point);
                    } else {
                        if let (Some(x), Some(end)) = (start.take(), last.take()) {
                            area.line_to(point(end.x, b.origin.y + px(21.)));
                            area.line_to(point(x, b.origin.y + px(21.)));
                            area.close();
                        }
                        first = true;
                    }
                }
                if let (Some(x), Some(end)) = (start, last) {
                    area.line_to(point(end.x, b.origin.y + px(21.)));
                    area.line_to(point(x, b.origin.y + px(21.)));
                    area.close();
                    w.paint_quad(
                        fill(
                            Bounds::new(end - point(px(1.5), px(1.5)), size(px(3.), px(3.))),
                            rgb(tint),
                        )
                        .corner_radii(px(1.5)),
                    );
                }
                if let Ok(path) = area.build() {
                    w.paint_path(
                        path,
                        gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(preferences::surface_ink(tint, 0.32), 0.),
                            gpui::linear_color_stop(preferences::surface_ink(tint, 0.04), 1.),
                        ),
                    );
                }
                if let Ok(path) = line.build() {
                    w.paint_path(path, rgb(tint));
                }
            },
        )
        .h(px(23.))
        .w_full();
        col()
            .flex_1()
            .gap(px(3.))
            .rounded(px(9.))
            .px(px(10.))
            .py(px(7.))
            .bg(preferences::surface_ink(theme_raised(), 0.65))
            .border_1()
            .border_color(preferences::surface_ink(theme_edge(), 0.56))
            .child(
                row()
                    .justify_between()
                    .child(label(name, 11., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(detail, 10., theme_muted())),
            )
            .child(label(value, 20., theme_text()).font_weight(Weight::SEMIBOLD))
            .child(chart)
    }
    pub(super) fn resource_card(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let bar = crate::quartz::artwork::Toolbar::new(
            w,
            self.project().and_then(Project::active).is_some(),
            self.status_counts(),
        );
        let x = card_x(&bar, w);
        let sample = self.telemetry.unwrap_or_default();
        let [_, blue, _, _, pink] = theme_palette().swatches;
        let monitor = &self.monitor;
        let hw = monitor.hardware.as_ref();
        let missing = || {
            if hw.is_some() {
                "未提供".to_owned()
            } else {
                "测量中…".to_owned()
            }
        };
        let temperature = hw
            .and_then(|h| h.temperature)
            .map(|n| format!("{n:.1} °C"))
            .unwrap_or_else(missing);
        let fans = hw
            .and_then(|h| h.fans.as_deref())
            .map(|speeds| {
                let mut values = speeds.iter().map(|v| v.round() as u32);
                let Some(first) = values.next() else {
                    return "无风扇".into();
                };
                let (lo, hi) = values.fold((first, first), |(a, b), v| (a.min(v), b.max(v)));
                if lo == hi {
                    format!("{lo} RPM")
                } else {
                    format!("{lo}–{hi} RPM")
                }
            })
            .unwrap_or_else(missing);
        let (disk, usage) = hw
            .and_then(|h| h.disk)
            .map(|(used, total)| {
                (
                    format!("启动盘占用 · {:.0}%", used as f64 * 100. / total as f64),
                    format!("{:.1} / {:.1} GB", used as f64 / 1e9, total as f64 / 1e9),
                )
            })
            .unwrap_or_else(|| ("启动盘占用".to_owned(), missing()));
        let sort = |memory: bool, width: f32| {
            let selected = monitor.sort_memory == memory;
            let name = if memory { "内存" } else { "CPU" };
            action(
                name,
                format!("按{name}用量降序"),
                cx,
                move |a, _, _| a.monitor.sort_memory = memory,
            )
            .w(px(width))
            .flex_none()
            .justify_end()
            .h(px(23.))
            .child(label(
                format!("{} {}", name, if selected { "↓" } else { "↕" }),
                10.,
                if selected { blue } else { theme_muted() },
            ))
        };
        let mut table = col().h(px(222.)).flex_none();
        let rows = monitor.rankings.as_ref().map(|r| {
            if monitor.sort_memory {
                &r.memory
            } else {
                &r.cpu
            }
        });
        let waiting = !monitor.sort_memory
            && rows
                .and_then(|v| v.first())
                .is_some_and(|v| v.cpu.is_none());
        if let Some(rows) = rows.filter(|r| !r.is_empty() && !waiting) {
            for p in rows {
                table = table.child(
                    row()
                        .h(px(21.))
                        .gap(px(9.))
                        .px(px(17.))
                        .child(label(p.name.clone(), 12., theme_text()).flex_1().min_w_0())
                        .child(cell(p.pid.to_string(), 45., theme_muted()))
                        .child(cell(
                            p.cpu
                                .map(|n| format!("{n:.1}%"))
                                .unwrap_or_else(|| "—".into()),
                            58.,
                            if monitor.sort_memory {
                                theme_text()
                            } else {
                                blue
                            },
                        ))
                        .child(cell(
                            memory(p.bytes),
                            71.,
                            if monitor.sort_memory {
                                pink
                            } else {
                                theme_text()
                            },
                        )),
                );
            }
        } else {
            let text = if waiting {
                "正在测量进程 CPU…"
            } else if rows.is_none() {
                "正在读取进程…"
            } else {
                "暂时没有可读取的进程"
            };
            table = table.child(label(text, 12., theme_muted()).mt(px(14.)).text_center());
        }
        let contents = col()
            .id("system-resource-details")
            .aria_label("本机资源")
            .max_h(px((h - 52.).max(100.)))
            .overflow_y_scroll()
            .child(
                row()
                    .flex_none()
                    .h(px(42.))
                    .px(px(16.))
                    .gap(px(12.))
                    .bg(preferences::surface_ink(theme_raised(), 0.52))
                    .border_b_1()
                    .border_color(rgb(theme_edge()))
                    .child(
                        label("本机资源", 15., theme_text())
                            .font_weight(Weight::BOLD)
                            .flex_1(),
                    )
                    .child(
                        label(
                            format!("↑ {}", Reading::rate(sample.upload, false)),
                            11.,
                            theme_muted(),
                        )
                        .font_family(MONO),
                    )
                    .child(
                        label(
                            format!("↓ {}", Reading::rate(sample.download, false)),
                            11.,
                            theme_muted(),
                        )
                        .font_family(MONO),
                    ),
            )
            .child(
                row()
                    .flex_none()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(10.))
                    .child(self.meter_metric(false, blue))
                    .child(self.meter_metric(true, pink)),
            )
            .child(
                row()
                    .flex_none()
                    .gap(px(10.))
                    .px(px(15.))
                    .pb(px(5.))
                    .child(field("CPU 温度", temperature))
                    .child(field("风扇转速", fans))
                    .child(field(disk, usage).flex_none().w(px(150.))),
            )
            .child(
                row()
                    .flex_none()
                    .px(px(17.))
                    .h(px(23.))
                    .justify_between()
                    .child(label("进程 Top 10", 12., theme_text()).font_weight(Weight::SEMIBOLD))
                    .when(
                        monitor.rankings.as_ref().is_some_and(|r| r.restricted > 0),
                        |d| d.child(label("仅含可读进程", 10., theme_muted())),
                    ),
            )
            .child(
                row()
                    .flex_none()
                    .h(px(25.))
                    .px(px(17.))
                    .gap(px(9.))
                    .bg(preferences::surface_ink(theme_raised(), 0.48))
                    .child(label("软件 / 进程", 10., theme_muted()).flex_1())
                    .child(cell("PID".into(), 45., theme_muted()))
                    .child(sort(false, 58.))
                    .child(sort(true, 71.)),
            )
            .child(table);
        at(x, 43.)
            .w(px(430.))
            .occlude()
            .bg(rgb(theme_panel()))
            .rounded(px(14.))
            .border_1()
            .border_color(preferences::surface_ink(theme_edge(), 0.72))
            .shadow_lg()
            .overflow_hidden()
            .child(contents)
    }
}
#[test]
fn memory_uses_binary_units_and_trims_whole_gib() {
    assert_eq!(memory(512), "512 B");
    assert_eq!(memory(1 << 20), "1 MiB");
    assert_eq!(memory(3 << 29), "1.5 GiB");
    assert_eq!(memory(8 << 30), "8 GiB");
}
