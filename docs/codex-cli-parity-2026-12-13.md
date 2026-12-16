# Codex CLI TUI 能力一致性验收清单

## 目标与判定方式

基线使用本机 `codex-cli 0.177.4` 与该版本生成的 app-server schema。工作台可以使用不同的界面表达，但用户可完成的全部操作和能力都要对照，包括输入编辑、快捷键、命令流程、模型与运行模式、权限、会话生命周期、工具和非工具功能、活动状态、配置及跨 CLI/工作台的会话记录。只核对工具调用不足以证明行为一致。

每一行单独验收。只有实现、工作台入口可用、app-server 结果符合预期，并且新建与恢复会话均完成核对后，才能改为“通过”。代码存在、菜单能打开或工具活动能显示，都不能单独作为通过依据。

状态含义如下。

- **待核对**：尚未完成 CLI 与工作台的逐项对照。
- **开发中**：已有代码但仍缺实现或验收。
- **未实现**：目前没有等价操作入口。
- **通过**：实现及要求的验收均完成。

能力范围以 CLI 中用户能发起、观察或控制的行为为准，包括命令、菜单、键盘交互、会话状态、设置与服务端请求。界面可以采用工作台自己的布局，但不能因为外观不同而遗漏下一步选择、确认、状态更新或失败处理。模型选项必须按“选模型后列出该模型支持的推理档位，再应用档位和范围”的完整顺序验证，不能仅验证 `/model` 菜单能打开。

## 已确认的运行基线

- `codex --version` 返回 `codex-cli 0.177.4`。
- `codex --help` 包含 `resume`、`fork`、`queue`、`archive`、`unarchive`、`delete`、`agents`、MCP、plugin、login/logout、doctor、features、Cloud、profile、remote、sandbox 与 web search 等入口。
- Codex CLI 0.177.4 的 `SlashCommand` 定义 67 个命令标识。macOS 正式版在相关 feature gate 全开启时，slash 弹出菜单包含 62 个基础项。`/apps` 可识别但从弹出菜单过滤，Rollout/TestApproval 仅 debug 构建可见，两个 memory debug 命令不进入普通菜单。实际列表还会按功能开关、账户资格和当前会话状态筛选。service tier 会按当前模型动态追加到 `/model` 后。基线来自 `rust-v0.177.4/codex-rs/tui/src/slash_command.rs` 和 `bottom_pane/slash_commands.rs`。
- 该版本稳定 app-server schema 列出 110 个客户端请求方法、88 个服务端通知方法和 10 个服务端请求方法。加入 experimental API 后，客户端请求方法增加到 194 个。协议数量描述接口清单，不等于 CLI TUI 菜单条目数量。
- `/model` 已接入模型、推理档位和默认/会话/Plan 范围选择。普通 reasoning effort 与 Max/Ultra 分组按 CLI 的 `More reasoning` 二级菜单展示，当前档位和 CLI 提供的档位说明显示在菜单中。隔离 GUI 验收覆盖菜单展开、收回后再次打开、app-server 设置和全局配置写入。真实 CLI 与工作台同 thread 的双向交叉验证仍未完成。
- app-server 服务器发起的 `item/tool/call` 已注册 `codex_tui` 动态工具。隔离验收已覆盖工具清单、Worktree 创建/轮询/列出、app-server 持久化附件以及显式不受信任项目拒绝；真实 Codex CLI 会话交叉验证和其他 thread 工具逐项调用仍待验。
- 会话新建和恢复曾无条件传入 `approvalPolicy: on-request` 与 `sandbox: workspace-write`，可能覆盖 CLI 配置。当前工作区改动已移除这两个覆盖，并把模型、effort、service tier、权限预设、审批、沙箱和协作模式读回会话状态，仍待编译和新建/恢复会话验收。

## 输入、编辑与快捷交互

| 功能 | Codex CLI 基线操作 | 工作台对应入口 | 验收条件 | 状态 |
| --- | --- | --- | --- | --- |
| 发送消息 | 输入后 Return 发送 | 会话输入框 | 文本只提交一次，进入同一 thread，用户消息与 CLI 历史一致 | 待核对 |
| 多行输入 | Shift-Return 插入换行 | 会话输入框 | 保留换行，Return 仍按当前键位设置发送 | 开发中 |
| Tab 提交/排队 | 有补全时选择建议；空闲时提交，运行时排队 | 会话输入框 | 补全优先消费 Tab；没有菜单时调用同一提交流程，由会话状态决定发送或排队 | 开发中 |
| 提示词排队 | turn 运行时使用 CLI queue 能力追加消息 | 忙碌会话输入框 | app-server 在线程空闲时自动取队首一条；主动中断保留队列，手动运行下一条可继续。客户端不重复调度 | 已接入，待端到端验收 |
| 输入历史 | 上下键浏览输入历史 | 会话输入框 | 上下键能恢复历史内容，不触发菜单或切换会话 | 待核对 |
| 文本粘贴 | 粘贴纯文本和 Markdown | 会话输入框 | 内容原样保留，预览与提交后的 Markdown 语义一致 | 待核对 |
| 图片附件 | CLI 图片输入 | 输入框图片附件 | 文件、剪贴板图片可添加/移除，发送后 CLI 和工作台都可见 | 待核对 |
| TUI 本地 Shell 命令 | 输入 `!<command>` 在当前 TUI 启动本地 Shell 命令，输出进入对话历史；忙碌时按 queue 规则处理 | 独立内嵌终端/项目终端 | `!` 命令在当前 thread 运行时机、cwd、退出码和历史记录与 CLI 一致；Shell 终端单独启动不能视为等价 | 未实现 |
| 文件引用 | CLI 文件提及和路径引用 | `@` 菜单、文件树引用 | 文件及行范围解析一致，外部路径边界一致 | 待核对 |
| Skill 引用 | `$` 选择 Skill | `$` 菜单 | 可用 Skill 集合、引用路径和运行结果一致 | 待核对 |
| Slash 命令 | CLI 输入 `/` 打开按上下文筛选的菜单 | slash 自动补全菜单 | 62 个正式版弹出菜单基础项及动态 service tier 逐项比对入口、条件和结果 | 开发中 |
| 菜单键盘操作 | 方向键、Return、Tab、Escape | 自动补全与选择菜单 | 菜单打开时 Tab 选择当前建议，空闲输入时提交，忙碌输入时入队；Return、取消和焦点恢复正确 | 开发中 |
| Vim 输入模式 | TUI Vim 模式及命令 | `/vim` | 模式切换、插入/普通模式和退出不吞键、不误发送 | 待核对 |
| 快捷键配置 | TUI 键位设置 | `/keymap` 与设置 | 当前绑定可见，改变后 Return、Shift-Return、停止等行为一致 | 待核对 |


### CLI 0.177.4 默认键位与工作台缺口

以下默认键位来自该版本 TUI `RuntimeKeymap::defaults()`。Codex CLI 可通过 `tui.keymap` 配置覆盖默认键位，因此对照时同时记录有效配置，不能只比默认值。工作台当前 `/keymap` 只切换 Return 与 Shift-Return 的行为，没有提供 CLI 的全套按键映射配置。

| CLI 默认操作 | Codex CLI 默认键位 | 工作台对应入口/现状 | 验收要求 | 状态 |
| --- | --- | --- | --- | --- |
| 提交 | Return | Return 或用户设置的 ⌘Return | 已有菜单时依菜单键语义，空闲时单次提交 | 待核对 |
| 排队 | Tab | Tab 共用输入提交路径，运行中应排队 | 菜单先消费 Tab；运行时排队、空闲时提交，不能插入制表符或丢 draft | 开发中 |
| 插入换行 | Shift-Return、Ctrl-J、Ctrl-M、Alt-Return | Shift-Return 与 Option-Return | 对支持键位逐项保持多行文本，Return 发送语义不受影响 | 待核对 |
| 快捷键提示 | 空 draft 按 `?` | 无等价全局提示页 | 展示当前有效键位和可用操作，按有效 keymap 更新 | 未实现 |
| 输入历史搜索 | Ctrl-R / Ctrl-S | 无等价入口 | 搜索历史输入、预览匹配项、接受或取消后 draft 与 CLI 一致 | 未实现 |
| 外部编辑器 | Ctrl-G | 无等价入口 | 用配置的 `$EDITOR`/默认编辑器编辑 draft，保存后回填，取消不丢内容 | 未实现 |
| transcript 面板/搜索 | Ctrl-T、F3 | 当前会话滚动记录 | 面板开关、全文搜索、选择和返回输入区的行为一致 | 未实现 |
| 活动详情 | F4 | 活动卡片可点击 | 键盘聚焦活动项并查看完整详情，焦点可还原 | 待核对 |
| 保留的警告 | F2 | 警告显示在状态区域 | 历史 warning 可查看详情、关闭后回到当前焦点 | 待核对 |
| 复制最后回复 | Ctrl-O | 消息级复制操作 | 复制最后一条 assistant 回复的完整 Markdown，剪贴板内容一致 | 待核对 |
| 清空终端显示 | Ctrl-L | 会话界面没有等价快捷操作 | 清理显示不删除 thread/transcript，清理后可继续同一会话 | 未实现 |
| Raw scrollback | Alt-R | 无等价终端文本选择模式 | 切换可复制原始滚动文本，恢复正常渲染不改变记录 | 未实现 |
| 中断当前 turn | Escape | 停止按钮；Escape 当前用于补全/Vim | 同一当前 turn 被中断且保留已生成输出；补全与 Vim 的 Escape 优先级准确 | 待核对 |
| 调低/调高 reasoning effort | Alt-逗号 / Alt-句点；Shift-↓ / Shift-↑ | `/model` 选择器 | 在模型支持范围内循环切换，当前显示值和 app-server 设置一致 | 未实现 |
| Voice 开始/停止与静音 | F8 / F9 | 无 Codex voice 输入入口 | 账户和平台支持时启动/停止录音，静音与状态提示正确；不可用时有明确状态 | 未实现 |
| 侧对话开关 | Ctrl-/ | 无等价并列 side conversation | 新侧对话与父 thread 关联，切换后两边历史和运行状态独立 | 未实现 |
| 编辑最近队列项 / 返回问题步骤 | Shift-←、Alt-↑ / Shift-→、Alt-↓ | 队列卡片仅支持重排、删除 | 队列 prompt 回到编辑器或问题焦点移动，附件和引用保持 | 未实现 |
| 退出提示 | Ctrl-C | 应用退出或窗口关闭 | 空输入状态按 CLI 显示并执行退出提示，编辑中的 Ctrl-C 不误删或退出 | 待核对 |

上表中的按键也受当前 TUI 模式、焦点、空 draft、输入法组合和弹出菜单状态影响。最终验收必须记录使用中的配置档位和焦点上下文。

## 模型、运行模式与权限

| 功能 | Codex CLI 基线操作 | 工作台对应入口 | 验收条件 | 状态 |
| --- | --- | --- | --- | --- |
| 模型目录 | `/model` 查看当前可用模型 | `/model` 菜单、顶部模型信息 | 隐藏模型过滤规则、显示名、当前选择与 CLI 一致 | 开发中 |
| 推理档位 | 选择模型后继续选择 reasoning effort；Max/Ultra 位于 `More reasoning` | 模型二级菜单及 `More reasoning` 子菜单 | 普通档位与 Max/Ultra 分组、说明、当前档位、范围选择和 app-server 写入一致；CLI 与工作台互相读回相同模型与档位 | 开发中 |
| 服务档位 | 根据当前模型提供动态 slash 命令 | 当前模型对应的动态 slash 项 | 从当前模型读取服务档位，选择和 Default 生效，重开/恢复后读回一致 | 开发中 |
| Plan/Default 模式 | CLI 切换协作模式 | `/plan` 菜单 | 从 `collaborationMode/list` 读取模式，选择后写入当前 thread，当前模式和恢复结果可读回 | 开发中 |
| 权限预设 | `/permissions` 选择可用权限配置 | `/permissions` | 权限预设及继承关系来自 app-server，下一轮执行策略与 CLI 一致 | 待核对 |
| 审批策略 | CLI 启动参数或配置中的 ask-for-approval | 设置入口待确定 | `untrusted`、`on-request`、`never` 和细粒度审批策略可读写并在恢复后保持 | 未实现 |
| 沙箱策略 | CLI 启动参数或配置中的 sandbox | 设置入口待确定 | workspace-write 等沙箱与额外目录在当前 thread 生效，命令审批一致 | 未实现 |
| 审批代理 | user 或 auto-review reviewer 设置 | 设置入口待确定 | approver 类型和实际审批流程与 CLI 会话相同 | 未实现 |
| 上下文使用量 | TUI 显示 token/context 状态 | 会话顶部与用量面板 | 当前模型窗口、已用量、压缩前后状态和 CLI 数据一致 | 待核对 |
| 上下文压缩 | `/compact` | `/compact` | app-server 压缩开始、完成、失败状态实时出现，历史和 token 使用量一致 | 待核对 |

## 回合、会话与子代理

| 功能 | Codex CLI 基线操作 | 工作台对应入口 | 验收条件 | 状态 |
| --- | --- | --- | --- | --- |
| 新建会话 | 新建 TUI 会话 | 新建会话 | thread ID、cwd、初始模型和权限设置与工作台显示一致 | 待核对 |
| 恢复会话 | `codex resume` 或 TUI 会话列表 | 会话列表 | 原 thread ID、历史、运行状态、模型、effort 和工具结果均恢复 | 待核对 |
| 切换会话 | `agents` 或 TUI 会话切换 | 会话列表与总览 | 选择后只显示目标 thread，列表次序不变，运行中会话状态不丢失 | 待核对 |
| 分叉会话 | `codex fork` | 会话菜单入口待核对 | 新 thread 从指定历史位置分叉，父子 ID 与 CLI 记录一致 | 未实现 |
| 重命名 | TUI 重命名 | 会话菜单 | `thread/name/set` 后 CLI、工作台和历史列表使用同一标题 | 待核对 |
| 归档 | `codex archive` | `/archive` 并从归档面板恢复 | RPC、活动列表移除、归档面板恢复和 CLI 交叉读取一致 | 开发中 |
| 取消归档 | `codex unarchive` | 会话菜单入口待核对 | 取消归档后会话回到相同位置和项目 | 未实现 |
| 删除 | `codex delete` | `/delete` 二次确认 | RPC 参数、二次确认、活动列表移除及 CLI 交叉读取一致 | 开发中 |
| 代理总览 | `codex agents` | 会话总览/子代理列表 | 主线程和子代理关系、状态、模型、输出与 CLI 一致 | 待核对 |
| 子代理创建 | TUI/模型执行的协作代理任务 | 当前主要展示活动 | 子代理可创建、记录 thread ID、完成或失败，并能打开其独立历史 | 待核对 |
| 代码审查 | `/review` 或 `codex review` | `/review` | 审查目标、审查过程和结果与 CLI 指向同一工作区变更 | 待核对 |
| 差异查看 | `/diff` | 文件/变更区域 | 显示当前 thread 对应的同一差异集，切换会话后不串数据 | 待核对 |
| 撤销/恢复 | TUI 撤销最近操作的能力 | 入口待核对 | 文件状态、thread 历史边界及后续 turn 与 CLI 结果一致 | 待核对 |
| 中断回合 | Escape/停止操作 | 停止按钮 | interrupt 到达当前 turn，部分输出、工具状态和结束标记顺序一致 | 待核对 |
| 运行中追加指令 | CLI turn steering | 忙碌会话输入 | 可 steer 的 turn 立即接收，不能 steer 时进入队列或明确给出与 CLI 一样的失败结果 | 待核对 |
| 重试与恢复 | TUI 恢复失败回合/传输重连 | 会话错误与重连状态 | 不重复生成消息，不丢失增量文本，恢复后工具与 turn 顺序一致 | 待核对 |

## 审批、用户输入与动态工具

app-server 的稳定协议包含 10 类服务端请求。CLI TUI 0.177.4 对其中各类请求的处理并不相同，MCP elicitation 有交互界面，认证刷新不进入交互层，attestation 与 legacy approval 明确返回不支持。工作台必须按请求类型复刻这些语义，不能用统一的活动回合校验拒绝所有请求。

| app-server 请求 | 工作台当前状态 | 验收条件 | 状态 |
| --- | --- | --- | --- |
| `item/commandExecution/requestApproval` | 已有允许/拒绝界面 | 命令、cwd、网络上下文、拒绝原因及再次请求与 CLI 一致 | 待核对 |
| `item/fileChange/requestApproval` | 已有允许/拒绝界面 | 补丁内容可检查，允许/拒绝的结果和文件状态与 CLI 一致 | 待核对 |
| `item/permissions/requestApproval` | 已有本轮权限审批 | 展示请求的每项权限，接受范围和拒绝行为与 CLI 一致 | 待核对 |
| `item/tool/requestUserInput` | CLI TUI 显示问题、选项、其它输入和 secret 输入 | 工作台会话底部问题卡片 | 选项和文本回答回传为 `{answers: {id: {answers: [...]}}}`，secret 不写入 transcript，回合继续 | 开发中 |
| `mcpServer/elicitation/request` | 已支持缺少 `turnId` 的独立请求、form 与 URL 模式、接受/拒绝/取消及结构化回答 | 隔离 GUI 验收覆盖表单校验、默认值、URL 拒绝、取消、排队请求和一次性回写；真实 MCP 服务端回执与恢复会话待验 | 开发中 |
| `item/tool/call` | `codex_tui` 动态工具清单已注册；Worktree 生命周期走 app-server 并持久化附件 | 隔离验收覆盖工具发现、创建/状态/列出、信任检查和失败结果；其余 thread 工具及真实 CLI 会话待验 | 开发中 |
| `account/chatgptAuthTokens/refresh` | CLI TUI 请求分发器不把它送入交互审批队列；协议将其定义为 external-auth 客户端刷新责任 | 工作台须按认证模式区分：managed auth 交由本机 Codex 认证层刷新；external auth 需要安全刷新并通过登录 API 更新凭据；不得要求 thread/turn ID，不显示、不记录 token | 自动路径待核对 |
| `attestation/generate` | CLI TUI 请求分发器明确将其判为不支持，不显示用户操作 | 工作台按 CLI TUI 返回可恢复的 unsupported 结果；不要要求 thread/turn ID，也不要伪造 attestation token | CLI-only unsupported |
| `applyPatchApproval` | schema 标为 deprecated，仅用于 legacy `SendUserTurn` / `SendUserMessage`；CLI TUI 请求分发器明确拒绝该 legacy 请求 | 当请求到达时返回与 CLI 一致的可恢复 unsupported 结果；不要误认为它是现代 `turn/start` 的文件审批入口 | CLI-only unsupported |
| `execCommandApproval` | schema 标为 legacy turn 使用；CLI TUI 请求分发器明确拒绝该请求 | 当请求到达时返回与 CLI 一致的可恢复 unsupported 结果；现代 `turn/start` 的命令审批使用 `item/commandExecution/requestApproval` | CLI-only unsupported |

## Skills、插件、Apps 与 MCP

| 功能 | 工作台现状 | 验收条件 | 状态 |
| --- | --- | --- | --- |
| Skill 发现和引用 | `$` 菜单使用 `skills/list` | 可见范围、项目级 Skill、引用格式和调用结果与 CLI 相同 | 待核对 |
| Skill 额外目录 | 未见完整管理入口 | `skills/extraRoots/set` 改动后刷新来源并与 CLI 配置一致 | 未实现 |
| Skill 配置 | 未见完整管理入口 | 启用/禁用设置落入同一配置，项目和账户范围区分准确 | 未实现 |
| Plugin 列表 | `plugin/installed` 用于引用提示 | 已安装、启用、来源和版本与 `codex plugin list` 一致 | 待核对 |
| Plugin 安装/移除 | 未见完整管理入口 | 安装、卸载和 marketplace 操作使用 app-server/CLI 同一状态并可恢复 | 未实现 |
| App 列表与引用 | `app/list` 用于引用提示 | 可访问、启用状态和调用结果与 CLI 一致 | 待核对 |
| MCP 服务器状态 | transcript 可显示 MCP 工具调用 | 服务器状态、工具列表、资源列表和断开原因可查看 | 待核对 |
| MCP OAuth/登录 | 未见完整管理入口 | 登录、退出、刷新及服务器重载状态与 CLI 一致 | 未实现 |
| MCP 工具与资源 | 有工具活动显示，缺少完整浏览/操作入口 | 调用、资源读取、图片/文本结果、错误和进度均符合协议 | 待核对 |
| MCP elicitation | 已有 form/URL 请求界面与结构化回答 | fixture 已覆盖无 `turnId`、默认值、类型校验、拒绝、取消、队列和一次性响应；实际 MCP server 回执、恢复会话待验 | 开发中 |
| Marketplace 管理 | 未见完整管理入口 | 添加、升级、移除 marketplace 后插件来源与 CLI 一致 | 未实现 |

## 实时输出、活动和事件处理

| 事件/内容 | 工作台现状 | 验收条件 | 状态 |
| --- | --- | --- | --- |
| assistant 文本增量 | 有增量显示 | 输出逐段出现，Markdown 首次展示不闪原文，最终文本与 CLI 一致 | 待核对 |
| reasoning 与计划增量 | 有摘要/计划事件处理 | 仅展示 CLI 允许展示的内容，计划状态和每步变化顺序一致 | 待核对 |
| command 输出 | 有 outputDelta 和活动卡片 | stdout/stderr 增量、运行状态、exit code、失败和停止结果一致 | 待核对 |
| file change 与 patch | 有文件活动和 patch 更新 | 修改清单、diff、审批边界、落盘结果与 CLI 一致 | 待核对 |
| MCP 进度/结果 | 有部分进度展示 | 开始、增量、完成、失败、图像/文本内容和工具顺序一致 | 待核对 |
| dynamic tool | 能识别活动记录，客户端请求仍接入中 | 工具调用请求、返回值、失败信息及记录顺序完整 | 开发中 |
| Hook 事件 | app-server 有 started/completed 通知；工作台已加入 transcript 映射 | 事件状态和输出可追踪，不丢失失败与结束信息，并由 started 到 completed 更新同一行 | 开发中 |
| sample/prediction/model routing | 尚未核对 | TUI 有可见行为的事件应有等价状态或准确无损地忽略纯遥测 | 待核对 |
| 账户与限额通知 | usage 面板有部分数据 | rate limits、账户状态变化后显示与 CLI 一致 | 待核对 |
| thread/turn 状态 | 有 active、idle、error 与 turn 事件 | 快速状态转换、同时审批、重连及历史恢复无错序或残留 | 待核对 |

## 配置、登录和运行环境

| 功能 | Codex CLI 基线入口 | 工作台对应入口 | 验收条件 | 状态 |
| --- | --- | --- | --- | --- |
| 登录与登出 | `codex login/logout` | 本机 CLI/App 账户状态 | 登录后工作台和 CLI 使用同一账户，登出时清理路径一致 | 待核对 |
| 使用量和速率限制 | account usage/rate limit | 用量入口 | 账户计划、窗口和限制刷新时间与 CLI 一致 | 待核对 |
| 配置档案 | `--profile` | 设置入口待核对 | 当前 profile 显示明确，切换后只影响目标会话且可回读 | 未实现 |
| Cloud thread/environment | `--cloud`、`--env` | 入口待核对 | 目标环境、thread 来源、权限和历史归属正确 | 未实现 |
| Remote app-server | `--remote` | 入口待核对 | 连接、鉴权、断开和恢复状态正确，绝不回退到本地错误目录 | 未实现 |
| OSS provider | `--oss`、`--local-provider` | 模型/Provider 设置 | Provider、模型目录和执行路由与 CLI 一致 | 未实现 |
| Web search 开关 | `--search` | 设置入口待核对 | 会话使用相同配置且实际工具可见、结果一致 | 待核对 |
| Feature flags | `codex features`、`/experimental` | `/experimental` | stable/beta/experimental 状态与配置持久化及重启后回读一致 | 待核对 |
| Doctor/安装诊断 | `codex doctor` | 设置/诊断入口待核对 | 诊断报告同一 CLI 环境、配置、认证和 runtime 问题 | 未实现 |
| CLI 更新 | `codex update` | 由 CLI 管理 | 当前版本可见，更新结果由 CLI 原生流程管理 | 待核对 |
| 反馈 | `/feedback`、`codex` 反馈请求 | `/feedback` | 用户看到发送范围，保存/上传成功与失败状态明确 | 待核对 |
| 配置警告 | app-server configWarning、deprecationNotice | 设置和状态区域 | 不兼容字段与弃用信息可读，不能静默覆盖 CLI 配置 | 待核对 |

## Codex CLI 0.177.4 slash 命令逐项映射

下表按生产版 TUI 命令清单记录。实际可用性受 feature gate、账户资格、当前 thread 和终端能力影响。工作台可以用不同的界面提供同一操作，但每项仍需核对触发条件、状态变化、CLI 交叉读取和错误处理。

| 命令 | 当前工作台入口 | 状态 |
| --- | --- | --- |
| `/model` | Slash 菜单，模型、推理档位、`More reasoning` 以及默认/当前会话/Plan 范围 | 开发中 |
| `/presets` | Slash 菜单，预设列表 | 开发中 |
| `/daybreak` | 未映射 | 待映射 |
| `/ide` | Slash 菜单，文件与剪贴板引用 | 开发中 |
| `/permissions` | Slash 菜单，权限配置 | 开发中 |
| `/keymap` | Slash 菜单，输入快捷键设置 | 开发中 |
| `/vim` | Slash 菜单，输入 Vim 模式 | 开发中 |
| `/setup-default-sandbox` | 未映射 | 待映射 |
| `/experimental` | Slash 菜单，实验功能开关 | 开发中 |
| `/approve` | 未见 auto-review 拒绝后的重试授权入口；普通审批卡片不是等价项 | 待映射 |
| `/memories` | 未映射 | 待映射 |
| `/skills` | 输入框 `$` Skill 选择；slash 命令详情和技能管理入口待核对 | 待核对 |
| `/import` | 未映射 | 待映射 |
| `/hooks` | 未映射 | 待映射 |
| `/review` | Slash 菜单，审查工作区改动 | 开发中 |
| `/rename` | 会话列表可重命名；slash 菜单无此命令 | 待核对 |
| `/new` | Slash 菜单，新建会话 | 开发中 |
| `/archive` | Slash 命令，调用 `thread/archive` 并从活动侧栏移除 | 开发中 |
| `/delete` | Slash 命令，二次确认后调用 `thread/delete` 并从活动侧栏移除 | 开发中 |
| `/resume` | 会话列表和历史恢复 | 待核对 |
| `/fork` | 未映射 | 待映射 |
| `/worktree` | TUI 动态工具与工作区文件入口 | 开发中 |
| `/app` | 工作台桌面端；从 CLI thread 继续到当前桌面会话的 handoff 待核对 | 待核对 |
| `/init` | 未映射 | 待映射 |
| `/compact` | Slash 菜单，上下文压缩 | 开发中 |
| `/config` | 设置页面，配置读写待核对 | 待核对 |
| `/recap` | 未映射 | 待映射 |
| `/plan` | Slash 菜单，Default/Plan 模式 | 开发中 |
| `/voice` | 未映射 | 待映射 |
| `/goal` | 任务面板入口待核对 | 待核对 |
| `/agents` | 子代理会话列表入口待核对 | 待核对 |
| `/dot` | 未映射 | 待映射 |
| `/side` | 未映射 | 待映射 |
| `/btw` | 未映射 | 待映射 |
| `/copy` | 消息复制操作待核对 | 待核对 |
| `/export` | 未映射 | 待映射 |
| `/raw` | 未映射 | 待映射 |
| `/tui` | 仅配置 CLI 下次启动时使用的 TUI 模式；工作台无 GUI 等效设置 | CLI-only |
| `/diff` | Slash 菜单与文件变更面板 | 开发中 |
| `/mention` | 输入框 `@` 引用菜单 | 待核对 |
| `/status` | Slash 菜单，当前会话状态摘要 | 开发中 |
| `/daemon` | 未映射 | 待映射 |
| `/rc` | Remote control 入口待核对 | 待核对 |
| `/warnings` | 状态与诊断入口待核对 | 待核对 |
| `/cd` | 项目工作目录切换入口待核对 | 待核对 |
| `/pwd` | 当前项目信息 | 待核对 |
| `/usage` | 用量面板 | 待核对 |
| `/debug-config` | 诊断入口待核对 | 待核对 |
| `/title` | 未见配置终端标题项目的入口 | 待映射 |
| `/statusline` | 未映射 | 待映射 |
| `/theme` | 设置可改工作台外观主题；CLI 命令控制语法高亮主题，二者尚未证明等价 | 待核对 |
| `/pets` | 未映射 | 待映射 |
| `/mcp` | MCP 设置与状态入口待核对 | 待核对 |
| `/apps` | 可在 CLI 直接输入但不显示在 popup；工作台 `@` 仅用于 App 引用，不是管理入口 | 待映射 |
| `/plugins` | 已安装 Plugin 的 `@` 引用提示；未见浏览/管理 slash 流程 | 待核对 |
| `/logout` | 工作台当前复用本机 CLI 认证；退出及清理状态待核对 | 待核对 |
| `/quit` | 应用退出 | 待核对 |
| `/exit` | 应用退出 | 待核对 |
| `/feedback` | Slash 菜单，反馈窗口 | 开发中 |
| `/ps` | 进程与命令活动区域待核对 | 待核对 |
| `/stop` | 会话停止操作待核对 | 待核对 |
| `/clear` | 新建/清空会话入口待核对 | 待核对 |
| `/subagents` | 子代理会话列表入口待核对；slash 菜单无此命令 | 待核对 |
| `/rollout` | 仅 Codex CLI debug 构建可用，正式 TUI 不显示 | 不适用（debug-only） |
| `/test-approval` | 仅 Codex CLI debug 构建可用 | 不适用（debug-only） |
| `/debug-m-drop`、`/debug-m-update` | 内部 memory debug 命令，不进入普通 slash 菜单 | 不适用（内部调试） |

CLI 别名也属于验收范围，包括 `/remote` 对应 `/rc`、`/cwd` 对应 `/pwd`、`/pet` 对应 `/pets`、`/clean` 对应 `/stop`。此外 `/approve` 是 auto-review 重试授权命令，不是通用审批按钮；`/title` 配置终端标题内容，不负责重命名 thread。动态 service tier 命令来自当前模型目录，需随着模型切换和会话恢复重新核对。

本次修改后，工作台 slash 弹出菜单从 CLI 0.177.4 命令目录生成，包含 60 个正式弹出项，`/apps` 和 `/debug-config` 可直接输入但不进入弹出菜单，当前模型的动态 service tier 另外追加。无参数且已有工作台流程的命令由工作台执行。带参数命令和工作台尚未实现完整流程的已知命令会交给同一 thread 的官方 CLI TUI 执行。此交接路径仍需 GUI 验收，确认命令在终端就绪后可靠送达且 thread ID 不变。

### 工作台原生流程尚待逐项验收的命令

该清单区分“没有 slash 入口”和“没有等价产品能力”。前者可通过工作台菜单完成相同行为，但必须验证状态、数据及 CLI 交叉读取；若两者都没有，则列为产品缺口。静态菜单数量与官方 CLI 弹出列表保持一致，动态 service tier 不计入静态项。

| CLI TUI 命令 | 工作台映射核对 | 优先级/验收重点 |
| --- | --- | --- |
| `/daybreak` | 未见等价入口 | 账户资格、开关生效范围及当前状态 |
| `/setup-default-sandbox` | 设置中沙箱控制待核对 | 授权提示、默认沙箱配置写入与下一 thread 读回 |
| `/approve` | 未见 auto-review denial 重试授权入口 | 仅针对最近一条 auto-review 拒绝；不可替代普通命令审批 |
| `/memories` | 未见记忆读取/生成配置页 | 记忆来源、开关和写入范围与 CLI 相同 |
| `/skills` | `$` 菜单和技能管理 | slash 内容说明、启停及额外 roots 管理一致 |
| `/import` | 未见导入入口 | Claude Code 设置、项目说明和最近会话的预览、冲突和导入结果 |
| `/hooks` | 未见 Hook 管理页 | Hook 生命周期、启停、失败和日志与 CLI 一致 |
| `/rename` | 侧栏重命名已存在，slash 入口缺失 | 重命名当前 thread 后，同步 CLI 历史和工作台标题 |
| `/resume` | 会话列表恢复已存在，slash 入口缺失 | 搜索/筛选、最近会话、恢复后的历史和活动 turn |
| `/fork` | 未见 fork 入口 | 指定 thread/消息边界分叉，父子 thread 关系和历史一致 |
| `/worktree` | 动态 `codex_tui` 工具和 Worktree 入口开发中 | 新建/继续、分支、目录和 CLI 创建记录一致 |
| `/app` | 工作台桌面客户端本身 | CLI thread 到桌面会话的 handoff 与唯一会话 ID |
| `/init` | 未见项目初始化引导 | 预览并生成 AGENTS.md，内容和落盘位置符合 CLI |
| `/config` | 设置页只有部分配置 | 有效值、来源层级、修改/重载与配置档案一致 |
| `/recap` | 未见显式回顾当前会话的操作 | 立即总结当前 thread，不执行新任务，内容留在正确 thread |
| `/voice` | 未见 Codex voice 输入流程 | 支持状态、voice 配置、启动/停止及权限错误 |
| `/goal` | 未见目标设置页 | 目标设置、更新、完成状态与 long-running task 一致 |
| `/agents` | 会话总览/子代理列表 | 打开 Agent command center，主代理和子代理筛选及切换一致 |
| `/dot` | 未见 Dot conversation | 资格、会话入口和返回主 thread 的关系 |
| `/side`、`/btw` | 未见 side conversation | 父子上下文隔离、返回主对话、消息是否进入主 thread |
| `/copy` | 消息级复制操作 | 最后回复复制、选择部分回复和 Markdown 剪贴板格式 |
| `/export` | 未见 thread 导出操作 | 导出完整 Markdown，包含代码块、表格、工具摘要和附件引用 |
| `/raw` | 未见 raw scrollback | 选择复制时显示原始对话内容，切回后状态不变 |
| `/tui` | 不适用 GUI 显示 | 下一次 CLI 启动的 TUI 模式配置属于 CLI 专属，记录为 CLI-only |
| `/mention` | `@` 文件/资源补全 | 文件、插件、Skill、task 的来源筛选和选择行为一致 |
| `/daemon` | 未见本机后台服务管理页 | 服务启动/停止、运行状态和日志 |
| `/rc` | 未见 remote control 管理页 | daemon 管理操作、配对码、设备与连接状态；远端 `--remote` 是另一流程 |
| `/warnings` | 会话状态提示部分显示 warning | 保留警告列表、详情、清除和修复提示 |
| `/cd` | 项目切换器 | 对当前 TUI 会话修改 cwd、刷新配置上下文并保留 thread 历史 |
| `/debug-config` | 未见配置来源诊断页 | 显示文件层、环境变量、CLI 参数和 requirement source |
| `/title` | 未见终端标题项目配置 | 标题字段选择只影响 TUI 标题，不修改 thread 名称 |
| `/statusline` | 顶部状态栏不等价 | 可配置状态字段、重置默认值及 CLI 设置读回 |
| `/theme` | 工作台主题设置 | CLI 语法高亮主题与应用外观主题需分别映射 |
| `/pets` | 未见 TUI pet 控制 | 可选/隐藏及账户资格；GUI 不必绘制终端宠物，但需标为 CLI-only |
| `/mcp` | MCP 状态/工具活动部分存在 | 服务器列表、verbose 信息、OAuth 登录及工具/resource 发现 |
| `/apps` | `@` App 引用部分存在 | App 管理命令虽不在 popup 列表，但直接输入可触发；管理、授权和可访问状态需验收 |
| `/plugins` | 已安装 plugin 引用部分存在 | marketplace 浏览、安装、更新、移除和来源管理 |
| `/logout` | 继承 CLI 账户状态 | 退出并清理认证后，app-server 和缓存状态同步失效 |
| `/quit`、`/exit` | 应用退出/关闭窗口 | 退出前运行回合、队列和待保存更改的处理与 CLI 一致 |
| `/ps` | 工具活动区域 | 当前 TUI 管理的 background terminals 清单与状态 |
| `/clear` | 新建会话有入口 | 清空 terminal view 同时开始新 chat 的边界、thread ID 和 history 保留策略 |
| `/subagents` | 子代理视图 | 子代理运行状态、恢复/切换、历史和父 thread 关系 |

生产 popup 的 feature gate 还会隐藏 Plan、Apps、Plugins、Usage、Goal、Pets、Dot、Worktree、Voice、Daybreak、sandbox elevation 等项目。验收记录需同时保存 CLI 的功能开关、账户、平台和当前 thread 状态，不得把 gate 关闭误判为工作台实现缺失，也不得把 gate 关闭时无法操作标为通过。

## CLI 子命令与启动参数边界

下列入口属于 `codex` 根命令或子命令，和 TUI slash 命令分开验收。工作台不必逐字复刻命令行形式，但若产品目标要求 CLI 行为一致，就要提供同一账户、环境和会话上的结果，或者明确标为仅 CLI 能执行。

| CLI 入口 | TUI slash 等价项 | 工作台现状与缺口 | 处理范围 |
| --- | --- | --- | --- |
| `codex exec` / `codex review` | `/review` 只覆盖交互式 review | 工作台通过 app-server 执行交互式 review；非交互 stdout/exit code/JSON 输出没有入口 | CLI 独占非交互执行，不要求 GUI 模拟 shell，但产品需说明可从集成终端启动 |
| `codex login` / `codex logout` | `/logout` | 工作台继承本机 CLI 认证，未见账户登录/登出流程或多账户状态管理 | 工作台可委托 CLI，但必须展示登录状态变化并验证缓存失效、重连 |
| `codex mcp` | `/mcp` | 有 MCP 活动呈现，没有完整服务器添加、编辑、删除、OAuth 登录和工具/资源管理入口 | 高优先级缺口 |
| `codex plugin` | `/plugins` | 有已安装插件提示，没有 marketplace 浏览、安装、更新、移除和来源管理完整入口 | 高优先级缺口 |
| `codex app` | `/app` | 工作台本身为桌面客户端；CLI 继续/打开 desktop 的 handoff 尚未验证 | 验证 thread handoff 和活动会话归属 |
| `codex app-server` | 无 | 工作台通过自己的 app-server transport 启动/连接流程；独立服务配置与启动选项未提供 | 仅在用户要求管理服务时作为 GUI 功能实现 |
| `codex remote-control`、`--remote`、`--remote-auth-token-env` | `/rc` 仅管理本机 daemon，不等同远端 TUI 连接 | 未见远端地址、token、连接生命周期或断线恢复入口 | 高优先级缺口 |
| `codex resume`、`fork`、`archive`、`unarchive`、`delete`、`queue` | `/resume` 等部分 slash 能力 | 会话列表和 `/archive`、`/delete` 有部分路径；`fork`、`unarchive` 和完整 queue CLI 参数化流程待核对 | 会话生命周期与 CLI 子命令共享 thread 数据验收 |
| `--profile`、`--model`、`--oss`、`--local-provider`、`--cd`、`--add-dir` | `/model`、`/cd`、`/permissions` 仅部分覆盖 | 模型/目录有部分 UI；provider/profile/additional writable roots 等未完整暴露 | 新建和恢复 thread 都需核对有效合并配置 |
| `--sandbox`、`--ask-for-approval`、`--approve-for-me`、dangerous bypass switches | `/permissions`、`/setup-default-sandbox` 仅部分覆盖 | 预设和批准 UI 正在接入；审批策略、沙箱策略、auto-review 和 bypass 参数语义未完整映射 | 安全设置需可读回，不能静默使用工作台默认覆盖 CLI 用户配置 |
| `--cloud`、`--env` | 无 | Cloud thread 与环境选择暂无入口 | 产品范围待定，若声称 CLI 全能力则是阻断缺口 |
| `--search`、`codex features` | `/experimental` 部分覆盖 | search 设置与 feature flag 范围/稳定级别未完整对照 | 核对 config/app-server 状态与实际 turn 行为 |
| `codex doctor`、`codex debug`、`codex sandbox`、`codex completion` | `/warnings`、`/debug-config` 仅部分覆盖 | 基础诊断和配置状态可视化不完整；shell completion 是 CLI 专属 | 提供桌面诊断入口或标明必须调用 CLI |
| `codex update` | 无 | 更新由安装渠道管理；未见 app 与 CLI 版本兼容和更新状态核验 | 版本兼容和更新责任待明确 |

`codex completion`、shell 脚本输出、非交互 `exec` 的 stdout/exit code、终端专用 raw scrollback，以及依赖真实终端能力的色彩/鼠标/图像输入，属于 CLI/TUI 终端呈现形式。它们可以没有同外观 GUI，但对用户可见的操作结果、状态或明确的 CLI-only 边界仍应记录。


## 产品实现优先级

以下优先级按“会不会导致相同 thread 中用户操作丢失或结果不同”排序。状态仍需按上方单项验收填写，优先级不替代验收。

| 优先级 | 差异面 | 当前缺口 | 单项验收门槛 |
| --- | --- | --- | --- |
| P0 | 输入与会话控制 | 已补齐 60 项 CLI slash popup 目录，并为带参数或尚无工作台原生流程的已知命令接入同 thread CLI TUI 交接，交接 GUI 验收尚待完成。默认键位中历史搜索、编辑器、transcript、活动/警告导航、快捷键覆盖等多项仍需对照验收 | 每项在新建与恢复 thread 操作，记录实际 app-server 请求和状态；未支持能力应给出明确说明，不能悄悄吞掉 slash 草稿 |
| P0 | 会话生命周期 | `/fork`、`/unarchive`、直接 `/resume` 和完整 `/clear` 语义缺口；归档与删除只有部分 slash 流程 | CLI 与工作台创建/恢复/分叉/归档/取消归档/删除后，thread ID、父子关系、活动列表顺序和历史边界一致 |
| P0 | 配置与执行权限 | profile、provider、`--add-dir`、审批策略、沙箱策略、auto-review 授权和默认 sandbox 入口未完整覆盖 | 对照新建及恢复 thread 的有效合并配置，执行一个读、写、审批操作并确认二端行为一致 |
| P1 | MCP、Plugin、App、Hooks、Skills、Memory | 目前更偏向引用和活动呈现，管理、授权、来源、启停和异常恢复流程缺失 | 在工作台完成安装/授权/启停/移除，随后 CLI 列表和同一 thread 调用结果一致 |
| P1 | 账户、Cloud、Remote、Provider | 登录登出、账户限制刷新、Cloud 环境、远程 app-server、OSS/provider 选择不完整 | 账户身份、thread 来源、环境、连接断开恢复及数据归属在两端一致 |
| P2 | TUI 特有显示控制 | raw scrollback、TUI 模式、terminal title/statusline、pets、控制台清屏等依赖终端展示 | 记录 CLI-only 行为及其理由；如果有工作台功能映射，确认用户操作结果相同且不会改变 thread 内容 |

## app-server 协议覆盖率验收

本机 schema 的用户可见能力要逐类映射到现有入口。稳定 schema 有 110 个客户端请求，实验 schema 扩展到 194 个。管理员、文件系统底层和遥测方法可归为共享服务能力，但每个方法都要标明由 CLI、工作台 UI 或 app-server 自动处理。不能用“未直接调用”代替核对。

| 协议范围 | 数量 | 当前判断 | 验收状态 |
| --- | ---: | --- | --- |
| Client requests | 稳定 110，experimental 194 | 稳定 API 已按语义分组逐项列在本文件附录；工作台只接入其中部分方法。Experimental API 的额外 84 个请求另行登记，不因未调用就视为 CLI TUI 功能缺失 | 稳定 API 待验收；experimental 待盘点 |
| Server notifications | 88 | 稳定通知按会话、活动、集成、隐私和平台能力分组列在本文件附录；全局事件的路由及部分事件的用户可见语义仍待验收 | 待验收 |
| Server requests | 10 | 现代审批、用户输入、动态工具、MCP elicitation、认证刷新、attestation 和 legacy 请求已按 CLI TUI 源码分类；MCP elicitation 已做 fixture 验收，认证及真实服务端交叉验证仍待核对 | 开发中 |

协议映射验收需要对每个方法给出以下结果之一：工作台有等效入口且已验证、由 app-server 内部自动完成且验证共享状态、CLI TUI 不向用户暴露、平台不支持并有明确可恢复错误。没有映射结果的项不得标为通过。

## 逐项验收记录

每项按以下格式补齐。验收证据至少包括 CLI 步骤、工作台中等效但可使用不同展现形式的操作步骤、请求/通知记录、最终 thread 或账户状态，以及新建/恢复会话结果。工具调用之外的文本交互、快捷键、状态转换、设置及会话管理能力同样逐项核对。

| 日期 | 功能 ID | CLI 操作和观察结果 | 工作台操作和观察结果 | 新建/恢复 | 结论 | 证据 |
| --- | --- | --- | --- | --- | --- | --- |
| 2026-12-13 | CODEX-MODEL-01 | 从 CLI 0.177.4 TUI 二进制确认 `More reasoning` 与 Max/Ultra 选项入口；同一真实 thread 的操作结果未做记录 | 隔离验收覆盖普通档位与 `More reasoning` 的 Max/Ultra 菜单、再次运行 `/model`、默认/当前会话/Plan 范围、设置更新和全局配置写入；真实工作台与 CLI 交叉验证未做 | 模拟新建流程已验，真实恢复与交叉客户端待验 | 开发中 | `tests/CodexPresentationTests.swift` |
| 2026-12-13 | CODEX-INPUT-02 | CLI 0.177.4 在输入框有补全时用 Tab 选建议；无补全时空闲提交、运行中排队 | 已把 Tab 接入共享提交流程，并保证补全控制先处理 Tab；集成验收待运行 | 当前会话状态分流和真实 TUI 交叉操作待验 | 开发中 | `mac/OneTerminal.swift`、`tests/CodexPresentationTests.swift` |
| 2026-12-13 | CODEX-EVENTS-01 | 对照 CLI 0.177.4 通知语义；实际账户事件双向验证未做 | warning/config/deprecation、Guardian、模型重路由/验证、Hook 事件已映射到 transcript；映射单测已新增，session 事件整合待构建验收 | 当前会话事件已覆盖，历史重放和真实 CLI 事件待验 | 开发中 | `mac/CodexTUIEventPresentation.swift`、`tests/CodexTUIEventPresentationTests.swift` |
| 2026-12-13 | CODEX-SETTINGS-01 | 待记录 | 已新增新建 thread 的模型、effort、service tier、权限预设、审批、沙箱和协作模式读回验收 | 新建已验，恢复待验 | 开发中 | `tests/CodexPresentationTests.swift` |
| 2026-12-13 | CODEX-USERINPUT-01 | CLI app-server schema 的 `item/tool/requestUserInput` 要求按问题 ID 返回字符串数组，secret 字段不能写入 transcript | 工作台显示选项、secret 输入和提交状态，fixture 验证 JSON-RPC answer 结构和会话继续完成 | 新建会话已验，恢复会话待验 | 开发中 | `mac/Session.swift`、`mac/OneTerminal.swift`、`tests/CodexPresentationTests.swift` |
| 2026-12-13 | CODEX-PRESENTATION-01 | Codex CLI TUI 与 Nullwave 的菜单外观可不同，操作结果须相同 | `codex-presentation` 隔离验收通过，覆盖新建、恢复、输入、`/model` 档位、`/plan`、权限、requestUserInput、CLI、Shell 和工作树文件入口 | 新建/恢复 fixture 已验，真实账户和双客户端状态同步待验 | 开发中 | `tests/run-macos-tests.sh codex-presentation` |
| 2026-12-13 | CODEX-MODEL-FLOW-02 | `/model` 选择模型后呈现该模型支持的推理档位，Max/Ultra 收在 `More reasoning`；选择档位后再选择应用范围 | fixture 验证完整模型→档位→范围流程、焦点变更后的菜单状态和 `thread/settings/update`/`config/batchWrite` 参数 | 新建与 Plan 会话场景已验，真实恢复和 CLI 交叉读取待验 | 开发中 | `mac/CommandComposer.swift`、`mac/OneTerminalSkills.swift`、`tests/CodexPresentationTests.swift` |
| 2026-12-13 | CODEX-LIFECYCLE-02 | `/archive`、`/delete` 应调用对应 thread 操作并更新 TUI 活动列表 | 正在加入 fixture 验收，覆盖 slash 入口、删除确认、请求 thread ID 和本地侧栏收敛 | 新建/恢复与真实 CLI 交叉结果待验 | 开发中 | `mac/Workspace.swift`、`mac/OneTerminalSkills.swift`、`tests/CodexPresentationTests.swift` |
| 2026-12-14 | CODEX-MCP-01 | CLI TUI 对 MCP form/URL 请求允许 `turnId` 缺省，并返回结构化回答或拒绝/取消动作 | 隔离 GUI fixture 覆盖缺少 `turnId`、输入类型校验、URL 拒绝、取消、排队请求与单次回写 | 新建 fixture 已验；真实 MCP server 与恢复会话待验 | 开发中 | `mac/Session.swift`、`mac/CodexMCPElicitationView.swift`、`tests/CodexPresentationTests.swift` |
| 2026-12-14 | CODEX-TUI-SWITCH-01 | CLI 应继续使用同一 thread，并在返回工作台后保留会话槽和草稿关联 | fixture 验证等待活动回合、同一 thread ID、CLI 接管时空 ID、writer 交接及返回原会话 | fixture 已验；真实 CLI TUI 与账户状态同步待验 | 开发中 | `mac/Workspace.swift`、`mac/CodexTUISwitch.swift`、`tests/CodexTUISwitchTests.swift` |
| 2026-12-14 | CODEX-TUI-TOOLS-01 | CLI TUI 动态工具需按 thread 提供，并把 Worktree 与该 thread 持久关联 | fixture 验证完整工具清单、app-server 读取、Worktree 创建/状态/列出、附件写入以及不受信任项目拒绝且不创建 checkout | fixture 已验；其余动态 thread 工具与真实 CLI 交叉验证待验 | 开发中 | `mac/CodexTUITools.swift`、`mac/CodexTUIThreadTools.swift`、`tests/CodexTUIToolRuntimeTests.swift` |

## 稳定 app-server 方法全量映射（0.177.4）

以下清单覆盖 `codex app-server generate-json-schema` 的稳定协议。每一组列出了该组全部方法名，分组只表示入口和验收目标相同，不表示其中任一项已验收。TUI 使用 Rust 内部事件与 app-server 请求并非一一对应，因此只有 CLI TUI 入口、协议 schema 和工作台实际处理路径三者一致时，才可记为通过。

依据：本机 `codex-cli 0.177.4` 生成的 `ClientRequest.json`、`ServerNotification.json`、`ServerRequest.json` 及各自的 v2 schema；TUI 请求处理参照同版本源码中的 [`app_server_requests.rs`](https://github.com/openai/codex/blob/rust-v0.177.4/codex-rs/tui/src/app/app_server_requests.rs) 与 [`approval_overlay.rs`](https://github.com/openai/codex/blob/rust-v0.177.4/codex-rs/tui/src/bottom_pane/approval_overlay.rs)。

### Client requests（稳定协议 110 项）

| 功能组及完整方法清单 | 分类与现有工作台入口 | 缺失验收 |
| --- | --- | --- |
| `initialize`, `thread/unsubscribe` | 协议连接生命周期，由工作台自动调用。`Session.swift` 已有初始化、退订路径 | 新建、恢复、切换项目、关闭窗口时验证每条连接恰好订阅一次并正确退订；错误时显示可恢复连接状态 |
| `thread/start`, `thread/resume`, `thread/fork`, `thread/archive`, `thread/delete`, `thread/unarchive`, `thread/list`, `thread/read`, `thread/loaded/list`, `thread/turns/list`, `thread/items/list`, `thread/name/set`, `thread/metadata/update`, `thread/revert`, `thread/compact/start`, `thread/inject_items`, `thread/shellCommand` | 会话创建、恢复、列表、名称、归档、删除和历史读取在 `Session.swift`、`Workspace.swift`、slash 菜单中有部分入口；fork、unarchive、metadata、revert、inject 与 shellCommand 尚未完成映射 | 按 CLI 实际入口逐项核对请求参数和 thread ID；执行后用 CLI 与工作台互相重读同一 thread；失败及恢复结果可见；检查 `thread/inject_items` 是否仅为外部客户端 API 而非 TUI 操作 |
| `thread/goal/set`, `thread/goal/get`, `thread/goal/clear` | 对应 CLI `/goal`，工作台目前没有已验证的 goal 面板或命令映射 | 设置、读取、清空后，TUI 与工作台显示同一目标；恢复会话后仍一致 |
| `thread/attachment/add`, `thread/attachment/list`, `thread/attachmentOwner/list`, `thread/attachment/remove` | app-server thread 附件管理 API；输入图片和文件引用属于相近但不等价的工作台入口 | 确认 CLI TUI 是否直接提供 thread 附件管理；若只属于 App 客户端 API，记录为非 TUI 功能；验证附件所有者、跨 thread 列表、移除及恢复行为 |
| `thread/section/move`, `threadSection/list`, `threadSection/create`, `threadSection/update`, `threadSection/delete` | 项目/会话分区 API；工作台侧栏有项目索引，但未发现逐项对应操作 | 先以 TUI 命令/源码确认哪些是 CLI 可见能力；对可见项验证创建、排序、重命名、删除后的跨客户端顺序一致 |
| `thread/approveGuardianDeniedAction` | 对 Guardian 拒绝结果的恢复 API；工作台暂无等价用户入口 | 确认 CLI TUI 对被 Guardian 拒绝的建议是否提供继续操作；如仅用于集成客户端，标为 API-only；否则验证允许后原 thread 是否继续 |
| `turn/start`, `turn/steer`, `turn/interrupt`, `review/start` | 会话发送、运行中 steer、中断和 `/review` 有入口；steer 与队列分流需要区分 | 同一 thread 运行时分别发送新 turn、steer、排队和中断；验证顺序、审批状态、部分输出及 CLI 历史一致 |
| `skills/list`, `skills/extraRoots/set`, `skills/config/write`, `hooks/list` | `$` Skill 菜单和基础设置有部分实现；`/skills`、`/hooks` 语义尚未逐项核对 | 对比项目、用户、额外目录的可见 Skill；验证开关写入与重启回读；Hooks 列表显示来源、状态和警告 |
| `marketplace/add`, `marketplace/remove`, `marketplace/upgrade`, `plugin/list`, `plugin/installed`, `plugin/reconcile`, `plugin/read`, `plugin/skill/read`, `plugin/share/save`, `plugin/share/updateTargets`, `plugin/share/list`, `plugin/share/checkout`, `plugin/share/delete`, `plugin/install`, `plugin/uninstall` | Slash `/plugins` 可见；工作台当前只用 `plugin/installed` 提供输入补全，缺少完整插件和 marketplace 管理入口 | 对比插件版本、启用状态、来源和 marketplace；安装/升级/删除/共享操作完成后用 CLI 刷新验证；失败可恢复且不留下半安装状态 |
| `app/read`, `app/list`, `app/installed` | `app/list` 用于输入框 App 引用，其余能力没有独立管理入口 | 验证分页、可访问/启用状态、读取内容及安装状态；确认 CLI TUI 是提供列表还是只在内部调用；提交 App 引用后验证真实调用结果 |
| `fs/readFile`, `fs/writeFile`, `fs/createDirectory`, `fs/getMetadata`, `fs/readDirectory`, `fs/remove`, `fs/copy`, `fs/watch`, `fs/unwatch` | 文件树和文件编辑通过工作台自己的 Rust 文件层实现，未调用这些 app-server 方法；这是 UI 等价能力，不是协议复用 | 对照 CLI TUI 文件入口验证隐藏文件、权限边界、符号链接、二进制、并发外部变更、watch 失效与刷新；确认 sandbox 语义一致。若 schema 方法只服务第三方 App，单独标为 API-only |
| `model/list`, `modelProvider/list`, `modelProvider/config/write`, `modelProvider/default/set`, `modelProvider/capabilities/read`, `account/gatewayOAuth/read`, `account/gatewayOAuth/login`, `account/gatewayOAuth/cancel` | `/model` 的模型→推理档位→范围链路已接入；Gateway OAuth 与 Provider 管理尚无完整 UI | 按供应商及账户资格验证动态模型、能力、档位、默认 Provider 和登录状态；选择后由 CLI 读取并实际发送同一模型 |
| `experimentalFeature/list`, `experimentalFeature/enablement/set`, `permissionProfile/list`, `config/mcpServer/reload`, `config/read`, `config/value/write`, `config/batchWrite`, `configRequirements/read` | `/experimental`、权限设置和 `/config` 有部分入口，完整配置 schema、约束及 MCP 重载尚未验收 | 对比每项配置的默认值、来源、只读约束、写入回读和重启效果；禁止把缺失/null 字段误写为默认值；MCP reload 后状态要刷新 |
| `mcpServer/oauth/login`, `mcpServerStatus/list`, `mcpServer/resource/read`, `mcpServer/tool/call` | 工作台能展示部分 MCP 工具活动，但没有完整 MCP 服务器、资源和 OAuth 操作面板 | 验证连接状态、OAuth 完成/取消、资源读取、文本/图片结果、工具进度、断连错误和重连；CLI 与工作台对照同一服务器配置 |
| `account/login/start`, `account/login/cancel`, `account/logout`, `account/read`, `account/securitySetup/read`, `account/rateLimits/read`, `account/rateLimitResetCredit/consume`, `account/usage/read`, `account/workspaceMessages/read`, `account/sendAddCreditsNudgeEmail` | 工作台有使用量面板和本机 CLI 账户沿用；完整登录、登出、安全设置、workspace 消息及账户动作尚未逐项映射 | 验证登录成功/取消/失败、计划和 workspace 变化、速率限制稀疏更新、用量窗口及刷新时间；敏感凭据不出现在 transcript、日志或错误提示 |
| `feedback/save`, `feedback/upload` | `/feedback` 有菜单入口 | 保存与上传前显示内容和发送范围；验证离线保存、上传成功/失败、重试和 CLI 端可见状态 |
| `command/exec`, `command/exec/write`, `command/exec/terminate`, `command/exec/resize` | app-server 的独立命令/PTY API；工作台有外部终端入口，但未使用这组方法。CLI 集成 API 与用户点击“打开终端”不是同一操作 | 确认 CLI TUI 是否可启动此类独立命令；若不是 TUI 能力，标为 App/API-only；若要兼容，验证 PTY 输出、stdin、尺寸、退出和取消全链路 |
| `externalAgentConfig/detect`, `externalAgentConfig/import`, `externalAgentConfig/import/recordHistory`, `externalAgentConfig/import/readHistories` | 对应配置检测与 `/import` 迁移能力，工作台没有完整入口 | 验证 Codex 识别来源、导入预览、冲突处理、进度、失败回滚和历史记录；完成后与 CLI 配置目录互相读取 |
| `windowsSandbox/setupStart`, `windowsSandbox/readiness` | Windows 专用接口；当前目标为 macOS 工作台，不应在 macOS 显示为可操作入口 | Windows 验收机验证 setup 开始、完成通知、需重启状态和失败恢复；macOS 确认入口隐藏并给出平台分类 |
| `fuzzyFileSearch` | `@` 文件引用及文件树提供等价搜索，但没有使用 app-server fuzzy-search 会话 API | 大型仓库验证键入延迟、分页/增量结果、取消、隐藏文件与当前工作树边界；输入路径和行范围必须与 CLI 的引用语义一致 |

### Server notifications（稳定协议 88 项）

通知不一定需要显示成 transcript 行。以下分类指定应该由会话视图呈现、由应用级状态消费、作为瞬态数据丢弃，或按平台功能处理。工作台当前 `Session.receive` 先按单个 thread 过滤通知，`account/*`、`app/list/updated`、`skills/changed`、多数 `mcpServer/*` 等全局通知没有 thread ID，会在进入 `Session.notify` 前被丢弃，需放到 application-level router。

| 分类及完整通知清单 | 工作台现状 | 缺失验收 |
| --- | --- | --- |
| 会话状态：`thread/started`, `thread/status/changed`, `thread/readState/changed`, `thread/archived`, `thread/deleted`, `thread/unarchived`, `thread/closed`, `thread/reverted`, `thread/name/updated`, `thread/section/changed`, `thread/attachment/updated`, `thread/goal/updated`, `thread/goal/cleared`, `thread/queue/changed`, `thread/project/updated`, `thread/environment/connected`, `thread/environment/disconnected`, `thread/settings/updated`, `project/changed` | status/name/settings/queue 有处理；其余会话列表元数据不完整 | 多 thread 同时更新、跨客户端 rename/archive/delete/revert、unread、section、goal、attachment、项目和 environment 状态均不得串会话或依赖重启刷新 |
| 会话建议和搜索：`thread/prediction/updated`, `thread/sample/textDelta`, `thread/search/partial`, `fuzzyFileSearch/sessionUpdated`, `fuzzyFileSearch/sessionCompleted` | 没有预测建议、thread search 和 fuzzy search 的统一状态。Sample delta 是 `thread/sample` 请求关联的 provisional 文本，不能直接写入正式 transcript | 验证建议仅显示最终 RPC 确认的内容；搜索增量有 request/session ID 隔离、取消和结束态；不把 provisional sample 当成已发送用户消息 |
| 用量与压缩：`thread/tokenUsage/updated`, `thread/compacted` | token 用量部分处理；`thread/compacted` 已弃用且新协议用 `contextCompaction` item | 对比 total/last/context-window、跨模型累计、压缩前后上下文占比；旧通知和 item 形式都不造成重复记录 |
| Turn 与 transcript：`turn/started`, `turn/completed`, `turn/diff/updated`, `turn/plan/updated`, `item/started`, `item/completed`, `item/agentMessage/delta`, `item/plan/delta`, `turn/moderationMetadata`, `error`, `serverRequest/resolved` | 核心 turn、文本、计划、错误和审批完成有处理路径；diff/moderation/error 详情仍需逐项比对 | 校验并发与乱序事件、重连重放、同一 item 增量、审批完成、moderation 元数据和失败回合状态，不丢失也不重复显示 |
| 命令、PTY 与文件活动：`item/commandExecution/outputDelta`, `item/commandExecution/terminalInteraction`, `item/fileChange/outputDelta`, `item/fileChange/patchUpdated`, `item/mcpToolCall/progress`, `command/exec/outputDelta`, `process/outputDelta`, `process/exited` | turn command/file delta 有部分处理；独立 command/process 输出和 terminal interaction 没有 app-server session 映射 | 验证 stdout/stderr 顺序、base64 解码、PTY 输入回显、resize、退出码、终止和 patch 重叠；独立进程输出不得混入 Codex turn transcript |
| MCP 与 App 集成：`mcpServer/oauthLogin/completed`, `mcpServer/startupStatus/updated`, `mcpServer/event/stream/notification`, `app/list/updated` | thread 内 MCP 工具可见；全局通知无 application-level store | 验证连接、登录成功/失败/取消、工具列表变更、server log/notification、App 可用性刷新及重连；账户或其他 thread 事件不得误覆盖当前状态 |
| 账户、认证和 Provider：`account/updated`, `account/gatewayOAuth/changed`, `account/rateLimits/updated`, `account/login/completed`, `modelProvider/authRecoveryStarted`, `modelProvider/authRecoveryCompleted` | 目前缺少全局通知路由。rate limits 属于稀疏更新，必须与最近完整快照合并 | 登录与 Provider 恢复期间显示准确状态；稀疏 rate-limit 通知不得清空缺失字段；验证账户切换后当前用量、模型资格和速率窗口一起刷新 |
| Skill、外部导入、文件系统和远程状态：`skills/changed`, `externalAgentConfig/import/progress`, `externalAgentConfig/import/completed`, `fs/changed`, `remoteControl/status/changed` | 尚无完整 global router；文件树使用本机 watcher | Skill/plugin/App 来源变更后刷新 picker；导入进度成功/失败可见；fs 变更不依赖轮询；Remote 状态断开/恢复时不得误用本地项目路径 |
| Hook 与审批安全状态：`hook/started`, `hook/completed`, `item/autoApprovalReview/started`, `item/autoApprovalReview/completed`, `autoApprovalReview/strictReviewRequired`, `guardianWarning`, `warning`, `configWarning`, `deprecationNotice`, `windows/worldWritableWarning`, `windowsSandbox/setupCompleted` | warning/config/deprecation、Guardian、Hook 和模型 reroute 已加入 transcript 映射；自动审批 review 和 strict review 尚无等价展示；Windows 事件仅适用于 Windows | Hook/review 状态必须按稳定 ID 更新同一条记录；strict review 触发后能指出需要用户完成的步骤；Guardian warning 绑定正确 thread；Windows 警告不得出现在 macOS |
| 模型路由、安全缓冲与 Provider 状态：`model/rerouted`, `model/verification`, `model/safetyBuffering/updated` | reroute 与 verification 映射到 transcript；buffering 状态未映射 | 当模型切换、验证或安全缓冲导致实际行为改变时，顶部模型、回合状态和 transcript 说明必须一致；没有变化的空事件应忽略 |
| Reasoning 内容：`item/reasoning/summaryTextDelta`, `item/reasoning/summaryPartAdded`, `item/reasoning/textDelta` | 不应把 reasoning 原文当作 assistant 回复；摘要事件与 CLI 可见的可解释状态尚未逐项确认 | 对照 CLI TUI 源码与设置验证哪些摘要允许显示；任何内部 reasoning 原文不得误呈现为普通答复或导出到用户消息 |
| 语音与实时媒体：`thread/realtime/started`, `thread/realtime/itemAdded`, `thread/realtime/item/started`, `thread/realtime/item/transcript/delta`, `thread/realtime/item/completed`, `thread/realtime/transcript/delta`, `thread/realtime/transcript/done`, `thread/realtime/outputAudio/delta`, `thread/realtime/sdp`, `thread/realtime/error`, `thread/realtime/closed` | CLI 有 `/voice` 能力；工作台当前没有实时语音端到端界面 | 在受支持账户验证麦克风权限、文字/音频流、server SDP、停止、重连、错误及 transcript 完成态；无设备或无权限时提供恢复操作 |

### Server requests（稳定协议 10 项，按 CLI TUI 处理方式分类）

| 方法 | 0.177.4 CLI TUI 语义 | 工作台缺失项与验收 |
| --- | --- | --- |
| `item/commandExecution/requestApproval` | 交互审批，TUI 显示命令与运行上下文并允许用户决定 | 保持 thread/turn/item 关联；验证允许/拒绝、network context、再次请求与回合继续 |
| `item/fileChange/requestApproval` | 交互审批，可审阅待应用变更 | 验证 diff、授权目录、accept/decline 和真实落盘状态 |
| `item/permissions/requestApproval` | 交互审批额外权限 | 逐项展示权限范围并验证拒绝、授予及回合状态 |
| `item/tool/requestUserInput` | 交互式问题和回答 | 验证选择、多选、其它输入、secret 字段、取消和恢复会话 |
| `item/tool/call` | 客户端执行 TUI 动态工具 | 验证工具注册、参数校验、调用进度、超时、失败和结果持久化 |
| `mcpServer/elicitation/request` | TUI 审批层明确支持 MCP elicitation，既可 form 也可 URL；响应 action 包含 accept、decline、cancel | 这是当前实际功能缺口：请求只强制 `serverName`、`threadId`，`turnId` 可缺省；工作台现有统一 guard 要求活动 `turnId`，会误拒绝独立 elicitation。实现 form schema 校验、URL 展示、取消/拒绝和 response `content` 后，再验证 MCP server 确实收到答复 |
| `account/chatgptAuthTokens/refresh` | 不进入 TUI 交互请求队列。schema 说明 managed auth 使用服务正常刷新流程，external auth 由客户端刷新再调用登录 API | 属于认证宿主责任，不应伪装成会话审批。工作台沿用本机 managed Codex 登录时验证刷新不泄密且会话可恢复；若声明支持 external auth，必须实现安全刷新/重新登录，否则显式标记该认证模式不支持 |
| `attestation/generate` | TUI 请求分发器明确拒绝，不显示用户选择 | 当前 guard 返回“活动会话外”错误，需改成与 CLI 等价的 method-specific unsupported 响应；不得要求 thread/turn ID或伪造 token |
| `applyPatchApproval` | 仅供 deprecated 的 legacy `SendUserTurn` / `SendUserMessage` 协议；0.177.4 TUI dispatcher 明确拒绝该请求。现代 `turn/start` 使用 `item/fileChange/requestApproval` | 归类为 legacy/CLI-only unsupported，而非缺少现代 patch 审批界面。若工作台继续仅支持现代 `turn/start`，收到旧请求时返回清楚、可恢复的 unsupported 结果 |
| `execCommandApproval` | 仅供 deprecated legacy turn 协议；0.177.4 TUI dispatcher 明确拒绝。现代审批方法是 `item/commandExecution/requestApproval` | 归类为 legacy/CLI-only unsupported；对照 TUI 错误语义返回可恢复结果，避免与现代命令审批混淆 |

### Experimental 协议范围

本机 `codex app-server generate-json-schema --experimental` 输出 194 个 client request，相比稳定协议多 84 项；server notification 与 server request 数量仍为 88 和 10。新增端点需要单独确认 CLI 0.177.4 是否启用了对应 feature gate，以及 TUI 是否实际露出入口。当前已知 queue 方法属于 experimental：`thread/queue/add`, `thread/queue/list`, `thread/queue/update`, `thread/queue/delete`, `thread/queue/reorder`, `thread/queue/start`。因此工作台队列界面虽然调用这些方法，仍需验证当前 Codex CLI/app-server 是否协商启用；仅在 schema 中存在不能证明生产 TUI 支持。
