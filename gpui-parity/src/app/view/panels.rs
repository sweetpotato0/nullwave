use super::preferences::{caption, heading, picker_label, switch};
use super::*;

use crate::quartz::dial::{self, selection};
fn wheel_position(w: f32, h: f32, point: Option<(f32, f32)>) -> (f32, f32) {
    let (x, y) = point.unwrap_or((w / 2., h / 2.));
    let left = if w < 330. {
        (w - 310.) / 2.
    } else {
        (x - 155.).clamp(10., w - 320.)
    };
    let top = if h < 364. {
        (h - 344.) / 2.
    } else {
        (y - 155.).clamp(10., h - 354.)
    };
    (left, top)
}
fn entry(name: impl Into<gpui::SharedString>, info: impl Into<gpui::SharedString>) -> Div {
    col()
        .flex_none()
        .w_full()
        .p(px(10.))
        .gap(px(4.))
        .rounded(px(6.))
        .bg(rgb(theme_raised()))
        .child(label(name, 13., theme_text()).font_weight(Weight::MEDIUM))
        .child(label(info, 11., theme_muted()))
}
fn input_box(
    app: &NullwaveApp,
    field: Field,
    placeholder: &'static str,
    height: f32,
    cx: &Context<NullwaveApp>,
) -> Div {
    div()
        .w_full()
        .h(px(height))
        .px(px(9.))
        .py(px(7.))
        .rounded(px(8.))
        .bg(rgb(theme_base()))
        .border_1()
        .border_color(rgb(if app.field == field {
            theme_accent()
        } else {
            theme_edge()
        }))
        .child(app.input(field, placeholder, cx))
}
fn permission_ink(status: SystemPermissionStatus) -> u32 {
    match status {
        SystemPermissionStatus::Allowed => 0x6ee7b7,
        SystemPermissionStatus::Needed => AMBER,
        _ => theme_muted(),
    }
}
fn system_permission_row(
    title: &'static str,
    detail: &'static str,
    symbol: impl IntoElement,
    status: SystemPermissionStatus,
    action_title: &'static str,
    permission: SystemPermissionAction,
    cx: &Context<NullwaveApp>,
) -> Div {
    let (status_text, status_color) = match status {
        SystemPermissionStatus::Checking => ("正在检查", theme_muted()),
        SystemPermissionStatus::Managed => ("由 macOS 管理", theme_muted()),
        SystemPermissionStatus::NotRequested => ("尚未请求", theme_muted()),
        SystemPermissionStatus::Needed => ("尚未授权", AMBER),
        SystemPermissionStatus::Allowed => ("已允许", 0x6ee7b7),
    };
    row()
        .w_full()
        .gap(px(13.))
        .min_h(px(42.))
        .child(
            row()
                .flex_none()
                .size(px(42.))
                .justify_center()
                .rounded(px(13.))
                .bg(rgba((status_color << 8) | 26))
                .child(symbol),
        )
        .child(
            col()
                .flex_1()
                .gap(px(5.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(label(title, 12., theme_text()).font_weight(Weight::SEMIBOLD))
                        .child(
                            label(status_text, 9., status_color)
                                .font_weight(Weight::MEDIUM)
                                .px(px(7.))
                                .py(px(3.))
                                .rounded_full()
                                .bg(rgba((status_color << 8) | 26)),
                        ),
                )
                .child(label(detail, 10., theme_muted()).whitespace_normal()),
        )
        .child(
            action(
                ("settings-system-permission", title.len()),
                action_title,
                cx,
                move |app, _, cx| match permission {
                    SystemPermissionAction::Refresh => app.refresh_system_permissions(cx),
                    SystemPermissionAction::RequestNotifications => {
                        app.request_system_notifications(cx)
                    }
                    _ => app.open_system_preferences(permission),
                },
            )
            .h(px(20.))
            .px(px(10.))
            .rounded(px(5.))
            .bg(theme_highlight(48))
            .child(label(action_title, 11., theme_text())),
        )
}
pub(super) fn compact_count(value: u64) -> String {
    if value >= 1_000_000_000 {
        format!("{:.2}B", value as f64 / 1_000_000_000.)
    } else if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.)
    } else if value >= 1_000 {
        format!("{:.1}K", value as f64 / 1_000.)
    } else {
        value.to_string()
    }
}
fn collaboration_message_type(value: String) -> String {
    match value.as_str() {
        "request" => "请求",
        "proposal" => "提案",
        "review" => "评审",
        "challenge" => "质疑",
        "blocker" => "阻塞",
        "handoff" => "交接",
        "decision" => "决策",
        "evidence" => "证据",
        "completion" => "完成",
        "progress" => "进展",
        _ => return value,
    }
    .into()
}
fn collaboration_message_time(value: String) -> String {
    value
        .split_once('T')
        .map(|(_, time)| time.chars().take(5).collect())
        .unwrap_or(value)
}
impl NullwaveApp {
    pub(super) fn choose_data_directory(&mut self, cx: &mut Context<Self>) {
        if self.isolated || self.data_dir_migrating {
            if self.isolated {
                self.notice = "隔离运行期间不能迁移应用数据目录".into();
            }
            cx.notify();
            return;
        }
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("迁移到此目录".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = match request.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.notice = format!("无法选择数据目录 · {error}");
                        cx.notify();
                    });
                    return;
                }
                Ok(Ok(None)) | Err(_) => None,
            };
            let Some(destination) = selected else { return };
            let worker = match this.update(cx, |app, cx| {
                if app.data_dir_migrating {
                    return None;
                }
                app.data_dir_migrating = true;
                app.notice = "正在迁移工作区数据…".into();
                cx.notify();
                app.scheduler.take()
            }) {
                Ok(worker) => worker,
                Err(_) => return,
            };
            let task = cx.background_spawn(async move {
                if let Some(worker) = worker {
                    worker.shutdown();
                }
                store::migrate_data_directory(&destination)
            });
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.data_dir_migrating = false;
                match result {
                    Ok(path) => {
                        app.data = Some(path);
                        app.notice = "应用数据目录已更改，工作区和任务调度已切换".into();
                    }
                    Err(error) => {
                        app.notice = format!("无法迁移应用数据 · {error}");
                    }
                }
                app.start_scheduler(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn settings_page(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        let sections = [
            (
                SettingsSection::Appearance,
                "外观",
                "主题、动态背景与预览",
                "circle.lefthalf.filled",
            ),
            (
                SettingsSection::Agents,
                "Agent 管理",
                "检测、安装与更新本机工具",
                "point.3.connected.trianglepath.dotted",
            ),
            (
                SettingsSection::Permissions,
                "权限与安全",
                "统一 Agent 模式与 macOS 权限",
                "lock.shield",
            ),
            (
                SettingsSection::Collaboration,
                "任务协作室",
                "任务完成、审批与影子审查",
                "point.3.connected.trianglepath.dotted",
            ),
            (
                SettingsSection::Workspace,
                "工作区",
                "会话、编辑器与终端",
                "macwindow",
            ),
            (
                SettingsSection::Plugins,
                "插件",
                "管理工作区扩展功能",
                "puzzlepiece.extension",
            ),
        ];
        let mut navigation = col()
            .w(px(224.))
            .flex_none()
            .h_full()
            .gap(px(6.))
            .px(px(16.))
            .pt(px(28.))
            .pb(px(18.))
            .bg(rgb(theme_panel()))
            .child(
                row()
                    .gap(px(11.))
                    .pb(px(20.))
                    .child(
                        div()
                            .size(px(38.))
                            .rounded(px(12.))
                            .bg(gpui::linear_gradient(
                                135.,
                                gpui::linear_color_stop(rgba((theme_accent() << 8) | 242), 0.),
                                gpui::linear_color_stop(rgba((theme_accent() << 8) | 122), 1.),
                            ))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.symbol("waveform.path", 15, theme_base(), 24., window)),
                    )
                    .child(
                        col()
                            .justify_center()
                            .child(label("Nullwave", 15., theme_text()).font_weight(Weight::BOLD))
                            .child(label("偏好设置", 10., theme_muted())),
                    ),
            )
            .child(label("工作台", 9., theme_muted()).px(px(12.)).pb(px(5.)));
        for (index, (section, title, detail, symbol)) in sections.into_iter().enumerate() {
            let selected = self.settings_section == section;
            navigation = navigation.child(
                action(
                    ("settings-section-parity", index),
                    title,
                    cx,
                    move |app, _, cx| {
                        app.agent_menu = None;
                        app.wechat_guide = false;
                        app.wechat.popup = wechat::Popup::None;
                        app.typography.picking = false;
                        app.focus(Field::None);
                        app.appearance.preview = None;
                        app.settings_section = section;
                        if section == SettingsSection::Agents {
                            app.refresh_agents(cx);
                        } else if section == SettingsSection::Permissions {
                            app.refresh_system_permissions(cx);
                        }
                        cx.notify();
                    },
                )
                .justify_start()
                .gap(px(11.))
                .h(px(51.))
                .px(px(11.))
                .rounded(px(14.))
                .when(selected, |d| {
                    d.bg(rgba((theme_accent() << 8) | 0x21))
                        .border_1()
                        .border_color(rgba((theme_accent() << 8) | 0x38))
                })
                .child(self.symbol(
                    symbol,
                    14,
                    if selected {
                        theme_accent()
                    } else {
                        theme_muted()
                    },
                    20.,
                    window,
                ))
                .child(
                    col()
                        .flex_1()
                        .justify_center()
                        .gap(px(3.))
                        .child(label(title, 12., theme_text()).font_weight(if selected {
                            Weight::SEMIBOLD
                        } else {
                            Weight::MEDIUM
                        }))
                        .child(label(detail, 9., theme_muted()).truncate()),
                )
                .when(selected, |d| {
                    d.child(
                        div()
                            .w(px(3.))
                            .h(px(22.))
                            .rounded_full()
                            .bg(rgb(theme_accent())),
                    )
                }),
            );
        }
        navigation = navigation.child(div().flex_1());
        navigation = navigation.child(
            row()
                .gap(px(7.))
                .px(px(12.))
                .h(px(30.))
                .rounded_full()
                .bg(rgb(blend(theme_panel(), theme_raised(), 0.55)))
                .child(div().size(px(6.)).rounded_full().bg(rgb(theme_accent())))
                .child(label("v1.2.0", 10., theme_muted()).font_family(MONO))
                .child(div().flex_1())
                .child(label("⌘,", 10., theme_muted()).font_family(MONO)),
        );

        let (title, detail) = match self.settings_section {
            SettingsSection::Appearance => ("外观", "主题、动态背景与预览"),
            SettingsSection::Agents => ("Agent 管理", "检测、安装与更新本机工具"),
            SettingsSection::Permissions => ("权限与安全", "统一 Agent 模式与 macOS 权限"),
            SettingsSection::Collaboration => ("任务协作室", "任务完成、审批与影子审查"),
            SettingsSection::Workspace => ("工作区", "会话、编辑器与终端"),
            SettingsSection::Plugins => ("插件", "管理工作区扩展功能"),
        };
        let mut page = col().flex_1().h_full().min_w(px(420.));
        page = page.child(
            col()
                .justify_center()
                .px(px(30.))
                .h(px(92.))
                .flex_none()
                .gap(px(5.))
                .child(label(title, 24., theme_text()).font_weight(Weight::BOLD))
                .child(label(detail, 12., theme_muted())),
        );
        page = page.child(
            div()
                .w_full()
                .h(px(1.))
                .flex_none()
                .bg(rgba((theme_edge() << 8) | 0xa6)),
        );
        let mut content = col()
            .id(("settings-content", self.settings_section as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(17.))
            .px(px(30.))
            .py(px(25.));
        let card = || {
            col()
                .w_full()
                .flex_none()
                .gap(px(15.))
                .p(px(18.))
                .rounded(px(18.))
                .bg(preferences::surface_color())
                .border_1()
                .border_color(rgba((theme_edge() << 8) | 184))
        };
        match self.settings_section {
            SettingsSection::Appearance => {
                let follow = self.appearance.follow;
                let current = theme_palette();
                let appearance = card()
                    .child(
                        row()
                            .h(px(34.))
                            .flex_none()
                            .child(heading("外观模式", "跟随 macOS 自动切换浅色与深色外观"))
                            .child(div().flex_1())
                            .child(
                                action(
                                    "settings-follow-system",
                                    "切换系统外观跟随",
                                    cx,
                                    |app, _, cx| {
                                        app.appearance.preview = None;
                                        app.appearance.follow = !app.appearance.follow;
                                        store::set_flag(
                                            "oneFollowSystemAppearance",
                                            app.appearance.follow,
                                        );
                                        cx.notify();
                                    },
                                )
                                .gap(px(10.))
                                .child(label("跟随系统", 12., theme_text()))
                                .child(switch(follow)),
                            ),
                    )
                    .child(appearance::preview(current))
                    .child(label("暗色主题", 12., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(self.theme_grid(&[0, 2, 3, 4, 5], window, cx))
                    .child(
                        label("浅色主题", 12., theme_text())
                            .pt(px(3.))
                            .font_weight(Weight::SEMIBOLD),
                    )
                    .child(self.theme_grid(&[13, 14], window, cx));
                content = content.child(appearance);
                let scenes = [
                    ("光学极光", "✦", 0x61cdd2),
                    ("星轨回廊", "✧", 0x91b8ff),
                    ("潮汐流线", "≈", 0x63d8dc),
                    ("轨道环", "◎", 0x82d9f1),
                    ("霓虹地平线", "☼", 0xe77bdb),
                    ("流星跃迁", "✺", 0x75baff),
                ];
                let mut ambience = card()
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                col()
                                    .flex_1()
                                    .child(
                                        label("背景与动效", 15., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        if NSWorkspace::sharedWorkspace()
                                            .accessibilityDisplayShouldReduceMotion()
                                        {
                                            "macOS 已开启「减少动态效果」，动效已暂停"
                                        } else {
                                            "开启静态省电后，背景、执行信号和会话图标将静止"
                                        },
                                        10.,
                                        theme_muted(),
                                    )),
                            )
                            .child(
                                action(
                                    "settings-static-power",
                                    "切换静态省电模式",
                                    cx,
                                    |app, _, _| {
                                        app.still = !app.still;
                                        store::set_flag("oneStill", app.still);
                                        store::set_flag("gpui.still", app.still);
                                    },
                                )
                                .gap(px(8.))
                                .child(label("静态省电", 12., theme_text()))
                                .child(switch(self.still)),
                            ),
                    )
                    .child(
                        row()
                            .h(px(104.))
                            .relative()
                            .overflow_hidden()
                            .px(px(20.))
                            .rounded(px(16.))
                            .bg(rgb(current.base))
                            .border_1()
                            .border_color(rgba((current.edge << 8) | 0xaa))
                            .child(if self.backdrop_name == "潮汐流线" {
                                crate::quartz::tidal::preview(self.backdrop_motion(window))
                            } else {
                                backdrop_scene(&self.backdrop_name, 500., 104., self.backdrop_phase)
                            })
                            .child(
                                col()
                                    .justify_center()
                                    .gap(px(5.))
                                    .child(
                                        label("NULLWAVE / AMBIENCE", 9., theme_accent())
                                            .font_family(MONO),
                                    )
                                    .child(
                                        label(
                                            if self.backdrop_name == "纯净深色" {
                                                "静谧工作区".into()
                                            } else {
                                                self.backdrop_name.clone()
                                            },
                                            20.,
                                            theme_text(),
                                        )
                                        .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label("当前桌面背景预览", 10., theme_muted())),
                            ),
                    );
                for (row_index, chunk) in scenes.chunks(3).enumerate() {
                    let mut scene_row = row().w_full().gap(px(8.));
                    for (column, (scene, symbol, accent)) in chunk.iter().copied().enumerate() {
                        let index = row_index * 3 + column;
                        let selected = self.backdrop_name == scene;
                        scene_row = scene_row.child(
                            action(
                                ("settings-scene", index),
                                format!("选择{scene}背景"),
                                cx,
                                move |app, _, cx| {
                                    app.backdrop_name = scene.to_owned();
                                    app.aurora = true;
                                    store::set_string("oneBackdrop", scene);
                                    store::set_flag("gpui.aurora", true);
                                    cx.notify();
                                },
                            )
                            .flex_1()
                            .justify_start()
                            .gap(px(8.))
                            .h(px(42.))
                            .px(px(11.))
                            .rounded(px(12.))
                            .bg(if selected {
                                rgba((accent << 8) | 0x1c)
                            } else {
                                rgba((theme_base() << 8) | 0x70)
                            })
                            .border_1()
                            .border_color(if selected {
                                rgba((accent << 8) | 0x6b)
                            } else {
                                rgba((theme_edge() << 8) | 0xb3)
                            })
                            .child(label(symbol, 16., accent))
                            .child(label(
                                scene,
                                12.,
                                if selected {
                                    theme_text()
                                } else {
                                    theme_muted()
                                },
                            )),
                        );
                    }
                    if chunk.len() < 3 {
                        scene_row = scene_row.child(div().flex_1());
                    }
                    ambience = ambience.child(scene_row);
                }
                let static_selected = self.backdrop_name == "纯净深色";
                ambience = ambience.child(
                    action(
                        "settings-static-background",
                        "使用静态背景",
                        cx,
                        |app, _, cx| {
                            app.backdrop_name = "纯净深色".into();
                            app.aurora = false;
                            store::set_string("oneBackdrop", "纯净深色");
                            store::set_flag("gpui.aurora", false);
                            cx.notify();
                        },
                    )
                    .justify_start()
                    .h(px(28.))
                    .gap(px(7.))
                    .child(label(
                        if static_selected { "◉" } else { "◯" },
                        12.,
                        if static_selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    ))
                    .child(label(
                        "使用静态背景",
                        11.,
                        if static_selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    )),
                );
                content = content.child(ambience);
            }
            SettingsSection::Agents => {
                let update_ids: Vec<_> = TOOLS
                    .iter()
                    .filter(|(id, _, _)| {
                        matches!(*id, "codex" | "claude")
                            && self.agent_installations.iter().any(|installation| {
                                installation.id == *id
                                    && installation.source.as_deref() == Some("npm")
                                    && installation
                                        .version
                                        .as_ref()
                                        .zip(installation.latest_version.as_ref())
                                        .is_some_and(|(installed, latest)| installed != latest)
                            })
                    })
                    .map(|(id, _, _)| *id)
                    .collect();
                let update_count = update_ids.len();
                let installed_count = TOOLS
                    .iter()
                    .filter(|(id, _, _)| {
                        *id != "shell"
                            && self
                                .agent_installations
                                .iter()
                                .any(|installation| installation.id == *id)
                    })
                    .count();
                let mut agents = card().child(
                    row()
                        .gap(px(12.))
                        .child(
                            col()
                                .gap(px(4.))
                                .child(
                                    label("Agent 管理", 17., theme_text())
                                        .font_weight(Weight::SEMIBOLD),
                                )
                                .child(label(
                                    if self.agent_checked.is_none() {
                                        "检查本机 CLI 版本与安装位置".into()
                                    } else {
                                        format!("已安装 {installed_count} 个 · 共 7 个")
                                    },
                                    11.,
                                    theme_muted(),
                                )),
                        )
                        .child(div().flex_1())
                        .when(!update_ids.is_empty(), |d| {
                            let ids_for_action = update_ids.clone();
                            d.child(
                                action(
                                    "settings-agent-update-all",
                                    "升级所有可更新 Agent",
                                    cx,
                                    move |app, _, cx| {
                                        app.update_all_agents(ids_for_action.clone(), cx)
                                    },
                                )
                                .px(px(9.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .bg(rgba((theme_accent() << 8) | 0x22))
                                .child(label(
                                    format!("全部升级（{update_count}）"),
                                    10.,
                                    theme_accent(),
                                )),
                            )
                        })
                        .child(label(
                            if self.agent_scan_busy {
                                "正在检查…".to_owned()
                            } else {
                                self.agent_checked
                                    .as_ref()
                                    .map(|v| format!("上次检查 {v}"))
                                    .unwrap_or_else(|| "尚未检查".into())
                            },
                            11.,
                            theme_muted(),
                        ))
                        .child(
                            action(
                                "settings-agent-refresh",
                                "检查 Agent 版本和更新",
                                cx,
                                |a, _, cx| a.refresh_agents(cx),
                            )
                            .h(px(25.))
                            .gap(px(6.))
                            .px(px(12.))
                            .rounded(px(7.))
                            .bg(theme_highlight(39))
                            .when(self.agent_scan_busy, |d| d.opacity(0.45))
                            .child(self.symbol("arrow.clockwise", 12, theme_text(), 15., window))
                            .child(label(
                                if self.agent_scan_busy {
                                    "检测中"
                                } else {
                                    "检查更新"
                                },
                                13.,
                                theme_text(),
                            )),
                        ),
                );
                let mut table = col()
                    .w_full()
                    .rounded(px(12.))
                    .bg(rgba((theme_raised() << 8) | 122))
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgba((theme_edge() << 8) | 0xaa))
                    .child(
                        row()
                            .h(px(30.))
                            .gap(px(10.))
                            .px(px(12.))
                            .bg(rgba((theme_raised() << 8) | 184))
                            .child(label("Agent", 10., theme_muted()).flex_1())
                            .child(label("版本", 10., theme_muted()).w(px(154.)))
                            .child(label("显示", 10., theme_muted()).w(px(62.)).text_center())
                            .child(label("操作", 10., theme_muted()).w(px(88.)).text_center())
                            .child(div().w(px(28.))),
                    );
                for (index, (id, name, _)) in TOOLS.into_iter().enumerate() {
                    if id == "shell" {
                        continue;
                    }
                    let visible = self.visible & (1 << index) != 0;
                    let installations: Vec<_> = self
                        .agent_installations
                        .iter()
                        .filter(|installation| installation.id == id)
                        .collect();
                    let selected_path = self.tools[index].as_ref();
                    let current = selected_path.and_then(|path| {
                        installations
                            .iter()
                            .find(|installation| installation.path.as_ref() == Some(path))
                    });
                    let update_available = current.is_some_and(|installation| {
                        installation
                            .version
                            .as_ref()
                            .zip(installation.latest_version.as_ref())
                            .is_some_and(|(installed, latest)| installed != latest)
                    });
                    if index > 0 {
                        table = table.child(
                            div()
                                .h(px(1.))
                                .ml(px(56.))
                                .bg(rgba((theme_edge() << 8) | 0x66)),
                        );
                    }
                    let ink = if index == 0 {
                        theme_accent()
                    } else {
                        dial::COLORS[index]
                    };
                    let name = if id == "codex" { "Codex" } else { name };
                    let mut tool_row =
                        row()
                            .h(px(51.))
                            .gap(px(10.))
                            .px(px(12.))
                            .child(
                                row().size(px(32.)).flex_none().justify_center().child(
                                    self.art.element(Art::Tool(index, ink), 26., 26., window),
                                ),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .justify_center()
                                    .gap(px(3.))
                                    .child(
                                        row()
                                            .gap(px(7.))
                                            .child(
                                                label(name, 12., theme_text())
                                                    .font_weight(Weight::SEMIBOLD),
                                            )
                                            .when(current.is_some(), |d| {
                                                d.child(
                                                    label(
                                                        current
                                                            .and_then(|installation| {
                                                                installation.source.as_deref()
                                                            })
                                                            .unwrap_or("本机"),
                                                        8.,
                                                        theme_muted(),
                                                    )
                                                    .px(px(5.))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(rgba((theme_edge() << 8) | 0xcc)),
                                                )
                                            }),
                                    )
                                    .child(label(
                                        selected_path
                                            .map(|path| launch::display(path))
                                            .unwrap_or_else(|| {
                                                self.agent_status
                                                    .get(id)
                                                    .cloned()
                                                    .unwrap_or_else(|| "尚未安装".into())
                                            }),
                                        10.,
                                        theme_muted(),
                                    )),
                            );
                    let version = current
                        .and_then(|installation| installation.version.as_deref())
                        .map(|version| format!("v{version}"))
                        .unwrap_or_else(|| {
                            if installations.is_empty() {
                                "—".into()
                            } else {
                                "版本未知".into()
                            }
                        });
                    let latest = current
                        .and_then(|installation| installation.latest_version.as_deref())
                        .map(|version| format!("新版 v{version}"));
                    tool_row = tool_row.child(
                        action(
                            ("settings-agent-version", index),
                            format!("查看 {name} 安装版本"),
                            cx,
                            move |app, _, _| {
                                if app
                                    .agent_installations
                                    .iter()
                                    .filter(|r| r.id == id)
                                    .count()
                                    > 1
                                {
                                    app.agent_menu = Some((index, true))
                                }
                            },
                        )
                        .justify_start()
                        .w(px(154.))
                        .h(px(42.))
                        .when(installations.len() > 1, |d| {
                            d.child(label("⌄", 10., theme_accent()))
                        })
                        .child(
                            col()
                                .justify_center()
                                .gap(px(2.))
                                .child(
                                    label(
                                        version,
                                        11.,
                                        if current.is_some() {
                                            theme_text()
                                        } else {
                                            theme_muted()
                                        },
                                    )
                                    .font_family(MONO),
                                )
                                .when(update_available, |d| {
                                    d.child(label(latest.unwrap_or_default(), 9., AMBER))
                                }),
                        ),
                    );
                    tool_row = tool_row.child(
                        action(
                            ("settings-agent-parity", index),
                            format!("在 Agent 选择器中显示 {name}"),
                            cx,
                            move |app, _, _| {
                                app.visible ^= 1 << index;
                                let value = TOOLS
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, (id, _, _))| *id != "shell")
                                    .filter(|(i, _)| app.visible & (1 << i) != 0)
                                    .map(|(_, tool)| tool.0)
                                    .collect::<Vec<_>>()
                                    .join(",");
                                store::set_string("gpui.agents", &value);
                                store::set_string("nullwave.agent.visible", &value);
                            },
                        )
                        .justify_center()
                        .w(px(62.))
                        .h(px(32.))
                        .child(switch(visible)),
                    );
                    if self.agent_busy.contains_key(id) || self.agent_checks.contains_key(id) {
                        tool_row = tool_row.child(
                            row()
                                .w(px(88.))
                                .gap(px(7.))
                                .justify_center()
                                .child(self.symbol(
                                    "progress.indicator",
                                    13,
                                    theme_muted(),
                                    16.,
                                    window,
                                ))
                                .child(
                                    action(
                                        ("cancel-agent-operation", index),
                                        format!("取消 {name} 操作"),
                                        cx,
                                        move |a, _, _| a.cancel_agent(id),
                                    )
                                    .rounded(px(5.))
                                    .px(px(10.))
                                    .h(px(20.))
                                    .bg(theme_highlight(48))
                                    .child(label(
                                        "取消",
                                        11.,
                                        theme_text(),
                                    )),
                                ),
                        );
                    } else if installations.is_empty() || update_available {
                        tool_row = tool_row.child(
                            row().w(px(88.)).justify_center().child(
                                action(
                                    ("settings-agent-install", index),
                                    if installations.is_empty() {
                                        format!("安装 {name}")
                                    } else {
                                        format!("升级 {name}")
                                    },
                                    cx,
                                    move |app, _, cx| app.install_agent_tool(id, cx),
                                )
                                .justify_center()
                                .px(px(10.))
                                .h(px(20.))
                                .rounded(px(7.))
                                .bg(if update_available {
                                    rgba((theme_accent() << 8) | 0x2e)
                                } else {
                                    theme_highlight(48)
                                })
                                .child(label(
                                    if installations.is_empty() {
                                        "安装"
                                    } else {
                                        "升级"
                                    },
                                    10.,
                                    if update_available {
                                        theme_accent()
                                    } else {
                                        theme_text()
                                    },
                                )),
                            ),
                        );
                    } else {
                        tool_row = tool_row
                            .child(label("已安装", 10., theme_muted()).w(px(88.)).text_center());
                    }
                    tool_row = tool_row.child(
                        action(
                            ("settings-agent-add-path", index),
                            format!("更多 {name} 操作"),
                            cx,
                            move |app, _, _| app.agent_menu = Some((index, false)),
                        )
                        .justify_center()
                        .w(px(28.))
                        .h(px(30.))
                        .child(self.symbol("ellipsis", 14, theme_text(), 17., window))
                        .child(self.symbol(
                            "chevron.down",
                            8,
                            theme_text(),
                            10.,
                            window,
                        )),
                    );
                    table = table.child(tool_row);
                }
                agents = agents.child(table);
                content = content.child(agents);
            }
            SettingsSection::Permissions => {
                let mode = store::string("nullwave.agents.permissionMode")
                    .unwrap_or_else(|| "toolDefault".into());
                let choices = [
                    (
                        "toolDefault",
                        "遵循工具默认",
                        "沿用 Agent 自身的安全策略和确认流程。",
                    ),
                    (
                        "workspace",
                        "工作区读写",
                        "启用 CLI 提供的工作区写入或自动接受编辑策略。",
                    ),
                    (
                        "unrestricted",
                        "全部允许",
                        "对支持的 CLI 关闭确认或沙箱限制。",
                    ),
                ];
                let mut choices_row = row().gap(px(9.));
                for (value, name, detail) in choices {
                    let selected = mode == value;
                    choices_row = choices_row.child(
                        action(value, name, cx, move |_, _, _| {
                            store::set_string("nullwave.agents.permissionMode", value)
                        })
                        .flex_1()
                        .flex_col()
                        .justify_start()
                        .items_start()
                        .gap(px(9.))
                        .h(px(119.))
                        .p(px(11.))
                        .rounded(px(13.))
                        .border_1()
                        .border_color(if selected {
                            rgba((theme_accent() << 8) | 184)
                        } else {
                            rgba((theme_edge() << 8) | 179)
                        })
                        .bg(if selected {
                            rgba((theme_accent() << 8) | 23)
                        } else {
                            rgba((theme_base() << 8) | 140)
                        })
                        .child(self.symbol(
                            if selected {
                                "checkmark.circle.fill"
                            } else {
                                "circle"
                            },
                            14,
                            if selected {
                                theme_accent()
                            } else {
                                theme_muted()
                            },
                            17.,
                            window,
                        ))
                        .child(label(name, 12., theme_text()).font_weight(Weight::SEMIBOLD))
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(13.))
                                .text_color(rgb(theme_muted()))
                                .child(detail),
                        ),
                    );
                }
                let policy=card().child(row().gap(px(13.)).child(row().size(px(46.)).rounded(px(14.)).bg(rgba((theme_accent()<<8)|31)).justify_center().child(self.symbol("lock.shield.fill",21,theme_accent(),26.,window)))
                    .child(heading("统一 Agent 权限","一个模式应用到所有 Agent，按各 CLI 支持的参数执行。")))
                    .child(choices_row).child(label("工作区读写会为 Codex 启用项目沙箱，为 Claude Code 启用 acceptEdits。没有等效模式的 CLI 会保留自身默认策略。",10.,theme_muted()));
                let allowed = self.notification_permission == SystemPermissionStatus::Allowed
                    && self.screen_capture_permission == SystemPermissionStatus::Allowed;
                let ask = self.notification_permission == SystemPermissionStatus::NotRequested;
                let line = || {
                    div()
                        .ml(px(55.))
                        .h(px(1.))
                        .bg(rgba((theme_edge() << 8) | 140))
                };
                let system = card()
                    .child(
                        row()
                            .gap(px(8.))
                            .child(heading("系统权限", "通知、文件访问和屏幕采集"))
                            .child(div().flex_1())
                            .child(div().rounded_full().size(px(6.)).bg(rgb(if allowed {
                                0x4ade80
                            } else {
                                AMBER
                            })))
                            .child(label(
                                if allowed {
                                    "通知与屏幕已授权"
                                } else {
                                    "按需授权"
                                },
                                10.,
                                theme_muted(),
                            ))
                            .child(
                                button(
                                    "重新检查系统权限",
                                    Action::SystemPermission(SystemPermissionAction::Refresh),
                                    cx,
                                )
                                .size(px(22.))
                                .child(self.symbol(
                                    "arrow.clockwise",
                                    11,
                                    theme_muted(),
                                    15.,
                                    window,
                                )),
                            ),
                    )
                    .child(system_permission_row(
                        "通知",
                        "任务完成或需要确认时推送提醒",
                        self.symbol(
                            "bell",
                            16,
                            permission_ink(self.notification_permission),
                            22.,
                            window,
                        ),
                        self.notification_permission,
                        if ask { "请求授权" } else { "前往设置" },
                        if ask {
                            SystemPermissionAction::RequestNotifications
                        } else {
                            SystemPermissionAction::OpenNotifications
                        },
                        cx,
                    ))
                    .child(line())
                    .child(system_permission_row(
                        "文件访问",
                        "完全磁盘访问状态无法通过 macOS 公开接口读取，受保护文件需要访问时再授权。",
                        self.symbol("folder", 16, theme_muted(), 22., window),
                        SystemPermissionStatus::Managed,
                        "完全磁盘访问",
                        SystemPermissionAction::OpenFiles,
                        cx,
                    ))
                    .child(line())
                    .child(system_permission_row(
                        "屏幕与系统音频录制",
                        "截图分析和屏幕内容采集需要此权限。",
                        self.symbol(
                            "viewfinder",
                            16,
                            permission_ink(self.screen_capture_permission),
                            22.,
                            window,
                        ),
                        self.screen_capture_permission,
                        "前往设置",
                        SystemPermissionAction::OpenScreenCapture,
                        cx,
                    ));
                content = content.child(policy).child(system);
            }
            SettingsSection::Collaboration => {
                let mut policy = card().child(
                    row()
                        .gap(px(12.))
                        .child(
                            row()
                                .size(px(46.))
                                .rounded(px(14.))
                                .justify_center()
                                .bg(rgba((theme_accent() << 8) | 28))
                                .child(self.symbol(
                                    "point.3.connected.trianglepath.dotted",
                                    18,
                                    theme_accent(),
                                    26.,
                                    window,
                                )),
                        )
                        .child(heading(
                            "任务协作室策略",
                            "控制多 Agent 任务的完成方式、审查角色和人工介入。",
                        )),
                );
                for (key, name, detail, fallback) in [
                    (
                        "nullwave.collaboration.finalConfirmation",
                        "主任务最终确认",
                        "默认要求用户在正式任务收敛后确认完成。",
                        true,
                    ),
                    (
                        "nullwave.collaboration.autoComplete",
                        "低风险自动完成",
                        "仅在任务风险和其他策略均满足条件时生效。",
                        false,
                    ),
                    (
                        "nullwave.collaboration.shadowReview",
                        "安全与发布影子审查",
                        "安全和发布任务默认加入独立审查 Agent。",
                        true,
                    ),
                ] {
                    let enabled = store::flag(key, fallback);
                    policy = policy.child(
                        action(key, name, cx, move |app, _, cx| {
                            store::set_flag(key, !enabled);
                            app.sync_collaboration_policy(cx);
                        })
                        .justify_between()
                        .h(px(39.))
                        .child(caption(name, detail))
                        .child(switch(enabled)),
                    );
                }
                let approvals = [
                    ("file_write", "文件写入", "共享目录或敏感路径的写入请求。"),
                    ("command", "命令执行", "构建、测试、脚本和其他终端命令。"),
                    ("network", "网络访问", "需要网络或外部资料的工具调用。"),
                    ("credential", "凭据访问", "读取、使用或传递访问凭据。"),
                    (
                        "external_channel",
                        "外部渠道",
                        "向微信或其他外部渠道发送信息。",
                    ),
                    ("publish", "发布", "合并、发布或改变外部环境的动作。"),
                    ("delete", "删除", "删除文件、任务或外部资源的动作。"),
                    (
                        "budget",
                        "预算超限",
                        "费用、调用、运行时长、并发或工具次数达到设置值。",
                    ),
                    ("conflict", "协作冲突", "任务、产物或工作区发生并发冲突。"),
                ];
                let mut rules = card()
                    .child(label("人工收件箱类别", 13., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "每一类操作都可以单独进入人工收件箱，项目和任务可以覆盖这些默认值。",
                        12.,
                        theme_muted(),
                    ));
                for (index, (key, name, detail)) in approvals.into_iter().enumerate() {
                    let pref = format!("nullwave.collaboration.approval.{key}");
                    let value = store::string(&pref).unwrap_or_else(|| {
                        if key == "file_write" {
                            "allow".into()
                        } else {
                            "approval".into()
                        }
                    });
                    let options = [
                        ("allow", "允许"),
                        ("approval", "请求批准"),
                        ("deny", "拒绝"),
                    ];
                    let current = options.iter().position(|(v, _)| v == &value).unwrap_or(1);
                    rules = rules.child(
                        row().h(px(39.)).child(caption(name, detail)).child(
                            action(
                                ("settings-approval", index),
                                format!("{name}策略"),
                                cx,
                                move |app, window, cx| {
                                    let pref = pref.clone();
                                    app.popup_options(
                                        window,
                                        cx,
                                        current,
                                        options.iter().map(|(_, name)| name.to_string()).collect(),
                                        move |a, i, cx| {
                                            store::set_string(&pref, options[i].0);
                                            a.sync_collaboration_policy(cx);
                                        },
                                    );
                                },
                            )
                            .child(picker_label(options[current].1, 100.))
                            .mr(px(14.)),
                        ),
                    );
                }
                let budget_fields = [
                    (0, "模型费用", "不限制", "美元"),
                    (1, "模型调用次数", "不限制", "次"),
                    (2, "运行时长", "不限制", "秒"),
                    (3, "同时运行的 Agent", "不限制", "个"),
                    (4, "协作工具调用次数", "不限制", "次"),
                ];
                let mut budget = card()
                    .child(label("运行预算", 13., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "留空表示不限制。运行期间持续检查时长和可用的模型费用估算，结束时校正累计用量。工具次数统计协作工具和 Codex 报告的原生工具调用。",
                        11.,
                        theme_muted(),
                    ));
                for (index, name, placeholder, suffix) in budget_fields {
                    budget = budget.child(
                        row()
                            .h(px(36.))
                            .gap(px(10.))
                            .child(label(name, 11., theme_text()).flex_1())
                            .child(
                                div()
                                    .w(px(112.))
                                    .h(px(28.))
                                    .px(px(8.))
                                    .rounded(px(7.))
                                    .bg(rgb(theme_base()))
                                    .border_1()
                                    .border_color(rgb(theme_edge()))
                                    .child(self.input(
                                        Field::CollaborationBudget(index),
                                        placeholder,
                                        cx,
                                    )),
                            )
                            .child(label(suffix, 10., theme_muted()).w(px(30.))),
                    );
                }
                let on_limit = [
                    ("approval", "请求批准"),
                    ("pause", "暂停任务"),
                    ("deny", "拒绝启动"),
                ];
                budget = budget.child(
                    row()
                        .h(px(38.))
                        .gap(px(5.))
                        .child(label("达到限制后", 11., theme_text()).flex_1())
                        .children(on_limit.into_iter().enumerate().map(
                            |(index, (value, title))| {
                                let selected = self.collaboration_budget_on_limit == value;
                                action(
                                    ("settings-budget-limit", index),
                                    title,
                                    cx,
                                    move |app, _, cx| {
                                        app.collaboration_budget_on_limit = value.into();
                                        store::set_string(
                                            "nullwave.collaboration.budget.onLimit",
                                            value,
                                        );
                                        app.sync_collaboration_policy(cx);
                                    },
                                )
                                .px(px(8.))
                                .h(px(26.))
                                .rounded(px(7.))
                                .bg(if selected {
                                    rgba((theme_accent() << 8) | 0x22)
                                } else {
                                    rgba((theme_edge() << 8) | 0x88)
                                })
                                .child(label(
                                    title,
                                    9.,
                                    if selected {
                                        theme_accent()
                                    } else {
                                        theme_muted()
                                    },
                                ))
                            },
                        )),
                );
                let scale = card()
                    .child(
                        row()
                            .child(
                                col()
                                    .flex_1()
                                    .child(
                                        label("协作规模", 13., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "任务层级、Agent 数量和并发不设产品默认上限。资源背压由机器能力和用户预算策略处理。",
                                        10.,
                                        theme_muted(),
                                    )),
                            )
                            .child(label("∞ 无默认上限", 10., theme_accent())),
                    );
                content = content
                    .child(policy)
                    .child(rules)
                    .child(budget)
                    .child(scale);
            }
            SettingsSection::Workspace => {
                content = content.child(self.workspace_options(cx));
            }
            SettingsSection::Plugins => {
                let gitlens = store::flag("nullwave.plugin.gitLens.enabled", false);
                let gitlens_open = self.plugin_open[0];
                content = content.gap(px(15.));
                let mut plugin = card()
                    .rounded(px(14.))
                    .gap(px(14.))
                    .py(px(13.))
                    .px(px(17.))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(38.))
                                    .h(px(38.))
                                    .rounded(px(11.))
                                    .bg(rgba((theme_accent() << 8) | 0x1c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(self.symbol(
                                        "point.3.connected.trianglepath.dotted",
                                        18,
                                        theme_accent(),
                                        28.,
                                        window,
                                    )),
                            )
                            .child(
                                col()
                                    .gap(px(4.))
                                    .flex_1()
                                    .child(
                                        label("GitLens", 14., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "在文件与 Git 历史之间建立关联",
                                        11.,
                                        theme_muted(),
                                    )),
                            )
                            .child(
                                action(
                                    "settings-gitlens-toggle",
                                    "启用或禁用 GitLens",
                                    cx,
                                    |app, _, cx| {
                                        let enabled =
                                            store::flag("nullwave.plugin.gitLens.enabled", false);
                                        app.set_gitlens_preference("enabled", !enabled, cx);
                                    },
                                )
                                .w(px(42.))
                                .h(px(30.))
                                .flex_none()
                                .child(switch(gitlens)),
                            )
                            .child(
                                action(
                                    "settings-gitlens-expand",
                                    if gitlens_open {
                                        "收起 GitLens 设置"
                                    } else {
                                        "展开 GitLens 设置"
                                    },
                                    cx,
                                    |app, _, cx| {
                                        app.plugin_open[0] = !app.plugin_open[0];
                                        cx.notify();
                                    },
                                )
                                .size(px(30.))
                                .rounded_full()
                                .bg(rgba((theme_base() << 8) | 140))
                                .child(self.symbol(
                                    if gitlens_open {
                                        "chevron.up"
                                    } else {
                                        "chevron.down"
                                    },
                                    10,
                                    theme_muted(),
                                    14.,
                                    window,
                                )),
                            ),
                    );
                if gitlens_open {
                    let mut options = col().gap(px(10.)).when(!gitlens, |d| d.opacity(0.5));
                    for (key, name, detail) in [
                        ("blame", "当前行提交信息", "显示所选行的提交作者和说明"),
                        ("history", "文件提交历史", "查看文件的历史版本"),
                        ("graph", "提交图", "浏览分支与提交关系"),
                        ("compare", "提交比较", "比较两个提交之间的差异"),
                        ("changes", "工作区改动审阅", "按文件审阅当前未提交改动"),
                    ] {
                        let pref = format!("nullwave.plugin.gitLens.{key}");
                        let enabled = store::flag(&pref, true);
                        options = options.child(
                            action(pref.clone(), name, cx, move |app, _, cx| {
                                if gitlens {
                                    app.set_gitlens_preference(key, !enabled, cx)
                                }
                            })
                            .justify_start()
                            .h(px(39.))
                            .child(caption(name, detail))
                            .child(switch(enabled)),
                        );
                    }
                    plugin = plugin
                        .child(div().h(px(1.)).w_full().bg(rgb(theme_edge())))
                        .child(options);
                }
                let language_server_open = self.plugin_open[2];
                let mut language_server_plugin = card()
                    .rounded(px(14.))
                    .gap(px(14.))
                    .py(px(13.))
                    .px(px(17.))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(38.))
                                    .h(px(38.))
                                    .rounded(px(11.))
                                    .bg(rgba((theme_accent() << 8) | 0x1c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(self.symbol(
                                        "chevron.left.forwardslash.chevron.right",
                                        18,
                                        theme_accent(),
                                        28.,
                                        window,
                                    )),
                            )
                            .child(
                                col()
                                    .gap(px(4.))
                                    .flex_1()
                                    .child(
                                        label("语言服务器", 14., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "分别管理 Rust、Go 和 Python 的代码跳转服务",
                                        11.,
                                        theme_muted(),
                                    )),
                            )
                            .child(
                                action(
                                    "settings-language-server-expand",
                                    if language_server_open {
                                        "收起语言服务器设置"
                                    } else {
                                        "展开语言服务器设置"
                                    },
                                    cx,
                                    |app, _, cx| {
                                        app.plugin_open[2] = !app.plugin_open[2];
                                        cx.notify();
                                    },
                                )
                                .size(px(30.))
                                .rounded_full()
                                .bg(rgba((theme_base() << 8) | 140))
                                .child(self.symbol(
                                    if language_server_open {
                                        "chevron.up"
                                    } else {
                                        "chevron.down"
                                    },
                                    10,
                                    theme_muted(),
                                    14.,
                                    window,
                                )),
                            ),
                    );
                if language_server_open {
                    let mut options = col().gap(px(2.));
                    for language in lsp::Language::ALL {
                        let enabled = self.language_server.enabled(language);
                        let status = self.language_server.status(language).label();
                        let toggle_language = language;
                        let detail_language = language.display_name();
                        let toggle_id = format!(
                            "settings-language-server-{}-toggle",
                            language.display_name().to_ascii_lowercase()
                        );
                        options = options.child(
                            row()
                                .h(px(48.))
                                .gap(px(9.))
                                .items_center()
                                .child(
                                    col()
                                        .flex_1()
                                        .gap(px(3.))
                                        .child(
                                            label(detail_language, 11., theme_text())
                                                .font_weight(Weight::MEDIUM),
                                        )
                                        .child(label(status, 9.5, theme_muted())),
                                )
                                .child(
                                    action(
                                        toggle_id,
                                        format!("启用或禁用 {detail_language} 语言服务器"),
                                        cx,
                                        move |app, _, cx| {
                                            app.set_language_server_enabled_for(
                                                toggle_language,
                                                !app.language_server.enabled(toggle_language),
                                                cx,
                                            );
                                        },
                                    )
                                    .w(px(42.))
                                    .h(px(30.))
                                    .flex_none()
                                    .child(switch(enabled)),
                                ),
                        );
                    }
                    if let Some(project) = self.project()
                        && let Some(document) = project.browser.document.as_ref()
                        && let Some(language) = lsp::Language::for_path(&document.path)
                        && matches!(
                            self.language_server.status(language),
                            lsp::Status::Failed(_)
                        )
                    {
                        let root = project.root.clone();
                        let retry_language = language;
                        options = options.child(
                            action(
                                "settings-language-server-retry",
                                "重新启动当前语言服务器",
                                cx,
                                move |app, _, cx| {
                                    app.retry_language_server(&root, retry_language, cx);
                                },
                            )
                            .h(px(30.))
                            .px(px(8.))
                            .child(label(
                                "重新启动当前语言服务器",
                                10.,
                                theme_accent(),
                            )),
                        );
                    }
                    language_server_plugin = language_server_plugin
                        .child(div().h(px(1.)).w_full().bg(rgb(theme_edge())))
                        .child(options)
                        .child(label(
                            "打开 .rs、.go、.py 或 .pyi 文件后按 F12。首次使用前需安装对应语言服务器。",
                            10.,
                            theme_muted(),
                        ));
                }
                let enabled = self.wechat.enabled;
                let wechat_open = self.plugin_open[1];
                let mut wechat_card = card()
                    .rounded(px(14.))
                    .gap(px(14.))
                    .py(px(13.))
                    .px(px(17.))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(38.))
                                    .h(px(38.))
                                    .rounded(px(11.))
                                    .bg(rgba((theme_accent() << 8) | 0x1c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(self.symbol(
                                        "bubble.left.and.bubble.right.fill",
                                        18,
                                        theme_accent(),
                                        28.,
                                        window,
                                    )),
                            )
                            .child(
                                col()
                                    .gap(px(4.))
                                    .flex_1()
                                    .child(
                                        label("微信 ClawBot", 14., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "仅限绑定账号私聊 · 沿用本机 Agent 权限",
                                        11.,
                                        theme_muted(),
                                    )),
                            )
                            .child(self.wechat_header_actions(window, cx))
                            .child(
                                action(
                                    "settings-wechat-toggle",
                                    "启用或禁用微信 ClawBot",
                                    cx,
                                    |a, _, cx| a.toggle_wechat(cx),
                                )
                                .w(px(42.))
                                .h(px(30.))
                                .flex_none()
                                .child(switch(enabled)),
                            )
                            .child(
                                action(
                                    "settings-wechat-expand",
                                    if wechat_open {
                                        "收起微信 ClawBot 设置"
                                    } else {
                                        "展开微信 ClawBot 设置"
                                    },
                                    cx,
                                    |app, _, cx| {
                                        app.plugin_open[1] = !app.plugin_open[1];
                                        cx.notify();
                                    },
                                )
                                .size(px(30.))
                                .rounded_full()
                                .bg(rgba((theme_base() << 8) | 140))
                                .child(self.symbol(
                                    if wechat_open {
                                        "chevron.up"
                                    } else {
                                        "chevron.down"
                                    },
                                    10,
                                    theme_muted(),
                                    14.,
                                    window,
                                )),
                            ),
                    );
                if wechat_open {
                    wechat_card = wechat_card
                        .child(div().h(px(1.)).w_full().bg(rgba((theme_edge() << 8) | 140)))
                        .child(self.wechat_details(window, cx));
                }
                content = content
                    .child(plugin)
                    .child(language_server_plugin)
                    .child(wechat_card);
            }
        }
        let page = page.child(content);
        let mut result = row()
            .relative()
            .w_full()
            .h_full()
            .child(navigation)
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .bg(rgba((theme_edge() << 8) | 0xb3)),
            )
            .child(page);
        if self.settings_section == SettingsSection::Agents
            && let Some((index, versions)) = self.agent_menu
        {
            result = result.child(self.agent_actions(index, versions, cx));
        }
        if self.settings_section == SettingsSection::Plugins
            && let Some(popover) = self.wechat_popover(window, cx)
        {
            result = result.child(popover);
        }
        result
    }

    fn wheel(&mut self, w: f32, h: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let (left, top) = wheel_position(w, h, self.wheel_origin);
        let tools = visible_tools(self.visible);
        let count = tools.len();
        let hit = move |p: gpui::Point<gpui::Pixels>| {
            selection(
                f32::from(p.x) - left - 155.,
                f32::from(p.y) - top - 155.,
                count,
            )
        };
        let pad = dial::PADDING as f32;
        let extent = 310. + pad * 2.;
        let model = dial::Dial {
            visible: self.visible,
            selected: self.tool_cursor,
            project: self.project().map(|p| p.name.clone()).unwrap_or_default(),
            installed: self
                .tools
                .iter()
                .enumerate()
                .fold(0, |mask, (i, path)| mask | ((path.is_some() as u8) << i)),
        };
        let mut face = at(left, top)
            .w(px(310.))
            .h(px(310.))
            .rounded_full()
            .occlude()
            .on_mouse_move(cx.listener(move |a, e: &gpui::MouseMoveEvent, _, cx| {
                if let Some(i) = hit(e.position)
                    && i != a.tool_cursor
                {
                    a.tool_cursor = i;
                    cx.notify()
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |a, e: &gpui::MouseUpEvent, _, cx| {
                    if let Some(i) = hit(e.position) {
                        a.choose_tool(i, cx);
                        cx.stop_propagation();
                    }
                }),
            );
        let art = Art::Dial(model);
        if self.art.popup.active() {
            self.art
                .popup
                .paint(art, (left - pad, top - pad), (extent, extent));
        } else {
            face = face.child(at(-pad, -pad).child(self.art.element(art, extent, extent, window)));
        }
        for (i, &tool) in tools.iter().enumerate() {
            let (x, y) = dial::item_center(i, count);
            let name = TOOLS[tool].1;
            face = face.child(
                at(116. + x as f32, 136. + y as f32)
                    .id(("wheel-option", i))
                    .role(Role::Button)
                    .aria_label(format!("启动 {name}，快捷键 {}", i + 1))
                    .w(px(78.))
                    .h(px(38.))
                    .when(self.tools[tool].is_some(), |d| d.cursor_pointer()),
            );
        }
        face.child(
            at(105.5, 105.5).child(
                button("新建 Codex 工作台会话", Action::NewChat, cx)
                    .size(px(99.))
                    .rounded_full(),
            ),
        )
        .child(
            at(37.5, 315.).occlude().w(px(235.5)).h(px(24.)).child(
                at(179.5, 0.).child(
                    button("关闭工具轮盘", Action::Panel(Panel::Tools), cx)
                        .w(px(45.))
                        .h(px(24.)),
                ),
            ),
        )
    }
    fn command_panel(&mut self, w: f32, h: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let width = (w - 32.).min(596.);
        let height = (h - 44.).min(446.);
        let top = (h - 458.).clamp(12., 83.);
        let mut model = self.palette();
        let view_height = height - palette::LIST_TOP - palette::FOOTER;
        let scale = window.scale_factor();
        model.offset = (model
            .offset
            .clamp(0., (model.content_height - view_height).max(0.))
            * scale)
            .round()
            / scale;
        let mut list = col()
            .id("command-list")
            .absolute()
            .left_0()
            .right_0()
            .top(px(palette::LIST_TOP))
            .h(px(view_height))
            .overflow_y_scroll()
            .track_scroll(&self.command_scroll);
        let mut rows = div()
            .relative()
            .w_full()
            .h(px(model.content_height))
            .flex_none();
        for (position, choice) in model.choices.iter().enumerate() {
            let command = palette::COMMANDS[choice.index];
            rows = rows.child(
                at(8., choice.top + 1.5)
                    .right(px(8.))
                    .h(px(36.))
                    .id(("command", choice.index))
                    .role(Role::Button)
                    .aria_label(format!("{} {}", command.name, command.key))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |app, hover: &bool, _, cx| {
                        if *hover {
                            app.command_hover = Some(position)
                        } else if app.command_hover == Some(position) {
                            app.command_hover = None
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.act(command.action, cx);
                        cx.stop_propagation();
                    })),
            );
        }
        list = list.child(rows);
        let left = (w - width) * 0.5;
        let mut panel = at(left, top).occlude().w(px(width)).h(px(height));
        let dims = (width + 96., height + 96.);
        if self.art.popup.active() {
            let field_width = width - 73. - if model.choices.len() < 10 { 18.5 } else { 24.5 };
            self.art
                .popup
                .paint(Art::Palette(model), (left - 48., top - 48.), dims);
            self.art
                .popup
                .query(field_width, &self.command, self.selected(), &self.marked);
        } else {
            panel = panel.child(at(-48., -48.).child(self.art.element(
                Art::Palette(model),
                dims.0,
                dims.1,
                window,
            )));
        }
        panel
            .child(
                at(47., 15.)
                    .right(px(58.))
                    .h(px(17.))
                    .flex()
                    .text_size(px(14.))
                    .child(self.input(Field::Command, palette::HINT, cx)),
            )
            .child(list)
    }
    fn room_page(&mut self, width: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let discussion = self.room_section == RoomSection::Discussion;
        if discussion && let Some(previous) = self.room_prepend_height.take() {
            let handle = self.room_scroll.clone();
            cx.on_next_frame(window, move |_, _, cx| {
                let mut offset = handle.offset();
                offset.y -= handle.max_offset().y - previous;
                handle.set_offset(offset);
                cx.notify();
            });
        }
        // SwiftUI uses fixed columns and two half-point dividers. Preserve
        // the minimum width of the channel header at compact window sizes.
        let left_width = 230.5;
        let right_width = 286.5;
        let compact = width < left_width + right_width + 88.;
        let min_width = left_width
            + right_width
            + if self.room_task_id.is_some() || !discussion {
                270.
            } else {
                88.
            };
        let inbox = self
            .collaboration_snapshot
            .as_ref()
            .map_or(0, |s| s.approvals.len());
        let has_agents = self
            .collaboration_snapshot
            .as_ref()
            .is_some_and(|s| !s.agents.is_empty());
        let symbols = [
            "square.stack.3d.up",
            "person.3",
            "doc.richtext",
            "brain",
            "clock.arrow.circlepath",
            "shippingbox",
        ];
        let text = |value: &serde_json::Value, key: &str, fallback: &str| {
            value[key].as_str().unwrap_or(fallback).to_owned()
        };
        let sections = [
            (RoomSection::Tasks, "任务"),
            (RoomSection::Agents, "Agent"),
            (RoomSection::Artifacts, "产物"),
            (RoomSection::Memory, "记忆"),
            (RoomSection::Timeline, "时间线"),
            (RoomSection::Capabilities, "能力包"),
        ];
        let mut left = col().w_full().flex_none().gap(px(12.)).p(px(17.)).child(
            row()
                .gap(px(7.))
                .h(px(14.))
                .child(self.symbol("number", 11, theme_muted(), 14., window))
                .child(label("频道", 11., theme_muted()).font_weight(Weight::SEMIBOLD))
                .child(div().flex_1())
                .child(
                    action(
                        "room-new-channel",
                        "新建协作任务频道",
                        cx,
                        |app, _, cx| app.act(Action::RoomNew, cx),
                    )
                    .child(self.symbol("plus", 11, theme_muted(), 14., window)),
                ),
        );
        if self.collaboration.is_empty() {
            left = left.child(label("还没有任务频道", 10., theme_muted()).py(px(5.)));
        }
        for (index, task) in self.collaboration.iter().enumerate().rev() {
            let selected = self.room_task_id.as_deref() == Some(task.id.as_str())
                || (self.room_task_id.is_none() && index + 1 == self.collaboration.len());
            left = left.child(
                action(
                    ("room-task", index),
                    task.title.clone(),
                    cx,
                    move |app, _, cx| {
                        app.room_section = RoomSection::Discussion;
                        app.room_select(index, cx);
                    },
                )
                .justify_start()
                .gap(px(7.))
                .h(px(30.))
                .px(px(8.))
                .rounded(px(6.))
                .when(selected, |d| d.bg(rgba((theme_accent() << 8) | 0x1f)))
                .child(label(
                    if selected { "●" } else { "○" },
                    10.,
                    if selected {
                        theme_accent()
                    } else {
                        theme_muted()
                    },
                ))
                .child(label(
                    task.title.clone(),
                    10.,
                    if selected {
                        theme_text()
                    } else {
                        theme_muted()
                    },
                )),
            );
        }
        if self.room_loading_more_tasks {
            left = left.child(
                label("正在加载频道…", 9., theme_muted())
                    .px(px(9.))
                    .py(px(5.)),
            );
        } else if self.room_has_more_tasks {
            left = left.child(
                action(
                    "room-load-more-tasks",
                    "加载更多频道",
                    cx,
                    |app, _, cx| app.act(Action::RoomLoadMoreTasks, cx),
                )
                .justify_start()
                .h(px(26.))
                .px(px(9.))
                .child(label("加载更多频道", 9., theme_accent())),
            );
        }
        left = left
            .child(div().h(px(1.)).w_full().bg(rgb(theme_edge())))
            .child(label("工作台", 11., theme_muted()).font_weight(Weight::SEMIBOLD));
        for (index, (section, title)) in sections.into_iter().enumerate() {
            let selected = self.room_section == section;
            left = left.child(
                action(("room-section", index), title, cx, move |app, _, cx| {
                    app.room_section = section;
                    cx.notify();
                })
                .justify_start()
                .h(px(30.))
                .px(px(9.))
                .rounded(px(7.))
                .when(selected, |d| d.bg(rgba((theme_accent() << 8) | 0x1f)))
                .gap(px(8.))
                .child(self.symbol(
                    symbols[index],
                    11,
                    if selected {
                        theme_accent()
                    } else {
                        theme_text()
                    },
                    14.,
                    window,
                ))
                .child(label(
                    title,
                    11.,
                    if selected {
                        theme_accent()
                    } else {
                        theme_text()
                    },
                )),
            );
        }
        let left = col()
            .h_full()
            .w(px(left_width))
            .flex_none()
            .border_r_1()
            .border_color(rgb(theme_edge()))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .id("room-channels")
                    .overflow_y_scroll()
                    .child(left),
            )
            .child(
                row()
                    .flex_none()
                    .h(px(40.))
                    .gap(px(7.))
                    .px(px(17.))
                    .border_t_1()
                    .border_color(rgb(theme_edge()))
                    .child(self.symbol("tray.full", 10, AMBER, 14., window))
                    .child(label("待处理", 10., theme_muted()))
                    .child(div().flex_1())
                    .child(
                        label(inbox.to_string(), 10., theme_text())
                            .font_family(MONO)
                            .font_weight(Weight::SEMIBOLD),
                    ),
            );
        let project_name = self
            .project()
            .map(|project| project.name.clone())
            .unwrap_or_else(|| "未选择项目".into());
        let header = row()
            .w_full()
            .h(px(64.5))
            .flex_none()
            .items_center()
            .gap(px(13.))
            .px(px(18.))
            .border_b_1()
            .border_color(rgba((theme_edge() << 8) | 184))
            .child(
                div()
                    .w(px(35.))
                    .h(px(35.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .bg(rgba((theme_accent() << 8) | 0x29))
                    .child(self.symbol(
                        "point.3.connected.trianglepath.dotted",
                        14,
                        theme_accent(),
                        22.,
                        window,
                    )),
            )
            .child(
                col()
                    .gap(px(3.))
                    .child(label("任务协作室", 18., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(project_name, 10., theme_muted()).font_family(MONO)),
            )
            .child(div().flex_1())
            .when(has_agents, |d| {
                d.child(
                    action("room-run-agent-menu", "启动 Agent", cx, |a, _, cx| {
                        a.act(Action::RoomToggleAgentMenu, cx)
                    })
                    .h(px(24.))
                    .px(px(9.))
                    .rounded(px(6.))
                    .bg(theme_highlight(45))
                    .child(label("▶  启动 Agent", 11., theme_text())),
                )
            })
            .child(
                action(
                    "room-invite",
                    "从角色模板添加 Agent",
                    cx,
                    |a, _, cx| a.act(Action::RoomInvite, cx),
                )
                .flex_none()
                .w(px(46.))
                .h(px(30.))
                .rounded(px(6.))
                .bg(theme_highlight(49))
                .child(self.symbol("plus", 11, theme_text(), 16., window)),
            )
            .child(
                action("room-create-header", "新建任务", cx, |a, _, cx| {
                    a.act(Action::RoomNew, cx)
                })
                .flex_none()
                .h(px(21.))
                .px(px(10.))
                .gap(px(7.))
                .rounded(px(5.))
                .bg(theme_highlight(49))
                .child(self.symbol("plus", 11, theme_text(), 13., window))
                .child(label("新建任务", 11., theme_text()).font_weight(Weight::MEDIUM)),
            );
        let mut center = col().w_full().flex_none().gap(px(10.)).p(px(18.));
        let hash = self.symbol("number", 14, theme_muted(), 17., window);
        let empty_icon = self.symbol(
            if self.room_task_id.is_some() {
                "bubble.left.and.bubble.right"
            } else {
                "number"
            },
            25,
            theme_accent(),
            31.,
            window,
        );
        let snapshot = self.collaboration_snapshot.as_ref();
        let task = snapshot.and_then(|s| {
            s.tasks
                .iter()
                .find(|t| Some(t.id.as_str()) == self.room_task_id.as_deref())
        });
        let mut discussion_composer = None;
        let mut channel_header = None;
        match self.room_section {
            RoomSection::Tasks => {
                center = center.child(entry(
                    "动态任务图",
                    format!("任务 {}  ·  状态按项目隔离", self.collaboration.len()),
                ));
                for (index, task) in self.collaboration.iter().enumerate() {
                    let status = task.status.clone();
                    let tint = if status == "completed" {
                        0x6ee7b7
                    } else if status == "failed" {
                        0xf87171
                    } else {
                        theme_accent()
                    };
                    let card = col()
                        .gap(px(5.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .bg(rgb(theme_panel()))
                        .border_1()
                        .border_color(rgba((theme_edge() << 8) | 184))
                        .child(
                            row()
                                .child(
                                    label(task.title.clone(), 13., theme_text())
                                        .font_weight(Weight::SEMIBOLD)
                                        .flex_1(),
                                )
                                .child(label(status.clone(), 10., tint)),
                        )
                        .child(label(task.objective.clone(), 10., theme_muted()));
                    let mut controls = row().gap(px(6.));
                    if status == "planning" {
                        controls = controls.child(
                            action(
                                ("room-start-page", index),
                                "启动 Agent",
                                cx,
                                move |app, _, cx| app.act(Action::RoomStartTask(index), cx),
                            )
                            .px(px(7.))
                            .child(label("开始", 10., theme_accent())),
                        );
                    }
                    if matches!(
                        status.as_str(),
                        "planning" | "collaborating" | "waiting_user" | "blocked" | "converging"
                    ) {
                        controls = controls.child(
                            action(
                                ("room-pause-page", index),
                                "暂停任务",
                                cx,
                                move |app, _, cx| {
                                    app.act(
                                        Action::RoomTransition(index, RoomTransition::Pause),
                                        cx,
                                    )
                                },
                            )
                            .px(px(6.))
                            .child(label("暂停", 10., theme_muted())),
                        );
                    }
                    if matches!(status.as_str(), "paused" | "failed") {
                        controls = controls.child(
                            action(
                                ("room-resume-page", index),
                                "恢复任务",
                                cx,
                                move |app, _, cx| {
                                    app.act(
                                        Action::RoomTransition(index, RoomTransition::Resume),
                                        cx,
                                    )
                                },
                            )
                            .px(px(6.))
                            .child(label("恢复", 10., theme_accent())),
                        );
                    }
                    if !matches!(status.as_str(), "completed" | "cancelled") {
                        controls = controls.child(
                            action(
                                ("room-cancel-page", index),
                                "取消任务",
                                cx,
                                move |app, _, cx| {
                                    app.act(
                                        Action::RoomTransition(index, RoomTransition::Cancel),
                                        cx,
                                    )
                                },
                            )
                            .px(px(6.))
                            .child(label("取消", 10., 0xf87171)),
                        );
                    }
                    center = center.child(card.child(controls));
                }
            }
            RoomSection::Discussion => {
                let title = task.map_or("选择一个协作任务", |t| t.title.as_str());
                let status = task.map(|t| match t.status.to_string().as_str() {
                    "planning" => "待规划",
                    "collaborating" => "协作中",
                    "waiting_user" => "等待用户",
                    "blocked" => "被阻塞",
                    "converging" => "收敛中",
                    "completed" => "已完成",
                    "paused" => "已暂停",
                    "failed" => "失败",
                    _ => "已取消",
                });
                let detail = task.map_or_else(
                    || "在项目频道里讨论目标，@Agent 参与工作".to_owned(),
                    |t| {
                        format!(
                            "{} · {} · {}",
                            status.unwrap_or_default(),
                            if t.kind.to_string() == "formal" {
                                "正式任务"
                            } else {
                                "探索任务"
                            },
                            if t.objective.is_empty() {
                                "暂无任务说明"
                            } else {
                                &t.objective
                            }
                        )
                    },
                );
                channel_header = Some(
                    row()
                        .flex_none()
                        .w_full()
                        .h(px(62.5))
                        .gap(px(10.))
                        .px(px(22.))
                        .border_b_1()
                        .border_color(rgb(theme_edge()))
                        .child(hash)
                        .when(!compact, |d| {
                            d.child(
                                col()
                                    .flex_1()
                                    .gap(px(3.))
                                    .child(
                                        label(title.to_owned(), 14., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(detail, 10., theme_muted())),
                            )
                        })
                        .when_some(status, |d, s| {
                            d.child(
                                label(s, 9., theme_accent())
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded_full()
                                    .bg(rgba((theme_accent() << 8) | 26)),
                            )
                        }),
                );
                center = col().w_full().gap(px(3.)).px(px(22.)).py(px(12.));
                if self.room_loading_more_messages {
                    center = center.child(
                        label("正在加载更早的消息…", 10., theme_muted())
                            .w_full()
                            .text_center()
                            .py(px(8.)),
                    );
                } else if self.room_has_more_messages {
                    center = center.child(
                        action(
                            "room-load-earlier-messages",
                            "加载更早的消息",
                            cx,
                            |app, _, cx| app.act(Action::RoomLoadEarlier, cx),
                        )
                        .w_full()
                        .justify_center()
                        .py(px(9.))
                        .child(label(
                            "加载更早的消息",
                            10.,
                            theme_accent(),
                        )),
                    );
                }
                if self.room_task_id.is_none() {
                    center = col().w_full().h_full().justify_center().items_center().gap(px(9.)).child(empty_icon)
                        .child(div().max_w_full().text_size(px(14.)).line_height(px(17.)).font_weight(Weight::SEMIBOLD).child("先创建一个协作任务频道"))
                        .child(div().max_w_full().text_size(px(11.)).line_height(px(14.)).text_color(rgb(theme_muted())).child("每个任务有自己的消息时间线，Agent 的工作会话可以从消息中打开。"));
                } else if let Some(messages) = snapshot.map(|s| &s.messages) {
                    if messages.is_empty() {
                        center = center.child(
                            col()
                                .items_center()
                                .justify_center()
                                .gap(px(8.))
                                .min_h(px(260.))
                                .child(empty_icon)
                                .child(
                                    label(format!("这是 #{title} 的开始"), 14., theme_text())
                                        .font_weight(Weight::SEMIBOLD),
                                )
                                .child(label(
                                    "发消息、引用回复，或 @ 一位 Agent 让他加入协作。",
                                    11.,
                                    theme_muted(),
                                )),
                        );
                    }
                    let by_id = messages
                        .iter()
                        .filter_map(|m| Some((m["id"].as_str()?, m)))
                        .collect::<std::collections::HashMap<_, _>>();
                    for (index, value) in messages.iter().enumerate().rev() {
                        let sender_id = text(value, "senderId", "system");
                        let agent = snapshot.and_then(|snapshot| {
                            snapshot
                                .agents
                                .iter()
                                .find(|agent| agent["id"].as_str() == Some(sender_id.as_str()))
                        });
                        let sender_name = if sender_id == "user" {
                            "你".to_owned()
                        } else if sender_id == "system" {
                            "系统".to_owned()
                        } else {
                            agent.map_or(sender_id.clone(), |agent| text(agent, "name", "Agent"))
                        };
                        let sender_role = agent.map(|agent| text(agent, "role", ""));
                        let recipient_id = text(value, "recipientId", "");
                        let recipient = snapshot
                            .and_then(|snapshot| {
                                snapshot.agents.iter().find(|agent| {
                                    agent["id"].as_str() == Some(recipient_id.as_str())
                                })
                            })
                            .map_or(recipient_id, |agent| text(agent, "name", "Agent"));
                        let expected_action = text(value, "expectedAction", "");
                        let reply_to = text(value, "replyToId", "");
                        let parent = by_id.get(reply_to.as_str()).copied();
                        let thread_id = value["sessionThreadId"].as_str().map(str::to_owned);
                        let mut body = col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(5.))
                            .child(
                                row()
                                    .items_center()
                                    .gap(px(7.))
                                    .child(
                                        label(sender_name.clone(), 11., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .when_some(
                                        sender_role.filter(|role| !role.is_empty()),
                                        |d, role| d.child(label(role, 9., theme_muted())),
                                    )
                                    .child(
                                        label(
                                            collaboration_message_type(text(
                                                value,
                                                "messageType",
                                                "progress",
                                            )),
                                            8.,
                                            theme_accent(),
                                        )
                                        .px(px(5.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(rgba((theme_accent() << 8) | 0x1a)),
                                    )
                                    .child(label(
                                        collaboration_message_time(text(value, "createdAt", "")),
                                        9.,
                                        theme_muted(),
                                    ))
                                    .when(!recipient.is_empty(), |d| {
                                        d.child(label(format!("发给 {recipient}"), 8., AMBER))
                                    })
                                    .child(div().flex_1())
                                    .when(!thread_id.is_none(), |d| {
                                        d.child(
                                            action(
                                                ("room-message-open-session", index),
                                                "打开关联的 Agent 工作会话",
                                                cx,
                                                move |app, _, cx| {
                                                    app.act(Action::RoomOpenSession(index), cx)
                                                },
                                            )
                                            .child(label("↗", 11., theme_accent())),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .child(text(value, "content", "")),
                            );
                        if let Some(parent) = parent {
                            body = body.child(
                                col()
                                    .w_full()
                                    .gap(px(2.))
                                    .px(px(7.))
                                    .py(px(5.))
                                    .rounded(px(5.))
                                    .bg(rgb(theme_raised()))
                                    .child(label(
                                        format!("回复 {}", text(parent, "senderId", "你")),
                                        9.,
                                        theme_accent(),
                                    ))
                                    .child(label(text(parent, "content", ""), 9., theme_muted())),
                            );
                        }
                        let mentioned = value["mentionedAgentIds"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(serde_json::Value::as_str)
                            .filter_map(|agent_id| {
                                snapshot
                                    .and_then(|snapshot| {
                                        snapshot
                                            .agents
                                            .iter()
                                            .find(|agent| agent["id"].as_str() == Some(agent_id))
                                    })
                                    .map(|agent| text(agent, "name", "Agent"))
                            })
                            .collect::<Vec<_>>();
                        if !mentioned.is_empty() {
                            body = body.child(label(
                                mentioned
                                    .iter()
                                    .map(|name| format!("@{name}"))
                                    .collect::<Vec<_>>()
                                    .join("  "),
                                9.,
                                theme_accent(),
                            ));
                        }
                        if !expected_action.is_empty() {
                            body = body.child(label(format!("↳ {expected_action}"), 9., AMBER));
                        }
                        let mut actions = row().gap(px(12.));
                        actions = actions.child(
                            action(
                                ("room-message-reply", index),
                                "引用回复",
                                cx,
                                move |app, _, cx| app.act(Action::RoomReply(index), cx),
                            )
                            .child(label(
                                "↩ 引用回复",
                                9.,
                                theme_muted(),
                            )),
                        );
                        if thread_id.is_some() {
                            actions = actions.child(
                                action(
                                    ("room-message-open-session-link", index),
                                    format!("打开 {sender_name} 的工作会话"),
                                    cx,
                                    move |app, _, cx| app.act(Action::RoomOpenSession(index), cx),
                                )
                                .child(label(
                                    "↗ 打开工作会话",
                                    9.,
                                    theme_accent(),
                                )),
                            );
                        }
                        body = body.child(actions);
                        let avatar_color = if sender_id == "user" {
                            0x6ee7b7
                        } else {
                            theme_accent()
                        };
                        let message = row()
                            .flex_none()
                            .w_full()
                            .items_start()
                            .gap(px(10.))
                            .px(px(8.))
                            .py(px(7.))
                            .rounded(px(7.))
                            .when(sender_id == "user", |d| {
                                d.bg(rgba((theme_raised() << 8) | 0x40))
                            })
                            .child(
                                div()
                                    .size(px(30.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .bg(rgba((avatar_color << 8) | 0x24))
                                    .child(label(
                                        sender_name.chars().next().unwrap_or('A').to_string(),
                                        12.,
                                        avatar_color,
                                    )),
                            )
                            .child(body);
                        center = center.child(message);
                    }
                }
                if self.room_task_id.is_some() {
                    let mut composer = col()
                        .w_full()
                        .flex_none()
                        .gap(px(6.))
                        .px(px(18.))
                        .pt(px(9.))
                        .pb(px(13.))
                        .bg(rgb(theme_base()))
                        .border_t_1()
                        .border_color(rgba((theme_edge() << 8) | 184));
                    if let Some(reply_id) = self.room_reply_to_id.as_deref()
                        && let Some(reply) = snapshot.and_then(|snapshot| {
                            snapshot
                                .messages
                                .iter()
                                .find(|message| message["id"].as_str() == Some(reply_id))
                        })
                    {
                        let sender_id = text(reply, "senderId", "user");
                        let sender = if sender_id == "user" {
                            "你".to_owned()
                        } else {
                            snapshot
                                .and_then(|snapshot| {
                                    snapshot.agents.iter().find(|agent| {
                                        agent["id"].as_str() == Some(sender_id.as_str())
                                    })
                                })
                                .map_or(sender_id, |agent| text(agent, "name", "Agent"))
                        };
                        composer = composer.child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(px(8.))
                                .px(px(11.))
                                .py(px(7.))
                                .rounded(px(8.))
                                .bg(rgb(theme_raised()))
                                .child(label("↩", 10., theme_accent()))
                                .child(
                                    col()
                                        .flex_1()
                                        .gap(px(2.))
                                        .child(label(format!("回复 {sender}"), 9., theme_accent()))
                                        .child(label(
                                            text(reply, "content", ""),
                                            10.,
                                            theme_muted(),
                                        )),
                                )
                                .child(chip("×", cx, |app, _, cx| {
                                    app.room_reply_to_id = None;
                                    cx.notify();
                                })),
                        );
                    }
                    if self.room_mention_picker_open {
                        let query = self.room_mention_query.to_lowercase();
                        let matches = snapshot
                            .map(|snapshot| {
                                snapshot
                                    .agents
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, agent)| {
                                        query.is_empty()
                                            || text(agent, "name", "")
                                                .to_lowercase()
                                                .contains(&query)
                                            || text(agent, "role", "")
                                                .to_lowercase()
                                                .contains(&query)
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let mut picker = col()
                            .w_full()
                            .flex_none()
                            .id("room-mention-picker")
                            .overflow_y_scroll()
                            .max_h(px(180.))
                            .gap(px(3.))
                            .p(px(7.))
                            .rounded(px(7.))
                            .bg(rgb(theme_raised()))
                            .child(label(
                                if query.is_empty() {
                                    "选择要通知的 Agent"
                                } else {
                                    "匹配的 Agent"
                                },
                                9.,
                                theme_muted(),
                            ));
                        if matches.is_empty() {
                            picker = picker
                                .child(label("没有匹配的 Agent", 9., theme_muted()).p(px(7.)));
                        }
                        for (index, agent) in matches {
                            let agent_id = text(agent, "id", "");
                            let selected = self.room_mentions.contains(&agent_id);
                            let name = text(agent, "name", "Agent");
                            let role = text(agent, "role", "开发");
                            picker = picker.child(
                                action(
                                    ("room-mention-agent", index),
                                    format!("通知 {name}"),
                                    cx,
                                    move |app, _, cx| app.act(Action::RoomMention(index), cx),
                                )
                                .justify_start()
                                .h(px(29.))
                                .px(px(7.))
                                .rounded(px(5.))
                                .when(selected, |d| d.bg(rgba((theme_accent() << 8) | 0x1c)))
                                .child(
                                    div()
                                        .size(px(21.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .bg(rgba((theme_accent() << 8) | 0x1f))
                                        .child(label(
                                            name.chars().next().unwrap_or('A').to_string(),
                                            9.,
                                            theme_accent(),
                                        )),
                                )
                                .child(label(name, 9., theme_text()))
                                .child(label(role, 8., theme_muted()).flex_1())
                                .when(selected, |d| d.child(label("✓", 9., 0x6ee7b7))),
                            );
                        }
                        composer = composer.child(picker);
                    }
                    let lines = self
                        .room_message
                        .lines()
                        .count()
                        .max(self.room_message.chars().count().div_ceil(68))
                        .clamp(1, 5);
                    let input_height = (34. + (lines.saturating_sub(1) as f32 * 16.)).min(98.);
                    let mut editor = row()
                        .items_end()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(10.))
                        .bg(rgb(theme_panel()))
                        .border_1()
                        .border_color(rgb(theme_edge()))
                        .child(
                            div()
                                .h(px(input_height))
                                .flex_1()
                                .min_w_0()
                                .child(self.input(
                                    Field::RoomMessage,
                                    "发送到任务频道，输入 @ 选择 Agent",
                                    cx,
                                )),
                        );
                    editor = editor.child(
                        action("room-mention-toggle", "提及 Agent", cx, |app, _, cx| {
                            app.act(Action::RoomToggleMention, cx)
                        })
                        .size(px(27.))
                        .rounded(px(7.))
                        .child(label("@", 14., theme_accent())),
                    );
                    editor = editor.child(
                        action(
                            "room-send-message",
                            "发送讨论消息",
                            cx,
                            |app, _, cx| app.act(Action::RoomSend, cx),
                        )
                        .size(px(27.))
                        .rounded(px(7.))
                        .bg(rgb(theme_accent()))
                        .child(label("↑", 13., theme_base()).font_weight(Weight::BOLD)),
                    );
                    composer = composer.child(editor).child(
                        row()
                            .gap(px(5.))
                            .child(label("消息会按时间出现在协作频道", 9., theme_muted()))
                            .when(!self.room_mentions.is_empty(), |d| {
                                d.child(label(
                                    format!("· 将通知 {} 位 Agent", self.room_mentions.len()),
                                    9.,
                                    theme_accent(),
                                ))
                            })
                            .child(div().flex_1())
                            .child(label("⌘ Return 发送", 9., theme_muted())),
                    );
                    discussion_composer = Some(composer);
                }
            }
            RoomSection::Agents => {
                center = center
                    .child(label("Agent roster", 14., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "当前工作区中可参与任务的 Agent。",
                        10.,
                        theme_muted(),
                    ));
                if let Some(agents) = snapshot.map(|snapshot| &snapshot.agents) {
                    if agents.is_empty() {
                        center = center.child(
                            label("还没有加入 Agent。点击右上角邀请角色。", 10., theme_muted())
                                .py(px(16.)),
                        );
                    }
                    for (index, value) in agents.iter().enumerate() {
                        center = center.child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(px(11.))
                                .p(px(12.))
                                .rounded(px(10.))
                                .bg(rgb(theme_panel()))
                                .border_1()
                                .border_color(rgba((theme_edge() << 8) | 184))
                                .child(
                                    div()
                                        .w(px(32.))
                                        .h(px(32.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .bg(rgba((theme_accent() << 8) | 0x29))
                                        .child(
                                            label(
                                                text(value, "name", "Agent")
                                                    .chars()
                                                    .take(1)
                                                    .collect::<String>(),
                                                13.,
                                                theme_accent(),
                                            )
                                            .font_weight(Weight::SEMIBOLD),
                                        ),
                                )
                                .child(
                                    col()
                                        .flex_1()
                                        .gap(px(3.))
                                        .child(
                                            label(text(value, "name", "Agent"), 11., theme_text())
                                                .font_weight(Weight::SEMIBOLD),
                                        )
                                        .child(label(
                                            format!(
                                                "{} · {}",
                                                text(value, "role", "开发"),
                                                text(value, "capability", "")
                                            ),
                                            9.,
                                            theme_muted(),
                                        )),
                                )
                                .child(label(text(value, "status", "空闲"), 9., theme_muted()))
                                .when(self.room_task_id.is_some(), |d| {
                                    d.child(
                                        action(
                                            ("room-agent-edit", index),
                                            "仅编辑当前频道角色",
                                            cx,
                                            move |app, _, cx| {
                                                app.act(Action::RoomProfileEdit(index), cx)
                                            },
                                        )
                                        .px(px(7.))
                                        .child(label(
                                            "编辑",
                                            9.,
                                            theme_accent(),
                                        )),
                                    )
                                }),
                        );
                    }
                }
            }
            RoomSection::Artifacts => {
                center = center
                    .child(label("共享产物", 14., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label("正式任务提交的需求、架构、代码、测试和发布产物会出现在这里。就绪前版本保持不可变。", 10., theme_muted()))
                    .child(input_box(self, Field::RoomReviewComment, "填写返修意见", 35., cx));
                if let Some(items) = snapshot.map(|snapshot| &snapshot.artifacts) {
                    if items.is_empty() {
                        center = center
                            .child(label("当前没有共享产物。", 10., theme_muted()).py(px(16.)));
                    }
                    for (index, value) in items.iter().enumerate() {
                        let id = text(value, "id", "");
                        let detail = self.room_artifact_details.get(&id);
                        let expanded = detail.is_some();
                        let mut card = col()
                            .w_full()
                            .gap(px(6.))
                            .p(px(11.))
                            .rounded(px(9.))
                            .bg(rgb(theme_panel()))
                            .border_1()
                            .border_color(rgba((theme_edge() << 8) | 184))
                            .child(
                                row()
                                    .child(
                                        label(
                                            text(value, "title", "未命名产物"),
                                            11.,
                                            theme_text(),
                                        )
                                        .font_weight(Weight::SEMIBOLD)
                                        .flex_1(),
                                    )
                                    .child(label(text(value, "status", "草稿"), 9., theme_muted())),
                            )
                            .child(
                                label(
                                    format!(
                                        "{} · v{}",
                                        text(value, "artifactType", "generic"),
                                        value["latestVersion"].as_i64().unwrap_or(1)
                                    ),
                                    9.,
                                    theme_muted(),
                                )
                                .font_family(MONO),
                            )
                            .child(
                                action(
                                    ("room-artifact-load", index),
                                    if expanded {
                                        "收起产物内容"
                                    } else {
                                        "查看产物内容"
                                    },
                                    cx,
                                    move |app, _, cx| app.act(Action::RoomArtifactLoad(index), cx),
                                )
                                .justify_start()
                                .child(label(
                                    if expanded {
                                        "收起产物内容⌃"
                                    } else {
                                        "查看产物内容⌄"
                                    },
                                    9.,
                                    theme_accent(),
                                )),
                            );
                        if let Some(content) = detail
                            .and_then(|detail| detail["versions"].as_array())
                            .and_then(|versions| versions.last())
                            .and_then(|version| version["content"].as_str())
                        {
                            card = card.child(
                                div()
                                    .w_full()
                                    .max_h(px(280.))
                                    .id(("room-artifact-content", index))
                                    .overflow_y_scroll()
                                    .p(px(9.))
                                    .rounded(px(7.))
                                    .bg(rgb(theme_base()))
                                    .child(
                                        label(content.to_owned(), 9., theme_text())
                                            .font_family(MONO),
                                    ),
                            );
                        }
                        if text(value, "status", "") == "pending_review" {
                            card =
                                card.child(
                                    row()
                                        .gap(px(6.))
                                        .child(
                                            action(
                                                ("room-artifact-accept", index),
                                                "接受产物",
                                                cx,
                                                move |app, _, cx| {
                                                    app.act(
                                                        Action::RoomArtifactReview(
                                                            index, "accepted",
                                                        ),
                                                        cx,
                                                    )
                                                },
                                            )
                                            .px(px(7.))
                                            .child(label("接受", 9., 0x6ee7b7)),
                                        )
                                        .child(
                                            action(
                                                ("room-artifact-request-changes", index),
                                                "要求修改产物",
                                                cx,
                                                move |app, _, cx| {
                                                    app.act(
                                                        Action::RoomArtifactReview(
                                                            index,
                                                            "changes_requested",
                                                        ),
                                                        cx,
                                                    )
                                                },
                                            )
                                            .px(px(7.))
                                            .child(label("要求修改", 9., AMBER)),
                                        ),
                                );
                        }
                        center = center.child(card);
                    }
                }
            }
            RoomSection::Memory => {
                center = center
                    .child(label("项目记忆", 14., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "Agent 提议的项目约定会先等待用户或授权评审 Agent 确认。",
                        10.,
                        theme_muted(),
                    ));
                if let Some(items) = snapshot.map(|snapshot| &snapshot.memories) {
                    for (index, value) in items.iter().enumerate() {
                        let mut card = col()
                            .w_full()
                            .gap(px(7.))
                            .p(px(11.))
                            .rounded(px(9.))
                            .bg(rgb(theme_panel()))
                            .child(label(text(value, "content", "记忆提议"), 10., theme_text()))
                            .child(
                                row()
                                    .child(
                                        label(
                                            format!(
                                                "{} · {}",
                                                text(value, "scope", "project"),
                                                text(value, "status", "proposed")
                                            ),
                                            9.,
                                            theme_muted(),
                                        )
                                        .font_family(MONO),
                                    )
                                    .child(div().flex_1()),
                            );
                        if text(value, "status", "") == "proposed" {
                            card = card.child(
                                row()
                                    .gap(px(6.))
                                    .child(
                                        action(
                                            ("room-memory-accept", index),
                                            "接受项目记忆",
                                            cx,
                                            move |app, _, cx| {
                                                app.act(
                                                    Action::RoomMemoryResolve(index, "accepted"),
                                                    cx,
                                                )
                                            },
                                        )
                                        .px(px(7.))
                                        .child(label("接受", 9., 0x6ee7b7)),
                                    )
                                    .child(
                                        action(
                                            ("room-memory-reject", index),
                                            "拒绝项目记忆",
                                            cx,
                                            move |app, _, cx| {
                                                app.act(
                                                    Action::RoomMemoryResolve(index, "rejected"),
                                                    cx,
                                                )
                                            },
                                        )
                                        .px(px(7.))
                                        .child(label("拒绝", 9., 0xf87171)),
                                    ),
                            );
                        }
                        center = center.child(card);
                    }
                }
                if let Some(items) = snapshot.map(|snapshot| &snapshot.long_term_memories) {
                    for (index, value) in items.iter().enumerate() {
                        center = center.child(
                            col()
                                .w_full()
                                .gap(px(7.))
                                .p(px(11.))
                                .rounded(px(9.))
                                .bg(rgba((theme_accent() << 8) | 0x10))
                                .child(label(text(value, "content", "长期记忆"), 10., theme_text()))
                                .child(
                                    row()
                                        .child(
                                            label(
                                                text(value, "scope", "project"),
                                                9.,
                                                theme_muted(),
                                            )
                                            .font_family(MONO),
                                        )
                                        .child(div().flex_1())
                                        .child(
                                            action(
                                                ("room-memory-revoke", index),
                                                "撤销项目记忆",
                                                cx,
                                                move |app, _, cx| {
                                                    app.act(Action::RoomMemoryRevoke(index), cx)
                                                },
                                            )
                                            .px(px(7.))
                                            .child(label("撤销", 9., AMBER)),
                                        ),
                                ),
                        );
                    }
                }
            }
            RoomSection::Timeline => {
                center = center
                    .child(label("协作时间线", 14., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "任务事件与 Agent 运行记录按时间排列。",
                        10.,
                        theme_muted(),
                    ));
                if let Some(items) = snapshot.map(|snapshot| &snapshot.events) {
                    for value in items.iter().rev().take(80) {
                        center = center.child(entry(
                            text(value, "eventType", "活动"),
                            format!(
                                "r{} · {}",
                                value["revision"].as_i64().unwrap_or_default(),
                                text(value, "reason", "系统记录")
                            ),
                        ));
                    }
                }
                center = center.child(
                    label("运行记录", 12., theme_text())
                        .font_weight(Weight::SEMIBOLD)
                        .mt(px(8.)),
                );
                if let Some(items) = snapshot.map(|snapshot| &snapshot.runs) {
                    for value in items.iter().rev().take(100) {
                        let status = text(value, "status", "未知");
                        center = center.child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(px(8.))
                                .p(px(10.))
                                .rounded(px(8.))
                                .bg(rgb(theme_panel()))
                                .child(label(
                                    status.clone(),
                                    10.,
                                    if status == "completed" {
                                        0x6ee7b7
                                    } else if status == "failed" {
                                        0xf87171
                                    } else {
                                        theme_text()
                                    },
                                ))
                                .child(
                                    label(text(value, "taskId", "未关联任务"), 9., theme_muted())
                                        .font_family(MONO)
                                        .truncate(),
                                )
                                .child(div().flex_1())
                                .child(label(
                                    format!("尝试 {}", value["attempt"].as_i64().unwrap_or(1)),
                                    9.,
                                    theme_muted(),
                                )),
                        );
                    }
                }
            }
            RoomSection::Capabilities => {
                center = center
                    .child(label("内部能力包", 14., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "登记 Agent、工具和策略能力，保留不可变版本并检查依赖。",
                        10.,
                        theme_muted(),
                    ));
                if let Some(items) = snapshot.map(|snapshot| &snapshot.plugins) {
                    if items.is_empty() {
                        center = center.child(
                            label("当前项目没有内部能力包。", 10., theme_muted()).py(px(16.)),
                        );
                    }
                    for (index, value) in items.iter().enumerate() {
                        let id = text(value, "id", "未知能力包");
                        let manifest = &value["manifest"];
                        let enabled = value["enabled"].as_bool().unwrap_or(false);
                        let capabilities = manifest["capabilities"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                        let task_capabilities = value["taskCapabilities"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                        let versions = value["versions"].as_array().cloned().unwrap_or_default();
                        let mut card = col()
                            .w_full()
                            .gap(px(7.))
                            .p(px(12.))
                            .rounded(px(10.))
                            .bg(rgb(theme_panel()))
                            .border_1()
                            .border_color(rgba((theme_edge() << 8) | 184))
                            .child(
                                row()
                                    .child(
                                        col()
                                            .flex_1()
                                            .gap(px(2.))
                                            .child(
                                                label(
                                                    text(manifest, "name", &id),
                                                    11.,
                                                    theme_text(),
                                                )
                                                .font_weight(Weight::SEMIBOLD),
                                            )
                                            .child(
                                                label(
                                                    format!(
                                                        "{id} · v{}",
                                                        text(manifest, "version", "未知")
                                                    ),
                                                    9.,
                                                    theme_muted(),
                                                )
                                                .font_family(MONO),
                                            ),
                                    )
                                    .child(
                                        action(
                                            ("room-plugin-enabled", index),
                                            if enabled {
                                                "停用能力包"
                                            } else {
                                                "启用能力包"
                                            },
                                            cx,
                                            move |app, _, cx| {
                                                app.act(
                                                    Action::RoomPluginEnabled(index, !enabled),
                                                    cx,
                                                )
                                            },
                                        )
                                        .px(px(8.))
                                        .child(label(
                                            if enabled { "已启用" } else { "启用" },
                                            9.,
                                            if enabled {
                                                theme_accent()
                                            } else {
                                                theme_muted()
                                            },
                                        )),
                                    ),
                            );
                        if !capabilities.is_empty() {
                            let names = capabilities
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("、");
                            card = card.child(label(format!("能力  {names}"), 9., theme_muted()));
                        }
                        let dependencies = manifest["dependencies"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                        if !dependencies.is_empty() {
                            let names = dependencies
                                .iter()
                                .map(|value| text(value, "id", "未知"))
                                .collect::<Vec<_>>()
                                .join("、");
                            card = card.child(label(format!("依赖  {names}"), 9., theme_muted()));
                        }
                        if self.room_task_id.is_some() {
                            let task_enabled = value["taskEnabled"].as_bool().unwrap_or(false);
                            card = card.child(
                                action(
                                    ("room-plugin-task-enabled", index),
                                    "在当前任务启用能力包",
                                    cx,
                                    move |app, _, cx| {
                                        app.act(
                                            Action::RoomPluginTaskEnabled(index, !task_enabled),
                                            cx,
                                        )
                                    },
                                )
                                .justify_start()
                                .child(label(
                                    format!(
                                        "{}  当前任务范围",
                                        if task_enabled { "☑" } else { "□" }
                                    ),
                                    9.,
                                    if enabled { theme_text() } else { theme_muted() },
                                )),
                            );
                            if task_enabled {
                                for (capability_index, capability) in
                                    capabilities.iter().enumerate()
                                {
                                    let name = capability.as_str().unwrap_or("未知能力").to_owned();
                                    let selected = task_capabilities
                                        .iter()
                                        .any(|value| value.as_str() == Some(name.as_str()));
                                    card = card.child(
                                        action(
                                            (
                                                "room-plugin-capability",
                                                index * 1000 + capability_index,
                                            ),
                                            format!("切换 {name}"),
                                            cx,
                                            move |app, _, cx| {
                                                app.act(
                                                    Action::RoomPluginCapability(
                                                        index,
                                                        capability_index,
                                                        !selected,
                                                    ),
                                                    cx,
                                                )
                                            },
                                        )
                                        .justify_start()
                                        .child(label(
                                            format!("{}  {name}", if selected { "☑" } else { "□" }),
                                            9.,
                                            theme_muted(),
                                        )),
                                    );
                                }
                            }
                        } else {
                            card = card.child(label(
                                "选择任务后，可以收窄该任务可用的能力。",
                                9.,
                                theme_muted(),
                            ));
                        }
                        let version_names = versions
                            .iter()
                            .map(|value| text(value, "version", "未知"))
                            .collect::<Vec<_>>()
                            .join("、");
                        card = card.child(
                            row()
                                .child(
                                    label(format!("历史版本  {version_names}"), 9., theme_muted())
                                        .font_family(MONO)
                                        .flex_1(),
                                )
                                .child(
                                    action(
                                        ("room-plugin-rollback", index),
                                        "回滚到上一版本",
                                        cx,
                                        move |app, _, cx| {
                                            app.act(Action::RoomPluginRollback(index), cx)
                                        },
                                    )
                                    .px(px(7.))
                                    .child(label(
                                        "回滚",
                                        9.,
                                        theme_accent(),
                                    )),
                                ),
                        );
                        center = center.child(card);
                    }
                }
            }
        }
        let mut right = col().w_full().gap(px(13.)).p(px(14.));
        let heading = |title: &'static str, count: usize, ink: u32| {
            row()
                .justify_between()
                .child(label(title, 11., theme_text()).font_weight(Weight::SEMIBOLD))
                .child(label(count.to_string(), 9., ink).font_family(MONO))
        };
        let rule = || div().h(px(1.)).w_full().bg(rgb(theme_edge()));
        if discussion {
            let agents = snapshot.map_or(&[][..], |s| s.agents.as_slice());
            right = right.child(heading("成员", agents.len(), theme_muted()));
            for (index, agent) in agents.iter().enumerate() {
                let name = text(agent, "name", "Agent");
                let agent_id = text(agent, "id", "");
                let run = snapshot.and_then(|s| {
                    s.runs
                        .iter()
                        .filter(|r| {
                            r["taskId"].as_str() == self.room_task_id.as_deref()
                                && r["agentId"] == agent_id
                        })
                        .max_by_key(|r| r["createdAt"].as_str().unwrap_or_default())
                });
                let mut member = row()
                    .gap(px(8.))
                    .child(
                        row()
                            .size(px(27.))
                            .flex_none()
                            .justify_center()
                            .rounded_full()
                            .bg(rgba((theme_accent() << 8) | 36))
                            .child(label(
                                name.chars().take(1).collect::<String>(),
                                11.,
                                theme_accent(),
                            )),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(px(2.))
                            .child(label(name, 10., theme_text()).font_weight(Weight::MEDIUM))
                            .child(label(text(agent, "role", ""), 8., theme_muted())),
                    );
                if task.is_some() {
                    member = member.child(
                        action(
                            ("edit-channel-agent", index),
                            "仅编辑当前频道角色",
                            cx,
                            move |a, _, cx| a.act(Action::RoomProfileEdit(index), cx),
                        )
                        .size(px(18.))
                        .child(self.art.element(
                            Art::Symbol("pencil", 9, theme_muted()),
                            14.,
                            14.,
                            window,
                        )),
                    );
                }
                if let Some(run) = run {
                    member = member.child(div().size(px(5.)).rounded_full().bg(rgb(
                        if run["status"] == "running" {
                            0x4ade80
                        } else {
                            theme_muted()
                        },
                    )));
                    if let Some(id) = run["input"]["sessionThreadId"].as_str().map(str::to_owned) {
                        member = member.child(
                            action(
                                ("agent-thread", index),
                                "打开工作会话",
                                cx,
                                move |a, _, cx| {
                                    a.room_open_thread(agent_id.clone(), id.clone(), cx)
                                },
                            )
                            .child(self.art.element(
                                Art::Symbol("arrow.up.right.square", 10, theme_accent()),
                                16.,
                                16.,
                                window,
                            )),
                        );
                    }
                }
                right = right.child(member);
            }
            right = right.child(rule());
            if let Some(t) = task {
                right = right
                    .child(label("频道详情", 11., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(
                        div()
                            .text_color(rgb(theme_muted()))
                            .text_size(px(9.))
                            .child(if t.objective.is_empty() {
                                "还没有任务说明".to_string()
                            } else {
                                t.objective.clone()
                            }),
                    );
                for (count, description) in [
                    (t.success_conditions.len(), "项成功条件"),
                    (t.required_artifacts.len(), "种必需产物"),
                ] {
                    if count > 0 {
                        right =
                            right.child(label(format!("{count} {description}"), 9., theme_muted()));
                    }
                }
            }
            right = right
                .child(rule())
                .child(heading("待处理事项", inbox, AMBER));
        } else {
            right =
                right.child(label("人工收件箱", 12., theme_text()).font_weight(Weight::SEMIBOLD));
        }
        if inbox == 0 {
            right = right.child(label(
                if discussion {
                    "暂无人工审批"
                } else {
                    "没有待处理事项"
                },
                9.,
                theme_muted(),
            ));
        }
        if let Some(snapshot) = snapshot {
            for (index, value) in snapshot.approvals.iter().take(8).enumerate() {
                right = right.child(
                    col()
                        .gap(px(5.))
                        .p(px(9.))
                        .rounded(px(7.))
                        .bg(rgb(theme_raised()))
                        .child(label(
                            text(value, "title", "需要确认的操作"),
                            11.,
                            theme_text(),
                        ))
                        .child(label(text(value, "detail", ""), 10., theme_muted()))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(
                                    action(
                                        ("room-approve", index),
                                        "批准",
                                        cx,
                                        move |app, _, cx| {
                                            app.act(Action::RoomApproval(index, true), cx);
                                        },
                                    )
                                    .px(px(7.))
                                    .child(label("批准", 10., 0x6ee7b7)),
                                )
                                .child(
                                    action(
                                        ("room-reject", index),
                                        "拒绝",
                                        cx,
                                        move |app, _, cx| {
                                            app.act(Action::RoomApproval(index, false), cx);
                                        },
                                    )
                                    .px(px(7.))
                                    .child(label("拒绝", 10., 0xf87171)),
                                ),
                        ),
                );
            }
            if !discussion {
                right = right
                    .child(
                        div()
                            .h(px(1.))
                            .w_full()
                            .bg(rgba((theme_edge() << 8) | 0xd9)),
                    )
                    .child(label("最近活动", 12., theme_text()).font_weight(Weight::SEMIBOLD));
                for value in snapshot.events.iter().rev().take(10) {
                    right = right.child(entry(
                        text(value, "eventType", "活动"),
                        text(value, "reason", "系统记录"),
                    ));
                }
            }
        }
        let center = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .id(("room-main-scroll", self.room_section as usize))
            .overflow_y_scroll()
            .when(discussion, |d| d.track_scroll(&self.room_scroll))
            .child(center);
        let main = col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .when_some(channel_header, |d, header| d.child(header))
            .child(center)
            .when_some(discussion_composer, |d, composer| d.child(composer));
        let right = div()
            .w(px(right_width))
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(rgb(theme_edge()))
            .id("room-inbox-scroll")
            .overflow_y_scroll()
            .child(right);
        let mut page = col().min_w(px(min_width)).w_full().h_full().child(header);
        if self.room_agent_menu {
            let mut menu = row()
                .w_full()
                .flex_none()
                .items_center()
                .gap(px(7.))
                .px(px(17.))
                .py(px(7.))
                .bg(rgb(theme_raised()))
                .border_b_1()
                .border_color(rgb(theme_edge()))
                .child(label("选择 Agent", 10., theme_muted()));
            if let Some(agents) = snapshot.map(|snapshot| &snapshot.agents) {
                for (index, agent) in agents.iter().enumerate() {
                    let name = text(agent, "name", "Agent");
                    let role = text(agent, "role", "开发");
                    menu = menu.child(
                        action(
                            ("room-run-agent", index),
                            format!("以 {name} 启动任务"),
                            cx,
                            move |app, _, cx| app.act(Action::RoomStartAgent(index), cx),
                        )
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .bg(rgb(theme_panel()))
                        .child(label(
                            format!("{name} · {role}"),
                            9.,
                            theme_text(),
                        )),
                    );
                }
            }
            page = page.child(menu);
        }
        let columns = row()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(left)
            .child(main)
            .child(right);
        div().size_full().child(
            div()
                .id("room-width")
                .size_full()
                .overflow_x_scroll()
                .child(page.child(columns)),
        )
    }
    pub(super) fn overlay(
        &mut self,
        panel: Panel,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut shade = div()
            .absolute()
            .inset_0()
            .occlude()
            // Match the sRGB bytes used by Core Animation after premultiplication.
            .bg(if self.art.popup.active() || panel == Panel::Resources {
                rgba(0)
            } else if panel == Panel::Scheduled {
                rgba(0x0000001f)
            } else if matches!(panel, Panel::Overview | Panel::Usage | Panel::Room) {
                rgba(0x00000038)
            } else if panel == Panel::Tools {
                rgba(0x00000069)
            } else if matches!(
                panel,
                Panel::Prompts
                    | Panel::NewProject
                    | Panel::Summary
                    | Panel::SessionUsage
                    | Panel::SessionMenu
                    | Panel::ProjectMenu
            ) {
                rgba(0)
            } else {
                if theme_palette().light {
                    rgba(0x0000002e)
                } else {
                    gpui::Rgba {
                        r: 5. / 140.,
                        g: 6. / 140.,
                        b: 8. / 140.,
                        a: 140. / 255.,
                    }
                }
            })
            .child(div().absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |a, _, _, cx| {
                    a.act(Action::Panel(panel), cx);
                    cx.stop_propagation();
                }),
            ));
        shade = self.mask_panels(shade, 1, cx);
        if panel == Panel::Tools {
            return shade.child(self.wheel(w, h, window, cx));
        }
        if panel == Panel::Resources {
            return shade.child(self.resource_card(w, h, cx));
        }
        if panel == Panel::Summary {
            return shade.child(self.summary_view(h, window, cx));
        }
        if panel == Panel::SessionUsage {
            return shade.child(self.session_usage_view(w, window, cx));
        }
        if panel == Panel::Handoff {
            return shade.child(self.handoff_view(w, h, window, cx));
        }
        if panel == Panel::SessionMenu {
            return self.session_menu_view(shade, w, h, window, cx);
        }
        if panel == Panel::ProjectMenu {
            return self.project_menu_view(shade, w, h, cx);
        }
        if panel == Panel::Rename {
            return shade.child(self.rename_view(w, h, window, cx));
        }
        if panel == Panel::NewProject {
            return self.project_launcher(shade, w, window, cx);
        }
        if panel == Panel::Archive {
            return self.archive_panel(shade, w, h, window, cx);
        }
        if panel == Panel::Prompts {
            return shade.child(self.prompt_drawer(w, window, cx));
        }
        if panel == Panel::Scheduled {
            return self.schedule_page(shade, w, h, window, cx);
        }
        if panel == Panel::Commands {
            return shade.child(self.command_panel(w, h, window, cx));
        }
        let layout = Layout::new(self, w, h);
        let frame = col()
            .absolute()
            .occlude()
            .top(px(44.))
            .right(px(6.))
            .w(px(layout.width))
            .h(px((h - 78.).max(1.)))
            .rounded(px(16.))
            .overflow_hidden()
            .bg(rgb(if panel == Panel::Room {
                theme_base()
            } else {
                theme_panel()
            }))
            .border_1()
            .border_color(rgb(theme_edge()))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(-12.), rgba(0x00000061).into())
                    .blur_radius(px(24.)),
            ]);
        let mut list = col()
            .id("panel-rows")
            .overflow_y_scroll()
            .flex_1()
            .gap(px(6.));
        match panel {
            Panel::Overview => {
                list = list
                    .track_scroll(&self.overview_scroll)
                    .child(self.overview_page(layout.width, window, cx));
            }
            Panel::Usage => {
                list = list.child(self.usage_page(layout.width, window, cx));
            }
            Panel::Room => {}
            _ => unreachable!(),
        }
        shade = shade.child(if panel == Panel::Room {
            frame.child(self.room_page(layout.width, window, cx))
        } else {
            frame.child(list)
        });
        if panel == Panel::Room && self.room_form {
            const ARTIFACTS: [(&str, &str); 9] = [
                ("requirement", "需求"),
                ("architecture", "架构"),
                ("code_change", "代码变更"),
                ("test_report", "测试报告"),
                ("security_report", "安全报告"),
                ("research", "研究"),
                ("release", "发布"),
                ("retrospective", "复盘"),
                ("generic", "其他交付"),
            ];
            let form_height = (h - 40.).min(if self.room_formal { 670. } else { 500. });
            let mut form = col()
                .id("room-task-composer")
                .w(px(560.))
                .h(px(form_height))
                .overflow_y_scroll()
                .gap(px(13.))
                .p(px(22.))
                .rounded(px(16.))
                .bg(rgb(theme_panel()))
                .border_1()
                .border_color(rgb(theme_edge()))
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .child(
                            label("创建协作任务", 17., theme_text())
                                .font_weight(Weight::SEMIBOLD),
                        )
                        .child(div().flex_1())
                        .child(
                            action("room-form-close", "取消", cx, |app, _, cx| {
                                app.room_form = false;
                                app.focus(Field::None);
                                cx.notify();
                            })
                            .px(px(9.))
                            .h(px(28.))
                            .child(label("取消", 12., theme_text())),
                        ),
                )
                .child(label(
                    "正式任务会在完成前检查成功条件、必需产物和评审状态。探索任务可以只保留会话结果。",
                    12.,
                    theme_muted(),
                ))
                .child(input_box(
                    self,
                    Field::RoomTitle,
                    "任务名称",
                    34.,
                    cx,
                ))
                .child(input_box(
                    self,
                    Field::RoomObjective,
                    "目标和背景",
                    92.,
                    cx,
                ));
            let mut task_options = row().gap(px(6.));
            for (index, (formal, title)) in [(true, "正式任务"), (false, "探索任务")]
                .into_iter()
                .enumerate()
            {
                let selected = self.room_formal == formal;
                task_options = task_options.child(
                    action(("room-form-kind", index), title, cx, move |app, _, cx| {
                        app.room_formal = formal;
                        cx.notify();
                    })
                    .px(px(10.))
                    .h(px(29.))
                    .rounded(px(8.))
                    .bg(if selected {
                        rgba((theme_accent() << 8) | 0x24)
                    } else {
                        rgba((theme_edge() << 8) | 0x88)
                    })
                    .child(label(
                        title,
                        10.,
                        if selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    )),
                );
            }
            task_options = task_options.child(div().flex_1());
            for (index, (risk, title)) in
                [("low", "低风险"), ("normal", "普通"), ("high", "高风险")]
                    .into_iter()
                    .enumerate()
            {
                let selected = self.room_risk == risk;
                task_options = task_options.child(
                    action(("room-form-risk", index), title, cx, move |app, _, cx| {
                        app.room_risk = risk.into();
                        cx.notify();
                    })
                    .px(px(7.))
                    .h(px(27.))
                    .rounded(px(7.))
                    .bg(if selected {
                        rgba((theme_edge() << 8) | 0xff)
                    } else {
                        rgba(0x00000000)
                    })
                    .child(label(
                        title,
                        11.,
                        if selected {
                            theme_text()
                        } else {
                            theme_muted()
                        },
                    )),
                );
            }
            form = form.child(task_options);
            let workspace_options = [
                ("read_only", "只读项目目录"),
                ("shared_write", "授权共享写入"),
                ("worktree", "独立 Worktree"),
            ];
            let mut workspace = row().gap(px(5.));
            for (index, (mode, title)) in workspace_options.into_iter().enumerate() {
                let selected = self.room_workspace_mode == mode;
                workspace = workspace.child(
                    action(
                        ("room-form-workspace", index),
                        title,
                        cx,
                        move |app, _, cx| {
                            app.room_workspace_mode = mode.into();
                            app.room_worktree_enabled = mode == "worktree";
                            cx.notify();
                        },
                    )
                    .flex_1()
                    .justify_center()
                    .h(px(30.))
                    .rounded(px(7.))
                    .bg(if selected {
                        rgba((theme_accent() << 8) | 0x22)
                    } else {
                        rgba((theme_edge() << 8) | 0x88)
                    })
                    .child(label(
                        title,
                        11.,
                        if selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    )),
                );
            }
            form = form.child(workspace);
            form = form
                .child(
                    action(
                        "room-form-worktree",
                        "为代码 Agent 开启独立 Worktree",
                        cx,
                        |app, _, cx| {
                            app.room_worktree_enabled = !app.room_worktree_enabled;
                            app.room_workspace_mode = if app.room_worktree_enabled {
                                "worktree".into()
                            } else if app.room_workspace_mode == "worktree" {
                                "shared_write".into()
                            } else {
                                app.room_workspace_mode.clone()
                            };
                            cx.notify();
                        },
                    )
                    .justify_start()
                    .gap(px(8.))
                    .h(px(26.))
                    .child(label(
                        if self.room_worktree_enabled {
                            "☑"
                        } else {
                            "□"
                        },
                        13.,
                        if self.room_worktree_enabled {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    ))
                    .child(label(
                        "为代码 Agent 开启独立 Worktree",
                        11.,
                        theme_text(),
                    )),
                )
                .child(label(
                    if self.room_worktree_enabled {
                        "任务创建者显式开启后，Agent 需要把创建的 Worktree 绑定到此任务。"
                    } else {
                        "默认使用项目目录策略，不自动创建 Worktree。"
                    },
                    11.,
                    theme_muted(),
                ));
            if self.room_formal {
                form = form
                    .child(input_box(
                        self,
                        Field::RoomSuccess,
                        "成功条件，用逗号分隔",
                        34.,
                        cx,
                    ))
                    .child(label("必需产物", 11., theme_text()).font_weight(Weight::MEDIUM));
                for (row_index, items) in ARTIFACTS.chunks(3).enumerate() {
                    let mut choices = row().gap(px(6.));
                    for (column, (id, title)) in items.iter().copied().enumerate() {
                        let bit = 1u16 << (row_index * 3 + column);
                        let selected = self.room_required_artifacts & bit != 0;
                        choices = choices.child(
                            action(
                                ("room-form-artifact", row_index * 3 + column),
                                title,
                                cx,
                                move |app, _, cx| {
                                    app.room_required_artifacts ^= bit;
                                    cx.notify();
                                },
                            )
                            .flex_1()
                            .justify_center()
                            .h(px(28.))
                            .rounded(px(7.))
                            .bg(if selected {
                                rgba((theme_accent() << 8) | 0x22)
                            } else {
                                rgba((theme_edge() << 8) | 0x88)
                            })
                            .child(label(
                                if selected {
                                    format!("✓ {title}")
                                } else {
                                    title.into()
                                },
                                11.,
                                if selected {
                                    theme_accent()
                                } else {
                                    theme_muted()
                                },
                            )),
                        );
                        let _ = id;
                    }
                    form = form.child(choices);
                }
                form = form.child(
                    action(
                        "room-form-auto-complete",
                        "允许符合策略的低风险自动完成",
                        cx,
                        |app, _, cx| {
                            app.room_auto_complete_allowed = !app.room_auto_complete_allowed;
                            cx.notify();
                        },
                    )
                    .justify_start()
                    .gap(px(8.))
                    .h(px(30.))
                    .child(label(
                        if self.room_auto_complete_allowed {
                            "☑"
                        } else {
                            "□"
                        },
                        13.,
                        if self.room_auto_complete_allowed {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    ))
                    .child(label(
                        "允许符合策略的低风险自动完成",
                        11.,
                        theme_text(),
                    )),
                );
            }
            let can_create = !self.room_title.trim().is_empty()
                && !self.room_objective.trim().is_empty()
                && (!self.room_formal
                    || (!self.room_success.trim().is_empty() && self.room_required_artifacts != 0));
            let create_button = if can_create {
                action("room-form-create", "创建任务", cx, |app, _, cx| {
                    app.act(Action::RoomCreate, cx)
                })
                .px(px(12.))
                .h(px(34.))
                .rounded(px(8.))
                .bg(rgb(theme_accent()))
                .child(label("创建任务", 12., theme_base()))
                .into_any_element()
            } else {
                row()
                    .id("room-form-create-disabled")
                    .role(Role::Button)
                    .aria_label("创建任务")
                    .justify_center()
                    .px(px(12.))
                    .h(px(34.))
                    .rounded(px(8.))
                    .bg(rgb(theme_accent()))
                    .opacity(0.4)
                    .child(label("创建任务", 12., theme_base()))
                    .into_any_element()
            };
            form = form.child(
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        action("room-form-cancel", "取消", cx, |app, _, cx| {
                            app.room_form = false;
                            app.focus(Field::None);
                            cx.notify();
                        })
                        .px(px(9.))
                        .h(px(32.))
                        .child(label("取消", 12., theme_text())),
                    )
                    .child(create_button),
            );
            let close = cx.listener(|app, _, _, cx| {
                app.room_form = false;
                app.focus(Field::None);
                cx.notify();
            });
            shade = shade.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000072))
                    .on_mouse_down(MouseButton::Left, close)
                    .child(form),
            );
        }
        if panel == Panel::Room && self.room_invite_form {
            let editing = self.room_agent_edit_id.is_some();
            let templates = self
                .collaboration_snapshot
                .as_ref()
                .map(|snapshot| snapshot.templates.clone())
                .unwrap_or_default();
            let mut form = col()
                .w(px(440.))
                .gap(px(14.))
                .p(px(22.))
                .rounded(px(16.))
                .bg(rgb(theme_panel()))
                .border_1()
                .border_color(rgb(theme_edge()))
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .child(
                            label(
                                if editing {
                                    "编辑当前频道角色"
                                } else {
                                    "邀请 Agent"
                                },
                                17.,
                                theme_text(),
                            )
                            .font_weight(Weight::SEMIBOLD),
                        )
                        .child(div().flex_1())
                        .child(chip("取消", cx, |app, _, cx| {
                            app.room_invite_form = false;
                            app.focus(Field::None);
                            cx.notify();
                        })),
                );
            if !editing && !templates.is_empty() {
                let mut template_row = row().gap(px(5.)).flex_wrap();
                for (index, template) in templates.iter().enumerate() {
                    let name = template["name"].as_str().unwrap_or("Agent");
                    let selected =
                        self.room_agent_template_id.as_deref() == template["id"].as_str();
                    template_row = template_row.child(
                        action(
                            ("room-agent-template", index),
                            format!("使用角色模板 {name}"),
                            cx,
                            move |app, _, cx| app.act(Action::RoomInviteTemplate(index), cx),
                        )
                        .h(px(25.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .bg(if selected {
                            rgba((theme_accent() << 8) | 0x29)
                        } else {
                            rgb(theme_raised())
                        })
                        .child(label(
                            name,
                            9.,
                            if selected {
                                theme_accent()
                            } else {
                                theme_text()
                            },
                        )),
                    );
                }
                form = form
                    .child(label("角色模板", 10., theme_muted()))
                    .child(template_row);
            }
            form = form
                .child(input_box(self, Field::RoomAgentRole, "角色名称", 34., cx))
                .child(input_box(self, Field::RoomAgentName, "Agent 名称", 34., cx))
                .child(input_box(
                    self,
                    Field::RoomAgentCapability,
                    "能力说明",
                    62.,
                    cx,
                ))
                .child(label(
                    if editing {
                        "角色修改仅在当前任务频道生效。"
                    } else {
                        "邀请后会加入当前项目协作工作区，并保留角色能力说明。"
                    },
                    10.,
                    theme_muted(),
                ));
            let mut actions =
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(chip("取消", cx, |app, _, cx| {
                        app.room_invite_form = false;
                        app.room_agent_edit_id = None;
                        app.room_agent_has_profile = false;
                        app.room_agent_template_id = None;
                        app.focus(Field::None);
                        cx.notify();
                    }));
            if editing && self.room_agent_has_profile {
                actions = actions.child(chip("恢复全局角色", cx, |app, _, cx| {
                    app.act(Action::RoomProfileReset, cx)
                }));
            } else if !editing {
                actions = actions.child(chip("保存为新模板", cx, |app, _, cx| {
                    app.act(Action::RoomSaveAgentTemplate, cx)
                }));
            }
            actions = actions.child(
                action(
                    "room-agent-submit",
                    if editing {
                        "保存角色"
                    } else {
                        "邀请 Agent"
                    },
                    cx,
                    move |app, _, cx| {
                        app.act(
                            if editing {
                                Action::RoomProfileSubmit
                            } else {
                                Action::RoomInviteSubmit
                            },
                            cx,
                        )
                    },
                )
                .px(px(12.))
                .h(px(30.))
                .rounded(px(8.))
                .bg(rgb(theme_accent()))
                .child(label(
                    if editing { "保存" } else { "邀请" },
                    10.,
                    theme_base(),
                )),
            );
            form = form.child(actions);
            let close = cx.listener(|app, _, _, cx| {
                app.room_invite_form = false;
                app.focus(Field::None);
                cx.notify();
            });
            shade = shade.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000072))
                    .on_mouse_down(MouseButton::Left, close)
                    .child(form),
            );
        }
        shade
    }
}
#[test]
fn dial_fits_in_window() {
    // The footer is below the face. A keyboard launch centres the dial itself.
    assert_eq!(wheel_position(1340., 824., None), (515., 257.));
    assert_eq!(wheel_position(800., 510., Some((350., 272.))), (195., 117.));
    assert_eq!(wheel_position(300., 340., None), (-5., -2.));
    assert_eq!(wheel_position(800., 510., Some((0., 0.))), (10., 10.));
    assert_eq!(wheel_position(800., 510., Some((800., 510.))), (480., 156.));
    assert_eq!(visible_tools(0), [2]);
    assert_eq!(visible_tools(255), WHEEL);
}
