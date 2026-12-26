use super::*;
use crate::app::{markdown::Reading, syntax};
use gpui::{HighlightStyle, InteractiveText, StyledText, WeakEntity};
use std::ops::Range;

fn intersection(hit: Option<&Range<usize>>, line: &Range<usize>) -> Option<Range<usize>> {
    let hit = hit?;
    let start = hit.start.max(line.start);
    let end = hit.end.min(line.end);
    (start < end).then(|| start - line.start..end - line.start)
}
fn highlight(range: Range<usize>) -> (Range<usize>, HighlightStyle) {
    (
        range,
        HighlightStyle {
            background_color: Some(rgba(0xffcc0061).into()),
            ..Default::default()
        },
    )
}
pub(super) fn utf16_column_range(text: &str, column: usize) -> Option<Range<usize>> {
    let target = column.checked_sub(1)?;
    let mut units = 0;
    for (byte, scalar) in text.char_indices() {
        let end_units = units + scalar.len_utf16();
        if target < end_units {
            return Some(byte..byte + scalar.len_utf8());
        }
        units = end_units;
    }
    None
}

pub(super) fn token_style(role: syntax::Role) -> HighlightStyle {
    use syntax::Role::*;
    let colors = theme_palette().swatches;
    let ink = match role {
        Comment => theme_muted(),
        Keyword => colors[1],
        Type => colors[3],
        String => colors[2],
        Number => colors[4],
        Meta => colors[0],
    };
    HighlightStyle {
        color: Some(rgb(ink).into()),
        font_style: (role == Comment).then_some(gpui::FontStyle::Italic),
        ..Default::default()
    }
}

/// Match ranges index the original UTF-8 data, before tabs expand. For very
/// long lines keep the active match in the visible slice, including its context.
pub(super) fn source_line(
    text: &str,
    start: usize,
    indent: &str,
    spans: &[syntax::Span],
    hit: Option<&Range<usize>>,
) -> StyledText {
    source_line_with_cursor(text, start, indent, spans, hit, None).0
}

pub(super) fn source_line_with_cursor(
    text: &str,
    start: usize,
    indent: &str,
    spans: &[syntax::Span],
    hit: Option<&Range<usize>>,
    column: Option<usize>,
) -> (StyledText, Option<usize>) {
    let local = intersection(hit, &(start..start + text.len()));
    let cursor =
        column.map(|column| utf16_column_range(text, column).unwrap_or(text.len()..text.len()));
    let (offset, end, prefix) = source_window(text, local.as_ref(), cursor.as_ref());
    let mut shown = if offset > 0 {
        "…".to_string()
    } else {
        String::new()
    };
    shown.push_str(&text[offset..end].replace('\t', indent));
    if end < text.len() {
        shown.push('…');
    }
    let tabs: Vec<_> = text[offset..end]
        .match_indices('\t')
        .map(|(i, _)| i + offset)
        .collect();
    let index = |i: usize| {
        let i = i.clamp(offset, end);
        prefix + i - offset + tabs.partition_point(|&t| t < i) * indent.len().saturating_sub(1)
    };
    let syntax = syntax::within(spans, start + offset..start + end).map(|(r, role)| {
        (
            index(offset + r.start)..index(offset + r.end),
            token_style(role),
        )
    });
    let hit = local.map(|r| highlight(index(r.start)..index(r.end)));
    let caret = cursor.map(|range| index(range.start));
    (
        StyledText::new(shown).with_highlights(gpui::combine_highlights(syntax, hit)),
        caret,
    )
}

fn source_window(
    text: &str,
    hit: Option<&Range<usize>>,
    cursor: Option<&Range<usize>>,
) -> (usize, usize, usize) {
    let target = cursor
        .map(|range| range.start)
        .or_else(|| hit.map(|range| range.start));
    let offset = target.map_or(0, |target| {
        if target < 8192 {
            0
        } else {
            text.floor_char_boundary(target.saturating_sub(160))
        }
    });
    let end = text.floor_char_boundary((offset + 8192).min(text.len()));
    (offset, end, if offset > 0 { "…".len() } else { 0 })
}

/// Convert an index in the displayed source line back to its UTF-8 byte
/// offset, accounting for the tab expansion and truncation used above.
pub(super) fn source_byte_at_display_index(
    text: &str,
    start: usize,
    indent: &str,
    hit: Option<&Range<usize>>,
    column: Option<usize>,
    displayed_index: usize,
) -> usize {
    let local_hit = intersection(hit, &(start..start + text.len()));
    let cursor =
        column.map(|column| utf16_column_range(text, column).unwrap_or(text.len()..text.len()));
    let (offset, end, prefix) = source_window(text, local_hit.as_ref(), cursor.as_ref());
    if displayed_index <= prefix {
        return offset;
    }
    let target = displayed_index.saturating_sub(prefix);
    let mut shown_index = 0usize;
    for (byte, scalar) in text[offset..end].char_indices() {
        let display_len = if scalar == '\t' {
            indent.len()
        } else {
            scalar.len_utf8()
        };
        if target < shown_index.saturating_add(display_len) {
            return offset + byte;
        }
        shown_index += display_len;
    }
    end
}

pub(super) struct Reader {
    pub selection: Option<text_selection::Message>,
    pub app: WeakEntity<NullwaveApp>,
    pub data: Arc<Reading>,
    pub style: typography::Typography,
    pub size: f32,
    pub wrap: bool,
    pub file: bool,
    pub inspector: bool,
    pub hit: Option<Range<usize>>,
}
impl Reader {
    fn styled_range(
        &self,
        line: &super::super::markdown::Line,
        range: Range<usize>,
    ) -> (StyledText, Vec<Range<usize>>, Vec<Arc<str>>) {
        let text = &self.data.text[range.clone()];
        let mut styles = Vec::new();
        let mut links = Vec::new();
        let mut destinations = Vec::new();
        for (span, format) in &line.spans {
            let start = span.start.max(range.start);
            let end = span.end.min(range.end);
            if start >= end {
                continue;
            }
            let local = start - range.start..end - range.start;
            let mut style = HighlightStyle::default();
            if format.bold {
                style.font_weight = Some(Weight::BOLD);
            }
            if format.italic {
                style.font_style = Some(gpui::FontStyle::Italic);
            }
            if format.strike {
                style.strikethrough = Some(gpui::StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                });
            }
            if format.code {
                style.color = Some(rgb(theme_palette().swatches[2]).into());
                style.background_color = Some(rgba((theme_muted() << 8) | 31).into());
            }
            if let Some(url) = &format.link {
                links.push(local.clone());
                destinations.push(url.clone());
                style.color = Some(rgb(if self.file { 0x3399ff } else { theme_accent() }).into());
                style.underline = Some(gpui::UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                });
            }
            styles.push((local, style));
        }
        if line.code {
            styles.extend(
                syntax::within(&self.data.syntax, range.clone())
                    .map(|(span, role)| (span, token_style(role))),
            );
        }
        let found = intersection(self.hit.as_ref(), &range)
            .map(highlight)
            .or_else(|| self.selection.as_ref()?.highlight(range.start, text));
        (
            StyledText::new(text.to_owned())
                .with_highlights(gpui::combine_highlights(styles, found)),
            links,
            destinations,
        )
    }

    fn link_text(
        &self,
        id: impl Into<gpui::ElementId>,
        styled: StyledText,
        ranges: Vec<Range<usize>>,
        destinations: Vec<Arc<str>>,
    ) -> gpui::AnyElement {
        if ranges.is_empty() {
            return styled.into_any_element();
        }
        let app = self.app.clone();
        let file = self.file;
        let inspector = self.inspector;
        InteractiveText::new(id, styled)
            .on_click(ranges, move |i, w, cx| {
                let _ = app.update(cx, |app, cx| {
                    if !file && app.chat().is_some_and(|c| c.text_selection.active()) {
                        return;
                    }
                    let url = &destinations[i];
                    if inspector && !url.starts_with("https://") && !url.starts_with("http://") {
                        app.inspect_link(url, true, cx);
                    } else {
                        app.open_markdown_link(url, file, w, cx)
                    }
                });
            })
            .into_any_element()
    }

    fn table_row(
        &self,
        index: usize,
        line: &super::super::markdown::Line,
        table: &super::super::markdown::TableRow,
        cx: &Context<NullwaveApp>,
    ) -> Div {
        let mut cells = row().w_full().gap(px(1.)).items_stretch();
        for (column, cell) in table.cells.iter().enumerate() {
            let (styled, ranges, destinations) = self.styled_range(line, cell.range.clone());
            let color = if table.header {
                rgba((theme_raised() << 8) | 184)
            } else if table.index.is_multiple_of(2) {
                rgba((theme_raised() << 8) | 82)
            } else {
                rgba((theme_raised() << 8) | 31)
            };
            let alignment = match cell.alignment {
                pulldown_cmark::Alignment::Center => 1,
                pulldown_cmark::Alignment::Right => 2,
                _ => 0,
            };
            let layout = styled.layout().clone();
            let text = self.link_text(
                gpui::ElementId::named_usize(format!("markdown-table-cell:{index}"), column),
                styled,
                ranges,
                destinations,
            );
            let content = div()
                .w_full()
                .min_w_0()
                .flex_1()
                .text_size(px(self.size * 0.9))
                .line_height(px((self.size * self.style.height * 0.9).ceil()))
                .font_family(self.style.family())
                .font_weight(if table.header {
                    Weight::SEMIBOLD
                } else {
                    self.style.font_weight()
                })
                .text_color(rgb(if line.quote > 0 {
                    theme_muted()
                } else {
                    theme_text()
                }))
                .when(alignment == 1, |d| d.text_center())
                .when(alignment == 2, |d| d.text_right())
                .when_some(self.selection.as_ref(), |d, selection| {
                    selection.track(d, cell.range.start, &layout, alignment as f32 * 0.5, cx)
                })
                .child(text);
            cells = cells.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(self.size * self.style.height * 0.9 + 12.))
                    .px(px(9.))
                    .py(px(6.))
                    .bg(color)
                    .child(content),
            );
        }
        row()
            .flex_none()
            .w_full()
            .gap(px(1.))
            .mb(px(1.))
            .when(self.file, |d| {
                d.px(px(32.)).when(index == 0, |d| d.pt(px(26.)))
            })
            .child(cells)
    }

    pub fn row(&self, index: usize, app: &NullwaveApp, cx: &Context<NullwaveApp>) -> Div {
        let line = &self.data.lines[index];
        if let Some(url) = &line.image {
            return image_gallery::referenced(
                app,
                std::slice::from_ref(url),
                format!("markdown-image-{index}"),
                false,
                self.file,
                self.inspector,
                cx,
            )
            .py(px(4.))
            .when(self.file, |d| {
                d.px(px(32.)).when(index == 0, |d| d.pt(px(26.)))
            });
        }
        if let Some(table) = &line.table {
            return self.table_row(index, line, table, cx);
        }
        let size = self.size
            * match line.heading {
                0 => 1.,
                1 => 1.86,
                2 => 1.4,
                _ => 1.13,
            };
        let (styled, ranges, destinations) = self.styled_range(line, line.range.clone());
        let height = if self.file {
            (size * 1.12).round() * self.style.height
        } else if !self.inspector {
            (size * self.style.height).ceil()
        } else {
            self.style.line(size)
        };
        let mut content = div()
            .min_w_0()
            .flex_1()
            .min_h(px(height))
            .text_size(px(size))
            .line_height(px(height))
            .font_family(self.style.family())
            .font_weight(if line.heading > 0 {
                Weight::BOLD
            } else {
                self.style.font_weight()
            })
            .text_color(rgb(
                if line.code && (!self.file || self.data.syntax.is_empty()) {
                    theme_palette().swatches[2]
                } else if line.quote > 0 {
                    theme_muted()
                } else {
                    theme_text()
                },
            ))
            .pl(px(line.indent.min(10) as f32 * self.size * 2.45))
            .when(self.wrap, |d| d.whitespace_normal())
            .when(!self.wrap, |d| d.whitespace_nowrap())
            .when(line.code, |d| {
                d.bg(preferences::surface_ink(theme_muted(), 0.10))
                    .px(px(10.))
            })
            .when(line.quote > 0, |d| {
                d.border_l_2().border_color(rgb(theme_muted())).pl(px(10.))
            })
            .when(line.heading == 1 || line.rule, |d| {
                d.border_b_1().border_color(preferences::surface_ink(
                    theme_muted(),
                    if line.rule { 0.55 } else { 0.35 },
                ))
            });
        if let Some(selection) = &self.selection {
            content = selection.track(content, line.range.start, styled.layout(), 0., cx);
        }
        content =
            content.child(self.link_text(("markdown-links", index), styled, ranges, destinations));
        if !self.file
            && line.code
            && let Some(language) = line
                .code_language
                .as_deref()
                .filter(|language| !language.is_empty())
        {
            content = col()
                .w_full()
                .gap(px(4.))
                .child(
                    label(language, self.size * 0.72, theme_muted())
                        .font_family(self.style.family()),
                )
                .child(content);
        }
        let spacing = if line.code || (!self.file && index + 1 == self.data.lines.len()) {
            0.
        } else {
            self.size * 0.3
                + if line.heading == 1 {
                    if self.file { 5. } else { 8. }
                } else {
                    0.
                }
        };
        row()
            .flex_none()
            .items_start()
            .w_full()
            .pb(px(spacing))
            .when(self.file, |d| {
                d.px(px(32.)).when(index == 0, |d| d.pt(px(26.)))
            })
            .child(if self.wrap {
                content.into_any_element()
            } else {
                content
                    .id(("nowrap-markdown", index))
                    .overflow_x_scroll()
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_match_splits_on_rendered_byte_boundaries() {
        let hit = Some(3..12);
        assert_eq!(intersection(hit.as_ref(), &(0..6)), Some(3..6));
        assert_eq!(intersection(hit.as_ref(), &(7..13)), Some(0..5));
        assert_eq!(intersection(hit.as_ref(), &(12..22)), None);
        source_line("你\t好", 0, "    ", &[], Some(&(4..7)));
        source_line(&"字".repeat(5000), 0, "    ", &[], Some(&(13002..13008)));
    }

    #[test]
    fn code_columns_follow_utf16_editor_positions() {
        let text = "a🙂b";
        assert_eq!(utf16_column_range(text, 1), Some(0..1));
        assert_eq!(utf16_column_range(text, 2), Some(1..5));
        assert_eq!(utf16_column_range(text, 3), Some(1..5));
        assert_eq!(utf16_column_range(text, 4), Some(5..6));
        assert_eq!(utf16_column_range(text, 5), None);
    }

    #[test]
    fn source_caret_round_trips_utf16_tabs_emoji_empty_and_truncated_lines() {
        for text in ["", "\t你🙂z", &format!("{}\t🙂z", "a".repeat(9000))] {
            for byte in text
                .char_indices()
                .map(|(b, _)| b)
                .chain([text.len()])
                .rev()
                .take(6)
            {
                let column = Some(text[..byte].encode_utf16().count() + 1);
                let (_, caret) = source_line_with_cursor(text, 0, "    ", &[], None, column);
                assert_eq!(
                    source_byte_at_display_index(text, 0, "    ", None, column, caret.unwrap()),
                    byte
                );
            }
        }
    }

    #[test]
    fn source_navigation_maps_display_indices_through_tabs_and_long_line_truncation() {
        let text = "a\t你x";
        let indent = "    ";
        assert_eq!(
            source_byte_at_display_index(text, 0, indent, None, None, 0),
            0
        );
        assert_eq!(
            source_byte_at_display_index(text, 0, indent, None, None, 4),
            1
        );
        assert_eq!(
            source_byte_at_display_index(text, 0, indent, None, None, 5),
            2
        );
        assert_eq!(
            source_byte_at_display_index(text, 0, indent, None, None, 8),
            5
        );

        let long = format!("{} target", "a".repeat(9000));
        let shown_index = "…".len() + 160;
        assert_eq!(
            source_byte_at_display_index(&long, 0, indent, None, Some(9001), shown_index),
            9000
        );
    }
}
