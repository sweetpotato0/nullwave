import SwiftUI

@MainActor
struct ScheduledTasksPanel: View {
    @ObservedObject var store: ScheduledTaskStore
    let projects: [URL]
    var projectPath: String?
    var defaultProjectPath: String?
    let onOpenConversation: (ScheduledTaskRun) -> Void
    let onClose: () -> Void

    @State private var scope = ""
    @State private var tab = 0
    @State private var selectedTaskID: UUID?
    @State private var selectedRunID: UUID?
    @State private var showingDetails = false
    @State private var editor: ScheduledTask?
    @State private var creating = false
    @State private var deleting: ScheduledTask?

    private var projectPaths: [String] {
        Array(Set(projects.map(\.path) + store.tasks.map(\.projectPath))).sorted {
            $0.localizedStandardCompare($1) == .orderedAscending
        }
    }

    private var visibleTasks: [ScheduledTask] {
        store.tasks.filter { scope.isEmpty || $0.projectPath == scope }
            .sorted { $0.createdAt > $1.createdAt }
    }

    private var visibleRuns: [ScheduledTaskRun] {
        store.runs.filter { scope.isEmpty || $0.projectPath == scope }
            .sorted { $0.startedAt > $1.startedAt }
    }

    private var selectedTask: ScheduledTask? {
        visibleTasks.first { $0.id == selectedTaskID } ?? visibleTasks.first
    }

    private var selectedRun: ScheduledTaskRun? {
        visibleRuns.first { $0.id == selectedRunID } ?? visibleRuns.first
    }

    var body: some View {
        GeometryReader { geometry in
            let compact = geometry.size.width < 1180
            let tableWidth = max(800, geometry.size.width - 48)
            VStack(spacing: 0) {
                header(compact: compact)
                if let problem = store.problem {
                    Label(problem, systemImage: "exclamationmark.triangle")
                        .font(.system(size: 11)).foregroundStyle(NWInk.amber)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 22).padding(.vertical, 9)
                }
                Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
                ScrollView(.horizontal) {
                    taskTable(width: tableWidth)
                        .frame(minWidth: tableWidth, maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .foregroundStyle(NWInk.text)
            .background(NWInk.base)
        }
        .onAppear { scope = projectPath ?? "" }
        .onChange(of: projectPath) { scope = $0 ?? "" }
        .sheet(isPresented: $showingDetails) {
            detailPane
                .frame(width: 560, height: 640)
                .background(NWInk.base)
        }
        .sheet(item: $editor) { task in
            ScheduledTaskEditor(task: task, projects: projectPaths, creating: creating, problem: store.problem) { edited in
                if store.save(edited) {
                    selectedTaskID = edited.id
                    if tab != 0 { tab = 0 }
                    editor = nil
                    return true
                }
                return false
            } close: { editor = nil }
        }
        .alert(item: $deleting) { task in
            Alert(title: Text("删除“\(task.name)”？"), message: Text("删除后将停止后续计划，已有执行记录会保留。"),
                  primaryButton: .destructive(Text("删除任务")) { store.delete(task.id) },
                  secondaryButton: .cancel(Text("取消")))
        }
    }

    private func header(compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 13 : 0) {
            HStack(alignment: compact ? .top : .center, spacing: 20) {
                titleBlock
                Spacer(minLength: 8)
                if !compact { headerControls }
            }
            if compact {
                HStack(spacing: 9) {
                    tabPicker
                    projectPicker(width: 170)
                    Spacer(minLength: 0)
                    createButton
                    runAllButton
                    ChromeButton(symbol: "xmark", label: "关闭定时任务", action: onClose)
                }
            }
        }
        .padding(.horizontal, 24).padding(.vertical, 17)
    }

    private var titleBlock: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text("定时任务").font(.system(size: 19, weight: .semibold))
            Text("在本地项目上下文按 Cron 调度后台 Agent 检查与构建审计，支持任务 / 执行记录双视图与项目范围筛选。")
                .font(.system(size: 11.5)).foregroundStyle(NWInk.muted).lineLimit(1)
        }
    }

    private var headerControls: some View {
        HStack(spacing: 8) {
            tabPicker
            projectPicker(width: 156)
            createButton
            runAllButton
            ChromeButton(symbol: "xmark", label: "关闭定时任务", action: onClose)
        }
    }

    private var createButton: some View {
        Button(action: createTask) {
            Label("新建任务", systemImage: "plus")
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(NWInk.text)
                .padding(.horizontal, 12).frame(height: 31)
                .background(
                    LinearGradient(colors: [NWInk.green.opacity(0.24), NWInk.cyan.opacity(0.12)],
                                   startPoint: .leading, endPoint: .trailing),
                    in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                )
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(NWInk.green.opacity(0.4), lineWidth: 0.8))
        }
        .buttonStyle(StationInteraction(tint: NWInk.green, radius: 7))
        .disabled(projectPaths.isEmpty)
        .help(projectPaths.isEmpty ? "请先打开一个项目" : "新建定时任务")
        .accessibilityIdentifier("scheduled-task-create")
    }

    private var runAllButton: some View {
        Button {
            store.tasks.filter(\.isEnabled).forEach { store.runNow($0.id) }
        } label: {
            Label("立即检查全部", systemImage: "arrow.clockwise")
                .font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
                .padding(.horizontal, 10).frame(height: 31)
                .background(NWInk.panel.opacity(0.58), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(NWInk.edge.opacity(0.85), lineWidth: 0.8))
        }
        .buttonStyle(StationInteraction(tint: NWInk.cyan, radius: 7))
        .help("立即运行所有已启用任务")
    }

    private var tabPicker: some View {
        HStack(spacing: 3) {
            tabButton("任务", value: 0)
            tabButton("执行记录", value: 1)
        }
        .padding(3)
        .background(NWInk.panel.opacity(0.72), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous)
            .strokeBorder(NWInk.edge.opacity(0.8), lineWidth: 0.8))
    }

    private func tabButton(_ title: String, value: Int) -> some View {
        Button { tab = value } label: {
            Text(title).font(.system(size: 11, weight: tab == value ? .semibold : .medium))
                .foregroundStyle(tab == value ? NWInk.green : NWInk.muted)
                .padding(.horizontal, 10).frame(height: 25)
                .background(tab == value ? NWInk.green.opacity(0.12) : .clear,
                            in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay {
                    if tab == value {
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .strokeBorder(NWInk.green.opacity(0.28), lineWidth: 0.7)
                    }
                }
                .contentShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(tab == value ? .isSelected : [])
    }

    private func projectPicker(width: CGFloat) -> some View {
        Menu {
            Button { scope = "" } label: {
                if scope.isEmpty { Label("全部项目", systemImage: "checkmark") }
                else { Text("全部项目") }
            }
            if !projectPaths.isEmpty { Divider() }
            ForEach(projectPaths, id: \.self) { path in
                Button { scope = path } label: {
                    if scope == path {
                        Label(URL(fileURLWithPath: path).lastPathComponent, systemImage: "checkmark")
                    } else {
                        Text(URL(fileURLWithPath: path).lastPathComponent)
                    }
                }
            }
        } label: {
            HStack(spacing: 7) {
                Image(systemName: "folder").font(.system(size: 10))
                Text(scope.isEmpty ? "全部项目" : URL(fileURLWithPath: scope).lastPathComponent)
                    .font(.system(size: 11.5)).lineLimit(1)
                Spacer(minLength: 2)
                Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold))
            }
            .foregroundStyle(NWInk.muted)
            .padding(.horizontal, 9).frame(width: width, height: 31)
            .background(NWInk.panel.opacity(0.58), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(NWInk.edge.opacity(0.85), lineWidth: 0.8))
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden)
        .help(scope.isEmpty ? "筛选项目" : scope)
    }

    private func taskTable(width: CGFloat) -> some View {
        let contentWidth = max(0, width - 20)
        let nameWidth = contentWidth * 0.21
        let frequencyWidth = contentWidth * 0.15
        let projectWidth = contentWidth * 0.20
        let resultWidth = contentWidth * 0.24
        let enabledWidth = contentWidth * 0.08
        let actionWidth = contentWidth - nameWidth - frequencyWidth - projectWidth - resultWidth - enabledWidth

        return VStack(spacing: 0) {
            if tab == 0 {
                taskTableHeader(name: nameWidth, frequency: frequencyWidth, project: projectWidth,
                                result: resultWidth, enabled: enabledWidth, action: actionWidth)
                ScrollView(.vertical) {
                    LazyVStack(spacing: 0) {
                        ForEach(visibleTasks) { task in
                            taskTableRow(task, name: nameWidth, frequency: frequencyWidth, project: projectWidth,
                                         result: resultWidth, enabled: enabledWidth, action: actionWidth)
                        }
                        if visibleTasks.isEmpty { listEmpty("还没有定时任务") }
                    }
                }
            } else {
                runTableHeader(name: contentWidth * 0.28, project: contentWidth * 0.22,
                               date: contentWidth * 0.19, duration: contentWidth * 0.12,
                               result: contentWidth * 0.19)
                ScrollView(.vertical) {
                    LazyVStack(spacing: 0) {
                        ForEach(visibleRuns) { run in
                            runTableRow(run, name: contentWidth * 0.28, project: contentWidth * 0.22,
                                        date: contentWidth * 0.19, duration: contentWidth * 0.12,
                                        result: contentWidth * 0.19)
                        }
                        if visibleRuns.isEmpty { listEmpty("暂无执行记录") }
                    }
                }
            }
        }
        .padding(10)
        .background(NWInk.panel.opacity(0.36), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous)
            .strokeBorder(NWInk.edge.opacity(0.74), lineWidth: 0.8))
        .padding(.horizontal, 24).padding(.vertical, 18)
    }

    private func taskTableHeader(name: CGFloat, frequency: CGFloat, project: CGFloat,
                                 result: CGFloat, enabled: CGFloat, action: CGFloat) -> some View {
        HStack(spacing: 0) {
            tableHeading("任务名称", width: name)
            tableHeading("Cron 频率", width: frequency)
            tableHeading("项目 / Agent", width: project)
            tableHeading("上次结果", width: result)
            tableHeading("启用", width: enabled, alignment: .center)
            tableHeading("操作", width: action, alignment: .trailing)
        }
        .padding(.horizontal, 8).frame(height: 35)
        .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge.opacity(0.76)).frame(height: 1) }
    }

    private func runTableHeader(name: CGFloat, project: CGFloat, date: CGFloat,
                                duration: CGFloat, result: CGFloat) -> some View {
        HStack(spacing: 0) {
            tableHeading("任务名称", width: name)
            tableHeading("项目", width: project)
            tableHeading("执行时间", width: date)
            tableHeading("耗时", width: duration)
            tableHeading("结果", width: result, alignment: .trailing)
        }
        .padding(.horizontal, 8).frame(height: 35)
        .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge.opacity(0.76)).frame(height: 1) }
    }

    private func tableHeading(_ title: String, width: CGFloat, alignment: Alignment = .leading) -> some View {
        Text(title).font(.system(size: 10.5, weight: .medium)).foregroundStyle(NWInk.muted)
            .frame(width: width, alignment: alignment)
    }

    private func taskTableRow(_ task: ScheduledTask, name: CGFloat, frequency: CGFloat, project: CGFloat,
                              result: CGFloat, enabled: CGFloat, action: CGFloat) -> some View {
        HStack(spacing: 0) {
            Button {
                selectedTaskID = task.id
                tab = 0
                showingDetails = true
            } label: {
                Text(task.name).font(.system(size: 12, weight: .medium)).foregroundStyle(NWInk.text)
                    .lineLimit(1).truncationMode(.tail).frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .frame(width: name - 12, height: 47, alignment: .leading)
            .padding(.leading, 4).padding(.trailing, 8)
            .help("查看任务详情")

            Text(scheduleColumnText(task.schedule))
                .font(.system(size: 10.5, design: .monospaced)).foregroundStyle(NWInk.cyan)
                .lineLimit(1).frame(width: frequency, alignment: .leading)
                .help(scheduleColumnText(task.schedule))

            Text("\(task.projectName) · \(task.agent.title)")
                .font(.system(size: 11)).foregroundStyle(NWInk.muted)
                .lineLimit(1).truncationMode(.middle).frame(width: project, alignment: .leading)
                .help(task.projectPath + " · " + task.agent.title)

            taskResult(task)
                .frame(width: result - 8, alignment: .leading)
                .padding(.trailing, 8)

            enabledToggle(task)
                .frame(width: enabled, alignment: .center)

            Button {
                if store.isRunning(task.id) { store.stop(task.id) }
                else { store.runNow(task.id) }
            } label: {
                Label(store.isRunning(task.id) ? "停止" : "立即运行",
                      systemImage: store.isRunning(task.id) ? "stop.fill" : "play.fill")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(store.isRunning(task.id) ? NWInk.amber : NWInk.green)
                    .padding(.horizontal, 8).frame(height: 27)
                    .background((store.isRunning(task.id) ? NWInk.amber : NWInk.green).opacity(0.1),
                                in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder((store.isRunning(task.id) ? NWInk.amber : NWInk.green).opacity(0.25), lineWidth: 0.7))
            }
            .buttonStyle(StationInteraction(tint: store.isRunning(task.id) ? NWInk.amber : NWInk.green, radius: 6))
            .accessibilityLabel(store.isRunning(task.id) ? "停止运行 \(task.name)" : "立即运行 \(task.name)")
            .frame(width: action, alignment: .trailing)
        }
        .padding(.horizontal, 8).frame(height: 48)
        .background(selectedTaskID == task.id ? NWInk.green.opacity(0.045) : .clear)
        .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge.opacity(0.42)).frame(height: 1) }
        .contentShape(Rectangle())
        .contextMenu {
            Button("查看任务详情") {
                selectedTaskID = task.id
                tab = 0
                showingDetails = true
            }
            Button("编辑任务") { editTask(task) }.disabled(store.isRunning(task.id))
            Button("复制任务") { selectedTaskID = store.duplicate(task.id) }
            Divider()
            Button("删除任务", role: .destructive) { deleting = task }.disabled(store.isRunning(task.id))
        }
    }

    private func taskResult(_ task: ScheduledTask) -> some View {
        Group {
            if store.isRunning(task.id) {
                HStack(spacing: 5) {
                    ProgressView().controlSize(.small).scaleEffect(0.65)
                    Text("执行中").foregroundStyle(NWInk.green)
                }
                .font(.system(size: 10.5, weight: .medium))
            } else if let run = latestRun(for: task) {
                Text(runResultText(run)).font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(runColor(run.status)).lineLimit(1).truncationMode(.tail)
                    .help(run.summary.isEmpty ? run.status.title : run.summary)
            } else {
                Text("尚未运行").font(.system(size: 10.5, design: .monospaced)).foregroundStyle(NWInk.muted)
            }
        }
    }

    private func latestRun(for task: ScheduledTask) -> ScheduledTaskRun? {
        store.runs.filter { $0.taskID == task.id }.max { $0.startedAt < $1.startedAt }
    }

    private func runResultText(_ run: ScheduledTaskRun) -> String {
        let summary = run.summary
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\t", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !summary.isEmpty else { return run.status.title }
        let detail = String(summary.prefix(72))
        return "\(run.status.title) · \(detail)"
    }

    private func enabledToggle(_ task: ScheduledTask) -> some View {
        Button {
            store.togglePause(task.id)
        } label: {
            Capsule().fill(task.isEnabled ? NWInk.green.opacity(0.8) : NWInk.edge.opacity(0.9))
                .frame(width: 30, height: 17)
                .overlay(alignment: task.isEnabled ? .trailing : .leading) {
                    Circle().fill(NWInk.base.opacity(0.96)).frame(width: 13, height: 13).padding(2)
                }
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .disabled(task.completedAt != nil)
        .accessibilityElement()
        .accessibilityLabel("\(task.name)启用状态")
        .accessibilityValue(task.isEnabled ? "已启用" : "已暂停")
        .help(task.completedAt == nil ? (task.isEnabled ? "点击暂停任务" : "点击恢复任务") : "一次性任务已完成")
    }

    private func runTableRow(_ run: ScheduledTaskRun, name: CGFloat, project: CGFloat,
                             date: CGFloat, duration: CGFloat, result: CGFloat) -> some View {
        HStack(spacing: 0) {
            Button {
                selectedRunID = run.id
                tab = 1
                showingDetails = true
            } label: {
                HStack(spacing: 7) {
                    Image(systemName: runIcon(run.status)).font(.system(size: 11)).foregroundStyle(runColor(run.status))
                    Text(run.taskName).font(.system(size: 11.5, weight: .medium)).foregroundStyle(NWInk.text)
                        .lineLimit(1).truncationMode(.tail)
                }
                .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain).frame(width: name, alignment: .leading).help("查看执行详情")

            Text(URL(fileURLWithPath: run.projectPath).lastPathComponent)
                .font(.system(size: 10.5)).foregroundStyle(NWInk.muted)
                .lineLimit(1).truncationMode(.middle).frame(width: project, alignment: .leading)
                .help(run.projectPath)

            Text(run.startedAt, format: .dateTime.month(.twoDigits).day().hour().minute())
                .font(.system(size: 10, design: .monospaced)).foregroundStyle(NWInk.muted)
                .frame(width: date, alignment: .leading)

            Text(runDuration(run))
                .font(.system(size: 10, design: .monospaced)).foregroundStyle(NWInk.muted)
                .frame(width: duration, alignment: .leading)

            Text(runResultText(run)).font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(runColor(run.status)).lineLimit(1)
                .frame(width: result, alignment: .trailing)
                .help(run.summary.isEmpty ? run.status.title : run.summary)
        }
        .padding(.horizontal, 8).frame(height: 47)
        .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge.opacity(0.42)).frame(height: 1) }
        .contentShape(Rectangle())
        .contextMenu {
            Button("查看执行详情") {
                selectedRunID = run.id
                tab = 1
                showingDetails = true
            }
            if run.conversationID != nil {
                Button("打开执行会话") { onOpenConversation(run) }
            }
        }
    }

    private func runDuration(_ run: ScheduledTaskRun) -> String {
        guard let finished = run.finishedAt else { return run.status == .running ? "进行中" : "—" }
        return String(format: "%.1fs", max(0, finished.timeIntervalSince(run.startedAt)))
    }

    private var detailPane: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if tab == 0, let task = selectedTask { taskDetail(task) }
                else if tab == 1, let run = selectedRun { runDetail(run) }
                else { emptyDetail }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 30)
            .padding(.vertical, 25)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func taskDetail(_ task: ScheduledTask) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                VStack(alignment: .leading, spacing: 6) {
                    Text(task.name).font(.system(size: 20, weight: .semibold)).textSelection(.enabled)
                    HStack(spacing: 6) {
                        Circle().fill(taskColor(task)).frame(width: 6, height: 6)
                        Text(taskStatus(task)).font(.system(size: 11)).foregroundStyle(taskColor(task))
                        if scope.isEmpty {
                            Text("·").foregroundStyle(NWInk.edge)
                            Text(task.projectName).font(.system(size: 11)).foregroundStyle(NWInk.muted)
                        }
                    }
                }
                Spacer(minLength: 8)
                Menu {
                    Button("编辑任务") { editTask(task) }.disabled(store.isRunning(task.id))
                    Button("复制任务") { selectedTaskID = store.duplicate(task.id) }
                    Divider()
                    Button("删除任务", role: .destructive) { deleting = task }.disabled(store.isRunning(task.id))
                } label: { Image(systemName: "ellipsis").frame(width: 26, height: 24) }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("任务操作")
            }
            .padding(.bottom, 18)
            HStack(spacing: 8) {
                if store.isRunning(task.id) {
                    taskAction("停止运行", symbol: "stop.fill", tint: NWInk.amber) { store.stop(task.id) }
                } else {
                    taskAction("立即运行", symbol: "play.fill", tint: NWInk.green) { store.runNow(task.id) }
                }
                if task.completedAt == nil {
                    taskAction(task.isPaused ? "恢复计划" : "暂停计划",
                               symbol: task.isPaused ? "play" : "pause", tint: NWInk.muted) {
                        store.togglePause(task.id)
                    }
                }
                taskAction("编辑", symbol: "slider.horizontal.3", tint: NWInk.muted) {
                    editTask(task)
                }.disabled(store.isRunning(task.id))
            }
            .padding(.bottom, 24)

            sectionHeading("下次执行")
            if task.isEnabled, let next = task.nextOccurrence(after: Date()) {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(next, format: .dateTime.month(.abbreviated).day())
                        .font(.system(size: 17, weight: .medium)).foregroundStyle(NWInk.text)
                    Text(next, format: .dateTime.hour().minute())
                        .font(.system(size: 25, weight: .medium, design: .monospaced)).foregroundStyle(NWInk.green)
                }
                .padding(.bottom, 7)
                Text(scheduleText(task.schedule) + "  ·  " + task.schedule.timeZoneIdentifier)
                    .font(.system(size: 11)).foregroundStyle(NWInk.muted)
            } else {
                Text(task.completedAt != nil ? "此任务已完成" : task.isPaused ? "计划已暂停" : "暂无后续运行时间")
                    .font(.system(size: 13)).foregroundStyle(NWInk.muted)
            }
            separator.padding(.vertical, 22)

            sectionHeading("执行指令")
            Text(task.prompt).font(.system(size: 13)).lineSpacing(5).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            separator.padding(.vertical, 22)

            sectionHeading("运行设置")
            taskSettings(task)

            let recent = Array(store.runs.filter { $0.taskID == task.id }.sorted { $0.startedAt > $1.startedAt }.prefix(5))
            if !recent.isEmpty {
                separator.padding(.vertical, 22)
                sectionHeading("最近执行")
                VStack(spacing: 0) {
                    ForEach(recent) { run in
                        Button {
                            tab = 1
                            selectedRunID = run.id
                            showingDetails = true
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: runIcon(run.status)).foregroundStyle(runColor(run.status))
                                Text(run.startedAt, style: .date)
                                Text(run.startedAt, style: .time)
                                Spacer()
                                Text(run.status.title).foregroundStyle(NWInk.muted)
                                Image(systemName: "chevron.right").font(.system(size: 9)).foregroundStyle(NWInk.muted)
                            }
                            .font(.system(size: 11)).padding(.vertical, 10).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge.opacity(0.45)).frame(height: 1) }
                    }
                }
            }
        }
        .environment(\.timeZone, task.schedule.timeZone ?? .current)
    }

    private func runDetail(_ run: ScheduledTaskRun) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(run.taskName).font(.system(size: 20, weight: .semibold))
            Rectangle().fill(runColor(run.status)).frame(width: 28, height: 2).padding(.top, 15)
            HStack(spacing: 8) {
                Label(run.status.title, systemImage: runIcon(run.status)).foregroundStyle(runColor(run.status))
                Text(triggerText(run.trigger)).foregroundStyle(NWInk.muted)
            }
            .font(.system(size: 11)).padding(.top, 10).padding(.bottom, 24)
            if run.status == .running {
                taskAction("停止运行", symbol: "stop.fill", tint: NWInk.amber) { store.stop(run.taskID) }
                    .padding(.bottom, 20)
            }
            sectionHeading(run.status == .running ? "当前进度" : "执行结果")
            Text(run.summary.isEmpty ? (run.status == .running ? "正在执行任务，结果将在这里更新。" : "本次执行暂无摘要。") : run.summary)
                .font(.system(size: 13)).lineSpacing(5).textSelection(.enabled)
            if let error = run.error, !error.isEmpty {
                separator.padding(.vertical, 20)
                sectionHeading("失败原因")
                Text(error).font(.system(size: 12)).foregroundStyle(NWInk.amber).textSelection(.enabled)
            }
            separator.padding(.vertical, 20)
            sectionHeading("运行信息")
            runMetadata(run)
            if run.conversationID != nil {
                separator.padding(.vertical, 20)
                taskAction("打开执行会话", symbol: "bubble.left.and.bubble.right", tint: NWInk.green) {
                    onOpenConversation(run)
                }
            }
        }
    }

    private var emptyDetail: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(tab == 0 ? "选择一项计划" : "选择一条执行记录")
                .font(.system(size: 18, weight: .medium))
            Text(tab == 0 ? "在列表中查看任务安排、下一次运行时间和执行设置。" : "查看运行状态、结果摘要和关联会话。")
                .font(.system(size: 12)).foregroundStyle(NWInk.muted)
            if tab == 0 {
                Button(action: createTask) {
                    Label("新建任务", systemImage: "plus")
                        .font(.system(size: 12, weight: .medium)).foregroundStyle(NWInk.green)
                }
                .buttonStyle(.plain).padding(.top, 5).disabled(projectPaths.isEmpty)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 210, alignment: .topLeading)
    }

    private func listEmpty(_ text: String) -> some View {
        VStack(spacing: 11) {
            Image(systemName: tab == 0 ? "calendar.badge.plus" : "clock.arrow.circlepath")
                .font(.system(size: 24, weight: .light)).foregroundStyle(NWInk.cyan.opacity(0.8))
                .padding(.bottom, 2)
            Text(text).font(.system(size: 13, weight: .medium)).foregroundStyle(NWInk.text)
            if tab == 0 {
                Button(action: createTask) {
                    Label("创建第一个任务", systemImage: "plus")
                        .font(.system(size: 11, weight: .semibold)).foregroundStyle(NWInk.text)
                        .padding(.horizontal, 12).frame(height: 29)
                        .background(NWInk.green.opacity(0.18), in: RoundedRectangle(cornerRadius: 6))
                        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(NWInk.green.opacity(0.35)))
                }
                .buttonStyle(StationInteraction(tint: NWInk.green, radius: 6))
                .disabled(projectPaths.isEmpty)
                .help(projectPaths.isEmpty ? "请先打开一个项目" : "新建定时任务")
            }
        }
        .frame(maxWidth: .infinity, minHeight: 210)
        .padding(.horizontal, 16).padding(.vertical, 24)
    }

    private var separator: some View {
        Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
    }

    private func sectionHeading(_ title: String) -> some View {
        Text(title).font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
            .padding(.bottom, 11)
    }

    private func taskAction(_ title: String, symbol: String, tint: Color,
                            action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: symbol)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(tint)
                .padding(.horizontal, 10).frame(height: 29)
                .background(tint.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(StationInteraction(tint: tint, radius: 6))
    }

    private func taskSettings(_ task: ScheduledTask) -> some View {
        VStack(spacing: 12) {
            HStack(spacing: 24) {
                detailValue("Agent", task.agent.title)
                detailValue("模型", task.model ?? "跟随项目设置")
            }
            HStack(spacing: 24) {
                if task.agent == .codex { detailValue("推理强度", effortText(task.effort)) }
                detailValue("会话", task.newConversation ? "每次新建" : "复用专属会话")
            }
            HStack(spacing: 24) {
                detailValue("通知", task.notification.title)
                detailValue("错过计划", task.missedRunBehavior.title)
            }
        }
    }

    private func runMetadata(_ run: ScheduledTaskRun) -> some View {
        VStack(spacing: 11) {
            detailValue("项目", URL(fileURLWithPath: run.projectPath).lastPathComponent)
            detailValue("Agent", run.agent.title)
            detailValue("触发方式", triggerText(run.trigger))
            detailValue("开始", scheduleDate(run.startedAt, zone: .current))
            if let finished = run.finishedAt {
                detailValue("结束", scheduleDate(finished, zone: .current))
                detailValue("耗时", durationText(finished.timeIntervalSince(run.startedAt)))
            }
            detailValue("显示时区", TimeZone.current.identifier)
        }
    }

    private func detailValue(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text(label).font(.system(size: 10)).foregroundStyle(NWInk.muted)
                Text(value).font(.system(size: 12)).textSelection(.enabled).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func createTask() {
        guard let path = scope.isEmpty ? (defaultProjectPath ?? projects.first?.path ?? projectPaths.first) : scope else { return }
        creating = true
        editor = ScheduledTask(projectPath: path, name: "", prompt: "")
    }

    private func editTask(_ task: ScheduledTask) { creating = false; editor = task }
    private func taskStatus(_ task: ScheduledTask) -> String {
        if store.isRunning(task.id) { return "运行中" }
        if task.completedAt != nil { return "已结束" }
        return task.isPaused ? "已暂停" : "已启用"
    }
    private func taskColor(_ task: ScheduledTask) -> Color {
        task.isEnabled || store.isRunning(task.id) ? NWInk.green : NWInk.muted
    }
}

private func scheduleText(_ schedule: ScheduledTaskSchedule) -> String {
    let time = String(format: "%02d:%02d", schedule.hour, schedule.minute)
    if schedule.frequency == .once, let date = schedule.onceDate { return scheduleDate(date, zone: schedule.timeZone) }
    if schedule.frequency == .weekly {
        let names = [2: "一", 3: "二", 4: "三", 5: "四", 6: "五", 7: "六", 1: "日"]
        let days = [2, 3, 4, 5, 6, 7, 1].filter { schedule.weekdays.contains($0) }.compactMap { names[$0] }.joined(separator: "、")
        return "周\(days) · \(time)"
    }
    return schedule.frequency.title + " · " + time
}

private func scheduleColumnText(_ schedule: ScheduledTaskSchedule) -> String {
    let minute = String(format: "%02d", schedule.minute)
    let hour = String(format: "%02d", schedule.hour)
    switch schedule.frequency {
    case .daily:
        return "\(minute) \(hour) * * *"
    case .weekdays:
        return "\(minute) \(hour) * * 1-5"
    case .weekly:
        let cronDays = schedule.weekdays.sorted().map { $0 == 1 ? "0" : String($0 - 1) }
            .joined(separator: ",")
        return "\(minute) \(hour) * * \(cronDays)"
    case .once:
        guard let date = schedule.onceDate else { return "一次性" }
        return "一次性 · " + scheduleDate(date, zone: schedule.timeZone)
    }
}

private func scheduleDate(_ date: Date, zone: TimeZone?) -> String {
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "zh_CN")
    formatter.timeZone = zone ?? .current
    formatter.dateFormat = "M月d日 EEE HH:mm"
    return formatter.string(from: date)
}

private func effortText(_ effort: String?) -> String {
    switch effort {
    case "low": return "低"
    case "medium": return "中"
    case "high": return "高"
    case "xhigh": return "极高"
    default: return "跟随项目设置"
    }
}

private func runIcon(_ status: ScheduledTaskRunStatus) -> String {
    switch status {
    case .running: return "arrow.triangle.2.circlepath"
    case .succeeded: return "checkmark.circle"
    case .failed: return "exclamationmark.triangle"
    case .cancelled: return "stop.circle"
    case .skipped: return "arrow.uturn.forward.circle"
    }
}

private func runColor(_ status: ScheduledTaskRunStatus) -> Color {
    switch status {
    case .running, .succeeded: return NWInk.green
    case .failed: return NWInk.amber
    case .cancelled, .skipped: return NWInk.muted
    }
}

private func triggerText(_ trigger: ScheduledTaskRunTrigger) -> String {
    switch trigger {
    case .scheduled: return "定时执行"
    case .manual: return "手动运行"
    case .catchUp: return "补执行"
    }
}

private func durationText(_ interval: TimeInterval) -> String {
    let seconds = max(0, Int(interval))
    return seconds >= 60 ? "\(seconds / 60)分\(seconds % 60)秒" : "\(seconds)秒"
}

@MainActor
private struct ScheduledTaskEditor: View {
    @State var task: ScheduledTask
    let projects: [String]
    let creating: Bool
    let problem: String?
    let save: (ScheduledTask) -> Bool
    let close: () -> Void
    @State private var settingsOpen = false
    @State private var selectedDate: Date
    @State private var attemptedSave = false
    @State private var saveProblem: String?

    init(task: ScheduledTask, projects: [String], creating: Bool, problem: String?,
         save: @escaping (ScheduledTask) -> Bool, close: @escaping () -> Void) {
        _task = State(initialValue: task)
        self.projects = projects
        self.creating = creating
        self.problem = problem
        self.save = save
        self.close = close
        _selectedDate = State(initialValue: task.schedule.onceDate ?? Date().addingTimeInterval(86_400))
    }

    private var calendar: Calendar {
        var value = Calendar(identifier: .gregorian)
        value.timeZone = task.schedule.timeZone ?? .current
        return value
    }

    private var draft: ScheduledTask {
        var value = task
        if value.schedule.frequency == .once {
            value.schedule.onceDate = calendar.date(bySettingHour: value.schedule.hour, minute: value.schedule.minute,
                                                     second: 0, of: selectedDate, matchingPolicy: .nextTime,
                                                     repeatedTimePolicy: .first, direction: .forward)
        }
        return value
    }

    private var time: Binding<Date> {
        Binding(get: {
            calendar.date(from: DateComponents(year: 2026, month: 1, day: 15, hour: task.schedule.hour, minute: task.schedule.minute)) ?? Date()
        }, set: { value in
            task.schedule.hour = calendar.component(.hour, from: value)
            task.schedule.minute = calendar.component(.minute, from: value)
        })
    }

    private var zone: Binding<String> {
        Binding(get: { task.schedule.timeZoneIdentifier }, set: { value in
            let day = calendar.dateComponents([.year, .month, .day], from: selectedDate)
            task.schedule.timeZoneIdentifier = value
            selectedDate = calendar.date(from: day) ?? selectedDate
        })
    }

    private var model: Binding<String> {
        Binding(get: { task.model ?? "" }, set: { task.model = $0.isEmpty ? nil : $0 })
    }

    private var effort: Binding<String> {
        Binding(get: { task.effort ?? "" }, set: { task.effort = $0.isEmpty ? nil : $0 })
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(creating ? "新建定时任务" : "编辑定时任务").font(.system(size: 17, weight: .semibold))
                Spacer()
                ChromeButton(symbol: "xmark", label: "关闭任务编辑器", action: close)
            }.padding(.horizontal, 20).padding(.vertical, 15)
            Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
            ScrollView {
                VStack(alignment: .leading, spacing: 13) {
                    field("任务名称") {
                        TextField("例如：每日依赖安全检查", text: $task.name)
                            .textFieldStyle(.plain).accessibilityLabel("任务名称")
                    }
                    HStack(alignment: .top, spacing: 12) {
                        field("执行计划") {
                            HStack(spacing: 6) {
                                Picker("重复频率", selection: $task.schedule.frequency) {
                                    ForEach(ScheduledTaskFrequency.allCases) { frequency in
                                        Text(frequency.title).tag(frequency)
                                    }
                                }
                                .labelsHidden().pickerStyle(.menu).frame(width: 88, alignment: .leading)
                                DatePicker("执行时间", selection: time, displayedComponents: .hourAndMinute)
                                    .labelsHidden().datePickerStyle(.field)
                                    .environment(\.timeZone, calendar.timeZone).environment(\.calendar, calendar)
                                    .fixedSize()
                            }
                        }
                        field("项目") {
                            Picker("项目", selection: $task.projectPath) {
                                ForEach(Array(Set(projects + [task.projectPath])).sorted(), id: \.self) { path in
                                    Text(URL(fileURLWithPath: path).lastPathComponent).tag(path)
                                }
                            }.labelsHidden().pickerStyle(.menu).frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    if task.schedule.frequency == .once {
                        field("执行日期") {
                            DatePicker("执行日期", selection: $selectedDate, displayedComponents: .date)
                                .labelsHidden().datePickerStyle(.field)
                                .environment(\.timeZone, calendar.timeZone).environment(\.calendar, calendar)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    if task.schedule.frequency == .weekly { weekdays }
                    field("Agent") {
                        Picker("Agent", selection: $task.agent) {
                            ForEach(ScheduledTaskAgent.allCases) { agent in Text(agent.title).tag(agent) }
                        }.labelsHidden().pickerStyle(.menu).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    field("执行指令") {
                        TextEditor(text: $task.prompt).font(.system(size: 12)).scrollContentBackground(.hidden)
                            .padding(7).frame(minHeight: 104, maxHeight: 104).accessibilityLabel("执行指令")
                    }
                    schedulePreview
                    DisclosureGroup("更多设置", isExpanded: $settingsOpen) {
                        executionSettings.padding(.top, 12)
                    }
                    .font(.system(size: 12, weight: .medium))
                    .padding(.top, 2)
                    if attemptedSave, let error = draft.validationError() ?? saveProblem ?? problem {
                        Label(error, systemImage: "exclamationmark.triangle")
                            .font(.system(size: 11)).foregroundStyle(NWInk.amber)
                    }
                }.padding(16)
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
            Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
            HStack {
                Spacer(minLength: 0)
                Button("取消", action: close).keyboardShortcut(.cancelAction)
                Button(creating ? "创建任务" : "保存修改") {
                    attemptedSave = true
                    guard draft.validationError() == nil else { return }
                    if !save(draft) { saveProblem = "保存失败，请检查任务存储状态后重试。" }
                }.buttonStyle(.borderedProminent).tint(NWInk.green).foregroundStyle(NWInk.base)
                    .keyboardShortcut(.defaultAction)
            }.padding(.horizontal, 20).padding(.vertical, 13)
        }.frame(width: 520, height: 560).foregroundStyle(NWInk.text).background(NWInk.base)
    }

    private var schedulePreview: some View {
        HStack(spacing: 7) {
            Image(systemName: "clock").foregroundStyle(NWInk.green)
            if let next = draft.schedule.nextOccurrence(after: Date()) {
                Text("下次运行").foregroundStyle(NWInk.muted)
                Text(next, format: .dateTime.month(.abbreviated).day().hour().minute())
                    .fontWeight(.medium).foregroundStyle(NWInk.text)
                Spacer(minLength: 4)
                Text(scheduleText(draft.schedule)).foregroundStyle(NWInk.muted)
            } else {
                Text(draft.schedule.validationError ?? "请选择未来的执行时间")
                    .foregroundStyle(NWInk.amber)
                Spacer(minLength: 0)
            }
        }
        .font(.system(size: 10.5)).lineLimit(1)
        .environment(\.timeZone, draft.schedule.timeZone ?? .current)
        .padding(.horizontal, 10).frame(height: 30)
        .background(NWInk.panel.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(NWInk.edge.opacity(0.75)))
    }

    private var weekdays: some View {
        field("执行日") {
            HStack(spacing: 5) {
                ForEach([2, 3, 4, 5, 6, 7, 1], id: \.self) { day in
                    let selected = task.schedule.weekdays.contains(day)
                    Button {
                        if selected { task.schedule.weekdays.remove(day) }
                        else { task.schedule.weekdays.insert(day) }
                    } label: {
                        Text([1: "日", 2: "一", 3: "二", 4: "三", 5: "四", 6: "五", 7: "六"][day] ?? "")
                            .font(.system(size: 12, weight: .medium)).frame(maxWidth: .infinity).frame(height: 29)
                            .foregroundStyle(selected ? NWInk.base : NWInk.text)
                            .background(selected ? NWInk.green : NWInk.base.opacity(0.7), in: RoundedRectangle(cornerRadius: 5))
                    }.buttonStyle(.plain).accessibilityLabel("星期" + ([1: "日", 2: "一", 3: "二", 4: "三", 5: "四", 6: "五", 7: "六"][day] ?? ""))
                        .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
        }
    }

    private var executionSettings: some View {
        VStack(alignment: .leading, spacing: 14) {
            field("时区") {
                Picker("时区", selection: zone) {
                    ForEach(TimeZone.knownTimeZoneIdentifiers, id: \.self) { value in Text(value).tag(value) }
                }.labelsHidden().pickerStyle(.menu)
            }
            HStack(alignment: .top, spacing: 12) {
                field("模型") {
                    TextField("留空以跟随项目设置", text: model).textFieldStyle(.plain).accessibilityLabel("模型")
                }
                if task.agent == .codex {
                    field("推理强度") {
                        Picker("推理强度", selection: effort) {
                            Text("跟随项目设置").tag("")
                            Text("低").tag("low")
                            Text("中").tag("medium")
                            Text("高").tag("high")
                            Text("极高").tag("xhigh")
                        }.labelsHidden().pickerStyle(.menu)
                    }
                }
            }
            Toggle("每次运行开启新会话", isOn: $task.newConversation).toggleStyle(.switch).font(.system(size: 12))
            HStack(alignment: .top, spacing: 12) {
                field("通知") {
                    Picker("通知", selection: $task.notification) {
                        ForEach(ScheduledTaskNotification.allCases) { value in Text(value.title).tag(value) }
                    }.labelsHidden().pickerStyle(.menu)
                }
                field("错过执行时间时") {
                    Picker("错过执行时间时", selection: $task.missedRunBehavior) {
                        ForEach(ScheduledTaskMissedRunBehavior.allCases) { value in Text(value.title).tag(value) }
                    }.labelsHidden().pickerStyle(.menu)
                }
            }
        }
    }

    private func field<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
            content().font(.system(size: 12)).frame(maxWidth: .infinity, minHeight: 31, alignment: .leading)
                .padding(.horizontal, 8)
                .background(NWInk.panel.opacity(0.62), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
    }
}
