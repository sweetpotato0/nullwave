import SwiftUI

struct OneTopBar: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    @ObservedObject var telemetry: OneTelemetry
    let sidebar: Bool
    let overviewOpen: Bool
    let usageOpen: Bool
    let onPrompts: () -> Void
    let onHandoff: () -> Void
    let onDashboard: () -> Void
    let run: (Action) -> Void

    var body: some View {
        GeometryReader { proxy in
            let width = proxy.size.width
            let center = min(350, width * 0.31)
            let side = (width - center) / 2
            HStack(spacing: 0) {
                leading(width: width)
                    .padding(.leading, 76).padding(.trailing, 8)
                    .frame(width: side, alignment: .leading)
                session
                    .frame(maxWidth: center)
                    .frame(width: center)
                trailing(width: width)
                    .padding(.leading, 8).padding(.trailing, 12)
                    .frame(width: side, alignment: .trailing)
            }
            .frame(maxHeight: .infinity)
        }
        .frame(height: 49)
        .foregroundStyle(NWInk.text)
        .background(LinearGradient(colors: [NWInk.panel, NWInk.raised.opacity(0.65), NWInk.panel],
                                   startPoint: .leading, endPoint: .trailing))
    }

    private func leading(width: CGFloat) -> some View {
        HStack(spacing: width < 1000 ? 4 : 8) {
            if width >= 1020 {
                NullwaveMark().frame(width: 24, height: 24)
                    .accessibilityHidden(true)
            }
            actionButton(.sidebar, active: sidebar)
            HStack(spacing: 2) {
                actionButton(.matrix, title: "会话总览", active: overviewOpen, keycap: true)
                actionButton(.dashboard, title: "用量", active: usageOpen, keycap: true)
            }
            .padding(2).background(NWInk.base.opacity(0.85), in: Capsule())
            .overlay(Capsule().strokeBorder(NWInk.edge, lineWidth: 0.8))
        }.fixedSize()
    }

    @ViewBuilder private var session: some View {
        if let slot = workspace.selectedSlot {
            if slot.isNativeCodex {
                OneUsageBadge(session: slot.session, onDashboard: onDashboard,
                              onPrompts: onPrompts, onHandoff: onHandoff).id(slot.id)
            } else {
                HStack(spacing: 7) {
                    OneToolGlyph(tool: slot.tool, size: 15)
                    Text(verbatim: slot.claude?.model ?? slot.tool.title)
                        .font(NWInk.mono(12, .semibold)).lineLimit(1).truncationMode(.middle)
                    Text(verbatim: slot.terminal?.statusText ?? slot.claude?.statusText ?? "")
                        .font(NWInk.mono(10)).foregroundStyle(NWInk.cyan)
                }
                .padding(.horizontal, 12).frame(height: 28)
                .background(NWInk.cyan.opacity(0.055), in: Capsule())
                .overlay(Capsule().strokeBorder(NWInk.cyan.opacity(0.3)))
            }
        } else {
            HStack(spacing: 5) {
                NullwaveMark().frame(width: 22, height: 22)
                Text("NULLWAVE").font(.system(size: 13, weight: .heavy)).italic().tracking(0.9)
            }.accessibilityElement(children: .ignore).accessibilityLabel("Nullwave")
        }
    }

    private func trailing(width: CGFloat) -> some View {
        HStack(spacing: width >= 1100 ? 7 : 3) {
            StationStatus(shelf: shelf, telemetry: telemetry, showsChart: width >= 1030)
            actionButton(.palette, keycap: width >= 1280)
            if width >= 1100 {
                actionButton(.settings)
            }
            if workspace.selectedID != nil || width < 1100 {
                Menu {
                    if workspace.selectedID != nil {
                        Button("提示词足迹  " + Action.prompts.shortcut, action: onPrompts)
                        Button("交接会话", action: onHandoff)
                    }
                    if width < 1100 {
                        Button("设置…  " + Action.settings.shortcut) { run(.settings) }
                    }
                } label: {
                    Image(systemName: "ellipsis.circle").font(.system(size: 14, weight: .medium))
                        .frame(width: 24, height: 27).contentShape(Capsule())
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .accessibilityLabel("更多操作").help("更多操作")
            }
        }.fixedSize()
    }

    private func actionButton(_ action: Action, title: String? = nil, active: Bool = false, keycap: Bool = false) -> some View {
        Button { run(action) } label: {
            HStack(spacing: 5) {
                Image(systemName: action.symbol).font(.system(size: 12, weight: .semibold))
                if let title { Text(title).font(.system(size: 12, weight: .semibold)) }
                if keycap { StationKeycap(text: action.shortcut) }
            }
            .lineLimit(1).fixedSize()
            .foregroundStyle(active ? NWInk.green : NWInk.text)
            .padding(.horizontal, title == nil ? 5 : 8).frame(minWidth: 24, minHeight: 27)
            .background(active ? NWInk.green.opacity(0.1) : Color.clear, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(StationInteraction(radius: 15))
        .accessibilityLabel(action.title).accessibilityHint(action.shortcut)
        .accessibilityAddTraits(active ? .isSelected : [])
        .help(action.title + "  " + action.shortcut)
    }
}

struct StationKeycap: View {
    let text: String
    var onAccent = false

    var body: some View {
        let ink = onAccent ? NWInk.base.opacity(0.81) : NWInk.muted
        Text(verbatim: text)
            .font(NWInk.mono(10, .semibold)).lineLimit(1).fixedSize().foregroundStyle(ink)
            .padding(.horizontal, 4).frame(height: 17)
            .background(onAccent ? NWInk.base.opacity(0.08) : NWInk.text.opacity(0.035),
                        in: RoundedRectangle(cornerRadius: 5, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous).strokeBorder(ink.opacity(0.28)))
    }
}
