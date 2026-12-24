//! Let the window server composite independent layers inside a Rust-owned
//! NSView. The capture library is an observer and does not create this view.
use super::*;
use anyhow::{Context, Result};
use core_graphics::image::CGImage;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSView;
use objc2_core_graphics::CGMutablePath;
use objc2_quartz_core::CAShapeLayer;

fn place(parent: &CALayer, layer: &CALayer, frame: NSRect) {
    layer.setContentsScale(2.);
    layer.setFrame(frame);
    parent.addSublayer(layer);
}

fn image_layer(parent: &CALayer, image: CGImage, frame: NSRect) {
    let layer = CALayer::new();
    // SAFETY: CALayer retains the CGImage and releases it with its contents.
    unsafe { layer.setContents(Some(&*image.as_ptr().cast())) };
    place(parent, &layer, frame);
}

fn stencil(parent: &CALayer, image: CGImage, frame: NSRect, ink: u32) {
    let layer = CALayer::new();
    let [r, g, b, a] = color(ink, 1.);
    let ink = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor();
    layer.setBackgroundColor(Some(&ink));
    let mask = CALayer::new();
    mask.setContentsScale(2.);
    mask.setFrame(NSRect::new(NSPoint::new(0., 0.), frame.size));
    // SAFETY: Core Animation retains the CGImage. This unattached layer is
    // used only as a mask for its parent and has no descendants.
    unsafe {
        mask.setContents(Some(&*image.as_ptr().cast()));
        layer.setMask(Some(&mask));
    }
    place(parent, &layer, frame);
}

fn mark(parent: &CALayer, frame: NSRect) {
    let path = CGMutablePath::new();
    let k = frame.size.width.min(frame.size.height) / 40.;
    for (i, (x, y)) in MARK.into_iter().enumerate() {
        // SAFETY: Null is the identity transform for CGPath construction.
        unsafe {
            if i == 0 {
                CGMutablePath::move_to_point(Some(&path), std::ptr::null(), k * x, k * y);
            } else {
                CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), k * x, k * y);
            }
        }
    }
    CGMutablePath::close_subpath(Some(&path));
    let layer = CAShapeLayer::new();
    let [r, g, b, a] = color(ACCENT, 1.);
    layer.setFillColor(Some(
        &NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor(),
    ));
    layer.setPath(Some(&path));
    place(parent, &layer, frame);
}

fn painted(parent: &CALayer, frame: NSRect, f: impl FnOnce(&CGContext)) -> Result<()> {
    let ctx = bitmap(CGSize::new(frame.size.width, frame.size.height), 2.);
    f(&ctx);
    image_layer(
        parent,
        ctx.create_image().context("no layer bitmap")?,
        frame,
    );
    Ok(())
}

fn add_launcher(parent: &CALayer, size: CGSize, state: Control, logical_height: f64) -> Result<()> {
    let (w, h) = (size.width, size.height);
    let frame = rect(0., 0., w, h);
    place(parent, &launcher_background(size), frame);
    let width = (w * 0.55 * 2.).round() / 2.;
    painted(parent, rect(w - width, 0., width, h), |ctx| {
        signal(ctx, CGSize::new(width, h), (0., 0., 0.));
    })?;
    painted(parent, frame, |ctx| {
        launcher_controls(ctx, size, state, logical_height, false)
    })
}

fn add_desktop(parent: &CALayer, size: CGSize) -> Result<()> {
    painted(parent, rect(0., 0., size.width, size.height), |ctx| {
        chrome::draw(ctx, size)
    })?;
    let (w, h) = (size.width - 258., size.height - 78.);
    let frame = rect(252., 44., w, h);
    let panel = corner_layer(13., BASE, 1., false);
    panel.setMasksToBounds(true);
    place(parent, &panel, frame);
    let (header, height) = header_height(h, 2.);
    add_launcher(&panel, CGSize::new(w, height), Control::Rest, header)?;
    painted(&panel, rect(0., height, w, h - height), |ctx| {
        tool_list(ctx, w, false)
    })?;
    place(parent, &corner_layer(13., 0x252c38, 1., true), frame);
    Ok(())
}

pub(crate) fn view(sample: Sample, app_signal: bool) -> Result<Retained<NSView>> {
    let mtm = MainThreadMarker::new().context("AppKit requires main thread")?;
    let size = CGSize::new(sample.width.into(), sample.height.into());
    let frame = rect(0., 0., size.width, size.height);
    let view = NSView::initWithFrame(NSView::alloc(mtm), frame);
    view.setWantsLayer(true);
    let root = view.layer().context("NSView has no backing layer")?;
    let canvas = CALayer::new();
    canvas.setGeometryFlipped(true);
    let [r, g, b, a] = color(BASE, 1.);
    let bg = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor();
    canvas.setBackgroundColor(Some(&bg));
    place(&root, &canvas, frame);
    match sample.scene {
        Scene::Base | Scene::Aurora => {}
        Scene::QuartzMark => mark(&canvas, frame),
        Scene::Launcher(state) => add_launcher(&canvas, size, state, size.height)?,
        Scene::Desktop | Scene::PlainDesktop => add_desktop(&canvas, size)?,
        Scene::QuartzIndex => {
            let font = NSFont::systemFontOfSize_weight(13., unsafe { NSFontWeightSemibold });
            let bounds = rect(14., 4., 52., 16.);
            let glyphs = glyph_image("项目索引", &font, TEXT, bounds, 0., 1.);
            stencil(&canvas, glyphs, bounds, TEXT);
        }
        Scene::QuartzKeycap => {
            let font =
                NSFont::monospacedSystemFontOfSize_weight(10., unsafe { NSFontWeightSemibold });
            let bounds = rect(10., 4., 20.5, 17.);
            place(&canvas, &corner_layer(5., TEXT, 0.035, false), bounds);
            let text = rect(14., 6., 12.5, 13.);
            stencil(
                &canvas,
                glyph_image("⌘K", &font, MUTED, text, 0., 1.),
                text,
                MUTED,
            );
            place(&canvas, &corner_layer(5., MUTED, 0.28, true), bounds);
        }
        Scene::Tick(_) | Scene::Signal { .. } if app_signal => {
            let layer = CALayer::new();
            place(&canvas, &layer, frame);
            let viewport = trace::Viewport::new(size.width, size.height, 2.)
                .context("invalid trace dimensions")?;
            let pixels = trace::Raster::new(viewport)
                .render(sample.scene.signal_input().unwrap(), || false)
                .context("trace cancelled")?;
            window::install_trace(&layer, viewport, pixels);
        }
        Scene::Tick(_) | Scene::Signal { .. } => {
            let paint = surface(sample, 2, false);
            image_layer(
                &canvas,
                paint.create_image().context("missing bitmap")?,
                frame,
            );
        }
        _ => anyhow::bail!("unexpected sample for the native layer test"),
    }
    if matches!(sample.scene, Scene::Aurora | Scene::Desktop) {
        super::window::add_aurora(&canvas, size, frame, 2.);
    }
    Ok(view)
}
