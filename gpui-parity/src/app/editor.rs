use super::*;
use gpui::Focusable;
use gpui::NativeView;
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSColor, NSFont, NSScrollView, NSTextView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

pub struct Editor {
    pub view: NativeView,
    text: Retained<NSTextView>,
    scroll: Retained<NSScrollView>,
}
impl Editor {
    pub fn new(
        original: &str,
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
        let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), frame);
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
        scroll.setDocumentView(Some(&text));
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
        view.reserve_action::<Quit>();
        window.focus(&view.focus_handle(cx), cx);
        let editor = Self { view, text, scroll };
        editor.set_wrap(wrap);
        Ok(editor)
    }
    pub fn set_wrap(&self, wrap: bool) {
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
}
