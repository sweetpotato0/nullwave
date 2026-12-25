use super::*;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSFontAttributeName, NSRectFill, NSRulerOrientation, NSRulerView, NSStringDrawing,
};
use objc2_foundation::NSDictionary;
use std::cell::{Cell, RefCell};

pub(super) struct RulerState {
    starts: RefCell<Vec<usize>>,
    size: Cell<f32>,
}

define_class!(
    // SAFETY: Only AppKit on the main thread accesses the line index.
    #[unsafe(super(NSRulerView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RulerState]
    pub(super) struct LineRuler;

    impl LineRuler {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            self.draw_lines(dirty);
        }
    }
);

impl LineRuler {
    pub(super) fn attach(
        scroll: &NSScrollView,
        text: &NSTextView,
        original: &str,
        size: f32,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let allocated = Self::alloc(mtm).set_ivars(RulerState {
            starts: RefCell::new(line_starts(original)),
            size: Cell::new(size),
        });
        // SAFETY: Designated NSRulerView initializer, with the enclosing scroll view.
        let ruler: Retained<Self> = unsafe {
            msg_send![super(allocated), initWithScrollView: scroll, orientation: NSRulerOrientation::VerticalRuler]
        };
        // AppKit can pass the entire scroll view as the dirty rect. Keep the
        // ruler's background and labels from painting over the document.
        ruler.setClipsToBounds(true);
        scroll.setHasHorizontalRuler(false);
        scroll.setHasVerticalRuler(true);
        scroll.setVerticalRulerView(Some(&ruler));
        ruler.setClientView(Some(text));
        ruler.resize(size);
        scroll.setRulersVisible(true);
        ruler
    }

    pub(super) fn update_lines(&self, starts: Vec<usize>) {
        self.ivars().starts.replace(starts);
        self.resize(self.ivars().size.get());
    }

    pub(super) fn position(&self, offset: usize) -> (usize, usize) {
        let starts = self.ivars().starts.borrow();
        let row = starts.partition_point(|&start| start <= offset) - 1;
        (row + 1, offset - starts[row] + 1)
    }

    pub(super) fn resize(&self, size: f32) {
        self.ivars().size.set(size);
        let digits = self.ivars().starts.borrow().len().to_string().len();
        let width = ((digits + 2) as f32 * size * 0.62).max(36.).ceil() as f64 + 4.;
        if self.ruleThickness() != width {
            self.setRuleThickness(width);
        }
        self.setNeedsDisplay(true);
    }

    fn draw_lines(&self, dirty: NSRect) {
        color(theme_base()).setFill();
        NSRectFill(dirty);
        let width = self.bounds().size.width;
        color(theme_edge()).setFill();
        NSRectFill(NSRect::new(
            NSPoint::new(width - 1., dirty.origin.y),
            NSSize::new(1., dirty.size.height),
        ));
        let Some(client) = self.clientView() else {
            return;
        };
        let Some(text) = client.downcast_ref::<NSTextView>() else {
            return;
        };
        // SAFETY: The retained client owns the layout manager and container.
        let (Some(layout), Some(container)) = (unsafe { text.layoutManager() }, unsafe {
            text.textContainer()
        }) else {
            return;
        };
        let origin = text.textContainerOrigin();
        let mut visible = text.visibleRect();
        visible.origin.x -= origin.x;
        visible.origin.y -= origin.y;
        let glyphs = layout.glyphRangeForBoundingRect_inTextContainer(visible, &container);
        let starts = self.ivars().starts.borrow();
        let font = NSFont::monospacedSystemFontOfSize_weight(
            f64::from(self.ivars().size.get() * 0.79),
            0.,
        );
        let ink = color(theme_muted());
        // SAFETY: The keys have their AppKit-defined NSFont and NSColor value types.
        let attrs: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
            NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[&*font, &*ink],
            )
        };
        let draw = |index: usize, mut used: NSRect| {
            used.origin.y += origin.y;
            let local = self.convertRect_fromView(used, Some(text));
            let label = NSString::from_str(&(index + 1).to_string());
            // SAFETY: See the typed attributes above. AppKit provides the draw context.
            unsafe {
                let size = label.sizeWithAttributes(Some(&attrs));
                label.drawAtPoint_withAttributes(
                    NSPoint::new(
                        width - 6. - size.width,
                        local.origin.y + (local.size.height - size.height) * 0.5,
                    ),
                    Some(&attrs),
                );
            }
        };
        let mut glyph = glyphs.location;
        while glyph < glyphs.location.saturating_add(glyphs.length) {
            let mut range = NSRange::new(0, 0);
            // SAFETY: glyph is within the visible range, and range is an out parameter.
            let used = unsafe {
                layout.lineFragmentUsedRectForGlyphAtIndex_effectiveRange(glyph, &mut range)
            };
            if range.length == 0 || range.location.saturating_add(range.length) <= glyph {
                break;
            }
            // Wrapped continuations have no entry in the logical line index.
            if let Ok(index) =
                starts.binary_search(&layout.characterIndexForGlyphAtIndex(range.location))
            {
                draw(index, used);
            }
            glyph = range.location + range.length;
        }
        if layout.extraLineFragmentTextContainer().is_some()
            && starts.last() == Some(&text.string().length())
        {
            draw(starts.len() - 1, layout.extraLineFragmentRect());
        }
    }
}
