import SwiftUI

enum CodexPresentation: String {
    case workbench, cli

    @MainActor init?(slot: WorkspaceSlot) {
        guard slot.tool == .codex else { return nil }
        self = slot.isNativeCodex ? .workbench : .cli
    }

    var label: String { self == .workbench ? "Codex 工作台" : "Codex CLI" }
    var symbol: String { self == .workbench ? "rectangle.split.2x1" : "terminal" }
    var tint: Color { self == .workbench ? NWInk.cyan : NWInk.amber }
}

struct CodexModeLabel: View {
    let presentation: CodexPresentation

    var body: some View {
        Label(presentation.label, systemImage: presentation.symbol)
            .labelStyle(.titleAndIcon)
            .font(NWInk.mono(10, .semibold))
            .fixedSize()
            .foregroundStyle(presentation.tint)
            .padding(.horizontal, 6).padding(.vertical, 2)
            .background(presentation.tint.opacity(0.1), in: Capsule())
            .overlay(Capsule().strokeBorder(presentation.tint.opacity(0.38)))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(presentation.label)
            .accessibilityIdentifier("codex-mode-" + presentation.rawValue)
    }
}
