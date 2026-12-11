import SwiftUI

struct ConversationSplit<Leading: View, Trailing: View>: View {
    let isOpen: Bool
    @ViewBuilder let leading: () -> Leading
    @ViewBuilder let trailing: () -> Trailing

    @AppStorage("nullwave.conversationLeadingFraction") private var leadingFraction = 0.55

    var body: some View {
        GeometryReader { bounds in
            let width = bounds.size.width
            let available = max(0, width - 8)
            let limits = min(360, available * 0.44)...(available - min(320, available * 0.40))
            let leadingWidth = min(limits.upperBound, max(limits.lowerBound, available * leadingFraction))

            HStack(spacing: 0) {
                leading()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .frame(width: isOpen ? leadingWidth : width)
                    .clipped()

                if isOpen {
                    StationColumnDivider(width: Binding(
                        get: { leadingWidth },
                        set: { if available > 0 { leadingFraction = $0 / available } }
                    ), visibleWidth: leadingWidth, limits: limits, defaultWidth: available * 0.55,
                       label: "主会话宽度")
                    .accessibilityIdentifier("conversation-split-divider")

                    trailing()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .frame(width: available - leadingWidth)
                        .clipped()
                }
            }
        }
    }
}
