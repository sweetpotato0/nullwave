//! Selection in a virtual transcript. Positions are UTF-8 offsets into the
//! displayed text, independent of wrapping, list items and source Markdown.
use super::*;
use gpui::{Div, HighlightStyle, Pixels, Point, StyledText, TextLayout};
use std::{cell::RefCell, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Position {
    message: usize,
    byte: usize,
}

#[derive(Clone, Copy)]
struct Span {
    anchor: Position,
    head: Position,
}

impl Span {
    fn range(self, message: usize, range: Range<usize>) -> Option<Range<usize>> {
        let lo = self.anchor.min(self.head);
        let hi = self.anchor.max(self.head);
        if message < lo.message || message > hi.message {
            return None;
        }
        let start = if message == lo.message {
            lo.byte.max(range.start)
        } else {
            range.start
        };
        let end = if message == hi.message {
            hi.byte.min(range.end)
        } else {
            range.end
        };
        (start < end).then(|| start - range.start..end - range.start)
    }
}

struct Run {
    start: Position,
    layout: TextLayout,
    alignment: f32,
}

impl Run {
    fn hit(&self, mouse: Point<Pixels>) -> Position {
        let bounds = self.layout.bounds();
        let mut byte = 0;
        let mut local = mouse - bounds.origin;
        let height = self.layout.line_height();
        for line in self.layout.line_layouts() {
            let size = line.size(height);
            if local.y < size.height {
                local.y = local.y.max(px(0.));
                local.x -= (bounds.size.width - size.width) * self.alignment;
                byte += line
                    .closest_index_for_position(local, height)
                    .unwrap_or_else(|i| i);
                break;
            }
            local.y -= size.height;
            byte += line.len() + 1;
        }
        Position {
            byte: self.start.byte + byte.min(self.layout.len()),
            ..self.start
        }
    }

    fn distance(&self, p: Point<Pixels>) -> f32 {
        let b = self.layout.bounds();
        let dx = f32::from((b.left() - p.x).max(p.x - b.right()).max(px(0.)));
        let dy = f32::from((b.top() - p.y).max(p.y - b.bottom()).max(px(0.)));
        // Prefer the row under the pointer, even when it ends in whitespace.
        dy * 1024. + dx
    }
}

#[derive(Default)]
pub(super) struct Selection {
    range: Option<Span>,
    dragging: bool,
    runs: Rc<RefCell<Vec<Run>>>,
}

#[derive(Clone)]
pub(super) struct Message {
    index: usize,
    range: Option<Span>,
    runs: Rc<RefCell<Vec<Run>>>,
}

impl Selection {
    pub fn clear(&mut self) {
        self.range = None;
        self.dragging = false;
    }

    pub fn active(&self) -> bool {
        self.range.is_some_and(|s| s.anchor != s.head)
    }

    pub fn begin_frame(&self) {
        self.runs.borrow_mut().clear();
    }

    pub fn message(&self, index: usize) -> Message {
        Message {
            index,
            range: self.range,
            runs: self.runs.clone(),
        }
    }

    fn press(&mut self, event: &gpui::MouseDownEvent) {
        let runs = self.runs.borrow();
        let Some(run) = runs.iter().min_by(|a, b| {
            a.distance(event.position)
                .total_cmp(&b.distance(event.position))
        }) else {
            return;
        };
        let at = run.hit(event.position);
        let mut span = Span {
            anchor: at,
            head: at,
        };
        if event.click_count >= 2 {
            let text = run.layout.text();
            let local = at.byte - run.start.byte;
            let range = if event.click_count == 2 {
                text.split_word_bound_indices().find_map(|(start, word)| {
                    (local < start + word.len()).then_some(start..start + word.len())
                })
            } else {
                Some(0..text.len())
            };
            if let Some(r) = range {
                span.anchor.byte = run.start.byte + r.start;
                span.head.byte = run.start.byte + r.end;
            }
        } else if event.modifiers.shift
            && let Some(old) = self.range
        {
            span.anchor = old.anchor;
        }
        self.range = Some(span);
        self.dragging = event.click_count == 1;
    }

    fn extend(&mut self, mouse: Point<Pixels>) -> bool {
        if !self.dragging {
            return false;
        }
        let Some(span) = &mut self.range else {
            return false;
        };
        let runs = self.runs.borrow();
        let Some(run) = runs
            .iter()
            .min_by(|a, b| a.distance(mouse).total_cmp(&b.distance(mouse)))
        else {
            return false;
        };
        let head = run.hit(mouse);
        let changed = span.head != head;
        span.head = head;
        changed
    }
}

impl Message {
    pub fn highlight(&self, offset: usize, text: &str) -> Option<(Range<usize>, HighlightStyle)> {
        let r = self.range?.range(self.index, offset..offset + text.len())?;
        let r = text.floor_char_boundary(r.start)..text.floor_char_boundary(r.end);
        (!r.is_empty()).then_some((
            r,
            HighlightStyle {
                background_color: Some(theme_tint(theme_accent(), 96).into()),
                ..Default::default()
            },
        ))
    }

    // Register only prepainted runs. A list may measure and discard many more
    // elements, whose layouts have no bounds and must never be hit-tested.
    pub fn track(
        &self,
        div: Div,
        offset: usize,
        layout: &TextLayout,
        alignment: f32,
        cx: &Context<NullwaveApp>,
    ) -> Div {
        let runs = self.runs.clone();
        let start = Position {
            message: self.index,
            byte: offset,
        };
        let layout = layout.clone();
        div.cursor_text()
            .on_children_prepainted(move |_, _, _| {
                runs.borrow_mut().push(Run {
                    start,
                    layout: layout.clone(),
                    alignment,
                });
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, e: &gpui::MouseDownEvent, w, cx| {
                    w.focus(&app.focus, cx);
                    app.focus(Field::None);
                    if let Some(chat) = app.chat_mut() {
                        chat.text_selection.press(e);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|app, _, w, cx| {
                    if let Some(text) = app.selected_transcript_text() {
                        app.popup_options(
                            w,
                            cx,
                            usize::MAX,
                            vec!["复制".into()],
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            },
                        );
                        cx.stop_propagation();
                    }
                }),
            )
    }

    pub fn plain(&self, div: Div, offset: usize, text: &str, cx: &Context<NullwaveApp>) -> Div {
        let styled = StyledText::new(text.to_owned()).with_highlights(self.highlight(offset, text));
        self.track(div, offset, styled.layout(), 0., cx)
            .child(styled)
    }
}

impl NullwaveApp {
    pub(super) fn selected_transcript_text(&self) -> Option<String> {
        if self.panel.is_some() || self.project()?.files || self.field != Field::None {
            return None;
        }
        let chat = self.chat()?;
        let span = chat.text_selection.range?;
        let first = span.anchor.message.min(span.head.message);
        let last = span.anchor.message.max(span.head.message);
        let mut output = String::new();
        let mut append = |i, text: &str| {
            if let Some(range) = span.range(i, 0..text.len())
                && let Some(piece) = text.get(range)
            {
                if !output.is_empty() {
                    output.push_str("\n\n");
                }
                output.push_str(piece);
            }
        };
        if let Some(preview) = &self.activity_preview {
            let operations = preview.resolve_all(self.active_owner()?, chat)?;
            let text = if let Some(summary) = &preview.summary {
                let mut text = format!("{summary}\n");
                text.push_str(&super::chat::grouped_preview_text(
                    &operations,
                    super::chat::GROUPED_PREVIEW_LIMIT,
                ));
                text
            } else {
                let op = operations.first()?;
                format!("{}\n{}", op.input, op.detail)
            };
            append(usize::MAX, &text);
        } else {
            if last >= chat.messages.len() {
                return None;
            }
            for i in first..=last {
                if let Some(work) = chat.work.get(&i) {
                    let mut text = work
                        .segments
                        .iter()
                        .map(|(_, s)| s.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if chat.expanded.contains(&i) {
                        for row in work.detail_rows() {
                            text.push('\n');
                            text.push_str(&row.title);
                        }
                    }
                    append(i, &text);
                } else {
                    let body = chat.message_body(i);
                    let rendered = if body.len() <= markdown::MAX_RENDERED_LINE_BYTES {
                        chat.cached_markdown(i, body)
                    } else {
                        chat.transcript.rendered(i)
                    };
                    append(i, rendered.as_ref().map_or(body, |r| &r.text));
                }
            }
        }
        (!output.is_empty()).then_some(output)
    }

    pub(super) fn selection_events(&self, root: Div, cx: &Context<Self>) -> Div {
        if self.panel.is_some() || self.project().is_none_or(|p| p.files || p.chat().is_none()) {
            return root;
        }
        root.capture_any_mouse_down(cx.listener(|a, e: &gpui::MouseDownEvent, _, cx| {
            if e.button == MouseButton::Left
                && !e.modifiers.shift
                && let Some(chat) = a.chat_mut()
            {
                if chat.text_selection.active() {
                    cx.notify();
                }
                chat.text_selection.clear();
            }
        }))
        .on_mouse_move(cx.listener(|a, e: &gpui::MouseMoveEvent, _, cx| {
            if e.pressed_button == Some(MouseButton::Left)
                && let Some(chat) = a.chat_mut()
                && chat.text_selection.extend(e.position)
            {
                cx.notify();
            }
        }))
        .capture_any_mouse_up(cx.listener(|a, e: &gpui::MouseUpEvent, _, cx| {
            if e.button == MouseButton::Left
                && let Some(chat) = a.chat_mut()
            {
                let selection = &mut chat.text_selection;
                if selection.extend(e.position) {
                    cx.notify();
                }
                selection.dragging = false;
            }
        }))
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|a, _, _, _| {
                if let Some(chat) = a.chat_mut() {
                    chat.text_selection.dragging = false;
                }
            }),
        )
    }
}
