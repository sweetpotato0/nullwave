import SwiftUI

private struct CollaborationArtifactOption: Identifiable {
    let id: String
    let title: String

    static let all: [CollaborationArtifactOption] = [
        .init(id: "requirement", title: "需求"),
        .init(id: "architecture", title: "架构"),
        .init(id: "code_change", title: "代码变更"),
        .init(id: "test_report", title: "测试报告"),
        .init(id: "security_report", title: "安全报告"),
        .init(id: "research", title: "研究"),
        .init(id: "release", title: "发布"),
        .init(id: "retrospective", title: "复盘"),
        .init(id: "generic", title: "其他交付")
    ]
}

struct CollaborationTaskComposer: View {
    let theme: String
    let onCreate: (String, String, CollaborationTaskKind, [String], [String], String, Bool, String, Bool) -> Void
    let onClose: () -> Void
    @State private var title = ""
    @State private var objective = ""
    @State private var kind: CollaborationTaskKind = .formal
    @State private var success = ""
    @State private var artifacts: Set<String> = ["code_change"]
    @State private var riskLevel = "normal"
    @State private var workspaceMode = "shared_write"
    @State private var worktreeEnabled = false
    @AppStorage("nullwave.collaboration.autoComplete") private var globalAutoComplete = false
    @State private var autoCompleteAllowed = false

    private var canCreate: Bool {
        !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
        !objective.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
        (kind == .exploration || (!success.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !artifacts.isEmpty))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Label("创建协作任务", systemImage: "square.and.pencil")
                    .font(.system(size: 17, weight: .semibold))
                Spacer()
                Button("取消", action: onClose).keyboardShortcut(.cancelAction)
            }
            Text("正式任务会在完成前检查成功条件、必需产物和评审状态。探索任务可以只保留会话结果。")
                .font(.system(size: 11)).foregroundStyle(NWInk.muted).fixedSize(horizontal: false, vertical: true)
            TextField("任务名称", text: $title).textFieldStyle(.roundedBorder)
            TextField("目标和背景", text: $objective, axis: .vertical).lineLimit(3...6).textFieldStyle(.roundedBorder)
            HStack {
                Picker("类型", selection: $kind) { ForEach(CollaborationTaskKind.allCases, id: \.self) { Text($0.title).tag($0) } }
                    .pickerStyle(.segmented).frame(width: 210)
                Picker("风险", selection: $riskLevel) { Text("低风险").tag("low"); Text("普通").tag("normal"); Text("高风险").tag("high") }
                    .frame(width: 150)
                Spacer()
            }
            Picker("工作区", selection: $workspaceMode) {
                Text("只读项目目录").tag("read_only")
                Text("授权共享写入").tag("shared_write")
                Text("独立 Worktree").tag("worktree")
            }
            .pickerStyle(.segmented)
            .onChange(of: workspaceMode) { value in if value == "worktree" { worktreeEnabled = true } }
            Toggle("为代码 Agent 开启独立 Worktree", isOn: $worktreeEnabled)
                .toggleStyle(.switch).controlSize(.small)
                .onChange(of: worktreeEnabled) { enabled in if enabled { workspaceMode = "worktree" } else if workspaceMode == "worktree" { workspaceMode = "shared_write" } }
            Text(worktreeEnabled ? "任务创建者显式开启后，Agent 需要把创建的 Worktree 绑定到此任务。" : "默认使用项目目录策略，不自动创建 Worktree。")
                .font(.system(size: 10)).foregroundStyle(NWInk.muted)
            if kind == .formal {
                TextField("成功条件，用逗号分隔", text: $success).textFieldStyle(.roundedBorder)
                Menu {
                    ForEach(CollaborationArtifactOption.all) { option in
                        Toggle(option.title, isOn: Binding(
                            get: { artifacts.contains(option.id) },
                            set: { selected in
                                if selected { artifacts.insert(option.id) }
                                else { artifacts.remove(option.id) }
                            }
                        ))
                    }
                } label: {
                    Label("必需产物 · \(artifacts.count) 项", systemImage: "doc.text")
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 10).padding(.vertical, 7)
                        .background(NWInk.base, in: RoundedRectangle(cornerRadius: 7))
                }
                .menuStyle(.borderlessButton)
                Text(CollaborationArtifactOption.all.filter { artifacts.contains($0.id) }
                    .map(\.title).joined(separator: "、"))
                    .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                Toggle("允许符合策略的低风险自动完成", isOn: $autoCompleteAllowed).toggleStyle(.switch).controlSize(.small)
            }
            HStack {
                Spacer()
                Button("创建任务") {
                    onCreate(title.trimmingCharacters(in: .whitespacesAndNewlines),
                             objective.trimmingCharacters(in: .whitespacesAndNewlines),
                             kind, split(success), artifacts.sorted(), riskLevel, autoCompleteAllowed,
                             workspaceMode, worktreeEnabled)
                    onClose()
                }
                .keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent).tint(NWInk.cyan)
                .disabled(!canCreate)
            }
        }
        .padding(22).frame(width: 520)
        .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(NWInk.edge))
        .onAppear { autoCompleteAllowed = globalAutoComplete }
    }

    private func split(_ value: String) -> [String] {
        value.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
    }
}
