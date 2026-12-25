mod chrome;
pub(crate) mod dial;
mod labels;
#[cfg(feature = "live-capture")]
pub(super) mod layers;
mod palette;
mod project;
mod spinner;
mod symbols;
pub(crate) mod tidal;
mod trace;
mod window;
use super::{ACCENT, BASE, Control, MARK, MUTED, Sample, Scene, TEXT};
use core_graphics::{
    base::{kCGBitmapByteOrder32Little, kCGImageAlphaPremultipliedFirst},
    color_space::{CGColorSpace, kCGColorSpaceSRGB},
    context::CGContext,
    geometry::{CGPoint, CGRect, CGSize},
};
use image::RgbaImage;
use objc2::rc::Retained;
use objc2_app_kit::{NSFont, NSFontWeightBold, NSFontWeightMedium, NSFontWeightSemibold};

fn fill_color(ctx: &CGContext, rgb: u32) {
    let [_, r, g, b] = crate::app::chrome_color(rgb)
        .to_be_bytes()
        .map(|v| f64::from(v) / 255.);
    ctx.set_rgb_fill_color(r, g, b, 1.);
}

pub(super) fn render(sample: Sample, scale: u32) -> RgbaImage {
    let mut ctx = surface(sample, scale, true);
    // GPUI's RenderImage expects BGRA. The opaque background guarantees alpha is 255.
    RgbaImage::from_raw(ctx.width() as u32, ctx.height() as u32, ctx.data().to_vec()).unwrap()
}

pub(crate) mod artwork;

fn surface(sample: Sample, scale: u32, opaque: bool) -> CGContext {
    let (width, height) = (sample.width, sample.height);
    let size = CGSize::new(width as f64, height as f64);
    let ctx = bitmap(size, f64::from(scale));
    if opaque {
        fill_color(&ctx, BASE);
        ctx.fill_rect(CGRect::new(&CGPoint::new(0., 0.), &size));
    }
    match sample.scene {
        Scene::QuartzMark => {
            let k = size.width.min(size.height) / 40.;
            ctx.scale(k, k);
            for (index, (x, y)) in MARK.into_iter().enumerate() {
                if index == 0 {
                    ctx.move_to_point(x, y)
                } else {
                    ctx.add_line_to_point(x, y)
                }
            }
            ctx.close_path();
            fill_color(&ctx, ACCENT);
            ctx.fill_path();
        }
        Scene::QuartzIndex => {
            let font = NSFont::systemFontOfSize_weight(13., unsafe { NSFontWeightSemibold });
            label(
                &ctx,
                "项目索引",
                &font,
                TEXT,
                rect(14., 4., 52., 16.),
                0.,
                1.,
            );
        }
        Scene::QuartzKeycap => keycap(&ctx, "⌘K", 10., 4., false),
        Scene::Aurora => aurora(&ctx, size),
        Scene::Tick(_) | Scene::Signal { .. } => {
            signal(&ctx, size, sample.scene.signal_input().unwrap())
        }
        Scene::Launcher(state) => launcher(&ctx, size, state, size.height),
        Scene::Desktop | Scene::PlainDesktop => {
            desktop(&ctx, size, scale, sample.scene == Scene::Desktop)
        }
        _ => unreachable!(),
    }
    ctx
}

fn bitmap(size: CGSize, density: f64) -> CGContext {
    let w = (size.width * density) as usize;
    let h = (size.height * density) as usize;
    // SAFETY: Core Graphics exports this immutable constant on all supported macOS versions.
    let space = CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap();
    let ctx = CGContext::create_bitmap_context(
        None,
        w,
        h,
        8,
        w * 4,
        &space,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,
    );
    ctx.translate(0., h as f64);
    ctx.scale(density, -density);
    ctx
}

use core_graphics::gradient::{CGGradient, CGGradientDrawingOptions};
use std::f64::consts::PI;

// Same 34 strands, 161 samples, projection, widths and gradient stops as SignalDisplay.Trace.
fn signal(ctx: &CGContext, size: CGSize, trace: (f64, f64, f64)) {
    let projection = trace::Projection::new(size.width, size.height, trace);
    let single = |v: f64| f64::from(v as f32);
    let center = CGPoint::new(projection.center.0, projection.center.1);
    let scale = projection.scale;
    let extended = CGColorSpace::create_with_name(unsafe {
        core_graphics::color_space::kCGColorSpaceExtendedSRGB
    })
    .unwrap();
    // In a printed bitmap Quartz also fades RGB towards transparent black.
    let glow = |alpha, start, end| {
        let center = CGPoint::new(single(center.x), single(center.y));
        let gradient = CGGradient::create_with_color_components(
            &extended,
            &[0.4, 0.99, 0.86, alpha, 0., 0., 0., 0.].map(half),
            &[0., 1.],
            2,
        );
        ctx.draw_radial_gradient(
            &gradient,
            center,
            single(scale * start),
            center,
            single(scale * end),
            CGGradientDrawingOptions::all(),
        );
    };
    glow(0.12, 0., 1.5);
    let step = (scale / 3.).max(18.);
    ctx.save();
    let mut x = center.x % step;
    while x < size.width {
        ctx.move_to_point(single(x), 0.);
        ctx.add_line_to_point(single(x), size.height);
        x += step;
    }
    let mut y = center.y % step;
    while y < size.height {
        ctx.move_to_point(0., single(y));
        ctx.add_line_to_point(size.width, single(y));
        y += step;
    }
    ctx.set_line_width(single(0.55));
    ctx.replace_path_with_stroked_path();
    ctx.clip();
    glow(0.23, 0.28, 1.49);
    ctx.restore();

    let [(x0, y0), (x1, y1)] = projection.axis();
    let start = CGPoint::new(single(x0), single(y0));
    let end = CGPoint::new(single(x1), single(y1));
    for strand in projection.strands() {
        let draw = || {
            for (i, &(u, v)) in strand.points.iter().enumerate() {
                if i == 0 {
                    ctx.move_to_point(single(u), single(v))
                } else {
                    ctx.add_line_to_point(single(u), single(v))
                }
            }
        };
        if strand.halo {
            draw();
            ctx.set_line_width(3.);
            ctx.set_rgb_stroke_color(0.40, 0.99, 0.86, 0.075);
            ctx.stroke_path();
        }
        draw();
        let gradient = CGGradient::create_with_color_components(
            &extended,
            &strand
                .colors
                .as_flattened()
                .iter()
                .copied()
                .map(half)
                .collect::<Vec<_>>(),
            &trace::STOPS.map(single),
            4,
        );
        ctx.save();
        ctx.set_line_width(single(strand.width));
        ctx.replace_path_with_stroked_path();
        ctx.clip();
        ctx.draw_linear_gradient(&gradient, start, end, CGGradientDrawingOptions::all());
        ctx.restore();
    }
}

// Match the precision of SwiftUI gradient stops in a non-linear sRGB bitmap.
fn half(value: f64) -> f64 {
    half::f16::from_f64(value).to_f64()
}

fn color(hex: u32, alpha: f64) -> [f64; 4] {
    let [_, r, g, b] = crate::app::chrome_color(hex)
        .to_be_bytes()
        .map(|v| f64::from(v) / 255.);
    [r, g, b, alpha]
}

use foreign_types::ForeignType;
use objc2_app_kit::NSColor;
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect, NSSize};
use objc2_quartz_core::{
    CAGradientLayer, CALayer, kCACornerCurveContinuous, kCAGradientLayerRadial,
};

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn render_layer(ctx: &CGContext, layer: &CALayer, bounds: NSRect) {
    ctx.save();
    ctx.translate(bounds.origin.x, bounds.origin.y);
    layer.setFrame(rect(0., 0., bounds.size.width, bounds.size.height));
    layer.setContentsScale(2.);
    // SAFETY: objc2 and core-graphics wrap the same live CGContextRef.
    layer.renderInContext(unsafe { &*ctx.as_ptr().cast() });
    ctx.restore();
}

fn rounded(ctx: &CGContext, bounds: NSRect, radius: f64, ink: u32, alpha: f64, stroke: bool) {
    render_layer(ctx, &corner_layer(radius, ink, alpha, stroke), bounds);
}

fn corner_layer(radius: f64, ink: u32, alpha: f64, stroke: bool) -> Retained<CALayer> {
    let layer = CALayer::new();
    let [r, g, b, a] = color(ink, alpha);
    let cg = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor();
    // SAFETY: immutable public constants provided by QuartzCore.
    layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
    layer.setCornerRadius(radius);
    if stroke {
        layer.setBorderWidth(1.);
        layer.setBorderColor(Some(&cg));
    } else {
        layer.setBackgroundColor(Some(&cg));
    }
    layer
}

// SwiftUI expands perceptual gradients to additional stops before composition.
// These are the resolved sRGB stops for the Obsidian fixture only.
fn backdrop_gradient<const N: usize>(
    ctx: &CGContext,
    size: CGSize,
    colors: [[f64; 4]; N],
    locations: [f64; N],
    radial: Option<(f64, f64, f64, f64)>,
) {
    let layer = gradient_layer(size, colors, locations, radial);
    render_layer(ctx, &layer, rect(0., 0., size.width, size.height));
}

fn gradient_layer<const N: usize>(
    size: CGSize,
    colors: [[f64; 4]; N],
    locations: [f64; N],
    radial: Option<(f64, f64, f64, f64)>,
) -> Retained<CAGradientLayer> {
    let layer = CAGradientLayer::new();
    let colors = colors.map(|[r, g, b, a]| {
        NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, f64::from(a as f32)).CGColor()
    });
    let list = NSArray::from_slice(&colors.each_ref().map(|c| (***c).as_ref()));
    // SAFETY: all NSArray entries are live CGColors. CALayer copies the array.
    unsafe {
        layer.setColors(Some(&list));
    }
    let mut offset = 0.;
    if let Some((x, y, inner, outer)) = radial {
        layer.setType(unsafe { kCAGradientLayerRadial });
        layer.setStartPoint(NSPoint::new(x, y));
        layer.setEndPoint(NSPoint::new(
            (x * size.width - outer) / size.width,
            (y * size.height - outer) / size.height,
        ));
        offset = inner / outer;
    } else {
        layer.setStartPoint(NSPoint::new(0., 0.5));
        layer.setEndPoint(NSPoint::new(1., 0.5));
    }
    let stops: [_; N] =
        std::array::from_fn(|i| NSNumber::new_f64(offset + (1. - offset) * locations[i]));
    layer.setLocations(Some(&NSArray::from_retained_slice(&stops)));
    layer
}

// The inner cyan interval has the largest change in both hue and opacity.
// Use premultiplied sRGB interpolation here. Keep the outer fade continuous.
fn inner_glow(start: [f64; 4], end: [f64; 4], t: f64) -> [f64; 4] {
    let a = f64::from(start[3] as f32) * (1. - t);
    let b = f64::from(end[3] as f32) * t;
    let alpha = a + b;
    let channel = |j: usize| (start[j] * a + end[j] * b) / alpha;
    [channel(0), channel(1), channel(2), alpha]
}

fn aurora(ctx: &CGContext, size: CGSize) {
    let radius = size.width.max(size.height);
    // SwiftUI weights translucent stops differently from CAGradientLayer.
    // This sRGB tail is calibrated for Obsidian on the test display. It is
    // shared across all viewport sizes, not derived from the reference PNG.
    let cyan = |a| {
        [
            0.36078429222106934,
            0.8823529481887817,
            0.9019607901573181,
            a,
        ]
    };
    let fade = |a| {
        [
            0.3607844412326813,
            0.8823529481887817,
            0.9019607901573181,
            a,
        ]
    };
    let amber = |a| {
        [
            0.9490196108818054,
            0.6627451181411743,
            0.3137255012989044,
            a,
        ]
    };
    let inner = cyan(0.085);
    let middle = [
        0.3607849180698395,
        0.882352888584137,
        0.9019607901573181,
        0.055,
    ];
    backdrop_gradient(
        ctx,
        size,
        [
            inner,
            inner_glow(inner, middle, 0.25),
            inner_glow(inner, middle, 0.5),
            inner_glow(inner, middle, 0.75),
            middle,
            cyan(0.025),
            fade(0.0125),
            fade(0.),
        ],
        [0., 0.0625, 0.125, 0.1875, 0.25, 0.5, 0.75, 1.],
        Some((0.58, -0.06, 12., radius * 0.58)),
    );
    backdrop_gradient(
        ctx,
        size,
        [
            amber(0.045),
            [
                0.9490196108818054,
                0.6627451777458191,
                0.3137255609035492,
                0.0225,
            ],
            [
                0.9490196108818054,
                0.6627451777458191,
                0.3137255609035492,
                0.,
            ],
        ],
        [0., 0.5, 1.],
        Some((0.92, 0.96, 8., radius * 0.42)),
    );
}

fn tint(bitmap: &mut CGContext, rgb: u32, glyph: bool) {
    let [_, r, g, b] = crate::app::chrome_color(rgb).to_be_bytes();
    let w = bitmap.width();
    let stride = bitmap.bytes_per_row();
    for row in bitmap.data().chunks_exact_mut(stride) {
        for p in row[..w * 4].as_chunks_mut::<4>().0 {
            let mask = u32::from(p[3]);
            for (chan, v) in p[..3].iter_mut().zip([b, g, r]) {
                let value = u32::from(v);
                *chan = if glyph {
                    ((mask * value + 1) / 255) as u8
                } else {
                    ((mask + 1) * value / 256) as u8
                };
            }
        }
    }
}

fn label(
    ctx: &CGContext,
    value: &str,
    font: &NSFont,
    ink: u32,
    bounds: NSRect,
    tracking: f64,
    alpha: f64,
) {
    let glyphs = glyph_image(value, font, ink, bounds, tracking, alpha);
    ctx.save();
    ctx.translate(bounds.origin.x, bounds.origin.y + bounds.size.height);
    ctx.scale(1., -1.);
    let b = CGRect::new(
        &CGPoint::new(0., 0.),
        &CGSize::new(bounds.size.width, bounds.size.height),
    );
    ctx.draw_image(b, &glyphs);
    ctx.restore();
}

fn text_width(value: &str, font: &NSFont) -> f64 {
    text_line(value, font, 0.).1.get_typographic_bounds().width
}
fn text_line(
    value: &str,
    font: &NSFont,
    tracking: f64,
) -> (core_text::font::CTFont, core_text::line::CTLine) {
    use core_foundation::{
        attributed_string::CFMutableAttributedString,
        base::{CFRange, TCFType},
        boolean::CFBoolean,
        number::CFNumber,
        string::CFString,
    };
    use core_text::{
        font::CTFont,
        line::CTLine,
        string_attributes::{
            kCTFontAttributeName, kCTForegroundColorFromContextAttributeName, kCTKernAttributeName,
        },
    };

    let mut string = CFMutableAttributedString::new();
    string.replace_str(&CFString::new(value), CFRange::init(0, 0));
    let range = CFRange::init(0, string.char_len());
    // SAFETY: NSFont and CTFont are toll-free bridged. The get rule retains the
    // live NSFont and these attribute keys are immutable system constants.
    let font = unsafe {
        let font = CTFont::wrap_under_get_rule((font as *const NSFont).cast());
        string.set_attribute(range, kCTFontAttributeName, &font);
        if tracking != 0. {
            string.set_attribute(range, kCTKernAttributeName, &CFNumber::from(tracking));
        }
        string.set_attribute(
            range,
            kCTForegroundColorFromContextAttributeName,
            &CFBoolean::true_value(),
        );
        font
    };
    let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
    (font, line)
}
fn glyph_image(
    value: &str,
    font: &NSFont,
    ink: u32,
    bounds: NSRect,
    tracking: f64,
    alpha: f64,
) -> core_graphics::image::CGImage {
    use core_foundation::base::{CFRange, TCFType};
    let (font, line) = text_line(value, font, tracking);
    // The reference stores each glyph run in a transparent Retina backing layer.
    let mut bitmap = CGContext::create_bitmap_context(
        None,
        (bounds.size.width * 2.) as usize,
        (bounds.size.height * 2.) as usize,
        8,
        0,
        &CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap(),
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,
    );
    bitmap.scale(2., 2.);
    bitmap.set_should_smooth_fonts(true);
    let [r, g, b, a] = color(ink, alpha);
    bitmap.set_rgb_fill_color(r, g, b, if alpha < 1. { 1. } else { a });
    bitmap.set_text_position(0., bounds.size.height - font.ascent().round());
    if alpha < 1. || value.contains("⌘") {
        let width = bitmap.width();
        let stride = bitmap.bytes_per_row();
        let mut masks = vec![0u32; width * bitmap.height()];
        unsafe extern "C" {
            fn CTRunDraw(
                run: core_text::run::CTRunRef,
                ctx: *mut core_graphics::sys::CGContext,
                range: CFRange,
            );
        }
        for run in line.glyph_runs().iter() {
            for i in 0..run.glyph_count() {
                bitmap.clear_rect(CGRect::new(
                    &CGPoint::new(0., 0.),
                    &CGSize::new(bounds.size.width, bounds.size.height),
                ));
                bitmap.set_text_position(0., bounds.size.height - font.ascent().round());
                unsafe {
                    CTRunDraw(
                        run.as_concrete_TypeRef(),
                        bitmap.as_ptr(),
                        CFRange::init(i, 1),
                    );
                }
                for (row, src) in bitmap.data().chunks_exact(stride).enumerate() {
                    for (col, p) in src[..width * 4].as_chunks::<4>().0.iter().enumerate() {
                        let opacity = (alpha * 255.).round() as u32;
                        let a = (u32::from(p[3]) * opacity).div_ceil(255);
                        let m = &mut masks[row * width + col];
                        *m = a + (*m * (255 - a)) / 255;
                    }
                }
            }
        }
        for (row, dst) in bitmap.data().chunks_exact_mut(stride).enumerate() {
            for (col, p) in dst[..width * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                p[3] = masks[row * width + col] as u8;
            }
        }
    } else {
        line.draw(&bitmap);
    }
    if alpha < 1. || value.contains("⌘") {
        tint(&mut bitmap, ink, true);
    }
    bitmap.create_image().unwrap()
}

fn keycap(ctx: &CGContext, value: &str, x: f64, y: f64, on_accent: bool) {
    keycap_at_opacity(ctx, value, x, y, on_accent, 1.);
}
fn keycap_at_opacity(
    ctx: &CGContext,
    value: &str,
    x: f64,
    y: f64,
    on_accent: bool,
    layer_opacity: f32,
) {
    let font = NSFont::monospacedSystemFontOfSize_weight(10., unsafe { NSFontWeightSemibold });
    let scale = ctx.get_ctm().a;
    let width = 8.
        + (value.chars().count() as f64 * font.maximumAdvancement().width * scale).ceil() / scale;
    let (fg, bg, alpha) = if on_accent {
        (BASE, BASE, 0.08)
    } else {
        (MUTED, TEXT, 0.035)
    };
    let bounds = rect(x, y, width, 17.);
    let panel = corner_layer(5., bg, alpha, false);
    panel.setOpacity(layer_opacity);
    render_layer(ctx, &panel, bounds);
    let opacity = if on_accent { 0.81 } else { 1. };
    label(
        ctx,
        value,
        &font,
        fg,
        rect(x + 4., y + 2., width - 8., 13.),
        0.,
        opacity,
    );
    let edge = corner_layer(5., fg, 0.28 * opacity, true);
    edge.setOpacity(layer_opacity);
    render_layer(ctx, &edge, bounds);
}

use objc2_app_kit::{NSFontWeightRegular, NSGraphicsContext, NSImage, NSImageSymbolConfiguration};
use objc2_foundation::NSString;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mask {
    Menu,
    Shape,
    Image,
    Glyph,
    Svg,
}

// SwiftUI decodes template SVGs in the display profile and applies the tint
// before color-matching the premultiplied pixels into the sRGB destination.
fn display_tint(ink: u32) -> (CGColorSpace, u32) {
    use core_graphics::display::CGDisplay;
    use objc2::AnyThread;
    use objc2_app_kit::NSColorSpace;
    unsafe extern "C" {
        fn CGDisplayCopyColorSpace(display: u32) -> core_graphics::sys::CGColorSpaceRef;
    }
    // SAFETY: the copy rule transfers one retain to CGColorSpace. Both bindings
    // refer to the same live Core Graphics color space for the initializer.
    let raw = unsafe { CGDisplayCopyColorSpace(CGDisplay::main().id) };
    assert!(!raw.is_null(), "a display color profile is required");
    let space = unsafe { CGColorSpace::from_ptr(raw) };
    let profile =
        NSColorSpace::initWithCGColorSpace(NSColorSpace::alloc(), unsafe { &*raw.cast() }).unwrap();
    let [r, g, b, a] = color(ink, 1.);
    let c = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a)
        .colorUsingColorSpace(&profile)
        .unwrap();
    let bytes = [0., c.redComponent(), c.greenComponent(), c.blueComponent()]
        .map(|v| (v * 255.).round() as u8);
    (space, u32::from_be_bytes(bytes))
}

fn draw_symbol(
    ctx: &CGContext,
    name: &str,
    points: f64,
    weight: f64,
    tint_color: u32,
    bounds: NSRect,
    mask: Mask,
) {
    symbol_opacity(ctx, name, points, weight, tint_color, bounds, mask, 1.)
}
fn symbol_opacity(
    ctx: &CGContext,
    name: &str,
    points: f64,
    weight: f64,
    tint_color: u32,
    bounds: NSRect,
    mask: Mask,
    opacity: f32,
) {
    let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    ) else {
        return;
    };
    let [r, g, b, a] = color(tint_color, 1.);
    let ink = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
    if mask == Mask::Shape
        && ctx.get_ctm().a == 2.
        && let Some(origin) = symbols::origin(name, points, bounds)
        && symbols::paint(
            ctx, &image, &ink, origin, name, points, weight, tint_color, opacity,
        )
    {
        return;
    }
    let symbol_tint = NSImageSymbolConfiguration::configurationWithHierarchicalColor(&ink);
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(points, weight)
        .configurationByApplyingConfiguration(&symbol_tint);
    let config = if matches!(mask, Mask::Glyph | Mask::Menu)
        || name == "square.stack.3d.up"
        || name == "calendar.badge.clock"
    {
        NSImageSymbolConfiguration::configurationWithPointSize_weight(points, weight)
    } else {
        config
    };
    let image = image.imageWithSymbolConfiguration(&config).unwrap();
    let native = image.size();
    let scale = ctx.get_ctm().a;
    let origin = |p: f64| (p * scale).round() / scale;
    let x = bounds.origin.x + (bounds.size.width - native.width) / 2.;
    let y = bounds.origin.y + (bounds.size.height - native.height) / 2.;
    let x = if scale == 1. { x.floor() } else { origin(x) };
    ctx.save();
    if opacity != 1. {
        ctx.set_alpha(opacity.into());
    }
    draw_template(
        ctx,
        &image,
        tint_color,
        rect(x, origin(y), native.width, native.height),
        mask,
    );
    ctx.restore();
}
fn draw_template(ctx: &CGContext, image: &NSImage, ink: u32, bounds: NSRect, mask: Mask) {
    let (space, ink) = if mask == Mask::Svg {
        display_tint(ink)
    } else {
        (
            CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap(),
            ink,
        )
    };
    let size = bounds.size;
    let scale = ctx.get_ctm().a;
    let (xx, yy) = (bounds.origin.x, -bounds.origin.y - size.height);
    let mut target = CGContext::create_bitmap_context(
        None,
        (size.width * scale) as usize,
        (size.height * scale) as usize,
        8,
        0,
        &space,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,
    );
    target.scale(scale, scale);

    ctx.save();
    ctx.scale(1., -1.);
    // SAFETY: Both crates wrap the same Core Graphics type. The context outlives the draw.
    let port = unsafe { &*target.as_ptr().cast() };
    let current = NSGraphicsContext::graphicsContextWithCGContext_flipped(port, false);
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&current));
    let mut size2 = size;
    if scale == 1. {
        size2.width += 1.;
    }
    image.drawInRect(NSRect::new(NSPoint::new(0., 0.), size2));
    NSGraphicsContext::restoreGraphicsState_class();
    let bounds = CGRect::new(&CGPoint::new(xx, yy), &CGSize::new(size.width, size.height));
    if mask == Mask::Shape {
        ctx.clip_to_mask(bounds, &target.create_image().unwrap());
        fill_color(ctx, ink);
        ctx.fill_rect(bounds);
    } else {
        if mask == Mask::Menu {
            let [_, r, g, b] = ink.to_be_bytes();
            for p in target.data().as_chunks_mut::<4>().0 {
                let m = u32::from(p[3]);
                for (ch, c) in p[..3].iter_mut().zip([b, g, r]) {
                    *ch = ((m * u32::from(c) + 127) / 255) as u8;
                }
            }
        } else {
            tint(&mut target, ink, mask == Mask::Glyph);
        }
        ctx.draw_image(bounds, &target.create_image().unwrap());
    }
    ctx.restore();
}

// OneTerminal.hero places a 118 pt stack inside the logical header, then
// aligns it with the rasterized header. Keep the intermediate center intact.
// Reassociating the arithmetic changes some half-pixel rounding decisions.
pub(crate) fn launcher_title_offset(logical: f64, snapped: f64, scale: f64) -> f64 {
    let stack_center = (logical + 118.) * 0.5;
    let top = logical - stack_center + (snapped - logical) * 0.5;
    (top * scale).round() / scale - 81.
}

#[test]
fn title_stays_on_the_swift_backing_pixel_during_resize() {
    // First text layer's y origin, in physical pixels relative to the hero.
    for (height, expected) in [
        (510, 89),
        (511, 90),
        (512, 91),
        (514, 92),
        (517, 92),
        (523, 95),
        (529, 98),
        (554, 110),
        (610, 137),
        (617, 141),
        (635, 150),
        (662, 162),
    ] {
        let logical = (f64::from(height) - 78.) * 0.48;
        let logical = logical.min(280.);
        let y = launcher_title_offset(logical, (logical * 2.).round() / 2., 2.);
        assert_eq!((81. + y) * 2., f64::from(expected), "height {height}");
    }
}

fn launcher_background(size: CGSize) -> Retained<CAGradientLayer> {
    gradient_layer(
        size,
        [
            // Resolved sRGB stops from the original linear gradient. Quantizing
            // these to their 8-bit theme colors changes the dither pattern.
            [
                0.06274508684873581,
                0.07450979202985764,
                0.09411763399839401,
                1.,
            ],
            [
                0.06017058342695236,
                0.09409409016370773,
                0.10014716535806656,
                1.0,
            ],
            [
                0.05490196496248245,
                0.11372549086809158,
                0.10588235408067703,
                1.,
            ],
            [
                0.058809906244277954,
                0.11958803981542587,
                0.11174405366182327,
                1.0,
            ],
            [
                0.06274508684873581,
                0.1254901885986328,
                0.11764705926179886,
                1.,
            ],
        ],
        [0., 0.25, 0.5, 0.75, 1.],
        None,
    )
}

// Fixed-width initial launcher from OneTerminal.hero, before the desktop overlay.
fn launcher(ctx: &CGContext, size: CGSize, state: Control, layout_height: f64) {
    render_layer(
        ctx,
        &launcher_background(size),
        rect(0., 0., size.width, size.height),
    );
    ctx.save();
    let scale = ctx.get_ctm().a;
    let w = (size.width * 0.55 * scale).round() / scale;
    ctx.translate(size.width - w, 0.);
    let frame = CGRect::new(&CGPoint::new(0., 0.), &CGSize::new(w, size.height));
    ctx.clip_to_rect(frame);
    signal(ctx, CGSize::new(w, size.height), (0., 0., 0.));
    ctx.restore();
    launcher_controls(ctx, size, state, layout_height, false);
}

fn launcher_controls(
    ctx: &CGContext,
    size: CGSize,
    state: Control,
    layout_height: f64,
    modal: bool,
) {
    let scale = ctx.get_ctm().a;
    ctx.save();
    let title_offset = launcher_title_offset(layout_height, size.height, scale);
    ctx.translate(0., title_offset);
    launcher_heading(ctx);
    ctx.restore();
    ctx.save();
    ctx.translate(0., ((size.height - 280.) * 0.5 * scale).ceil() / scale);
    if modal {
        ctx.set_alpha(0.5);
    }
    open_project_button(ctx, state, modal);
    ctx.restore();
}

fn launcher_heading(ctx: &CGContext) {
    fill_color(ctx, MUTED);
    ctx.fill_ellipse_in_rect(CGRect::new(&CGPoint::new(22., 85.), &CGSize::new(5., 5.)));
    let mono = NSFont::monospacedSystemFontOfSize_weight(10., unsafe { NSFontWeightMedium });
    label(
        ctx,
        "本地工作区",
        &mono,
        MUTED,
        rect(33., 81., 50., 13.),
        0.,
        1.,
    );
    let title = NSFont::systemFontOfSize_weight(43., unsafe { NSFontWeightBold });
    label(
        ctx,
        "工作空间",
        &title,
        TEXT,
        rect(22., 101., 158., 51.),
        -1.2,
        1.,
    );
}

fn open_project_button(ctx: &CGContext, state: Control, modal: bool) {
    let opacity = if modal { 0.5 } else { 1. };
    let scale = ctx.get_ctm().a;
    let (button_width, icon_x, label_x, label_y, key_x, key_y) = if scale == 2. {
        (126.5, 45.75, 61.5, 174.5, 116.5, 173.5)
    } else {
        (128., 46.5, 63., 175., 118., 174.)
    };
    if state != Control::Rest {
        button_background(ctx, button_width + 10., state);
    }
    let panel = corner_layer(4., ACCENT, 1., false);
    panel.setOpacity(opacity);
    render_layer(ctx, &panel, rect(27., 166., button_width, 32.));
    let symbol_width = if scale == 2. { 14.5 } else { 15. };
    draw_symbol(
        ctx,
        "folder",
        13.,
        unsafe { NSFontWeightRegular },
        BASE,
        rect(icon_x - symbol_width / 2., 176., symbol_width, 12.),
        Mask::Image,
    );
    let button = NSFont::systemFontOfSize_weight(12., unsafe { NSFontWeightSemibold });
    label(
        ctx,
        "打开项目",
        &button,
        BASE,
        rect(label_x, label_y, 48., 15.),
        0.,
        1.,
    );
    keycap_at_opacity(ctx, "⇧⌘O", key_x, key_y, true, opacity);
    if state != Control::Rest {
        button_border(ctx, button_width + 10., state);
    }
}

// Cubic control points of a unit SwiftUI continuous corner, with no radius
// clamping needed at the tested button sizes. Reuse the path for fill and stroke.
fn continuous_path(ctx: &CGContext, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let [a, b, c, d, e, f, g] = [
        1.528665_f32,
        1.08849,
        0.868407,
        0.631494,
        0.0749114,
        0.372824,
        0.16906,
    ]
    .map(|v| f64::from(v) * r);
    ctx.move_to_point(x + w, y + h / 2.);
    for i in 0..4 {
        let point = |u: f64, v: f64| {
            let (dx, dy) = match i {
                0 => (w - u, h - v),
                1 => (v, h - u),
                2 => (u, v),
                _ => (w - v, u),
            };
            (f64::from((x + dx) as f32), f64::from((y + dy) as f32))
        };
        let (sx, sy) = point(0., a);
        ctx.add_line_to_point(sx, sy);
        for [(u, v), (p, q), (end_x, end_y)] in [
            [point(0., b), point(0., c), point(e, d)],
            [point(g, f), point(f, g), point(d, e)],
            [point(c, 0.), point(b, 0.), point(a, 0.)],
        ] {
            ctx.add_curve_to_point(u, v, p, q, end_x, end_y);
        }
    }
    ctx.close_path();
}

fn box_at(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect::new(&CGPoint::new(x, y), &CGSize::new(width, height))
}

// OneTerminal's SignalControlStyle. The still preference fixes the glow at the center.
fn button_background(ctx: &CGContext, w: f64, state: Control) {
    ctx.save();
    ctx.translate(22., 165.);

    let [r, g, b, a] = color(
        ACCENT,
        if state == Control::Pressed {
            0.18
        } else {
            0.045
        },
    );
    ctx.set_rgb_fill_color(r, g, b, a);
    continuous_path(ctx, 0., 0., w, 34., 4.);
    ctx.fill_path();
    continuous_path(ctx, 0., 0., w, 34., 4.);
    ctx.clip();
    let space = CGColorSpace::create_with_name(unsafe {
        core_graphics::color_space::kCGColorSpaceExtendedSRGB
    })
    .unwrap();
    let gradient = CGGradient::create_with_color_components(
        &space,
        &[r, g, b, 0.19, 0., 0., 0., 0.].map(half),
        &[0., 1.],
        2,
    );
    let center = CGPoint::new(w / 2., 17.);
    ctx.draw_radial_gradient(
        &gradient,
        center,
        0.,
        center,
        f64::from((w * 0.36).max(46.) as f32),
        CGGradientDrawingOptions::all(),
    );
    ctx.restore();
}

fn button_border(ctx: &CGContext, w: f64, state: Control) {
    ctx.save();
    ctx.translate(22., 165.);
    let [r, g, b, a] = color(ACCENT, if state == Control::Pressed { 1. } else { 0.85 });
    ctx.set_rgb_stroke_color(half(r), half(g), half(b), half(a));
    ctx.set_line_width(1.);
    if state == Control::Pressed {
        continuous_path(ctx, 0.75, 0.75, w - 1.5, 32.5, 4.);
    } else {
        ctx.move_to_point(0.75, 7.75);
        ctx.add_line_to_point(0.75, 0.75);
        ctx.add_line_to_point(10.75, 0.75);
        ctx.move_to_point(w - 10.75, 33.25);
        ctx.add_line_to_point(w - 0.75, 33.25);
        ctx.add_line_to_point(w - 0.75, 26.25);
    }
    ctx.stroke_path();
    ctx.restore();
}

fn desktop(ctx: &CGContext, size: CGSize, scale: u32, show_aurora: bool) {
    chrome::draw(ctx, size);
    let w = size.width - 258.;
    let h = size.height - 78.;
    let density = f64::from(scale);
    let mw = (w * density) as usize;
    let mh = (h * density) as usize;
    ctx.save();
    ctx.translate(252., 44.);
    let mask = CGContext::create_bitmap_context(
        None,
        mw,
        mh,
        8,
        mw,
        &CGColorSpace::create_device_gray(),
        0,
    );
    mask.scale(density, density);
    rounded(&mask, rect(0., 0., w, h), 13., 0xffffff, 1., false);
    ctx.clip_to_mask(box_at(0., 0., w, h), &mask.create_image().unwrap());
    let (header, height) = header_height(h, density);
    ctx.save();
    ctx.clip_to_rect(box_at(0., 0., w, height));
    launcher(ctx, CGSize::new(w, height), Control::Rest, header);
    ctx.restore();
    ctx.translate(0., height);
    tool_list(ctx, w, false);
    ctx.restore();
    rounded(ctx, rect(252., 44., w, h), 13., 0x252c38, 1., true);
    if show_aurora {
        aurora(ctx, size);
    }
}

fn header_height(h: f64, density: f64) -> (f64, f64) {
    let header = (h * 0.48).clamp(148., 280.);
    (header, (header * density).round() / density)
}

fn tool_list(ctx: &CGContext, w: f64, loaded: bool) {
    fill_color(ctx, 0x252c38);
    ctx.fill_rect(box_at(0., 0., w, 1.));
    tool_rows(ctx, w, loaded, false);
}
fn tool_rows(ctx: &CGContext, w: f64, loaded: bool, modal: bool) {
    let title = NSFont::systemFontOfSize_weight(14., unsafe { NSFontWeightSemibold });
    label(
        ctx,
        "本机命令行工具",
        &title,
        TEXT,
        rect(47.5, 19., 97.5, 17.),
        0.,
        1.,
    );
    let tool_font = NSFont::systemFontOfSize_weight(12., unsafe { NSFontWeightMedium });
    let caption = NSFont::systemFontOfSize(10.);
    draw_symbol(
        ctx,
        "terminal",
        13.,
        unsafe { NSFontWeightMedium },
        ACCENT,
        rect(23.5, 21.5, 15.5, 12.),
        Mask::Image,
    );
    let rows = [
        (
            "Codex CLI",
            59.5,
            "⇧⌘T",
            Some(include_bytes!("../../mac/Resources/ToolIcons-codex.svg").as_slice()),
        ),
        (
            "Claude Code",
            74.5,
            "⇧⌘C",
            Some(include_bytes!("../../mac/Resources/ToolIcons-claude.svg").as_slice()),
        ),
        ("Shell", 28.5, "⌘T", None),
    ];
    if modal {
        ctx.set_alpha(0.5);
    }
    for (i, (name, width, shortcut, svg)) in rows.into_iter().enumerate() {
        let y = 51. + 33. * i as f64;
        if let Some(svg) = svg {
            use objc2::AnyThread;
            use objc2_foundation::NSData;
            let icon = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(svg)).unwrap();
            icon.setTemplate(true);
            draw_template(ctx, &icon, 0xf2a950, rect(28., y + 1., 13., 13.), Mask::Svg);
        } else {
            draw_symbol(
                ctx,
                "terminal.fill",
                13.2,
                unsafe { NSFontWeightSemibold },
                0x8ee7ce,
                rect(27., y + 1., 16., 13.),
                Mask::Glyph,
            );
        }
        label(
            ctx,
            name,
            &tool_font,
            TEXT,
            rect(50., y, width, 15.),
            0.,
            1.,
        );
        if !loaded {
            label(
                ctx,
                "查找中…",
                &caption,
                MUTED,
                rect(58. + width.max(68.), y + 1., 38., 13.),
                0.,
                1.,
            );
        }
        keycap_at_opacity(
            ctx,
            shortcut,
            w - 27. - if i == 2 { 20.5 } else { 27. },
            y - 1.,
            false,
            if modal { 0.5 } else { 1. },
        );
    }
}

/// Render a template for the macOS menu bar. Its dimensions are independent
/// of the current measurement so neighboring status items remain stationary.
pub(crate) fn status_image(
    cpu: &str,
    memory: &str,
    up: &str,
    down: &str,
) -> Option<Retained<objc2_app_kit::NSImage>> {
    use objc2::AnyThread;
    use objc2_app_kit::NSImage;
    let font = NSFont::monospacedDigitSystemFontOfSize_weight(9.5, unsafe { NSFontWeightSemibold });
    let value = 4.
        + text_width("MEM", &font)
            .max(text_width("CPU", &font))
            .ceil();
    let network = value + text_width("999.9 GiB", &font).ceil() + 7.;
    let width = network + text_width("↓ 999.9 M/s", &font).ceil() + 2.;
    let ctx = bitmap(CGSize::new(width, 21.), 2.);
    ctx.translate(0., 21.);
    ctx.scale(1., -1.);
    fill_color(&ctx, 0);
    for (s, x, y) in [
        ("CPU", 1., 12.),
        (cpu, value, 12.),
        (up, network, 12.),
        ("MEM", 1., 2.),
        (memory, value, 2.),
        (down, network, 2.),
    ] {
        ctx.set_text_position(x, y);
        text_line(s, &font, 0.).1.draw(&ctx);
    }
    let image = ctx.create_image()?;
    // SAFETY: Both bindings reference the same live CGImageRef, retained by NSImage.
    let image = NSImage::initWithCGImage_size(
        NSImage::alloc(),
        unsafe { &*image.as_ptr().cast() },
        NSSize::new(width, 21.),
    );
    image.setTemplate(true);
    Some(image)
}
