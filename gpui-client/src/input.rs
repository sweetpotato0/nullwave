//! Native GPUI text input. The same wrapped layout drives drawing, hit testing and IME geometry.
use gpui::{
    Action, App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontWeight, HighlightStyle,
    KeyBinding, MouseButton, MouseDownEvent, Pixels, Point, Role, ScrollHandle, SharedString,
    StrikethroughStyle, StyledText, TextLayout, UTF16Selection, UnderlineStyle, Window, canvas,
    combine_highlights, div, fill, point, prelude::*, px, rgb, rgba, size,
};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq)]
pub enum InputMode {
    Composer,
    Editor,
}

pub enum InputEvent {
    Changed,
    SelectionChanged,
    Submit(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
    WordLeft,
    WordRight,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = nullwave_input, no_json)]
enum Edit {
    Move(Destination, bool),
    Erase(Destination),
    All,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Return,
    Newline,
}

pub fn init(cx: &mut App) {
    use Destination::*;
    let context = Some("NullwaveTextInput");
    cx.bind_keys(
        [
            ("backspace", Edit::Erase(Left)),
            ("delete", Edit::Erase(Right)),
            ("alt-backspace", Edit::Erase(WordLeft)),
            ("cmd-backspace", Edit::Erase(LineStart)),
            ("cmd-a", Edit::All),
            ("cmd-c", Edit::Copy),
            ("cmd-x", Edit::Cut),
            ("cmd-v", Edit::Paste),
            ("cmd-z", Edit::Undo),
            ("cmd-shift-z", Edit::Redo),
            ("enter", Edit::Return),
            ("shift-enter", Edit::Newline),
        ]
        .map(|(key, edit)| KeyBinding::new(key, edit, context)),
    );
    for (key, extended, to) in [
        ("left", "shift-left", Left),
        ("right", "shift-right", Right),
        ("up", "shift-up", Up),
        ("down", "shift-down", Down),
        ("alt-left", "alt-shift-left", WordLeft),
        ("alt-right", "alt-shift-right", WordRight),
        ("cmd-left", "cmd-shift-left", LineStart),
        ("cmd-right", "cmd-shift-right", LineEnd),
        ("cmd-up", "cmd-shift-up", Start),
        ("cmd-down", "cmd-shift-down", End),
        ("home", "shift-home", Start),
        ("end", "shift-end", End),
    ] {
        cx.bind_keys([
            KeyBinding::new(key, Edit::Move(to, false), context),
            KeyBinding::new(extended, Edit::Move(to, true), context),
        ]);
    }
}

struct Change {
    start: usize,
    before: String,
    after: String,
}

type SyntaxSpans = Vec<(Range<usize>, HighlightStyle)>;
type Highlighter = fn(&str, &str) -> SyntaxSpans;

pub struct TextInput {
    mode: InputMode,
    placeholder: SharedString,
    focus: FocusHandle,
    content: String,
    display_text: Option<SharedString>,
    highlighter: Option<(String, Highlighter)>,
    syntax: Option<SyntaxSpans>,
    // UTF-8 byte offsets internally; macOS's IME protocol uses UTF-16.
    anchor: usize,
    head: usize,
    marked: Option<Range<usize>>,
    layout: Option<TextLayout>,
    scroll: ScrollHandle,
    reveal_cursor: bool,
    dragging: bool,
    undo: Vec<Change>,
    redo: Vec<Change>,
    composition: Option<(usize, String)>,
    read_only: bool,
}

impl EventEmitter<InputEvent> for TextInput {}
impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn byte_offset(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (index, ch) in text.char_indices() {
        if count >= units {
            return index;
        }
        count += ch.len_utf16();
    }
    text.len()
}

fn ordered_prefix(line: &str) -> Option<(&str, &str)> {
    let item = line.trim_start_matches([' ', '\t']);
    let digits = item.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || !item[digits..].starts_with(". ") {
        return None;
    }
    Some((&line[..line.len() - item.len()], &item[..digits]))
}

fn line_break(mode: InputMode, before_selection: &str) -> String {
    if mode == InputMode::Composer {
        let line = before_selection.rsplit('\n').next().unwrap_or_default();
        if let Some((indent, digits)) = ordered_prefix(line) {
            return format!("\n{indent}{}. ", increment_digits(digits));
        }
    }
    "\n".to_owned()
}

fn increment_digits(digits: &str) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    for digit in bytes.iter_mut().rev() {
        if *digit < b'9' {
            *digit += 1;
            return String::from_utf8(bytes).expect("ordered list prefixes contain ASCII digits");
        }
        *digit = b'0';
    }
    bytes.insert(0, b'1');
    String::from_utf8(bytes).expect("ordered list prefixes contain ASCII digits")
}

/// Applies Markdown styling to the source while keeping its original byte offsets,
/// so selection, IME composition and editing continue to work on the pasted text.
pub fn markdown_highlights(source: &str) -> SyntaxSpans {
    let mut spans = Vec::new();
    let (mut heading, mut quote, mut strong, mut emphasis, mut strike, mut link, mut code_block) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES;

    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        match &event {
            Event::Start(tag) => match tag {
                Tag::Heading { .. } => heading += 1,
                Tag::BlockQuote(_) => quote += 1,
                Tag::Strong => strong += 1,
                Tag::Emphasis => emphasis += 1,
                Tag::Strikethrough => strike += 1,
                Tag::Link { .. } => link += 1,
                Tag::CodeBlock(_) => code_block += 1,
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => heading = heading.saturating_sub(1),
                TagEnd::BlockQuote(_) => quote = quote.saturating_sub(1),
                TagEnd::Strong => strong = strong.saturating_sub(1),
                TagEnd::Emphasis => emphasis = emphasis.saturating_sub(1),
                TagEnd::Strikethrough => strike = strike.saturating_sub(1),
                TagEnd::Link => link = link.saturating_sub(1),
                TagEnd::CodeBlock => code_block = code_block.saturating_sub(1),
                _ => {}
            },
            Event::Text(_) | Event::Code(_) | Event::TaskListMarker(_) => {
                if !range.is_empty() {
                    let inline_code = matches!(event, Event::Code(_));
                    let task_marker = matches!(event, Event::TaskListMarker(_));
                    let styled_range = if let Event::Code(value) = &event {
                        let source_range = &source[range.clone()];
                        source_range
                            .find(value.as_ref())
                            .map(|offset| {
                                let start = range.start + offset;
                                start..start + value.len()
                            })
                            .unwrap_or(range.clone())
                    } else {
                        range.clone()
                    };
                    let style = HighlightStyle {
                        color: Some(if inline_code || code_block > 0 {
                            rgb(0x86c7ff).into()
                        } else if heading > 0 || task_marker {
                            rgb(0x9de8c7).into()
                        } else if link > 0 {
                            rgb(0x8db8ff).into()
                        } else if quote > 0 {
                            rgb(0xb5c4ba).into()
                        } else {
                            rgb(0xe1ebe4).into()
                        }),
                        background_color: (inline_code || code_block > 0)
                            .then_some(rgb(0x14241f).into()),
                        font_weight: (heading > 0 || strong > 0 || task_marker)
                            .then_some(FontWeight::SEMIBOLD),
                        font_style: (emphasis > 0).then_some(gpui::FontStyle::Italic),
                        underline: (link > 0).then_some(UnderlineStyle {
                            thickness: px(1.),
                            ..Default::default()
                        }),
                        strikethrough: (strike > 0).then_some(StrikethroughStyle::default()),
                        ..Default::default()
                    };
                    spans.push((styled_range, style));
                }
            }
            _ => {}
        }
    }

    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        if let Some((indent, digits)) = ordered_prefix(body) {
            let start = offset + indent.len();
            spans.push((
                start..start + digits.len() + 1,
                HighlightStyle {
                    color: Some(rgb(0x82dfce).into()),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
            ));
        }
        let trimmed = body.trim_start_matches([' ', '\t']);
        let prefix_bytes = body.len() - trimmed.len();
        let heading_marks = trimmed.bytes().take_while(|byte| *byte == b'#').count();
        if (1..=6).contains(&heading_marks) && trimmed.as_bytes().get(heading_marks) == Some(&b' ')
        {
            spans.push((
                offset + prefix_bytes..offset + prefix_bytes + heading_marks + 1,
                HighlightStyle {
                    color: Some(rgb(0x708a81).into()),
                    ..Default::default()
                },
            ));
        }
        offset += line.len();
    }
    spans.sort_by_key(|(range, _)| range.start);
    spans
}

impl TextInput {
    pub fn new(
        mode: InputMode,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            mode,
            placeholder: placeholder.into(),
            focus: cx.focus_handle(),
            content: String::new(),
            display_text: None,
            highlighter: None,
            syntax: None,
            anchor: 0,
            head: 0,
            marked: None,
            layout: None,
            scroll: ScrollHandle::new(),
            reveal_cursor: false,
            dragging: false,
            undo: Vec::new(),
            redo: Vec::new(),
            composition: None,
            read_only: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn selection_range(&self) -> Option<Range<usize>> {
        let range = self.selection();
        (!range.is_empty()).then_some(range)
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            cx.notify();
        }
    }

    pub fn set_highlighter(
        &mut self,
        language: String,
        highlight: Highlighter,
        cx: &mut Context<Self>,
    ) {
        self.highlighter = Some((language, highlight));
        self.syntax = None;
        cx.notify();
    }

    pub fn set_text(&mut self, content: impl Into<String>, cx: &mut Context<Self>) {
        let content = content.into();
        if self.content == content {
            return;
        }
        self.content = content;
        self.head = if self.mode == InputMode::Editor {
            0
        } else {
            self.content.len()
        };
        self.anchor = self.head;
        self.undo.clear();
        self.redo.clear();
        self.marked = None;
        self.composition = None;
        self.layout = None;
        self.display_text = None;
        self.syntax = None;
        self.reveal_cursor = true;
        cx.notify();
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    fn byte_range(&self, units: Range<usize>) -> Range<usize> {
        byte_offset(&self.content, units.start)
            ..byte_offset(&self.content, units.end.max(units.start))
    }
    fn units(&self, bytes: Range<usize>) -> Range<usize> {
        let start = self.content[..bytes.start].encode_utf16().count();
        start..start + self.content[bytes].encode_utf16().count()
    }

    fn moved(&mut self, target: usize, extend: bool, window: &Window, cx: &mut Context<Self>) {
        self.head = target;
        if !extend {
            self.anchor = target;
        }
        self.reveal_cursor = true;
        window.notify_text_selection_changed(&self.focus);
        cx.emit(InputEvent::SelectionChanged);
        cx.notify();
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.layout = None;
        self.display_text = None;
        self.syntax = None;
        self.reveal_cursor = true;
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        self.content.replace_range(range.clone(), text);
        self.head = range.start + text.len();
        self.anchor = self.head;
    }

    fn remember(&mut self, start: usize, before: String, after: &str) {
        if before != after {
            self.redo.clear();
            self.undo.push(Change {
                start,
                before,
                after: after.to_owned(),
            });
        }
    }

    fn history(&mut self, redo: bool, window: &Window, cx: &mut Context<Self>) {
        let change = if redo {
            self.redo.pop()
        } else {
            self.undo.pop()
        };
        let Some(change) = change else { return };
        let (old, new) = if redo {
            (&change.before, &change.after)
        } else {
            (&change.after, &change.before)
        };
        self.replace(change.start..change.start + old.len(), new);
        if redo {
            self.undo.push(change)
        } else {
            self.redo.push(change)
        }
        self.changed(window, cx);
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some(layout) = &self.layout else {
            return self.head;
        };
        let index = layout
            .index_for_position(position)
            .unwrap_or_else(|nearest| nearest);
        index.min(self.content.len())
    }

    fn destination(&self, dest: Destination) -> usize {
        let before = &self.content[..self.head];
        let after = &self.content[self.head..];
        match dest {
            Destination::Left => before
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i),
            Destination::Right => self.head + after.graphemes(true).next().map_or(0, str::len),
            Destination::WordLeft => before
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(i, _)| i),
            Destination::WordRight => {
                self.head
                    + after
                        .unicode_word_indices()
                        .next()
                        .map_or(after.len(), |(i, w)| i + w.len())
            }
            Destination::LineStart => before.rfind('\n').map_or(0, |i| i + 1),
            Destination::LineEnd => self.head + after.find('\n').unwrap_or(after.len()),
            Destination::Start => 0,
            Destination::End => self.content.len(),
            Destination::Up | Destination::Down => {
                let Some(layout) = &self.layout else {
                    return self.head;
                };
                let Some(pos) = layout.position_for_index(self.head) else {
                    return self.head;
                };
                let rows = if dest == Destination::Up { -0.5 } else { 1.5 };
                self.index_at(point(pos.x, pos.y + layout.line_height() * rows))
            }
        }
    }

    fn edit(&mut self, action: &Edit, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only && !matches!(action, Edit::Move(_, _) | Edit::All | Edit::Copy) {
            return;
        }
        if self.marked.is_some() {
            cx.propagate();
            return;
        }
        let range = self.selection();
        match *action {
            Edit::Move(dest, extend) => {
                let target = match (dest, extend, range.is_empty()) {
                    (Destination::Left, false, false) => range.start,
                    (Destination::Right, false, false) => range.end,
                    _ => self.destination(dest),
                };
                self.moved(target, extend, window, cx);
            }
            Edit::Erase(dest) => {
                if range.is_empty() {
                    self.anchor = self.destination(dest);
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            Edit::All => {
                self.anchor = 0;
                self.moved(self.content.len(), true, window, cx);
            }
            Edit::Copy | Edit::Cut => {
                if !range.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.content[range].to_owned(),
                    ));
                    if *action == Edit::Cut {
                        self.replace_text_in_range(None, "", window, cx);
                    }
                }
            }
            Edit::Paste => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste(item, window, cx);
                }
            }
            Edit::Undo | Edit::Redo => self.history(*action == Edit::Redo, window, cx),
            Edit::Return if self.mode == InputMode::Composer => {
                if !self.content.trim().is_empty() {
                    cx.emit(InputEvent::Submit(self.content.clone()));
                }
            }
            Edit::Newline | Edit::Return => {
                let text = line_break(self.mode, &self.content[..range.start]);
                self.replace_text_in_range(None, &text, window, cx);
            }
        }
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        window.request_virtual_keyboard();
        let at = self.index_at(event.position);
        match event.click_count {
            2 => {
                let word = self
                    .content
                    .split_word_bound_indices()
                    .find(|(i, word)| *i <= at && at < *i + word.len());
                let (start, end) = word.map_or((at, at), |(i, w)| (i, i + w.len()));
                self.anchor = start;
                self.moved(end, true, window, cx);
            }
            3.. => {
                self.head = at;
                self.anchor = self.destination(Destination::LineStart);
                self.moved(self.destination(Destination::LineEnd), true, window, cx);
            }
            _ => self.moved(at, event.modifiers.shift, window, cx),
        }
        self.dragging = true;
        cx.stop_propagation();
    }
}

impl EntityInputHandler for TextInput {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.units(self.selection()),
            reversed: self.head < self.anchor,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.byte_range(range);
        self.anchor = range.start;
        self.moved(range.end, true, window, cx);
    }
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.byte_range(range);
        *actual = Some(self.units(bytes.clone()));
        Some(self.content[bytes].to_owned())
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| self.units(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(range), Some((start, before))) = (self.marked.take(), self.composition.take())
        {
            let after = self.content[range].to_owned();
            self.remember(start, before, &after);
            window.notify_text_input_changed(&self.focus);
            cx.notify();
        }
    }
    fn replace_text_in_range(
        &mut self,
        units: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let range = units
            .map(|r| self.byte_range(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        if self.marked.as_ref().is_some_and(|m| *m != range) {
            self.unmark_text(window, cx);
        }
        let (start, before) = self
            .composition
            .take()
            .unwrap_or_else(|| (range.start, self.content[range.clone()].to_owned()));
        self.remember(start, before, text);
        self.marked = None;
        self.replace(range, text);
        self.changed(window, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        units: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let range = units
            .map(|r| self.byte_range(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        if self.marked.as_ref().is_some_and(|m| *m != range) {
            self.unmark_text(window, cx);
        }
        if self.composition.is_none() {
            self.composition = Some((range.start, self.content[range.clone()].to_owned()));
        }
        let start = range.start;
        self.replace(range, text);
        self.marked = Some(start..start + text.len());
        if let Some(selected) = selected {
            self.anchor = start + byte_offset(text, selected.start);
            self.head = start + byte_offset(text, selected.end);
        }
        if text.is_empty() {
            self.unmark_text(window, cx);
        }
        self.changed(window, cx);
    }
    fn bounds_for_range(
        &mut self,
        units: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let Some(layout) = &self.layout else {
            return Some(bounds);
        };
        let range = self.byte_range(units);
        let from = layout.position_for_index(range.start)?;
        let end = layout.position_for_index(range.end).unwrap_or(from);
        let right = if end.y == from.y {
            end.x
        } else {
            bounds.right()
        };
        Some(Bounds::new(
            from,
            size((right - from.x).max(px(1.)), layout.line_height()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content[..self.index_at(p)].encode_utf16().count())
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut highlights = if let Some((language, highlight)) = self.highlighter.as_ref() {
            self.syntax
                .get_or_insert_with(|| highlight(&self.content, language))
                .clone()
        } else {
            Vec::new()
        };
        if self.content.is_empty() {
            highlights.push((
                0..self.placeholder.len(),
                HighlightStyle {
                    fade_out: Some(0.48),
                    ..Default::default()
                },
            ));
        } else if self.mode == InputMode::Composer {
            highlights.extend(markdown_highlights(&self.content));
            let mut offset = 0;
            for line in self.content.split('\n') {
                if let Some((indent, digits)) = ordered_prefix(line) {
                    let start = offset + indent.len();
                    highlights.push((
                        start..start + digits.len() + 1,
                        HighlightStyle {
                            font_weight: Some(FontWeight::SEMIBOLD),
                            color: Some(rgb(0x82dfce).into()),
                            ..Default::default()
                        },
                    ));
                }
                offset += line.len() + 1;
            }
        }
        let mut overlays = vec![(
            self.selection(),
            HighlightStyle {
                background_color: Some(rgba(0x418fae96).into()),
                ..Default::default()
            },
        )];
        if let Some(marked) = self.marked.clone() {
            overlays.push((
                marked,
                HighlightStyle {
                    underline: Some(UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ));
        }
        let content = self
            .display_text
            .get_or_insert_with(|| self.content.clone().into())
            .clone();
        let display: SharedString = if self.content.is_empty() {
            self.placeholder.clone()
        } else {
            content.clone()
        };
        let text =
            StyledText::new(display).with_highlights(combine_highlights(highlights, overlays));
        let layout = text.layout().clone();
        let focus = self.focus.clone();
        let field = cx.entity();
        let scroll = self.scroll.clone();
        let reveal = std::mem::take(&mut self.reveal_cursor);
        let head = self.head;
        let caret = focus.is_focused(window) && self.selection().is_empty();
        let cursor_layer = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, field.clone()), cx);
                if let Some(pos) = layout.position_for_index(head) {
                    let height = layout.line_height();
                    if caret {
                        window.paint_quad(fill(
                            Bounds::new(pos, size(px(1.5), height)),
                            window.text_style().color,
                        ));
                    }
                    if reveal && focus.is_focused(window) {
                        let view = scroll.bounds();
                        let delta = if pos.y < view.top() {
                            view.top() - pos.y
                        } else if pos.y + height > view.bottom() {
                            view.bottom() - pos.y - height
                        } else {
                            px(0.)
                        };
                        if delta != px(0.) {
                            let current = scroll.offset();
                            scroll.set_offset(point(
                                current.x,
                                (current.y + delta).clamp(-scroll.max_offset().y, px(0.)),
                            ));
                            window.request_animation_frame();
                        }
                    }
                }
                field.update(cx, |field, _| field.layout = Some(layout));
            },
        )
        .absolute()
        .inset_0();
        div()
            .id("native-text-input")
            .size_full()
            .min_h_0()
            .min_w_0()
            .key_context("NullwaveTextInput")
            .track_focus(&self.focus)
            .role(Role::MultilineTextInput)
            .aria_label(self.placeholder.clone())
            .aria_value(content)
            .cursor(CursorStyle::IBeam)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_action(cx.listener(Self::edit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                    if this.dragging && event.pressed_button == Some(MouseButton::Left) {
                        this.moved(this.index_at(event.position), true, window, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_h(px(20.))
                    .child(text)
                    .child(cursor_layer),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_continues_a_list_at_the_insertion_point() {
        for (before, after) in [
            ("1. ", "\n2. "),
            ("1. 第一项", "\n2. "),
            ("第 1. 项", "\n"),
            (
                "10. todo\n  999999999999999999999. 下一项",
                "\n  1000000000000000000000. ",
            ),
            ("plain", "\n"),
            ("9.8 times", "\n"),
            ("1.missing space", "\n"),
        ] {
            assert_eq!(line_break(InputMode::Composer, before), after);
        }
        assert_eq!(line_break(InputMode::Editor, "1. code"), "\n");
    }

    #[test]
    fn ime_offsets_preserve_unicode_boundaries() {
        let text = "a汉🙂b";
        assert_eq!(byte_offset(text, 2), 4);
        assert_eq!(byte_offset(text, 4), 8);
        assert_eq!(byte_offset(text, usize::MAX), text.len());
    }

    #[test]
    fn markdown_highlights_keep_source_offsets_and_color_semantics() {
        let source = "# Heading\n\n**bold** and `code`\n\n1. first\n2. second";
        let spans = markdown_highlights(source);
        assert!(spans.iter().all(|(range, _)| range.end <= source.len()));
        assert!(spans.iter().any(|(range, style)| {
            &source[range.clone()] == "bold" && style.font_weight == Some(FontWeight::SEMIBOLD)
        }));
        assert!(spans.iter().any(|(range, style)| {
            &source[range.clone()] == "code" && style.background_color.is_some()
        }));
        assert!(spans.iter().any(|(range, style)| {
            &source[range.clone()] == "1." && style.color == Some(rgb(0x82dfce).into())
        }));
    }
}
