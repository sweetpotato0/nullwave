//! Project launcher controls. GPUI owns the hit targets and the editable text.
use super::*;

pub(super) fn heading(ctx: &CGContext, size: CGSize, name: &str, path: &str) {
    let (w, h) = (size.width, size.height);
    let narrow = w < 510.;
    let font = NSFont::systemFontOfSize_weight(if narrow { 31. } else { 43. }, unsafe {
        NSFontWeightBold
    });
    let heading_height = if narrow { 37. } else { 51. };
    let density = ctx.get_ctm().a;
    let y = ((h - 40. - heading_height) * 0.5 * density).ceil() / density;
    let width = (w * if narrow { 0.5 } else { 0.465 } * density).round() / density;
    ctx.save();
    ctx.translate(if narrow { 15. } else { 22. }, y);
    let medium = unsafe { NSFontWeightMedium };
    fill_color(ctx, MUTED);
    ctx.fill_ellipse_in_rect(box_at(0., 4., 5., 5.));
    chrome::mono(ctx, "当前项目", 10., medium, MUTED, rect(11., 0., 40., 13.));
    label(
        ctx,
        "／",
        &NSFont::monospacedSystemFontOfSize_weight(10., medium),
        MUTED,
        rect(57., 0., 10., 13.),
        0.,
        0.52,
    );
    chrome::mono(ctx, "Offline", 10., medium, MUTED, rect(73., 0., 43.5, 13.));
    label(
        ctx,
        name,
        &font,
        TEXT,
        rect(0., 20., width, heading_height),
        -1.2,
        1.,
    );
    chrome::mono(
        ctx,
        path,
        10.,
        unsafe { NSFontWeightRegular },
        MUTED,
        rect(0., 27. + heading_height, width, 13.),
    );
    ctx.restore();
}

pub(super) fn composer(ctx: &CGContext, w: f64, placeholder: bool, enabled: bool, points: f32) {
    let frame = rect(0., 0., w, 98.);
    let semi = unsafe { NSFontWeightSemibold };
    rounded(ctx, frame, 6., 0x101318, 1., false);
    draw_symbol(
        ctx,
        "rectangle.split.2x1",
        14.,
        semi,
        ACCENT,
        rect(13.5, 12.5, 16.5, 13.),
        Mask::Shape,
    );
    chrome::text(
        ctx,
        "Codex 工作台",
        14.,
        semi,
        ACCENT,
        rect(39.5, 10., 96., 17.),
    );
    keycap(ctx, "⌘1", w - 32.5, 10., false);
    draw_symbol(
        ctx,
        "plus.circle",
        13.,
        unsafe { NSFontWeightRegular },
        ACCENT,
        rect(17., 57., 13., 13.),
        Mask::Menu,
    );
    if placeholder {
        let height = (f64::from(points) * 1.16).ceil();
        chrome::mono(
            ctx,
            "输入第一条消息…",
            points.into(),
            unsafe { NSFontWeightRegular },
            MUTED,
            rect(43., 63.5 - height / 2., w - 105., height),
        );
    }
    let opacity = if enabled { 1. } else { 0.5 };
    let button = corner_layer(4., ACCENT, 1., false);
    button.setOpacity(opacity);
    render_layer(ctx, &button, rect(w - 47., 49., 29., 29.));
    symbol_opacity(
        ctx,
        "arrow.up",
        14.,
        unsafe { NSFontWeightBold },
        BASE,
        rect(w - 38., 56.5, 11., 13.5),
        Mask::Shape,
        opacity,
    );
    rounded(ctx, frame, 6., ACCENT, 0.32, true);
}

pub(super) fn index(
    ctx: &CGContext,
    w: f64,
    name: &str,
    branch: &str,
    selected: bool,
    expanded: bool,
    files: bool,
    reserved: f64,
    scale: u16,
) {
    let s = f64::from(scale) / 100.;
    let ink = if selected { ACCENT } else { TEXT };
    let regular = unsafe { NSFontWeightRegular };
    let y = 17. * s;
    let top = (y - 8. * s).round();
    draw_symbol(
        ctx,
        if expanded {
            "chevron.down"
        } else {
            "chevron.right"
        },
        9.,
        regular,
        ink,
        rect(10., y - 2.5, 8., 4.5),
        Mask::Shape,
    );
    chrome::mono(
        ctx,
        name,
        13. * s,
        unsafe { NSFontWeightSemibold },
        ink,
        rect(27., top, (w - 70. - reserved).max(1.), (16. * s).ceil()),
    );
    draw_symbol(
        ctx,
        "plus",
        14.,
        unsafe { NSFontWeightMedium },
        MUTED,
        rect(w - 24., y - 6., 11.5, 11.5),
        Mask::Shape,
    );
    if expanded {
        let inset = f64::from(super::artwork::PROJECT_CHILD_INSET);
        ctx.save();
        ctx.translate(inset, 0.);
        let w = w - inset;
        let ink = if files { ACCENT } else { TEXT };
        let y = 34. * s + 2.;
        if files {
            rounded(ctx, rect(0., y, w, 27. * s), 7., ACCENT, 0.09, false);
        }
        let top = y + 7. * s;
        draw_symbol(
            ctx,
            "folder",
            10. * s,
            regular,
            ink,
            rect(10., y + 9. * s, 11.5 * s, 9. * s),
            Mask::Shape,
        );
        chrome::mono(
            ctx,
            "文件",
            10. * s,
            regular,
            ink,
            rect(9. + 19.5 * s, top, 20. * s, 13. * s),
        );
        if !branch.is_empty() {
            chrome::mono(
                ctx,
                branch,
                10. * s,
                regular,
                MUTED,
                rect(15. + 39.5 * s, top, (w - 48. - 52. * s).max(1.), 13. * s),
            );
        }
        chrome::mono(
            ctx,
            "⌘O",
            10. * s,
            regular,
            ink,
            rect(w - 9. - 12.5 * s, top, 12.5 * s, 13. * s),
        );
        ctx.restore();
    }
}
