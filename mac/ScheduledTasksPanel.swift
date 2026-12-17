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
    @State private var search = ""
    @State private var tab = 0
    @State private var filter = "all"
    @State private var selectedTaskID: UUID?
    @State private var selectedRunID: UUID?
    @State private var compactLayout = false
    @State private var showingCompactDetail = false
    @State private var editor: ScheduledTask?
    @State private var creating = false
    @State private var deleting: ScheduledTask?

    private var projectPaths: [String] {
        Array(Set(projects.map(\.path) + store.tasks.map(\.projectPath))).sorted {
            $0.localizedStandardCompare($1) == .orderedAscending
        }
    }

    private var visibleTasks: [ScheduledTask] {
        store.tasks.filter { task in
            (scope.isEmpty || task.projectPath == scope)
                && (search.isEmpty || task.name.localizedStandardContains(search)
                    || task.prompt.localizedStandardContains(search) || task.projectName.localizedStandardContains(search))
                && (filter == "all" || (filter == "enabled" && task.isEnabled)
                    || (filter == "paused" && task.isPaused) || (filter == "running" && store.isRunning(task.id)))
        }.sorted { $0.createdAt > $1.createdAt }
    }

    private var visibleRuns: [ScheduledTaskRun] {
        store.runs.filter { run in
            (scope.isEmpty || run.projectPath == scope)
                && (search.isEmpty || run.taskName.localizedStandardContains(search)
                    || run.summary.localizedStandardContains(search))
        }.sorted { $0.startedAt > $1.startedAt }
    }

    private var selectedTask: ScheduledTask? {
        visibleTasks.first { $0.id == selectedTaskID } ?? visibleTasks.first
    }

    private var selectedRun: ScheduledTaskRun? {
        visibleRuns.first { $0.id == selectedRunID } ?? visibleRuns.first
    }

    var body: some View {
        GeometryReader { geometry in
            let compact = geometry.size.width < 760
            let narrow = geometry.size.width < 420
            VStack(spacing: 0) {
                header
                if let problem = store.problem {
                    Label(problem, systemImage: "exclamationmark.triangle")
                        .font(.system(size: 11)).foregroundStyle(NWInk.amber)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 22).padding(.vertical, 9)
                }
                controls(compact: compact, narrow: narrow, width: geometry.size.width)
                Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
                if compact {
                    if showingCompactDetail {
                        detailPane(compact: true)
                    } else {
                        taskList(compact: true)
                    }
                } else {
                    HStack(spacing: 0) {
                        taskList(compact: false)
                            .frame(width: min(350, max(260, geometry.size.width * 0.33)))
                        Rectangle().fill(NWInk.edge.opacity(0.72)).frame(width: 1)
                        detailPane(compact: false)
                    }
                }
                localNotice
            }
            .foregroundStyle(NWInk.text)
            .background(NWInk.base)
            .onAppear { compactLayout = compact }
            .onChange(of: geometry.size.width) { width in
                compactLayout = width < 760
                if !compactLayout { showingCompactDetail = false }
            }
        }
        .onAppear { scope = projectPath ?? "" }
        .onChange(of: projectPath) { scope = $0 ?? "" }
        .sheet(item: $editor) { task in
            ScheduledTaskEditor(task: task, projects: projectPaths, creating: creating, problem: store.problem) { edited in
                if store.save(edited) {
                    selectedTaskID = edited.id
                    if tab != 0 {
                        tab = 0
                        showingCompactDetail = compactLayout
                    }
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

    private var header: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text("定时任务").font(.system(size: 19, weight: .semibold))
                Text("安排重复的项目工作")
                    .font(.system(size: 12)).foregroundStyle(NWInk.muted)
            }
            Spacer(minLength: 8)
            Button(action: createTask) {
                Label("新建任务", systemImage: "plus")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(NWInk.green)
                    .padding(.horizontal, 11).frame(height: 30)
                    .background(NWInk.green.opacity(0.11), in: RoundedRectangle(cornerRadius: 6))
            }
            .buttonStyle(StationInteraction(tint: NWInk.green, radius: 6))
            .disabled(projectPaths.isEmpty)
            .help(projectPaths.isEmpty ? "请先打开一个项目" : "新建定时任务")
            ChromeButton(symbol: "xmark", label: "关闭定时任务", action: onClose)
        }
        .padding(.leading, 24).padding(.trailing, 18).padding(.vertical, 16)
    }

    private func controls(compact: Bool, narrow: Bool, width: CGFloat) -> some View {
        VStack(spacing: 9) {
            if narrow {
                HStack {
                    tabPicker(narrow: true)
                    Spacer(minLength: 0)
                }
                projectPicker(compact: true, width: width - 48)
                searchField(compact: true, narrow: true, width: width - 48)
                if tab == 0 {
                    HStack {
                        filterMenu
                        Spacer(minLength: 0)
                    }
                }
            } else if compact {
                HStack(spacing: 12) {
                    tabPicker(narrow: false)
                    Spacer(minLength: 4)
                    projectPicker(compact: true, width: 150)
                }
                HStack(spacing: 12) {
                    if tab == 0 { filterMenu }
                    searchField(compact: true, narrow: false, width: 180)
                }
            } else {
                HStack(spacing: 12) {
                    tabPicker(narrow: false)
                    if tab == 0 { filterMenu }
                    Spacer(minLength: 4)
                    projectPicker(compact: false, width: 180)
                    searchField(compact: false, narrow: false, width: 190)
                }
            }
        }
        .padding(.horizontal, 24).padding(.bottom, 12)
    }

    private func tabPicker(narrow: Bool) -> some View {
        Picker("任务视图", selection: Binding(get: { tab }, set: { value in
            tab = value
            showingCompactDetail = false
        })) {
                Text("任务 \(store.tasks.filter { scope.isEmpty || $0.projectPath == scope }.count)").tag(0)
                Text("执行记录").tag(1)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(width: narrow ? 160 : 186)
    }

    private var filterMenu: some View {
        Menu {
            filterButton("全部状态", value: "all")
            filterButton("已启用", value: "enabled")
            filterButton("运行中", value: "running")
            filterButton("已暂停", value: "paused")
        } label: {
            HStack(spacing: 5) {
                Text(filterTitle)
                Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold))
            }
            .font(.system(size: 11))
            .foregroundStyle(filter == "all" ? NWInk.muted : NWInk.text)
            .frame(height: 28)
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden)
    }

    private func projectPicker(compact: Bool, width: CGFloat) -> some View {
        Picker("项目", selection: $scope) {
            Text("全部项目").tag("")
            ForEach(projectPaths, id: \.self) { path in
                Text(URL(fileURLWithPath: path).lastPathComponent).tag(path)
            }
        }
        .labelsHidden()
        .frame(width: width, alignment: compact ? .leading : .trailing)
        .help(scope.isEmpty ? "筛选项目" : scope)
    }

    private func searchField(compact: Bool, narrow: Bool, width: CGFloat) -> some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass").font(.system(size: 11))
            TextField(tab == 0 ? "搜索任务" : "搜索记录", text: $search)
                .textFieldStyle(.plain).font(.system(size: 12))
                .accessibilityLabel(tab == 0 ? "搜索定时任务" : "搜索执行记录")
            if !search.isEmpty {
                Button { search = "" } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.plain).foregroundStyle(NWInk.muted)
            }
        }
        .foregroundStyle(NWInk.muted)
        .padding(.horizontal, 9).frame(width: narrow ? width : compact ? 180 : width, height: 29)
        .background(NWInk.panel.opacity(0.45), in: RoundedRectangle(cornerRadius: 6))
    }

    private var filterTitle: String {
        switch filter {
        case "enabled": return "已启用"
        case "running": return "运行中"
        case "paused": return "已暂停"
        default: return "全部状态"
        }
    }

    private func filterButton(_ title: String, value: String) -> some View {
        Button {
            filter = value
        } label: {
            if filter == value { Label(title, systemImage: "checkmark") }
            else { Text(title) }
        }
    }

    private var localNotice: some View {
        HStack(spacing: 7) {
            Image(systemName: "desktopcomputer")
            Text("本机运行 · 需要保持 Nullwave 打开和 Mac 唤醒")
            Spacer(minLength: 0)
        }
        .font(.system(size: 11)).foregroundStyle(NWInk.muted)
        .padding(.horizontal, 24).padding(.vertical, 10)
        .overlay(alignment: .top) { Rectangle().fill(NWInk.edge.opacity(0.6)).frame(height: 1) }
    }

    private func taskList(compact: Bool) -> some View {
        VStack(spacing: 0) {
            ScrollView {
                LazyVStack(spacing: 0) {
                    if tab == 0 {
                        ForEach(visibleTasks) { task in taskRow(task, compact: compact) }
                        if visibleTasks.isEmpty {
                            listEmpty(search.isEmpty ? "还没有定时任务" : "没有匹配的任务")
                        }
                    } else {
                        ForEach(visibleRuns) { run in runRow(run, compact: compact) }
                        if visibleRuns.isEmpty { listEmpty("暂无执行记录") }
                    }
                }
            }
        }
        .background(NWInk.panel.opacity(0.26))
    }

    private func taskRow(_ task: ScheduledTask, compact: Bool) -> some View {
        Button {
            selectedTaskID = task.id
            if compact { showingCompactDetail = true }
        } label: {
            HStack(spacing: 10) {
                Circle().fill(taskColor(task)).frame(width: 6, height: 6)
                VStack(alignment: .leading, spacing: 5) {
                    HStack(spacing: 6) {
                        Text(task.name).font(.system(size: 13, weight: .medium)).lineLimit(1)
                        if store.isRunning(task.id) {
                            Text("运行中").font(.system(size: 10, weight: .medium)).foregroundStyle(NWInk.green)
                        } else if task.isPaused {
                            Text("已暂停").font(.system(size: 10)).foregroundStyle(NWInk.muted)
                        }
                    }
                    HStack(spacing: 5) {
                        Text(scheduleText(task.schedule))
                        if scope.isEmpty {
                            Text("·").foregroundStyle(NWInk.edge)
                            Text(task.projectName).lineLimit(1)
                        }
                    }
                    .font(.system(size: 11)).foregroundStyle(NWInk.muted)
                }
                Spacer(minLength: 4)
                if task.isEnabled, let next = task.nextOccurrence(after: Date()) {
                    VStack(alignment: .trailing, spacing: 3) {
                        Text(next, format: .dateTime.month(.twoDigits).day(.twoDigits))
                            .font(.system(size: 10, design: .monospaced)).foregroundStyle(NWInk.muted)
                        Text(next, format: .dateTime.hour().minute())
                            .font(.system(size: 11, weight: .medium, design: .monospaced)).foregroundStyle(NWInk.green)
                    }.fixedSize()
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 12)
            .frame(maxWidth: .infinity, minHeight: 57, alignment: .leading)
            .contentShape(Rectangle())
            .background(selectedTask?.id == task.id ? NWInk.green.opacity(0.08) : .clear)
            .overlay(alignment: .leading) {
                if selectedTask?.id == task.id { Rectangle().fill(NWInk.green).frame(width: 2) }
            }
            .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge.opacity(0.42)).frame(height: 1) }
        }
        .buttonStyle(StationInteraction(tint: NWInk.green, radius: 0))
        .accessibilityAddTraits(selectedTask?.id == task.id ? .isSelected : [])
        .environment(\.timeZone, task.schedule.timeZone ?? .current)
    }

    private func runRow(_ run: ScheduledTaskRun, compact: Bool) -> some View {
        Button {
            selectedRunID = run.id
            if compact { showingCompactDetail = true }
        } label: {
            HStack(spacing: 10) {
                Image(systemName: runIcon(run.status)).font(.system(size: 12)).foregroundStyle(runColor(run.status))
                VStack(alignment: .leading, spacing: 4) {
                    Text(run.taskName).font(.system(size: 12, weight: .medium)).lineLimit(1)
                    HStack(spacing: 5) {
                        Text(run.startedAt, style: .date)
                        Text(run.startedAt, style: .time)
                        if scope.isEmpty { Text("·"); Text(URL(fileURLWithPath: run.projectPath).lastPathComponent).lineLimit(1) }
                    }
                    .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                }
                Spacer(minLength: 5)
                Text(run.status.title).font(.system(size: 10)).foregroundStyle(runColor(run.status))
            }
            .padding(.horizontal, 16).padding(.vertical, 11)
            .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
            .contentShape(Rectangle())
            .background(selectedRun?.id == run.id ? NWInk.green.opacity(0.08) : .clear)
            .overlay(alignment: .leading) {
                if selectedRun?.id == run.id { Rectangle().fill(runColor(run.status)).frame(width: 2) }
            }
            .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge.opacity(0.42)).frame(height: 1) }
        }
        .buttonStyle(StationInteraction(tint: NWInk.green, radius: 0))
        .accessibilityAddTraits(selectedRun?.id == run.id ? .isSelected : [])
    }

    private func detailPane(compact: Bool) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if compact {
                    Button {
                        showingCompactDetail = false
                    } label: {
                        Label("返回列表", systemImage: "chevron.left")
                            .font(.system(size: 12, weight: .medium)).foregroundStyle(NWInk.muted)
                    }
                    .buttonStyle(.plain).padding(.bottom, 20)
                }
                if tab == 0, let task = selectedTask { taskDetail(task) }
                else if tab == 1, let run = selectedRun { runDetail(run) }
                else { emptyDetail }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, compact ? 20 : 30)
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
                            showingCompactDetail = compactLayout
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
        VStack(alignment: .leading, spacing: 9) {
            Text(text).font(.system(size: 13, weight: .medium)).foregroundStyle(NWInk.text)
            if tab == 0, search.isEmpty {
                Button(action: createTask) {
                    Label("新建任务", systemImage: "plus")
                        .font(.system(size: 11)).foregroundStyle(NWInk.green)
                }.buttonStyle(.plain).disabled(projectPaths.isEmpty)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16).padding(.top, 24)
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
            HStack(alignment: .top, spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 17) {
                        field("项目") {
                            Picker("项目", selection: $task.projectPath) {
                                ForEach(Array(Set(projects + [task.projectPath])).sorted(), id: \.self) { path in
                                    Text(URL(fileURLWithPath: path).lastPathComponent).tag(path)
                                }
                            }.labelsHidden()
                        }
                        field("任务名称") {
                            TextField("例如，每日代码检查", text: $task.name).textFieldStyle(.roundedBorder)
                                .accessibilityLabel("任务名称")
                        }
                        field("执行指令") {
                            TextEditor(text: $task.prompt).font(.system(size: 13)).scrollContentBackground(.hidden)
                                .padding(7).frame(minHeight: 105)
                                .background(NWInk.base.opacity(0.62), in: RoundedRectangle(cornerRadius: 6))
                                .accessibilityLabel("执行指令")
                            Text("描述需要完成的工作、检查范围和期望输出。")
                                .font(.system(size: 11)).foregroundStyle(NWInk.muted)
                        }
                        field("重复频率") {
                            Picker("重复频率", selection: $task.schedule.frequency) {
                                ForEach(ScheduledTaskFrequency.allCases) { frequency in Text(frequency.title).tag(frequency) }
                            }.pickerStyle(.segmented).labelsHidden()
                        }
                        if task.schedule.frequency == .weekly { weekdays }
                        HStack(alignment: .top, spacing: 18) {
                            if task.schedule.frequency == .once {
                                field("执行日期") {
                                    DatePicker("执行日期", selection: $selectedDate, displayedComponents: .date)
                                        .labelsHidden().environment(\.timeZone, calendar.timeZone).environment(\.calendar, calendar)
                                }
                            }
                            field("执行时间") {
                                DatePicker("执行时间", selection: time, displayedComponents: .hourAndMinute)
                                    .labelsHidden().environment(\.timeZone, calendar.timeZone).environment(\.calendar, calendar)
                            }
                        }
                        field("时区") {
                            Picker("时区", selection: zone) {
                                ForEach(TimeZone.knownTimeZoneIdentifiers, id: \.self) { value in Text(value).tag(value) }
                            }.labelsHidden()
                        }
                        Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
                        DisclosureGroup("执行设置", isExpanded: $settingsOpen) {
                            executionSettings.padding(.top, 12)
                        }.font(.system(size: 12, weight: .medium))
                        if attemptedSave, let error = draft.validationError() ?? saveProblem ?? problem {
                            Label(error, systemImage: "exclamationmark.triangle").font(.system(size: 11)).foregroundStyle(NWInk.amber)
                        }
                    }.padding(20)
                }.frame(maxWidth: .infinity)
                preview.frame(width: 184).frame(maxHeight: .infinity, alignment: .top)
                    .overlay(alignment: .leading) {
                        Rectangle().fill(NWInk.edge.opacity(0.72)).frame(width: 1)
                    }
            }.frame(minHeight: 350, maxHeight: 500)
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
        }.frame(width: 700).foregroundStyle(NWInk.text).background(NWInk.base)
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
        VStack(alignment: .leading, spacing: 18) {
            field("Agent") {
                Picker("Agent", selection: $task.agent) {
                    ForEach(ScheduledTaskAgent.allCases) { agent in Text(agent.title).tag(agent) }
                }.labelsHidden()
            }
            field("模型") {
                TextField("留空以跟随项目设置", text: model).textFieldStyle(.roundedBorder).accessibilityLabel("模型")
            }
            if task.agent == .codex {
                field("推理强度") {
                    Picker("推理强度", selection: effort) {
                        Text("跟随项目设置").tag("")
                        Text("低").tag("low")
                        Text("中").tag("medium")
                        Text("高").tag("high")
                        Text("极高").tag("xhigh")
                    }.labelsHidden()
                }
            }
            Toggle("每次运行开启新会话", isOn: $task.newConversation).toggleStyle(.switch).font(.system(size: 12))
            field("通知") {
                Picker("通知", selection: $task.notification) {
                    ForEach(ScheduledTaskNotification.allCases) { value in Text(value.title).tag(value) }
                }.labelsHidden()
            }
            field("错过执行时间时") {
                Picker("错过执行时间时", selection: $task.missedRunBehavior) {
                    ForEach(ScheduledTaskMissedRunBehavior.allCases) { value in Text(value.title).tag(value) }
                }.labelsHidden()
            }
        }
    }

    private var preview: some View {
        VStack(alignment: .leading, spacing: 16) {
            let dates = draft.schedule.nextOccurrences(after: Date())
            if let error = draft.schedule.validationError {
                Text("下次运行").font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
                Text(error).font(.system(size: 12)).foregroundStyle(NWInk.amber)
            } else if dates.isEmpty {
                Text("下次运行").font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
                Text("请选择未来的执行时间").font(.system(size: 12)).foregroundStyle(NWInk.amber)
            } else {
                Text("下次运行").font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
                Text(dates[0], format: .dateTime.month(.abbreviated).day())
                    .font(.system(size: 15, weight: .medium))
                Text(dates[0], format: .dateTime.hour().minute())
                    .font(.system(size: 22, weight: .medium, design: .monospaced)).foregroundStyle(NWInk.green)
                Text(scheduleText(draft.schedule)).font(.system(size: 11)).foregroundStyle(NWInk.muted)
                if dates.count > 1 {
                    Text("之后  \(scheduleDate(dates[1], zone: draft.schedule.timeZone))")
                        .font(.system(size: 10, design: .monospaced)).foregroundStyle(NWInk.muted)
                }
            }
            Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
            VStack(alignment: .leading, spacing: 7) {
                Label("本机运行", systemImage: "desktopcomputer")
                    .font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.text)
                Text("保持 Nullwave 打开且 Mac 唤醒时，任务会按所选时区执行。")
                    .font(.system(size: 11)).foregroundStyle(NWInk.muted).lineSpacing(3)
            }
            Rectangle().fill(NWInk.edge.opacity(0.72)).frame(height: 1)
            VStack(alignment: .leading, spacing: 7) {
                Text("错过计划").font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
                Text(task.missedRunBehavior == .skip ? "跳过本次，等待下一次计划。" : "恢复运行后补执行最近一次计划。")
                    .font(.system(size: 11)).foregroundStyle(NWInk.muted).lineSpacing(3)
            }
            Spacer(minLength: 0)
        }
        .padding(18)
        .environment(\.timeZone, draft.schedule.timeZone ?? .current)
    }

    private func field<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.system(size: 12, weight: .medium)).foregroundStyle(NWInk.muted)
            content().frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
