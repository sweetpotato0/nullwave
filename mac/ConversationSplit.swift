import SwiftUI

struct ConversationSplit<Leading: View, Trailing: View>: View {
    let isOpen: Bool
    @ViewBuilder let leading: () -> Leading
    @ViewBuilder let trailing: () -> Trailing

    @AppStorage("nullwave.conversationLeadingFraction") private var leadingFraction = 0.55
    @AppStorage("nullwave.conversationTopFraction") private var topFraction = 0.55
    @AppStorage("nullwave.conversationSplitAxis") private var splitAxis = "sideBySide"

    var body: some View {
        GeometryReader { bounds in
            let stacked = splitAxis == "stacked"
            let available = max(0, (stacked ? bounds.size.height : bounds.size.width) - 8)
            let minimum = stacked ? min(280, available * 0.42) : min(360, available * 0.44)
            let trailingMinimum = stacked ? min(240, available * 0.40) : min(320, available * 0.40)
            let limits = minimum...(available - trailingMinimum)
            let fraction = stacked ? topFraction : leadingFraction
            let leadingExtent = min(limits.upperBound, max(limits.lowerBound, available * fraction))
            let layout: AnyLayout = stacked ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))

            layout {
                leading()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .frame(width: isOpen && !stacked ? leadingExtent : nil,
                           height: isOpen && stacked ? leadingExtent : nil)
                    .frame(width: isOpen || stacked ? nil : bounds.size.width,
                           height: isOpen || !stacked ? nil : bounds.size.height)
                    .clipped()

                if isOpen {
                    StationColumnDivider(width: Binding(
                        get: { leadingExtent },
                        set: { value in
                            guard available > 0 else { return }
                            if stacked { topFraction = value / available }
                            else { leadingFraction = value / available }
                        }
                    ), visibleWidth: leadingExtent, limits: limits, defaultWidth: available * 0.55,
                       label: stacked ? "主会话高度" : "主会话宽度",
                       axis: stacked ? .vertical : .horizontal)
                    .accessibilityIdentifier("conversation-split-divider")

                    trailing()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .frame(width: isOpen && !stacked ? available - leadingExtent : nil,
                               height: isOpen && stacked ? available - leadingExtent : nil)
                        .clipped()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
    }
}
