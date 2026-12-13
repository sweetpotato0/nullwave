import AppKit
import SwiftUI

struct CodexMCPElicitationView: View {
    @ObservedObject var session: Session
    let prompt: SessionMcpElicitationPrompt
    let pointSize: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: prompt.mode == "url" ? "link" : "bubble.left.and.text.bubble.right")
                    .foregroundStyle(TerminalInk.cyan)
                VStack(alignment: .leading, spacing: 2) {
                    Text(prompt.serverName).fontWeight(.semibold)
                    Text(verbatim: prompt.message)
                        .foregroundStyle(TerminalInk.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            if !prompt.fields.isEmpty {
                if prompt.fields.count > 4 {
                    ScrollView { fieldsContent }
                        .frame(maxHeight: 160)
                        .accessibilityElement(children: .contain)
                } else {
                    fieldsContent
                }
            } else if let url = prompt.url {
                Button {
                    NSWorkspace.shared.open(url)
                } label: {
                    Label("在浏览器中打开 \(url.host ?? url.absoluteString)", systemImage: "arrow.up.right.square")
                }
                .buttonStyle(.link)
                .help(url.absoluteString)
                .accessibilityIdentifier("codex-mcp-elicitation-url")
            }
            HStack(spacing: 8) {
                Button("取消") { session.respondToMcpElicitation(action: "cancel", for: prompt.id) }
                    .accessibilityIdentifier("codex-mcp-elicitation-cancel")
                Spacer()
                if prompt.mode != "openai/userVerification" {
                    Button("拒绝") { session.respondToMcpElicitation(action: "decline", for: prompt.id) }
                        .accessibilityIdentifier("codex-mcp-elicitation-decline")
                }
                Button(acceptLabel) { session.respondToMcpElicitation(action: "accept", for: prompt.id) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!session.canSubmitMcpElicitation)
                    .accessibilityIdentifier("codex-mcp-elicitation-accept")
            }
        }
        .font(NWInk.mono(max(10, pointSize * 0.78)))
        .padding(11)
        .background(TerminalInk.cyan.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(TerminalInk.cyan.opacity(0.22)))
        .layoutPriority(2)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("codex-mcp-elicitation")
    }

    private var fieldsContent: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(prompt.fields) { field in fieldInput(field) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .id(prompt.id)
    }

    private var acceptLabel: String {
        if prompt.mode == "openai/userVerification" { return session.verifyingMcpRequest ? "验证中…" : "验证身份" }
        return "继续"
    }

    @ViewBuilder
    private func fieldInput(_ field: SessionMcpElicitationField) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 4) {
                Text(verbatim: field.title).fontWeight(.medium)
                if field.required { Text("*").foregroundStyle(TerminalInk.amber) }
            }
            if !field.description.isEmpty {
                Text(verbatim: field.description).font(.caption).foregroundStyle(TerminalInk.subtle)
            }
            switch field.type {
            case .text, .number, .integer:
                let binding = Binding(
                    get: { session.mcpElicitationAnswers[field.name]?.text ?? "" },
                    set: { session.setMcpElicitationText(field: field.name, value: $0) }
                )
                TextField(placeholder(for: field), text: binding)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityIdentifier("codex-mcp-elicitation-field-\(field.name)")
            case .boolean:
                HStack(spacing: 12) {
                    ForEach([true, false], id: \.self) { value in
                        let answer = session.mcpElicitationAnswers[field.name]
                        let selected = answer?.isSet == true && answer?.booleanValue == value
                        Button {
                            session.setMcpElicitationBoolean(field: field.name, value: value)
                        } label: {
                            Label(value ? "是" : "否", systemImage: selected ? "checkmark.circle.fill" : "circle")
                                .foregroundStyle(selected ? TerminalInk.green : TerminalInk.text)
                        }
                        .buttonStyle(.plain)
                        .accessibilityValue(selected ? "已选择" : "未选择")
                        .accessibilityIdentifier("codex-mcp-elicitation-boolean-\(field.name)-\(value)")
                    }
                }
            case .singleChoice, .multipleChoice:
                ForEach(field.options) { option in
                    let selected = session.mcpElicitationAnswers[field.name]?.selectedOptions.contains(option.value) == true
                    Button {
                        session.toggleMcpElicitationOption(field: field.name, value: option.value)
                    } label: {
                        HStack(alignment: .top, spacing: 7) {
                            Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                                .foregroundStyle(selected ? TerminalInk.green : TerminalInk.subtle)
                            Text(verbatim: option.title).foregroundStyle(TerminalInk.text)
                            Spacer(minLength: 0)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityValue(selected ? "已选择" : "未选择")
                    .accessibilityIdentifier("codex-mcp-elicitation-option-\(field.name)-\(option.value)")
                }
            }
        }
    }

    private func placeholder(for field: SessionMcpElicitationField) -> String {
        switch field.type {
        case .number: return "输入数字"
        case .integer: return "输入整数"
        default: return "输入内容"
        }
    }
}
