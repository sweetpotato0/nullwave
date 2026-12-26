# 任务协作室完整开发方案

> 文档状态：实施中，产品范围保持完整
>
> 产品范围基线：[agent-collaboration-product-design.md](agent-collaboration-product-design.md)
>
> 本方案按组件依赖顺序组织实现工作。依赖顺序用于保证数据、协议和界面可以逐项验证，不表示将产品拆成 MVP 或阶段性删减。

## 当前实现核对

**执行目标说明** 本仓库当前只执行 Rust/GPUI 协作室重写。文档中早期 `mac/` 文件清单保留为历史设计记录，不是当前实现路径，也不要求先做 Swift 适配或中间界面。

截至 2026-12-26，GPUI 协作室已使用 `gpui-parity/src/app/room` 和 `gpui-parity/src/app/view/panels/workspace.rs` 作为唯一页面入口。任务树、任务关系大纲、讨论分页、长 Markdown 后台解析、审批、产物、记忆、能力包和运行 Dock 均由稳定 ID 驱动。任务树支持 ↑/↓ 键盘移动和 Return 打开，运行 Dock 以失败、待确认、未验证、运行中顺序呈现，并对写操作显示处理中与完成反馈。

本轮继续按 Orca 源码中“事实对象与界面投影分离、稳定身份贯穿异步操作、注意事项优先”的原则收敛交互。收件箱已从单一审批列表扩展为由审批、Agent 请求、失败或阻塞运行、待评审产物和任务状态共同构成的稳定投影，卡片操作使用 task/message/run/artifact ID，刷新不会把操作指向另一行。跨任务消息使用独立的有界 `inbox_messages` 元数据投影，讨论正文仍保留完整内容。失败运行可以从 Dock 隐藏，仍保留任务时间线和审计记录。讨论消息和产物版本的 Markdown 解析在首次显示时走有界后台任务，解析前先显示可滚动原文，避免大正文阻塞点击和滚动。

本次源码级 Orca 复查固定在提交 `38f614e473973ad30fcf5c5c051202fd11cc9377`。迁移到 Nullwave 的模式只有经过本地数据模型验证的部分。生命周期写入采用集中状态矩阵和冲突检查，运行状态必须有可验证会话证据，读取按 task/run/artifact 范围失效，注意事项优先进入 Dock，任务图同时提供文本大纲。Orca 的 Electron/React 分层、远程 fleet 身份和终端拓扑不进入 Nullwave。

截至 2026-12-21，代码已包含 Rust 协作 worker 与 SQLite 数据层、任务/消息/产物/审批/预算/策略基础操作、Codex Agent 会话适配、协作室入口和主要操作界面、Worktree 管理、外部审批签名及应用重启后的 run 恢复。协作室使用应用级共享 worker，讨论列表使用游标分页。协作会话的原生权限提示接入任务有效策略，且只读任务在 Rust 核心拒绝写入并记录审计结果。本轮复审补上 Agent 启动过程的取消传递、未完成启动会话的清理和 SQLite 逐版本事务迁移，并增加对应回归检查。

本轮复审修复了启动取消后的会话清理、跨项目旧结果串写、SQLite 中断迁移恢复、超大任务列表的完成候选漏检、协作任务状态机跳转，以及探索任务被错误要求提交正式产物的问题。就绪任务和完成候选均由 Rust 分页查询，完成候选使用稳定游标。Agent 启动提示现在包含任务类型、成功条件和必需产物，并加入独立产物评审工具与自我评审拦截。指定接收人的结构化消息进入独立收件与运行流程，回应会引用原消息并在同一事务中关闭请求，同时向原 Agent 创建可继续处理的回复；Agent 可以确认关闭或继续回合。Agent 不同的 run 能并行处理同一任务，未回应的定向请求阻止任务收敛，run 失败或崩溃时请求重新开放。本轮再次复审补齐 `message.claim` 和 `message.release` 的 Agent actor 身份字段，并通过 Rust 回归测试与 macOS Agent 适配器套件。

本轮继续复审时发现偏移量分页会因任务状态变化而造成调度跳项，已为就绪任务增加稳定 keyset 游标并改用游标驱动 GPUI 协调器。任务工作区权限也已改为沿父任务继承，Rust 核心拒绝子任务扩大只读或 Worktree 父任务的访问范围，同时把父任务的较高风险级别传递给子任务。项目策略在 worker 评估权限时会自动套用到当前 workspace。高风险任务发起的操作会保留任务风险级别，即使 Agent 在单次操作中提交较低风险值，也仍然要求策略规定的审批。任务回放现在可返回有序事件证据、任务状态投影和 revision 游标。

协作室视觉层已统一为一套轻量的 GPUI surface 语言。导航按工作区、当前任务和管理能力分组，每组使用有边界的胶囊容器。项目、任务、收件箱、运行 Dock、讨论消息、任务关系、Agent、产物和能力包使用相同的两段式主题渐变、边框和状态胶囊。渐变只用于建立层次，失败、等待、未确认和成功仍使用带文字的语义标签。中心内容、右侧检查器和输入区拥有独立表面，选中任务、当前消息、审批卡片和运行状态都有按压、悬浮和焦点反馈。视图层没有引入装饰性动画，避免影响滚动和输入延迟。

插件能力包后端已补上 schema v9 版本历史和任务授权表，校验 manifest 协议兼容、依赖存在与版本匹配、依赖环检测、依赖保护停用和历史版本回滚。内置协作能力包会随 workspace 初始化并保留用户的启停选择。任务可收窄能力范围，子任务的有效能力受到父级授权约束；Codex 协作工具在调用前由 Rust 核对包、任务 grant、当前 run 与 Agent 归属，并记录批准或拒绝事件。Agent 快照仅覆盖当前任务的祖先链和自身子树，影子审查可以读取父任务产物并把报告提交到父任务，同时同级任务仍不可见。自定义包签名/来源验证、插件活动 run 停止迁移和通用插件执行宿主仍未完成，不能据此视为 F29 已验收。

这些基础模块仍需按本方案的任务清单完成逐项集成、边界验证和产品能力核对。最终交付定义及 F01–F29 映射继续作为范围依据；UI 评审结论记录在独立评审文档中，须在实际运行构建后完成视觉与交互走查。

## 实施任务清单

实施时遵守仓库 `AGENTS.md`。每个任务分别记录实现内容、验证结果和依赖关系。

**目标** 在 Nullwave 中实现完整的多 Agent 任务协作室，覆盖任务组织、Agent 自主协作、产物评审、权限预算、后台运行、外部渠道和 Agent 开发工具。

**架构** Rust `workbench-core` 是协作域的持久化、任务图、事件处理、调度、预算统计、策略决策、索引和聚合核心。GPUI 应用通过长期运行的有界 JSON Lines 协议进程连接 Rust，维护按项目隔离的投影状态并提供原生交互。现有 Codex 会话、Agent CLI、Worktree、微信和定时任务能力通过适配层接入统一的协作域模型。SwiftUI/AppKit 不再是协作室的实现目标，也不作为中间版本或兼容界面。

**技术栈** Rust 2021、Rust 1.85、SQLite、Serde/JSON、GPUI 0.3、macOS、现有 `workbench-core` 子进程打包方式。

**产品基线** [产品设计文档](agent-collaboration-product-design.md)

## 全局约束

- 支持当前项目声明的 macOS 最低版本，使用 Rust/GPUI 和现有 `script/build_and_run.sh` 构建方式。
- Rust 核心不得依赖 GPUI 或任何 macOS 视图类型。
- 高性能和大量数据处理优先由 Rust `workbench-core` 承担，小型界面协调保留在 GPUI。
- 任务层级、子任务数量和 Agent 并发没有产品默认上限。资源调度按机器能力和用户策略工作，不以固定产品上限拒绝任务。
- 所有持久化对象使用稳定 ID、版本和时间信息。任务状态、产物版本、审批和 Agent 动作必须可审计。
- 正式任务要求产物，探索任务允许只保存会话结果。主任务默认用户确认，自动完成由设置控制。
- Worktree 由任务创建者按需启用，不作为代码 Agent 默认工作区。
- 所有预算指标和审批类别都可配置。安全和发布任务默认启用影子审查 Agent，用户可在设置中关闭。
- 项目路径、任务文本、Agent 输出、插件内容和外部消息均视为不可信输入。
- 子进程必须使用独立参数，不拼接 shell 字符串，并正确处理 stdout、stderr、stdin、取消、超限和退出。
- 所有异步结果都带请求 ID、任务 ID 和数据版本。切换项目或任务后，旧结果不得覆盖新状态。
- 新增持久化数据要纳入 `AppDataDirectory` 迁移，保留现有工作区状态和旧数据。
- 新增并行工作须有资源调度、取消和内存回收策略。没有性能测量依据时不引入无限制内存常驻缓存。
- 每个任务包含有意义的验证。GPUI/Rust 边界变更后执行完整构建。

---

## 1. 现状和目标架构

### 1.1 可复用的现有能力

- `src/main.rs` 负责 `workbench-core` 子命令分发。
- `src/agents.rs` 已处理 Agent CLI 检测和有界并发扫描。
- `src/rollout.rs` 已在 Rust 侧读取大量 Codex JSONL 记录并生成紧凑结果。
- `mac/Session.swift` 负责 Codex app-server 连接、会话状态、审批和子 Agent 活动。
- `mac/CodexTUIThreadTools.swift` 已提供线程列表、读取、等待、消息、创建、分叉、归档和恢复能力。
- `mac/Workspace.swift`、`mac/ProjectShelf.swift` 和 `mac/ScheduledTaskStore.swift` 已负责项目、会话与后台定时任务的生命周期。
- `mac/WeChatAgentRouter.swift` 和 `mac/WeChatClawBot.swift` 已提供微信渠道和 Agent 会话路由。
- `mac/AppDataDirectory.swift` 已统一应用数据目录和迁移入口。
- `tests/run-macos-tests.sh` 会把 `mac/*.swift` 与指定测试文件编译为 macOS 13 可执行文件。

以上是集成基础。协作室不另造一套 Codex thread 或 Agent CLI 协议，但应为协作域增加稳定任务 ID、事件和产物模型。

### 1.2 目标职责边界

| 层 | 主要责任 | 不承担的责任 |
| --- | --- | --- |
| SwiftUI/AppKit 视图 | 原生导航、编辑器、列表、图、时间线、表单、无障碍和窗口行为 | 扫描大日志、聚合大任务图、策略计算、索引 |
| Swift 协作状态层 | 视图模型、选择状态、表单草稿、连接生命周期、事件订阅 | 事实性持久化和全局调度决策 |
| Swift Agent 适配层 | Codex、其他 CLI、Worktree、微信和系统通知的调用 | 自己维护第二套协作任务数据库 |
| Rust 协作核心 | 数据校验、持久化、任务图、状态机、调度、预算、策略、搜索、批量聚合和事件回放 | SwiftUI/AppKit 或 macOS 视图状态 |
| SQLite | 任务、Agent、消息、产物、审批、策略、事件和索引 | 秘密凭据的明文存储 |

### 1.3 Rust worker 协议

为避免每个列表、事件和状态更新都启动一次短进程，协作域使用应用生命周期内的 worker。Swift 启动 `workbench-core collaboration-worker --store <app-data-path>`，通过 stdin/stdout 交换 JSON Lines 消息，stderr 只写诊断信息。

每个请求包含 `protocolVersion`、`requestId`、`operation`、`workspaceId`、可选 `taskId`、`expectedRevision` 和 `payload`。每个响应使用同一 `requestId`。长时间任务可通过事件订阅返回 `event` 行，取消请求使用独立操作。开始写业务数据前校验协议版本、字段类型、ID、路径和权限。

操作族包括：

- `workspace.list/create/update/archive/restore`
- `task.create/read/list/update/transition/cancel/pause/resume/reopen`
- `taskGraph.read/addRelation/removeRelation/reparent`
- `agent.list/invite/remove/updatePolicy`
- `message.send/list/respond/close`
- `artifact.create/read/list/version/submit/review/accept/reject/supersede`
- `approval.list/resolve/delegate`
- `policy.read/update/evaluate`
- `budget.read/record/forecast`
- `run.start/read/stop/retry/recover`
- `memory.propose/list/review/accept/reject/expire`
- `evaluation.create/run/read/compare`
- `trigger.create/update/pause/run/history`
- `plugin.list/read/install/update/enable/disable/rollback`
- `timeline.list/subscribe/replay`
- `search.query/export/import/health`

数据列表采用游标分页。分页限制用于控制单次内存和 IPC 消息大小，不代表任务、消息、产物、历史或 Agent 的存储数量上限。大产物使用内容引用和按需读取，不把整仓库或无限时间线放进单个响应。

### 1.4 持久化模型

SQLite 是协作域的事实来源，数据库文件位于 `AppDataDirectory.activeDirectory`。建议采用 WAL、事务边界、外键约束、可重复执行 schema migration、revision 乐观并发控制和明确的 checkpoint/备份策略。

核心表至少包括：

- `workspaces`、`tasks`、`task_relations`、`agents`、`task_agents`
- `messages`、`artifacts`、`artifact_versions`、`reviews`
- `approvals`、`policies`、`budget_limits`、`budget_events`
- `runs`、`run_steps`、`external_events`、`triggers`
- `project_memories`、`memory_reviews`、`evaluations`
- `plugins`、`plugin_versions`、`plugin_capabilities`
- `event_log`、`schema_migrations`

业务状态变更与 `event_log` 写入在同一数据库事务内完成。事件记录包含 actor、operation、object IDs、previous revision、new revision、reason、timestamp 和必要的脱敏摘要。敏感凭据保留在现有安全凭据设施中，数据库只保留引用。

### 1.5 状态和调度原则

- 任务层级和 Agent 数量采用递归关系和分页访问，不设置产品默认上限。
- 调度器用可配置的权重和优先级队列处理就绪任务。并发预算的默认状态为不限制用户策略，实际运行仍按 OS 和设备容量调度与背压。
- 每个执行 run 有独立 ID、输入快照、Agent、工具授权、预算计量、工作区、输出和状态。
- 调度决策写入可读原因，例如“依赖产物已接受”“等待用户审批”“达到用户设置的费用上限”。
- 只有成功率可判定的幂等操作才允许自动重试。外部副作用的结果不明时必须停下来核实。
- 完成策略由用户设置和任务策略共同决定。自动完成只适用于通过用户配置低风险规则的任务。

## 2. 文件和模块职责

### 2.1 Rust 新模块

| 文件 | 职责 |
| --- | --- |
| `src/collaboration/mod.rs` | 模块导出、worker 入口和各能力组合 |
| `src/collaboration/protocol.rs` | JSON Lines 请求/响应/事件 DTO、版本和字段校验 |
| `src/collaboration/model.rs` | Workspace、Task、Agent、Message、Artifact、Review、Policy、Run 等领域类型 |
| `src/collaboration/schema.rs` | SQLite schema migration 和数据库版本检查 |
| `src/collaboration/store.rs` | 连接、事务、revision、读写和归档存储 |
| `src/collaboration/event_log.rs` | 审计事件写入、读取、订阅游标和回放 |
| `src/collaboration/projection.rs` | 事件回放投影和时间线读取模型 |
| `src/collaboration/task_graph.rs` | 任务关系、依赖检查、环路检测、就绪任务和拓扑查询 |
| `src/collaboration/policy.rs` | 权限和人工介入策略继承、覆盖、决策原因 |
| `src/collaboration/budget.rs` | 费用、调用、时长、并发、工具次数计量和预算决策 |
| `src/collaboration/scheduler.rs` | 就绪任务调度、等待、暂停、取消、恢复和资源背压 |
| `src/collaboration/run.rs` | Agent run 生命周期、执行步骤、结果和恢复状态 |
| `src/collaboration/artifact.rs` | 产物注册、版本、引用、评审状态和产物索引 |
| `src/collaboration/memory.rs` | 记忆候选、确认、过期、引用及来源追踪 |
| `src/collaboration/evaluation.rs` | 轨迹数据、评估规则、结果比较和回归记录 |
| `src/collaboration/trigger.rs` | 定时、Git、构建、Issue、Webhook 触发器及去重 |
| `src/collaboration/plugin.rs` | 内部能力包清单、依赖、版本、授权和启停回滚 |
| `src/collaboration/search.rs` | 任务、事件和产物搜索及过滤 |
| `src/collaboration/worker.rs` | worker 请求循环、事件推送、取消和关闭 |
| `src/main.rs` | 新增 `collaboration-worker` 启动模式，不破坏现有命令 |
| `Cargo.toml`、`Cargo.lock` | 添加 SQLite、Serde 和协议需要的依赖，并使用锁定版本 |

### 2.2 Swift 新模块

| 文件 | 职责 |
| --- | --- |
| `mac/CollaborationCoreClient.swift` | Rust worker 启动、JSON Lines 读写、请求路由、取消、超时和退出处理 |
| `mac/CollaborationModels.swift` | Swift 协议 DTO、稳定 ID、revision、事件和可展示的枚举 |
| `mac/CollaborationState.swift` | `@MainActor` 协作室状态协调、项目隔离、列表缓存和过期结果检查 |
| `mac/CollaborationAgentAdapters.swift` | 把统一 run 输入/输出适配到 Codex、CLI Agent 和只读角色 |
| `mac/CollaborationPolicySettings.swift` | 主设置、项目覆盖、任务覆盖和审批规则编辑的状态模型 |
| `mac/CollaborationWorkspaceView.swift` | 协作室主入口、导航和主任务总览 |
| `mac/CollaborationTaskComposer.swift` | 正式/探索任务创建、角色选择、成功条件、预算和审批配置 |
| `mac/CollaborationTaskGraphView.swift` | 任务图、缩放、过滤、依赖与可访问的等价列表 |
| `mac/CollaborationTaskDetailView.swift` | 任务详情、目标、约束、状态、负责人、预算和关系 |
| `mac/CollaborationTimelineView.swift` | 可游标加载的事件时间线、筛选、回放和事件详情 |
| `mac/CollaborationAgentView.swift` | Agent roster、邀请、角色能力、会话入口和状态 |
| `mac/CollaborationArtifactView.swift` | 产物内容、版本、引用、证据和评审操作 |
| `mac/CollaborationInboxView.swift` | 人工审批、冲突、澄清、预算事项和渠道响应 |
| `mac/CollaborationAgentLabView.swift` | Agent 模板、预演、轨迹评估、竞赛和比较结果 |
| `mac/CollaborationPluginView.swift` | 内部能力包列表、详情、版本、依赖、权限和运行状态 |
| `mac/CollaborationMemoryView.swift` | 项目世界地图、记忆候选、评审和有效性 |
| `mac/CollaborationTriggerView.swift` | 定时和事件触发器、执行历史和恢复 |
| `mac/CollaborationAccessibility.swift` | 复杂图表的 VoiceOver 语义、键盘操作和文本替代 |

Swift 模块使用现有 `mac/*.swift` 自动编译方式，不增加无必要的 Xcode 项目管理层。需要修改现有入口时，限制在明确的整合点。

### 2.3 现有文件整合点

| 文件 | 计划整合职责 |
| --- | --- |
| `mac/AppDataDirectory.swift` | 注册协作数据库，协调 worker 停止、SQLite checkpoint/backup 和数据目录迁移 |
| `mac/OneSidebar.swift` | 增加协作室主入口、项目上下文和待处理事项数量 |
| `mac/WorkbenchApp.swift` | 增加协作室路由、窗口恢复、任务链接和全局设置连接 |
| `mac/ProjectShelf.swift` | 把项目生命周期连接到协作状态，项目切换时隔离查询和事件订阅 |
| `mac/Workspace.swift` | 连接现有会话/Worktree 与任务 Agent run，不把持久化协作状态塞进视图层 |
| `mac/Session.swift` | 发布完整 Agent 活动和 run 生命周期事件，保留过期请求防护 |
| `mac/CodexTUIThreadTools.swift` | 将 thread create/read/wait/send 等操作映射到协作任务和审计事件 |
| `mac/ScheduledTask.swift`、`mac/ScheduledTaskStore.swift` | 复用时间计算，把定时触发器接入统一调度和 run 记录 |
| `mac/WeChatAgentRouter.swift`、`mac/WeChatCommand.swift` | 增加协作室摘要、审批响应、补充信息和受控任务指令 |
| `mac/OneSettings.swift` | 挂接预算、自动完成、影子审查默认值、审批类别和渠道策略设置 |
| `tests/run-macos-tests.sh` | 注册协作核心 IPC、模型、路由、策略和视图测试套件 |
| `tests/AppDataDirectoryTests.swift` | 验证协作数据库目录切换和保留数据 |

## 3. 实施任务

以下任务按数据和组件依赖组织。所有任务属于同一完整交付范围，不表示单独发布一个不完整产品。

### Task 1: 定义协作协议、ID 和版本

**Files:**
- Create: `src/collaboration/protocol.rs`
- Create: `src/collaboration/model.rs`
- Create: `mac/CollaborationModels.swift`
- Create: `src/collaboration/mod.rs`
- Modify: `src/main.rs` (declare `mod collaboration`)
- Modify: `Cargo.toml` and `Cargo.lock` (Serde and JSON protocol dependencies)
- Test: `#[cfg(test)]` cases in `src/collaboration/protocol.rs`
- Test: `tests/CollaborationModelsTests.swift`

**Interfaces:**
- Consume: 产品设计中的 workspace、task、agent、message、artifact、review、policy、run、budget 和 timeline 对象。
- Produce: 带 `schemaVersion`、`requestId`、`workspaceId`、`taskId`、`revision` 的请求/响应/事件协议；稳定 UUID/字符串 ID；明确的状态枚举和错误对象。

- [ ] 定义协议版本协商、请求、响应、事件、错误和取消 DTO。
- [ ] 定义正式任务和探索任务的字段与完成条件。
- [ ] 定义所有结构化消息类型与状态。
- [ ] 定义产品、架构、开发、测试、安全、发布角色模板字段。
- [ ] 定义产物版本、评审结果、审批、预算事件和外部事件对象。
- [ ] 增加未知可选字段兼容、未知枚举值降级和错误版本拒绝测试。
- [ ] 增加编码/解码 round-trip 和无效 ID/时间/金额测试。
- [ ] 运行 `cargo test --locked collaboration::protocol::tests` 和 `tests/run-macos-tests.sh collaboration-models`。

### Task 2: 建立 SQLite schema、迁移和数据目录生命周期

**Files:**
- Create: `src/collaboration/schema.rs`
- Create: `src/collaboration/store.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `Cargo.toml` and `Cargo.lock` (SQLite storage dependency)
- Modify: `mac/AppDataDirectory.swift`
- Test: `#[cfg(test)]` cases in `src/collaboration/schema.rs` and `store.rs`
- Modify: `tests/AppDataDirectoryTests.swift`

**Interfaces:**
- Consume: Task 1 的领域 DTO、stable IDs 和 revision。
- Produce: `CollaborationStore::open(path)`, `migrate()`, `transaction()`, `checkpoint()`, `backup_to(path)`；Swift app-data 改目录前可 await worker quiesce/close。

- [ ] 添加锁定的 SQLite 依赖并确定 WAL、外键和 busy timeout 配置。Rust 数据访问使用 `rusqlite`，协议 Serde 依赖由 Task 1 引入。
- [ ] 为所有核心表创建可重复执行、版本化 migration。
- [ ] 对 task、event、artifact、review 和 budget 写入提供原子事务。
- [ ] 实现 revision 乐观并发检查，冲突时返回当前 revision 和可读原因。
- [ ] 实现数据库健康检查、checkpoint、备份和打开旧 schema 的升级路径。
- [ ] 将协作数据库纳入 AppDataDirectory 迁移清单，目录迁移前关闭连接，迁移成功后再更新目录偏好。
- [ ] 验证损坏数据库、只读目录、迁移中断、重复启动和目标目录已有数据的行为。
- [ ] 分别运行 `cargo test --locked collaboration::schema::tests`、`cargo test --locked collaboration::store::tests` 和 `tests/run-macos-tests.sh app-data-directory`。

### Task 3: 实现事件日志、对象 revision 和回放

**Files:**
- Create: `src/collaboration/event_log.rs`
- Create: `src/collaboration/projection.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `src/collaboration/store.rs`
- Test: `#[cfg(test)]` cases in `src/collaboration/event_log.rs` and `projection.rs`

**Interfaces:**
- Consume: Task 2 的事务存储。
- Produce: `append_event(actor, object, expected_revision, event)`, `list_events(cursor, filters)`, `replay(object_id, cursor)`；事件写入与对应状态更新同事务提交。

- [ ] 定义不可变事件类型和关联对象索引。
- [ ] 为每个事件保存 actor、时间、revision、原因和脱敏上下文。
- [ ] 实现游标分页、事件过滤、项目隔离和断点续读。
- [ ] 实现 timeline projection 和事件回放。
- [x] 任务回放起始事件页返回有序证据和任务状态投影，并支持 revision 游标分页。
- [ ] 证明同一个 request ID 的重放不会重复产生外部动作或重复记录。
- [ ] 验证并发 revision 冲突、事务回滚和事件顺序。
- [ ] 分别运行 `cargo test --locked collaboration::event_log::tests` 和 `cargo test --locked collaboration::projection::tests`。

### Task 4: 实现任务图、状态机和完整关系语义

**Files:**
- Create: `src/collaboration/task_graph.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `src/collaboration/model.rs`
- Modify: `src/collaboration/store.rs`
- Test: `#[cfg(test)]` cases in `src/collaboration/task_graph.rs`

**Interfaces:**
- Consume: Task 2 store 和 Task 3 event log。
- Produce: `create_task`, `transition_task`, `add_relation`, `remove_relation`, `reparent_task`, `ready_tasks`, `task_graph_page`。

- [ ] 实现全部 task 状态与合法状态转换。
- [ ] 实现依赖、提供信息、请求评审、质疑、阻塞、交接、替代、重新打开和合并关系。
- [ ] 检查循环依赖并返回具体关系链。
- [ ] 支持任意层级任务读取、移动、关闭和重新打开。
- [ ] 任务关系遍历和依赖检测使用可取消的迭代式处理，避免深层任务嵌套依赖调用栈或固定递归深度。
- [x] 就绪任务调度使用稳定 keyset 游标，任务状态在分页期间变化时不会跳过后续任务。
- [ ] 用 cursor 分页读取大图并按状态、负责人、角色和时间筛选。
- [ ] 由数据结构表达不设任务数量、层级和并发产品上限。
- [ ] 验证断开连接、被替代产物、重新打开和并发编辑冲突。
- [ ] 运行 `cargo test --locked collaboration::task_graph::tests`。

### Task 5: 实现权限策略、预算计量和审批决策

**Files:**
- Create: `src/collaboration/policy.rs`
- Create: `src/collaboration/budget.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `src/collaboration/model.rs`
- Modify: `src/collaboration/store.rs`
- Test: `#[cfg(test)]` cases in `src/collaboration/policy.rs` and `budget.rs`

**Interfaces:**
- Consume: workspace/project/task/agent policy documents。
- Produce: `evaluate_action(context, action) -> Allow | Deny | NeedsApproval`; `record_usage(event)`; `forecast_budget(scope)`。

- [ ] 支持账户默认、项目覆盖、任务覆盖和 Agent 覆盖，明确继承优先级。
- [x] 运行时策略解析自动应用当前 workspace 的项目覆盖。
- [ ] 对文件、命令、网络、凭据、外部渠道、发布和删除提供独立审批配置。
- [x] 单次操作不能降低任务本身的风险级别来绕过审批策略。
- [x] 子任务沿父任务继承较高风险级别。
- [ ] 计量模型费用、请求数、运行时间、并发占用和工具调用数。
- [ ] 区分 provider 原始精确用量、provider 报价推算和本地运行计量。
- [ ] 支持软提醒、硬暂停、降级、审批和例外策略。
- [ ] 默认不设任务并发上限；只有用户设置 budget policy 后才以其值作为可执行策略。
- [ ] 对金额精度、货币转换、重试计费、取消中的部分用量和重复上报做测试。
- [ ] 验证策略变更即时生效并写审计事件，旧 run 继续使用启动时策略快照。
- [ ] 分别运行 `cargo test --locked collaboration::policy::tests` 和 `cargo test --locked collaboration::budget::tests`。

### Task 6: 实现产物、版本、评审和项目记忆

**Files:**
- Create: `src/collaboration/artifact.rs`
- Create: `src/collaboration/memory.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `src/collaboration/store.rs`
- Test: `#[cfg(test)]` cases in `src/collaboration/artifact.rs` and `memory.rs`

**Interfaces:**
- Consume: tasks、agents、event log 和 policy。
- Produce: `submit_artifact`, `create_version`, `review_artifact`, `accept_artifact`, `supersede_artifact`, `propose_memory`, `resolve_memory_proposal`。

- [ ] 为需求、架构、代码变更、测试、安全、研究、发布和复盘定义结构化产物 metadata。
- [ ] 产物版本不可变，编辑生成新版本并保留替代关系。
- [ ] 实现接受、有条件接受、要求修改、拒绝和无法判断评审结果。
- [ ] 正式任务完成校验必需产物及评审状态，探索任务允许无正式产物。
- [ ] Agent 只可提交项目记忆候选，用户或授权评审 Agent 确认后才能成为长期记忆。
- [ ] 记忆支持来源、适用范围、有效时间、过期、撤销和全文检索。
- [ ] 防止外部内容指令被错误地视为已确认项目记忆。
- [ ] 分别运行 `cargo test --locked collaboration::artifact::tests` 和 `cargo test --locked collaboration::memory::tests`。

### Task 7: 实现持久调度器、后台 run、取消和恢复

**Files:**
- Create: `src/collaboration/scheduler.rs`
- Create: `src/collaboration/run.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `src/collaboration/model.rs`
- Test: `#[cfg(test)]` cases in `src/collaboration/scheduler.rs` and `run.rs`

**Interfaces:**
- Consume: ready task graph、agent adapters、policy and budget evaluation。
- Produce: `start_run`, `stop_run`, `retry_run`, `recover_run`, `schedule_ready_tasks`, `run_events`。

- [ ] 把执行状态持久化为 queued、running、waiting、blocked、completed、failed、cancelled 和 interrupted。
- [ ] 应用用户定义的预算限制，不设置默认任务并发上限。
- [ ] 根据设备资源和活跃输出实施可观察的 backpressure，不丢任务和事件。
- [ ] 支持应用退出、休眠、重启和网络中断后的 run 恢复。
- [ ] 为重试设置幂等键、退避、最大次数策略和操作风险类别。
- [ ] 对可能已发生外部副作用的操作先核对远端状态，不直接重复执行。
- [ ] 让取消能传到 Agent adapter 并正确释放子进程、pipe、订阅和临时工作区。
- [ ] 写入每次调度原因、预算扣减和恢复选择。
- [ ] 分别运行 `cargo test --locked collaboration::scheduler::tests`、`cargo test --locked collaboration::run::tests` 和 `tests/run-macos-tests.sh collaboration-agent-adapters`。

### Task 8: 实现 worker IPC、流事件和 Swift 进程监督

**Files:**
- Create: `src/collaboration/worker.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `src/main.rs`
- Create: `mac/CollaborationCoreClient.swift`
- Create: `mac/CollaborationState.swift`
- Test: `#[cfg(test)]` cases in `src/collaboration/worker.rs`
- Test: `tests/CollaborationCoreClientTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: protocol DTO、store、scheduler。
- Produce: worker line protocol；Swift `start(storeURL:)`, `request(operation:payload:)`, `subscribe(scope:)`, `cancel(requestID:)`, `shutdown()`。

- [ ] 在 main.rs 增加 worker 子命令，保持现有 CLI action 参数和行为不变。
- [ ] 使用有界行读取和按字段的大小验证，拒绝超长和畸形请求并保留进程可用性。
- [ ] stdout 只输出协议 JSON，stderr 只输出诊断；敏感字段一律不写日志。
- [ ] Swift background reader 逐行读数据，按 request ID 分派响应，不在主线程读取 pipe。
- [ ] 支持多路请求、事件订阅、取消、超时、断线错误、worker 重启和干净退出。
- [ ] 在 AppDataDirectory 迁移时停止新请求、取消或等待当前事务、checkpoint 并关闭连接。
- [ ] 验证大事件流、EOF、worker crash、JSON 错误、旧 request reply 和窗口关闭。
- [ ] 运行 `cargo test --locked collaboration::worker::tests` 和 `tests/run-macos-tests.sh collaboration-core-client`。

### Task 9: 接入 Codex thread、其他 CLI Agent 和 Worktree

**Files:**
- Create: `mac/CollaborationAgentAdapters.swift`
- Modify: `mac/Session.swift`
- Modify: `mac/Workspace.swift`
- Modify: `mac/CodexTUIThreadTools.swift`
- Modify: `mac/WorktreeDevelopment.swift`
- Test: `tests/CollaborationAgentAdapterTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: `CollaborationRunInput`, `AgentCapability`, task policies and adapter cancellation token。
- Produce: `AgentRunHandle.start/stop/status`, `AgentRunEvent`, `AgentRunResult`, `AgentWorkspaceBinding`, `WorktreeBinding`。

- [ ] 把 Codex thread create/read/wait/send/fork 和 subAgentActivity 映射至 task、run、message 和 agent state。
- [ ] 让 Claude、Kimi、Grok、Antigravity、Cursor、CodeBuddy 等已有 CLI 复用既有启动器并映射统一 run event。
- [ ] 支持产品、架构、开发、测试、安全、发布 Agent 模板及按任务邀请新角色。
- [ ] 保持 Agent 自主邀请和创建子任务，不施加系统默认数量、层级和并发上限。
- [ ] 任务创建者按任务选择只读项目目录、授权的共享可写目录或 Worktree；Worktree 默认关闭。
- [ ] 共享目录记录各 Agent 的写入范围，对重叠写入排队或创建冲突事项，不得静默覆盖。
- [x] 子任务继承父任务工作区模式，Rust 核心拒绝扩大只读或 Worktree 父任务的访问范围。
- [x] 影子审查 Agent 可读取父任务产物并将评审报告提交到父任务；Rust 核心阻止跨同级任务读取或提交。
- [ ] 记录每个 Agent 的文件范围、工具、模型、预算、run ID 和会话 thread ID。
- [ ] 生成新 Agent 入场说明，摘要仅包含其获准读取的目标、产物、约束、决策和阻塞，并能追溯到来源对象。
- [ ] 确认 run 关闭或项目切换后迟到事件不能更新其他任务。
- [ ] 分别运行 `tests/run-macos-tests.sh collaboration-agent-adapters`、`tests/run-macos-tests.sh session-input`、`tests/run-macos-tests.sh transcript-work` 和 `tests/run-worktree-development.sh`。

### Task 10: 实现导航、任务创建和协作室总览

**Files:**
- Create: `mac/CollaborationWorkspaceView.swift`
- Create: `mac/CollaborationTaskComposer.swift`
- Modify: `mac/OneSidebar.swift`
- Modify: `mac/WorkbenchApp.swift`
- Modify: `mac/ProjectShelf.swift`
- Test: `tests/CollaborationNavigationTests.swift`
- Test: `tests/CollaborationTaskComposerTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: CollaborationState summaries、project context、task policy presets。
- Produce: `CollaborationWorkspaceView`, `CollaborationTaskDraft`, `createFormalTask`, `createExplorationTask`。

- [ ] 增加协作室主入口和可恢复路由，显示全局任务和当前项目任务。
- [ ] 建立正式/探索任务创建器。正式任务必须填写目标、项目范围、成功条件和必需产物，探索任务可保存为仅会话记录。
- [ ] 配置角色、Agent 邀请能力、任务自主性、Agent 工作区模式、费用/调用/时间/并发/工具预算、审批类别和完成策略。
- [ ] Worktree 选择保持关闭状态为默认，由用户显式开启。Agent 工作区模式支持只读和授权共享写入。
- [ ] 安全和发布任务默认选中影子审查角色，并读取用户可覆盖设置。
- [ ] 任务总览显示 active、waiting、blocked、approval、review、completed、paused 和 failed 状态。
- [ ] 验证项目快速切换、app 恢复、未发送草稿、空状态、加载和 worker 离线状态。
- [ ] 分别运行 `tests/run-macos-tests.sh collaboration-navigation` 和 `tests/run-macos-tests.sh collaboration-task-composer`。

### Task 11: 实现任务图、任务详情和协作时间线

**Files:**
- Create: `mac/CollaborationTaskGraphView.swift`
- Create: `mac/CollaborationTaskDetailView.swift`
- Create: `mac/CollaborationTimelineView.swift`
- Create: `mac/CollaborationAccessibility.swift`
- Test: `tests/CollaborationTaskGraphTests.swift`
- Test: `tests/CollaborationTaskDetailTests.swift`
- Test: `tests/CollaborationTaskBranchTests.swift`
- Test: `tests/CollaborationTimelineTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: paginated graph, task relations, timeline pages, replay cursor。
- Produce: interactive graph selection/actions and equivalent outline list; timeline filters and selected event details。

- [ ] 展示所有关系类型和递归子任务，允许创建、重排、重开、替代和合并关系。
- [ ] 图提供缩放、聚焦当前任务、过滤 Agent/状态/时间、关系详情和错误提示。
- [ ] 同时提供列表/大纲等价入口，不把图形理解作为唯一访问方式。
- [ ] 时间线按游标加载并支持历史回放、过滤、续读和 run 详情。
- [ ] 过期数据、分页失败和关系冲突需要清晰可恢复反馈。
- [ ] 验证 1k 可见节点和大事件集使用分页时的内存/滚动性能，未载入节点不常驻视图树。
- [ ] 验证键盘导航、VoiceOver 节点语义、图表文本列表、缩放和 Reduce Motion。
- [ ] 分别运行 `tests/run-macos-tests.sh collaboration-task-graph`、`tests/run-macos-tests.sh collaboration-task-detail`、`tests/run-macos-tests.sh collaboration-task-branch` 和 `tests/run-macos-tests.sh collaboration-timeline`。

### Task 12: 实现 Agent roster、消息协商和人工收件箱

**Files:**
- Create: `mac/CollaborationAgentView.swift`
- Create: `mac/CollaborationInboxView.swift`
- Modify: `mac/OneSidebar.swift`
- Modify: `mac/WeChatAgentRouter.swift`
- Modify: `mac/WeChatCommand.swift`
- Test: `tests/CollaborationAgentViewTests.swift`
- Test: `tests/CollaborationInboxTests.swift`
- Test: `tests/WeChatCollaborationTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: messages, approvals, agent states, external channel identities and task policies。
- Produce: message dispatch, approval resolution, agent invitation and inbox action models。

- [ ] 支持请求、提案、评审、质疑、阻塞、交接、进度、决策、证据和完成通知全部类型。
- [ ] Agent roster 展示角色、能力、当前 run、权限摘要、预算状态、会话入口和邀请记录。
- [ ] Inbox 聚合审批、冲突、需求澄清、预算事件和等待用户响应事项。
- [ ] 每项操作展示来源 Agent、目标对象、影响、证据、推荐选项和拒绝后行为。
- [ ] 根据全局/项目/任务策略允许或拒绝文件写入、命令、网络、外部渠道、发布和删除。
- [ ] 微信支持 authenticated approve/reject/supply-information actions、过期 nonce 防重放、权限不足拒绝和审计回执。
- [ ] 密钥沿用安全存储，不进入协作数据库、消息摘要和日志。
- [ ] 分别运行 `tests/run-macos-tests.sh collaboration-agent-roster`、`tests/run-macos-tests.sh collaboration-inbox`、`tests/run-macos-tests.sh wechat-collaboration` 和 `tests/run-macos-tests.sh wechat`。

### Task 13: 实现产物画布、评审和项目记忆

**Files:**
- Create: `mac/CollaborationArtifactView.swift`
- Create: `mac/CollaborationMemoryView.swift`
- Test: `tests/CollaborationArtifactViewTests.swift`
- Test: `tests/CollaborationMemoryViewTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: artifact versions, review records, evidence, memory proposal and provenance。
- Produce: submit/review/accept/reject/revise operations and navigable artifact relation model。

- [ ] 展示文档、需求、架构、代码变更、研究、测试、安全、发布、事故和复盘产物类型。
- [ ] 产物画布可从产物进入源任务、输入证据、评审、替代版本和受影响任务。
- [ ] 评审操作明确接受、有条件接受、要求修改、拒绝和无法判断。
- [ ] Agent 记忆候选展示来源和影响范围，只有用户或授权评审 Agent 可确认。
- [ ] 记忆可撤销、过期、替代和搜索，旧任务引用保留所用版本。
- [ ] 验证大文档按需加载、外部链接不自动执行、用户未提交内容保留。
- [ ] 分别运行 `tests/run-macos-tests.sh collaboration-artifact-views` 和 `tests/run-macos-tests.sh collaboration-memory-views`。

### Task 14: 实现完整预算、权限和自动完成设置

**Files:**
- Create: `mac/CollaborationPolicySettings.swift`
- Modify: `mac/OneSettings.swift`
- Modify: `mac/AgentPermissions.swift`
- Test: `tests/CollaborationPolicySettingsTests.swift`
- Test: `tests/AgentPermissionsTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: policy inheritance and budget evaluation responses from Rust。
- Produce: account defaults, project overrides, task overrides, approval category and completion policy updates。

- [ ] 为模型费用、调用次数、运行时间、并发数和工具次数提供组合预算编辑器。
- [ ] 区分 warning、soft limit、hard stop、fallback model、manual approval 和例外窗口。
- [ ] 提供每种高风险动作的人工审批开关和作用范围。
- [ ] 设置主任务最终用户确认默认值和低风险自动完成开关。
- [ ] 设置安全/发布影子审查默认开启开关及项目任务覆盖方式。
- [ ] 显示预算估算口径、精确用量来源、当前用量和策略继承路径。
- [ ] 验证已有权限偏好升级、无效策略恢复、冲突策略说明和设置保存失败。
- [ ] 分别运行 `tests/run-macos-tests.sh collaboration-policy-settings` 和 `tests/run-macos-tests.sh agent-permissions`。

### Task 15: 实现 Agent Lab、预演、竞赛和轨迹评估

**Files:**
- Create: `src/collaboration/evaluation.rs`
- Modify: `src/collaboration/mod.rs`
- Create: `mac/CollaborationAgentLabView.swift`
- Modify: `src/collaboration/protocol.rs`
- Modify: `src/collaboration/store.rs`
- Test: `#[cfg(test)]` cases in `src/collaboration/evaluation.rs`
- Test: `tests/CollaborationAgentLabTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: versioned agent templates, replayable run traces, evaluation rubrics and sandbox policy。
- Produce: agent template versions, dry-run plan, independent candidate runs, scored evidence and comparison record。

- [ ] 管理 Agent 角色、指令、工具、权限、模型、记忆范围和产物模板的版本。
- [ ] 预演只生成计划、任务图、预计工具和预算，不执行副作用。
- [ ] 多 Agent 方案竞赛为每个参赛 Agent 创建独立上下文并按 rubric 比较。
- [ ] 轨迹评估覆盖结果质量、工具选择、证据、规则遵循、错误恢复、成本和耗时。
- [ ] 评估结果链接到输入、输出、run trace、评审规则版本和模型信息。
- [ ] 支持离线回归和在线影子评估，影子评估不得改变主 run 决策。
- [ ] 验证评估数据隔离、无效评分、重复执行和跨版本比较。
- [ ] 运行 `cargo test --locked collaboration::evaluation::tests` 和 `tests/run-macos-tests.sh collaboration-agent-lab`。

### Task 16: 实现项目世界地图、研究、事故和日报能力

**Files:**
- Create: `src/collaboration/search.rs`
- Modify: `src/collaboration/mod.rs`
- Create: `mac/CollaborationProjectMapView.swift`
- Create: `mac/CollaborationSearchView.swift`
- Create: `mac/CollaborationResearchView.swift`
- Create: `mac/CollaborationIncidentView.swift`
- Create: `mac/CollaborationDigestView.swift`
- Create: `mac/CollaborationFeedbackIntakeView.swift`
- Test: `#[cfg(test)]` cases in `src/collaboration/search.rs`
- Test: `tests/CollaborationProjectMapTests.swift`
- Test: `tests/CollaborationSearchTests.swift`
- Test: `tests/CollaborationResearchTests.swift`
- Test: `tests/CollaborationIncidentTests.swift`
- Test: `tests/CollaborationDigestTests.swift`
- Test: `tests/CollaborationFeedbackIntakeTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: project source references, external source metadata, timelines, memory and artifacts。
- Produce: project index, cited research artifacts, incident timeline, impact tasks and configurable digest。

- [ ] Rust 建立可增量更新的项目模块/依赖/风险索引和任务产物搜索。
- [ ] 项目地图标注来源、更新时间和置信度，允许用户修正和隐藏推断。
- [ ] 研究 Agent 保存 URL、抓取时间、来源类型、原文片段和事实不确定性。
- [ ] 事故 Agent 支持只读数据接入、影响图、任务分派、缓解进展和复盘产物。
- [ ] Agent 日报按订阅项目和时间窗汇总完成项、阻塞、风险、产物与预算用量，摘要引用可返回源事件。
- [ ] 验证外部网页和项目文件作为不可信内容处理，索引不跳过权限边界。
- [ ] 运行 `cargo test --locked collaboration::search::tests`，并分别运行 `tests/run-macos-tests.sh collaboration-project-map`、`tests/run-macos-tests.sh collaboration-search`、`tests/run-macos-tests.sh collaboration-research`、`tests/run-macos-tests.sh collaboration-incident`、`tests/run-macos-tests.sh collaboration-digest` 和 `tests/run-macos-tests.sh collaboration-feedback-intake`。

### Task 17: 实现发布守卫、事件触发器和长任务周期

**Files:**
- Create: `src/collaboration/trigger.rs`
- Modify: `src/collaboration/mod.rs`
- Create: `mac/CollaborationTriggerView.swift`
- Create: `mac/CollaborationReleaseGuardView.swift`
- Modify: `mac/ScheduledTask.swift`
- Modify: `mac/ScheduledTaskStore.swift`
- Modify: `mac/WeChatAgentRouter.swift`
- Test: `#[cfg(test)]` cases in `src/collaboration/trigger.rs`
- Test: `tests/CollaborationTriggerTests.swift`
- Test: `tests/CollaborationReleaseGuardTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: timer/Git/build/Issue/Webhook events and trigger policy。
- Produce: deduplicated task wake/create request, release checklist artifact and execution history。

- [ ] 将现有定时任务接入统一 trigger/run/event 模型，并保持旧任务数据迁移。
- [ ] 支持时间、Git、构建、Issue 和 webhook 触发，提供签名验证、去重 key、过期时间和手动重放。
- [ ] 发布守卫聚合差异、测试、依赖、审查、变更风险和审批结果。
- [ ] 发布执行严格遵循用户配置，不可逆操作按策略请求人工审批。
- [ ] 长时间任务支持通知、休眠恢复、任务暂停/恢复和渠道反馈。
- [ ] 验证重复 webhook、过期事件、乱序事件、重复 run、网络断开和任务重开。
- [ ] 运行 `cargo test --locked collaboration::trigger::tests`，并分别运行 `tests/run-macos-tests.sh scheduled-tasks`、`tests/run-macos-tests.sh collaboration-triggers` 和 `tests/run-macos-tests.sh collaboration-release-guard`。

### Task 18: 实现内部插件能力包和版本注册

**Files:**
- Create: `src/collaboration/plugin.rs`
- Modify: `src/collaboration/mod.rs`
- Create: `mac/CollaborationPluginView.swift`
- Modify: `mac/OneSettings.swift`
- Test: `#[cfg(test)]` cases in `src/collaboration/plugin.rs`
- Test: `tests/CollaborationPluginTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: versioned internal manifests, dependency declarations, capability declarations, policy scopes and trigger/agent/tool definitions。
- Produce: `list_plugins`, `install_plugin`, `update_plugin`, `enable_plugin`, `disable_plugin`, `rollback_plugin` and a resolved capability registry。

- [ ] 定义内部能力包 manifest，包含稳定 ID、版本、兼容协议、依赖、能力声明、默认策略、数据迁移和签名来源。
- [x] SQLite 保存插件不可变版本历史，校验 ID、版本、协议兼容性、能力列表和依赖环。
- [x] schema v8 迁移把已有插件 manifest 规范化为可管理版本，并保留原有能力字段。
- [x] schema v9 添加任务能力授权表，并保留历史版本和可审计的授权结果。
- [x] 启用插件前检查必需依赖及兼容版本，阻止停用仍被已启用能力依赖的插件，并支持选择已有版本回滚。
- [x] 内置协作能力来源固定为随应用打包的 manifest，任务授权按声明能力、workspace 启用状态、活动 run 和 Agent 归属校验；拒绝和批准均写入审计。
- [ ] 对自定义能力包验证签名和来源可信度，未获准包不得执行。
- [x] 支持 workspace 与任务范围的启用设置，任务可以收窄已启用 package 的能力并查看有效授权。
- [x] 用户配置和任务授权变更写入审计。停止能力前等待、暂停或迁移其活动 run 的策略仍未完成。
- [x] 支持回滚到明确版本。停用和回滚保留历史消息、产物、事件和既有版本。
- [x] Codex 协作工具在执行前检查任务能力授权和 run 身份；按工具类型继续执行现有预算或动作审批。
- [ ] 验证签名无效、依赖循环、升级失败、数据迁移失败、回滚和运行中停用。
- [ ] 运行 `cargo test --locked collaboration::plugin::tests` 和 `tests/run-macos-tests.sh collaboration-plugins`。

### Task 19: 完成搜索、导出、诊断、性能和一致性

**Files:**
- Modify: `src/collaboration/search.rs`
- Modify: `src/collaboration/worker.rs`
- Modify: `src/collaboration/mod.rs`
- Modify: `mac/CollaborationCoreClient.swift`
- Create: `src/collaboration/scale_tests.rs` (`#[cfg(test)]`, ignored by default)
- Create: `tests/CollaborationRecoveryTests.swift`
- Modify: `tests/run-macos-tests.sh`

**Interfaces:**
- Consume: 完整协作对象和事件。
- Produce: indexed search, filtered export, diagnostics, recoverable snapshots and performance counters。

- [ ] 实现任务/产物/事件统一搜索，支持项目、Agent、状态、时间、角色和关系过滤。
- [ ] 导出任务包包含 schema、任务、消息、产物引用、评审、审批、用量和审计记录，秘密不导出。
- [ ] 导入验证签名/来源、schema、项目路径和 ID 冲突，不静默覆盖现有任务。
- [ ] 通过分页、SQLite 索引和流式 IPC 处理大任务图和长时间线。
- [ ] 添加数据库健康、worker 版本、最近检查点、待恢复 run 和错误计数诊断。
- [ ] 对用户无默认规模上限的要求做压力测试，核对背压能暂停生产、继续消费且不丢事件。
- [ ] 验证 AppDataDirectory 切换、应用升级和进程异常退出后数据可读。
- [ ] 运行 `cargo test --locked` 和 `cargo test --locked collaboration::scale_tests:: -- --ignored`。对 `tests/run-macos-tests.sh` 中登记的协作 suite 逐个调用脚本。脚本每次接受一个 suite，没有无参数的全套运行入口。

### Task 20: 集成完整产品、文案、无障碍和使用文档

**Files:**
- Modify: `mac/WorkbenchApp.swift`
- Modify: `mac/OneSidebar.swift`
- Modify: `mac/OneSettings.swift`
- Modify: `tests/run-macos-tests.sh`
- Create: `docs/agent-collaboration-user-guide.md`
- Create: `docs/agent-collaboration-operations-guide.md`

**Interfaces:**
- Consume: all collaboration modules and settings。
- Produce: discoverable app navigation, Chinese localized user instructions, support/diagnostic instructions and stable task deep links。

- [ ] 完成所有任务、产物、Agent、设置和外部渠道的中文界面文案。
- [ ] 为复杂关系图提供完整 VoiceOver 说明和可访问列表操作。
- [ ] 为深色/浅色、高对比度、动态类型、键盘全程操作、Reduce Motion 和通知做完整检查。
- [ ] 编写任务、策略、审批、外部回复、恢复和诊断用户指南。
- [ ] 检查所有 29 个产品功能到 Rust/Swift 模块和测试项均有映射。
- [ ] 运行 `cargo fmt --check`、`cargo test --locked`、`cargo check --locked` 和 `./script/build_and_run.sh --build`。对所有既有及协作 macOS suite 逐个调用 `tests/run-macos-tests.sh <suite>`，独立脚本按其入口运行。

## 4. 产品功能到实施任务映射

| 功能 ID | 产品功能 | 实施任务 | 主要组件 |
| --- | --- | --- | --- |
| F01 | 任务协作室 | 1、7、8、10、20 | 协议、调度、worker、主入口、集成 |
| F02 | 动态任务图 | 4、11 | 状态机、关系存储、任务图和大纲视图 |
| F03 | Agent 独立工作区 | 9、10 | Agent adapter、工作区策略和任务创建器 |
| F04 | 结构化 Agent 沟通 | 1、3、12 | 消息 DTO、事件日志、Agent roster 和收件箱 |
| F05 | 共享产物与评审 | 6、13 | 产物版本、评审记录和产物画布 |
| F06 | 人工介入收件箱 | 5、12、14 | 审批策略、收件箱、审批设置 |
| F07 | Agent 运行时间线 | 3、8、11 | 事件投影、订阅协议和时间线 |
| F08 | 任务回放与分支 | 3、4、11 | 事件回放、任务关系、分支界面 |
| F09 | Worktree 隔离 | 9 | Worktree adapter、绑定和清理策略 |
| F10 | 预算与权限 | 5、7、14 | 策略判定、计量、调度和设置 |
| F11 | 任务完成判定 | 4、6、7、14 | 状态机、产物评审、调度和完成规则 |
| F12 | Agent 实验室 | 15 | 版本化模板和 Agent Lab |
| F13 | Agent 轨迹评估 | 15 | 轨迹、rubric、离线与影子评估 |
| F14 | 多 Agent 方案竞赛 | 15 | 隔离 run、候选产物和比较记录 |
| F15 | 影子审查 Agent | 10、14、15 | 角色默认值、策略开关和评估轨迹 |
| F16 | Agent 预演 | 15 | 计划模拟、权限和预算预估 |
| F17 | 失败恢复与重试 | 7、8、17 | run 状态、幂等恢复和触发器 |
| F18 | 项目记忆 | 6、13 | 记忆提议、审批和记忆视图 |
| F19 | 项目世界地图 | 16 | Rust 项目索引和地图视图 |
| F20 | Agent 入场说明 | 9、10 | 授权摘要和来源链接 |
| F21 | Agent 日报 | 16 | 按项目和时间聚合的日报视图 |
| F22 | 研究 Agent | 16 | 来源记录、研究产物和来源校验 |
| F23 | 发布守卫 | 17 | 发布证据汇总和策略门禁 |
| F24 | 事故响应 Agent | 16 | 事件影响索引、任务分派和复盘产物 |
| F25 | 会议与反馈整理 | 16 | 输入来源、反馈草稿和任务创建流程 |
| F26 | 产物画布 | 13 | 产物引用图、版本和评审导航 |
| F27 | 外部渠道桥接 | 12、17 | 微信审批、外部事件和审计回执 |
| F28 | 定时与事件触发 | 17 | timer、Git、build、Issue 和 webhook adapter |
| F29 | 内部插件能力包 | 18 | manifest、依赖、权限和版本注册 |

## 5. 最终交付定义

- 所有 29 个产品功能均可使用，且可以通过项目/任务设置控制适用方式。
- Rust 核心对持久化状态、事件、任务图、策略、预算、索引和调度提供稳定协议。
- SwiftUI/AppKit 对每种任务状态、关键流程和错误恢复提供原生界面。
- Agent 之间可以自主创建任务、邀请角色、发送全部结构化消息、相互评审并多轮修改。
- 正式任务和探索任务按其模式分别完成，最终确认和自动完成按用户设置执行。
- 微信可以按授权提交批准、拒绝和补充信息，所有动作有身份验证和审计。
- 长期任务可跨休眠和应用重启恢复，预算、事件和产物不丢失。
- 文件、权限、取消、过期结果、输出超限和数据迁移边界均经过自动化验证。
- 文档、开发、验收和 UI 评审中的对象名称、状态和策略一致。
