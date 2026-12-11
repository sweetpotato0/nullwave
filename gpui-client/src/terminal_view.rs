//! A cell-aligned GPU terminal. The PTY owns the screen, including its colors and cursor.
use crate::{
    appearance::Colors,
    session::{TerminalSession, TerminalSize},
};
use gpui::{prelude::*, *};
use std::ops::Range;
use vt100::{Color as VtColor, Screen};

actions!(nullwave_terminal, [PasteTerminal, CopyTerminal]);
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-v", PasteTerminal, Some("NullwaveTerminal")),
        KeyBinding::new("cmd-c", CopyTerminal, Some("NullwaveTerminal")),
    ]);
}

const ANSI16: [u32; 16] = [
    0x1b1e21, 0xcd3131, 0x0dbc79, 0xe5c07b, 0x528bff, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x707880,
    0xf14c4c, 0x52db98, 0xf5f543, 0x7aa2ff, 0xe07ade, 0x29b8db, 0xffffff,
];
fn ansi(color: VtColor, default: Hsla) -> Hsla {
    let value = match color {
        VtColor::Default => return default,
        VtColor::Rgb(r, g, b) => (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b),
        VtColor::Idx(i @ 0..=15) => ANSI16[usize::from(i)],
        VtColor::Idx(i @ 16..=231) => {
            let i = i - 16;
            let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * u32::from(n) };
            level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
        }
        VtColor::Idx(i) => u32::from(8 + (i - 232) * 10) * 0x010101,
    };
    rgb(value).into()
}

#[derive(Clone, Copy)]
struct Grid {
    area: Bounds<Pixels>,
    cell: Pixels,
    height: Pixels,
    font: Pixels,
}
impl Grid {
    fn measured(bounds: Bounds<Pixels>, window: &Window) -> Self {
        let style = window.text_style();
        let font = style.font_size.to_pixels(window.rem_size());
        let cell = window
            .text_system()
            .shape_line("M".into(), font, &[style.to_run(1)], None)
            .width
            .max(px(1.));
        Self {
            area: bounds,
            cell,
            height: window.line_height().max(px(1.)),
            font,
        }
    }
    fn pty_size(self) -> TerminalSize {
        let scale = |a: Pixels, b: Pixels| (a / b).floor().clamp(1., 1024.) as u16;
        TerminalSize {
            rows: scale(self.area.size.height, self.height),
            cols: scale(self.area.size.width, self.cell),
            pixel_width: f32::from(self.area.size.width) as u16,
            pixel_height: f32::from(self.area.size.height) as u16,
        }
    }
    fn position(self, (row, col): (u16, u16)) -> Point<Pixels> {
        self.area.origin + point(self.cell * f32::from(col), self.height * f32::from(row))
    }
    fn address(self, p: Point<Pixels>) -> (u16, u16) {
        let p = p - self.area.origin;
        let size = self.pty_size();
        (
            ((p.y / self.height).floor() as u16).min(size.rows - 1),
            ((p.x / self.cell).floor() as u16).min(size.cols - 1),
        )
    }
    fn fit(mut self, screen: &Screen) -> Self {
        let (r, c) = screen.size();
        let factor = (self.area.size.width / (self.cell * f32::from(c)))
            .min(self.area.size.height / (self.height * f32::from(r)))
            .clamp(0.01, 1.);
        self.cell *= factor;
        self.font *= factor;
        self.height *= factor;
        self
    }
}
type Address = (u16, u16);

#[derive(Clone, PartialEq)]
struct Ink {
    fg: Hsla,
    bg: Option<Hsla>,
    bold: bool,
    italic: bool,
    underline: bool,
}

fn cell_ink(cell: &vt100::Cell, base: Hsla, text: Hsla, selected: bool) -> Ink {
    let mut fg = ansi(cell.fgcolor(), text);
    let mut bg = (cell.bgcolor() != VtColor::Default).then(|| ansi(cell.bgcolor(), base));
    if cell.inverse() {
        let old = fg;
        fg = bg.unwrap_or(base);
        bg = Some(old);
    }
    if cell.dim() {
        fg = fg.opacity(0.64);
    }
    if selected {
        bg = Some(rgb(0x325768).into());
    }
    Ink {
        fg,
        bg,
        bold: cell.bold(),
        italic: cell.italic(),
        underline: cell.underline(),
    }
}

fn paint_screen(
    screen: &Screen,
    grid: Grid,
    base: Hsla,
    selected: Option<Range<Address>>,
    window: &mut Window,
    cx: &mut App,
) {
    let style = window.text_style();
    let (rows, cols) = screen.size();
    for row in 0..rows {
        let mut start = 0;
        while start < cols {
            let Some(cell) = screen.cell(row, start) else {
                break;
            };
            if cell.is_wide_continuation() {
                start += 1;
                continue;
            }
            let ink_at = |col| {
                screen.cell(row, col).map(|c| {
                    cell_ink(
                        c,
                        base,
                        style.color,
                        selected.as_ref().is_some_and(|r| r.contains(&(row, col))),
                    )
                })
            };
            let ink = ink_at(start).unwrap();
            let mut text = String::new();
            let mut end = start;
            // Keep each double-width glyph at its terminal column. ASCII in the
            // same style is shaped as one span (most rows need just one draw).
            while end < cols {
                let Some(next) = screen.cell(row, end) else {
                    break;
                };
                if next.is_wide_continuation()
                    || (end != start && (next.is_wide() || ink_at(end).as_ref() != Some(&ink)))
                {
                    break;
                }
                if next.has_contents() {
                    text.push_str(next.contents())
                } else {
                    text.push(' ')
                }
                end += if next.is_wide() { 2 } else { 1 };
                if next.is_wide() {
                    break;
                }
            }
            let origin = grid.position((row, start));
            if let Some(bg) = ink.bg {
                window.paint_quad(fill(
                    Bounds::new(
                        origin,
                        size(grid.cell * f32::from(end - start), grid.height),
                    ),
                    bg,
                ));
            }
            let visible = if ink.underline {
                text.as_str()
            } else {
                text.trim_end_matches(' ')
            };
            if !visible.is_empty() {
                let mut run = style.to_run(visible.len());
                run.color = ink.fg;
                if ink.bold {
                    run.font.weight = FontWeight::BOLD;
                }
                if ink.italic {
                    run.font.style = FontStyle::Italic;
                }
                run.underline = ink.underline.then(|| UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                });
                let line = window.text_system().shape_line(
                    visible.to_owned().into(),
                    grid.font,
                    &[run],
                    (!cell.is_wide()).then_some(grid.cell),
                );
                let _ = line.paint(origin, grid.height, TextAlign::Left, None, window, cx);
            }
            start = end;
        }
    }
}

pub fn preview(terminal: &TerminalSession, colors: Colors) -> Div {
    let screen = terminal.screen().ok();
    div()
        .size_full()
        .overflow_hidden()
        .text_color(colors.text)
        .bg(colors.base)
        .child(
            canvas(
                |_, _, _| (),
                move |area, (), window, cx| {
                    if let Some(screen) = screen {
                        let grid = Grid::measured(area, window).fit(&screen);
                        paint_screen(&screen, grid, colors.base, None, window, cx);
                        if !screen.hide_cursor() {
                            window.paint_quad(fill(
                                Bounds::new(
                                    grid.position(screen.cursor_position()),
                                    size(px(1.), grid.height),
                                ),
                                colors.accent,
                            ));
                        }
                    }
                },
            )
            .size_full(),
        )
}

fn key_bytes(key: &Keystroke, application_cursor: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    if m.platform {
        return None;
    }
    let code = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let seq = match key.key.as_str() {
        "enter" if m.shift => "\x1b[13;2u".to_owned(),
        "enter" => if m.alt { "\x1b\r" } else { "\r" }.into(),
        "tab" => if m.shift { "\x1b[Z" } else { "\t" }.into(),
        "escape" => "\x1b".into(),
        "backspace" => if m.alt { "\x1b\x7f" } else { "\x7f" }.into(),
        "up" | "down" | "right" | "left" | "home" | "end" => {
            let suffix = match key.key.as_str() {
                "up" => 'A',
                "down" => 'B',
                "right" => 'C',
                "left" => 'D',
                "home" => 'H',
                _ => 'F',
            };
            if code > 1 {
                format!("\x1b[1;{code}{suffix}")
            } else if application_cursor {
                format!("\x1bO{suffix}")
            } else {
                format!("\x1b[{suffix}")
            }
        }
        "insert" | "delete" | "pageup" | "pagedown" => {
            let num = match key.key.as_str() {
                "insert" => 2,
                "delete" => 3,
                "pageup" => 5,
                _ => 6,
            };
            if code > 1 {
                format!("\x1b[{num};{code}~")
            } else {
                format!("\x1b[{num}~")
            }
        }
        k if k.starts_with('f') && k[1..].parse::<usize>().is_ok() => {
            let n = k[1..].parse::<usize>().ok()?;
            match n {
                1..=4 => {
                    let suffix = char::from(b'P' + (n - 1) as u8);
                    if code > 1 {
                        format!("\x1b[1;{code}{suffix}")
                    } else {
                        format!("\x1bO{suffix}")
                    }
                }
                5..=12 => {
                    let num = [15, 17, 18, 19, 20, 21, 23, 24][n - 5];
                    if code > 1 {
                        format!("\x1b[{num};{code}~")
                    } else {
                        format!("\x1b[{num}~")
                    }
                }
                _ => return None,
            }
        }
        k if m.control => {
            let c = match k {
                "space" | "@" | "2" => 0,
                "?" | "8" => 127,
                _ if k.len() == 1
                    && (b'@'..=b'_').contains(&k.as_bytes()[0].to_ascii_uppercase()) =>
                {
                    k.as_bytes()[0] & 0x1f
                }
                _ => return None,
            };
            return Some(vec![c]);
        }
        // All printable characters are delivered by the native input manager.
        _ => return None,
    };
    Some(seq.into_bytes())
}

pub struct TerminalView {
    pub terminal: TerminalSession,
    focus: FocusHandle,
    grid: Option<Grid>,
    cursor: Address,
    last_size: Option<TerminalSize>,
    application_cursor: bool,
    bracketed_paste: bool,
    marked: String,
    ime_selection: Range<usize>,
    selection: Option<(Address, Address)>,
    scrollback: usize,
    error: Option<String>,
}
impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl TerminalView {
    pub fn new(terminal: TerminalSession, cx: &mut Context<Self>) -> Self {
        Self {
            terminal,
            focus: cx.focus_handle(),
            grid: None,
            cursor: (0, 0),
            last_size: None,
            application_cursor: false,
            bracketed_paste: false,
            marked: String::new(),
            ime_selection: 0..0,
            selection: None,
            scrollback: 0,
            error: None,
        }
    }
    fn write(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.selection = None;
        self.scrollback = 0;
        if let Err(error) = self.terminal.write(bytes) {
            self.error = Some(error.to_string())
        }
        cx.notify();
    }
    fn input(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_empty()
            && let Some(bytes) = key_bytes(&ev.keystroke, self.application_cursor)
        {
            self.write(&bytes, cx);
            window.prevent_default();
            cx.stop_propagation();
        }
    }
    fn paste_clipboard(&mut self, _: &PasteTerminal, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            self.paste(item, window, cx)
        }
    }
    fn selection_range(&self) -> Option<Range<Address>> {
        let (a, b) = self.selection?;
        if a == b {
            return None;
        }
        let end = a.max(b);
        Some(a.min(b)..(end.0, end.1.saturating_add(1)))
    }
    fn copy(&mut self, _: &CopyTerminal, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.selection_range()
            && let Ok(mut screen) = self.terminal.screen()
        {
            screen.set_scrollback(self.scrollback);
            cx.write_to_clipboard(ClipboardItem::new_string(
                screen.contents_between(r.start.0, r.start.1, r.end.0, r.end.1),
            ));
        }
    }
}

fn byte_at_utf16(s: &str, offset: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= offset {
            return i;
        }
        n += c.len_utf16()
    }
    s.len()
}
impl EntityInputHandler for TerminalView {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.ime_selection.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let len = self.marked.encode_utf16().count();
        let r = range.start.min(len)..range.end.min(len);
        *actual = Some(r.clone());
        self.marked
            .get(byte_at_utf16(&self.marked, r.start)..byte_at_utf16(&self.marked, r.end))
            .map(str::to_owned)
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let committed = std::mem::take(&mut self.marked);
        self.ime_selection = 0..0;
        if !committed.is_empty() {
            self.write(committed.as_bytes(), cx)
        }
        window.notify_text_input_changed(&self.focus);
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        self.ime_selection = 0..0;
        self.write(text.as_bytes(), cx);
        window.notify_text_input_changed(&self.focus);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = range
            .map(|r| byte_at_utf16(&self.marked, r.start)..byte_at_utf16(&self.marked, r.end))
            .unwrap_or(0..self.marked.len());
        let start = self.marked[..target.start].encode_utf16().count();
        self.marked.replace_range(target, text);
        self.ime_selection = selected
            .map(|r| {
                start + r.start.min(text.encode_utf16().count())
                    ..start + r.end.min(text.encode_utf16().count())
            })
            .unwrap_or_else(|| {
                let n = start + text.encode_utf16().count();
                n..n
            });
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.grid.map_or(bounds, |g| {
            Bounds::new(g.position(self.cursor), size(g.cell, g.height))
        }))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            let text = text.replace("\r\n", "\n");
            if self.bracketed_paste {
                // Match xterm's bracketed paste framing. ESC in pasted text cannot terminate the frame.
                self.write(
                    format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).as_bytes(),
                    cx,
                );
            } else {
                self.write(text.replace('\n', "\r").as_bytes(), cx)
            }
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = self.terminal.screen().ok().map(|mut screen| {
            screen.set_scrollback(self.scrollback);
            self.scrollback = screen.scrollback();
            self.application_cursor = screen.application_cursor();
            self.bracketed_paste = screen.bracketed_paste();
            self.cursor = screen.cursor_position();
            screen
        });
        let focus = self.focus.clone();
        let focused = focus.is_focused(window);
        let entity = cx.entity();
        let marked = self.marked.clone();
        let selected = self.selection_range();
        let error = self.error.clone();
        let accessible_text = screen.as_ref().map(Screen::contents).unwrap_or_default();
        let area = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let grid = Grid::measured(bounds, window);
                entity.update(cx, |this, cx| {
                    this.grid = Some(grid);
                    let size = grid.pty_size();
                    if this.last_size.as_ref() != Some(&size) {
                        if let Err(err) = this.terminal.resize(size.clone()) {
                            this.error = Some(err.to_string())
                        }
                        this.last_size = Some(size);
                        cx.notify();
                    }
                });
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                if let Some(screen) = screen {
                    let color = window.text_style().color;
                    paint_screen(&screen, grid, rgb(0x101916).into(), selected, window, cx);
                    let pos = grid.position(screen.cursor_position());
                    if focused && !screen.hide_cursor() && screen.scrollback() == 0 {
                        window.paint_quad(fill(Bounds::new(pos, size(px(2.), grid.height)), color))
                    }
                    if !marked.is_empty() {
                        let mut run = window.text_style().to_run(marked.len());
                        run.underline = Some(UnderlineStyle {
                            thickness: px(1.),
                            ..Default::default()
                        });
                        let line =
                            window
                                .text_system()
                                .shape_line(marked.into(), grid.font, &[run], None);
                        window.paint_quad(fill(
                            Bounds::new(pos, size(line.width, grid.height)),
                            rgb(0x182122),
                        ));
                        let _ = line.paint(pos, grid.height, TextAlign::Left, None, window, cx);
                    }
                }
            },
        )
        .size_full();
        div()
            .id("terminal-grid")
            .key_context("NullwaveTerminal")
            .track_focus(&self.focus)
            .role(Role::Terminal)
            .aria_label("终端")
            .aria_value(accessible_text)
            .size_full()
            .relative()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::paste_clipboard))
            .on_action(cx.listener(Self::copy))
            .on_key_down(cx.listener(Self::input))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    window.request_virtual_keyboard();
                    if let Some(grid) = this.grid {
                        let p = grid.address(event.position);
                        this.selection = Some((p, p));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some((a, _)) = this.selection
                    && let Some(grid) = this.grid
                {
                    this.selection = Some((a, grid.address(event.position)));
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if let Some(grid) = this.grid {
                    let delta = event.delta.pixel_delta(grid.height).y / grid.height;
                    let lines = delta.abs().ceil() as usize;
                    this.scrollback = if delta > 0. {
                        this.scrollback.saturating_add(lines)
                    } else {
                        this.scrollback.saturating_sub(lines)
                    };
                    this.selection = None;
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(area)
            .when_some(error, |v, err| {
                v.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .text_color(rgb(0xfd948b))
                        .child(err),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{ansi, key_bytes};
    use gpui::{Keystroke, Modifiers, rgb};
    use vt100::Color;

    fn key(name: &str, modifiers: Modifiers) -> Keystroke {
        Keystroke {
            key: name.into(),
            modifiers,
            key_char: None,
        }
    }

    #[test]
    fn modified_and_unmodified_return_are_distinct_pty_inputs() {
        let normal = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..normal
        };
        assert_eq!(
            key_bytes(&key("enter", normal), false).as_deref(),
            Some(b"\r".as_slice())
        );
        assert_eq!(
            key_bytes(&key("enter", shift), false).as_deref(),
            Some(b"\x1b[13;2u".as_slice())
        );
        assert_eq!(
            key_bytes(&key("up", normal), true).as_deref(),
            Some(b"\x1bOA".as_slice())
        );
        assert_eq!(key_bytes(&key("1", normal), false), None);
    }

    #[test]
    fn ansi_palette_maps_indexed_cube_and_direct_rgb() {
        let default = rgb(0xbbbbbb).into();
        assert_eq!(ansi(Color::Idx(196), default), rgb(0xff0000).into());
        assert_eq!(ansi(Color::Idx(232), default), rgb(0x080808).into());
        assert_eq!(ansi(Color::Rgb(1, 2, 3), default), rgb(0x010203).into());
        assert_eq!(ansi(Color::Default, default), default);
    }
}
