//! Passive compositor layers for the running mark in SessionStatusMark.swift.
//! GPUI owns hit testing, clipping and the lifetime of each visible mark.
use super::*;
use gpui::{Bounds, Pixels, Styled, Window};
use objc2_app_kit::NSView;
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::ns_string;
use objc2_quartz_core::{
    CABasicAnimation, CAMediaTiming, CAMediaTimingFunction, CAShapeLayer, CATransaction,
    kCALineCapRound, kCAMediaTimingFunctionLinear,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

struct Mark {
    clip: Retained<CALayer>,
    ring: Retained<CALayer>,
    geometry: (f64, f32, u32),
}

impl Drop for Mark {
    fn drop(&mut self) {
        self.clip.removeFromSuperlayer();
    }
}

fn ring(side: f64, density: f32, tint: u32) -> Retained<CALayer> {
    let layer = CALayer::new();
    layer.setBounds(rect(0., 0., side, side));
    let path = CGMutablePath::new();
    let scale = side / 12.;
    // SAFETY: the path is unshared and a null matrix means the identity.
    unsafe {
        CGMutablePath::add_ellipse_in_rect(
            Some(&path),
            std::ptr::null(),
            rect(1.5 * scale, 1.5 * scale, 9. * scale, 9. * scale),
        );
    }
    for (width, end, alpha, period) in [
        (0.85, 1., 0.22, 0.0_f64),
        (2., 0.58, 1., 0.9),
        (1.5, 0.25, 0.64, -1.35),
    ] {
        let arc = CAShapeLayer::new();
        arc.setFrame(layer.bounds());
        arc.setContentsScale(density.into());
        arc.setPath(Some(&path));
        arc.setFillColor(None);
        let [r, g, b, a] = color(tint, alpha);
        arc.setStrokeColor(Some(
            &NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a).CGColor(),
        ));
        arc.setLineWidth(width * scale);
        arc.setStrokeEnd(end);
        // SAFETY: QuartzCore exports this constant on all supported systems.
        arc.setLineCap(unsafe { kCALineCapRound });
        layer.addSublayer(&arc);
        if period != 0. {
            let spin =
                CABasicAnimation::animationWithKeyPath(Some(ns_string!("transform.rotation.z")));
            // SAFETY: Core Animation retains the numeric endpoints of this scalar property.
            unsafe {
                spin.setFromValue(Some(&NSNumber::new_f64(0.)));
                spin.setToValue(Some(&NSNumber::new_f64(
                    period.signum() * std::f64::consts::TAU,
                )));
                spin.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
                    kCAMediaTimingFunctionLinear,
                )));
            }
            spin.setDuration(period.abs());
            spin.setRepeatCount(f32::INFINITY);
            arc.addAnimation_forKey(&spin, Some(ns_string!("session-rotation")));
        }
    }
    layer
}

fn mount(old: Option<Mark>, bounds: Bounds<Pixels>, w: &Window, tint: u32) -> Option<Mark> {
    let visible = bounds.intersect(&w.content_mask().bounds);
    if visible.is_empty() {
        return None;
    }
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    // SAFETY: the window owns this main-thread NSView throughout paint.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let parent = view.layer()?;
    let pt = |v: Pixels| f64::from(f32::from(v));
    let side = pt(bounds.size.width);
    let geometry = (side, w.scale_factor(), tint);
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    let mark = old.filter(|s| s.geometry == geometry).unwrap_or_else(|| {
        let clip = CALayer::new();
        clip.setGeometryFlipped(!view.isFlipped());
        clip.setMasksToBounds(true);
        clip.setZPosition(1.);
        let ring = ring(side, w.scale_factor(), tint);
        clip.addSublayer(&ring);
        parent.addSublayer(&clip);
        Mark {
            clip,
            ring,
            geometry,
        }
    });
    let y = if view.isFlipped() {
        visible.top()
    } else {
        w.viewport_size().height - visible.bottom()
    };
    mark.clip.setFrame(rect(
        pt(visible.left()),
        pt(y),
        pt(visible.size.width),
        pt(visible.size.height),
    ));
    mark.ring.setFrame(rect(
        pt(bounds.left() - visible.left()),
        pt(bounds.top() - visible.top()),
        side,
        side,
    ));
    CATransaction::commit();
    Some(mark)
}

pub(super) fn element(side: f32, tint: u32) -> impl gpui::IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            w.with_global_id("session-spinner".into(), |id, w| {
                w.with_element_state(id, |old: Option<Option<Mark>>, w| {
                    ((), mount(old.flatten(), bounds, w, tint))
                })
            });
        },
    )
    .size(gpui::px(side))
    .flex_none()
}
