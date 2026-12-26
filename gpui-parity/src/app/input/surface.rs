//! The composer uses the same shaped runs for hit testing, movement and IME geometry.
use super::*;
use gpui::{MouseDownEvent, TextLayout};

// Bound shaping cost even for a draft containing a single multi-megabyte line.
// These limits only affect the visible fragment, never the editable buffer.
fn fragment(text: &str, at: usize) -> Range<usize> {
    let lo = text.ceil_char_boundary(at.saturating_sub(8192));
    let hi = text.floor_char_boundary((at + 8192).min(text.len()));
    let before = &text[lo..at];
    let after = &text[at..hi];
    let start = before
        .rmatch_indices('\n')
        .nth(96)
        .or_else(|| {
            (lo != 0)
                .then(|| before.match_indices('\n').next())
                .flatten()
        })
        .map_or(lo, |(i, _)| lo + i + 1);
    let end = after
        .match_indices('\n')
        .nth(96)
        .or_else(|| {
            (hi < text.len())
                .then(|| after.rmatch_indices('\n').next())
                .flatten()
        })
        .map_or(hi, |(i, _)| at + i);
    start..end
}

#[derive(Clone)]
pub(super) struct Layout {
    text: TextLayout,
    span: Range<usize>,
    head: usize,
    width: Pixels,
}
impl Layout {
    pub(super) fn hit(&self, position: Point<Pixels>) -> usize {
        let mut local = position - self.text.bounds().origin;
        let height = self.text.line_height();
        let mut byte = self.span.start;
        // Include the top/bottom inset in the nearest visible row.
        local.y = local.y.clamp(
            px(0.),
            (self.text.bounds().size.height - px(0.5)).max(px(0.)),
        );
        for line in self.text.line_layouts() {
            let h = line.size(height).height;
            if local.y < h {
                local.y = local.y.max(px(0.));
                let i = line
                    .closest_index_for_position(local, height)
                    .unwrap_or_else(|i| i);
                return (byte + i).min(self.span.end);
            }
            local.y -= h;
            byte += line.len() + 1;
        }
        self.span.end
    }

    fn position(&self, index: usize) -> Option<Point<Pixels>> {
        if index < self.span.start || index > self.span.end {
            return None;
        }
        let local = index - self.span.start;
        let mut pos = self.text.position_for_index(local)?;
        // GPUI puts a shared wrap boundary at the end of the preceding
        // row. Use the downstream position when the caret starts a row.
        let h = self.text.line_height();
        let left = self.text.bounds().left();
        if pos.x > left && index < self.span.end && self.hit(point(left, pos.y + h * 1.5)) == index
        {
            pos = point(left, pos.y + h);
        }
        Some(pos)
    }
    pub(super) fn rect(&self, bytes: Range<usize>) -> Option<Bounds<Pixels>> {
        let start = self.position(bytes.start)?;
        let width = self
            .position(bytes.end)
            .filter(|end| end.y == start.y)
            .map_or(px(1.), |end| (end.x - start.x).max(px(1.)));
        Some(Bounds::new(start, size(width, self.text.line_height())))
    }
    fn reveal(&self, scroll: &gpui::ScrollHandle, window: &mut Window) {
        let Some(p) = self.position(self.head) else {
            return;
        };
        let bounds = scroll.bounds();
        let height = self.text.line_height();
        let delta = if p.y < bounds.top() {
            bounds.top() - p.y
        } else if p.y + height > bounds.bottom() {
            bounds.bottom() - p.y - height
        } else {
            return;
        };
        let y = (scroll.offset().y + delta).clamp(-scroll.max_offset().y, px(0.));
        if y != scroll.offset().y {
            scroll.set_offset(point(px(0.), y));
            window.request_animation_frame();
        }
    }
}

fn line_range(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    start..end
}
fn word_range(text: &str, at: usize) -> Range<usize> {
    let line = line_range(text, at);
    let hit = at.min(line.end.saturating_sub(1));
    text[line.clone()]
        .split_word_bound_indices()
        .find_map(|(i, word)| {
            let start = line.start + i;
            (hit < start + word.len()).then_some(start..start + word.len())
        })
        .unwrap_or(at..at)
}
impl NullwaveApp {
    pub(in crate::app) fn composer_input(
        &self,
        hint: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let focused =
            self.field == Field::Composer && self.panel.is_none() && self.gallery.is_none();
        let draft = self.buffer(Field::Composer);
        let (anchor, head) = if focused {
            self.input_endpoints()
        } else {
            (draft.len(), draft.len())
        };
        let selected = anchor.min(head)..anchor.max(head);
        let composing = focused && !self.marked.is_empty();
        let empty = draft.is_empty() && !composing;
        let mut styles = Vec::new();
        let (mut span, mut text, caret) = if composing {
            let start = fragment(draft, selected.start).start;
            let end = fragment(draft, selected.end).end;
            let mut text = draft[start..selected.start].to_owned();
            let mark = text.len()..text.len() + self.marked.len();
            text.push_str(&self.marked);
            text.push_str(&draft[selected.end..end]);
            styles.push((
                mark,
                gpui::HighlightStyle {
                    underline: Some(gpui::UnderlineStyle {
                        thickness: px(1.),
                        color: None,
                        wavy: false,
                    }),
                    ..Default::default()
                },
            ));
            (
                start..start + text.len(),
                text,
                selected.start + self.input_state.marked_selection.end,
            )
        } else {
            let span = fragment(draft, head);
            let start = selected.start.max(span.start);
            let end = selected.end.min(span.end);
            if start < end {
                styles.push((
                    start - span.start..end - span.start,
                    gpui::HighlightStyle {
                        background_color: Some(theme_tint(theme_accent(), 78).into()),
                        ..Default::default()
                    },
                ));
            }
            let text = draft[span.clone()].to_owned();
            (span, text, head)
        };
        let launch = self.chat().is_none();
        if empty {
            // The launcher's artwork supplies its own prompt until focused.
            text = if launch && !focused {
                String::new()
            } else {
                hint.to_owned()
            };
            span = 0..0;
        }
        let styled = gpui::StyledText::new(text).with_highlights(styles);
        let layout = Layout {
            text: styled.layout().clone(),
            span,
            head: caret,
            width: px(0.),
        };
        let click_layout = layout.clone();
        let scroll = if focused {
            self.input_state.scroll.clone()
        } else {
            gpui::ScrollHandle::new()
        };
        let last = self.input_state.layout.clone();
        let focus = self.focus.clone();
        let visible = focused && !self.input_state.hidden && (selected.is_empty() || composing);
        let line = self.typography.line(self.font_size);
        let min_height = if launch { 69. } else { 63. };
        div()
            .id(hint)
            .role(gpui::Role::TextInput)
            .aria_label(hint)
            .flex_1()
            .min_w_0()
            .relative()
            .cursor_text()
            .min_h(px(min_height))
            .flex()
            .flex_col()
            .max_h(px(if launch {
                69.
            } else {
                (line * 6.).clamp(100., 206.)
            }))
            .overflow_y_scroll()
            .overflow_x_hidden()
            .track_scroll(&scroll)
            .text_color(rgb(if empty { theme_muted() } else { theme_text() }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, event, w, cx| {
                    app.press_composer(event, &click_layout, w, cx);
                }),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .my_auto()
                    .pr(px(2.))
                    .whitespace_normal()
                    .child(styled),
            )
            .when(focused, |d| {
                d.child(self.input_target(cx)).child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, w, _| {
                            let mut layout = layout;
                            layout.width = scroll.bounds().size.width;
                            let previous = last.borrow_mut().replace(layout.clone());
                            if previous.is_none_or(|old| {
                                old.head != layout.head
                                    || old.span != layout.span
                                    || old.width != layout.width
                                    || old.text.bounds().size != layout.text.bounds().size
                            }) {
                                layout.reveal(&scroll, w);
                            }
                            if visible
                                && focus.is_focused(w)
                                && w.is_window_active()
                                && let Some(pos) = layout.position(caret)
                            {
                                let height = layout.text.line_height();
                                w.paint_quad(gpui::fill(
                                    Bounds::new(
                                        point(pos.x, pos.y + px(2.)),
                                        size(px(1.5), height - px(4.)),
                                    ),
                                    rgb(theme_accent()),
                                ));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }

    pub(in crate::app) fn update_input_caret(&mut self, window: &Window, cx: &mut Context<Self>) {
        let active = self.field == Field::Composer
            && self.focus.is_focused(window)
            && self.panel.is_none()
            && self.gallery.is_none()
            && self.selected().is_empty()
            && self.marked.is_empty()
            && window.is_visible()
            && window.is_window_active();
        if !active {
            self.input_state.timer = None;
            self.input_state.hidden = false;
        } else if self.input_state.timer.is_none() {
            self.input_state.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.input_state.timer = None;
                    app.input_state.hidden = !app.input_state.hidden;
                    cx.notify();
                });
            }));
        }
    }

    pub(super) fn move_input(&mut self, k: &gpui::Keystroke, cx: &mut Context<Self>) -> bool {
        let (anchor, head) = self.input_endpoints();
        let text = self.buffer(self.field);
        let key = k.key.as_str();
        let m = k.modifiers;
        let mut vertical_x = None;
        let target = match key {
            "up" | "down" if self.field != Field::Composer => return false,
            "up" if m.platform => 0,
            "down" if m.platform => text.len(),
            "up" | "down" => {
                let layout = self.input_state.layout.borrow();
                let Some(layout) = layout.as_ref() else {
                    return false;
                };
                let Some(p) = layout.position(head) else {
                    return false;
                };
                let h = layout.text.line_height();
                let x = self.input_state.vertical_x.unwrap_or(p.x);
                vertical_x = Some(x);
                let y = p.y + if key == "up" { -h * 0.5 } else { h * 1.5 };
                if y < layout.text.bounds().top() {
                    layout.span.start
                } else {
                    layout.hit(point(x, y))
                }
            }
            "home" => 0,
            "end" => text.len(),
            "left" if m.platform => line_range(text, head).start,
            "right" if m.platform => line_range(text, head).end,
            "left" if !m.shift && anchor != head => anchor.min(head),
            "right" if !m.shift && anchor != head => anchor.max(head),
            "left" if m.alt => text[..head]
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(i, _)| i),
            "right" if m.alt => text[head..]
                .unicode_word_indices()
                .next()
                .map_or(text.len(), |(i, word)| head + i + word.len()),
            "left" => text[..head]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i),
            "right" => head + text[head..].graphemes(true).next().map_or(0, str::len),
            _ => return false,
        };
        let target = text.floor_char_boundary(target);
        self.select_input(if m.shift { anchor } else { target }, target);
        self.input_state.vertical_x = vertical_x;
        if self.field == Field::Composer {
            self.complete(cx);
        }
        true
    }

    fn press_composer(
        &mut self,
        event: &MouseDownEvent,
        layout: &Layout,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_collaboration_budget(cx);
        self.focus(Field::Composer);
        self.composer_image_menu = false;
        w.focus(&self.focus, cx);
        self.marked.clear();
        let text = self.buffer(Field::Composer);
        let at = text.floor_char_boundary(layout.hit(event.position));
        let range = match event.click_count {
            2 => word_range(text, at),
            3.. => line_range(text, at),
            _ if event.modifiers.shift => self.input_endpoints().0..at,
            _ => at..at,
        };
        self.select_input(range.start, range.end);
        self.input_state.dragging = event.click_count == 1;
        self.complete(cx);
        w.notify_text_selection_changed(&self.focus);
        cx.stop_propagation();
        cx.notify();
    }
    pub(in crate::app) fn drag_composer(
        &mut self,
        event: &gpui::MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.field != Field::Composer
            || !self.input_state.dragging
            || event.pressed_button != Some(MouseButton::Left)
        {
            return;
        }
        let Some(layout) = self.input_state.layout.borrow().clone() else {
            return;
        };
        let at = self
            .buffer(self.field)
            .floor_char_boundary(layout.hit(event.position));
        let (anchor, head) = self.input_endpoints();
        if at != head {
            self.select_input(anchor, at);
            self.picker = Default::default();
            w.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }
    pub(in crate::app) fn end_composer_drag(&mut self) {
        self.input_state.dragging = false;
    }
}
