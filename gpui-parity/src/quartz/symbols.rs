//! Paint single-path SF Symbols into the destination CGContext. A local alpha
//! bitmap changes antialiasing when the symbol is far from the device origin.
use super::*;
use objc2::{
    MainThreadMarker, MainThreadOnly, msg_send,
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSBackingStoreType,
    NSColorSpace, NSImageScaling, NSImageView, NSWindow, NSWindowStyleMask,
};
use std::cell::RefCell;

#[derive(PartialEq)]
struct Key {
    name: String,
    points: f64,
    weight: f64,
    ink: u32,
}
struct Icon {
    key: Key,
    view: Retained<NSImageView>,
    _window: Retained<NSWindow>,
}

thread_local! {
    static ICONS: RefCell<Vec<Icon>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn origin(name: &str, points: f64, bounds: NSRect) -> Option<(f64, f64)> {
    // Optical insets of each symbol inside a 32 pt NSImageView at 2×.
    let (left, bottom) = match (name, points) {
        ("command", 12.) => (10.5, 22.),
        ("arrow.down", 9.) => (12., 21.),
        ("arrow.up", 14.) => (10.5, 23.),
        ("chevron.down", 9.) => (12., 19.),
        _ => return None,
    };
    Some((bounds.origin.x - left, bounds.origin.y + bottom))
}

impl Icon {
    fn new(key: Key, image: &NSImage, ink: &NSColor) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        // The Symbols framework is available from macOS 14. Older systems
        // use the normal NSImage path and need no link-time dependency.
        let appear = AnyClass::get(c"NSSymbolAppearEffect")?;
        let options = AnyClass::get(c"NSSymbolEffectOptions")?;
        let frame = rect(0., 0., 32., 32.);
        // SAFETY: The buffered offscreen window stays on this thread. It is
        // never shown, and the cache owns its lifetime.
        let window = unsafe {
            let w = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            );
            w.setReleasedWhenClosed(false);
            w
        };
        window.setAppearance(
            NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
        );
        window.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        let view = NSImageView::initWithFrame(NSImageView::alloc(mtm), frame);
        view.setWantsLayer(true);
        view.setImageScaling(NSImageScaling::ScaleNone);
        view.setContentTintColor(Some(ink));
        let config =
            NSImageSymbolConfiguration::configurationWithPointSize_weight(key.points, key.weight);
        view.setImage(Some(&*image.imageWithSymbolConfiguration(&config)?));
        // SAFETY: Public macOS 14 selectors, guarded by availability above.
        // A nonanimated appearance keeps the system symbol as native vectors.
        unsafe {
            let effect: Retained<AnyObject> = msg_send![appear, effect];
            let options: Retained<AnyObject> = msg_send![options, options];
            let _: () =
                msg_send![&view, addSymbolEffect: &*effect, options: &*options, animated: false];
        }
        window.setContentView(Some(&view));
        view.layoutSubtreeIfNeeded();
        view.displayIfNeeded();
        let rep = view.bitmapImageRepForCachingDisplayInRect(frame)?;
        view.cacheDisplayInRect_toBitmapImageRep(frame, &rep);
        Some(Self {
            key,
            view,
            _window: window,
        })
    }
}

pub(super) fn paint(
    ctx: &CGContext,
    image: &NSImage,
    ink: &NSColor,
    origin: (f64, f64),
    name: &str,
    points: f64,
    weight: f64,
    color: u32,
    opacity: f32,
) -> bool {
    let key = Key {
        name: name.to_owned(),
        points,
        weight,
        ink: color,
    };
    ICONS.with_borrow_mut(|icons| {
        let index = match icons.iter().position(|icon| icon.key == key) {
            Some(i) => i,
            None => {
                let Some(icon) = Icon::new(key, image, ink) else {
                    return false;
                };
                if icons.len() >= 24 {
                    icons.remove(0);
                }
                icons.push(icon);
                icons.len() - 1
            }
        };
        let Some(layer) = icons[index].view.layer() else {
            return false;
        };
        layer.setOpacity(opacity);
        ctx.save();
        ctx.translate(origin.0, origin.1);
        ctx.scale(1., -1.);
        // SAFETY: The two wrappers refer to the same borrowed CGContext.
        layer.renderInContext(unsafe { &*ctx.as_ptr().cast() });
        ctx.restore();
        true
    })
}
