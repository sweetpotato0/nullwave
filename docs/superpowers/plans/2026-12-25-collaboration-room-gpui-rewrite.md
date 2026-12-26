# GPUI 任务协作室整体重写计划

> **For agentic workers:** 实施时逐项勾选本计划。实现顺序用于处理依赖，不代表分阶段发布或中间产品。

**目标** 在 GPUI/Rust 中一次性重写任务协作室，使任务、Agent 执行、沟通、审批、产物和恢复工作区成为同一个完整、可持续运行的协作工作空间。

**架构** Rust 协作核心继续作为持久化和领域规则的唯一事实来源，GPUI 通过异步命令和按范围读取的投影呈现状态。协作室从一个集中式页面拆成任务导航、任务工作区、上下文检查器和运行总览，并以稳定身份、显式生命周期、revision 和局部失效连接起来。

**技术栈** Rust 2021、Rust 1.85、SQLite、Serde/JSON、GPUI 0.3、现有 Rust 后台执行与事件通知设施。

**设计基线** 当前 Rust 协作模型、仓库 `AGENTS.md` 和本计划中的 Orca 源码研究结论。当前 GPUI 实现位于 `gpui-parity/src/app` 与 `src/collaboration`。

## 全局约束

- 协作室由 GPUI 和 Rust 实现，数据、规则和交互按 Nullwave 的项目工作台设计。
- 交付目标是整体重写后的完整协作室，不保留旧协作室作为第二套界面，也不设置中间发布版本或兼容 UI。
- 保留用户现有项目、任务、消息、运行、产物、审批、记忆和能力包数据，并通过事务迁移升级数据库。
- Rust 核心不依赖 GPUI 的视图类型，不在 UI 线程执行 SQLite 查询、仓库遍历、进程 I/O 或大文本解析。
- 异步结果必须核对 `requestId`、项目身份、任务身份和视图 revision；失效请求应取消或丢弃。
- 所有列表使用稳定排序和游标分页。大消息和大产物不设 16 MiB 或 64 MiB 的总内容拒绝阈值，传输和渲染按需分块。
- 项目路径、仓库文件和 Agent 输出均视为不可信输入。校验路径、权限、状态转换、输出分块和并发写入。
- 每项行为改动补充覆盖关键边界的验证。最终执行 `cargo fmt --check`、`cargo check --locked` 和 `./script/build_and_run.sh --build`。

---

## 1. 目标与当前问题

现有协作室入口和核心操作已存在，Rust 侧包含任务、Agent、结构化消息、产物版本、审批、策略、事件、Worktree、插件和 worker。但 GPUI 页面仍集中在 `gpui-parity/src/app/view/panels.rs::room_page`，一处函数同时负责频道导航、任务讨论、Agent、产物、记忆、时间线、能力包、详情弹窗和表单。`NullwaveApp` 中又分散保存大量 `room_*` 字段，后台请求分别使用全局 panel revision、消息 revision 和任务 revision。

这会造成协作数据模型与页面状态脱节。任务层级、依赖和运行状态不容易一眼理解，讨论和运行过程没有统一的任务上下文，项目切换或快速切换任务时也需要依赖多套分散的过期检查。当前 `CollaborationWorkspaceData` 通过 `serde_json::Value` 聚合多个区域，无法准确表达各区域的 revision、分页边界和独立刷新范围。`src/collaboration/store.rs` 与 `src/collaboration/worker.rs` 也承载大量不相干的读写分支，协议边界和投影职责需要收拢。

重写后，任务是工作空间的主轴。用户从任务树选中一个任务，协作讨论、运行状态、子任务图、产物、审批和事件均针对该任务展示。需要全局处理的审批进入独立收件箱。Agent、记忆、能力包和用量继续保留，进入清楚的管理或上下文区域，不再和当前任务讨论争用同一层导航。

## 2. Orca 源码研究与可迁移结论

研究对象是 Orca 仓库提交 `159b4f5a8ae45c7257ad7dd3b5b3fe09bf66f658`。源码副本当时位于 `/tmp/orca-source-review-new`。以下是源码模式分析，不表示 Nullwave 已实现这些功能。

| Orca 源码 | 源码里解决的问题 | Nullwave 的采用方式 |
| --- | --- | --- |
| `src/main/runtime/orchestration/db/dispatch-context/dispatch-context-store.ts`、`dispatch-completion.ts` | 持久化派发、运行、工作者之间的身份和交接证据 | 让一个 `Run` 对应稳定的执行尝试身份，并持久化它关联的 Agent 会话、进程 incarnation、Worktree、取消和结束证据。任务是意图，Run 是一次尝试，运行界面不靠临时数组索引找记录。 |
| `src/main/runtime/orchestration/db/lifecycle-transition.ts` | 检查当前状态、合法转移和并发条件，再在同一事务内更新实体 | 把 Task、Run、Approval、Message 和 Artifact 的合法转移集中到 Rust 领域服务。写操作携带 `expectedRevision`，状态、事件和相关审计一起提交。 |
| `src/main/runtime/orchestration/coordinator/coordinator-dag-convergence.ts` | 从持久化任务状态检查 DAG 是否收敛 | 保留 Nullwave 的正式任务收敛规则，由 Rust 检查未完成子任务、依赖、必需产物及评审、未响应请求、审批和活动 Run。Agent 的文字回复不等于任务完成。 |
| `src/main/runtime/orchestration/crew/crew-read-model.ts`、`crew-changes.ts`、`crew-database-watch.ts` | 让变更按关注对象和 facet 唤醒读者，复用投影并避免整图反复读取 | 新建 Nullwave 的 `CollaborationRoomReadModel`。按 workspace、task、run、agent 和 artifact 记录订阅相关性。任务讨论变化不触发能力包、项目记忆和整个任务图的重建。 |
| `src/main/runtime/orchestration/crew/agent-orchestration-graph-revision.ts`、`db/cache-revisions/orchestration-cache-revisions.ts` | 将持久化 revision 与身份范围用于缓存有效性，并处理外部 revision 倒退 | 为任务图、任务详情、讨论流、Agent roster、产物、收件箱和时间线定义独立 revision。revision 倒退或数据库恢复后通过 epoch 令旧缓存失效。 |
| `src/main/runtime/orchestration/dock/worker-dock-activity.ts`、`src/shared/orchestration/dock/worker-dock.ts`、`WorkerDockRoster.tsx` | 从会话与进程证据推导工作状态，并以紧凑 dock 呈现大量 worker | 建立协作室底部运行总览。区分启动、运行、等待、需要用户、空闲、失败、意外退出和无法验证。心跳保留在内存，只有有意义的状态变化才写入数据库。行数较多时窗口化，焦点行和滚动锚点保持稳定。 |
| `src/shared/workspace-layout/tab-groups/tab-group-layout-tree.ts`、`terminal-pane-tree.ts` | 使用稳定 pane ID 和 split tree 表示可恢复布局 | 用稳定 pane 身份保存任务会话、讨论、diff、终端和产物预览布局。移动、分屏和关闭由纯布局转换处理，并恢复焦点、滚动锚点和分隔比例。 |
| `src/renderer/src/components/editor/combined-diff/CombinedDiffViewer.tsx`、`load-sections`、`scroll-viewport`、`src/shared/file-review/diff-comment-mutation.ts` | 对大型 diff 分 section 加载、虚拟滚动、保留锚点并把评论绑定到准确代码范围 | 对代码变更 Artifact 按文件和 section 延迟加载，复用 Nullwave 文件树、编辑器和 diff 能力。评审评论绑定 Artifact ID、版本、文件和行范围。局部失败只重试失败 section。 |

这些设计适合 Nullwave 的原因是它们处理了协作状态规模扩大后的实际一致性、局部更新、长列表和恢复问题。直接照搬 Orca 的 Electron/React/TypeScript 分层、跨主机协议、fleet 身份、旧客户端兼容和完整终端拓扑会给单机 GPUI 工作台引入不必要的复杂度。Nullwave 只迁移经过本地数据模型和用户工作流验证的模式，不复制 Orca 的名称、界面或所有实体。

## 3. 目标结构

```mermaid
flowchart TD
    V[GPUI 协作室视图组件] --> C[CollaborationRoomController]
    C --> R[按范围读取的 Room Read Model]
    C --> Q[领域命令与异步请求]
    R --> P[Typed Projection 与 Revision]
    Q --> W[Collaboration Worker]
    W --> D[Rust 协作领域服务]
    D --> S[SQLite Store 与事务]
    S --> E[持久化事件与 Facet 变更]
    E --> R
    P --> V
```

### 文件职责

| 路径 | 职责 |
| --- | --- |
| `src/collaboration/model.rs` | 稳定领域实体、状态枚举、执行身份和 revision 类型。 |
| `src/collaboration/protocol.rs` | 版本化命令、查询、投影 envelope、游标、分块内容和结构化错误。 |
| `src/collaboration/store.rs` 与新建的 `src/collaboration/store/` | SQLite 连接、事务和按领域拆分的 repository 查询。现有公共 store facade 保留，实体读写实现拆入任务、消息、Run、Artifact、Approval 和 workspace 文件。 |
| `src/collaboration/read_model.rs` 与 `change.rs` | 构造按关注范围的页面投影，归并数据库变更并发布 facet 失效通知。 |
| `src/collaboration/lifecycle.rs` | Task、Run、Approval、Message、Artifact 状态机，乐观并发检查和收敛规则。 |
| `src/collaboration/worker.rs` 与新建的 `src/collaboration/worker/` | worker 生命周期和有界请求循环。命令解析、查询、投影、内容块读取按责任拆分。 |
| `gpui-parity/src/app/room/mod.rs` | 协作室入口和面板组装。 |
| `gpui-parity/src/app/room/controller.rs` | 项目隔离、请求生命周期、投影缓存、焦点与持久化页面状态。 |
| `gpui-parity/src/app/room/navigation.rs`、`task_tree.rs`、`inbox.rs` | 全局导航、分层任务树、待办和审批收件箱。 |
| `gpui-parity/src/app/room/task_workspace.rs`、`discussion.rs`、`task_graph.rs`、`artifacts.rs`、`timeline.rs` | 当前任务主工作区各独立视图。 |
| `gpui-parity/src/app/room/agent_roster.rs`、`run_dock.rs`、`inspector.rs` | Agent 角色与运行状态、底部运行总览、任务上下文检查器。 |
| `gpui-parity/src/app/room/message_content.rs`、`artifact_content.rs` | 大内容分块、Markdown block 解析、viewport 虚拟化和 selection/copy。 |
| `gpui-parity/src/app/room/layout.rs` | 协作室 pane tree、稳定 ID、分屏、移动和恢复。 |
| `gpui-parity/src/app.rs`、`gpui-parity/src/app/view/panels.rs` | 只保留路由与顶层生命周期整合，移除旧巨型 `room_page` 及重复的协作室字段。 |

## 4. 目标信息结构与交互

### 4.1 主工作区

- 顶栏显示项目身份、当前位置面包屑、任务状态、活动 Run 数量、快捷新建和任务搜索。任务、Agent 会话、产物和历史链接可返回原任务上下文。
- 左栏显示带层级的任务树。子任务明确缩进，父任务可折叠。每行显示状态、负责人、运行中或等待中的简短标记、未读请求和失败提示。提供搜索、状态过滤和稳定游标分页。
- 左栏的收件箱显示待审批、澄清、权限、冲突和失败处理项，带未读数和优先级。点开一项会定位到对应任务、Run 或产物。
- 中央区显示当前任务标题、目标、成功条件和任务状态，并提供「协作」「任务图」「产物」「时间线」四个同一任务上下文中的视图。
- 「协作」按事件顺序混合结构化讨论、Run 进度、Agent 交接、审批请求和产物提交。行可展开证据和来源，用户可筛选 Agent、事件类型和状态。消息输入保留草稿、回复、提及、附件、权限提示和异步发送结果。
- 右侧检查器展示当前任务的 Agent/Run、成功条件和完成阻塞原因、依赖、权限、预算、Worktree 与最新产物。窄窗口下可折叠，不压缩中央正文到不可用宽度。
- 底部运行总览条显示当前 workspace 的运行中、等待、待用户处理和失败项。收起时显示计数与最重要告警，展开后窗口化显示完整 roster，可停止、打开会话、打开任务或清除已处理失败。
- Agent 模板、项目记忆、能力包和用量继续存在。它们放在 workspace 管理区域或检查器相应子页，保留已有授权、启停、review 和预算操作。

### 4.2 状态和反馈

每个视图明确显示初次加载、空结果、加载更多、局部失败、无权限、状态冲突和过期数据。局部错误保留其他已加载区域。写操作显示 pending 状态，服务端拒绝时恢复真实投影并提供可理解原因。审批解决、任务暂停/恢复、Run 启动/停止和 Artifact review 都由服务端返回的正式状态确认后更新界面。

键盘支持任务树方向键、回车打开、Escape 返回、快捷新建、发送和关闭浮层。GPUI 可访问标签应包含任务、状态、Agent 和未读数量。任务图另提供键盘可达列表视图。

## 5. 数据、状态与协议设计

### 5.1 实体身份和生命周期

- `Task` 表示工作目标。保留 `parentId` 和关系边，revision 仅在任务事实变更时增长。
- `Agent` 表示角色或模板身份。任务上的有效 Agent profile 和一次执行实例分开读取。
- `Run` 表示一个执行尝试。新增或规范化 Run binding，保存 `runId`、任务、Agent、会话/线程身份、进程 incarnation、Worktree、attempt、取消状态、最后可信活动时间和完成证据。
- `Message` 保存类型、发送方、接收方、回复关系、期望动作、优先级、状态和证据引用。消息内容可以很大，不因超过 16 MiB 或 64 MiB 被拒绝。
- `Artifact` 和 `ArtifactVersion` 保留稳定身份、版本、内容引用、证据和 review。大型代码产物按文件和 diff section 获取。
- `Approval`、`Event`、`Policy`、`Usage`、`MemoryProposal` 与能力包沿用现有授权边界，使用统一的 workspace/task/run 关联。
- 采用稳定实体 ID，不把排序数组 index 用作持久化关联或后台请求参数。

Task、Run、Message、Artifact 和 Approval 状态变更均经过一个 Rust 生命周期入口。入口读取当前 revision，验证允许转移和权限，在一个事务中写状态、事件和相关绑定。过时写入返回 `conflict` 和当前 revision。任务收敛从持久化图重新计算，正式任务必须满足必需产物、成功条件、评审和子任务条件，并且没有未处理请求、待审批或运行中 Run。

Agent 工作状态采用 runtime evidence，而不是只信任单个 `status` 字符串。运行中必须能关联到本次 Run 的会话或进程证据。无法验证的状态显示为 unavailable/stale，不伪装为 running 或已失败。纯心跳更新留在内存；状态进入、退出、失败和用户决策等有审计价值的转移持久化。

### 5.2 Typed projection 和增量协议

新协议响应不再把完整协作室塞进一组无范围 `Value` 数组。核心结构为：

```text
ProjectionEnvelope {
  schemaVersion,
  requestId,
  workspaceId,
  scope: Workspace | Task(taskId) | Run(runId) | Artifact(artifactId),
  revision: { epoch, sequence },
  mode: Full | Unchanged | Patch,
  projection,
  nextCursor,
  hasMore
}
```

scope projection 分开定义 `TaskTreeProjection`、`TaskDetailProjection`、`DiscussionPage`、`AgentRosterProjection`、`ArtifactIndexProjection`、`InboxProjection`、`TimelinePage`、`RunDockProjection` 和 `WorkspaceSettingsProjection`。每个请求携带 workspace key、scope、当前 revision、游标和 limit。没变化时只回 `Unchanged`。变更通知使用 `facet + stable ids + revision`，订阅者仅失效相关缓存。

数据库 revision 按投影范围增长。revision 存储与实体写入同事务。恢复备份或外部 revision 倒退时增加 epoch。内存投影可复用短时 host，但最后一个 UI 订阅消失后按明确的 grace period 释放；项目切换绝不复用旧项目投影。

列表排序使用 `(createdAt, id)` 或每类查询稳定且唯一的 keyset 游标。过滤条件纳入 cursor scope 校验。任一新增或状态变化不会造成已读记录跳过或重复。

### 5.3 大消息和大产物

当前 `protocol.rs` 将一条请求限制为 1 MiB，响应限制为 4 MiB。重写协议时移除对消息和产物总大小的此类拒绝逻辑，改为 metadata 与正文分开获取。正文接口返回有序 UTF-8 安全块，块上限用于限制一次 IPC 内存和延迟，完整正文没有固定的 16 MiB 或 64 MiB 上限。按需读取可以取消，结果携带内容 revision 和 offset/cursor，旧版本读取不得覆盖新内容。

正文在后台按块读取和 Markdown block 分析。GPUI 只构造 viewport 附近的文本/Markdown block，并保留全量滚动范围、行命中、选择、复制和搜索定位。滚动锚点在前后块装载和窗口重建后保持稳定。整段复制由后台串流组装到系统剪贴板适配点，不要求先创建一份完整的富文本视图树。

## 6. 逐项改造 TODO 和验收

这些条目构成一个整体交付。可以按条开发和验证，但协作室在全部条目完成前不切换成半成品，也不保留新旧双界面。

### TODO 1：冻结领域对象、状态转移与数据不变量

- [ ] 审核 `model.rs` 和 store 写入，列出实体身份、合法状态转移、task graph 关系和现有数据库字段。
- [x] 新建 `lifecycle.rs`，为任务、Run、消息、审批和 Artifact 建集中式合法转移表与 revision 检查。
- [ ] 明确正式任务收敛条件以及探索任务条件，统一 worker 和 UI 使用同一结果。
- [x] 补状态机矩阵测试，错误转移、revision 冲突和完整收敛交互仍列在后续复审。

**验收** 所有写入口只调用领域状态服务；非法状态变化不修改任何表；合法变化、事件和 revision 同一事务提交；收敛测试覆盖未完成子任务、未回应消息、待审批、缺少产物和活动 Run。

### TODO 2：规范 Run binding 与可恢复执行身份

- [ ] 定义 Run 与 Agent 会话、进程 incarnation、Worktree 和尝试次数的绑定结构。
- [ ] 把启动、进程确认、等待用户、暂停、取消、退出和重启恢复作为明确生命周期事件。
- [ ] 运行恢复时核对 binding 与实际会话证据，不因旧心跳恢复成运行中。
- [ ] 添加启动失败、重复启动、取消竞态、退出后恢复、陈旧会话和跨项目 binding 测试。

**验收** 每个活动 Run 都有稳定 ID 和可检查归属；重复命令不会启动重复 Run；重启后可区分正在运行、未确认和已经退出；UI 可从 dock 导航回唯一任务和会话。

### TODO 3：事务化 SQLite 投影 revision 与变更 facet

- [ ] 新建 `change.rs` 定义 graph、task、discussion、agent、artifact、approval、timeline、usage 和 layout facet。
- [ ] 建立 workspace 与实体 scope revision 表，写事务同时推进相应 revision。
- [ ] 为 revision 建立完整性检查和 epoch 方案，覆盖备份恢复与 schema 升级。
- [ ] 实现批次内变更合并和按 workspace/task/run/artifact 相关性筛选通知。
- [ ] 增加独立 facet 不互相失效、外部写入、事务回滚、revision 倒退和无订阅者释放测试。

**验收** 更新一条讨论消息只使相关 task discussion/timeline 变更；不会重建无关能力包或整个 workspace snapshot；回滚写入不留 revision 跳变；数据库恢复后的旧缓存全部失效。

### TODO 4：重整 Repository 和 worker 命令边界

- [ ] 保留 `CollaborationStore` facade，将任务、消息、Run、Artifact、审批、收件箱和投影查询拆入 `src/collaboration/store/`。
- [ ] 将 `worker.rs` 的操作分派拆为 typed query、typed mutation、content block 和 serialization 单元。
- [ ] 为每个命令定义请求字段、输出字段、错误码、scope 和权限检查，不以任意 JSON 字段组合页面投影。
- [ ] 所有路径参数在核心入口 canonicalize/validate，所有 SQL 使用绑定参数。
- [ ] 添加请求幂等、错误映射、输出超限、取消、子进程清理和内容 chunk UTF-8 边界验证。

**验收** GPUI 使用 typed Rust 结果，不再按 `serde_json::Value` 路径索引核心任务实体；命令有固定 scope 和权限；任一失败都不会泄漏半提交状态或留下 worker 子进程。

### TODO 5：建立按 scope 读取的 CollaborationRoomReadModel

- [ ] 定义各页面 projection 与独立 cursor。
- [ ] 将 full/unchanged/patch 响应实现为 schema-versioned `ProjectionEnvelope`。
- [ ] 增加 revision 缓存，只在 facet 命中且 revision 改变时重读投影。
- [ ] 合并同一 SQLite 事务产生的通知，处理快速切换 scope 的订阅清理。
- [ ] 增加 projection 结果快照、分页稳定性和无关变更不重建的单元测试。

**验收** 首屏读取任务树和当前任务必要字段，不请求全部正文/所有事件；打开 Artifact 只读 metadata；讨论翻页和时间线分别读取；未变化的 panel 收到 `Unchanged`。

### TODO 6：切分 GPUI 状态与请求协调

- [ ] 新建 `gpui-parity/src/app/room/controller.rs` 管理每个 workspace 的页面 projection、pending command、draft、selection 和订阅。
- [ ] 把 `room_*` 字段迁到按 project/task/key 分类的 `RoomState`，保持跨 task 切换草稿与滚动锚点。
- [ ] 每个请求带 `requestId`、workspace key、scope key 和 generation，项目关闭/切换/窗口关闭时取消失效请求。
- [ ] 只允许对应当前 scope 和 generation 的后台结果更新 view model。
- [ ] 增加快速切换项目、快速点换任务、关闭窗口时回包、发送重复动作和保留草稿验证。

**验收** 迟到结果不能写进其他项目或任务；任务切换不丢草稿；panel 不需要多个重叠的全局 revision 字段；无活动订阅后后台读取停止或按 grace period 退出。

### TODO 7：实现协作室壳层、路由和响应式区域

- [x] 新建 `room/mod.rs`，将 `panels.rs` 降为路由调用并删除旧 `room_page`。
- [x] 实现项目/任务面包屑、顶栏操作、左侧导航、中央工作区、右侧检查器和底部 dock 的统一布局。
- [ ] 定义窄窗口行为，按优先级折叠检查器和侧栏，避免中央区被挤成不可读列。
- [ ] 明确 loading、empty、error、conflict、stale、disabled 和 pending 的共享组件。
- [ ] 更新 GPUI fixture，验证真实页面主要状态与最小宽度布局。

**验收** 主导航和任务上下文只有一套状态来源；窄窗仍可完成选任务、读消息和处理审批；所有异步操作有就地反馈；旧页面实现从运行路径移除。

### TODO 8：完成任务树、过滤和收件箱

- [x] 新建 `task_tree.rs`，使用父子关系渲染树，不再平铺反序 task rows。
- [x] 支持展开/折叠、搜索、状态过滤和 keyset pagination。负责人过滤与完整请求分类仍待补齐。
- [ ] 收件箱按审批、Agent 请求、冲突、失败和用户决策聚类，并显示源任务和来源 Run。
- [ ] 点击收件项导航到上下文目标，返回后保留筛选和滚动锚点。
- [ ] 验证上万任务、动态创建/完成子任务、过滤后的稳定 cursor、空 inbox 和权限拒绝。

**验收** 树关系准确、状态和未读角标与投影一致；状态变更不会跳过或重复任务；收件箱每项可回溯到稳定任务/Run/Artifact 身份。

### TODO 9：实现统一协作流和大消息渲染

- [ ] 新建 `discussion.rs` 与 `message_content.rs`，将结构化消息、运行进度、交接、审批和 Artifact 提交映射为统一时间流卡片。
- [x] 增加 cursor prepend/append 和 identity scroll anchor，旧消息加载后视口不跳。
- [x] 实现 UTF-8 安全内容分块、后台 Markdown block 拆分和 viewport 近邻渲染，不设置总消息大小拒绝门槛。
- [ ] 保留文字选择、整消息复制、回复、提及、草稿、发送状态、失败重试和消息定位。
- [ ] 验证 16 MiB 与 64 MiB 单消息、超长 Markdown 表格/代码块、快速滚动、取消、旧 revision 和复制完整性。

**验收** 大消息可以加载、连续滚动到顶部、选择任意文字并复制完整内容；布局只创建可见块及小范围 overscan；内容响应到达顺序变化不会混入其他任务或旧版本。

### TODO 10：建立 Agent roster 与 Worker Dock

- [ ] 新建 `agent_roster.rs` 与 `run_dock.rs`，按任务区分 Agent 定义、绑定会话和执行尝试。
- [ ] 从可靠 session/process evidence 推导状态，展示 freshness、状态原因、progress note、最近变化和错误详情。
- [ ] 实现底部紧凑摘要、展开列表、Stop、Open task/session、Clear handled failures、键盘导航和焦点恢复。
- [ ] 超过 30 行时启用虚拟列表，固定当前焦点行并维护 scroll anchor；排序改变在 pointer/key action 期间保持目标稳定。
- [ ] 验证 stale deadline、provider unavailable、窗口切换、正在启动/停止、失败退场和大量并发 Agent。

**验收** 无法验证的 worker 不显示为 running；dock 更新不会每个 heartbeat 写 SQLite；点击动作不会因列表重排作用到另一行；1000 行时仅渲染 viewport 附近行并可定位焦点任务。

### TODO 11：实现任务图、Artifact 与行级评审

- [ ] 新建 `task_graph.rs`、`artifacts.rs` 和 `artifact_content.rs`。
- [x] 任务图显示持久化关系，并提供同数据的可访问文本大纲。更多关系类型和行级评审继续补齐。
- [ ] Artifact 索引只加载 metadata，正文和 code diff 按文件/section 延迟加载。
- [ ] 对代码产物提供版本选择、diff 定位、行级评论、review result 和定向反馈来源。
- [ ] 加入 diff section 局部重试、revision 变化、长文件虚拟滚动与评论范围迁移验证。

**验收** 图上关系来自 Rust 持久化边；用户能由任务定位产物、由产物定位任务和源 Run；评论绑定明确版本及文件行区间；大型 diff 不一次性构造全部行视图。

### TODO 12：整合时间线、记忆、能力包、策略和用量

- [ ] 新建 `timeline.rs`，用事件 revision cursor 读取、过滤和查看证据详情。
- [ ] 把现有 memory、plugin、policy、budget 和 usage 交互接入新 navigation/inspector，不复制 store 规则。
- [ ] 按任务范围显示当前有效策略与能力 grant，并可回看继承来源和拒绝原因。
- [ ] 增加时间线回放、审批结果、插件启停/回滚、记忆评审和预算限额相关验证。

**验收** 原有可用能力在新结构中均有入口；策略执行仍由 Rust 负责；timeline 可通过 revision 分页完整回放对象状态变化。

### TODO 13：实现可恢复协作室 pane 布局

- [ ] 新建 `layout.rs` 和 typed `CollaborationLayout` 持久化模型，使用 pane、group、tab 稳定 ID。
- [ ] 实现分屏、移动、关闭、合并、比例调整和关闭后 successor 选择的纯变换函数。
- [ ] 按 project/workspace 恢复 pane tree、当前 task/tab、展开组、滚动 anchor 和未发送草稿。
- [ ] 布局写入携带 expected revision；窗口/项目旧布局不得覆盖较新的布局。
- [ ] 验证空 pane、重复 ID、布局冲突、项目切换、应用重启和 unsaved draft 恢复。

**验收** 讨论、会话、diff、终端和产物预览可在同一任务上下文开合与分屏；重启后恢复合法布局；关闭当前 pane 后焦点转到确定的相邻 pane。

### TODO 14：完整交互、性能与安全复审

- [ ] 对所有点击、键盘、菜单、拖放、选择、复制、滚动、弹窗和导航路径逐项走查。
- [ ] 用可重复 fixture 测量 10k tasks、100k timeline events、长讨论、1000 agents 和 64 MiB message 的首屏时间、滚动帧时间、CPU 和峰值内存。
- [ ] 审核路径穿越、符号链接、越权 Artifact 读取、重复 requestId、失效 revision、输出错误和取消后的进程清理。
- [x] 修复讨论页的同步全量 Markdown 解析，长消息页改为后台按页解析。重复 SQL 和 facet 范围仍待测量。
- [ ] 验证 VoiceOver label、键盘等价列表、焦点恢复和 reduce-motion 状态。

**验收** 输入交互期间不执行阻塞扫描和解析；列表和消息按 viewport 增量更新；写越权请求在核心层拒绝并留事件；所有取消与失败路径资源可回收。性能指标的基准和目标值在实施前用现有调试构建测量确定，不虚构当前数据。

### TODO 15：整体接入并一次性替换协作室

- [ ] 把新路由设为唯一协作室入口，删除旧 `room_page`、平行 `room_*` 实现和未使用 action。
- [ ] 为旧 SQLite schema 编写逐版本、事务化迁移，并确认任务、讨论、Artifact、审批、记忆、插件、用量和用户设置均保留。
- [ ] 从干净数据库和已有数据库分别运行完整用户路径：创建任务、拆分、启动 Agent、沟通、审批、提交/评审 Artifact、失败恢复、收敛和重启恢复。
- [x] 执行 repo 规定的 Rust 格式检查、核心检查与完整 GPUI 构建，当前命令均通过。
- [ ] 最终清单逐项标记 TODO 完成并记录命令结果、fixture 规模和人工交互走查结果。

**验收** 只有新协作室进入产品路由；没有第二套旧 UI 或运行时开关；升级不丢数据；上述主流程与关键失败路径全部通过；最终构建命令成功完成。

## 7. 总体验收标准

1. 任务、Agent、Run、讨论、审批、Artifact、时间线、记忆、能力包和用量均可由稳定身份互相定位。
2. Task 与 Run 生命周期由 Rust 校验并持久化，完成状态由收敛规则计算。
3. 页面区域只订阅其关心的 facet，项目切换和快速任务切换不串数据。
4. 任务树保持真实层级，审批收件箱能返回来源上下文，长列表使用游标和窗口化。
5. 单条 64 MiB 消息可分块加载、连续滚动、选取和完整复制；正文没有固定总大小拒绝门槛。
6. 代码 Artifact 可按 section 查看 diff，并对明确版本/行范围提交评审评论。
7. Run 状态由身份与运行时证据推导，停机、等待、失败、过期和不可用语义清楚。
8. Pane 布局、焦点、滚动位置和草稿可在任务切换及应用重启后恢复。
9. 异步请求、SQLite 事务、取消、错误输出和权限拒绝均有边界验证。
10. 完整 GPUI 构建成功，旧协作室实现已从唯一产品路径移除。

## 8. 本次完成范围

本计划现在作为 GPUI/Rust 唯一协作室的持续改造清单。当前已经落地的范围包括：

- Rust 生命周期矩阵、稳定 task/run/message/artifact/approval ID 以及任务快照的父链补齐。
- 协作消息超过 64 MiB 的保留和回归测试，Markdown 表格、代码、链接和图片按 4 KiB 页后台解析。
- 讨论历史的游标分页、顶部加载更早消息和滚动锚点恢复。
- 任务树折叠、搜索、稳定排序、键盘 ↑/↓ 光标、Return 打开和任务图文本大纲。
- 运行 Dock 的失败/待确认/未验证/运行中排序、稳定身份打开工作会话、停止校验和处理反馈。
- 审批、任务状态、产物评审、项目记忆和能力包操作的处理中状态与完成提示。

已通过 `cargo fmt --check`、GPUI `cargo check --locked --offline`、GPUI/core 测试和 `./script/build_and_run.sh --build`。剩余条目继续围绕真正的 facet 投影、metadata/body 分离、布局持久化、跨客户端订阅和 UI 走查推进。SwiftUI/AppKit 不作为中间阶段或兼容界面。
