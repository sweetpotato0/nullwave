import SwiftUI

/// Session lists show recency at minute precision, even for newly updated rows.
struct RelativeMinuteText: View {
    let date: Date

    private static let formatter: RelativeDateTimeFormatter = {
        let formatter = RelativeDateTimeFormatter()
        formatter.locale = .autoupdatingCurrent
        formatter.dateTimeStyle = .named
        formatter.unitsStyle = .abbreviated
        return formatter
    }()

    var body: some View {
        TimelineView(.everyMinute) { context in
            let shownDate = abs(date.timeIntervalSince(context.date)) < 60 ? context.date : date
            Text(verbatim: Self.formatter.localizedString(for: shownDate, relativeTo: context.date))
        }
    }
}
