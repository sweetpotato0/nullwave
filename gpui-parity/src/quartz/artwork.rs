//! Cached Quartz painting for GPUI controls. Opaque components composite the
//! backdrop in their own sRGB context, preserving the original blend order.
pub(crate) use super::window::PopupKind;
use super::*;
use gpui::{RenderImage, Window, canvas, prelude::*, px};
use std::sync::Arc;
use workbench_core::session_index::Counts;

/// The Quartz toolbar and its GPUI hit targets must share all breakpoints.
#[derive(Clone, Copy)]
pub(crate) struct Toolbar {
    pub sidebar: f32,
    pub status: f32,
    pub status_width: f32,
    pub extra_digits: f32,
    pub command: f32,
    pub command_width: f32,
    pub more: f32,
    pub summary: f32,
    pub center_width: f32,
}

impl Toolbar {
    pub fn alert_width(count: usize) -> f32 {
        if count == 0 {
            0.
        } else {
            37. + count.ilog10() as f32 * 6.25
        }
    }
    pub fn new(width: f32, session: bool, counts: Counts) -> Self {
        let digits = counts.total.max(1).ilog10() as f32;
        let extra_digits = if width < 900. {
            0.
        } else {
            (digits * if width >= 1280. { 13.25 } else { 12. }).round() * 0.5
        };
        let alerts = [counts.attention, counts.failed, counts.unread]
            .into_iter()
            .filter(|&v| v > 0)
            .map(|v| Self::alert_width(v) + 4.)
            .sum::<f32>();
        let sidebar = if width >= 1020. { 108. } else { 76. };
        let gap = if width >= 1100. { 7. } else { 3. };
        let status_width = extra_digits
            + if width >= 1280. {
                334.5
            } else if width < 900. {
                82.5
            } else {
                199.
            };
        let command_width = if width >= 1280. { 50. } else { 24.5 };
        let summary = width - 38.;
        let more = width - 34.5 - if session { 29. + gap } else { 0. };
        let command = more + 1.5 - gap - command_width;
        let status = command - gap - status_width - alerts;
        let reserved = (width - status).max(sidebar + 27.) + 8.;
        let center_width = (width - reserved * 2.).max(0.);
        Self {
            sidebar,
            status,
            status_width,
            extra_digits,
            command,
            command_width,
            more,
            summary,
            center_width,
        }
    }
}

#[test]
fn toolbar_hit_targets_are_disjoint_at_every_breakpoint() {
    for width in 800..=1600 {
        for session in [false, true] {
            let w = width as f32;
            let t = Toolbar::new(w, session, Counts::default());
            assert!(t.sidebar + 27. <= (w - t.center_width) / 2.);
            assert!((w + t.center_width) / 2. <= t.status - 8.);
            assert!(t.status + t.status_width < t.command);
            assert!(t.command + t.command_width < t.more);
            assert!(!session || t.more + 24. < t.summary);
        }
    }
}

#[test]
fn alerts_and_large_session_counts_reserve_their_actual_space() {
    for w in [800., 899., 900., 1019., 1099., 1279., 1280., 1340., 1600.] {
        let empty = Toolbar::new(w, true, Counts::default());
        let full = Toolbar::new(
            w,
            true,
            Counts {
                total: 123,
                running: 5,
                attention: 12,
                failed: 1,
                unread: 6,
            },
        );
        assert_eq!(empty.command, full.command);
        assert_eq!(full.status_width - empty.status_width, full.extra_digits);
        assert_eq!(full.extra_digits == 0., w < 900.);
        let alerts = [12, 1, 6]
            .map(|v| Toolbar::alert_width(v) + 4.)
            .iter()
            .sum::<f32>();
        assert_eq!(
            full.status + full.status_width + alerts,
            empty.status + empty.status_width
        );
        assert!(full.status >= w * 0.5 + full.center_width * 0.5 + 8.);
    }
}

/// Shared by the rasterized file row and the GPUI session rows and hit targets.
pub const PROJECT_CHILD_INSET: f32 = 18.;
pub const SIDEBAR_ARTWORK_TOP: f32 = 44.;

pub const fn collaboration_navigation_top(compact: bool) -> f32 {
    if compact { 107. } else { 127. }
}

#[derive(Clone, PartialEq)]
pub struct ProjectRow {
    pub pinned: bool,
    pub alert_width: f32,
    pub name: String,
    pub branch: String,
    pub selected: bool,
    pub expanded: bool,
    pub files: bool,
}
#[derive(Clone, PartialEq)]
pub enum Art {
    Top {
        sidebar: bool,
        brand: bool,
        counts: Counts,
        reading: Option<crate::app::meter::Reading>,
    },
    Side {
        projects: usize,
        hint: bool,
        live_fields: bool,
        zoom: u16,
        collaboration_active: bool,
    },
    Activity {
        running: usize,
        animating: bool,
        height: f32,
    },
    Project(ProjectRow, u16),
    Strip(Option<String>),
    Margin,
    Hero {
        panel_height: f32,
        project: Option<(String, String)>,
        state: Control,
        trace: (f64, f64, f64),
    },
    Lower {
        header: f32,
        tools: bool,
        loaded: bool,
        composer: Option<(bool, bool, f32)>,
    },
    Tool(usize, u32),
    Symbol(&'static str, u8, u32),
    FileGlyph(&'static str, u32),
    Dial(dial::Dial),
    Palette(crate::app::palette::Palette),
    Signal,
    SettingsGlow(u32, u32),
    Metric(u32, u32),
    Aurora,
}
#[derive(Clone, PartialEq)]
struct Paint {
    theme: usize,
    art: Art,
    modal: bool,
    pixels: (u32, u32),
    scale: u32,
    // All coordinates are in points relative to the content view.
    backdrop: Option<(f32, f32, f32, f32, bool)>,
}
#[derive(Default)]
pub struct Artwork {
    cache: Vec<(Paint, Arc<RenderImage>)>,
    pub animate_status: bool,
    pub modal: bool,
    backdrop: super::window::Backdrop,
    pub(in crate::quartz) beam: super::window::Beam,
    native: bool,
    header: super::window::Header,
    pub(crate) popup: super::window::Popup,
    pub(crate) labels: super::labels::Labels,
}
impl Artwork {
    pub fn running_mark(&mut self, tint: u32, side: f32, window: &mut Window) -> gpui::AnyElement {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if self.animate_status
            && matches!(
                HasWindowHandle::window_handle(window).map(|h| h.as_raw()),
                Ok(RawWindowHandle::AppKit(_))
            )
        {
            return super::spinner::element(side, tint).into_any_element();
        }
        self.element(
            Art::Symbol(
                "arrow.triangle.2.circlepath",
                (side * 11. / 12.).round() as u8,
                tint,
            ),
            side,
            side,
            window,
        )
        .into_any_element()
    }

    pub fn update_beam(&mut self, window: &Window, width: f32, animate: bool) {
        self.beam.update(window, width, animate);
    }
    pub fn update_backdrop(
        &mut self,
        window: &Window,
        enabled: bool,
        launcher: bool,
        tidal: Option<bool>,
    ) -> bool {
        if !launcher {
            self.header.clear();
        }
        self.native = self.backdrop.update(window, enabled, tidal);
        self.native
    }
    pub fn exclude_overlay(&mut self, bounds: &[gpui::Bounds<gpui::Pixels>]) {
        let areas: Vec<_> = bounds
            .iter()
            .map(|b| {
                rect(
                    f32::from(b.origin.x).into(),
                    f32::from(b.origin.y).into(),
                    f32::from(b.size.width).into(),
                    f32::from(b.size.height).into(),
                )
            })
            .collect();
        self.backdrop.exclude(&areas);
        self.header.exclude(&areas);
        self.labels.exclude(&areas);
    }
    pub fn show_header(
        &mut self,
        window: &Window,
        art: &Art,
        x: f32,
        w: f32,
        h: f32,
        scroll: f32,
        cx: &gpui::App,
    ) -> bool {
        self.header
            .update(window, art, x, w, h, scroll, &self.backdrop, cx, self.modal)
    }
    pub fn element(
        &mut self,
        art: Art,
        w: f32,
        h: f32,
        window: &mut Window,
    ) -> impl IntoElement + use<> {
        self.paint(art, w, h, None, window)
    }
    pub fn region(
        &mut self,
        art: Art,
        w: f32,
        h: f32,
        pos: (f32, f32),
        aurora: bool,
        window: &mut Window,
    ) -> impl IntoElement + use<> {
        let viewport = window.viewport_size();
        self.paint(
            art,
            w,
            h,
            Some((
                pos.0,
                pos.1,
                viewport.width.into(),
                viewport.height.into(),
                aurora && !self.native,
            )),
            window,
        )
    }
    fn paint(
        &mut self,
        art: Art,
        w: f32,
        h: f32,
        backdrop: Option<(f32, f32, f32, f32, bool)>,
        window: &mut Window,
    ) -> impl IntoElement + use<> {
        let scale = window.scale_factor().round().clamp(1., 3.) as u32;
        let (width, height) = (
            (w * scale as f32).round().max(1.) as u32,
            (h * scale as f32).round().max(1.) as u32,
        );
        // Panel shading is painted over the existing desktop. Re-rasterizing
        // the 244pt sidebar at half opacity on every modal transition rebuilt
        // its Core Animation gradients and SF Symbols synchronously on click.
        // Keep dimming the small areas that need a distinct modal composite.
        let modal =
            self.modal && matches!(art, Art::Top { .. } | Art::Hero { .. } | Art::Lower { .. });
        let key = Paint {
            theme: crate::app::theme_index(),
            art: art.clone(),
            modal,
            scale,
            pixels: (width, height),
            backdrop,
        };
        let image = if let Some(pos) = self.cache.iter().position(|(old, _)| *old == key) {
            self.cache.remove(pos).1
        } else {
            let replace = self.cache.iter().position(|(old, _)| {
                // Normal and sheet backgrounds have distinct compositing modes.
                // Keep both until the geometry changes or the LRU evicts one.
                (old.modal == key.modal && old.backdrop.map(|v| v.4) == key.backdrop.map(|v| v.4))
                    && !matches!(
                        art,
                        Art::Tool(..)
                            | Art::Symbol(..)
                            | Art::FileGlyph(..)
                            | Art::Project(..)
                            | Art::Metric(..)
                    )
                    && std::mem::discriminant(&old.art) == std::mem::discriminant(&art)
            });
            if let Some(pos) = replace.or_else(|| (self.cache.len() >= 96).then_some(0)) {
                let _ = window.drop_image(self.cache.remove(pos).1);
            }
            let size = CGSize::new(
                f64::from(width) / f64::from(scale),
                f64::from(height) / f64::from(scale),
            );
            // Rasterize only this region. Keep the viewport coordinate system
            // for the gradients without allocating a window-sized surface per control.
            let (x, y, vw, vh, glow) = backdrop.unwrap_or((0., 0., w, h, false));
            let mut ctx = bitmap(size, scale.into());
            draw(&ctx, art.clone(), size, key.modal);
            if glow {
                ctx.translate(-f64::from(x), -f64::from(y));
                aurora(
                    &ctx,
                    CGSize::new(
                        f64::from(vw.max(x + w)).ceil(),
                        f64::from(vh.max(y + h)).ceil(),
                    ),
                );
            }
            let mut data = ctx.data().to_vec();
            if matches!(
                art,
                Art::Symbol(..)
                    | Art::FileGlyph(..)
                    | Art::Tool(..)
                    | Art::Dial(..)
                    | Art::Palette(..)
                    | Art::Project(..)
                    | Art::Signal
                    | Art::Aurora
            ) {
                // Core Graphics stores premultiplied BGRA. Metal expects straight alpha.
                for p in data.chunks_exact_mut(4) {
                    let a = u32::from(p[3]);
                    if a > 0 && a < 255 {
                        for byte in &mut p[..3] {
                            *byte = ((u32::from(*byte) * 255 + a / 2) / a).min(255) as u8
                        }
                    }
                }
            }
            let frame = RgbaImage::from_raw(width, height, data).unwrap();
            Arc::new(RenderImage::new([image::Frame::new(frame)]))
        };
        self.cache.push((key, image.clone()));
        canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                if let Err(err) = window.paint_image(b, b, Default::default(), image, 0, false) {
                    eprintln!("绘制控件失败 {err}")
                }
            },
        )
        .w(px(w))
        .h(px(h))
        .flex_none()
    }
}
pub(super) fn draw(ctx: &CGContext, art: Art, size: CGSize, modal: bool) {
    let (w, h) = (size.width, size.height);
    let frame = rect(0., 0., w, h);
    let fill = |ink, x, y, width, height| {
        fill_color(ctx, ink);
        ctx.fill_rect(box_at(x, y, width, height))
    };
    const PANEL: u32 = 0x101318;
    const EDGE: u32 = 0x252c38;
    ctx.save();
    match art {
        Art::FileGlyph(name, ink) => {
            if !file_glyph(ctx, name, ink, w.min(h)) {
                draw_symbol(ctx, "doc.text", 12., 0., ink, frame, Mask::Shape)
            }
        }
        Art::Symbol(name, points, ink) => {
            draw_symbol(ctx, name, points.into(), 0., ink, frame, Mask::Shape)
        }
        Art::Palette(model) => palette::paint(ctx, size, &model),
        Art::Margin => fill(BASE, 0., 0., w, h),
        Art::Top {
            sidebar,
            brand,
            counts,
            reading,
        } => {
            fill(PANEL, 0., 0., w, h);
            fill(EDGE, 0., h - 1., w, 1.);
            ctx.set_rgb_fill_color(1., 1., 1., 0.065);
            ctx.fill_rect(box_at(0., h - 1.5, w, 0.5));
            chrome::top(ctx, w, sidebar, brand, counts, reading, modal);
        }
        Art::Side {
            projects,
            hint,
            live_fields,
            zoom,
            collaboration_active,
        } => {
            fill(PANEL, 0., 0., w - 8., h);
            fill(BASE, w - 8., 0., 8., h);
            chrome::capsule(ctx, rect(w - 4.5, 0., 1., h), EDGE, 0.7, 0.);
            chrome::capsule(ctx, rect(w - 5.5, h / 2. - 12.5, 3., 25.), MUTED, 0.55, 0.);
            ctx.save();
            ctx.translate(0., -44.);
            chrome::sidebar(
                ctx,
                h + 78.,
                w - 8.,
                projects,
                hint,
                zoom,
                modal,
                live_fields,
                collaboration_active,
            );
            ctx.restore();
        }
        Art::Activity {
            running,
            animating,
            height,
        } => {
            fill(PANEL, 0., 0., w, h);
            let signal = chrome::ExecutionSignal::new(w, f64::from(height));
            ctx.translate(0., 8. - signal.wave.origin.y);
            chrome::activity(ctx, f64::from(height), w, running, animating);
        }
        Art::Project(row, zoom) => {
            project::index(
                ctx,
                w,
                &row.name,
                &row.branch,
                row.selected,
                row.expanded,
                row.files,
                row.alert_width as f64 + if row.pinned { 14. } else { 0. },
                zoom,
            );
            if row.pinned {
                draw_symbol(
                    ctx,
                    "pin.fill",
                    9.,
                    0.,
                    MUTED,
                    rect(
                        w - 50. - row.alert_width as f64,
                        17. * f64::from(zoom) / 100. - 5.,
                        10.,
                        10.,
                    ),
                    Mask::Shape,
                );
            }
        }
        Art::Strip(path) => {
            fill(PANEL, 0., 0., w, h);
            fill(EDGE, 0., 0., w, 1.);
            chrome::strip(ctx, 0., path.is_none());
            if let Some(path) = path {
                chrome::mono(
                    ctx,
                    &path,
                    10.,
                    unsafe { NSFontWeightRegular },
                    MUTED,
                    rect(138., 10.5, (w - 150.).max(1.), 13.),
                )
            }
        }
        Art::Hero {
            panel_height,
            project,
            state,
            trace,
        } => {
            let panel_height = f64::from(panel_height);
            let scale = ctx.get_ctm().a;
            fill(BASE, 0., 0., w, h);
            // Clip the gradient to the continuous top corners before drawing the border.
            let mw = (w * scale).round() as usize;
            let mh = (panel_height * scale).round() as usize;
            let mask = CGContext::create_bitmap_context(
                None,
                mw,
                mh,
                8,
                mw,
                &CGColorSpace::create_device_gray(),
                0,
            );
            mask.scale(scale, scale);
            rounded(
                &mask,
                rect(0., 0., w, panel_height),
                13.,
                0xffffff,
                1.,
                false,
            );
            ctx.save();
            ctx.clip_to_mask(
                box_at(0., 0., w, panel_height),
                &mask.create_image().unwrap(),
            );
            render_layer(ctx, &launcher_background(size), frame);
            let wave = (w * if w < 510. { 0.50 } else { 0.55 } * scale).round() / scale;
            ctx.save();
            ctx.translate(w - wave, 0.);
            ctx.clip_to_rect(box_at(0., 0., wave, h));
            signal(ctx, CGSize::new(wave, h), trace);
            ctx.restore();
            heading(ctx, size, project.as_ref(), state, panel_height, modal);
            ctx.restore();
            rounded(ctx, rect(0., 0., w, panel_height), 13., EDGE, 1., true);
        }
        Art::Lower {
            header,
            tools,
            loaded,
            composer,
        } => {
            fill(BASE, 0., 0., w, h);
            fill(EDGE, 0., 0., w, 1.);
            let gutter = if w < 510. { 15. } else { 22. };
            if let Some((placeholder, enabled, points)) = composer {
                ctx.save();
                ctx.translate(gutter, 19.);
                project::composer(ctx, w - 2. * gutter, placeholder, enabled, points);
                ctx.restore();
            }
            if tools {
                ctx.save();
                ctx.translate(gutter - 22., if composer.is_some() { 120. } else { 0. });
                tool_rows(ctx, w + 2. * (22. - gutter), loaded, modal);
                ctx.restore();
            }
            rounded(
                ctx,
                rect(0., -f64::from(header), w, h + f64::from(header)),
                13.,
                EDGE,
                1.,
                true,
            );
        }
        Art::Signal => signal(ctx, size, (0., 0., 0.)),
        Art::Aurora => aurora(ctx, size),
        Art::Metric(base, tint) => {
            fill(base, 0., 0., w, h);
            // CAGradientLayer interpolates straight alpha. Composite each stop
            // over the opaque dashboard first to avoid a bright diagonal band.
            let panel = color(base, 1.);
            let mut start = color(tint, 1.);
            for i in 0..3 {
                start[i] = panel[i] + (start[i] - panel[i]) * 0.075;
            }
            let layer = gradient_layer(size, [start, panel, panel], [0., 0.5, 1.], None);
            layer.setStartPoint(NSPoint::new(0., 0.));
            layer.setEndPoint(NSPoint::new(1., 1.));
            layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
            layer.setCornerRadius(12.);
            render_layer(ctx, &layer, rect(0., 0., w, h));
            rounded(ctx, rect(0., 0., w, h), 12., tint, 0.13, true);
        }
        Art::SettingsGlow(base, accent) => {
            fill(base, 0., 0., w, h);
            backdrop_gradient(
                ctx,
                size,
                [color(accent, 0.055), color(accent, 0.)],
                [0., 1.],
                Some((1., 0., 6., 520.)),
            );
        }
        Art::Dial(dial) => dial::paint(ctx, &dial, false),
        Art::Tool(i, ink) => {
            let density = ctx.get_ctm().a;
            let d = (w.min(h) * 0.84 * density).round() / density;
            let sw = if i == 6 {
                (d * 0.925 * density).round() / density
            } else {
                d
            };
            if !tool_svg(ctx, i, ink, rect((w - sw) / 2., (h - d) / 2., sw, d)) {
                let symbol = [
                    "asterisk",
                    "sun.max.fill",
                    "terminal.fill",
                    "moon.stars.fill",
                    "bolt.fill",
                    "triangle.fill",
                    "cursorarrow",
                    "bubble.left.and.bubble.right.fill",
                ][i];
                draw_symbol(
                    ctx,
                    symbol,
                    w * 0.88,
                    unsafe { NSFontWeightSemibold },
                    ink,
                    frame,
                    Mask::Glyph,
                );
            }
        }
    }
    ctx.restore();
}

pub(super) fn tool_svg(ctx: &CGContext, i: usize, ink: u32, frame: NSRect) -> bool {
    use objc2::AnyThread;
    use objc2_foundation::NSData;
    let svg = match i {
        0 => Some(include_bytes!("../../../mac/Resources/ToolIcons-codex.svg").as_slice()),
        1 => Some(include_bytes!("../../../mac/Resources/ToolIcons-claude.svg").as_slice()),
        6 => Some(include_bytes!("../../../mac/Resources/ToolIcons-cursor.svg").as_slice()),
        _ => None,
    };
    if let Some(svg) = svg
        && let Some(icon) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(svg))
    {
        icon.setTemplate(true);
        draw_template(ctx, &icon, ink, frame, Mask::Svg);
        true
    } else {
        false
    }
}

pub(super) fn heading(
    ctx: &CGContext,
    size: CGSize,
    project: Option<&(String, String)>,
    state: Control,
    panel_height: f64,
    modal: bool,
) {
    let (w, h) = (size.width, size.height);
    let scale = ctx.get_ctm().a;
    let medium = unsafe { NSFontWeightMedium };
    if let Some((name, path)) = project {
        project::heading(ctx, size, name, path)
    } else {
        if w < 510. {
            ctx.translate(-7., 0.);
            chrome::mono(
                ctx,
                "● 本地工作区",
                10.,
                medium,
                MUTED,
                rect(22., h / 2. - 50., 80., 13.),
            );
            chrome::text(
                ctx,
                "工作空间",
                31.,
                unsafe { NSFontWeightBold },
                TEXT,
                rect(22., h / 2. - 30., 142., 40.),
            );
            ctx.translate(0., (h - 280.) / 2. - 7.);
            if modal {
                ctx.set_alpha(0.5);
            }
            open_project_button(ctx, state, modal);
        } else {
            launcher_controls(
                ctx,
                size,
                state,
                header_height(panel_height, scale).0,
                modal,
            )
        }
    }
}

fn file_glyph(ctx: &CGContext, name: &str, ink: u32, size: f64) -> bool {
    use core_graphics::geometry::CGAffineTransform;
    use core_text::font::{CTFont, new_from_buffer};
    thread_local! {
        static SETI: Option<CTFont> = new_from_buffer(include_bytes!("../../../mac/Resources/FileSyntax/seti.woff"))
            .ok().map(|f| f.clone_with_font_size(1000.));
    }
    SETI.with(|font| {
        let Some(font) = font else { return false };
        let glyph = font.get_glyph_with_name(name);
        if glyph == 0 {
            return false;
        }
        let bounds = font.get_bounding_rects_for_glyphs(0, &[glyph]);
        let extent = bounds.size.width.max(bounds.size.height);
        if extent <= 0. {
            return false;
        }
        let scale = size / extent;
        let tx = size / 2. - (bounds.origin.x + bounds.size.width / 2.) * scale;
        let ty = size / 2. + (bounds.origin.y + bounds.size.height / 2.) * scale;
        let transform = CGAffineTransform::new(scale, 0., 0., -scale, tx, ty);
        let Ok(path) = font.create_path_for_glyph(glyph, &transform) else {
            return false;
        };
        fill_color(ctx, ink);
        ctx.add_path(&path);
        ctx.fill_path();
        true
    })
}

#[test]
fn bundled_file_outlines_resolve() {
    let ctx = bitmap(CGSize::new(16., 16.), 2.);
    for glyph in ["info", "rust", "python", "go2", "javascript", "markdown"] {
        assert!(file_glyph(&ctx, glyph, 0xffffff, 15.), "{glyph}");
    }
}
