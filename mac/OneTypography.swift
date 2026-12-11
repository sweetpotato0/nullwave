import AppKit
import CoreText
import SwiftUI

/// A font selection shared by native text, the Cocoa editors and the file reader.
struct TerminalTypography: Equatable {
    static let familyKey = "oneFontFamily"
    static let sizeKey = "oneFontSize"
    static let heightKey = "oneLineHeight"
    static let weightKey = "oneFontWeight"
    static let trackingKey = "oneFontTracking"
    static let defaultSize = 18.0
    static let defaultHeight = 1.2
    static let defaultWeight = 0.5
    static let defaultTracking = 0.0
    static let sizeRange = 10.0...26.0
    static let heightRange = 1.0...2.0
    static let weightRange = 0.0...1.0
    static let trackingRange = -0.5...2.0

    let family: String
    let pointSize: CGFloat
    let heightMultiplier: Double
    let fontWeight: Double
    let tracking: Double

    init(family: String = "", size: Double = defaultSize, lineHeight: Double = defaultHeight,
         weight: Double = defaultWeight, tracking: Double = defaultTracking) {
        self.family = family
        pointSize = min(Self.sizeRange.upperBound, max(Self.sizeRange.lowerBound, size.isFinite ? size : Self.defaultSize))
        heightMultiplier = min(Self.heightRange.upperBound, max(Self.heightRange.lowerBound, lineHeight.isFinite ? lineHeight : Self.defaultHeight))
        fontWeight = min(Self.weightRange.upperBound, max(Self.weightRange.lowerBound, weight.isFinite ? weight : Self.defaultWeight))
        self.tracking = min(Self.trackingRange.upperBound, max(Self.trackingRange.lowerBound, tracking.isFinite ? tracking : Self.defaultTracking))
    }

    func nsFont(size: CGFloat) -> NSFont {
        let points = size.isFinite ? max(1, size) : pointSize
        let fontManagerWeight = Int((fontWeight * 10).rounded())
        if !family.isEmpty, let chosen = NSFontManager.shared.font(withFamily: family, traits: [], weight: fontManagerWeight, size: points) {
            return chosen
        }
        let systemWeight: NSFont.Weight = fontWeight < 0.34 ? .light : fontWeight > 0.68 ? .semibold : .regular
        return .monospacedSystemFont(ofSize: points, weight: systemWeight)
    }

    func font(size: CGFloat, weight: Font.Weight = .regular) -> Font {
        let resolved = Font(nsFont(size: size))
        return weight == .regular ? resolved : resolved.weight(weight)
    }

    private func naturalHeight(size: CGFloat) -> CGFloat {
        let font = nsFont(size: size)
        return ceil(font.ascender - font.descender + max(0, font.leading))
    }
    func lineHeight(size: CGFloat) -> CGFloat { naturalHeight(size: size) * heightMultiplier }
    func lineSpacing(size: CGFloat) -> CGFloat { naturalHeight(size: size) * (heightMultiplier - 1) }

    func paragraphStyle(size: CGFloat) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        // Keep natural fallback glyph heights, especially when Latin and Han scripts share a line.
        style.lineSpacing = lineSpacing(size: size)
        let tabColumns = UserDefaults.standard.integer(forKey: "nullwave.editorTabSize")
        let columns = tabColumns == 2 || tabColumns == 4 || tabColumns == 8 ? tabColumns : 4
        let interval = size * CGFloat(columns) * 0.6
        style.defaultTabInterval = interval
        style.tabStops = (1...12).map {
            NSTextTab(textAlignment: .left, location: interval * CGFloat($0), options: [:])
        }
        return style
    }

    struct Family: Identifiable {
        let id: String
        let label: String
    }

    static func installedFamilies() -> [Family] {
        let families = CTFontManagerCopyAvailableFontFamilyNames() as? [String] ?? []
        return Set(families).filter { !$0.hasPrefix(".") }.compactMap { family in
            guard let font = NSFontManager.shared.font(withFamily: family, traits: [], weight: 5, size: 13) else { return nil }
            let label = CTFontCopyLocalizedName(font, kCTFontFamilyNameKey, nil) as String? ?? family
            return Family(id: family, label: label)
        }.sorted { lhs, rhs in
            let order = lhs.label.localizedStandardCompare(rhs.label)
            return order == .orderedSame ? lhs.id < rhs.id : order == .orderedAscending
        }
    }
}

@propertyWrapper
struct OneTypographyPreference: DynamicProperty {
    @AppStorage(TerminalTypography.familyKey) private var family = ""
    @AppStorage(TerminalTypography.sizeKey) private var size = TerminalTypography.defaultSize
    @AppStorage(TerminalTypography.heightKey) private var height = TerminalTypography.defaultHeight
    @AppStorage(TerminalTypography.weightKey) private var weight = TerminalTypography.defaultWeight
    @AppStorage(TerminalTypography.trackingKey) private var tracking = TerminalTypography.defaultTracking

    var wrappedValue: TerminalTypography {
        TerminalTypography(family: family, size: size, lineHeight: height, weight: weight, tracking: tracking)
    }
}
