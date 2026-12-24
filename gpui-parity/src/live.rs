//! Capture the actual macOS GPUI window. Only the test observer uses
//! ScreenCaptureKit. It cannot supply pixels to the view.
use super::*;
use futures_channel::oneshot;
use gpui::{AsyncApp, Bounds, WindowBounds, WindowOptions, WindowingRequest};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::{CString, c_char, c_void};

unsafe extern "C" {
    fn parity_load_host(name: *const c_char, width: i32, height: i32)
    -> *mut objc2_app_kit::NSView;
    fn parity_record_window(
        view: *mut c_void,
        width: i32,
        height: i32,
        path: *const c_char,
        token: *mut c_void,
        done: extern "C" fn(*mut c_void, bool),
    );
}

extern "C" fn finished(token: *mut c_void, success: bool) {
    // SAFETY: Swift calls this once on completion or failure, transferring
    // ownership of the sender allocated in record back to Rust.
    let sender = unsafe { Box::from_raw(token.cast::<oneshot::Sender<bool>>()) };
    let _ = sender.send(success);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    App,
    Direct,
    Quartz,
    Layers,
    Host { plain: bool },
}

struct Hosted(gpui::NativeView);

impl Render for Hosted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.clone()
    }
}

async fn record(cx: &mut AsyncApp, sample: Sample, path: &Path, mode: Mode) -> Result<()> {
    let (width, height) = (sample.width, sample.height);
    let bounds = Bounds::new(
        point(px(100.), px(100.)),
        size(px(width as f32), px(height as f32)),
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        focus: false,
        show: false,
        titlebar: None,
        use_display_p3: false,
        ..Default::default()
    };
    let path = CString::new(path.as_os_str().as_encoded_bytes())?;
    let app_signal = mode == Mode::App && sample.scene.signal_input().is_some();
    let handle: gpui::AnyWindowHandle =
        if app_signal || matches!(mode, Mode::Host { .. } | Mode::Layers) {
            let view = if mode == Mode::Layers || app_signal {
                quartz::layers::view(sample, app_signal)?
            } else {
                let name = CString::new(sample.name)?;
                // SAFETY: The factory returns a retained NSHostingView from the test
                // bundle on the main thread. It is unattached until NativeView::new.
                unsafe {
                    objc2::rc::Retained::from_raw(parity_load_host(
                        name.as_ptr(),
                        width as i32,
                        height as i32,
                    ))
                }
                .context("missing view, run ./reference.sh --host")?
            };
            cx.open_window(options, move |window, cx| {
                // SAFETY: GPUI retains the live view for the attachment lifetime.
                let native = unsafe {
                    gpui::NativeView::new(std::ptr::NonNull::from(&*view).cast(), window, cx)
                }
                .expect("GPUI native views require macOS");
                cx.new(|_| Hosted(native))
            })
            .await?
            .into()
        } else if mode == Mode::App {
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| app::NullwaveApp::fixture(window, cx, sample))
            })
            .await?
            .into()
        } else {
            cx.open_window(options, move |_, cx| cx.new(|_| sample))
                .await?
                .into()
        };
    let (sender, receiver) = oneshot::channel::<bool>();
    handle.update(cx, |_, window, _| -> Result<()> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window)
            .map_err(|e| anyhow::anyhow!("AppKit handle: {e}"))?
            .as_raw()
        else {
            anyhow::bail!("an AppKit window is required");
        };
        // SAFETY: This runs on the main thread. The observer copies the
        // path and retains the window before returning. It owns the sender.
        unsafe {
            parity_record_window(
                handle.ns_view.as_ptr(),
                width as i32,
                height as i32,
                path.as_ptr(),
                Box::into_raw(Box::new(sender)).cast(),
                finished,
            );
        }
        Ok(())
    })??;
    let success = receiver.await?;
    handle.update(cx, |_, window, _| window.remove_window())?;
    ensure!(success, "{}: live capture failed", sample.name);
    Ok(())
}

async fn capture_all(cx: &mut AsyncApp, mode: Mode) -> Result<()> {
    ensure!(
        mode != Mode::Layers || !cfg!(feature = "swiftui-symbols"),
        "run --live-layers without swiftui-symbols"
    );
    let output = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        match std::env::var("PARITY_RECHECK").as_deref() {
            Ok("1") => "target/recheck-windows",
            Ok("0") | Err(std::env::VarError::NotPresent) => "target/windows",
            _ => anyhow::bail!("PARITY_RECHECK must be 0 or 1"),
        },
    );
    let filter = std::env::var("SAMPLE").ok();
    let mut checked = 0;
    let mut failures = 0;
    ensure!(
        mode != Mode::App || !cfg!(feature = "swiftui-symbols"),
        "use the Rust renderer for --live-app"
    );
    let suite = if mode == Mode::App {
        Suite::App
    } else if mode == Mode::Direct {
        Suite::Direct
    } else {
        Suite::All
    };
    let signals = COMPONENTS
        .iter()
        .copied()
        .filter(|s| mode == Mode::App && s.scene.signal_input().is_some())
        .map(|s| (s, 2));
    let fixtures = signals
        .chain(suite.fixtures())
        .chain((mode == Mode::App).then_some((crate::EDITOR_SAMPLE, 2)))
        .filter_map(|(sample, scale)| (scale == 2).then_some(sample));
    println!("fixture\tbackend\tdifferent\ttotal\tmax_delta");
    for sample in std::iter::once(EDGE_SAMPLE).chain(fixtures) {
        let name = format!("{}@2x", sample.name);
        let host = matches!(mode, Mode::Host { .. }) && sample.scene != Scene::Edges;
        if let Mode::Host { plain } = mode
            && host
            && (sample.scene == Scene::PlainDesktop) != plain
        {
            continue;
        }
        if sample.scene != Scene::Edges
            && let Some(filter) = &filter
            && !filter.split(',').any(|prefix| name.starts_with(prefix))
        {
            continue;
        }
        let render_mode = if sample.scene == Scene::Edges {
            Mode::Direct
        } else {
            mode
        };
        let backend = match render_mode {
            Mode::App => "app-gpui",
            Mode::Host { .. } => "swiftui-host-gpui",
            Mode::Layers => "layers-gpui",
            _ => sample.backend(),
        };
        let path = output.join(format!("{name}.{backend}.png"));
        record(cx, sample, &path, render_mode).await?;
        let dims = (sample.width * 2, sample.height * 2);
        let dir = output.clone();
        let (different, max) = cx
            .background_executor()
            .spawn(async move {
                let frame = read_pair(&dir, &name, backend, dims)?;
                let expected = reference(&dir, &name, dims)?;
                let (count, max, mask) = compare(&expected, &frame)?;
                mask.save(dir.join(format!("{name}.{backend}.diff.png")))?;
                println!("{name}\t{backend}\t{count}\t{}\t{max}", dims.0 * dims.1);
                Ok::<_, anyhow::Error>((count, max))
            })
            .await?;
        if sample.scene == Scene::Edges {
            ensure!(different == 0 && max == 0, "failed one-pixel border check");
            continue;
        }
        checked += 1;
        failures += usize::from(different != 0);
    }
    ensure!(checked != 0, "no matching fixtures");
    ensure!(
        failures == 0,
        "{failures}/{checked} live comparisons differ from Swift"
    );
    eprintln!("{checked} live comparisons with zero differing pixels");
    Ok(())
}

pub(super) fn run(mode: Mode) -> Result<()> {
    // On macOS this requests accessory activation (no Dock icon). The
    // platform still creates a real NSWindow and a CAMetalLayer.
    gpui_platform::application()
        .with_windowing(WindowingRequest::Headless)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                if let Err(error) = capture_all(cx, mode).await {
                    eprintln!("Error: {error:#}");
                    std::process::exit(1);
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    Ok(())
}
