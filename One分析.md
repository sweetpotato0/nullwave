# One 项目分析

**One 是一款本地多 Agent 工作台。** 它把项目文件夹作为组织单位，把终端会话作为执行单位。用户可以让 Codex、Claude Code 等工具在不同终端中工作，在 Matrix 里观察它们，再打开文件、差异和用量统计检查结果。它把原本散落在终端、项目目录和 CLI 日志中的信息放回一个窗口。[One 官网](https://one.stormzhang.ai/)

本机检查的是 macOS Apple Silicon 版 **0.1.3**，应用标识为 `ai.stormzhang.one`，最低 macOS 版本为 13.0。官网稳定版清单也列出 0.1.3，以及 macOS Intel、Windows x64、Linux x64 和 arm64 下载项。下文「本机观察」指界面、安装包或本地数据库结构。「官网说明」指作者公布的设计。「实现推断」标明尚未通过源码或运行跟踪证实的因果关系。[稳定版发布清单](https://one.stormzhang.ai/v1/releases/stable)

## 本机实际看到的工作流

| 入口 | 观察结果 | 产品作用 |
| --- | --- | --- |
| 项目与终端 | 左栏同时展示两个项目，各有独立分支与 Files 入口。项目树里有 Codex、Claude Code 和普通 zsh，终端显示工具原有的提示与交互内容。 | 同一个项目可以并行处理多个任务，也能保留一个普通终端执行检查。 |
| Matrix | 两个项目的四个会话同时出现在 Mission Control。每张卡有工具名、项目、最近终端画面和状态，点击可回到对应会话。顶栏仍标示当前选中的项目。 | 在一个视图中判断哪个会话需要输入、哪个任务已结束，无需逐个切窗口。 |
| Files 与 Changes | 项目树显示 README 修改与新增测试文件。点 Markdown 能看到排版后的内容，可切源码。Changes 有改动计数。界面还提供编辑、复制和把文件交给终端的入口。 | Agent 写完文件后，可直接在项目中核对结果。本机演示的 README 及新增文本文件也出现在这里。 |
| Dashboard | 有概览、今天、昨天、7 天、30 天、1 年，以及项目、Agent、账号筛选。指标包括累计 Token、API 等值估算、活跃会话和输入缓存命中率。下方有热图、时间分布、模型分组、Token 构成与配额。 | 能追踪某个项目或模型的使用变化。API 等值估算是折算指标，读取订阅实际扣款需看提供方账单。 |
| 设置与状态 | 设置有外观、通用、Agents 三栏。外观页实际显示七套深色主题、背景氛围与静态省电。顶栏能看到项目分支、模型、推理档位及机器 CPU、内存。 | 用户在多个会话间切换时仍能确认当前上下文，同时调整高频使用的终端显示。 |

官网还展示提示词回填、跨 Agent 审查、独立账号目录与配额、运行中会话跨窗口迁移，以及带监听端口的终端关闭保护。官网列出的五个 Agent 分别为 Antigravity、Codex、Claude Code、Kimi Code 和 Grok。本机实操覆盖了上表的界面和示例项目，不能据此推定五款 CLI 均已完成登录及端到端运行。[官网分层架构](https://one.stormzhang.ai/#exploded) · [功能细节](https://one.stormzhang.ai/#gallery)

## 它怎样把一个 CLI 变成工作台中的会话

**第一步是运行工具，第二步是理解工具正在做什么。** 终端画面解决了交互问题。Matrix 的等待状态、Dashboard 的跨工具统计、恢复原会话等功能还需要结构化信息。官网将这两部分设计为不同层。[原生引擎](https://one.stormzhang.ai/#engine) · [分层架构](https://one.stormzhang.ai/#exploded)

| 环节 | 可核实的依据 | 实现含义 |
| --- | --- | --- |
| 启动与输入 | 官网称直接运行原版 CLI。本机 Matrix 可看到不同工具自己的欢迎页、提示和 shell 输出。 | 工作台为项目维护终端会话，输入交给对应 CLI。模型认证、工具调用和模型响应仍由该 CLI 与提供方处理。这个解释与界面和官方说明一致。 |
| 终端解释与绘制 | 官网列出 Rust、GPUI、Ghostty VT、字形图集，以及各平台 Metal、DirectX 12、Vulkan 图形后端。本机 `one` 是 arm64 Mach-O，链接 AppKit、CoreText、QuartzCore 与 Metal，也链接 WebKit。 | Ghostty VT 解释终端字节流里的颜色、光标和屏幕更新，GPUI 负责桌面界面。动态链接的框架清单能核对本机可用能力，不能单凭它判断每个页面选用了哪种渲染路径。 |
| 跟踪运行状态 | 官网列出三种输入，包括终端 OSC 控制序列、原生日志的增量解析和 Hook 事件。本机安装包内有独立的 `one-hook`，应用数据目录内能看到 Unix socket `one-hook.sock`。 | **实现推断**：终端重绘只说明屏幕有更新，Hook 或日志可以明确指出开始、等待、结束等事件。将多路信号按会话归并，才容易在非当前窗口显示可靠的状态。 |
| 状态交给界面 | 官网描述单写者 Rust Core 处理状态，将不可变快照交给界面。 | **实现推断**：多来源事件在同一处更新，终端和 Matrix 读取同一份结果，可以减少同一会话在两个视图中显示不同状态的情况。事件冲突优先级尚未核实。 |
| 历史与统计 | 官网描述 CLI 原始对话为主要记录源，One 在本地建立索引。本机应用支持目录中有 `one.db`、`usage-index.db` 及 SQLite WAL 配套文件。前者含任务、会话、终端关联及交接表，后者含用量事件、来源文件和按天会话索引。 | 工作台有自己的会话与任务数据库，也有专门的用量索引。按模型、日期和项目聚合时，可直接查询索引。官网称分叉会话会排除继承自父会话的用量。该去重算法尚未进行逐笔验证。 |

架构说明来自[原生引擎](https://one.stormzhang.ai/#engine)及[五层架构](https://one.stormzhang.ai/#exploded)。本机文件证据位于 `/Applications/One.app/Contents/` 和 `~/Library/Application Support/One/`。核对数据库时只查看表结构。

以“让 Codex 修改 README，再请另一款 Agent 审查”为例。第一个 CLI 在项目目录写文件，Files 与 Git 差异展示磁盘变化，Matrix 可同时反映两个会话的状态。两个 Agent 共享一个项目目录，天然可以读取同一份改动。官网另外提供跨 Agent 交接。上面的磁盘共享说明已有充分依据，交接时具体传了哪些消息、上下文如何裁剪仍待源码或进一步实测。[官网多 Agent 架构](https://one.stormzhang.ai/#exploded)

## 哪些结论仍需验证

- **性能数字是官网指标。** 120 Hz、冷启动低于 400 毫秒、Hook 延时低于 5 毫秒，均未在本机以固定设备负载、会话数量和测量口径跑基准。[原生引擎](https://one.stormzhang.ai/#engine)
- **本地索引与模型推理是两段数据路径。** 本机可确认 One 使用本地 SQLite 和 IPC。官网对数据留盘的描述涉及工作台及索引。实际提示词会按照各 CLI 的账号、网络与提供方配置进行处理。[分层架构](https://one.stormzhang.ai/#exploded)
- **公开源码的范围有限。** 官网的 GitHub 链接指向作者主页。在核实的公开仓库列表中未找到 One 桌面客户端完整源码，所以适配器内部实现、各平台渲染细节及合并状态的算法只采用上述有来源的描述。[作者公开仓库](https://github.com/stormzhang?tab=repositories)

## 与本目录 Codex Workbench 的关系

本目录实现了多项目侧栏、Codex 会话并行、Matrix、Dashboard、Files 和提示词足迹。它通过 Codex 原生 `app-server` 获取结构化的会话、消息、工具、审批和用量事件，省去了从终端画面猜 Codex 状态的步骤。原版 One 面向五类 CLI，因此还需处理原生 TUI 渲染、各家日志差异及事件对齐。两者在界面动线上相似，选择的底层接入方式和可运行的工具范围各有明确边界。[工作台使用说明](./README.md) · [Codex app-server 文档](https://developers.openai.com/codex/app-server/)
