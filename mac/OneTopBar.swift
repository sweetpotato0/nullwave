import SwiftUI

struct OneTopBar: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    @ObservedObject var sub2APIBilling = Sub2APIBillingMonitor.shared
    let sidebar: Bool
    let overviewOpen: Bool
    let usageOpen: Bool
    let onPrompts: () -> Void
    let onHandoff: () -> Void
    var onSessionStatus: ((Workspace, WorkspaceSlot) -> Void)? = nil
    let onDashboard: () -> Void
    let run: (Action) -> Void
    var onSummary: ((ConversationSummaryAction) -> Void)?

    var body: some View {
        GeometryReader { proxy in
            let width = proxy.size.width
            CenteredStatusBar {
                leading(width: width)
                    .padding(.leading, 76).padding(.trailing, 8)
                session
                trailing(width: width)
                    .padding(.leading, 8).padding(.trailing, 12)
            }
            .frame(maxHeight: .infinity)
        }
        .frame(height: 44)
        .foregroundStyle(NWInk.text)
        .background(NWInk.panel)
        .overlay(alignment: .bottom) { NWInk.edge.frame(height: 1) }
        .overlay(alignment: .bottom) { NWInk.specular.frame(height: 0.5).offset(y: -1) }
    }

    private func leading(width: CGFloat) -> some View {
        HStack(spacing: width < 1000 ? 4 : 8) {
            if width >= 1020 {
                NullwaveMark().frame(width: 24, height: 24)
                    .accessibilityHidden(true)
            }
            actionButton(.sidebar, active: sidebar)
        }.fixedSize()
    }

    @ViewBuilder private var session: some View {
        if let slot = workspace.selectedSlot {
            WorkspaceSessionBadge(slot: slot, sub2APIBilling: sub2APIBilling,
                                  actions: SessionBadgeActions(onDashboard: onDashboard,
                                                              onPrompts: onPrompts, onHandoff: onHandoff))
        } else {
            HStack(spacing: 8) {
                NullwaveMark().frame(width: 20, height: 20)
                Text("Nullwave").font(.system(size: 13, weight: .semibold)).tracking(-0.2)
            }
            .padding(.horizontal, 12).frame(height: 30)
            .background(NWInk.base.opacity(0.84), in: Capsule())
            .overlay(Capsule().strokeBorder(NWInk.edge.opacity(0.95), lineWidth: 0.9))
            .overlay(Capsule().inset(by: 0.8).strokeBorder(NWInk.specular, lineWidth: 0.6))
            .accessibilityElement(children: .ignore)
                .accessibilityLabel("Nullwave")
        }
    }

    private func trailing(width: CGFloat) -> some View {
        HStack(spacing: width >= 1100 ? 7 : 3) {
            StationStatus(shelf: shelf, showsChart: width >= 1280, compact: width < 900,
                          onSessionStatus: onSessionStatus)
            actionButton(.palette, keycap: width >= 1280)
            Menu {
                if workspace.selectedID != nil {
                    Button("提示词足迹  " + Action.prompts.shortcut, action: onPrompts)
                    Button("交接会话", action: onHandoff)
                    Divider()
                }
                Button("设置…  " + Action.settings.shortcut) { run(.settings) }
            } label: {
                Image(systemName: "ellipsis.circle").font(.system(size: 14, weight: .medium))
                    .frame(width: 24, height: 27).contentShape(Capsule())
            }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            .accessibilityLabel("更多操作").help("更多操作")
            if let onSummary, let slot = workspace.selectedSlot,
               let root = slot.workingDirectory ?? workspace.projectURL {
                ConversationSummaryButton(slot: slot, project: root, onAction: onSummary)
                    .id(slot.id)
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

/// Keep the badge on the window midpoint and give it the space left by the wider toolbar.
private struct CenteredStatusBar: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 3 else { return }
        let leading = subviews[0], badge = subviews[1], trailing = subviews[2]
        let reserved = max(leading.sizeThatFits(.unspecified).width, trailing.sizeThatFits(.unspecified).width)
        let remaining = max(0, bounds.width - 2 * reserved)
        leading.place(at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading, proposal: .unspecified)
        badge.place(at: CGPoint(x: bounds.midX, y: bounds.midY), anchor: .center,
                    proposal: ProposedViewSize(width: remaining, height: bounds.height))
        trailing.place(at: CGPoint(x: bounds.maxX, y: bounds.midY), anchor: .trailing, proposal: .unspecified)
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
