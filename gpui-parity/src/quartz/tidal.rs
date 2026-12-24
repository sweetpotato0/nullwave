//! Core Animation counterpart of mac/TidalWaveBackdrop.swift. Only geometry
//! or motion changes rebuild paths. The compositor advances the five lights.
use super::*;
use gpui::{Bounds, Pixels, Styled, Window};
use objc2_app_kit::NSView;
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::ns_string;
use objc2_quartz_core::{
    CAKeyframeAnimation, CAMediaTiming, CAShapeLayer, CATransaction, kCAAnimationPaced,
    kCAAnimationRotateAuto, kCALineCapRound,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

const COLORS: [[f64; 3]; 3] = [[0.25, 0.86, 0.84], [0.33, 0.56, 0.98], [0.63, 0.42, 0.92]];
const WAVES: usize = 5;
const STEPS: usize = 160;

fn wave(i: usize, t: f64) -> f64 {
    let index = i as f64;
    let phase = t * (index + 2.) * std::f64::consts::TAU + index * 1.47;
    0.28 + index * 0.13 + (0.018 + index * 0.004) * phase.sin()
}

fn duration(i: usize) -> f64 {
    4.8 + i as f64 * 0.62
}

pub(super) fn install(parent: &CALayer, moving: bool) {
    let frame = parent.bounds();
    let (width, height) = (frame.size.width, frame.size.height);
    parent.setMasksToBounds(true);
    for i in 0..WAVES {
        let [r, g, b] = COLORS[i % COLORS.len()];
        let path = CGMutablePath::new();
        for step in 0..=STEPS {
            let progress = step as f64 / STEPS as f64;
            // GPUI's parent is flipped. The original NSView measures from the bottom.
            let x = progress * width;
            let y = (1. - wave(i, progress)) * height;
            // SAFETY: identity transform and an unshared mutable path.
            unsafe {
                if step == 0 {
                    CGMutablePath::move_to_point(Some(&path), std::ptr::null(), x, y);
                } else {
                    CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), x, y);
                }
            }
        }
        let curve = CAShapeLayer::new();
        curve.setFrame(frame);
        curve.setContentsScale(parent.contentsScale());
        curve.setPath(Some(&path));
        curve.setFillColor(None);
        curve.setStrokeColor(Some(
            &NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 0.22).CGColor(),
        ));
        curve.setLineWidth(if i % 2 == 0 { 1. } else { 0.75 });
        // SAFETY: immutable constants provided by QuartzCore.
        curve.setLineCap(unsafe { kCALineCapRound });
        parent.addSublayer(&curve);
        if !moving {
            continue;
        }
        let length = (width * 0.16).clamp(54., 108.);
        let beam = gradient_layer(
            CGSize::new(length, 4.),
            [[0.; 4], [r, g, b, 0.04], [r, g, b, 0.9], [1., 1., 1., 0.96]],
            [0., 0.38, 0.88, 1.],
            None,
        );
        beam.setBounds(rect(0., 0., length, 4.));
        beam.setCornerRadius(2.);
        beam.setMasksToBounds(true);
        let flow = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("position")));
        flow.setPath(Some(&path));
        // SAFETY: immutable constants provided by QuartzCore.
        unsafe {
            flow.setCalculationMode(kCAAnimationPaced);
            flow.setRotationMode(Some(kCAAnimationRotateAuto));
        }
        flow.setDuration(duration(i));
        flow.setRepeatCount(f32::INFINITY);
        flow.setTimeOffset(duration(i) * i as f64 / WAVES as f64);
        beam.addAnimation_forKey(&flow, Some(ns_string!("tidal-flow")));
        parent.addSublayer(&beam);
    }
}

// The settings preview is in a scrollable GPUI view. Keep its native layers
// attached only while the element is painted and clip to the scroll viewport.
struct Preview {
    clip: Retained<CALayer>,
    content: Retained<CALayer>,
    geometry: (f64, f64, f32, bool),
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.clip.removeFromSuperlayer();
    }
}

fn mount(
    old: Option<Preview>,
    bounds: Bounds<Pixels>,
    w: &Window,
    moving: bool,
) -> Option<Preview> {
    let visible = bounds.intersect(&w.content_mask().bounds);
    if visible.size.width <= gpui::px(0.) || visible.size.height <= gpui::px(0.) {
        return None;
    }
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    // SAFETY: window owns this view throughout paint on the main thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let parent = view.layer()?;
    let pt = |v: Pixels| f64::from(f32::from(v));
    let (width, height) = (pt(bounds.size.width), pt(bounds.size.height));
    let key = (width, height, w.scale_factor(), moving);
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    let state = old.filter(|s| s.geometry == key).unwrap_or_else(|| {
        let clip = CALayer::new();
        clip.setGeometryFlipped(!view.isFlipped());
        clip.setMasksToBounds(true);
        let content = CALayer::new();
        content.setContentsScale(w.scale_factor().into());
        content.setBounds(rect(0., 0., width, height));
        content.setCornerRadius(16.);
        install(&content, moving);
        clip.addSublayer(&content);
        parent.addSublayer(&clip);
        Preview {
            clip,
            content,
            geometry: key,
        }
    });
    let y = if view.isFlipped() {
        pt(visible.top())
    } else {
        pt(w.viewport_size().height - visible.bottom())
    };
    state.clip.setFrame(rect(
        pt(visible.left()),
        y,
        pt(visible.size.width),
        pt(visible.size.height),
    ));
    state.content.setFrame(rect(
        pt(bounds.left() - visible.left()),
        pt(bounds.top() - visible.top()),
        width,
        height,
    ));
    CATransaction::commit();
    Some(state)
}

pub(crate) fn preview(moving: bool) -> gpui::Div {
    use gpui::ParentElement;
    gpui::div().absolute().inset_0().child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                w.with_global_id("tidal-preview".into(), |id, w| {
                    w.with_element_state(id, |old: Option<Option<Preview>>, w| {
                        ((), mount(old.flatten(), bounds, w, moving))
                    })
                });
            },
        )
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn static_has_only_curves_and_moving_adds_five_animated_beams() {
        objc2::rc::autoreleasepool(|_| {
            for moving in [false, true] {
                let layer = CALayer::new();
                layer.setBounds(rect(0., 0., 500., 104.));
                install(&layer, moving);
                // SAFETY: install only adds CAShapeLayer and CAGradientLayer instances.
                let children = unsafe { layer.sublayers() }.unwrap();
                assert_eq!(children.count(), if moving { 10 } else { 5 });
                let mut animations = 0;
                for i in 0..children.count() {
                    let child = children.objectAtIndex(i);
                    if child.animationKeys().is_some_and(|keys| keys.count() > 0) {
                        animations += 1;
                        assert_eq!(child.bounds().size, NSSize::new(80., 4.));
                    }
                }
                assert_eq!(animations, if moving { 5 } else { 0 });
            }
        });
    }

    #[test]
    fn wave_paths_match_native_cycles_and_timing() {
        for i in 0..WAVES {
            let baseline = 0.28 + i as f64 * 0.13;
            let amplitude = 0.018 + i as f64 * 0.004;
            assert!((wave(i, 0.) - wave(i, 1.)).abs() < 1e-10);
            for step in 0..=STEPS {
                assert!(
                    (wave(i, step as f64 / STEPS as f64) - baseline).abs() <= amplitude + 1e-10
                );
            }
        }
        assert!((duration(4) - 7.28).abs() < 1e-10);
    }
}
