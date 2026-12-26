//! The macOS compositor blends gradients at display precision. Attach only
//! passive layers to the view owned by GPUI so events still reach its controls.
use super::*;
use gpui::{App, AppContext, Window};
use objc2_app_kit::NSView;
use objc2_quartz_core::CATransaction;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::Arc;
use trace::{Raster, Viewport};

#[derive(Default)]
pub(super) struct Backdrop {
    layer: Option<Retained<CALayer>>,
    geometry: Option<(f32, f32, f32, Option<bool>)>,
    mask: OverlayMask,
}
impl Backdrop {
    pub fn update(&mut self, window: &Window, enabled: bool, tidal: Option<bool>) -> bool {
        let viewport = window.viewport_size();
        let metrics = (
            f32::from(viewport.width),
            f32::from(viewport.height),
            window.scale_factor(),
            tidal,
        );
        if enabled && self.geometry == Some(metrics) {
            return true;
        }
        self.clear();
        if !enabled || metrics.0 <= 0. || metrics.1 <= 0. {
            return false;
        }
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return false;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return false;
        };
        // SAFETY: GPUI borrows its live NSView for the lifetime of the handle.
        // This method runs on the main thread and does not retain the view.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(parent) = view.layer() else {
            return false;
        };
        let frame = rect(0., 0., metrics.0.into(), metrics.1.into());
        let layer = CALayer::new();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        layer.setFrame(frame);
        layer.setGeometryFlipped(!view.isFlipped());
        layer.setContentsScale(metrics.2.into());
        // The sidebar can insert text fields after this layer is mounted.
        layer.setZPosition(1.);
        if let Some(moving) = tidal {
            tidal::install(&layer, moving);
        } else {
            add_aurora(
                &layer,
                CGSize::new(metrics.0.into(), metrics.1.into()),
                frame,
                metrics.2.into(),
            );
        }
        parent.addSublayer(&layer);
        CATransaction::commit();
        self.layer = Some(layer);
        self.geometry = Some(metrics);
        true
    }
    pub fn exclude(&mut self, bounds: &[NSRect]) {
        if let Some(layer) = &self.layer {
            self.mask.update(layer, bounds, (0., 0.));
        }
    }
    fn clear(&mut self) {
        self.geometry = None;
        self.mask = OverlayMask::default();
        if let Some(layer) = self.layer.take() {
            layer.removeFromSuperlayer();
        }
    }
}
// Keep native artwork mounted across GPUI popovers. Geometry is in points,
// measured after layout, so resizing or adding rows never exposes a stale mask.
#[derive(Default)]
struct OverlayMask(Vec<NSRect>);
impl OverlayMask {
    fn update(&mut self, layer: &CALayer, bounds: &[NSRect], origin: (f64, f64)) {
        use objc2_core_graphics::CGMutablePath;
        use objc2_quartz_core::{CAShapeLayer, kCAFillRuleEvenOdd};
        if self.0 == bounds {
            return;
        }
        self.0.clear();
        self.0.extend_from_slice(bounds);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let mask = (!bounds.is_empty()).then(|| {
            let shape = CAShapeLayer::new();
            shape.setFrame(layer.bounds());
            shape.setContentsScale(layer.contentsScale());
            let path = CGMutablePath::new();
            // SAFETY: identity transforms and a new, unshared path.
            unsafe {
                CGMutablePath::add_rect(Some(&path), std::ptr::null(), layer.bounds());
                for mut area in bounds.iter().copied() {
                    area.origin.x -= origin.0;
                    area.origin.y -= origin.1;
                    let radius = 13f64.min(area.size.width / 2.).min(area.size.height / 2.);
                    CGMutablePath::add_rounded_rect(
                        Some(&path),
                        std::ptr::null(),
                        area,
                        radius,
                        radius,
                    );
                }
                shape.setFillRule(kCAFillRuleEvenOdd);
            }
            shape.setPath(Some(&path));
            shape
        });
        // SAFETY: the detached shape belongs only to this layer.
        unsafe {
            layer.setMask(mask.as_ref().map(|s| &***s));
        }
        CATransaction::commit();
    }
}
impl Drop for Backdrop {
    fn drop(&mut self) {
        self.clear();
    }
}

pub(super) fn add_aurora(parent: &CALayer, size: CGSize, frame: NSRect, scale: f64) {
    // Keep the hue when fading to zero opacity.
    let radius = size.width.max(size.height);
    let cyan = [
        0.36078429222106934,
        0.8823529481887817,
        0.9019607901573181,
        0.085,
    ];
    let sky = gradient_layer(
        size,
        [
            cyan,
            [0.3607849180698395, 0.882352888584137, cyan[2], 0.055],
            [cyan[0], cyan[1], cyan[2], 0.025],
            [0.36078453063964844, cyan[1], cyan[2], 0.0125],
            [0.36078453063964844, cyan[1], cyan[2], 0.],
        ],
        [0., 0.25, 0.5, 0.75, 1.],
        Some((0.58, -0.06, 12., radius * 0.58)),
    );
    let light = gradient_layer(
        size,
        [
            [
                0.9490196108818054,
                0.6627451181411743,
                0.3137255012989044,
                0.045,
            ],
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
    for layer in [sky, light] {
        layer.setFrame(frame);
        layer.setContentsScale(scale);
        parent.addSublayer(&layer);
    }
}

/// The gradient, signal and launcher controls are separate in the macOS
/// compositor. Only the moving trace needs a new backing store on each tick.
#[derive(Default)]
pub(super) struct Header {
    layers: Option<HeaderLayers>,
}
struct HeaderLayers {
    clip: Retained<CALayer>,
    mask: OverlayMask,
    group: Retained<CALayer>,
    signal: Signal,
    controls: Retained<CALayer>,
    geometry: (f32, f32, f32, f32, f32),
    controls_key: Option<(Control, Option<(String, String)>, bool)>,
    trace: Option<(f64, f64, f64)>,
}
impl Drop for HeaderLayers {
    fn drop(&mut self) {
        self.clip.removeFromSuperlayer();
    }
}
pub(super) fn install_contents(
    layer: &CALayer,
    size: CGSize,
    scale: f64,
    draw: impl FnOnce(&CGContext),
) {
    let ctx = bitmap(size, scale);
    draw(&ctx);
    if let Some(image) = ctx.create_image() {
        // SAFETY: CALayer retains its CGImage until the next frame or removal.
        unsafe { layer.setContents(Some(&*image.as_ptr().cast())) };
    }
}
pub(super) fn install_trace(layer: &CALayer, viewport: Viewport, pixels: Vec<u8>) {
    use core_graphics::{data_provider::CGDataProvider, image::CGImage};
    let space = CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB }).unwrap();
    let provider = CGDataProvider::from_buffer(Arc::new(pixels));
    let image = CGImage::new(
        viewport.width,
        viewport.height,
        8,
        32,
        viewport.width * 4,
        &space,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,
        &provider,
        false,
        0,
    );
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    // SAFETY: Core Animation retains the image, which owns the pixel buffer.
    unsafe { layer.setContents(Some(&*image.as_ptr().cast())) };
    CATransaction::commit();
}

// A layer owns its worker. A new geometry drops both the worker and its receiver.
// Only plain pixel data goes off the main thread. Never build a queue of frames.
struct Signal {
    input: async_channel::Sender<(f64, f64, f64)>,
    _worker: gpui::Task<()>,
}
impl Signal {
    fn new(layer: Retained<CALayer>, viewport: Viewport, cx: &App) -> Self {
        let (input, pending) = async_channel::bounded(1);
        let worker = cx.spawn(async move |cx| {
            let mut cache = None;
            while let Ok(input) = pending.recv().await {
                let watch = pending.clone();
                let (raster, frame) = cx
                    .background_spawn(async move {
                        let mut raster = cache.unwrap_or_else(|| Raster::new(viewport));
                        let frame = raster.render(input, || watch.is_closed());
                        (raster, frame)
                    })
                    .await;
                cache = Some(raster);
                if pending.is_closed() {
                    break;
                }
                if let Some(pixels) = frame
                    && pending.is_empty()
                {
                    install_trace(&layer, viewport, pixels);
                }
            }
        });
        Self {
            input,
            _worker: worker,
        }
    }
}
impl Header {
    pub fn exclude(&mut self, bounds: &[NSRect]) {
        if let Some(l) = &mut self.layers {
            let dim = !bounds.is_empty() && l.controls_key.as_ref().is_some_and(|key| key.2);
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            l.clip.setOpacity(if dim { 0.45 } else { 1. });
            l.mask
                .update(&l.clip, bounds, (f64::from(l.geometry.0), 44.));
            CATransaction::commit();
        }
    }
    pub fn clear(&mut self) {
        self.layers = None;
    }
    pub fn update(
        &mut self,
        window: &Window,
        art: &artwork::Art,
        x: f32,
        w: f32,
        h: f32,
        scroll: f32,
        glow: &Backdrop,
        cx: &App,
        modal: bool,
    ) -> bool {
        let artwork::Art::Hero {
            panel_height,
            project,
            state,
            trace,
        } = art
        else {
            return false;
        };
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return false;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return false;
        };
        // SAFETY: borrowed from GPUI on the main thread for this frame only.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(parent) = view.layer() else {
            return false;
        };
        let scale = window.scale_factor();
        let geometry = (x, w, h, *panel_height, scale);
        let scale = f64::from(scale);
        let size = CGSize::new(f64::from(w), f64::from(h));
        let (w, h) = (size.width, size.height);
        let wave = (w * if w < 510. { 0.50 } else { 0.55 } * scale).round() / scale;
        let panel = f64::from(*panel_height);
        let Some(viewport) = Viewport::new(wave, h, scale).filter(|_| panel > 0.) else {
            self.clear();
            return false;
        };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if !self.layers.as_ref().is_some_and(|l| l.geometry == geometry) {
            self.clear();
            let clip = CALayer::new();
            clip.setGeometryFlipped(!view.isFlipped());
            clip.setFrame(rect(
                f64::from(x),
                if view.isFlipped() {
                    44.
                } else {
                    f64::from(f32::from(window.viewport_size().height)) - 44. - panel
                },
                w,
                panel,
            ));
            clip.setMasksToBounds(true);
            clip.setCornerRadius(13.);
            clip.setCornerCurve(unsafe { kCACornerCurveContinuous });
            clip.setContentsScale(scale);
            let group = CALayer::new();
            group.setFrame(rect(0., 0., w, h));
            group.setMasksToBounds(true);
            clip.addSublayer(&group);
            let gradient = launcher_background(size);
            gradient.setFrame(rect(0., 0., w, h));
            gradient.setContentsScale(scale);
            group.addSublayer(&gradient);
            let signal = CALayer::new();
            signal.setContentsScale(scale);
            signal.setFrame(rect(w - wave, 0., wave, h));
            group.addSublayer(&signal);
            let signal = Signal::new(signal, viewport, cx);
            let controls = CALayer::new();
            controls.setContentsScale(scale);
            controls.setFrame(rect(0., 0., w, h));
            group.addSublayer(&controls);
            let border = corner_layer(13., 0x252c38, 1., true);
            border.setFrame(rect(0., 0., w, panel));
            border.setContentsScale(scale);
            clip.addSublayer(&border);
            if let Some(overlay) = glow.layer.as_ref() {
                parent.insertSublayer_below(&clip, Some(overlay));
            } else {
                parent.addSublayer(&clip);
            }
            self.layers = Some(HeaderLayers {
                clip,
                mask: OverlayMask::default(),
                group,
                signal,
                controls,
                geometry,
                controls_key: None,
                trace: None,
            });
        }
        let layers = self.layers.as_mut().unwrap();
        layers
            .group
            .setFrame(rect(0., (f64::from(scroll) * scale).round() / scale, w, h));
        if layers.trace != Some(*trace) {
            let _ = layers.signal.input.force_send(*trace);
            layers.trace = Some(*trace);
        }
        let key = (*state, project.clone(), modal);
        if layers.controls_key.as_ref() != Some(&key) {
            install_contents(&layers.controls, size, scale, |ctx| {
                artwork::heading(ctx, size, project.as_ref(), *state, panel, modal)
            });
            layers.controls_key = Some(key);
        }
        CATransaction::commit();
        true
    }
}

// Native layers use points for the shadow radius and offset. In the flipped
// parent a positive y offset moves the shadow towards the bottom of the window.
pub(super) fn shadow(layer: &CALayer, ink: u32, alpha: f64, radius: f64, y: f64) {
    let [r, g, b, a] = color(ink, alpha);
    layer.setShadowColor(Some(
        &NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor(),
    ));
    layer.setShadowOpacity(1.);
    layer.setShadowRadius(radius);
    layer.setShadowOffset(NSSize::new(0., y));
}

/// Passive layers above GPUI and the launcher. GPUI owns the input handler,
/// command list scroll offset, accessibility tree, and all pointer hit tests.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PopupKind {
    Wheel,
    Commands,
}
#[derive(Default)]
pub(crate) struct Popup(Option<PopupLayers>);
struct PopupLayers {
    shade: Retained<CALayer>,
    surface: Retained<CALayer>,
    field: Retained<CALayer>,
    hint: Option<labels::CommandHint>,
    list: Option<palette::List>,
    geometry: (PopupKind, f32, f32, f32),
    art: Option<artwork::Art>,
    query: Option<(f32, String, std::ops::Range<usize>, String)>,
}
impl Drop for PopupLayers {
    fn drop(&mut self) {
        self.shade.removeFromSuperlayer();
    }
}
impl Popup {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    pub fn prepare(&mut self, window: &Window, kind: Option<PopupKind>) {
        let Some(kind) = kind else {
            self.0 = None;
            return;
        };
        let size = window.viewport_size();
        let w = f32::from(size.width);
        let h = f32::from(size.height);
        let scale = window.scale_factor();
        let geometry = (kind, w, h, scale);
        if self.0.as_ref().is_some_and(|l| l.geometry == geometry) {
            return;
        }
        self.0 = None;
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // SAFETY: the window and its AppKit view are borrowed on the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(parent) = view.layer() else { return };
        let shade = CALayer::new();
        let surface = CALayer::new();
        let field = CALayer::new();
        let [r, g, b, a] = match kind {
            PopupKind::Wheel => color(0, 0.41),
            PopupKind::Commands => color(BASE, 0.55),
        };
        shade.setBackgroundColor(Some(
            &NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor(),
        ));
        shade.setFrame(rect(0., 0., w.into(), h.into()));
        shade.setGeometryFlipped(!view.isFlipped());
        shade.setZPosition(2.);
        surface.setContentsScale(scale.into());
        field.setContentsScale(scale.into());
        let hint = if kind == PopupKind::Commands {
            let Some(hint) = labels::CommandHint::new(view) else {
                return;
            };
            Some(hint)
        } else {
            None
        };
        shade.addSublayer(&surface);
        if kind == PopupKind::Wheel {
            dial::mount_face(&surface, scale.into());
        }
        surface.addSublayer(&field);
        parent.addSublayer(&shade);
        self.0 = Some(PopupLayers {
            shade,
            surface,
            field,
            hint,
            list: None,
            geometry,
            art: None,
            query: None,
        });
    }
    pub fn paint(&mut self, art: artwork::Art, (x, y): (f32, f32), (w, h): (f32, f32)) {
        let Some(l) = &mut self.0 else { return };
        let scale = f64::from(l.geometry.3);
        let snap = |v: f32| (f64::from(v) * scale).round() / scale;
        let size = CGSize::new(snap(w), snap(h));
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        l.surface
            .setFrame(rect(snap(x), snap(y), size.width, size.height));
        if l.art.as_ref() != Some(&art) {
            if let artwork::Art::Palette(model) = &art {
                if l.art.is_none() {
                    let frame = rect(
                        snap(x) + 48.,
                        snap(y) + 48.,
                        size.width - 96.,
                        size.height - 96.,
                    );
                    for (ink, alpha, border) in [(0x101318, 1., false), (0xffffff, 0.12, true)] {
                        let layer = corner_layer(13., ink, alpha, border);
                        layer.setFrame(frame);
                        layer.setContentsScale(scale);
                        shadow(&layer, 0, 0.22 * alpha, 15., 6.);
                        if border {
                            l.shade.addSublayer(&layer)
                        } else {
                            l.shade.insertSublayer_below(&layer, Some(&l.surface))
                        }
                    }
                }
                let old = match &l.art {
                    Some(artwork::Art::Palette(previous)) => Some(previous),
                    _ => None,
                };
                if old.is_none_or(|p| p.choices.len() != model.choices.len()) {
                    install_contents(&l.surface, size, scale, |ctx| {
                        palette::paint_contents(ctx, size, model, true)
                    });
                }
                l.list
                    .get_or_insert_with(|| palette::List::mount(&l.surface, size, scale))
                    .update(model, old);
            } else if let artwork::Art::Dial(model) = &art {
                l.field.setFrame(rect(0., 0., size.width, size.height));
                install_contents(&l.field, size, scale, |ctx| dial::paint(ctx, model, true));
            }
            l.art = Some(art);
        }
        CATransaction::commit();
    }
    pub fn query(&mut self, width: f32, text: &str, range: std::ops::Range<usize>, marked: &str) {
        let Some(l) = &mut self.0 else { return };
        let key = (width, text.to_owned(), range.clone(), marked.to_owned());
        if l.query.as_ref() == Some(&key) {
            return;
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let empty = text.is_empty() && marked.is_empty();
        if let Some(hint) = &l.hint {
            let origin = l.surface.frame().origin;
            hint.update(
                rect(origin.x + 93., origin.y + 63., width.into(), 17.),
                l.geometry.2.into(),
                empty,
            );
        }
        l.field.setHidden(empty);
        if !empty {
            let width = f64::from(width);
            let scale = f64::from(l.geometry.3);
            l.field.setFrame(rect(48. + 45., 48. + 15., width, 17.));
            install_contents(&l.field, CGSize::new(width, 17.), scale, |ctx| {
                palette::query(ctx, width, text, range, marked);
            });
        }
        l.query = Some(key);
        CATransaction::commit();
    }
}

/// Compositor-only scan beam. The GPUI waveform stays cached while this moves.
#[derive(Default)]
pub(super) struct Beam {
    layer: Option<Retained<CALayer>>,
    geometry: Option<(f32, f32, f32, usize, usize)>,
}
impl Drop for Beam {
    fn drop(&mut self) {
        self.clear();
    }
}
impl Beam {
    fn clear(&mut self) {
        if let Some(layer) = self.layer.take() {
            layer.removeFromSuperlayer();
        }
        self.geometry = None;
    }
    pub fn update(&mut self, window: &Window, sidebar: f32, animate: bool) {
        use objc2_core_graphics::CGMutablePath;
        use objc2_foundation::ns_string;
        use objc2_quartz_core::{
            CABasicAnimation, CAMediaTiming, CAMediaTimingFunction, CAShapeLayer,
            kCAMediaTimingFunctionLinear,
        };
        if !animate || sidebar < 114. {
            self.clear();
            return;
        }
        let height = f32::from(window.viewport_size().height);
        let Ok(RawWindowHandle::AppKit(handle)) =
            HasWindowHandle::window_handle(window).map(|h| h.as_raw())
        else {
            return;
        };
        // SAFETY: the NSView is borrowed from GPUI on its UI thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(parent) = view.layer() else {
            return;
        };
        let key = (
            sidebar,
            height,
            window.scale_factor(),
            crate::app::theme_index(),
            view as *const NSView as usize,
        );
        if self.geometry == Some(key) {
            return;
        }
        self.clear();
        let signal = chrome::ExecutionSignal::new(sidebar.into(), height.into());
        let width = signal.wave.size.width;
        let y = signal.wave.origin.y;
        let w = signal.beam_width;
        let group = CALayer::new();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        group.setFrame(rect(
            signal.wave.origin.x,
            if view.isFlipped() {
                y
            } else {
                f64::from(height) - y - 34.
            },
            width,
            34.,
        ));
        group.setMasksToBounds(true);
        group.setCornerRadius(17.);
        group.setZPosition(1.);
        let beam = gradient_layer(
            CGSize::new(w, 34.),
            [
                color(0, 0.),
                color(ACCENT, 0.36),
                color(ACCENT, 0.82),
                color(0xffffff, 1.),
            ],
            [0., 0.22, 0.72, 1.],
            None,
        );
        beam.setBounds(rect(0., 0., w, 34.));
        beam.setPosition(NSPoint::new(-w * 0.5, 17.));
        chrome::layer_shadow(&beam, ACCENT, 0.82, 12., 0.);
        let path = CGMutablePath::new();
        // SAFETY: null matrices request the identity transform.
        unsafe {
            CGMutablePath::move_to_point(Some(&path), std::ptr::null(), 0., 34. * 0.32);
            CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), w, 17.);
            CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), 0., 34. * 0.68);
        }
        CGMutablePath::close_subpath(Some(&path));
        let mask = CAShapeLayer::new();
        mask.setFrame(beam.bounds());
        mask.setPath(Some(&path));
        // SAFETY: the mask is new and has no superlayer or other owner.
        unsafe {
            beam.setMask(Some(&mask));
        }
        group.addSublayer(&beam);
        parent.addSublayer(&group);
        let animation = CABasicAnimation::animationWithKeyPath(Some(ns_string!("position.x")));
        // SAFETY: position.x takes numeric endpoints, retained by Core Animation.
        unsafe {
            animation.setFromValue(Some(&NSNumber::new_f64(-w * 0.5)));
            animation.setToValue(Some(&NSNumber::new_f64(width + w * 0.5)));
            animation.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
                kCAMediaTimingFunctionLinear,
            )));
        }
        animation.setDuration(0.82);
        animation.setRepeatCount(f32::INFINITY);
        beam.addAnimation_forKey(&animation, Some(ns_string!("signal-beam")));
        CATransaction::commit();
        self.layer = Some(group);
        self.geometry = Some(key);
    }
}
