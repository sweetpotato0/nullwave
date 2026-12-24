//! Radial launcher. Keep the bearings and radii shared with pointer hit testing.
use super::*;
use core_graphics::context::CGContext;
use objc2_core_graphics::{CGMutablePath, CGPath};
use objc2_quartz_core::CAShapeLayer;

pub(crate) const INNER: f32 = 55.;
pub(crate) const OUTER: f32 = 143.;
pub(crate) const COLORS: [u32; 8] = [
    0xf2a950, 0xf2a950, 0x8ee7ce, 0x9cd7ff, 0xf3dfa0, 0xcab7f8, 0x67c7ff, 0x9fe3c1,
];
pub(crate) fn selection(x: f32, y: f32, count: usize) -> Option<usize> {
    if count == 0 || !(INNER..=OUTER).contains(&x.hypot(y)) {
        return None;
    }
    let position = (f64::from(y.atan2(x)) + PI / 2.) * count as f64 / (PI * 2.);
    Some((position.round() as isize).rem_euclid(count as isize) as usize)
}
fn stroke(ctx: &CGContext, ink: u32, a: f64, width: f64) {
    let [r, g, b, a] = color(ink, a);
    ctx.set_rgb_stroke_color(r, g, b, a);
    ctx.set_line_width(width)
}
fn sector(
    bearing: f64,
    half: f64,
    inner: f64,
    outer: f64,
    ink: u32,
    alpha: f64,
    width: f64,
) -> Retained<CAShapeLayer> {
    let path = CGMutablePath::new();
    let start = f64::from((bearing - half) as f32);
    let end = f64::from((bearing + half) as f32);
    // SAFETY: Null transform means identity. The path lives until setPath copies it.
    unsafe {
        CGMutablePath::add_arc(
            Some(&path),
            std::ptr::null(),
            RADIUS,
            RADIUS,
            outer,
            start,
            end,
            false,
        );
        CGMutablePath::add_arc(
            Some(&path),
            std::ptr::null(),
            RADIUS,
            RADIUS,
            inner,
            end,
            start,
            true,
        );
    }
    CGMutablePath::close_subpath(Some(&path));
    let shape = CAShapeLayer::new();
    shape.setPath(Some(&path));
    let [r, g, b, a] = color(ink, alpha);
    let tint = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor();
    if width > 0. {
        shape.setFillColor(None);
        shape.setLineWidth(f64::from(width as f32));
        shape.setStrokeColor(Some(&tint));
    } else {
        shape.setFillColor(Some(&tint));
    }
    shape
}

fn paint_sector(ctx: &CGContext, shape: &CAShapeLayer, ink: u32, active: bool) {
    let path = shape.path().unwrap();
    let bounds = CGPath::path_bounding_box(Some(&path));
    let snap = |n: f64| (n * 2.).round() / 2.;
    let x = snap(bounds.origin.x);
    let y = snap(bounds.origin.y);
    let frame = rect(
        x - RADIUS,
        y - RADIUS,
        snap(bounds.origin.x + bounds.size.width) - x,
        snap(bounds.origin.y + bounds.size.height) - y,
    );
    let (a, b) = if active { (0.22, 0.11) } else { (0.07, 0.02) };
    let colors = [color(ink, a), color(ink, b)];
    chrome::shadow_content(ctx, frame, 0, 0., 0., 0., |ctx| {
        ctx.translate(-RADIUS, -RADIUS);
        // SAFETY: CGPath is borrowed for this call. Clipping does not mutate the path.
        unsafe {
            unsafe extern "C" {
                fn CGContextAddPath(ctx: core_graphics::sys::CGContextRef, path: *const CGPath);
            }
            CGContextAddPath(ctx.as_ptr(), &*path);
        }
        ctx.clip();
        let layer = gradient_layer(CGSize::new(310., 310.), colors, [0., 1.], None);
        layer.setStartPoint(NSPoint::new(0., 0.));
        layer.setEndPoint(NSPoint::new(1., 1.));
        render_layer(ctx, &layer, rect(0., 0., 310., 310.));
    });
}
fn circle(radius: f64) -> CGRect {
    box_at(-radius, -radius, radius * 2., radius * 2.)
}
/// Original menu geometry, in points relative to the centre of the face.
pub(crate) const RADIUS: f64 = 155.;
pub(crate) const PADDING: f64 = 64.;
pub(crate) fn bearing(i: usize, count: usize) -> f64 {
    i as f64 * (2. * PI / count as f64) - PI / 2.
}
pub(crate) fn item_center(i: usize, count: usize) -> (f64, f64) {
    let (sin, cos) = bearing(i, count).sin_cos();
    (cos * 99., sin * 99.)
}
#[derive(Clone, PartialEq)]
pub(crate) struct Dial {
    pub visible: u8,
    pub selected: usize,
    pub installed: u8,
    pub project: String,
}

fn disc(hub: bool, live: bool) -> Retained<CALayer> {
    let r = if hub { 49.5 } else { RADIUS };
    let stops = if hub {
        [
            color(ACCENT, 0.22),
            [
                0.14610925316810608,
                0.22575873136520386,
                0.2529235780239105,
                0.61,
            ],
            color(0x171b22, 1.),
            [0.0620367378, 0.0737493113, 0.0930867419, 1.],
            color(BASE, 1.),
        ]
    } else {
        [
            color(0x171b22, 1.),
            [0.0763271227, 0.0900277272, 0.1134995297, 1.],
            color(0x101318, 1.),
            [0.0487781912, 0.0586096272, 0.0742171481, 1.],
            color(BASE, 1.),
        ]
    };
    let (inner, outer, blur, y, ink, opacity) = if hub {
        (0., 49., 10., 0., ACCENT, 0.22)
    } else {
        (24., RADIUS, 22., 10., 0, 0.75)
    };
    let layer = gradient_layer(
        CGSize::new(r * 2., r * 2.),
        stops,
        [0., 0.25, 0.5, 0.75, 1.],
        Some((0.5, 0.5, inner, outer)),
    );
    if hub {
        chrome::set_gradient(&layer, &stops);
    }
    let parent = CALayer::new();
    layer.setCornerRadius(r);
    layer.setFrame(rect(0., 0., r * 2., r * 2.));
    parent.addSublayer(&layer);
    if live {
        window::shadow(&parent, ink, opacity, blur, y);
    } else {
        chrome::layer_shadow(&parent, ink, opacity, blur, y);
    }
    parent
}
fn face(hub: bool, live: bool, mut add: impl FnMut(&CALayer, f64)) {
    let (radius, inset, fg, alpha) = if hub {
        (49.5, 1.2, ACCENT, 0.68)
    } else {
        (RADIUS, 1., 0x252c38, 0.95)
    };
    if !hub {
        add(&disc(false, live), radius);
    }
    for (r, ink, a, width) in [
        (radius, fg, alpha, 1.1_f32),
        (radius - inset, 0xffffff, 0.065, if hub { 0.6 } else { 0.7 }),
    ] {
        let edge = CALayer::new();
        let [red, green, blue, alpha] = color(ink, a);
        edge.setCornerRadius(r);
        edge.setBorderColor(Some(
            &NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha).CGColor(),
        ));
        edge.setBorderWidth(width.into());
        if hub {
            chrome::layer_shadow(&edge, ACCENT, 0.22 * a, 10., 0.);
        } else if live {
            window::shadow(&edge, 0, 0.75 * a, 22., 10.);
        } else {
            chrome::layer_shadow(&edge, 0, 0.75 * a, 22., 10.);
        }
        add(&edge, r);
    }
}
pub(super) fn mount_face(parent: &CALayer, scale: f64) {
    let center = RADIUS + PADDING;
    face(false, true, |layer, r| {
        layer.setContentsScale(scale);
        layer.setFrame(rect(center - r, center - r, 2. * r, 2. * r));
        parent.addSublayer(layer);
    });
}
fn draw_item(ctx: &CGContext, dial: &Dial, index: usize, tool: usize, count: usize) {
    let (x, y) = item_center(index, count);
    let snap = |n: f64| (n * 2.).round() / 2.;
    let ink = COLORS[tool];
    let enabled = dial.installed & (1 << tool) != 0;
    let semi = unsafe { NSFontWeightSemibold };
    ctx.save();
    if !enabled {
        ctx.set_alpha(0.48);
    }
    let gx = snap(
        x - match tool {
            0 => 28.,
            2 | 3 => 16.,
            _ => 16.5,
        },
    );
    let gy = snap(y - if tool == 7 { 18. } else { 17.5 });
    ctx.save();
    ctx.translate(gx, gy);
    let tint = if enabled { ink } else { MUTED };
    if matches!(tool, 0 | 1 | 6) {
        let (dx, width) = match tool {
            0 => (1.5, 14.5),
            6 => (2., 13.),
            _ => (1.5, 14.),
        };
        artwork::tool_svg(ctx, tool, tint, rect(dx, 1.5, width, 14.));
    } else {
        artwork::draw(
            ctx,
            artwork::Art::Tool(tool, tint),
            CGSize::new(17., 17.),
            false,
        );
    }
    ctx.restore();
    if tool == 0 {
        draw_symbol(
            ctx,
            "terminal",
            13.,
            semi,
            ink,
            rect(gx + 23., gy + 2.5, 15.5, 12.),
            Mask::Image,
        );
    }
    let num = rect(
        snap(x + if tool == 0 { 16. } else { 4.5 }),
        snap(y - 14.5),
        12.,
        11.,
    );
    chrome::mono(
        ctx,
        &(index + 1).to_string(),
        9.,
        semi,
        ink,
        rect(num.origin.x + 3., num.origin.y, 6., 11.),
    );
    rounded(ctx, num, 2., ink, 0.36, true);
    let name = crate::app::TOOLS[tool].1;
    let font = NSFont::systemFontOfSize_weight(11.5, semi);
    let width = (text_width(name, &font) * 2.).ceil() / 2.;
    label(
        ctx,
        name,
        &font,
        TEXT,
        rect(
            snap(155. + x - width / 2.) - 155.,
            snap(y + 3.5),
            width,
            14.,
        ),
        0.,
        if index == dial.selected { 1. } else { 0.86 },
    );
    ctx.restore();
}
fn hub(ctx: &CGContext, project: &str) {
    render_layer(ctx, &disc(true, false), rect(-49.5, -49.5, 99., 99.));
    let named = !project.is_empty();
    let offset = if named { 7.5 } else { 0. };
    let semi = unsafe { NSFontWeightSemibold };
    if named {
        let font = NSFont::monospacedSystemFontOfSize_weight(9., unsafe { NSFontWeightMedium });
        let width = (text_width(project, &font) * 2.).ceil().min(144.) / 2.;
        label(
            ctx,
            project,
            &font,
            MUTED,
            rect((-width).round() / 2., -24., width.max(1.), 11.),
            0.,
            1.,
        );
    }
    let content = |bounds, draw: &dyn Fn(&CGContext)| {
        chrome::shadow_content(ctx, bounds, ACCENT, 0.22, 10., 0., draw)
    };
    content(rect(-46., -5. + offset, 11., 11.), &|ctx| {
        ctx.translate(-47., -6. + offset);
        artwork::draw(
            ctx,
            artwork::Art::Tool(0, ACCENT),
            CGSize::new(13., 13.),
            false,
        );
    });
    content(rect(-30., -7. + offset, 77., 15.), &|ctx| {
        chrome::text(
            ctx,
            "Codex 工作台",
            12.,
            unsafe { NSFontWeightBold },
            TEXT,
            rect(-30., -7. + offset, 77., 15.),
        )
    });
    content(rect(-6., 12. + offset, 12.5, 13.), &|ctx| {
        chrome::mono(
            ctx,
            "⌘N",
            10.,
            semi,
            ACCENT,
            rect(-6., 12. + offset, 12.5, 13.),
        )
    });
    face(true, false, |layer, r| {
        render_layer(ctx, layer, rect(-r, -r, 2. * r, 2. * r))
    });
}
fn footer(ctx: &CGContext, count: usize) {
    let frame = rect(-117.5, 160., 235.5, 24.);
    let medium = unsafe { NSFontWeightMedium };
    chrome::capsule(ctx, frame, BASE, 1., 0.);
    chrome::mono(
        ctx,
        &format!("1–{count} 直达"),
        10.,
        medium,
        MUTED,
        rect(-106.5, 165.5, 45., 13.),
    );
    fill_color(ctx, 0x252c38);
    ctx.fill_rect(box_at(-52.5, 167., 1., 10.));
    chrome::mono(
        ctx,
        "← → 选择 · ↵ 启动",
        10.,
        medium,
        MUTED,
        rect(-42.5, 165.5, 95.5, 13.),
    );
    chrome::mono(
        ctx,
        "Esc 关闭",
        10.,
        medium,
        TEXT,
        rect(62., 165.5, 45., 13.),
    );
    chrome::capsule(ctx, frame, 0x252c38, 1., 1.);
}
pub(super) fn paint(ctx: &CGContext, dial: &Dial, live: bool) {
    let tools = crate::app::visible_tools(dial.visible);
    let selected = dial.selected;
    ctx.translate(RADIUS + PADDING, RADIUS + PADDING);
    if !live {
        face(false, false, |layer, r| {
            render_layer(ctx, layer, rect(-r, -r, 2. * r, 2. * r))
        });
    }
    stroke(ctx, ACCENT, 0.24, 0.75);
    ctx.stroke_ellipse_in_rect(circle(54.));
    for i in 0..96 {
        let index = i % 16 == 0;
        let theta = i as f64 * PI / 48. - PI / 2.;
        let (s, c) = theta.sin_cos();
        let end = if index { 144. } else { 148. };
        if index {
            stroke(ctx, ACCENT, 0.88, 1.5)
        } else {
            stroke(ctx, MUTED, 0.38, 0.65)
        }
        ctx.move_to_point(151. * c, 151. * s);
        ctx.add_line_to_point(end * c, end * s);
        ctx.stroke_path();
    }
    let step = 2. * PI / tools.len() as f64;
    for (index, &tool) in tools.iter().enumerate() {
        let theta = bearing(index, tools.len());
        let ink = COLORS[tool];
        let active = index == selected;
        let frame = rect(-RADIUS, -RADIUS, 310., 310.);
        let slice = |inner, outer, alpha, width| {
            sector(theta, step * 0.46, inner, outer, ink, alpha, width)
        };
        let line = slice(
            INNER.into(),
            OUTER.into(),
            if active { 0.85 } else { 0.19 },
            if active { 1.2 } else { 0.7 },
        );
        paint_sector(ctx, &line, ink, active);
        render_layer(ctx, &line, frame);
        if active {
            let highlight = slice(140., 143., 1., 0.);
            highlight.setFrame(rect(0., 0., 310., 310.));
            let group = CALayer::new();
            group.addSublayer(&highlight);
            chrome::layer_shadow(&group, ink, 0.55, 3., 0.);
            render_layer(ctx, &group, frame);
            render_layer(ctx, &slice(53., 55., 1., 0.), frame);
            let dot = corner_layer(2.5, ink, 1., false);
            dot.setCornerCurve(unsafe { objc2_quartz_core::kCACornerCurveCircular });
            render_layer(
                ctx,
                &dot,
                rect(theta.cos() * 138. - 2.5, theta.sin() * 138. - 2.5, 5., 5.),
            );
        }
        draw_item(ctx, dial, index, tool, tools.len());
    }
    hub(ctx, &dial.project);
    footer(ctx, tools.len());
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_testing_follows_visible_tools() {
        for count in 1..=8 {
            for i in 0..count {
                let t = i as f64 * PI * 2. / count as f64 - PI / 2.;
                assert_eq!(
                    selection(t.cos() as f32 * 99., t.sin() as f32 * 99., count),
                    Some(i)
                );
            }
        }
        assert_eq!(selection(0., 0., 8), None);
        assert_eq!(selection(0., 144., 8), None);
    }
}
