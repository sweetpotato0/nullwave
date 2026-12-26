//! Component parity experiment. Only the comparator opens Swift reference images.
mod app;
mod audit;
#[cfg(feature = "live-capture")]
mod live;
mod quartz;

use anyhow::{Context as _, Result, ensure};
use gpui::{
    Context, FontWeight, HeadlessAppContext, PathBuilder, RenderImage, Window, canvas, div, point,
    prelude::*, px, rgb, size,
};
use image::{Rgba, RgbaImage};
use std::{path::Path, sync::Arc};

const BASE: u32 = 0x090b0e;
const TEXT: u32 = 0xedf1f7;
const MUTED: u32 = 0x7f8c9f;
const ACCENT: u32 = 0x5ce1e6;
const MARK: [(f64, f64); 10] = [
    (2., 29.),
    (10., 9.),
    (16., 9.),
    (23., 22.),
    (29., 9.),
    (37., 9.),
    (28., 31.),
    (22., 31.),
    (15., 18.),
    (10., 29.),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Rest,
    Hover,
    Pressed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scene {
    Edges,
    Base,
    Mark,
    Index,
    Keycap,
    QuartzMark,
    QuartzIndex,
    QuartzKeycap,
    Aurora,
    Launcher(Control),
    Desktop,
    PlainDesktop,
    Tick(i32),
    Signal { hover: bool },
}

impl Scene {
    fn signal_input(self) -> Option<(f64, f64, f64)> {
        use std::f64::consts::PI;
        match self {
            Self::Signal { hover: true } => Some((PI / 4., 0.25, -0.25)),
            Self::Signal { hover: false } => Some((0., 0., 0.)),
            Self::Tick(t) => Some((
                f64::from(t) / 12. * (PI / 32.),
                f64::from(t % 3 - 1) / 4.,
                f64::from(t % 5 - 2) / 5.,
            )),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Sample {
    name: &'static str,
    width: u32,
    height: u32,
    scene: Scene,
}

impl Sample {
    const fn new(name: &'static str, width: u32, height: u32, scene: Scene) -> Self {
        Self {
            name,
            width,
            height,
            scene,
        }
    }

    fn backend(self) -> &'static str {
        match self.scene {
            Scene::Edges => "gpui",
            Scene::Base | Scene::Mark | Scene::Index | Scene::Keycap => "gpui",
            Scene::Desktop | Scene::PlainDesktop if cfg!(feature = "swiftui-symbols") => {
                "symbols-quartz-gpui"
            }
            _ => "quartz-gpui",
        }
    }
}

use Sample as S;
const EDGE_SAMPLE: Sample = S::new("edges", 1340, 824, Scene::Edges);
const BASE_SAMPLE: Sample = S::new("base", 24, 24, Scene::Base);
const DIRECT: &[Sample] = &[
    BASE_SAMPLE,
    S::new("mark", 24, 24, Scene::Mark),
    S::new("index", 80, 24, Scene::Index),
    S::new("keycap", 40, 25, Scene::Keycap),
];
const COMPONENTS: &[Sample] = &[
    BASE_SAMPLE,
    S::new("mark", 24, 24, Scene::QuartzMark),
    S::new("index", 80, 24, Scene::QuartzIndex),
    S::new("keycap", 40, 25, Scene::QuartzKeycap),
    S::new("signal", 100, 61, Scene::Signal { hover: false }),
    S::new("signal-hover", 100, 61, Scene::Signal { hover: true }),
    S::new("signal-wide", 595, 280, Scene::Signal { hover: false }),
    S::new("signal-tick-1", 595, 280, Scene::Tick(1)),
    S::new("signal-tick-2", 595, 280, Scene::Tick(2)),
    S::new("signal-tick-3", 595, 280, Scene::Tick(3)),
    S::new("signal-tick-192", 595, 280, Scene::Tick(192)),
    S::new("signal-tick-767", 595, 280, Scene::Tick(767)),
    S::new("launcher", 1082, 280, Scene::Launcher(Control::Rest)),
    S::new("launcher-resized", 899, 280, Scene::Launcher(Control::Rest)),
    S::new("launcher-hover", 1082, 280, Scene::Launcher(Control::Hover)),
    S::new(
        "launcher-pressed",
        1082,
        280,
        Scene::Launcher(Control::Pressed),
    ),
    S::new("aurora", 1340, 824, Scene::Aurora),
    S::new("aurora-resized", 1157, 743, Scene::Aurora),
];
const DESKTOPS: &[Sample] = &[
    S::new("desktop", 1340, 824, Scene::Desktop),
    S::new("desktop-resized", 1157, 743, Scene::Desktop),
    S::new("desktop-minimum", 800, 510, Scene::Desktop),
];
const BREAKPOINTS: &[Sample] = &[
    S::new("desktop-899", 899, 627, Scene::Desktop),
    S::new("desktop-900", 900, 628, Scene::Desktop),
    S::new("desktop-1019", 1019, 648, Scene::Desktop),
    S::new("desktop-1020", 1020, 658, Scene::Desktop),
    S::new("desktop-1099", 1099, 690, Scene::Desktop),
    S::new("desktop-1100", 1100, 700, Scene::Desktop),
    S::new("desktop-1279", 1279, 720, Scene::Desktop),
    S::new("desktop-1280", 1280, 738, Scene::Desktop),
    S::new("desktop-plain", 1340, 824, Scene::PlainDesktop),
    S::new("desktop-height-512", 900, 512, Scene::Desktop),
    S::new("desktop-height-514", 900, 514, Scene::Desktop),
    S::new("desktop-height-517", 900, 517, Scene::Desktop),
    S::new("desktop-height-523", 900, 523, Scene::Desktop),
    S::new("desktop-height-529", 900, 529, Scene::Desktop),
    S::new("desktop-height-554", 900, 554, Scene::Desktop),
    S::new("desktop-height-602", 900, 602, Scene::Desktop),
    S::new("desktop-height-654", 900, 654, Scene::Desktop),
];
const EXTRA: &[Sample] = &[
    S::new("desktop-extra-801", 801, 511, Scene::Desktop),
    S::new("desktop-extra-876", 876, 610, Scene::Desktop),
    S::new("desktop-extra-964", 964, 617, Scene::Desktop),
    S::new("desktop-extra-1000", 1000, 635, Scene::Desktop),
    S::new("desktop-extra-1024", 1024, 768, Scene::Desktop),
    S::new("desktop-extra-1280", 1280, 800, Scene::Desktop),
    S::new("desktop-extra-1440", 1440, 900, Scene::Desktop),
    S::new("desktop-extra-1512", 1512, 982, Scene::Desktop),
];

// NSTextView is composited by AppKit and needs a real window.
const EDITOR_SAMPLE: Sample = S::new("desktop-files-edit", 1340, 824, Scene::Desktop);
const STATES: &[Sample] = &[
    S::new("desktop-files-graph", 1340, 824, Scene::Desktop),
    S::new("desktop-files-history", 1340, 824, Scene::Desktop),
    S::new("desktop-files-compare", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-activity-filled", 1340, 824, Scene::Desktop),
    S::new(
        "desktop-chat-activity-wide-filled",
        1440,
        900,
        Scene::Desktop,
    ),
    S::new(
        "desktop-chat-activity-small-filled",
        800,
        590,
        Scene::Desktop,
    ),
    S::new("desktop-chat-resources-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-menu-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-menu-small-filled", 800, 510, Scene::Desktop),
    S::new("desktop-chat-reviews-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-rename-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-stats-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-stats-small-filled", 800, 510, Scene::Desktop),
    S::new("desktop-chat-sources-filled", 1340, 824, Scene::Desktop),
    S::new(
        "desktop-chat-sources-small-filled",
        800,
        510,
        Scene::Desktop,
    ),
    S::new("desktop-chat-handoff-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-summary-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-overview-states-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-new-project", 1340, 824, Scene::Desktop),
    S::new("desktop-new-project-small", 800, 510, Scene::Desktop),
    S::new("desktop-overview-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-overview-small", 800, 510, Scene::Desktop),
    S::new("desktop-usage-small", 800, 510, Scene::Desktop),
    S::new("desktop-archive-small", 800, 510, Scene::Desktop),
    S::new("desktop-files-markdown-small", 800, 510, Scene::Desktop),
    S::new("desktop-files-diff-small", 800, 510, Scene::Desktop),
    S::new("desktop-chat-prompts-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-files-code", 1340, 824, Scene::Desktop),
    S::new("desktop-files-markdown", 1340, 824, Scene::Desktop),
    S::new("desktop-files-diff", 1340, 824, Scene::Desktop),
    S::new("desktop-chat", 1340, 824, Scene::Desktop),
    S::new("desktop-chat-small", 800, 510, Scene::Desktop),
    S::new("desktop-chat-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-files", 1340, 824, Scene::Desktop),
    S::new("desktop-files-small", 800, 510, Scene::Desktop),
    S::new("desktop-settings-agents", 1080, 760, Scene::Desktop),
    S::new("desktop-settings-permissions", 1080, 760, Scene::Desktop),
    S::new("desktop-archive", 1340, 824, Scene::Desktop),
    S::new("desktop-archive-filled", 1340, 824, Scene::Desktop),
    S::new("desktop-prompts", 1340, 824, Scene::Desktop),
    S::new("desktop-overview", 1340, 824, Scene::Desktop),
    S::new("desktop-usage", 1340, 824, Scene::Desktop),
    S::new("desktop-scheduled", 1340, 824, Scene::Desktop),
    S::new("desktop-room", 1340, 824, Scene::Desktop),
    S::new("desktop-room-small", 800, 510, Scene::Desktop),
    S::new("desktop-settings", 1080, 760, Scene::Desktop),
    S::new("desktop-settings-workspace", 1080, 760, Scene::Desktop),
    S::new("desktop-settings-plugins", 1080, 760, Scene::Desktop),
    S::new("desktop-settings-collaboration", 1080, 760, Scene::Desktop),
    S::new("desktop-project", 1340, 824, Scene::Desktop),
    S::new("desktop-project-small", 800, 510, Scene::Desktop),
    S::new("desktop-palette", 1340, 824, Scene::Desktop),
    S::new("desktop-wheel", 1340, 824, Scene::Desktop),
    S::new("desktop-hidden", 1340, 824, Scene::Desktop),
];

impl Render for Sample {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .size_full()
            .bg(rgb(BASE))
            .flex()
            .items_center()
            .justify_center();
        match self.scene {
            Scene::Base => root,
            Scene::Edges => root.bg(rgb(0)).border_color(rgb(0xffffff)).border(px(0.5)),
            Scene::Mark => root.child(
                canvas(
                    |_, _, _| (),
                    |bounds, _, window, _| {
                        let k = bounds.size.width / 40.;
                        let mut path = PathBuilder::fill();
                        for (i, (x, y)) in MARK.into_iter().enumerate() {
                            let pt = bounds.origin + point(k * x as f32, k * y as f32);
                            if i == 0 {
                                path.move_to(pt)
                            } else {
                                path.line_to(pt)
                            }
                        }
                        path.close();
                        window.paint_path(path.build().expect("valid ribbon"), rgb(ACCENT));
                    },
                )
                .size_full(),
            ),
            Scene::Index => root
                .font_family(".SystemUIFont")
                .text_color(rgb(TEXT))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(16.))
                .child("项目索引"),
            Scene::Keycap => root.child(
                div()
                    .absolute()
                    .left(px(10.))
                    .top(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(17.))
                    .w(px(if window.scale_factor() == 1. {
                        21.
                    } else {
                        20.5
                    }))
                    .rounded(px(5.))
                    .bg(rgb(TEXT).opacity(0.035))
                    .border_1()
                    .border_color(rgb(MUTED).opacity(0.28))
                    .font_family(".AppleSystemUIFontMonospaced")
                    .text_color(rgb(MUTED))
                    .text_size(px(10.))
                    .line_height(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("⌘K"),
            ),
            _ => {
                let frame = quartz::render(*self, window.scale_factor() as u32);
                let texture = Arc::new(RenderImage::new([image::Frame::new(frame)]));
                root.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            window
                                .paint_image(bounds, bounds, Default::default(), texture, 0, false)
                                .expect("upload Quartz bitmap");
                        },
                    )
                    .size_full(),
                )
            }
        }
    }
}

fn capture(sample: Sample, scale: u32, interactive: bool) -> Result<RgbaImage> {
    let (width, height) = (sample.width, sample.height);
    let text_system = gpui_platform::current_platform(true).text_system();
    if let Some(family) = match sample.scene {
        Scene::Index => Some(".SystemUIFont"),
        Scene::Keycap => Some(".AppleSystemUIFontMonospaced"),
        _ => None,
    } {
        let mut descriptor = gpui::font(family);
        descriptor.weight = FontWeight::SEMIBOLD;
        text_system
            .font_id(&descriptor)
            .with_context(|| format!("unresolved font {family}"))?;
    }
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let bounds = size(px(width as f32), px(height as f32));
    let handle: gpui::AnyWindowHandle = if interactive {
        cx.open_window(bounds, |window, cx| {
            cx.new(|cx| app::NullwaveApp::fixture(window, cx, sample))
        })?
        .into()
    } else {
        cx.open_window(bounds, |_, cx| cx.new(|_| sample))?.into()
    };
    cx.simulate_window_scale_factor_change(handle, scale as f32);
    cx.run_until_parked();
    cx.update_window(handle, |_, window, app| window.draw(app).clear(app))?;
    let frame = cx.capture_screenshot(handle)?;
    ensure!(
        frame.dimensions() == (width * scale, height * scale),
        "unexpected Metal viewport"
    );
    Ok(frame)
}

fn compare(expected: &RgbaImage, actual: &RgbaImage) -> Result<(usize, u8, RgbaImage)> {
    ensure!(
        expected.dimensions() == actual.dimensions(),
        "image dimensions differ"
    );
    let mut count = 0;
    let mut max_delta = 0;
    let mask = RgbaImage::from_fn(expected.width(), expected.height(), |x, y| {
        let a = expected[(x, y)];
        let b = actual[(x, y)];
        if a == b {
            Rgba([0, 0, 0, 255])
        } else {
            count += 1;
            for channel in 0..4 {
                max_delta = max_delta.max(a[channel].abs_diff(b[channel]));
            }
            Rgba([255, 64, 100, 255])
        }
    });
    Ok((count, max_delta, mask))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Suite {
    All,
    Components,
    Direct,
    FullWindow,
    App,
}

fn reference(output: &Path, name: &str, dimensions: (u32, u32)) -> Result<RgbaImage> {
    read_pair(output, name, "swift", dimensions)
}

fn read_pair(
    output: &Path,
    name: &str,
    backend: &str,
    dimensions: (u32, u32),
) -> Result<RgbaImage> {
    let file = format!("{name}.{backend}.png");
    let load = |dir: &Path| -> Result<RgbaImage> {
        let path = dir.join(&file);
        let image =
            image::open(&path).with_context(|| format!("{} missing or invalid", path.display()))?;
        ensure!(
            matches!(
                image.color(),
                image::ColorType::Rgb8 | image::ColorType::Rgba8
            ),
            "{name}: expected 8-bit RGB or RGBA"
        );
        let image = image.into_rgba8();
        ensure!(
            image.dimensions() == dimensions,
            "{file}: wrong image dimensions"
        );
        Ok(image)
    };
    let first = load(output)?;
    ensure!(
        first == load(&output.join("repeat"))?,
        "{file}: repeated captures differ"
    );
    Ok(first)
}

impl Suite {
    fn groups(self) -> &'static [(&'static [Sample], &'static [u32])] {
        match self {
            Suite::All => &[
                (COMPONENTS, &[1, 2]),
                (DESKTOPS, &[2]),
                (BREAKPOINTS, &[2]),
                (EXTRA, &[2]),
            ],
            Suite::Components => &[(COMPONENTS, &[1, 2]), (DESKTOPS, &[2])],
            Suite::Direct => &[(DIRECT, &[1, 2])],
            Suite::App => &[
                (DESKTOPS, &[2]),
                (BREAKPOINTS, &[2]),
                (EXTRA, &[2]),
                (STATES, &[2]),
            ],
            Suite::FullWindow => &[(DESKTOPS, &[2]), (BREAKPOINTS, &[2]), (EXTRA, &[2])],
        }
    }

    fn fixtures(self) -> impl Iterator<Item = (Sample, u32)> {
        self.groups().iter().flat_map(|&(samples, scales)| {
            scales
                .iter()
                .flat_map(move |&scale| samples.iter().map(move |&s| (s, scale)))
        })
    }
}

fn run(suite: Suite, filter: Option<&str>) -> Result<()> {
    let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/pixels");
    let mut failures = 0;
    let mut checked = 0;
    println!("fixture\tbackend\tdifferent\ttotal\tmax_delta");
    for (sample, scale) in suite.fixtures() {
        let name = format!("{}@{scale}x", sample.name);
        if let Some(filter) = filter
            && !filter.split(',').any(|prefix| name.starts_with(prefix))
        {
            continue;
        }
        let backend = if suite == Suite::App && cfg!(feature = "swiftui-symbols") {
            "app-symbols-gpui"
        } else if suite == Suite::App {
            "app-gpui"
        } else {
            sample.backend()
        };
        let frame = objc2::rc::autoreleasepool(|_| capture(sample, scale, suite == Suite::App))?;
        let expected = reference(&output, &name, frame.dimensions())?;
        let (name, frame, expected) =
            if sample.scene == Scene::Desktop && suite == Suite::Components {
                // Compare every pixel in the work area, including its four rounded corners.
                let panel = |img: &RgbaImage| {
                    image::imageops::crop_imm(
                        img,
                        252 * scale,
                        44 * scale,
                        (sample.width - 258) * scale,
                        (sample.height - 78) * scale,
                    )
                    .to_image()
                };
                (format!("workspace-{name}"), panel(&frame), panel(&expected))
            } else {
                (name, frame, expected)
            };
        let (different, max, mask) = compare(&expected, &frame)?;
        frame.save(output.join(format!("{name}.{backend}.png")))?;
        mask.save(output.join(format!("{name}.{backend}.diff.png")))?;
        println!(
            "{name}\t{backend}\t{different}\t{}\t{max}",
            frame.width() * frame.height()
        );
        checked += 1;
        failures += usize::from(different != 0);
    }
    ensure!(checked > 0, "no matching fixtures");
    ensure!(
        failures == 0,
        "{failures}/{checked} comparisons differ from Swift"
    );
    eprintln!(
        "{}: {checked} comparisons with zero differing pixels",
        if filter.is_some() { "subset" } else { "suite" }
    );
    Ok(())
}

fn parity_main(args: &[String]) -> Result<()> {
    let suite = match args {
        [arg] if arg == "--native-clicks" => return app::interaction::native_benchmark(),
        [arg] if arg == "--clicks" => return app::interaction::benchmark(),
        [arg] if arg == "--native-files" => return app::interaction::native_files(),
        [arg] if arg == "--file-clicks" => return app::interaction::file_clicks(),
        [arg] if arg == "--session-clicks" => return app::interaction::session_clicks(),
        [arg] if arg == "--selection-clicks" => return app::interaction::selection_clicks(),
        [arg] if arg == "--composer-clicks" => return app::interaction::composer_clicks(),
        [arg] if arg == "--audit-live" => return audit::run(),
        #[cfg(feature = "live-capture")]
        [arg] if arg == "--live-app" => return live::run(live::Mode::App),
        #[cfg(feature = "live-capture")]
        [arg] if arg == "--live" => return live::run(live::Mode::Quartz),
        #[cfg(feature = "live-capture")]
        [arg] if arg == "--live-direct" => return live::run(live::Mode::Direct),
        #[cfg(feature = "live-capture")]
        [arg] if arg == "--live-layers" => return live::run(live::Mode::Layers),
        #[cfg(feature = "live-capture")]
        [arg, ..] if arg == "--live-host" || arg == "--live-host-plain" => {
            return live::run(live::Mode::Host {
                plain: arg == "--live-host-plain",
            });
        }
        [arg] if arg == "--fixtures" => {
            for (sample, scale) in std::iter::once((EDGE_SAMPLE, 2))
                .chain(Suite::All.fixtures())
                .chain(STATES.iter().map(|&s| (s, 2)))
                .chain([(EDITOR_SAMPLE, 2)])
            {
                println!(
                    "{}\t{}\t{}\t{scale}",
                    sample.name, sample.width, sample.height
                );
            }
            return Ok(());
        }
        [] => Suite::All,
        [arg] if arg == "--components" => Suite::Components,
        [arg] if arg == "--direct" => Suite::Direct,
        [arg] if arg == "--app" => Suite::App,
        [arg] if arg == "--full-window" => Suite::FullWindow,
        _ => anyhow::bail!(
            "usage: nullwave-gpui-parity [--fixtures|--components|--direct|--app|--full-window|--audit-live|--live|--live-app|--live-direct|--live-layers] (capture requires --features live-capture)"
        ),
    };
    run(suite, std::env::var("SAMPLE").ok().as_deref())
}

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|arg| arg == "--parity") {
        return parity_main(&args[1..]);
    }
    if args.first().is_some_and(|arg| {
        matches!(
            arg.as_str(),
            "--fixtures"
                | "--audit-live"
                | "--components"
                | "--direct"
                | "--full-window"
                | "--clicks"
                | "--native-clicks"
        ) || arg.starts_with("--live")
    }) {
        return parity_main(&args);
    }
    app::run()
}

#[test]
fn strict_comparison() {
    let a = RgbaImage::from_pixel(2, 1, Rgba([9, 11, 14, 255]));
    assert_eq!(compare(&a, &a).unwrap().0, 0);
    let mut b = a.clone();
    b[(1, 0)][3] -= 1;
    let (different, max, _) = compare(&a, &b).unwrap();
    assert_eq!((different, max), (1, 1));
    b[(0, 0)][1] += 2;
    let (different, max, _) = compare(&a, &b).unwrap();
    assert_eq!((different, max), (2, 2));
    assert!(compare(&a, &RgbaImage::new(1, 2)).is_err());
}

#[test]
fn reject_unstable_or_missing_baseline() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    let repeat = out.join("repeat");
    std::fs::create_dir(&repeat)?;
    let file = "probe.swift.png";
    let a = RgbaImage::from_pixel(2, 1, Rgba([9, 11, 14, 255]));
    a.save(out.join(file))?;
    assert!(reference(out, "probe", (2, 1)).is_err());
    a.save(repeat.join(file))?;
    assert_eq!(reference(out, "probe", (2, 1))?, a);
    assert!(reference(out, "probe", (1, 2)).is_err());
    for channel in 0..4 {
        let mut b = a.clone();
        b[(0, 0)][channel] -= 1;
        b.save(repeat.join(file))?;
        let err = reference(out, "probe", (2, 1)).unwrap_err();
        assert!(err.to_string().contains("repeated captures differ"));
        let (count, max, mask) = compare(&a, &b)?;
        assert_eq!((count, max), (1, 1));
        assert_eq!(mask[(0, 0)], Rgba([255, 64, 100, 255]));
        assert_eq!(mask[(1, 0)], Rgba([0, 0, 0, 255]));
    }
    Ok(())
}

#[test]
fn reject_lossy_conversion_of_reference() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let high_precision = image::ImageBuffer::from_pixel(1, 1, Rgba([1000u16, 2000, 3000, 65535]));
    high_precision.save(dir.path().join("probe.swift.png"))?;
    let err = reference(dir.path(), "probe", (1, 1)).unwrap_err();
    assert!(err.to_string().contains("8-bit"));
    Ok(())
}
