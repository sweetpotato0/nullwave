use super::*;
use crate::app::{file_actions::ReferencePeek, lsp::Definition};

fn hit(doc: &Document, target: &Definition) -> Option<std::ops::Range<usize>> {
    let row = target.line.checked_sub(1)?;
    let start = *doc.starts.get(row)?;
    let line = doc.line(row);
    let first = reading::utf16_column_range(line, target.character)?;
    let end = if target.end_line == target.line {
        reading::utf16_column_range(line, target.end_character).map_or(line.len(), |r| r.start)
    } else {
        line.len()
    };
    Some(start + first.start..start + end.max(first.end))
}

fn code(peek: &ReferencePeek, app: &NullwaveApp, cx: &Context<NullwaveApp>) -> Div {
    let pane = col().flex_1().h_full().bg(rgb(theme_base()));
    let (Some(doc), Some(target)) = (peek.preview.clone(), peek.target().cloned()) else {
        let status = if peek.problem.is_empty() {
            "正在读取源码…".to_owned()
        } else {
            peek.problem.clone()
        };
        return pane
            .justify_center()
            .items_center()
            .child(label(status, 12., theme_muted()));
    };
    let range = hit(&doc, &target);
    let indent = " ".repeat(app.tab_size);
    let font = app.typography.family();
    let size = app.font_size.clamp(12., 16.);
    let height = app.typography.line(size);
    let owner = cx.weak_entity();
    let row = target.line.saturating_sub(1);
    let list = uniform_list(
        "reference-preview",
        doc.starts.len(),
        move |indices, _, _| {
            indices
                .map(|i| {
                    let selected = row == i;
                    let text = reading::source_line(
                        doc.line(i),
                        doc.starts[i],
                        &indent,
                        &doc.syntax,
                        range.as_ref(),
                    );
                    let owner = owner.clone();
                    let path = doc.path.clone();
                    let location = target.clone();
                    super::row()
                        .id(("preview-line", i))
                        .h(px(height))
                        .w_full()
                        .font_family(font.clone())
                        .text_size(px(size))
                        .line_height(px(height))
                        .when(selected, |d| d.bg(theme_tint(theme_accent(), 31)))
                        .child(
                            label(
                                (i + 1).to_string(),
                                size * 0.81,
                                if selected {
                                    theme_text()
                                } else {
                                    theme_muted()
                                },
                            )
                            .w(px(52.))
                            .pr(px(9.))
                            .flex_none()
                            .text_right(),
                        )
                        .child(
                            div()
                                .id(("peek-source", i))
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_x_scroll()
                                .child(text),
                        )
                        .on_click(move |e, window, cx| {
                            if e.click_count() == 2 {
                                let _ = owner.update(cx, |app, cx| {
                                    let dest = if selected {
                                        location.clone()
                                    } else {
                                        Definition {
                                            path: path.clone(),
                                            line: i + 1,
                                            character: 1,
                                            end_line: i + 1,
                                            end_character: 1,
                                        }
                                    };
                                    app.navigate_to_location(dest, window, cx);
                                });
                            }
                        })
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        },
    )
    .track_scroll(&peek.code_scroll)
    .flex_1()
    .min_h_0()
    .w_full();
    pane.child(list)
}

pub(super) fn panel(
    peek: &ReferencePeek,
    app: &NullwaveApp,
    l: Layout,
    cx: &Context<NullwaveApp>,
) -> Div {
    let width = (l.width - 24.)
        .min((l.width - l.tree - 12.).max(660.))
        .max(1.);
    let height = (l.height * 0.48)
        .clamp(236., 448.)
        .min((l.height - 24.).max(1.));
    let locations = peek.locations.clone();
    let count = locations.len();
    let owner = cx.weak_entity();
    let selected = peek.selected;
    let header = row()
        .h(px(38.))
        .flex_none()
        .px(px(10.))
        .gap(px(10.))
        .bg(theme_tint(theme_accent(), 19))
        .child(
            label(format!("引用  ·  {count}"), 13., theme_text())
                .font_weight(Weight::SEMIBOLD)
                .flex_none(),
        )
        .child(
            label(
                peek.target().map_or(String::new(), |l| {
                    format!("{}  {}:{}", l.path.display(), l.line, l.character)
                }),
                12.,
                theme_muted(),
            )
            .flex_1()
            .min_w_0(),
        )
        .child(
            action(
                "close-reference-peek",
                "关闭引用",
                cx,
                NullwaveApp::close_references,
            )
            .size(px(24.))
            .child(label("×", 18., theme_text())),
        );
    let panel = col()
        .absolute()
        .right(px(10.))
        .bottom(px(12.))
        .w(px(width))
        .h(px(height))
        .bg(rgb(theme_panel()))
        .rounded(px(7.))
        .border_1()
        .border_color(theme_tint(theme_accent(), 166))
        .shadow_lg()
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(header);
    if peek.loading || count == 0 {
        return panel.child(row().flex_1().justify_center().child(label(
            if peek.loading {
                "正在查找引用…"
            } else {
                "没有找到使用位置"
            },
            13.,
            theme_muted(),
        )));
    }
    let list = uniform_list("reference-peek-list", count, move |indices, _, _| {
        indices
            .map(|index| {
                let target = locations[index].clone();
                let active = selected == index;
                let click = owner.clone();
                let name = target
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let path = target.path.display().to_string();
                col()
                    .id(("reference-peek-entry", index))
                    .w_full()
                    .role(Role::Button)
                    .aria_label(format!("{path} 第 {} 行", target.line))
                    .aria_selected(active)
                    .h(px(46.))
                    .justify_center()
                    .px(px(9.))
                    .gap(px(3.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(theme_tint(theme_accent(), 48)))
                    .when(!active, |d| d.hover(|s| s.bg(theme_highlight(15))))
                    .child(
                        row()
                            .gap(px(5.))
                            .child(
                                label(name, 12., theme_text())
                                    .flex_1()
                                    .min_w_0()
                                    .font_weight(Weight::MEDIUM),
                            )
                            .child(
                                label(
                                    format!("{}:{}", target.line, target.character),
                                    11.,
                                    theme_accent(),
                                )
                                .font_family(MONO)
                                .flex_none(),
                            ),
                    )
                    .child(label(path, 10.5, theme_muted()))
                    .on_click(move |e, window, cx| {
                        let _ = click.update(cx, |app, cx| {
                            if e.click_count() == 2 {
                                app.navigate_to_location(target.clone(), window, cx);
                            } else {
                                app.select_reference(index, cx);
                            }
                        });
                    })
                    .into_any_element()
            })
            .collect::<Vec<_>>()
    })
    .track_scroll(&peek.scroll)
    .flex_1()
    .w_full()
    .min_h_0();
    panel.child(
        row().flex_1().min_h_0().child(code(peek, app, cx)).child(
            col()
                .h_full()
                .flex_none()
                .w(px((width * 0.34).clamp(132., 322.)))
                .border_l_1()
                .border_color(rgb(theme_edge()))
                .child(list)
                .child(
                    label("双击跳转  ·  Esc 关闭", 11., theme_muted())
                        .flex_none()
                        .px(px(9.))
                        .py(px(6.)),
                ),
        ),
    )
}

#[test]
fn reference_range_uses_utf16_on_the_target_line() {
    let doc = Document::new("ref.rs".into(), false, "x\n你🙂test();".into());
    let target = Definition {
        path: "ref.rs".into(),
        line: 2,
        character: 4,
        end_line: 2,
        end_character: 8,
    };
    assert_eq!(&doc.text[hit(&doc, &target).unwrap()], "test");
    assert_eq!(hit(&doc, &Definition { line: 99, ..target }), None);
}
