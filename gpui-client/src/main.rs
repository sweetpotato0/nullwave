mod chrome;
mod wheel;
mod workspace_view;
mod settings_view;
mod appearance;
mod files;
mod input;
mod session;
mod station;
mod storage;
mod transcript;
mod usage;
mod terminal_view;
mod views;

use gpui::{prelude::*, *};
use std::{borrow::Cow, path::PathBuf};

struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(match path {
            "nullwave.svg" => Some(Cow::Borrowed(include_bytes!("nullwave.svg"))),
            "codex.svg" => Some(Cow::Borrowed(include_bytes!("../../mac/Resources/ToolIcons-codex.svg"))),
            "claude.svg" => Some(Cow::Borrowed(include_bytes!("../../mac/Resources/ToolIcons-claude.svg"))),
            _ => None,
        })
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> { Ok(vec!["codex.svg".into(),"claude.svg".into()]) }
}

actions!(nullwave, [Quit, OpenProject, NewProject, SearchCommands, Prompts, NewChat, NewShell, NewClaude, NewCli, Overview, Usage, Files, Settings, Launcher, FocusChat, Dismiss, Sidebar, CloseSession, SplitTerminal, NextSession, PreviousSession]);

fn main() {
    let mut args=std::env::args_os().skip(1);
    let mut project=None;
    while let Some(arg)=args.next() {
        if arg=="--project" {project=args.next().map(PathBuf::from);}
        else if PathBuf::from(&arg).is_dir() {project=Some(PathBuf::from(arg));}
    }
    gpui_platform::application().with_assets(Assets).run(move |cx| {
        input::init(cx);
        terminal_view::init(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-shift-n",NewProject,None),KeyBinding::new("cmd-k",SearchCommands,None),KeyBinding::new("cmd-d",Prompts,None),
            KeyBinding::new("cmd-w",CloseSession,None), KeyBinding::new("cmd-shift-j",SplitTerminal,None),
            KeyBinding::new("cmd-q", Quit, None), KeyBinding::new("cmd-shift-o",OpenProject,None),
            KeyBinding::new("cmd-n",NewChat,None), KeyBinding::new("cmd-t",NewShell,None),
            KeyBinding::new("cmd-shift-c",NewClaude,None), KeyBinding::new("cmd-shift-t",NewCli,None),
            KeyBinding::new("cmd-shift-m",Overview,None), KeyBinding::new("cmd-shift-u",Usage,None),
            KeyBinding::new("cmd-o",Files,None), KeyBinding::new("cmd-,",Settings,None),
            KeyBinding::new("cmd-shift-p",Launcher,None), KeyBinding::new("cmd-1",FocusChat,None),
            KeyBinding::new("cmd-\\",Sidebar,None),
            KeyBinding::new("cmd-alt-right",NextSession,None),KeyBinding::new("cmd-alt-left",PreviousSession,None)
        ]);
        cx.on_action(|_:&Quit,cx|cx.quit());
        cx.set_menus([
            Menu {name:"Nullwave".into(),items:vec![MenuItem::action("设置",Settings), MenuItem::separator(),MenuItem::action("退出 Nullwave",Quit)],disabled:false},
            Menu {name:"工作区".into(),items:vec![MenuItem::action("打开项目…",OpenProject), MenuItem::action("新建项目…",NewProject), MenuItem::action("命令",SearchCommands),MenuItem::action("提示词足迹",Prompts),MenuItem::action("新建 Codex 会话",NewChat),MenuItem::action("启动器",Launcher), MenuItem::action("新建 Shell",NewShell),MenuItem::action("Claude Code",NewClaude),MenuItem::action("Codex CLI",NewCli),MenuItem::action("文件工作区",Files),MenuItem::action("分屏终端",SplitTerminal),MenuItem::action("关闭当前会话",CloseSession),MenuItem::action("会话总览",Overview),MenuItem::action("用量",Usage)],disabled:false}
        ]);
        let bounds=Bounds::centered(None,size(px(1340.),px(824.)),cx);
        cx.open_window(WindowOptions { window_bounds:Some(WindowBounds::Windowed(bounds)),window_min_size:Some(size(px(800.),px(510.))),
            titlebar:Some(TitlebarOptions{title:Some("Nullwave".into()),appears_transparent:true,traffic_light_position:None}), ..Default::default()
        }, move |window,cx| cx.new(|cx|station::Station::new(project,window,cx))).detach_and_log_err(cx);
        cx.on_window_closed(|cx,_| { if cx.windows().is_empty(){cx.quit();} }).detach();
        cx.activate(true);
    });
}
