import SwiftUI

/// A compact, expandable status row for a Codex app-server reconnect episode.
struct CodexReconnectRow: View {
    let status: CodexReconnectStatus

    @State private var isExpanded = false
    @Environment(\.nativeTerminalType) private var typography

    private var attemptLabel: String? {
        guard let attempt = status.attempt else { return nil }
        guard let limit = status.limit else { return String(attempt) }
        return "\(attempt)/\(limit)"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            Button {
                withAnimation(.easeInOut(duration: 0.18)) {
                    isExpanded.toggle()
                }
            } label: {
                HStack(spacing: 9) {
                    Image(systemName: "wifi")
                        .font(.system(size: typography.pointSize * 0.9, weight: .medium))
                        .foregroundStyle(TerminalInk.subtle)
                        .frame(width: 19)

                    Text("正在重新连接")
                        .font(typography.font(size: typography.pointSize, weight: .semibold))
                        .foregroundStyle(TerminalInk.text)

                    if let attemptLabel {
                        Text(verbatim: attemptLabel)
                            .font(typography.font(size: typography.pointSize))
                            .foregroundStyle(TerminalInk.text)
                    }

                    Image(systemName: "chevron.right")
                        .font(.system(size: typography.pointSize * 0.65, weight: .medium))
                        .foregroundStyle(TerminalInk.subtle)
                        .rotationEffect(.degrees(isExpanded ? 90 : 0))

                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("codex-reconnect-toggle")
            .accessibilityLabel("正在重新连接" + (attemptLabel.map { " \($0)" } ?? ""))
            .accessibilityValue(isExpanded ? "已展开" : "已收起")
            .accessibilityHint("显示或隐藏重连详情")

            if isExpanded {
                Text(verbatim: status.detail)
                    .font(typography.font(size: typography.pointSize * 0.82))
                    .lineSpacing(typography.lineSpacing(size: typography.pointSize * 0.82))
                    .foregroundStyle(TerminalInk.subtle)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(.leading, 28)
                    .accessibilityIdentifier("codex-reconnect-details")
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 5)
    }
}
