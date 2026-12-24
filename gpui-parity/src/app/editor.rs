use super::*;
mod gutter;

pub(super) fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(
            text.encode_utf16()
                .enumerate()
                .filter_map(|(i, c)| (c == 10).then_some(i + 1)),
        )
        .collect()
}

#[cfg(test)]
#[test]
fn line_numbers_use_utf16_and_include_the_empty_last_line() {
    assert_eq!(line_starts(""), [0]);
    assert_eq!(line_starts("你🙂\r\n\nend\n"), [0, 5, 6, 10]);
}
use gpui::Focusable;
use gpui::NativeView;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::NSForegroundColorAttributeName;
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSEvent, NSEventModifierFlags, NSFont, NSScrollView,
    NSTextView,
};
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString};

define_class!(
    // SAFETY: NSTextView is main-thread-only. The ivar is a thread-safe
    // channel sender and is only used to report character indices.
    #[unsafe(super(NSTextView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = (async_channel::Sender<usize>, async_channel::Sender<()>)]
    struct NavigationTextView;
    impl NavigationTextView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if event
                .modifierFlags()
                .contains(NSEventModifierFlags::Command)
            {
                let point = self.convertPoint_fromView(event.locationInWindow(), None);
                let index = self.characterIndexForInsertionAtPoint(point);
                if index < self.string().length() {
                    let _ = self.ivars().0.try_send(index);
                }
            }
            // SAFETY: preserve NSTextView's normal selection and editing behavior.
            unsafe { msg_send![super(self), mouseDown: event] }
        }

        #[unsafe(method(didChangeText))]
        fn did_change_text(&self) {
            // SAFETY: preserve NSTextView's normal text-change notifications.
            unsafe { msg_send![super(self), didChangeText] }
            let _ = self.ivars().1.try_send(());
        }
    }
);

pub struct Editor {
    pub view: NativeView,
    text: Retained<NavigationTextView>,
    scroll: Retained<NSScrollView>,
    gutter: Retained<gutter::LineRuler>,
    command_clicks: async_channel::Receiver<usize>,
    syntax_updates: async_channel::Receiver<()>,
}
impl Editor {
    pub fn new(
        original: &str,
        syntax: &[syntax::Span],
        size: f32,
        wrap: bool,
        tabs: usize,
        style: &typography::Typography,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self> {
        let mtm = MainThreadMarker::new().expect("AppKit main thread");
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(500., 350.));
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll.setHasVerticalScroller(true);
        scroll.setDrawsBackground(false);
        let (command_click_sender, command_clicks) = async_channel::bounded(1);
        let (syntax_update_sender, syntax_updates) = async_channel::bounded(1);
        let allocated =
            NavigationTextView::alloc(mtm).set_ivars((command_click_sender, syntax_update_sender));
        // SAFETY: NSTextView's designated initializer initializes our subclass
        // without adding any extra initialization requirements.
        let text: Retained<NavigationTextView> =
            unsafe { msg_send![super(allocated), initWithFrame: frame] };
        text.setRichText(false);
        text.setEditable(true);
        text.setAllowsUndo(true);
        text.setAutomaticDashSubstitutionEnabled(false);
        text.setAutomaticQuoteSubstitutionEnabled(false);
        text.setAutomaticTextReplacementEnabled(false);
        text.setAutomaticSpellingCorrectionEnabled(false);
        text.setMinSize(NSSize::new(0., 0.));
        text.setMaxSize(NSSize::new(1e7, 1e7));
        text.setVerticallyResizable(true);
        text.setTextContainerInset(NSSize::new(2., 3.));
        let color = |value: u32| {
            let [_, r, g, b] = value.to_be_bytes().map(|v| v as f64 / 255.);
            NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.)
        };
        text.setBackgroundColor(&color(theme_base()));
        text.setInsertionPointColor(Some(&color(theme_accent())));
        text.setTextColor(Some(&color(theme_text())));
        let custom = if style.family.is_empty() {
            None
        } else {
            objc2_app_kit::NSFontManager::sharedFontManager(mtm).fontWithFamily_traits_weight_size(
                &NSString::from_str(&style.family),
                objc2_app_kit::NSFontTraitMask::empty(),
                (style.weight * 10.).round() as isize,
                size.into(),
            )
        };
        let font = custom.unwrap_or_else(|| {
            NSFont::monospacedSystemFontOfSize_weight(
                size.into(),
                if style.weight < 0.34 {
                    -0.4
                } else if style.weight > 0.68 {
                    0.3
                } else {
                    0.
                },
            )
        });
        text.setFont(Some(&font));
        let paragraph = objc2_app_kit::NSMutableParagraphStyle::new();
        paragraph.setTabStops(Some(&objc2_foundation::NSArray::new()));
        paragraph.setDefaultTabInterval((size * tabs as f32 * 0.6).into());
        paragraph.setLineSpacing(f64::from(size * 1.2 * (style.height - 1.)));
        text.setDefaultParagraphStyle(Some(&paragraph));
        text.setString(&NSString::from_str(original));
        apply_syntax(&text, original, syntax);
        scroll.setDocumentView(Some(&text));
        let gutter = gutter::LineRuler::attach(&scroll, &text, original, size, mtm);
        // SAFETY: scroll has no parent and GPUI retains it until the last view handle is dropped.
        let view =
            unsafe { NativeView::new(std::ptr::NonNull::from(&*scroll).cast(), window, cx) }?;
        view.set_background(rgb(theme_base()), cx);
        view.reserve_action::<Save>();
        view.reserve_action::<FindInFile>();
        view.reserve_action::<FindNext>();
        view.reserve_action::<FindPrevious>();
        view.reserve_action::<ToggleFiles>();
        view.reserve_action::<CloseTab>();
        view.reserve_action::<OpenByName>();
        view.reserve_action::<SearchContent>();
        view.reserve_action::<GoToDefinition>();
        view.reserve_action::<FindReferences>();
        view.reserve_action::<Quit>();
        window.focus(&view.focus_handle(cx), cx);
        let editor = Self {
            view,
            text,
            scroll,
            gutter,
            command_clicks,
            syntax_updates,
        };
        editor.set_wrap(wrap);
        Ok(editor)
    }
    pub fn set_wrap(&self, wrap: bool) {
        self.gutter.setNeedsDisplay(true);
        self.scroll.setHasHorizontalScroller(!wrap);
        self.text.setHorizontallyResizable(!wrap);
        self.text.setAutoresizingMask(if wrap {
            NSAutoresizingMaskOptions::ViewWidthSizable
        } else {
            NSAutoresizingMaskOptions::empty()
        });
        // SAFETY: The editor retains the text view for the lifetime of this borrow.
        if let Some(container) = unsafe { self.text.textContainer() } {
            container.setWidthTracksTextView(wrap);
            let width = if wrap {
                self.scroll.contentSize().width.max(1.)
            } else {
                1e7
            };
            container.setContainerSize(NSSize::new(width, 1e7));
            if wrap {
                self.text
                    .setFrameSize(NSSize::new(width, self.text.frame().size.height));
            }
        }
    }
    pub fn replace(&self, value: &str) {
        let range = objc2_foundation::NSRange::new(0, self.text.string().length());
        let replacement = NSString::from_str(value);
        if self
            .text
            .shouldChangeTextInRange_replacementString(range, Some(&replacement))
        {
            self.text
                .replaceCharactersInRange_withString(range, &replacement);
            self.text.didChangeText();
        }
    }
    pub fn select(&self, start: usize, len: usize) {
        let range = objc2_foundation::NSRange::new(start, len);
        if start.saturating_add(len) <= self.text.string().length() {
            self.text.setSelectedRange(range);
            self.text.scrollRangeToVisible(range);
        }
    }
    pub fn zoom(&self, size: f32) {
        self.gutter.resize(size);
        if let Some(font) = self.text.font() {
            let manager =
                objc2_app_kit::NSFontManager::sharedFontManager(MainThreadMarker::new().unwrap());
            self.text
                .setFont(Some(&manager.convertFont_toSize(&font, size.into())));
        }
    }
    pub fn value(&self) -> String {
        self.text.string().to_string()
    }
    pub fn selection_location(&self) -> usize {
        self.text.selectedRange().location
    }

    pub fn command_clicks(&self) -> async_channel::Receiver<usize> {
        self.command_clicks.clone()
    }

    pub fn syntax_updates(&self) -> async_channel::Receiver<()> {
        self.syntax_updates.clone()
    }

    pub fn apply_layout(&self, source: &str, starts: Vec<usize>, spans: Option<&[syntax::Span]>) {
        self.gutter.update_lines(starts);
        if let Some(spans) = spans {
            apply_syntax(&self.text, source, spans);
        }
    }
}

fn apply_syntax(text_view: &NavigationTextView, source: &str, spans: &[syntax::Span]) {
    // SAFETY: NSTextView provides its owned storage with a valid lifetime.
    let Some(storage) = (unsafe { text_view.textStorage() }) else {
        return;
    };
    storage.beginEditing();
    let [_, red, green, blue] = theme_text()
        .to_be_bytes()
        .map(|channel| channel as f64 / 255.);
    let base = NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.);
    let source_length = source.encode_utf16().count();
    if source_length > 0 {
        // SAFETY: the attribute value is an NSColor and the full range is
        // bounded by the current text storage.
        unsafe {
            storage.addAttribute_value_range(
                NSForegroundColorAttributeName,
                &base,
                NSRange::new(0, source_length),
            );
        }
    }
    let colors = theme_palette().swatches;
    let mut byte_cursor = 0usize;
    let mut utf16_cursor = 0usize;
    for span in spans {
        if span.range.start < byte_cursor {
            continue;
        }
        let Some(prefix) = source.get(byte_cursor..span.range.start) else {
            continue;
        };
        utf16_cursor = utf16_cursor.saturating_add(prefix.encode_utf16().count());
        let Some(value) = source.get(span.range.clone()) else {
            continue;
        };
        let start = utf16_cursor;
        let length = value.encode_utf16().count();
        if length == 0 || start.saturating_add(length) > text_view.string().length() {
            continue;
        }
        let ink = match span.role {
            syntax::Role::Comment => theme_muted(),
            syntax::Role::Keyword => colors[1],
            syntax::Role::Type => colors[3],
            syntax::Role::String => colors[2],
            syntax::Role::Number => colors[4],
            syntax::Role::Meta => colors[0],
        };
        let [_, red, green, blue] = ink.to_be_bytes().map(|channel| channel as f64 / 255.);
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.);
        // SAFETY: the attribute value is an NSColor and the UTF-16 range is
        // bounded by the text storage's current string length.
        unsafe {
            storage.addAttribute_value_range(
                NSForegroundColorAttributeName,
                &color,
                NSRange::new(start, length),
            );
        }
        utf16_cursor = utf16_cursor.saturating_add(length);
        byte_cursor = span.range.end;
    }
    storage.endEditing();
}
