//! AppKit uses different text antialiasing for a window and a cached bitmap.
//! Use live, click-through fields while GPUI owns editing and accessibility.
use super::*;
use gpui::Window;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua,
    NSTextField, NSView,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

define_class!(
    // SAFETY: NSView is main-thread-only. No extra ivars or custom destruction.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct NullwaveLabelHost;
    impl NullwaveLabelHost {
        // SAFETY: hitTest: returns a nullable, borrowed NSView pointer.
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> *mut NSView { std::ptr::null_mut() }
    }
);

fn host(view: &NSView, mtm: MainThreadMarker) -> Retained<NullwaveLabelHost> {
    // SAFETY: NSView's designated initializer, with no additional ivars.
    let host: Retained<NullwaveLabelHost> =
        unsafe { msg_send![NullwaveLabelHost::alloc(mtm), initWithFrame: NSRect::default()] };
    host.setWantsLayer(true);
    host.setAppearance(
        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
    );
    view.addSubview(&host);
    host
}

fn field(host: &NSView, mtm: MainThreadMarker, hint: Option<(&str, f64)>) -> Retained<NSTextField> {
    let label = NSTextField::initWithFrame(NSTextField::alloc(mtm), NSRect::default());
    chrome::configure_field(&label, hint, false);
    label.setEditable(false);
    label.setSelectable(false);
    label.setAccessibilityElement(false);
    host.addSubview(&label);
    label
}

pub(super) struct CommandHint {
    host: Retained<NullwaveLabelHost>,
    label: Retained<NSTextField>,
    flipped: bool,
}
impl CommandHint {
    pub fn new(view: &NSView) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let host = host(view, mtm);
        let label = field(&host, mtm, Some((crate::app::palette::HINT, 14.)));
        if let Some(layer) = host.layer() {
            layer.setZPosition(3.);
            layer.setShadowOpacity(0.22);
            layer.setShadowRadius(15.);
            layer.setShadowOffset(NSSize::new(0., -6.));
        }
        Some(Self {
            host,
            label,
            flipped: view.isFlipped(),
        })
    }
    pub fn update(&self, frame: NSRect, height: f64, visible: bool) {
        let y = if self.flipped {
            frame.origin.y
        } else {
            height - frame.origin.y - frame.size.height
        };
        self.host.setHidden(!visible);
        self.host
            .setFrame(rect(frame.origin.x, y, frame.size.width, frame.size.height));
        self.label
            .setFrame(rect(0., 0., frame.size.width, frame.size.height));
    }
}
impl Drop for CommandHint {
    fn drop(&mut self) {
        self.host.removeFromSuperview();
    }
}

struct Fields {
    host: Retained<NullwaveLabelHost>,
    hint: Retained<NSTextField>,
    zoom: Retained<NSTextField>,
    geometry: Option<(f32, f32, bool, u16, bool)>,
}
impl Drop for Fields {
    fn drop(&mut self) {
        self.host.removeFromSuperview();
    }
}

#[derive(Default)]
pub(crate) struct Labels(Option<Fields>);
impl Labels {
    // A GPUI sheet may extend into the sidebar on narrow windows.
    pub fn exclude(&mut self, bounds: &[NSRect]) {
        let Some(fields) = &self.0 else { return };
        let Some((w, h, hint, _, _)) = fields.geometry else {
            return;
        };
        let overlaps = |x: f32, y: f32, width: f32| {
            bounds.iter().any(|r| {
                r.origin.x < (x + width) as f64
                    && r.origin.x + r.size.width > x as f64
                    && r.origin.y < (y + 13.) as f64
                    && r.origin.y + r.size.height > y as f64
            })
        };
        fields
            .hint
            .setHidden(!hint || overlaps(38., if h < 550. { 237.5 } else { 280.5 }, w - 55.));
        fields.zoom.setHidden(overlaps(w - 61., h - 26.5, 50.));
    }
    pub fn clear(&mut self) {
        self.0 = None;
    }
    pub fn update(
        &mut self,
        window: &Window,
        width: f32,
        height: f32,
        hint: bool,
        zoom: u16,
        disabled: bool,
    ) -> bool {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return false;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return false;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        // SAFETY: GPUI owns the attached view throughout this main-thread call.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let fields = self.0.get_or_insert_with(|| {
            let host = host(view, mtm);
            let hint = field(&host, mtm, Some(("筛选项目或会话", 11.5)));
            let zoom = field(&host, mtm, None);
            Fields {
                host,
                hint,
                zoom,
                geometry: None,
            }
        });
        let key = (width, height, hint, zoom, disabled);
        if fields.geometry == Some(key) {
            return true;
        }
        let (w, h) = (f64::from(width), f64::from(height));
        fields
            .host
            .setFrame(rect(0., if view.isFlipped() { 44. } else { 34. }, w, h));
        fields.hint.setHidden(!hint);
        fields.hint.setEnabled(!disabled);
        fields.zoom.setEnabled(!disabled);
        fields.zoom.setAlphaValue(if disabled { 0.5 } else { 1. });
        fields.hint.setFrame(rect(
            38.,
            h - if h < 550. { 206.5 } else { 249.5 },
            w - 55.,
            13.,
        ));
        fields.zoom.setFrame(rect(w - 61., 57.5, 50., 13.));
        fields
            .zoom
            .setStringValue(&NSString::from_str(&format!("Aa {zoom}%")));
        fields.geometry = Some(key);
        true
    }
}
