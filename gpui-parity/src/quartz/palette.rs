//! Obsidian command panel. Text and symbol positions are aligned to the backing scale.
use super::*;
use crate::app::palette::{COMMANDS, FOOTER, HINT, LIST_TOP, Palette, ROW};

fn panel_layer(ctx: &CGContext, bounds: NSRect, radius: f64, ink: u32, alpha: f64, border: bool) {
    let layer = corner_layer(radius, ink, alpha, border);
    chrome::layer_shadow(&layer, 0, 0.22 * alpha, 15., 6.);
    render_layer(ctx, &layer, bounds);
}

fn content(ctx: &CGContext, bounds: NSRect, draw: impl FnOnce(&CGContext)) {
    chrome::shadow_content(ctx, bounds, 0, 0.22, 15., 6., draw)
}

pub(super) fn paint(ctx: &CGContext, size: CGSize, model: &Palette) {
    paint_contents(ctx, size, model, false);
}

pub(super) fn paint_contents(ctx: &CGContext, size: CGSize, model: &Palette, live: bool) {
    let w = size.width - 96.;
    let h = size.height - 96.;
    ctx.translate(48., 48.);
    let panel = rect(0., 0., w, h);
    let regular = unsafe { NSFontWeightRegular };
    if !live {
        panel_layer(ctx, panel, 13., 0x101318, 1., false);
    }
    content(ctx, rect(17.5, 16.5, 14., 14.), |ctx| {
        ctx.translate(16.25, 15.25);
        artwork::draw(
            ctx,
            artwork::Art::Tool(0, ACCENT),
            CGSize::new(16.5, 16.5),
            false,
        );
    });
    let count = model.choices.len().to_string();
    let badge = if count.len() == 1 { 18.5 } else { 24.5 };
    if model.placeholder && !live {
        content(ctx, rect(45., 15., w - 73. - badge, 17.), |ctx| {
            chrome::field(
                ctx,
                rect(45., 15., w - 73. - badge, 17.),
                Some((HINT, 14.)),
                false,
            )
        });
    }
    let frame = rect(w - 16. - badge, 12.5, badge, 22.);
    panel_layer(ctx, frame, 4., 0xffffff, 0.025, false);
    content(ctx, rect(w - 10. - badge, 17., badge - 12., 13.), |ctx| {
        chrome::mono(
            ctx,
            &count,
            10.,
            regular,
            MUTED,
            rect(w - 10. - badge, 17., badge - 12., 13.),
        )
    });
    panel_layer(ctx, frame, 4., 0xffffff, 0.10, true);
    let start = f64::from(LIST_TOP);
    let end = h - f64::from(FOOTER);
    panel_layer(ctx, rect(0., start - 1., w, 1.), 0., TEXT, 0.18, false);
    if !live {
        content(ctx, rect(0., start, w, end - start), |ctx| {
            ctx.translate(0., start);
            rows(ctx, w, end - start, model, false);
        });
    }
    panel_layer(ctx, rect(0., end, w, 1.), 0., TEXT, 0.18, false);
    content(ctx, rect(15., h - 21.5, 145.5, 14.), |ctx| {
        chrome::text(
            ctx,
            "↑↓ 选择 · ↵ 执行 · Esc 关闭",
            11.,
            regular,
            MUTED,
            rect(15., h - 21.5, 145.5, 14.),
        )
    });
    content(ctx, rect(w - 32.5, h - 21.5, 17.5, 14.), |ctx| {
        chrome::text(
            ctx,
            "⌘K",
            11.,
            regular,
            MUTED,
            rect(w - 32.5, h - 21.5, 17.5, 14.),
        )
    });
    if !live {
        panel_layer(ctx, panel, 13., 0xffffff, 0.12, true);
    }
}

fn rows(ctx: &CGContext, w: f64, h: f64, model: &Palette, live: bool) {
    let medium = unsafe { NSFontWeightMedium };
    let regular = unsafe { NSFontWeightRegular };
    ctx.translate(0., -f64::from(model.offset));
    if model.choices.is_empty() {
        chrome::text(
            ctx,
            "没有匹配的命令",
            12.,
            regular,
            MUTED,
            rect(22., 14., 110., 15.),
        );
    }
    for (pos, item) in model.choices.iter().enumerate() {
        if item.top + ROW < model.offset || item.top - 32. > model.offset + h as f32 {
            continue;
        }
        let y = f64::from(item.top) + 1.5;
        let command = &COMMANDS[item.index];
        if item.heading {
            chrome::text(
                ctx,
                command.group,
                11.,
                medium,
                MUTED,
                rect(18., y - 18.5, 110., 14.),
            );
        }
        let selected = pos == model.selected;
        let bounds = rect(8., y, w - 16., 36.);
        if !live && (selected || model.hovered == Some(pos)) {
            rounded(
                ctx,
                bounds,
                7.,
                0xffffff,
                if selected { 0.1 } else { 0.045 },
                false,
            );
        }
        let fg = if selected { ACCENT } else { TEXT };
        let (x, dy, mask) = match command.icon {
            "sparkle" => (27.25, 17.75, Mask::Shape),
            "sparkles" => (27., 18., Mask::Glyph),
            "terminal" | "chevron.left.forwardslash.chevron.right" => (27.5, 18., Mask::Glyph),
            "sidebar.left" => (27.5, 18., Mask::Shape),
            "folder" | "rectangle.split.1x2" | "sidebar.leading" | "archivebox" => {
                (27., 18., Mask::Shape)
            }
            "folder.badge.plus" | "calendar.badge.clock" => (28., 18., Mask::Glyph),
            "plus.circle" => (27., 18., Mask::Glyph),
            _ => (27., 18.5, Mask::Glyph),
        };
        draw_symbol(
            ctx,
            command.icon,
            14.,
            regular,
            fg,
            rect(x - 10., y + dy - 10., 20., 20.),
            mask,
        );
        let font = NSFont::systemFontOfSize_weight(
            13.,
            if selected {
                unsafe { NSFontWeightSemibold }
            } else {
                regular
            },
        );
        let title = (text_width(command.name, &font) * 2.).ceil() / 2.;
        label(
            ctx,
            command.name,
            &font,
            TEXT,
            rect(45., y + 10., title, 16.),
            0.,
            1.,
        );
        let detail = command.description(model.project);
        chrome::text(
            ctx,
            detail,
            11.,
            regular,
            MUTED,
            rect(53. + title, y + 11., (w - title - 104.).max(1.), 14.),
        );
        keycap(
            ctx,
            command.key,
            w - 17.
                - if command.key.chars().count() > 2 {
                    27.
                } else {
                    20.5
                },
            y + 9.5,
            false,
        );
        if !live && selected {
            rounded(ctx, bounds, 7., ACCENT, 0.4, true);
        }
    }
}

// The original scroll view casts one shadow from the clipped list contents.
// Keep the row fill and stroke separate from the glyphs to preserve rounding.
pub(super) struct List {
    text: Retained<CALayer>,
    selected: Retained<CALayer>,
    hover: Retained<CALayer>,
    outline: Retained<CALayer>,
    size: CGSize,
    scale: f64,
}
impl List {
    pub fn mount(parent: &CALayer, size: CGSize, scale: f64) -> Self {
        let width = size.width - 96.;
        let height = size.height - 96. - f64::from(FOOTER + LIST_TOP);
        let group = CALayer::new();
        group.setFrame(rect(48., 48. + f64::from(LIST_TOP), width, height));
        group.setContentsScale(scale);
        window::shadow(&group, 0, 0.22, 15., 6.);
        parent.addSublayer(&group);
        let clip = CALayer::new();
        clip.setFrame(rect(0., 0., width, height));
        clip.setMasksToBounds(true);
        group.addSublayer(&clip);
        let selected = corner_layer(7., 0xffffff, 0.10, false);
        let hover = corner_layer(7., 0xffffff, 0.045, false);
        let text = CALayer::new();
        let outline = corner_layer(7., ACCENT, 0.4, true);
        text.setFrame(clip.bounds());
        for layer in [&selected, &hover, &text, &outline] {
            layer.setContentsScale(scale);
            clip.addSublayer(layer);
        }
        Self {
            text,
            selected,
            hover,
            outline,
            size: CGSize::new(width, height),
            scale,
        }
    }
    pub fn update(&self, model: &Palette, old: Option<&Palette>) {
        let place = |layer: &CALayer, index: Option<usize>| {
            let item = index.and_then(|i| model.choices.get(i));
            layer.setHidden(item.is_none());
            if let Some(item) = item {
                layer.setFrame(rect(
                    8.,
                    f64::from(item.top - model.offset) + 1.5,
                    self.size.width - 16.,
                    36.,
                ));
            }
        };
        place(&self.selected, Some(model.selected));
        place(&self.outline, Some(model.selected));
        place(&self.hover, model.hovered.filter(|i| *i != model.selected));
        if old.is_some_and(|o| {
            o.selected == model.selected
                && o.choices == model.choices
                && o.project == model.project
                && o.offset == model.offset
        }) {
            return;
        }
        window::install_contents(&self.text, self.size, self.scale, |ctx| {
            rows(ctx, self.size.width, self.size.height, model, true)
        });
    }
}

/// Measure the same CoreText line that is drawn. Editing offsets refer to the
/// committed UTF-8 string, while CoreText indices count UTF-16 code units.
pub(super) fn query(
    ctx: &CGContext,
    width: f64,
    text: &str,
    range: std::ops::Range<usize>,
    marked: &str,
) {
    let mut value = text.to_owned();
    let mut end = range.end;
    if !marked.is_empty() {
        value.replace_range(range.clone(), marked);
        end = range.start + marked.len();
    }
    let (font, line) = text_line(&value, &NSFont::systemFontOfSize(14.), 0.);
    let offset = |byte| {
        line.get_string_offset_for_string_index(value[..byte].encode_utf16().count() as isize)
    };
    let (start, end) = (offset(range.start), offset(end));
    let scale = ctx.get_ctm().a;
    let x = 2. - ((end - width + 5.).max(0.) * scale).ceil() / scale;
    let left = x + start.min(end);
    let span = (end - start).abs();
    if !marked.is_empty() {
        fill_color(ctx, ACCENT);
        ctx.fill_rect(box_at(left, 16., span, 1.));
    } else if span > 0. {
        fill_color(ctx, 0x24525d);
        ctx.fill_rect(box_at(left, 0., span, 17.));
    } else {
        fill_color(ctx, ACCENT);
        ctx.fill_rect(box_at(left, 0., 1., 17.));
    }
    ctx.translate(x, font.ascent().round());
    ctx.scale(1., -1.);
    fill_color(ctx, TEXT);
    ctx.set_text_position(0., 0.);
    line.draw(ctx);
}
