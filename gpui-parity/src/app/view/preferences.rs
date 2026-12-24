use super::*;

pub(super) fn switch(on: bool) -> Div {
    let track = if on { theme_success() } else { theme_edge() };
    let thumb = if theme_palette().light {
        theme_raised()
    } else {
        0xffffff
    };
    row()
        .flex_none()
        .w(px(42.))
        .h(px(20.))
        .rounded_full()
        .px(px(2.))
        .bg(rgb(track))
        .border_1()
        .border_color(if on {
            theme_tint(track, 235)
        } else {
            theme_tint(theme_muted(), 110)
        })
        .when(on, |d| d.justify_end())
        .child(div().w(px(25.)).h(px(16.)).rounded_full().bg(rgb(thumb)))
}
pub(super) fn heading(name: &'static str, detail: &'static str) -> Div {
    col()
        .gap(px(4.))
        .flex_none()
        .child(
            label(name, 14., theme_text())
                .font_weight(Weight::SEMIBOLD)
                .line_height(px(17.)),
        )
        .child(label(detail, 10., theme_muted()).line_height(px(12.)))
}
pub(super) fn caption(name: &'static str, detail: &'static str) -> Div {
    col()
        .flex_1()
        .gap(px(3.))
        .child(label(name, 12., theme_text()).font_weight(Weight::MEDIUM))
        .child(label(detail, 10., theme_muted()).line_height(px(12.)))
}
pub(super) fn surface_color() -> gpui::Rgba {
    surface_ink(theme_raised(), 0.84)
}
pub(super) fn surface_ink(ink: u32, opacity: f32) -> gpui::Rgba {
    let alpha = (opacity * 255.).round();
    // Match the 8-bit premultiplied sRGB channels of the macOS surface.
    let [_, r, g, b] = ink
        .to_be_bytes()
        .map(|v| (v as f32 * opacity).round() / alpha);
    gpui::Rgba {
        r,
        g,
        b,
        a: alpha / 255.,
    }
}
fn surface() -> Div {
    col()
        .w_full()
        .flex_none()
        .gap(px(15.))
        .p(px(18.))
        .rounded(px(18.))
        .bg(surface_color())
        .border_1()
        .border_color(rgba((theme_edge() << 8) | 184))
}
fn toggle(
    id: &'static str,
    name: &'static str,
    detail: &'static str,
    on: bool,
    cx: &Context<NullwaveApp>,
    f: impl Fn(&mut NullwaveApp, &mut Context<NullwaveApp>) + 'static,
) -> Stateful<Div> {
    action(id, name, cx, move |a, _, cx| f(a, cx))
        .w_full()
        .h(px(31.))
        .justify_between()
        .child(caption(name, detail))
        .child(switch(on))
}
pub(super) fn picker_label(text: impl Into<gpui::SharedString>, width: f32) -> Div {
    row()
        .w(px(width))
        .h(px(24.))
        .rounded(px(6.))
        .bg(theme_highlight(46))
        .px(px(10.))
        .justify_between()
        .child(label(text, 12., theme_text()))
        .child(
            col()
                .child(label("⌃", 10., theme_text()).line_height(px(6.)))
                .child(label("⌄", 10., theme_text()).line_height(px(7.))),
        )
}
fn stepper(
    title: &'static str,
    value: String,
    cx: &Context<NullwaveApp>,
    change: fn(&mut NullwaveApp, f32),
) -> Div {
    let mut buttons = col()
        .w(px(20.))
        .h(px(24.))
        .bg(theme_highlight(26))
        .rounded(px(6.));
    for (delta, glyph) in [(1., "⌃"), (-1., "⌄")] {
        buttons = buttons.child(
            action(
                format!("{title}{glyph}"),
                format!("{}{title}", if delta > 0. { "增大" } else { "减小" }),
                cx,
                move |app, _, _| change(app, delta),
            )
            .w_full()
            .h(px(12.))
            .child(label(glyph, 13., theme_text()).line_height(px(12.))),
        );
    }
    row()
        .gap(px(9.))
        .child(
            label(title, 11., theme_text())
                .font_weight(Weight::MEDIUM)
                .flex_1(),
        )
        .child(label(value, 13., theme_text()))
        .child(buttons)
}
fn slider(name: &'static str, current: f32, tracking: bool, cx: &Context<NullwaveApp>) -> Div {
    let (min, span, step) = if tracking {
        (-0.5, 2.5, 0.1)
    } else {
        (0., 1., 0.05)
    };
    let fraction = (current - min) / span;
    let bounds = std::rc::Rc::new(std::cell::Cell::new((0f32, 0f32)));
    let geo = bounds.clone();
    let change = move |a: &mut NullwaveApp, x: f32, cx: &mut Context<NullwaveApp>| {
        let (left, width) = bounds.get();
        let pos = ((x - left) / width.max(1.)).clamp(0., 1.);
        let v = ((min + span * pos) / step).round() * step;
        if tracking {
            a.typography.tracking = v;
            store::set_number("oneFontTracking", v);
        } else {
            a.typography.weight = v;
            store::set_number("oneFontWeight", v);
        }
        cx.notify();
    };
    let drag = change.clone();
    let bar = row()
        .id(name)
        .relative()
        .flex_1()
        .h(px(22.))
        .cursor_pointer()
        .child(
            gpui::canvas(
                move |b, _, _| geo.set((b.origin.x.into(), b.size.width.into())),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .w_full()
                .rounded_full()
                .h(px(4.))
                .bg(rgb(theme_edge()))
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .bg(rgb(theme_accent()))
                        .w(gpui::relative(fraction)),
                ),
        )
        .child(
            div()
                .absolute()
                .left(gpui::relative(fraction))
                .ml(px(-7.))
                .size(px(14.))
                .rounded_full()
                .bg(rgb(if theme_palette().light {
                    theme_raised()
                } else {
                    0xffffff
                })),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |a, e: &gpui::MouseDownEvent, _, cx| {
                change(a, e.position.x.into(), cx)
            }),
        )
        .on_mouse_move(cx.listener(move |a, e: &gpui::MouseMoveEvent, _, cx| {
            if e.dragging() {
                drag(a, e.position.x.into(), cx);
            }
        }));
    let value = if tracking {
        format!("{current:+.1}")
    } else {
        format!("{current:.2}")
    };
    row()
        .gap(px(12.))
        .child(label(name, 11., theme_text()).w(px(42.)))
        .child(bar)
        .child(
            label(value, 10., theme_muted())
                .font_family(MONO)
                .w(px(55.))
                .text_right(),
        )
}
impl NullwaveApp {
    pub(super) fn agent_actions(&self, index: usize, versions: bool, cx: &Context<Self>) -> Div {
        let id = TOOLS[index].0;
        let key = format!("nullwave.agent.path.{id}");
        let mut menu = col()
            .w(px(if versions { 430. } else { 192. }))
            .p(px(6.))
            .gap(px(3.))
            .rounded(px(10.))
            .shadow_lg()
            .border_1()
            .border_color(rgb(theme_edge()))
            .bg(rgb(theme_raised()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if versions {
            for (i, row) in self
                .agent_installations
                .iter()
                .filter(|r| r.id == id)
                .enumerate()
            {
                let Some(path) = row.path.clone() else {
                    continue;
                };
                let checked = if self.tools[index].as_ref() == Some(&path) {
                    "✓"
                } else {
                    "  "
                };
                let title = format!(
                    "{checked}  {}  ·  {}",
                    row.version.as_deref().unwrap_or("版本未知"),
                    path.display()
                );
                menu = menu.child(
                    action(
                        ("agent-path-option", i),
                        title.clone(),
                        cx,
                        move |a, _, _| {
                            if a.agent_installations
                                .iter()
                                .any(|r| r.id == id && r.path.as_ref() == Some(&path))
                            {
                                a.tools[index] = Some(path.clone());
                                store::set_string(
                                    &format!("nullwave.agent.path.{id}"),
                                    &path.to_string_lossy(),
                                );
                            }
                            a.agent_menu = None;
                        },
                    )
                    .justify_start()
                    .px(px(8.))
                    .h(px(26.))
                    .child(label(title, 12., theme_text())),
                );
            }
            menu = menu.child(div().h(px(1.)).w_full().bg(rgb(theme_edge())));
        }
        menu = menu.child(
            chip("添加指定路径…", cx, move |a, _, cx| {
                a.agent_menu = None;
                a.choose_agent_path(id, cx)
            })
            .justify_start(),
        );
        if !versions && self.tools[index].is_some() {
            if matches!(id, "codex" | "claude") {
                menu = menu.child(
                    chip("检查版本更新", cx, |a, _, cx| {
                        a.agent_menu = None;
                        a.refresh_agents(cx)
                    })
                    .justify_start(),
                );
            }
            if store::string(&key).is_some() {
                menu = menu.child(
                    chip("自动检测安装", cx, move |a, _, cx| {
                        a.agent_menu = None;
                        objc2_foundation::NSUserDefaults::standardUserDefaults()
                            .removeObjectForKey(&NSString::from_str(&key));
                        a.rescan_agents(cx)
                    })
                    .justify_start(),
                );
            }
        }
        let y = (230. + (index - if index > 2 { 1 } else { 0 }) as f32 * 52.).min(if versions {
            350.
        } else {
            530.
        });
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|a, _, _, cx| {
                    a.agent_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(y))
                    .right(px(if versions { 237. } else { 57. }))
                    .child(menu),
            )
    }
    fn font_picker(&self, cx: &Context<Self>) -> Div {
        let query = self.typography.query.trim().to_lowercase();
        let mut list = col()
            .id(("font-options", query.len()))
            .overflow_y_scroll()
            .flex_1();
        let mut found = false;
        for (i, family) in std::iter::once("")
            .chain(self.typography.families.iter().map(String::as_str))
            .enumerate()
        {
            if !family.to_lowercase().contains(&query) {
                continue;
            }
            found = true;
            let text = if family.is_empty() {
                "系统默认（等宽）"
            } else {
                family
            }
            .to_owned();
            let selected = family == self.typography.family;
            let family = family.to_owned();
            list = list.child(
                action(("font", i), text.clone(), cx, move |a, _, _| {
                    a.typography.family = family.clone();
                    store::set_string("oneFontFamily", &family);
                    a.typography.picking = false;
                    a.focus(Field::None);
                })
                .flex_none()
                .h(px(25.))
                .px(px(6.))
                .justify_between()
                .child(label(text, 12., theme_text()))
                .when(selected, |d| d.child(label("✓", 11., theme_accent()))),
            );
        }
        if !found {
            list = list.child(label("没有匹配的已安装字体", 11., theme_muted()));
        }
        col()
            .occlude()
            .w(px(300.))
            .h(px(304.))
            .p(px(12.))
            .gap(px(8.))
            .rounded(px(14.))
            .shadow_lg()
            .border_1()
            .border_color(rgb(theme_edge()))
            .bg(rgb(theme_raised()))
            .child(
                row()
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .bg(rgb(theme_base()))
                    .child(self.input(Field::FontSearch, "搜索已安装字体", cx)),
            )
            .child(list)
            .on_mouse_down_out(cx.listener(|a, _, _, cx| {
                a.typography.picking = false;
                a.focus(Field::None);
                cx.notify();
            }))
    }
    fn typography_options(&self, cx: &Context<Self>) -> Div {
        let t = &self.typography;
        let family = if t.family.is_empty() {
            "系统默认（等宽）"
        } else {
            &t.family
        }
        .to_owned();
        let mut select = row()
            .relative()
            .justify_between()
            .child(label("字体", 11., theme_text()).font_weight(Weight::MEDIUM))
            .child(
                action("font-family", "选择字体", cx, |a, _, cx| {
                    let t = &mut a.typography;
                    t.query.clear();
                    t.picking = true;
                    if t.families.is_empty() {
                        t.families = cx.text_system().all_font_names();
                        t.families.retain(|s| !s.starts_with('.') && !s.is_empty());
                        t.families.sort_unstable();
                        t.families.dedup();
                    }
                    a.focus(Field::FontSearch);
                })
                .h(px(20.))
                .px(px(10.))
                .gap(px(7.))
                .rounded(px(5.))
                .bg(theme_highlight(46))
                .child(label(family, 11., theme_text()))
                .child(label("⌄", 10., theme_text())),
            );
        if t.picking {
            select = select.child(gpui::deferred(
                div()
                    .absolute()
                    .right_0()
                    .bottom(px(24.))
                    .child(self.font_picker(cx)),
            ));
        }
        let size = stepper("字号", format!("{:.0} pt", self.font_size), cx, |a, d| {
            a.font_size = (a.font_size + d).clamp(10., 26.);
            store::set_number("oneFontSize", a.font_size);
        });
        let mut preview = col()
            .p(px(13.))
            .rounded(px(13.))
            .bg(rgb(theme_base()))
            .border_1()
            .border_color(rgb(theme_edge()))
            .font_family(t.family())
            .font_weight(t.font_weight())
            .text_size(px(self.font_size))
            .line_height(px(t.line(self.font_size)));
        for sample in ["Codex › 你好，世界", "Claude › 字 A1  中  B2"] {
            preview = preview.child(
                row().h(px(t.line(self.font_size))).children(
                    sample
                        .chars()
                        .map(|ch| div().mr(px(t.tracking)).child(ch.to_string())),
                ),
            );
        }
        let mut options = col()
            .gap(px(13.))
            .child(select)
            .child(size)
            .child(preview)
            .child(
                action("font-advanced", "高级排版", cx, |a, _, _| {
                    a.typography.advanced = !a.typography.advanced
                })
                .justify_start()
                .gap(px(7.))
                .child(label(
                    if t.advanced { "⌄" } else { "›" },
                    12.,
                    theme_accent(),
                ))
                .child(label("高级排版", 11., theme_text())),
            );
        if t.advanced {
            options = options
                .child(stepper(
                    "行高",
                    format!("{:.2}×", t.height),
                    cx,
                    |a, d| {
                        a.typography.height =
                            ((a.typography.height * 20.).round() + d).clamp(20., 40.) / 20.;
                        store::set_number("oneLineHeight", a.typography.height);
                    },
                ))
                .child(slider("字重", t.weight, false, cx))
                .child(slider("字间距", t.tracking, true, cx))
                .child(
                    row().justify_end().child(
                        chip("恢复字体默认值", cx, |a, _, _| a.reset_typography())
                            .bg(rgb(theme_edge())),
                    ),
                );
        }
        options
    }
    pub(super) fn workspace_options(&self, cx: &Context<Self>) -> Div {
        let path = store::data_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "未配置".into());
        let data=surface().child(heading("应用数据目录","工作区会话、归档与定时任务会保存在这里"))
            .child(row().gap(px(12.)).h(px(20.)).child(label(path,10.,theme_muted()).font_family(MONO).flex_1())
                .child(action("change-directory","更改应用数据目录",cx,|app,_,cx|app.choose_data_directory(cx)).bg(theme_highlight(46)).h(px(20.)).px(px(10.)).child(label(if self.data_dir_migrating{"正在迁移…"}else{"更改目录"},11.,theme_text()))))
            .child(label("更改时会迁移工作区、归档、定时任务和任务协作室数据库。偏好设置与 Codex 自身数据保持在原位置。",10.,theme_muted()));
        let recovery = surface()
            .child(heading(
                "工作区恢复",
                "重新打开 Nullwave 时恢复最近的项目和会话",
            ))
            .child(toggle(
                "restore",
                "启动时恢复工作区",
                "恢复项目、会话和终端标签",
                self.restore,
                cx,
                |app, _| {
                    app.restore = !app.restore;
                    store::set_flag("oneRestore", app.restore);
                    store::set_flag("gpui.restore", app.restore);
                },
            ));
        let editor = surface()
            .child(heading("编辑器", "文件预览和编辑行为"))
            .child(toggle(
                "word-wrap",
                "文件自动换行",
                "按窗口宽度折行显示",
                self.word_wrap,
                cx,
                |app, _| {
                    app.toggle_wrap();
                },
            ))
            .child(div().h(px(1.)).bg(rgba((theme_edge() << 8) | 140)))
            .child(
                row()
                    .h(px(31.))
                    .child(caption("缩进宽度", "新建缩进使用的空格数"))
                    .child(
                        action("tab-width", "缩进宽度", cx, |a, w, cx| {
                            let sizes = [2, 4, 8];
                            a.popup_options(
                                w,
                                cx,
                                sizes.iter().position(|s| *s == a.tab_size).unwrap_or(1),
                                sizes.iter().map(|n| format!("{n} 空格")).collect(),
                                move |app, i, _| {
                                    app.tab_size = sizes[i];
                                    store::set_integer("nullwave.editorTabSize", sizes[i]);
                                },
                            );
                        })
                        .child(picker_label(format!("{} 空格", self.tab_size), 85.))
                        .mr(px(7.)),
                    ),
            );
        let font = surface()
            .child(heading("终端字体", "调整终端与会话文本的阅读体验"))
            .child(self.typography_options(cx));
        let network = store::flag("showMenuBarNetworkSpeed", true);
        let menu = surface()
            .child(heading("菜单栏", "快速查看工作台的系统资源"))
            .child(toggle(
                "show-menu-status",
                "显示 CPU、内存和网速",
                "在 macOS 菜单栏显示资源状态",
                network,
                cx,
                move |a, cx| {
                    if !a.isolated {
                        a.set_menu_status(!network, cx);
                        store::set_flag("showMenuBarNetworkSpeed", !network);
                    }
                },
            ));
        col()
            .flex_none()
            .gap(px(15.))
            .child(data)
            .child(recovery)
            .child(editor)
            .child(font)
            .child(menu)
    }
}
