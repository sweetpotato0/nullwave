//! GitLens sheets share the window's input target, but keep their own scroll
//! positions and selection separate from the file preview below them.
use super::*;
use gpui::{PathBuilder, canvas, fill};

const SHEET_BACKGROUND: u32 = 0x1e1e1e;
const SHEET_RULE: u32 = 0x3c3c3c;
const SHEET_CONTROL: u32 = 0x373737;
const SHEET_SECONDARY: u32 = 0xaaaaaa;
const HEADER_HEIGHT: f32 = 48.;
const DETAIL_HEIGHT: f32 = 56.;

fn track(t: gitlens::Track, width: f32) -> Div {
    let colors = [0x30b0c7, 0x0a84ff, 0xbf5af2, 0xff9f0a, 0xff375f, 0x30d158];
    div()
        .flex_none()
        .w(px(width))
        .h(px(52.))
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, _| {
                    let pos = |lane: usize, y: f32| {
                        bounds.origin + point(px(8. + lane as f32 * 14.), px(y))
                    };
                    for (edges, y) in [(&t.incoming, 0.), (&t.outgoing, 26.)] {
                        for edge in edges {
                            let mut path = PathBuilder::stroke(px(2.));
                            path.move_to(pos(edge.from, y));
                            path.cubic_bezier_to(
                                pos(edge.to, y + 26.),
                                pos(edge.from, y + 16.9),
                                pos(edge.to, y + 9.1),
                            );
                            if let Ok(path) = path.build() {
                                w.paint_path(path, rgb(colors[edge.color % 6]));
                            }
                        }
                    }
                    for (radius, ink) in [(4.5, theme_text()), (3.5, colors[t.color % 6])] {
                        w.paint_quad(
                            fill(
                                Bounds::new(
                                    pos(t.lane, 26.) - point(px(radius), px(radius)),
                                    size(px(radius * 2.), px(radius * 2.)),
                                ),
                                rgb(ink),
                            )
                            .corner_radii(px(radius)),
                        );
                    }
                },
            )
            .size_full(),
        )
}

fn field(
    app: &NullwaveApp,
    f: Field,
    hint: &'static str,
    width: f32,
    cx: &Context<NullwaveApp>,
) -> Div {
    row()
        .h(px(26.))
        .w(px(width))
        .px(px(7.))
        .rounded(px(6.))
        .bg(rgb(0x191919))
        .border_1()
        .border_color(rgb(if app.field == f {
            theme_accent()
        } else {
            SHEET_RULE
        }))
        .child(app.input(f, hint, cx))
}
fn commands(b: &Browser, cx: &Context<NullwaveApp>) -> Div {
    let graph = b.gitlens_view == GitLensView::Graph;
    let mut header = row()
        .h(px(if graph { DETAIL_HEIGHT } else { 48. }))
        .flex_none()
        .gap(px(8.))
        .px(px(12.));
    if let Some(commit) = b.selected_commit() {
        let hash = commit.hash.clone();
        header = header
            .child(
                col()
                    .flex_1()
                    .gap(px(3.))
                    .child(
                        label(commit.summary.clone(), 13., theme_text())
                            .font_weight(Weight::SEMIBOLD),
                    )
                    .when(graph, |d| {
                        d.child(label(
                            format!(
                                "{} · {} · {}",
                                commit.author,
                                gitlens::date(&commit.timestamp, false),
                                hash
                            ),
                            10.,
                            SHEET_SECONDARY,
                        ))
                    }),
            )
            .child(
                chip("复制 SHA", cx, move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()))
                })
                .text_size(px(13.))
                .px(px(12.))
                .bg(rgb(SHEET_CONTROL)),
            );
        if store::flag("nullwave.plugin.gitLens.compare", true) {
            header = header.child(
                chip(
                    if graph {
                        "比较此提交"
                    } else {
                        "比较此版本"
                    },
                    cx,
                    |app, _, cx| app.act(Action::GitLensCompare, cx),
                )
                .text_size(px(13.))
                .px(px(12.))
                .bg(rgb(SHEET_CONTROL))
                .when(b.lens.loading, |d| d.opacity(0.5)),
            );
        }
    } else {
        header = header.child(label("提交详情", 13., theme_text()).flex_1());
    }
    header
}
fn matches_query(c: &GitCommit, query: &str) -> bool {
    query.is_empty()
        || [&c.summary, &c.author, &c.hash, &c.decorations]
            .into_iter()
            .any(|s| s.to_lowercase().contains(query))
}
fn commits(b: &Browser, width: f32, cx: &Context<NullwaveApp>) -> Div {
    let graph = b.gitlens_view == GitLensView::Graph;
    let rows = b.gitlens_commits.clone();
    let tracks = b.lens.tracks.clone();
    let mut column = col()
        .w(px(width))
        .flex_none()
        .h_full()
        .when(graph, |d| d.py(px(5.)))
        .overflow_hidden();
    if !graph {
        column = column.child(
            col()
                .p(px(12.))
                .h(px(67.))
                .gap(px(8.))
                .flex_none()
                .child(label("文件提交历史", 13., theme_text()).font_weight(Weight::SEMIBOLD))
                .child(
                    label(
                        b.document
                            .as_ref()
                            .map(|d| d.path.display().to_string())
                            .unwrap_or_default(),
                        10.,
                        SHEET_SECONDARY,
                    )
                    .font_family(MONO),
                ),
        );
    }
    if rows.is_empty() {
        return column.child(
            label(
                if b.lens.loading {
                    "正在读取提交…"
                } else {
                    "没有提交记录"
                },
                12.,
                theme_muted(),
            )
            .p(px(12.)),
        );
    }
    let graph_width = (b.lens.graph_width as f32 * 14. + 8.).min(width * 0.43);
    let selected = b.lens.selected;
    let query = b.lens.query.trim().to_lowercase();
    let owner = cx.weak_entity();
    column.child(
        uniform_list("lens-commits", rows.len(), move |range, _, _| {
            range
                .map(|i| {
                    let c = &rows[i];
                    let sha = c.hash.chars().take(7).collect::<String>();
                    let date = gitlens::date(&c.timestamp, false);
                    let app = owner.clone();
                    let mut entry = row()
                        .id(("lens-commit", i))
                        .role(Role::Button)
                        .aria_label(format!("{}, {}, {sha}", c.summary, c.author))
                        .cursor_pointer()
                        .aria_selected(selected == Some(i))
                        .mx(px(if graph { 5. } else { 10. }))
                        .w(px((width - if graph { 10. } else { 20. }).max(1.)))
                        .h(px(if graph { 52. } else { 41. }))
                        .gap(px(8.))
                        .px(px(if graph { 7. } else { 6. }))
                        .rounded(px(if graph { 5. } else { 8. }))
                        .hover(|d| d.bg(rgba(0x80808026)))
                        .when(selected == Some(i), |d| {
                            if graph {
                                d.bg(rgba(0x0a84ff3d))
                            } else {
                                d.bg(rgb(0x464646))
                            }
                        })
                        .when(!matches_query(c, &query), |d| d.opacity(0.3))
                        .on_click(move |_, _, cx| {
                            let _ = app.update(cx, |a, cx| a.act(Action::GitLensCommitDiff(i), cx));
                            cx.stop_propagation();
                        });
                    if let Some(t) = tracks.get(i) {
                        entry = entry.child(track(t.clone(), graph_width));
                    }
                    let meta = if graph {
                        row()
                            .gap(px(4.))
                            .min_w_0()
                            .child(
                                label(c.author.clone(), 10., SHEET_SECONDARY)
                                    .max_w(px(if c.decorations.is_empty() { 66. } else { 40. }))
                                    .min_w_0(),
                            )
                            .child(label(date, 10., SHEET_SECONDARY).flex_1().min_w_0())
                            .when(!c.decorations.is_empty(), |d| {
                                d.child(
                                    label(c.decorations.clone(), 10., 0x30d158)
                                        .w(px(37.))
                                        .min_w_0(),
                                )
                            })
                            .child(
                                label(sha, 10., SHEET_SECONDARY)
                                    .font_family(MONO)
                                    .ml(px(6.))
                                    .flex_none(),
                            )
                    } else {
                        label(
                            format!("{} · {date} · {sha}", c.author),
                            10.,
                            SHEET_SECONDARY,
                        )
                    };
                    entry.child(
                        col()
                            .gap(px(if graph { 3. } else { 4. }))
                            .flex_1()
                            .child(
                                label(c.summary.clone(), 13., theme_text())
                                    .when(!graph, |d| d.line_height(px(16.))),
                            )
                            .child(meta),
                    )
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&b.lens.scroll)
        .w_full()
        .flex_1(),
    )
}
fn changed_files(b: &Browser, width: f32, cx: &Context<NullwaveApp>) -> Div {
    let files = b.lens.files.clone();
    let selected = b.lens.file;
    let owner = cx.weak_entity();
    col().w(px(width)).flex_none().h_full().child(
        uniform_list("lens-files", files.len(), move |range, _, _| {
            range
                .map(|i| {
                    let (status, path) = &files[i];
                    let app = owner.clone();
                    let name = path.to_string_lossy().replace(['\n', '\r'], " ");
                    row()
                        .id(("lens-file", i))
                        .role(Role::Button)
                        .aria_label(name.clone())
                        .cursor_pointer()
                        .h(px(32.))
                        .w_full()
                        .px(px(9.))
                        .gap(px(8.))
                        .border_b_1()
                        .border_color(rgb(SHEET_RULE))
                        .hover(|d| d.bg(rgba(0x80808026)))
                        .when(selected == Some(i), |d| d.bg(rgba(0x0a84ff33)))
                        .on_click(move |_, _, cx| {
                            let _ = app.update(cx, |a, cx| a.gitlens_file(i, cx));
                            cx.stop_propagation();
                        })
                        .child(label(status.clone(), 12., AMBER).w(px(15.)).flex_none())
                        .child(
                            label(name, 12., theme_text())
                                .flex_1()
                                .text_ellipsis_start(),
                        )
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&b.lens.file_scroll)
        .size_full(),
    )
}

fn content(b: &Browser, cx: &Context<NullwaveApp>) -> Div {
    let compare = b.gitlens_view == GitLensView::Compare;
    let snapshot = b.gitlens_view == GitLensView::History && b.lens.show_snapshot;
    let graph = b.gitlens_view == GitLensView::Graph;
    let line_height = if graph { 15. } else { 14. };
    let body = col()
        .flex_1()
        .h_full()
        .overflow_hidden()
        .p(px(if graph { 12. } else { 14. }));
    if !b.gitlens_problem.is_empty() {
        return body.child(
            div()
                .text_color(rgb(theme_palette().swatches[4]))
                .child(b.gitlens_problem.clone()),
        );
    }
    let Some(doc) = b.lens_content().cloned() else {
        let hint = if b.lens.loading {
            "正在读取提交…"
        } else if snapshot {
            "该提交没有此文件的快照。"
        } else if compare {
            "输入目标提交后开始比较。"
        } else {
            "选择一条提交"
        };
        return body.child(label(hint, 12., theme_muted()));
    };
    if doc.text.is_empty() {
        return body.child(label(
            if snapshot {
                "空文件"
            } else {
                "没有差异"
            },
            12.,
            theme_muted(),
        ));
    }
    let scroll = if compare {
        &b.lens.comparison_scroll
    } else {
        &b.lens.content_scroll
    };
    let owner = cx.weak_entity();
    let selected = b.lens.selection;
    let widest = doc.widest;
    body.child(
        uniform_list("lens-diff", doc.starts.len(), move |range, _, _| {
            range
                .map(|i| {
                    let text = doc.line(i);
                    let ink = if !graph {
                        theme_text()
                    } else if text.starts_with("@@") {
                        0x64d2ff
                    } else if text.starts_with('+') {
                        0x30d158
                    } else if text.starts_with('-') {
                        0xff453a
                    } else {
                        theme_text()
                    };
                    let app = owner.clone();
                    let extend = owner.clone();
                    div()
                        .id(("lens-line", i))
                        .h(px(line_height))
                        .line_height(px(line_height))
                        .font_family(MONO)
                        .text_size(px(if graph { 10. } else { 11. }))
                        .when(graph && text.starts_with(['+', '-']), |d| {
                            d.bg(rgba((ink << 8) | 26))
                        })
                        .text_color(rgb(ink))
                        .whitespace_nowrap()
                        .cursor_text()
                        .when(
                            selected.is_some_and(|(start, end)| {
                                (start.min(end)..=start.max(end)).contains(&i)
                            }),
                            |d| d.bg(rgba(0x0a84ff55)),
                        )
                        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                            let _ = app.update(cx, |a, cx| {
                                a.focus(Field::None);
                                if let Some(p) = a.project_mut() {
                                    let s = &mut p.browser.lens.selection;
                                    let start = if e.modifiers.shift {
                                        s.map_or(i, |r| r.0)
                                    } else {
                                        i
                                    };
                                    *s = Some((start, i));
                                }
                                cx.notify();
                            });
                        })
                        .on_mouse_move(move |e, _, cx| {
                            if e.pressed_button != Some(MouseButton::Left) {
                                return;
                            }
                            let _ = extend.update(cx, |a, cx| {
                                if a.drag.is_none()
                                    && let Some((_, end)) = a
                                        .project_mut()
                                        .and_then(|p| p.browser.lens.selection.as_mut())
                                    && *end != i
                                {
                                    *end = i;
                                    cx.notify();
                                }
                            });
                        })
                        .child(reading::source_line(text, doc.starts[i], "    ", &[], None))
                })
                .collect::<Vec<_>>()
        })
        .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(Some(widest))
        .track_scroll(scroll)
        .size_full(),
    )
}
fn history(b: &Browser, width: f32, cx: &Context<NullwaveApp>) -> Div {
    let mut picker = row()
        .px(px(12.))
        .gap(px(2.))
        .flex_none()
        .child(label("显示", 12., theme_text()).mr(px(6.)));
    for (mode, title) in [(false, "提交详情与 Diff"), (true, "文件历史版本")] {
        picker = picker.child(
            action(title, title, cx, move |a, _, _| {
                if let Some(p) = a.project_mut() {
                    let b = &mut p.browser;
                    b.lens.show_snapshot = mode;
                    b.lens.content_scroll = Default::default();
                    b.lens.selection = None;
                }
            })
            .h(px(24.))
            .w(px(114.))
            .aria_selected(b.lens.show_snapshot == mode)
            .bg(rgb(if b.lens.show_snapshot == mode {
                0x4a4a4a
            } else {
                0x262626
            }))
            .child(label(
                title,
                12.,
                if b.lens.show_snapshot == mode {
                    0xffffff
                } else {
                    theme_text()
                },
            )),
        );
    }
    row()
        .size_full()
        .child(commits(b, width * 0.5, cx))
        .child(div().w(px(1.)).h_full().flex_none().bg(rgb(SHEET_RULE)))
        .child(
            col()
                .flex_1()
                .h_full()
                .gap(px(8.))
                .child(commands(b, cx))
                .child(picker)
                .child(content(b, cx)),
        )
}
impl NullwaveApp {
    pub(super) fn lens_overlay(
        &mut self,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let p = self.projects.get(self.current?).filter(|p| p.files)?;
        let b = &p.browser;
        if b.gitlens_view == GitLensView::None {
            let (line, x, y) = b.blame_popup?;
            let item = b.blame.as_ref()?.get(line)?;
            let hash = item.commit.clone();
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|a, _, _, cx| {
                            if let Some(p) = a.project_mut() {
                                p.browser.blame_popup = None;
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        at(x.clamp(8., (w - 398.).max(8.)), (y + 12.).min(h - 142.))
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .w(px(390.))
                            .min_h(px(130.))
                            .rounded(px(12.))
                            .shadow_lg()
                            .bg(rgb(theme_panel()))
                            .border_1()
                            .border_color(rgb(theme_edge()))
                            .p(px(12.))
                            .child(
                                label(item.summary.clone(), 13., theme_text())
                                    .font_weight(Weight::SEMIBOLD),
                            )
                            .child(
                                label(format!("作者：{}", item.author), 12., theme_text())
                                    .mt(px(10.)),
                            )
                            .child(
                                label(format!("提交：{hash}"), 11., theme_text()).font_family(MONO),
                            )
                            .child(
                                row()
                                    .justify_between()
                                    .child(label(
                                        format!("日期：{}", gitlens::date(&item.timestamp, true)),
                                        12.,
                                        theme_text(),
                                    ))
                                    .child(chip("复制 SHA", cx, move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            hash.clone(),
                                        ))
                                    })),
                            ),
                    ),
            );
        }
        let (width, height) = gitlens::sheet_size(b.gitlens_view, w, h);
        let mut sheet = col()
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_none()
            .bg(rgb(SHEET_BACKGROUND))
            .rounded(px(14.))
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let rule = || div().h(px(1.)).w_full().flex_none().bg(rgb(SHEET_RULE));
        match b.gitlens_view {
            GitLensView::Graph => {
                let (left, middle) = b.lens.widths(width);
                let header = row()
                    .h(px(HEADER_HEIGHT - 1.))
                    .flex_none()
                    .px(px(12.))
                    .gap(px(8.))
                    .child(self.art.element(
                        Art::Symbol("point.3.connected.trianglepath.dotted", 14, 0x30d158),
                        18.,
                        18.,
                        window,
                    ))
                    .child(
                        label("GitLens · 提交图", 13., theme_text()).font_weight(Weight::SEMIBOLD),
                    )
                    .child(label(p.name.clone(), 13., SHEET_SECONDARY).flex_1())
                    .child(field(
                        self,
                        Field::GitLensQuery,
                        "搜索提交、作者或 SHA",
                        250.,
                        cx,
                    ))
                    .child(
                        button("刷新提交图", Action::GitLensGraph, cx)
                            .w(px(38.))
                            .h(px(24.))
                            .bg(rgb(SHEET_CONTROL))
                            .child(self.art.element(
                                Art::Symbol("arrow.clockwise", 12, theme_text()),
                                17.,
                                17.,
                                window,
                            )),
                    );
                sheet = sheet
                    .child(header)
                    .child(rule())
                    .child(
                        row()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .items_start()
                            .child(commits(b, left, cx))
                            .child(
                                col()
                                    .flex_1()
                                    .h_full()
                                    .child(commands(b, cx))
                                    .child(rule())
                                    .child(
                                        row()
                                            .relative()
                                            .flex_1()
                                            .min_h_0()
                                            .items_start()
                                            .child(changed_files(b, middle, cx))
                                            .child(content(b, cx)),
                                    ),
                            ),
                    )
                    .child(
                        at((left - 4.).max(0.), HEADER_HEIGHT)
                            .h(px((height - HEADER_HEIGHT).max(0.)))
                            .child(divider(Drag::LensCommits, cx)),
                    )
                    .child(
                        at(
                            (left + middle - 4.).max(0.),
                            HEADER_HEIGHT + DETAIL_HEIGHT + 1.,
                        )
                        .h(px((height - HEADER_HEIGHT - DETAIL_HEIGHT - 1.).max(0.)))
                        .child(divider(Drag::LensFiles, cx)),
                    );
            }
            GitLensView::History => sheet = sheet.child(history(b, width, cx)),
            GitLensView::Compare => {
                let header = row()
                    .h(px(HEADER_HEIGHT - 1.))
                    .flex_none()
                    .px(px(12.))
                    .gap(px(8.))
                    .child(label("提交比较", 13., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(
                        label(
                            b.gitlens_base.chars().take(7).collect::<String>(),
                            11.,
                            theme_muted(),
                        )
                        .font_family(MONO),
                    )
                    .child(self.art.element(
                        Art::Symbol("arrow.left.arrow.right", 11, theme_text()),
                        16.,
                        16.,
                        window,
                    ))
                    .child(field(self, Field::GitLensHead, "目标提交或 HEAD", 220., cx))
                    .child(
                        button("比较", Action::GitLensCompareRun, cx)
                            .h(px(24.))
                            .px(px(12.))
                            .bg(rgb(SHEET_CONTROL))
                            .child(label("比较", 12., 0xffffff)),
                    )
                    .child(div().flex_1());
                sheet = sheet.child(header).child(rule()).child(content(b, cx));
            }
            GitLensView::None => return None,
        }
        let shade = row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(rgba(0x00000066))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|a, _, _, cx| {
                    a.dismiss_lens();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(sheet);
        Some(self.mask_panels(shade, 0, cx))
    }
}
