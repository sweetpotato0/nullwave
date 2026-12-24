//! Command metadata and geometry shared by keyboard handling, hit testing and drawing.
use super::{Action, Panel};

pub(crate) const HINT: &str = "搜索命令、工具或快捷键…";
pub(crate) const LIST_TOP: f32 = 48.;
pub(crate) const FOOTER: f32 = 30.;
pub(crate) const ROW: f32 = 39.;
const GROUP: f32 = 32.;
const QUICK: &str = "快速启动";
const PROJECT: &str = "项目与面板";
const SESSION: &str = "会话";
const VIEW: &str = "视图与设置";

#[derive(Clone, Copy)]
pub(crate) struct Command {
    pub group: &'static str,
    pub id: &'static str,
    pub name: &'static str,
    pub key: &'static str,
    pub icon: &'static str,
    detail: &'static str,
    pub(super) action: Action,
}
impl Command {
    pub fn description(&self, project: bool) -> &'static str {
        if !project && self.id == "new" {
            "选择项目文件夹并启动 Codex 会话"
        } else {
            self.detail
        }
    }
    fn matches(&self, key: &str, project: bool) -> bool {
        if self.group == SESSION && !project {
            return false;
        }
        key.is_empty()
            || [
                self.group,
                self.id,
                self.name,
                self.key,
                self.description(project),
                if self.id == "new" { "Agent" } else { "" },
            ]
            .iter()
            .any(|value| value.to_lowercase().contains(key))
    }
}
const fn command(
    group: &'static str,
    id: &'static str,
    action: Action,
    name: &'static str,
    key: &'static str,
    icon: &'static str,
    detail: &'static str,
) -> Command {
    Command {
        group,
        id,
        action,
        name,
        key,
        icon,
        detail,
    }
}
pub(crate) const COMMANDS: &[Command] = &[
    command(
        QUICK,
        "launcher",
        Action::Panel(Panel::Tools),
        "新会话启动轮盘",
        "⇧⌘P",
        "plus.circle",
        "从轮盘启动原生 Codex 对话或交互终端",
    ),
    command(
        QUICK,
        "new",
        Action::NewChat,
        "新建 Codex 工作台会话",
        "⌘N",
        "sparkles",
        "在工作台中打开当前项目的 Codex 对话",
    ),
    command(
        QUICK,
        "newClaude",
        Action::Launch(1),
        "打开 Claude Code",
        "⇧⌘C",
        "sparkle",
        "在当前项目中启动 Claude Code 交互终端",
    ),
    command(
        QUICK,
        "newShell",
        Action::Launch(2),
        "打开 Shell",
        "⌘T",
        "terminal",
        "在当前项目中打开交互式命令行",
    ),
    command(
        QUICK,
        "codexCLI",
        Action::Launch(0),
        "打开 Codex CLI",
        "⇧⌘T",
        "chevron.left.forwardslash.chevron.right",
        "在当前项目中启动 Codex 官方交互终端",
    ),
    command(
        PROJECT,
        "open",
        Action::Open,
        "打开已有项目…",
        "⇧⌘O",
        "folder",
        "选择目录并查看该项目的会话历史",
    ),
    command(
        PROJECT,
        "project",
        Action::Create,
        "新建或打开项目…",
        "⇧⌘N",
        "folder.badge.plus",
        "创建新项目目录或选择已有文件夹并启动首个会话",
    ),
    command(
        PROJECT,
        "files",
        Action::Files,
        "打开或关闭文件窗口",
        "⌘O",
        "sidebar.left",
        "查看项目文件、编辑文本与检查 Git 差异",
    ),
    command(
        PROJECT,
        "splitTerminal",
        Action::Split,
        "分屏终端",
        "⇧⌘J",
        "rectangle.split.1x2",
        "在会话下方打开或收起项目终端",
    ),
    command(
        PROJECT,
        "matrix",
        Action::Panel(Panel::Overview),
        "打开会话总览",
        "⇧⌘M",
        "square.3.layers.3d",
        "查看多个项目的会话与运行状态",
    ),
    command(
        PROJECT,
        "dashboard",
        Action::Panel(Panel::Usage),
        "打开用量面板",
        "⇧⌘U",
        "square.grid.2x2",
        "按项目、模型和时间查看用量",
    ),
    command(
        PROJECT,
        "scheduledTasks",
        Action::Panel(Panel::Scheduled),
        "打开定时任务",
        "⇧⌘R",
        "calendar.badge.clock",
        "查看和管理定时任务",
    ),
    command(
        PROJECT,
        "archives",
        Action::Panel(Panel::Archive),
        "打开归档项目",
        "⇧⌘A",
        "archivebox",
        "恢复或移除已归档项目",
    ),
    command(
        SESSION,
        "terminal",
        Action::Focus,
        "聚焦当前会话",
        "⌘1",
        "scope",
        "收起会话总览或用量，将焦点返回当前会话",
    ),
    command(
        SESSION,
        "previousSession",
        Action::Step(-1),
        "上一个会话",
        "⌥⌘←",
        "arrow.left",
        "切到当前项目上一个已打开的会话",
    ),
    command(
        SESSION,
        "nextSession",
        Action::Step(1),
        "下一个会话",
        "⌥⌘→",
        "arrow.right",
        "切到当前项目下一个已打开的会话",
    ),
    command(
        SESSION,
        "prompts",
        Action::Panel(Panel::Prompts),
        "提示词足迹",
        "⌘D",
        "clock.arrow.circlepath",
        "查看当前会话的输入并填回草稿",
    ),
    command(
        VIEW,
        "sidebar",
        Action::Sidebar,
        "显示或隐藏项目索引",
        "⌘\\",
        "sidebar.leading",
        "显示或隐藏项目侧栏",
    ),
    command(
        VIEW,
        "settings",
        Action::Panel(Panel::Settings),
        "设置…",
        "⌘,",
        "slider.horizontal.3",
        "打开工作台设置",
    ),
];

#[derive(Clone, PartialEq)]
pub(crate) struct Choice {
    pub index: usize,
    pub top: f32,
    pub heading: bool,
}
#[derive(Clone, PartialEq)]
pub(crate) struct Palette {
    pub choices: Vec<Choice>,
    pub project: bool,
    pub placeholder: bool,
    pub selected: usize,
    pub hovered: Option<usize>,
    pub offset: f32,
    pub content_height: f32,
}
impl Palette {
    pub fn new(project: bool, query: &str, selected: usize) -> Self {
        let key = query.trim().to_lowercase();
        let mut top = 0.;
        let mut last = "";
        let mut choices = Vec::new();
        for (index, c) in COMMANDS
            .iter()
            .enumerate()
            .filter(|(_, c)| c.matches(&key, project))
        {
            let heading = c.group != last;
            if heading {
                top += GROUP;
                last = c.group;
            }
            choices.push(Choice {
                index,
                top,
                heading,
            });
            top += ROW;
        }
        let selected = selected.min(choices.len().saturating_sub(1));
        Self {
            choices,
            project,
            placeholder: query.is_empty(),
            selected,
            hovered: None,
            offset: 0.,
            content_height: top + 6.,
        }
    }
    pub fn step(&mut self, delta: isize) {
        if !self.choices.is_empty() {
            self.selected =
                (self.selected as isize + delta).rem_euclid(self.choices.len() as isize) as usize;
        }
    }
    pub fn reveal(&self, offset: f32, height: f32) -> f32 {
        let Some(choice) = self.choices.get(self.selected) else {
            return 0.;
        };
        offset
            .min(choice.top)
            .max(choice.top + ROW - height)
            .clamp(0., (self.content_height - height).max(0.))
    }
    pub fn current(&self) -> Option<&'static Command> {
        self.choices.get(self.selected).map(|c| &COMMANDS[c.index])
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_original_sections_and_default() {
        let list = Palette::new(false, "", 1);
        assert_eq!(list.choices.len(), 15);
        assert_eq!(list.content_height, 687.);
        assert_eq!(list.current().unwrap().id, "new");
        assert_eq!(Palette::new(true, "", 1).choices.len(), 19);
        assert_eq!(Palette::new(false, "足迹", 0).current().map(|c| c.id), None);
    }
    #[test]
    fn resolves_aliases_shortcuts_and_descriptions() {
        for (q, id) in [
            ("  agENT ", "new"),
            ("⇧⌘U", "dashboard"),
            ("NeWsHeLl", "newShell"),
            ("Git", "files"),
            ("项目与面板", "open"),
        ] {
            assert_eq!(Palette::new(false, q, 0).current().unwrap().id, id);
        }
    }
    #[test]
    fn wraps_and_reveals_selection() {
        let mut list = Palette::new(true, "", 0);
        list.step(-1);
        assert_eq!(list.current().unwrap().id, "settings");
        let end = list.reveal(0., 368.);
        assert!(end > 300.);
        list.step(1);
        assert_eq!(list.current().unwrap().id, "launcher");
        assert_eq!(list.reveal(end, 368.), 32.);
        let mut empty = Palette::new(false, "不存在的命令", 1);
        empty.step(1);
        assert!(empty.current().is_none());
    }
}
