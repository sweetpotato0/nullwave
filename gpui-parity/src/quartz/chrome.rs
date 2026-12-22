//! Obsidian desktop with no project and no telemetry samples. Metrics in points.
use super::*;

const PANEL: u32 = 0x101318;
const EDGE: u32 = 0x252c38;
const RAISED: u32 = 0x171b22;
const AMBER: u32 = 0xf2a950;
const WHITE: u32 = 0xffffff;

pub(super) fn draw(ctx: &CGContext, size: CGSize) {
    let (width, height) = (size.width, size.height);
    fill_color(ctx, PANEL);
    ctx.fill_rect(box_at(0., 0., width, 44.));
    ctx.fill_rect(box_at(0., 44., 244., height - 78.));
    ctx.fill_rect(box_at(0., height - 34., width, 34.));
    fill_color(ctx, EDGE);
    ctx.fill_rect(box_at(0., 43., width, 1.));
    ctx.fill_rect(box_at(0., height - 34., width, 1.));
    ctx.set_rgb_fill_color(1., 1., 1., 0.065);
    ctx.fill_rect(box_at(0., 42.5, width, 0.5));
    capsule(ctx, rect(247.5, 44., 1., height - 78.), EDGE, 0.7, 0.);
    capsule(
        ctx,
        rect(246.5, height / 2. - 7.5, 3., 25.),
        MUTED,
        0.55,
        0.,
    );
    top(ctx, width);
    sidebar(ctx, height);
    strip(ctx, height - 34.);
}

fn capsule(ctx: &CGContext, frame: NSRect, ink: u32, alpha: f64, stroke: f64) {
    shape(ctx, frame, ink, alpha, stroke, false);
}

fn circle_layer(ctx: &CGContext, frame: NSRect, ink: u32, alpha: f64, stroke: f64) {
    shape(ctx, frame, ink, alpha, stroke, true);
}

fn shadow(layer: &CALayer, ink: u32, alpha: f64, blur: f64) {
    let [r, g, b, a] = color(ink, alpha);
    let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor();
    layer.setShadowColor(Some(&color));
    layer.setShadowOpacity(1.);
    layer.setShadowRadius(blur * 2.);
    layer.setShadowOffset(NSSize::new(0., 4.));
}

fn shape(ctx: &CGContext, frame: NSRect, ink: u32, alpha: f64, stroke: f64, circular: bool) {
    let layer = CALayer::new();
    let [r, g, b, a] = color(ink, alpha);
    let c = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor();
    layer.setCornerRadius(frame.size.width.min(frame.size.height) / 2.);
    if !circular {
        layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
    }
    if stroke > 0. {
        layer.setBorderWidth(f64::from(stroke as f32));
        layer.setBorderColor(Some(&c));
    } else {
        layer.setBackgroundColor(Some(&c));
    }
    if circular && alpha == 0.34 {
        shadow(&layer, ink, 0.06 * 0.34, 4.);
    } else if alpha == 0.92 {
        shadow(&layer, 0, 0.14 * 0.92, 7.);
    }
    render_layer(ctx, &layer, frame);
}

fn text(ctx: &CGContext, value: &str, points: f64, weight: f64, ink: u32, bounds: NSRect) {
    let font = NSFont::systemFontOfSize_weight(points, weight);
    label(ctx, value, &font, ink, bounds, 0., 1.);
}

fn mono(ctx: &CGContext, value: &str, points: f64, weight: f64, ink: u32, bounds: NSRect) {
    let font = NSFont::monospacedSystemFontOfSize_weight(points, weight);
    label(ctx, value, &font, ink, bounds, 0., 1.);
}

fn mark(ctx: &CGContext, x: f64, y: f64, side: f64) {
    ctx.save();
    ctx.translate(x, y);
    ctx.scale(side / 40., side / 40.);
    for (i, (x, y)) in MARK.into_iter().enumerate() {
        if i == 0 {
            ctx.move_to_point(x, y)
        } else {
            ctx.add_line_to_point(x, y)
        }
    }
    ctx.close_path();
    fill_color(ctx, ACCENT);
    ctx.fill_path();
    ctx.restore();
}

fn badge_edges(ctx: &CGContext, frame: NSRect, alpha: f64, stroke: f64) {
    capsule(ctx, frame, EDGE, alpha, stroke);
    capsule(
        ctx,
        rect(
            frame.origin.x + 0.8,
            frame.origin.y + 0.8,
            frame.size.width - 1.6,
            frame.size.height - 1.6,
        ),
        WHITE,
        0.065,
        0.6,
    );
}

#[cfg(feature = "swiftui-symbols")]
fn bridge_symbol(ctx: &CGContext, name: &str, points: f64, weight: i32, ink: u32, x: f64, y: f64) {
    use std::ffi::{CString, c_char, c_void};
    unsafe extern "C" {
        fn parity_paint_symbol(
            ctx: *mut c_void,
            name: *const c_char,
            points: f64,
            weight: i32,
            ink: u32,
        ) -> bool;
    }
    let _main_thread = objc2::MainThreadMarker::new().expect("AppKit requires the main thread");
    let name = CString::new(name).unwrap();
    ctx.save();
    ctx.translate(x - 16., y - 16.);
    // SAFETY: the synchronous main-thread call borrows the context and UTF-8
    // name for its duration. Neither pointer escapes the adapter.
    let drew =
        unsafe { parity_paint_symbol(ctx.as_ptr().cast(), name.as_ptr(), points, weight, ink) };
    ctx.restore();
    assert!(drew, "unable to render a live SwiftUI symbol at 2x");
}

fn top(ctx: &CGContext, w: f64) {
    let (regular, semi) = unsafe { (NSFontWeightRegular, NSFontWeightSemibold) };
    let left = if w >= 1020. {
        mark(ctx, 76., 10., 24.);
        108.
    } else {
        76.
    };
    capsule(ctx, rect(left, 8.5, 27., 27.), ACCENT, 0.1, 0.);
    draw_symbol(
        ctx,
        "sidebar.leading",
        12.,
        semi,
        ACCENT,
        rect(left + 6.5, 16., 14., 11.5),
        Mask::Shape,
    );
    let x = (w / 2. - 53.75) * 2.;
    let x = x.round() / 2.;
    let badge = rect(x, 7., 107.5, 30.);
    capsule(ctx, badge, BASE, 0.84, 0.);
    mark(ctx, x + 12., 12., 20.);
    let font = NSFont::systemFontOfSize_weight(13., semi);
    label(
        ctx,
        "Nullwave",
        &font,
        TEXT,
        rect(x + 40., 14., 55.5, 16.),
        -0.2,
        1.,
    );
    badge_edges(ctx, badge, 0.95, 0.9);
    status(ctx, w);
    let command_x = w - if w >= 1280. {
        83.5
    } else if w >= 1100. {
        58.
    } else {
        54.
    };
    #[cfg(feature = "swiftui-symbols")]
    bridge_symbol(ctx, "command", 12., 1, TEXT, command_x + 5.5, 22.);
    #[cfg(not(feature = "swiftui-symbols"))]
    draw_symbol(
        ctx,
        "command",
        12.,
        semi,
        TEXT,
        rect(command_x, 16., 11.5, 11.5),
        Mask::Shape,
    );
    if w >= 1280. {
        keycap(ctx, "⌘K", w - 65.5, 13.5, false);
    }
    draw_symbol(
        ctx,
        "ellipsis.circle",
        13.,
        regular,
        ACCENT,
        rect(w - 29., 15.5, 13., 13.),
        Mask::Menu,
    );
}

fn status(ctx: &CGContext, w: f64) {
    let (regular, semi, bold) =
        unsafe { (NSFontWeightRegular, NSFontWeightSemibold, NSFontWeightBold) };
    let chart = w >= 1280.;
    let compact = w < 900.;
    let width = if chart {
        334.5
    } else if compact {
        82.5
    } else {
        199.
    };
    let spacing = if w >= 1100. { 7. } else { 3. };
    let x = w - 33. - spacing * 2. - if chart { 50. } else { 24.5 } - width;
    let bounds = rect(x, 7., width, 30.);
    capsule(ctx, bounds, BASE, 0.76, 0.);
    let separator = |dx: f64| capsule(ctx, rect(x + dx, 14.5, 1., 15.), EDGE, 1., 0.);
    if chart {
        mono(
            ctx,
            "0 会话",
            11.,
            regular,
            MUTED,
            rect(x + 9., 15., 35.5, 14.),
        );
        mono(
            ctx,
            "CPU —",
            11.,
            regular,
            MUTED,
            rect(x + 59.5, 15., 34., 14.),
        );
        mono(
            ctx,
            "MEM —",
            11.,
            regular,
            MUTED,
            rect(x + 174., 15., 34., 14.),
        );
        for dx in [51.5, 166., 249.] {
            separator(dx);
        }
    } else if !compact {
        mono(
            ctx,
            "0 会话",
            10.,
            regular,
            MUTED,
            rect(x + 7., 15.5, 32.5, 13.),
        );
        mono(
            ctx,
            "CPU —",
            10.,
            regular,
            MUTED,
            rect(x + 50.5, 9., 31., 13.),
        );
        mono(
            ctx,
            "MEM —",
            10.,
            regular,
            MUTED,
            rect(x + 50.5, 22., 31., 13.),
        );
        for dx in [44.5, 117.5] {
            separator(dx);
        }
    }
    let network = x + width - if chart { 76.5 } else { 74.5 };
    for (y, name) in [(9., "arrow.up"), (22., "arrow.down")] {
        let ink = if compact { MUTED } else { TEXT };
        let draw = || {
            draw_symbol(
                ctx,
                name,
                9.,
                bold,
                ink,
                rect(network, y + 2., 7.5, 8.5),
                Mask::Shape,
            )
        };
        #[cfg(feature = "swiftui-symbols")]
        if name == "arrow.down" {
            bridge_symbol(ctx, name, 9., 2, ink, network + 3.5, y + 6.5);
        } else {
            draw();
        }
        #[cfg(not(feature = "swiftui-symbols"))]
        draw();
        mono(
            ctx,
            "—",
            10.,
            if compact { regular } else { semi },
            ink,
            rect(network + 11.5, y, 6.5, 13.),
        );
    }
    badge_edges(ctx, bounds, 0.85, 0.85);
}

fn strip(ctx: &CGContext, y: f64) {
    ctx.save();
    ctx.translate(0., y);
    let (regular, medium) = unsafe { (NSFontWeightRegular, NSFontWeightMedium) };
    draw_symbol(
        ctx,
        "rectangle.split.1x2",
        10.,
        regular,
        MUTED,
        rect(18., 12.5, 12., 9.),
        Mask::Shape,
    );
    text(ctx, "分屏终端", 11., medium, TEXT, rect(36., 10., 44., 14.));
    keycap(ctx, "⇧⌘J", 85., 8.5, false);
    fill_color(ctx, EDGE);
    ctx.fill_rect(box_at(127., 9.5, 1., 15.));
    mono(
        ctx,
        "未打开项目",
        10.,
        regular,
        MUTED,
        rect(138., 10.5, 50., 13.),
    );
    ctx.restore();
}

fn native_field(ctx: &CGContext, bounds: NSRect, placeholder: bool) {
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
        NSApplicationActivationPolicy, NSBackingStoreType, NSColorSpace, NSTextField, NSView,
        NSWindow, NSWindowStyleMask,
    };
    let mtm = MainThreadMarker::new().expect("AppKit requires main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let frame = NSRect::new(NSPoint::new(0., 0.), bounds.size);
    // SAFETY: create an offscreen, buffered, borderless test window owned by Rust.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe {
        window.setReleasedWhenClosed(false);
    }
    window.setAppearance(
        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
    );
    window.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    let host = NSView::initWithFrame(NSView::alloc(mtm), frame);
    host.setWantsLayer(true);
    window.setContentView(Some(&host));
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);
    field.setBordered(false);
    field.setBezeled(false);
    field.setDrawsBackground(false);
    let [r, g, b, a] = color(if placeholder { MUTED } else { ACCENT }, 1.);
    field.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
        r, g, b, a,
    )));
    if placeholder {
        field.setFont(Some(&NSFont::systemFontOfSize(11.5)));
        field.setPlaceholderString(Some(&NSString::from_str("筛选项目或会话")));
    } else {
        field.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(
            10.5,
            unsafe { NSFontWeightMedium },
        )));
        field.setStringValue(&NSString::from_str("Aa 100%"));
    }
    host.addSubview(&field);
    host.layoutSubtreeIfNeeded();
    host.displayIfNeeded();
    let rep = host.bitmapImageRepForCachingDisplayInRect(frame).unwrap();
    host.cacheDisplayInRect_toBitmapImageRep(frame, &rep);
    ctx.save();
    ctx.translate(bounds.origin.x, bounds.origin.y + bounds.size.height);
    ctx.scale(1., -1.);
    // SAFETY: the CGContext is borrowed only while drawing.
    host.layer()
        .unwrap()
        .renderInContext(unsafe { &*ctx.as_ptr().cast() });
    ctx.restore();
}

fn sidebar(ctx: &CGContext, h: f64) {
    let (regular, medium, semi) = unsafe {
        (
            NSFontWeightRegular,
            NSFontWeightMedium,
            NSFontWeightSemibold,
        )
    };
    let compact = h - 78. < 550.;
    insights(ctx, compact);
    ctx.save();
    if compact {
        ctx.translate(0., -43.);
    }
    activity(ctx);
    draw_symbol(
        ctx,
        "square.stack.3d.up",
        13.,
        semi,
        ACCENT,
        rect(10.5, 269., 16., 16.),
        Mask::Image,
    );
    text(ctx, "项目索引", 13., semi, TEXT, rect(35., 269., 52., 16.));
    mono(ctx, "0", 10., regular, MUTED, rect(95., 270.5, 6.5, 13.));
    #[cfg(feature = "swiftui-symbols")]
    bridge_symbol(ctx, "folder.badge.plus", 14., 0, MUTED, 219.5, 277.);
    #[cfg(not(feature = "swiftui-symbols"))]
    draw_symbol(
        ctx,
        "folder.badge.plus",
        14.,
        medium,
        MUTED,
        rect(210.5, 269.5, 20., 15.),
        Mask::Glyph,
    );
    rounded(ctx, rect(10., 297., 224., 28.), 5., BASE, 0.86, false);
    draw_symbol(
        ctx,
        "line.3.horizontal.decrease",
        11.,
        regular,
        MUTED,
        rect(20.5, 307.5, 11., 6.5),
        Mask::Image,
    );
    native_field(ctx, rect(38., 304.5, 189., 13.), true);
    let layer = CALayer::new();
    layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
    layer.setCornerRadius(5.);
    layer.setBorderWidth(0.85);
    let [r, g, b, a] = color(EDGE, 0.95);
    layer.setBorderColor(Some(
        &NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor(),
    ));
    render_layer(ctx, &layer, rect(10., 297., 224., 28.));
    text(
        ctx,
        "尚未打开项目",
        12.,
        regular,
        MUTED,
        rect(16., 347., 72., 15.),
    );
    ctx.restore();
    ctx.save();
    ctx.translate(0., h - 114.);
    fill_color(ctx, EDGE);
    ctx.fill_rect(box_at(0., 0., 244., 1.));
    draw_symbol(
        ctx,
        "chevron.left",
        10.,
        medium,
        MUTED,
        rect(20., 11.5, 5., 9.),
        Mask::Shape,
    );
    draw_symbol(
        ctx,
        "chevron.right",
        10.,
        medium,
        MUTED,
        rect(48., 11.5, 5., 9.),
        Mask::Shape,
    );
    native_field(ctx, rect(183., 9.5, 50., 13.), false);
    for (x, ink, mid, icon, frame, title) in [
        (
            9.,
            AMBER,
            [0.14665589, 0.14490455, 0.15386182, 0.5425],
            "calendar.badge.clock",
            rect(32.5, 45., 14.5, 12.),
            "定时任务",
        ),
        (
            125.5,
            MUTED,
            [0.1179164, 0.13606104, 0.16688278, 0.5425],
            "archivebox",
            rect(150., 45.5, 11.5, 10.5),
            "归档项目",
        ),
    ] {
        let bounds = rect(x, 31., 109.5, 40.);
        gradient(
            ctx,
            bounds,
            [color(ink, 0.085), mid, color(RAISED, 1.)],
            (0., 0.),
            (1.1136119978661307, 0.14860233911601595),
        );
        draw_symbol(ctx, icon, 11., semi, ink, frame, Mask::Image);
        text(ctx, title, 11., semi, TEXT, rect(x + 42.5, 44., 44., 14.));
        capsule(ctx, bounds, ink, 0.25, 0.8);
    }
    ctx.restore();
}

// SwiftUI weights the interpolation by the endpoint opacities. Sample the
// platform's opaque color ramp in floating point, then convert its coordinates
// to the corresponding positions on the translucent ramp.
fn set_gradient(layer: &CAGradientLayer, stops: &[[f64; 4]]) {
    use core_graphics::{
        base::kCGImageAlphaPremultipliedLast, color_space::kCGColorSpaceExtendedSRGB,
    };
    const COUNT: usize = 4094;
    const FLOAT_COMPONENTS: u32 = 1 << 8;
    let space = CGColorSpace::create_with_name(unsafe { kCGColorSpaceExtendedSRGB }).unwrap();
    let mut colors = Vec::new();
    let mut locations = Vec::new();
    let mut add = |pos: f64, [r, g, b, a]: [f64; 4]| {
        colors.push(NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor());
        locations.push(NSNumber::new_f64(pos / (stops.len() - 1) as f64));
    };
    for (index, pair) in stops.windows(2).enumerate() {
        let (left, right) = (pair[0], pair[1]);
        add(index as f64, left);
        let (a, b) = (left[3], right[3]);
        if a == b {
            continue;
        }
        let ramp = CAGradientLayer::new();
        let endpoints = [left, right]
            .map(|[r, g, b, _]| NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.).CGColor());
        let array = NSArray::from_slice(&endpoints.each_ref().map(|c| (***c).as_ref()));
        // SAFETY: Both objects in the copied array are CGColors.
        unsafe {
            ramp.setColors(Some(&array));
        }
        ramp.setStartPoint(NSPoint::new(0., 0.5));
        ramp.setEndPoint(NSPoint::new(1., 0.5));
        let mut samples = CGContext::create_bitmap_context(
            None,
            COUNT,
            1,
            32,
            0,
            &space,
            kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedLast | FLOAT_COMPONENTS,
        );
        render_layer(&samples, &ramp, rect(0., 0., COUNT as f64, 1.));
        for (i, sample) in samples.data()[..COUNT * 16]
            .as_chunks::<16>()
            .0
            .iter()
            .enumerate()
        {
            let v = (i as f64 + 0.5) / COUNT as f64;
            let p = v * a / (b * (1. - v) + a * v);
            let channel = |i: usize| {
                f64::from(f32::from_le_bytes(
                    sample[i * 4..i * 4 + 4].try_into().unwrap(),
                ))
            };
            add(
                index as f64 + p,
                [channel(0), channel(1), channel(2), a + (b - a) * p],
            );
        }
    }
    add((stops.len() - 1) as f64, *stops.last().unwrap());
    let list = NSArray::from_slice(&colors.iter().map(|c| (***c).as_ref()).collect::<Vec<_>>());
    // SAFETY: all elements are retained CGColors until the layer copies the array.
    unsafe {
        layer.setColors(Some(&list));
    }
    layer.setLocations(Some(&NSArray::from_retained_slice(&locations)));
}

fn gradient<const N: usize>(
    ctx: &CGContext,
    bounds: NSRect,
    stops: [[f64; 4]; N],
    start: (f64, f64),
    end: (f64, f64),
) {
    let layer = CAGradientLayer::new();
    set_gradient(&layer, &stops);
    layer.setStartPoint(NSPoint::new(start.0, start.1));
    layer.setEndPoint(NSPoint::new(end.0, end.1));
    layer.setCornerRadius(bounds.size.height / 2.);
    let circle = bounds.size.width == bounds.size.height;
    if !circle {
        layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
    }
    if N == 5 {
        let parent = CALayer::new();
        layer.setFrame(rect(0., 0., bounds.size.width, bounds.size.height));
        parent.addSublayer(&layer);
        if circle {
            let bytes = stops[0].map(|v| (v * 255.).round() as u8);
            shadow(
                &parent,
                u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]),
                0.06,
                4.,
            );
        } else {
            shadow(&parent, 0, 0.14, 7.);
        }
        render_layer(ctx, &parent, bounds);
    } else {
        render_layer(ctx, &layer, bounds);
    }
}

fn activity(ctx: &CGContext) {
    let dot = rect(12.5, 215.5, 29., 29.);
    circle_layer(ctx, dot, RAISED, 1., 0.);
    circle_layer(ctx, dot, EDGE, 1., 1.1);
    circle_layer(ctx, rect(25., 228., 4., 4.), MUTED, 1., 0.);
    let track = rect(52., 213., 180., 34.);
    let mid = [
        0.061185650527477264,
        0.07277859002351761,
        0.09187322109937668,
        0.9700000286102295,
    ];
    gradient(
        ctx,
        track,
        [
            color(BASE, 1.),
            mid,
            color(RAISED, 0.94),
            mid,
            color(BASE, 1.),
        ],
        (0.5, 0.),
        (0.5, 1.),
    );
    capsule(ctx, track, EDGE, 0.92, 1.);
    capsule(ctx, rect(65., 214., 154., 1.), WHITE, 0.01625, 0.);
    let bars = CGContext::create_bitmap_context(
        None,
        328,
        68,
        8,
        0,
        &CGColorSpace::create_device_rgb(),
        core_graphics::base::kCGImageAlphaPremultipliedLast,
    );
    let spacing = 328. / 28.;
    let [r, g, b, _] = color(MUTED, 1.);
    let muted = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.)
        .colorUsingColorSpace(&objc2_app_kit::NSColorSpace::deviceRGBColorSpace())
        .unwrap();
    let w = spacing * 0.43;
    for i in 0..28 {
        let h = 68. * if i % 4 == 0 { 0.10 } else { 0.065 };
        let x = spacing * (i as f64 + 0.5) - w / 2.;
        bars.set_rgb_fill_color(
            muted.redComponent(),
            muted.greenComponent(),
            muted.blueComponent(),
            if i % 4 == 0 { 0.46 } else { 0.22 },
        );
        bars.add_path(&round_path(box_at(x, 34. - h / 2., w, h), w));
        bars.fill_path();
    }
    shadowed_image(ctx, rect(60., 213., 164., 34.), 0, 0.14, 7., |ctx| {
        ctx.translate(60., 247.);
        ctx.scale(1., -1.);
        ctx.draw_image(box_at(0., 0., 164., 34.), &bars.create_image().unwrap());
    });
}

fn shadowed_image(
    ctx: &CGContext,
    bounds: NSRect,
    ink: u32,
    alpha: f64,
    blur: f64,
    draw: impl FnOnce(&CGContext),
) {
    let (w, h) = (bounds.size.width, bounds.size.height);
    let mut bitmap = CGContext::create_bitmap_context(
        None,
        (w * 2.) as usize,
        (h * 2.) as usize,
        8,
        0,
        &CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap(),
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,
    );
    bitmap.translate(0., 2. * h);
    bitmap.scale(2., -2.);
    bitmap.translate(-bounds.origin.x, -bounds.origin.y);
    draw(&bitmap);
    let stride = bitmap.bytes_per_row();
    let rows = bitmap.height();
    let data = bitmap.data();
    for i in 0..rows / 2 {
        let (top, bottom) = data.split_at_mut((rows - 1 - i) * stride);
        top[i * stride..(i + 1) * stride].swap_with_slice(&mut bottom[..stride]);
    }
    let layer = CALayer::new();
    let image = bitmap.create_image().unwrap();
    // SAFETY: layer contents accept a retained CGImage.
    unsafe { layer.setContents(Some(&*image.as_ptr().cast())) };
    shadow(&layer, ink, alpha, blur);
    render_layer(ctx, &layer, bounds);
}

fn insights(ctx: &CGContext, compact: bool) {
    let (medium, semi) = unsafe { (NSFontWeightMedium, NSFontWeightSemibold) };
    let d = if compact { 50. } else { 64. };
    let centers = if compact {
        [76., 76., 132.]
    } else {
        [89., 89., 164.]
    };
    let symbols = if compact {
        [
            rect(58., 61.5, 13., 14.),
            rect(173.5, 62.5, 13., 12.),
            rect(115.5, 119., 13., 11.),
        ]
    } else {
        [
            rect(56.5, 72., 16., 17.),
            rect(172., 73., 17., 15.),
            rect(114., 148.5, 17., 14.),
        ]
    };
    let labels = if compact {
        [78.5, 77.5, 133.]
    } else {
        [92.5, 91., 166.]
    };
    // OneSidebar currently labels both non-overview circles with the same text.
    for (i, (x, ink, mid, symbol, title)) in [
        (
            64.,
            ACCENT,
            [0.126398772, 0.1809592545, 0.2083069086, 0.565],
            "square.3.layers.3d",
            "总览",
        ),
        (
            180.,
            0x4ade80,
            [0.121119253, 0.181194574, 0.175680935, 0.565],
            "chart.xyaxis.line",
            "用量",
        ),
        (
            122.,
            0xf87171,
            [0.180844277, 0.145591944, 0.168348134, 0.565],
            "point.3.connected.trianglepath.dotted",
            "用量",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let y = centers[i];
        let circle = |inset: f64| {
            rect(
                x - d / 2. + inset,
                y - d / 2. + inset,
                d - inset * 2.,
                d - inset * 2.,
            )
        };
        gradient(
            ctx,
            circle(5.),
            [
                color(ink, 0.13),
                mid,
                color(RAISED, 1.),
                [0.0620367378, 0.07374931127, 0.09308674186, 1.],
                color(BASE, 1.),
            ],
            (0., 0.),
            (1., 1.),
        );
        circle_layer(ctx, circle(5.), ink, 0.34, 1.);
        shadowed_image(ctx, circle(0.), ink, 0.06, 4., |ctx| {
            ring(ctx, x, y, d, ink)
        });
        circle_layer(ctx, circle(2.), WHITE, 0.0312, 0.6);
        let mut frame = symbols[i];
        if compact || i > 0 {
            frame.origin.y += 0.5;
        }
        shadowed_image(ctx, frame, ink, 0.06, 4., |ctx| {
            let points = if compact { 12. } else { 15. };
            #[cfg(feature = "swiftui-symbols")]
            if i < 2 {
                bridge_symbol(
                    ctx,
                    symbol,
                    points,
                    0,
                    ink,
                    x,
                    y - if compact { 7.5 } else { 8.5 },
                );
                return;
            }
            draw_symbol(ctx, symbol, points, medium, ink, symbols[i], Mask::Glyph);
        });
        let font = if compact { 10. } else { 12. };
        let frame = rect(x - font, labels[i], font * 2., font + 3.);
        shadowed_image(ctx, frame, ink, 0.06, 4., |ctx| {
            text(ctx, title, font, semi, TEXT, frame)
        });
    }
}

fn ring(ctx: &CGContext, x: f64, y: f64, d: f64, ink: u32) {
    let layer = CAGradientLayer::new();
    // Each segment is bisected twice in SwiftUI's half-precision paint.
    let mut stops = vec![1., 0.08, 0.18, 1., 0.05, 0.12, 1.];
    stops.iter_mut().for_each(|a| *a = half(*a));
    for _ in 0..2 {
        let mut next = Vec::with_capacity(stops.len() * 2 - 1);
        for pair in stops.windows(2) {
            next.push(pair[0]);
            next.push(half((pair[0] + pair[1]) * 0.5));
        }
        next.push(*stops.last().unwrap());
        stops = next;
    }
    let colors = stops
        .into_iter()
        .map(|alpha| {
            let [r, g, b, a] = color(ink, alpha).map(half);
            NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor()
        })
        .collect::<Vec<_>>();
    let list = NSArray::from_slice(&colors.iter().map(|c| (***c).as_ref()).collect::<Vec<_>>());
    // SAFETY: the list contains only retained CGColor objects. The system
    // conic gradient type is supported from macOS 10.14 onwards.
    unsafe {
        layer.setColors(Some(&list));
        layer.setType(objc2_quartz_core::kCAGradientLayerConic);
    }
    layer.setStartPoint(NSPoint::new(0.5, 0.5));
    layer.setEndPoint(NSPoint::new(1., 0.5));
    ctx.save();
    let w = 1.3;
    let r = (d - w) / 2.;
    ctx.add_path(&round_path(box_at(x - r, y - r, 2. * r, 2. * r), r));
    ctx.set_line_width(w);
    ctx.replace_path_with_stroked_path();
    ctx.clip();
    render_layer(ctx, &layer, rect(x - d / 2., y - d / 2., d, d));
    ctx.restore();
}
fn round_path(bounds: CGRect, radius: f64) -> core_graphics::path::CGPath {
    use core_graphics::{geometry::CGAffineTransform, path::CGPath};
    unsafe extern "C" {
        fn CGPathCreateWithRoundedRect(
            rect: CGRect,
            rx: f64,
            ry: f64,
            tx: *const CGAffineTransform,
        ) -> *mut core_graphics::sys::CGPath;
    }
    // SAFETY: CGPathCreateWithRoundedRect returns an owned immutable path.
    let path = unsafe { CGPathCreateWithRoundedRect(bounds, radius, radius, std::ptr::null()) };
    assert!(!path.is_null());
    unsafe { CGPath::from_ptr(path) }
}
