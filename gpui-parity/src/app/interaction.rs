//! Exercise the same GPUI handlers as a mouse click, including a newly drawn
//! frame, without reading or writing the user's workspace.
use super::*;
use gpui::{HeadlessAppContext, InputEvent, MouseDownEvent, MouseUpEvent, point, size};
use std::time::Instant;

pub(crate) fn benchmark() -> Result<()> {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let window = cx.open_window(size(px(1340.), px(824.)), fixture)?;
    let handle = window.into();
    cx.simulate_window_scale_factor_change(handle, 2.);
    cx.run_until_parked();
    cx.update_window(handle, |_, w, c| w.draw(c).clear(c))?;
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    for (i, (name, x, y, panel)) in steps().enumerate() {
        let start = Instant::now();
        cx.update_window(handle, |_, w, c| click(w, c, x, y))?;
        let elapsed = start.elapsed();
        let matched = cx.update(|app| window.read(app).map(|root| root.panel == panel))?;
        anyhow::ensure!(matched, "click did not reach {}", name);
        println!("{}\t{:.2} ms", name, elapsed.as_secs_f64() * 1000.);
        if i < STEPS.len() && panel.is_some() {
            cx.capture_screenshot(handle)?
                .save(output.join(format!("click-{}.png", name)))?;
        }
    }
    Ok(())
}

fn fixture(w: &mut Window, cx: &mut App) -> gpui::Entity<NullwaveApp> {
    let sample = crate::STATES
        .iter()
        .find(|s| s.name == "desktop-chat-filled")
        .copied()
        .unwrap();

    cx.new(|cx| {
            let mut app=NullwaveApp::fixture(w,cx,sample);
            if std::env::var_os("MANY_SESSIONS").is_some() {
                let p=&mut app.projects[0];
                for i in 0..250 {
                    p.history.push(History{
                        id: format!("old-{i}"),
                        title: format!("第 {i} 条记录 · 核对很长的会话标题与右侧更新时间"),
                        metadata: [("updatedAt".into(), json!(640000000))].into_iter().collect(),
                    });
                }
                p.retained.sidebar_order=Some(p.sidebar_order());
            }
            if std::env::var_os("LONG_CHAT").is_some() {
                let chat=app.projects[0].chat_mut().unwrap();
                for i in 1..=149 {
                    chat.handle(chat::Event::Text("你".into(), format!("检查第 {i} 项变更")));
                    chat.handle(chat::Event::Text("Codex".into(), format!("已检查 **第 {i} 项**。\n\n- 保留原始会话顺序\n- 更新列表中的状态和文件引用\n\n请核对 `src/app.rs` 的细节。")));
                }
            }
            if std::env::var_os("LONG_MARKDOWN").is_some() {
                let chat=app.projects[0].chat_mut().unwrap();
                let line = "一段超过十六 MiB 的 Markdown 行，用于验证 GPUI 工作台的滚动、换行和尾部渲染。\n";
                let source = format!("# 长消息渲染\n\n{}", line.repeat((17 * 1024 * 1024) / line.len() + 1));
                chat.handle(chat::Event::Text("Codex".into(), source));
            }
            app
        })
}

const STEPS: &[(&str, f32, f32, Option<Panel>)] = &[
    ("overview", 64., 89., Some(Panel::Overview)),
    ("close-overview", 22., 395., None),
    ("resources", 1024., 22., Some(Panel::Resources)),
    ("close-resources", 22., 395., None),
    ("usage", 180., 89., Some(Panel::Usage)),
    ("close-usage", 22., 395., None),
    ("room", 122., 164., Some(Panel::Room)),
    ("close-room", 22., 395., None),
    ("scheduled", 60., 762., Some(Panel::Scheduled)),
    ("close-scheduled", 22., 395., None),
    ("archive", 185., 762., Some(Panel::Archive)),
    ("close-archive", 22., 395., None),
    ("session-usage", 670., 22., Some(Panel::SessionUsage)),
    ("close-session-usage", 22., 395., None),
];
fn steps() -> impl Iterator<Item = (&'static str, f32, f32, Option<Panel>)> {
    STEPS.iter().copied().cycle().take(STEPS.len() * 5)
}

fn click(w: &mut Window, c: &mut App, x: f32, y: f32) {
    let position = point(px(x), px(y));

    let events = [
        MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
        }
        .to_platform_input(),
    ];
    for event in events {
        w.dispatch_event(event, c);
    }
    w.draw(c).clear(c);
}

// Exercise the actual NSWindow and CAMetalLayer path without activating the
// app or opening the user's projects. Elapsed time ends at GPUI scene creation.
pub(crate) fn native_benchmark() -> Result<()> {
    gpui_platform::application()
        .with_windowing(gpui::WindowingRequest::Headless)
        .run(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(50.), px(50.)),
                    size(px(1340.), px(824.)),
                ))),
                show: false,
                focus: false,
                titlebar: None,
                use_display_p3: false,
                ..Default::default()
            };
            cx.spawn(async move |cx| {
                let window = cx
                    .open_window(options, fixture)
                    .await
                    .expect("open isolated NSWindow");
                let handle: gpui::AnyWindowHandle = window.into();
                handle
                    .update(cx, |_, w, c| {
                        println!("NSWindow {:?} @{}x", w.viewport_size(), w.scale_factor());
                        w.draw(c).clear(c);
                    })
                    .unwrap();
                for (name, x, y, panel) in steps() {
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                    let start = Instant::now();
                    handle.update(cx, |_, w, c| click(w, c, x, y)).unwrap();
                    let elapsed = start.elapsed();
                    let matched = window.read_with(cx, |root, _| root.panel == panel).unwrap();
                    assert!(matched, "click did not reach {name}");
                    println!("{name}\t{:.2} ms", elapsed.as_secs_f64() * 1000.);
                }
                handle.update(cx, |_, w, _| w.remove_window()).unwrap();
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    Ok(())
}
