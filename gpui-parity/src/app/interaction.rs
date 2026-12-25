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
    mouse_click(w, c, x, y, false, 1);
}

fn mouse_click(w: &mut Window, c: &mut App, x: f32, y: f32, command: bool, click_count: usize) {
    let position = point(px(x), px(y));
    let modifiers = gpui::Modifiers {
        platform: command,
        ..Default::default()
    };

    let events = [
        MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count,
            first_mouse: false,
        }
        .to_platform_input(),
        MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count,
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

// Run on the main thread via --parity --file-clicks. The server is disabled
// so the modifier test is deterministic and never accesses a user's projects.
pub(crate) fn file_clicks() -> Result<()> {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let sample = *crate::STATES
        .iter()
        .find(|s| s.name == "desktop-files-code")
        .unwrap();
    let window = cx.open_window(size(px(1340.), px(824.)), |w, c| {
        c.new(|cx| {
            let mut a = NullwaveApp::fixture(w, cx, sample);
            a.language_server = lsp::Controller::new([false; 3]);
            a.typography = Default::default();
            a.sidebar = true;
            a
        })
    })?;
    let handle = window.into();
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    cx.run_until_parked();
    cx.update_window(handle, |_, w, c| w.draw(c).clear(c))?;
    cx.update_window(handle, |_, w, c| click(w, c, 651., 148.))?;
    cx.capture_screenshot(handle)?
        .save(output.join("file-caret.png"))?;
    cx.update(|c| {
        window.update(c, |a, _, _| {
            let b = &a.projects[0].browser;
            ensure!(
                b.line == Some(2) && b.column.is_some_and(|x| x > 1),
                "click got {:?}:{:?}",
                b.line,
                b.column
            );
            Ok::<_, anyhow::Error>(())
        })
    })??;
    cx.update_window(handle, |_, w, c| mouse_click(w, c, 651., 148., true, 1))?;
    cx.update(|c| {
        window.update(c, |a, _, cx| {
            ensure!(
                a.notice.contains("启用语言服务器"),
                "command click did not attempt a definition lookup: {}",
                a.notice
            );
            a.notice.clear();
            let browser = &mut a.projects[0].browser;
            let source = browser.document.as_ref().unwrap().text.repeat(15);
            let doc = Document::new("main.rs".into(), false, source);
            browser.wrapped = Some(gpui::ListState::new(
                doc.starts.len(),
                gpui::ListAlignment::Top,
                px(100.),
            ));
            browser.document = Some(Arc::new(doc));
            let locations = [(2, 8), (8, 20)]
                .into_iter()
                .map(|(line, character)| lsp::Definition {
                    path: "main.rs".into(),
                    line,
                    character,
                    end_line: line,
                    end_character: character + 5,
                })
                .collect();
            a.projects[0].browser.reference_peek =
                Some(file_actions::ReferencePeek::results(locations));
            a.select_reference(0, cx);
            Ok::<_, anyhow::Error>(())
        })
    })??;
    cx.update_window(handle, |_, w, c| w.draw(c).clear(c))?;
    cx.update_window(handle, |_, w, c| click(w, c, 1160., 530.))?;
    cx.capture_screenshot(handle)?
        .save(output.join("file-references.png"))?;
    cx.update(|c| {
        window.update(c, |a, _, _| {
            let b = &a.projects[0].browser;
            ensure!(
                b.reference_peek
                    .as_ref()
                    .is_some_and(|p| p.selected == 1 && p.preview.is_some())
                    && b.line == Some(2),
                "single click must preview the second location"
            );
            Ok::<_, anyhow::Error>(())
        })
    })??;
    cx.update_window(handle, |_, w, c| {
        w.dispatch_event(
            gpui::ScrollEvent {
                position: point(px(780.), px(584.)),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-230.))),
                ..Default::default()
            }
            .to_platform_input(),
            c,
        );
        w.draw(c).clear(c);
    })?;
    cx.update(|c| {
        window.update(c, |a, _, _| {
            let peek = a.projects[0].browser.reference_peek.as_ref().unwrap();
            ensure!(
                peek.selected == 1
                    && peek.code_scroll.0.borrow().base_handle.offset().y < px(0.)
                    && peek.scroll.0.borrow().base_handle.offset().y == px(0.),
                "code preview did not scroll independently"
            );
            Ok::<_, anyhow::Error>(())
        })
    })??;
    cx.update_window(handle, |_, w, c| mouse_click(w, c, 1160., 530., false, 2))?;
    cx.update(|c| {
        window.update(c, |a, _, _| {
            let b = &a.projects[0].browser;
            ensure!(
                b.reference_peek.is_none() && (b.line, b.column) == (Some(8), Some(20)),
                "double click must jump to the reference"
            );
            Ok::<_, anyhow::Error>(())
        })
    })??;
    println!("Source click, Command-click, preview, scroll and double-click passed");
    Ok(())
}

// Native views cannot be exercised by GPUI's offscreen test renderer.
pub(crate) fn native_files() -> Result<()> {
    gpui_platform::application()
        .with_windowing(gpui::WindowingRequest::Headless)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let window = cx
                    .open_window(
                        WindowOptions {
                            show: false,
                            focus: false,
                            ..Default::default()
                        },
                        |w, c| {
                            c.new(|cx| {
                                let sample = *crate::STATES
                                    .iter()
                                    .find(|s| s.name == "desktop-files-code")
                                    .unwrap();
                                NullwaveApp::fixture(w, cx, sample)
                            })
                        },
                    )
                    .await
                    .unwrap();
                let handle: gpui::AnyWindowHandle = window.into();
                handle.update(cx, |_, w, c| w.draw(c).clear(c)).unwrap();
                window
                    .update(cx, |a, w, cx| {
                        let b = &a.projects[0].browser;
                        let editor = b
                            .editor
                            .as_ref()
                            .expect("source preview must mount the text view");
                        assert!(!editor.editable());
                        let source = editor.value();
                        assert!(source.contains("pub fn title"));
                        editor.select(16, 5);
                        editor.replace("should be blocked");
                        assert_eq!(editor.value(), source);
                        assert!(!b.dirty());
                        let actions = editor.actions();
                        a.edit_document(w, cx);
                        let editor = a.projects[0].browser.editor.as_ref().unwrap();
                        assert!(editor.editable() && editor.actions().same_channel(&actions));
                        assert_eq!(editor.selection_location(), 16);
                        a.exit_editor(w, cx);
                        let editor = a.projects[0].browser.editor.as_ref().unwrap();
                        assert!(!editor.editable() && editor.actions().same_channel(&actions));
                        assert_eq!(editor.selection_location(), 16);
                        let b = &mut a.projects[0].browser;
                        b.editor = None;
                        b.seed_document("desktop-files-markdown");
                        a.edit_document(w, cx);
                        let editor = a.projects[0].browser.editor.as_ref().unwrap();
                        assert!(editor.editable());
                        editor.replace("test");
                        assert!(a.projects[0].browser.dirty());
                        let b = &mut a.projects[0].browser;
                        b.editor = None;
                        b.document = Some(Arc::new(Document::new(
                            "/library/main.rs".into(),
                            false,
                            source,
                        )));
                        cx.notify();
                    })
                    .unwrap();
                handle.update(cx, |_, w, c| w.draw(c).clear(c)).unwrap();
                window
                    .update(cx, |a, w, cx| {
                        a.edit_document(w, cx);
                        let editor = a.projects[0]
                            .browser
                            .editor
                            .as_ref()
                            .expect("library preview");
                        assert!(!editor.editable());
                        w.remove_window();
                    })
                    .unwrap();
                println!("Read-only selection, editing, Markdown and library preview passed");
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    Ok(())
}

fn drag(w: &mut Window, c: &mut App, from: (f32, f32), to: (f32, f32)) {
    let pos = |(x, y)| point(px(x), px(y));
    w.dispatch_event(
        MouseDownEvent {
            position: pos(from),
            button: MouseButton::Left,
            click_count: 1,
            modifiers: Default::default(),
            first_mouse: false,
        }
        .to_platform_input(),
        c,
    );
    for p in [(from.0 + 8., from.1), to] {
        w.dispatch_event(
            gpui::MouseMoveEvent {
                position: pos(p),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            c,
        );
        w.draw(c).clear(c);
    }
    w.dispatch_event(
        MouseUpEvent {
            position: pos(to),
            button: MouseButton::Left,
            click_count: 1,
            modifiers: Default::default(),
        }
        .to_platform_input(),
        c,
    );
    w.draw(c).clear(c);
}

pub(crate) fn session_clicks() -> Result<()> {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let window = cx.open_window(size(px(1340.), px(824.)), fixture)?;
    let handle = window.into();
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    cx.update(|c| {
        window.update(c, |a, _, cx| {
            let p = &mut a.projects[0];
            for (id, title) in [("two", "检查 Markdown 表格"), ("three", "文件预览体验")]
            {
                p.history.push(History {
                    id: id.into(),
                    title: title.into(),
                    ..Default::default()
                });
            }
            cx.notify();
        })
    })?;
    cx.run_until_parked();
    cx.update_window(handle, |_, w, c| {
        w.draw(c).clear(c);
        w.dispatch_event(
            MouseDownEvent {
                position: point(px(110.), px(421.)),
                button: MouseButton::Right,
                click_count: 1,
                modifiers: Default::default(),
                first_mouse: false,
            }
            .to_platform_input(),
            c,
        );
        w.draw(c).clear(c);
        click(w, c, 173., 474.);
    })?;
    cx.update(|c| {
        window.update(c, |a, _, cx| {
            ensure!(
                a.panel == Some(Panel::Rename)
                    && a.session_menu.naming == session_actions::Naming::NewGroup,
                "new group menu did not open"
            );
            a.session_menu.name = "工作台优化".into();
            cx.notify();
            Ok::<_, anyhow::Error>(())
        })
    })??;
    cx.update_window(handle, |_, w, c| {
        w.draw(c).clear(c);
        click(w, c, 796., 443.);
    })?;
    cx.capture_screenshot(handle)?
        .save(output.join("group-create.png"))?;
    cx.update(|c| {
        window.update(c, |a, _, _| {
            ensure!(
                a.projects[0].retained.gpui_session_groups.len() == 1,
                "group not created"
            );
            Ok::<_, anyhow::Error>(())
        })
    })??;
    cx.update_window(handle, |_, w, c| drag(w, c, (108., 503.), (100., 420.)))?;
    cx.capture_screenshot(handle)?
        .save(output.join("group-drop.png"))?;
    for collapsed in [false, true, false] {
        cx.update(|c| {
            window.update(c, |a, _, _| {
                let g = &a.projects[0].retained.gpui_session_groups[0];
                ensure!(
                    g.members == ["fixture-thread", "two"] && g.collapsed == collapsed,
                    "unexpected group {:?} collapsed {}",
                    g.members,
                    g.collapsed
                );
                Ok::<_, anyhow::Error>(())
            })
        })??;
        cx.update_window(handle, |_, w, c| click(w, c, 100., 419.))?;
    }
    println!("New group, drag, collapse and expand passed");
    Ok(())
}

pub(crate) fn selection_clicks() -> Result<()> {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let window = cx.open_window(size(px(1340.), px(824.)), fixture)?;
    let handle = window.into();
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    cx.run_until_parked();
    cx.update_window(handle, |_, w, c| w.draw(c).clear(c))?;
    let copy = |w: &mut Window, c: &mut App| {
        w.dispatch_event(
            gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse("cmd-c").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            c,
        );
        c.read_from_clipboard().and_then(|item| item.text())
    };
    for (from, to, expected) in [
        ((308., 136.), (398., 136.), "整理项目文"),
        ((411., 86.), (338., 86.), "项目文档"),
        ((338., 86.), (345., 136.), "项目文档\n\n已整理"),
    ] {
        let copied = cx.update_window(handle, |_, w, c| {
            drag(w, c, from, to);
            copy(w, c)
        })?;
        ensure!(
            copied.as_deref() == Some(expected),
            "expected {expected:?}, got {copied:?}"
        );
    }
    cx.capture_screenshot(handle)?
        .save(output.join("selection.png"))?;
    cx.update_window(handle, |_, w, c| {
        click(w, c, 612., 336.);
        c.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
        assert_eq!(copy(w, c).as_deref(), Some("unchanged"));
    })?;
    cx.update(|c| window.update(c, |a,_,cx| {
        let chat = a.chat_mut().unwrap();
        let markdown = "**标题** 与 [链接](https://example.org)\n\n| 栏目 | 结果 |\n| --- | ---: |\n| 表格 | 选择 |\n\n~~~rust\nlet value = 42;\n~~~";
        chat.handle(chat::Event::Text("Codex".into(), markdown.into()));
        let op = json!({"type":"commandExecution","id":"1","command":"cargo test","status":"completed","aggregatedOutput":"first line\nsecond line"});
        chat.handle(chat::Event::Work(chat::Operation::parse(&op, "t", false).unwrap()));
        chat.expanded.insert(3);
        cx.notify();
    }))?;
    cx.update_window(handle, |_, w, c| w.draw(c).clear(c))?;
    cx.capture_screenshot(handle)?
        .save(output.join("selection-rich.png"))?;
    println!("Partial, reverse and cross-message text selection copied");
    Ok(())
}
