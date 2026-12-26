//! Keep the AppKit tracking loop outside GPUI's borrowed application context.
use super::{NullwaveApp, store};
use gpui::{Context, Window};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem, NSView};
use objc2_foundation::{NSObject, NSPoint, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;

pub(super) const LEVELS: [u16; 4] = [85, 100, 115, 130];

define_class!(
    // SAFETY: NSObject has no subclass invariants. AppKit invokes the target
    // on the main thread, and the tracking call owns it until dismissal.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Option<usize>>]
    struct IndexZoomTarget;
    impl IndexZoomTarget {
        #[unsafe(method(chooseIndexZoom:))]
        fn choose(&self, item: &NSMenuItem) {
            self.ivars().set(usize::try_from(item.tag()).ok());
        }
    }
);

fn track(number: isize, location: NSPoint, current: usize, labels: &[String]) -> Option<usize> {
    let mtm = MainThreadMarker::new()?;
    let owner = NSApplication::sharedApplication(mtm).windowWithWindowNumber(number)?;
    if !owner.isVisible() {
        return None;
    }
    let allocated = IndexZoomTarget::alloc(mtm).set_ivars(Cell::new(None));
    // SAFETY: NSObject's designated initializer returns the initialized target.
    let target: Retained<IndexZoomTarget> = unsafe { msg_send![super(allocated), init] };
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
    let mut selected = None;
    for (index, label) in labels.iter().enumerate() {
        // SAFETY: chooseIndexZoom: accepts the sending NSMenuItem. The menu
        // and its weak target are local to this synchronous tracking loop.
        let item = unsafe {
            let item = menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(label),
                Some(sel!(chooseIndexZoom:)),
                &NSString::from_str(""),
            );
            item.setTarget(Some(&target));
            item
        };
        item.setTag(index as isize);
        if index == current {
            item.setState(1);
            selected = Some(item);
        }
    }
    menu.popUpMenuPositioningItem_atLocation_inView(selected.as_deref(), location, None);
    target.ivars().get()
}

impl NullwaveApp {
    pub(super) fn index_zoom(&mut self, window: &Window, cx: &mut Context<Self>) {
        let current = LEVELS.iter().position(|v| *v == self.scale).unwrap_or(1);
        self.popup_options(
            window,
            cx,
            current,
            LEVELS.iter().map(|v| format!("{v}%")).collect(),
            |app, index, _| {
                app.scale = LEVELS[index];
                if app.data.is_some() {
                    store::set_index_zoom(app.scale);
                }
            },
        );
    }
    pub(super) fn popup_options(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        current: usize,
        labels: Vec<String>,
        choose: impl FnOnce(&mut Self, usize, &mut Context<Self>) + 'static,
    ) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // SAFETY: the GPUI view is borrowed for this event only. The deferred
        // callback resolves the window by number instead of keeping its pointer.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(owner) = view.window() else { return };
        let number = owner.windowNumber();
        let mouse = window.mouse_position();
        let y = f64::from(f32::from(mouse.y));
        let point = NSPoint::new(
            f64::from(f32::from(mouse.x)),
            if view.isFlipped() {
                y
            } else {
                view.bounds().size.height - y
            },
        );
        let screen = owner.convertPointToScreen(view.convertPoint_toView(point, None));
        let (tx, rx) = async_channel::bounded(1);
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(value) =
                track(number, screen, current, &labels).filter(|i| *i < labels.len())
            {
                let _ = tx.try_send(value);
            }
        });
        cx.spawn(async move |app, cx| {
            if let Ok(value) = rx.recv().await {
                let _ = app.update(cx, |app, cx| {
                    choose(app, value, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub(super) fn finish_drag(&mut self) {
        self.end_composer_drag();
        match self.drag.take() {
            Some(super::Drag::Sidebar) if self.data.is_some() => {
                store::set_index_width(self.side_width)
            }
            Some(super::Drag::Inspector) if !self.isolated => {
                if self.inspector_stacked {
                    store::set_number("nullwave.conversationTopFraction", self.inspector_top);
                } else {
                    store::set_number(
                        "nullwave.conversationLeadingFraction",
                        self.inspector_fraction,
                    );
                }
            }
            Some(super::Drag::Tree) if !self.isolated => {
                store::set_number("nullwave.fileTreeWidth", self.tree_width)
            }
            _ => {}
        }
    }
}
