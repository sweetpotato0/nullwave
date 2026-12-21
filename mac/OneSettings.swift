import SwiftUI
import AppKit
import CoreGraphics
import UserNotifications

enum OneStyle {
    struct Scheme: Identifiable {
        let name: String
        let bg: Int
        let side: Int
        let swatches: [Int]
        var id: String { name }
    }
    static let schemes: [Scheme] = [
        .init(name: "Obsidian", bg: 0x090b0e, side: 0x101318, swatches: [0xa799f6, 0x5ce1e6, 0x4ade80, 0xf2a950, 0xf87171]),
        .init(name: "Phosphor", bg: 0x0b100e, side: 0x101612, swatches: [0xb1a5ec, 0x82cdb9, 0xb5ff69, 0xeac484, 0xf39c74]),
        .init(name: "Catppuccin Mocha", bg: 0x1e1e2e, side: 0x1b1b29, swatches: [0xcba6f7, 0x89b4fa, 0xa6e3a1, 0xf9e2af, 0xf38ba8]),
        .init(name: "Tokyo Night Night", bg: 0x1a1b26, side: 0x16161e, swatches: [0xbb9af7, 0x7aa2f7, 0x9ece6a, 0xe0af68, 0xf7768e]),
        .init(name: "Dracula", bg: 0x282a36, side: 0x21222c, swatches: [0xbd93f9, 0x8be9fd, 0x50fa7b, 0xf1fa8c, 0xff79c6]),
        .init(name: "Nord", bg: 0x2e3440, side: 0x292e39, swatches: [0xb48ead, 0x81a1c1, 0xa3be8c, 0xebcb8b, 0xbf616a]),
        .init(name: "Gruvbox Dark", bg: 0x282828, side: 0x232323, swatches: [0xd3869b, 0x83a598, 0xb8bb26, 0xfabd2f, 0xfb4934]),
        .init(name: "Rosé Pine", bg: 0x191724, side: 0x16141f, swatches: [0xc4a7e7, 0x9ccfd8, 0x31748f, 0xf6c177, 0xeb6f92]),
        .init(name: "Kanagawa Wave", bg: 0x1f1f28, side: 0x191922, swatches: [0x957fb8, 0x7e9cd8, 0x98bb6c, 0xe6c384, 0xe46876]),
        .init(name: "One Dark", bg: 0x282c34, side: 0x21252b, swatches: [0xc678dd, 0x61afef, 0x98c379, 0xe5c07b, 0xe06c75]),
        .init(name: "Solarized Dark", bg: 0x002b36, side: 0x073642, swatches: [0xd33682, 0x268bd2, 0x859900, 0xb58900, 0xdc322f]),
        .init(name: "Material Ocean", bg: 0x0f111a, side: 0x171b2a, swatches: [0xc792ea, 0x82aaff, 0xc3e88d, 0xffcb6b, 0xff5370]),
        .init(name: "Ayu Mirage", bg: 0x1f2430, side: 0x171b24, swatches: [0xd4bfff, 0x5ccfe6, 0xbae67e, 0xffcc66, 0xf28779]),
        .init(name: "Alabaster", bg: 0xeceff3, side: 0xf7f8fa, swatches: [0x6d28d9, 0x0d9488, 0x16a34a, 0xd97706, 0xdc2626]),
        .init(name: "纸白", bg: 0xf5f3ed, side: 0xe9e7df, swatches: [0x7765a8, 0x287f85, 0x427a42, 0xa05d27, 0xb04452]),
        .init(name: "雾蓝", bg: 0xeaf1f7, side: 0xdce7f0, swatches: [0x6556a5, 0x3974b8, 0x3c805c, 0x9a6a30, 0xb04c62]),
        .init(name: "薄荷奶油", bg: 0xeaf4ed, side: 0xdcebe1, swatches: [0x735da7, 0x287c78, 0x438044, 0x98702f, 0xb24f62]),
        .init(name: "暖沙", bg: 0xf4ede2, side: 0xe9dfd0, swatches: [0x76559b, 0x347781, 0x587640, 0xa05c26, 0xb34b50]),
    ]
    static let popularDarkThemes = ["Obsidian", "Catppuccin Mocha", "Tokyo Night Night", "Dracula", "Nord"]
    static let popularLightThemes = ["Alabaster", "纸白"]
    static func ink(_ rgb: Int) -> Color {
        Color(.sRGB, red: Double((rgb >> 16) & 255) / 255,
              green: Double((rgb >> 8) & 255) / 255, blue: Double(rgb & 255) / 255, opacity: 1)
    }
    private static func scheme(_ name: String) -> Scheme {
        schemes.first { $0.name == name } ?? schemes[0]
    }
    static func themeForSystemAppearance(preferred: String, isDark: Bool) -> String {
        if isLight(preferred) == !isDark { return preferred }
        return isDark ? "Obsidian" : "Alabaster"
    }
    static func isLight(_ theme: String) -> Bool {
        let rgb = scheme(theme).bg
        return Double((rgb >> 16) & 255) * 0.2126 + Double((rgb >> 8) & 255) * 0.7152 + Double(rgb & 255) * 0.0722 > 160
    }
    static func fileSwatches(_ theme: String) -> [Color] { scheme(theme).swatches.map(ink) }
    static func text(_ theme: String) -> Color {
        if isLight(theme) {
            switch theme {
            case "Alabaster": return ink(0x141923)
            case "雾蓝": return ink(0x1c2c3d)
            case "纸白": return ink(0x302c25)
            case "薄荷奶油": return ink(0x20352a)
            case "暖沙": return ink(0x352b21)
            default: return ink(0x25352c)
            }
        }
        return ink(theme == "Phosphor" ? 0xe4eae0 : 0xedf1f7)
    }
    static func mutedText(_ theme: String) -> Color {
        if isLight(theme) {
            switch theme {
            case "Alabaster": return ink(0x5b6677)
            case "雾蓝": return ink(0x596e83)
            case "纸白": return ink(0x70695c)
            case "薄荷奶油": return ink(0x5e7465)
            case "暖沙": return ink(0x756957)
            default: return ink(0x59685e)
            }
        }
        return ink(theme == "Phosphor" ? 0x91a095 : 0x7f8c9f)
    }
    static func promptSurface(_ theme: String) -> Color {
        if isLight(theme) {
            switch theme {
            case "Alabaster": return ink(0xffffff)
            case "雾蓝": return ink(0xf7faff)
            case "纸白": return ink(0xfbfaf6)
            case "薄荷奶油": return ink(0xf5fbf6)
            case "暖沙": return ink(0xfbf5ec)
            default: return ink(0xdce8df)
            }
        }
        return ink(theme == "Phosphor" ? 0x18221a : 0x171b22)
    }
    static func raisedSurface(_ theme: String) -> Color {
        if isLight(theme) {
            switch theme {
            case "Alabaster": return ink(0xffffff)
            case "雾蓝": return ink(0xf7faff)
            case "纸白": return ink(0xfbfaf6)
            case "薄荷奶油": return ink(0xf5fbf6)
            case "暖沙": return ink(0xfbf5ec)
            default: return ink(0xdce4dd)
            }
        }
        return ink(theme == "Phosphor" ? 0x1a231b : 0x171b22)
    }
    static func edgeStroke(_ theme: String) -> Color {
        if isLight(theme) {
            switch theme {
            case "Alabaster": return ink(0xd5dce6)
            case "雾蓝": return ink(0xb9c9da)
            case "纸白": return ink(0xd9d4c8)
            case "薄荷奶油": return ink(0xc0d2c5)
            case "暖沙": return ink(0xd6c7b2)
            default: return ink(0xc2ccc4)
            }
        }
        return ink(theme == "Phosphor" ? 0x2b372e : 0x252c38)
    }
    static func specularHighlight(_ theme: String) -> Color {
        isLight(theme) ? Color.white.opacity(0.85) : Color.white.opacity(0.065)
    }
    static func accent(_ index: Int, theme: String) -> Color {
        let swatches = scheme(theme).swatches
        return ink(swatches[min(max(index, 0), swatches.count - 1)])
    }
    static func background(_ theme: String) -> Color { ink(scheme(theme).bg) }
    static func sidebar(_ theme: String) -> Color { ink(scheme(theme).side) }
}

private enum SettingsSection: String, CaseIterable, Identifiable {
    case appearance = "外观"
    case agents = "Agent 管理"
    case permissions = "权限与安全"
    case collaboration = "任务协作室"
    case workspace = "工作区"
    case plugins = "插件"

    var id: Self { self }
    var symbol: String {
        switch self {
        case .appearance: return "circle.lefthalf.filled"
        case .agents: return "point.3.connected.trianglepath.dotted"
        case .permissions: return "lock.shield"
        case .collaboration: return "point.3.connected.trianglepath.dotted"
        case .workspace: return "macwindow"
        case .plugins: return "puzzlepiece.extension"
        }
    }
    var detail: String {
        switch self {
        case .appearance: return "主题、动态背景与预览"
        case .agents: return "检测、安装与更新本机工具"
        case .permissions: return "统一 Agent 模式与 macOS 权限"
        case .collaboration: return "任务完成、审批与影子审查"
        case .workspace: return "会话、编辑器与终端"
        case .plugins: return "管理工作区扩展功能"
        }
    }
}

struct OneSettings: View {
    let weChatClawBot: WeChatClawBotController
    let collaboration: CollaborationState
    @ObservedObject private var appearanceState = ThemeAppearance.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("oneTheme") private var selectedTheme = "Obsidian"
    @AppStorage("oneFollowSystemAppearance") private var followsSystemAppearance = false
    @AppStorage("oneBackdrop") private var backdrop = "光学极光"
    @State private var section = SettingsSection.appearance
    @StateObject private var agentManager = AgentToolManager()

    private var theme: String { appearanceState.effectiveTheme }
    private var foreground: Color { OneStyle.text(theme) }
    private var muted: Color { OneStyle.mutedText(theme) }
    private var accent: Color { OneStyle.accent(1, theme: theme) }

    var body: some View {
        HStack(spacing: 0) {
            sidebar
            Rectangle().fill(OneStyle.edgeStroke(theme).opacity(0.7)).frame(width: 1)
            page
        }
        .frame(minWidth: 980, minHeight: 660)
        .background(OneStyle.background(theme))
        .foregroundStyle(foreground)
        .preferredColorScheme(followsSystemAppearance && appearanceState.previewTheme == nil
                              ? nil : (OneStyle.isLight(theme) ? .light : .dark))
        .background { SystemAppearanceReader().frame(width: 1, height: 1).opacity(0).allowsHitTesting(false) }
        .onAppear {
            appearanceState.setFollowsSystemAppearance(followsSystemAppearance)
            if !OneBackdrop.scenes.contains(backdrop) { backdrop = "光学极光" }
        }
        .onChange(of: followsSystemAppearance) { appearanceState.setFollowsSystemAppearance($0) }
        .onDisappear { appearanceState.previewTheme = nil }
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 11) {
                ZStack {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(LinearGradient(colors: [accent.opacity(0.95), accent.opacity(0.48)], startPoint: .topLeading, endPoint: .bottomTrailing))
                    Image(systemName: "waveform.path")
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(OneStyle.background(theme))
                }
                .frame(width: 38, height: 38)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Nullwave").font(.system(size: 15, weight: .bold))
                    Text("偏好设置").font(.system(size: 10, weight: .medium)).foregroundStyle(muted)
                }
            }
            .padding(.bottom, 26)

            VStack(alignment: .leading, spacing: 6) {
                Text("工作台").font(.system(size: 9, weight: .semibold)).tracking(1.1)
                    .foregroundStyle(muted.opacity(0.8)).padding(.leading, 12).padding(.bottom, 5)
                ForEach(SettingsSection.allCases) { item in
                    SettingsNavigationRow(section: item, selected: section == item, theme: theme) {
                        withAnimation(reduceMotion ? nil : .spring(response: 0.28, dampingFraction: 0.88)) {
                            section = item
                        }
                        if item == .agents && !agentManager.hasScanned { agentManager.scan() }
                    }
                }
            }
            Spacer(minLength: 20)
            HStack(spacing: 7) {
                Circle().fill(accent).frame(width: 6, height: 6)
                Text("v" + (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.1.0"))
                    .font(.system(size: 10, weight: .medium, design: .monospaced)).foregroundStyle(muted)
                Spacer(minLength: 0)
                Text("⌘,").font(.system(size: 10, weight: .medium, design: .monospaced)).foregroundStyle(muted)
            }
            .padding(.horizontal, 12)
            .frame(height: 30)
            .background(OneStyle.raisedSurface(theme).opacity(0.55), in: Capsule())
        }
        .padding(.horizontal, 16)
        .padding(.top, 28)
        .padding(.bottom, 18)
        .frame(width: 224, alignment: .topLeading)
        .frame(maxHeight: .infinity)
        .background(OneStyle.sidebar(theme))
    }

    private var page: some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 16) {
                VStack(alignment: .leading, spacing: 5) {
                    Text(section.rawValue).font(.system(size: 24, weight: .bold, design: .rounded))
                    Text(section.detail).font(.system(size: 12)).foregroundStyle(muted)
                }
                Spacer()
            }
            .padding(.horizontal, 30)
            .frame(height: 92, alignment: .center)
            Rectangle().fill(OneStyle.edgeStroke(theme).opacity(0.65)).frame(height: 1)
            ScrollView {
                Group {
                    switch section {
                    case .appearance: AppearanceSettingsPage(theme: $selectedTheme, backdrop: $backdrop)
                    case .agents: AgentManagementPage(theme: theme, manager: agentManager)
                    case .permissions: PermissionsSettingsPage(theme: theme)
                    case .collaboration: CollaborationPolicySettingsPage(theme: theme)
                    case .workspace: WorkspaceSettingsPage(theme: theme, collaboration: collaboration)
                    case .plugins: PluginSettingsPage(theme: theme, weChatClawBot: weChatClawBot)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 30)
                .padding(.vertical, 25)
            }
            .scrollIndicators(.visible)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background {
            RadialGradient(colors: [accent.opacity(0.055), .clear], center: .topTrailing,
                           startRadius: 6, endRadius: 520)
            .allowsHitTesting(false)
        }
    }
}

private struct SettingsNavigationRow: View {
    let section: SettingsSection
    let selected: Bool
    let theme: String
    let action: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovering = false

    private var accent: Color { OneStyle.accent(1, theme: theme) }
    private var muted: Color { OneStyle.mutedText(theme) }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 11) {
                Image(systemName: section.symbol)
                    .font(.system(size: 14, weight: selected ? .semibold : .regular))
                    .frame(width: 20)
                    .foregroundStyle(selected ? accent : muted)
                VStack(alignment: .leading, spacing: 3) {
                    Text(section.rawValue).font(.system(size: 12, weight: selected ? .semibold : .medium))
                    Text(section.detail).font(.system(size: 9)).foregroundStyle(muted)
                        .lineLimit(1).truncationMode(.tail)
                }
                Spacer(minLength: 0)
                if selected {
                    Capsule().fill(accent).frame(width: 3, height: 22)
                        .shadow(color: accent.opacity(0.55), radius: 7)
                }
            }
            .padding(.horizontal, 11)
            .frame(height: 51)
            .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            .background {
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(selected ? accent.opacity(0.13) : hovering ? Color.white.opacity(0.045) : .clear)
                    .overlay {
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(selected ? accent.opacity(0.22) : .clear, lineWidth: 1)
                    }
            }
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovering)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct SettingsSurface<Content: View>: View {
    let theme: String
    let content: Content

    init(theme: String, @ViewBuilder content: () -> Content) {
        self.theme = theme
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 15) { content }
            .padding(19)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(OneStyle.raisedSurface(theme).opacity(0.84), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(OneStyle.edgeStroke(theme).opacity(0.72), lineWidth: 1))
    }
}

private struct AppearanceSettingsPage: View {
    @Binding var theme: String
    @Binding var backdrop: String
    @AppStorage("oneStill") private var still = false
    @AppStorage("oneFollowSystemAppearance") private var followsSystemAppearance = false
    @ObservedObject private var appearanceState = ThemeAppearance.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var showMoreBackdrops = false

    private var darkThemes: [OneStyle.Scheme] {
        OneStyle.popularDarkThemes.compactMap { name in OneStyle.schemes.first { $0.name == name } }
    }
    private var lightThemes: [OneStyle.Scheme] {
        OneStyle.popularLightThemes.compactMap { name in OneStyle.schemes.first { $0.name == name } }
    }
    private var appearanceTheme: String { appearanceState.effectiveTheme }
    private var backdropOptions: [(String, String, Color)] {
        [("光学极光", "sparkles", OneStyle.ink(0x61cdd2)),
         ("星轨回廊", "star.leadinghalf.filled", OneStyle.ink(0x91b8ff)),
         ("潮汐流线", "water.waves", OneStyle.ink(0x63d8dc)),
         ("轨道环", "circle.dashed.inset.filled", OneStyle.ink(0x82d9f1)),
         ("霓虹地平线", "sun.horizon", OneStyle.ink(0xe77bdb)),
         ("流星跃迁", "sparkles", OneStyle.ink(0x75baff)),
         ("全息花瓣", "camera.macro", OneStyle.ink(0xbb8aff))]
    }
    private var visibleBackdrops: [(String, String, Color)] { Array(backdropOptions.prefix(3)) }
    private var additionalBackdrops: [(String, String, Color)] { Array(backdropOptions.dropFirst(3)) }

    var body: some View {
        VStack(alignment: .leading, spacing: 17) {
            SettingsSurface(theme: appearanceTheme) {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("外观模式").font(.system(size: 14, weight: .semibold))
                        Text("跟随 macOS 自动切换浅色与深色外观")
                            .font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(appearanceTheme))
                    }
                    Spacer()
                    Toggle("跟随系统", isOn: $followsSystemAppearance)
                        .toggleStyle(.switch).controlSize(.small)
                        .accessibilityLabel("跟随系统外观")
                }
                ThemePreview(theme: appearanceState.effectiveTheme)
                    .frame(height: 118)
                Text("暗色主题").font(.system(size: 12, weight: .semibold))
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 3), spacing: 10) {
                    ForEach(darkThemes) { scheme in themeCard(scheme) }
                }
                Text("浅色主题").font(.system(size: 12, weight: .semibold)).padding(.top, 3)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 3), spacing: 10) {
                    ForEach(lightThemes) { scheme in themeCard(scheme) }
                }
            }

            SettingsSurface(theme: appearanceTheme) {
                HStack(alignment: .center) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("背景与动效").font(.system(size: 15, weight: .semibold))
                        Text(reduceMotion ? "macOS 已开启「减少动态效果」，动效已暂停" : "开启静态省电后，背景、执行信号和会话图标将静止")
                            .font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(appearanceTheme))
                    }
                    Spacer()
                    Toggle("静态省电", isOn: $still).toggleStyle(.switch).controlSize(.small)
                        .fixedSize()
                        .accessibilityHint("暂停背景、执行信号和会话图标的动效")
                }
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .fill(OneStyle.background(appearanceTheme))
                    OneBackdrop(scene: backdrop, still: still)
                        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                    VStack(alignment: .leading, spacing: 6) {
                        Text("NULLWAVE / AMBIENCE").font(.system(size: 9, weight: .semibold, design: .monospaced)).tracking(1.3)
                            .foregroundStyle(OneStyle.accent(1, theme: appearanceTheme))
                        Text(backdrop == "纯净深色" ? "静谧工作区" : backdrop)
                            .font(.system(size: 20, weight: .semibold, design: .rounded))
                        Text("当前桌面背景预览").font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(appearanceTheme))
                    }
                    .padding(.leading, 20)
                }
                .frame(height: 104)
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .strokeBorder(OneStyle.edgeStroke(appearanceTheme).opacity(0.6)))

                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3), spacing: 8) {
                    ForEach(visibleBackdrops, id: \.0) { option in backdropButton(option) }
                }
                DisclosureGroup(isExpanded: $showMoreBackdrops) {
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3), spacing: 8) {
                        ForEach(additionalBackdrops, id: \.0) { option in backdropButton(option) }
                    }
                    .padding(.top, 9)
                } label: {
                    Text("其他动态场景").font(.system(size: 12, weight: .medium))
                }
                .tint(OneStyle.accent(1, theme: appearanceTheme))
                Button {
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { backdrop = "纯净深色" }
                } label: {
                    Label("使用静态背景", systemImage: "circle.slash")
                        .font(.system(size: 11, weight: backdrop == "纯净深色" ? .semibold : .regular))
                }
                .buttonStyle(.plain)
                .foregroundStyle(backdrop == "纯净深色" ? OneStyle.accent(1, theme: appearanceTheme) : OneStyle.mutedText(appearanceTheme))
            }
        }
        .onAppear {
            if !OneBackdrop.scenes.contains(backdrop) { backdrop = "光学极光" }
        }
    }

    private func themeCard(_ scheme: OneStyle.Scheme) -> some View {
        ThemeOptionCard(scheme: scheme, selected: followsSystemAppearance
                        ? appearanceTheme == scheme.name : theme == scheme.name,
                        theme: appearanceTheme,
                        onPreview: { appearanceState.previewTheme = $0 },
                        onApply: { name in
                            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) {
                                theme = name
                                followsSystemAppearance = false
                            }
                            appearanceState.previewTheme = nil
                            appearanceState.selectTheme(name)
                        })
    }

    private func backdropButton(_ option: (String, String, Color)) -> some View {
        let selected = backdrop == option.0
        return Button {
            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { backdrop = option.0 }
        } label: {
            HStack(spacing: 9) {
                Image(systemName: option.1).font(.system(size: 13, weight: .medium)).foregroundStyle(option.2)
                    .frame(width: 22)
                Text(option.0).font(.system(size: 11, weight: selected ? .semibold : .medium))
                    .lineLimit(1).minimumScaleFactor(0.85)
                Spacer(minLength: 2)
                if selected { Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)).foregroundStyle(option.2) }
            }
            .padding(.horizontal, 11)
            .frame(height: 38)
            .background(selected ? option.2.opacity(0.11) : OneStyle.background(appearanceTheme).opacity(0.42),
                        in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(selected ? option.2.opacity(0.42) : OneStyle.edgeStroke(appearanceTheme).opacity(0.7)))
        }
        .buttonStyle(.plain)
    }
}

private struct ThemePreview: View {
    let theme: String
    private var accent: Color { OneStyle.accent(1, theme: theme) }

    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 7) {
                RoundedRectangle(cornerRadius: 3).fill(accent).frame(width: 39, height: 4)
                RoundedRectangle(cornerRadius: 3).fill(OneStyle.mutedText(theme).opacity(0.6)).frame(width: 52, height: 3)
                RoundedRectangle(cornerRadius: 3).fill(OneStyle.mutedText(theme).opacity(0.32)).frame(width: 44, height: 3)
                Spacer()
                Circle().fill(accent.opacity(0.9)).frame(width: 7, height: 7)
            }
            .padding(12)
            .frame(width: 105, height: 82, alignment: .leading)
            .background(OneStyle.sidebar(theme))
            VStack(alignment: .leading, spacing: 9) {
                HStack {
                    Text("SESSION / 04").font(.system(size: 8, weight: .medium, design: .monospaced)).tracking(0.8)
                        .foregroundStyle(OneStyle.mutedText(theme))
                    Spacer()
                    Circle().fill(accent).frame(width: 6, height: 6)
                }
                RoundedRectangle(cornerRadius: 4).fill(OneStyle.text(theme).opacity(0.86)).frame(width: 116, height: 7)
                RoundedRectangle(cornerRadius: 4).fill(OneStyle.mutedText(theme).opacity(0.35)).frame(width: 172, height: 4)
                Spacer()
                HStack(spacing: 6) {
                    Text("正在执行").font(.system(size: 8, weight: .medium)).foregroundStyle(accent)
                    Capsule().fill(accent.opacity(0.2)).frame(width: 33, height: 4)
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            .background(OneStyle.background(theme))
        }
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous)
            .strokeBorder(OneStyle.edgeStroke(theme).opacity(0.7)))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(theme) 主题界面预览")
    }
}

private struct ThemeOptionCard: View {
    let scheme: OneStyle.Scheme
    let selected: Bool
    let theme: String
    let onPreview: (String?) -> Void
    let onApply: (String) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovering = false

    private var accent: Color { OneStyle.accent(1, theme: theme) }

    var body: some View {
        Button {
            onApply(scheme.name)
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                ZStack(alignment: .topLeading) {
                    RoundedRectangle(cornerRadius: 10, style: .continuous).fill(OneStyle.background(scheme.name))
                    HStack(spacing: 0) {
                        VStack(alignment: .leading, spacing: 5) {
                            Capsule().fill(OneStyle.accent(1, theme: scheme.name)).frame(width: 20, height: 3)
                            Capsule().fill(OneStyle.mutedText(scheme.name).opacity(0.55)).frame(width: 27, height: 3)
                            Capsule().fill(OneStyle.mutedText(scheme.name).opacity(0.28)).frame(width: 23, height: 3)
                        }
                        .padding(8)
                        .frame(width: 43, height: 44, alignment: .topLeading)
                        .background(OneStyle.sidebar(scheme.name))
                        VStack(alignment: .leading, spacing: 7) {
                            Capsule().fill(OneStyle.text(scheme.name).opacity(0.76)).frame(width: 44, height: 4)
                            Capsule().fill(OneStyle.mutedText(scheme.name).opacity(0.35)).frame(width: 62, height: 3)
                            HStack(spacing: 4) {
                                ForEach(0..<3) { index in
                                    Circle().fill(OneStyle.accent(index + 1, theme: scheme.name)).frame(width: 4, height: 4)
                                }
                            }
                        }
                        .padding(8)
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    if selected {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(OneStyle.accent(1, theme: scheme.name))
                            .padding(7)
                    }
                }
                .frame(height: 44)
                Text(scheme.name).font(.system(size: 11, weight: selected ? .semibold : .medium))
                    .foregroundStyle(OneStyle.text(scheme.name)).lineLimit(1)
            }
            .padding(9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(OneStyle.background(scheme.name).opacity(0.62), in: RoundedRectangle(cornerRadius: 15, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 15, style: .continuous)
                .strokeBorder(selected || hovering ? accent.opacity(selected ? 0.8 : 0.5) : OneStyle.edgeStroke(theme).opacity(0.72), lineWidth: selected ? 1.5 : 1))
            .scaleEffect(hovering && !reduceMotion ? 1.015 : 1)
            .shadow(color: selected ? accent.opacity(0.12) : .clear, radius: 12, y: 4)
        }
        .buttonStyle(.plain)
        .onHover { inside in
            hovering = inside
            onPreview(inside ? scheme.name : nil)
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovering)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct AgentManagementPage: View {
    let theme: String
    @ObservedObject var manager: AgentToolManager
    @AppStorage(AgentDisplayPreferences.storageKey) private var visibleAgentIDs = AgentDisplayPreferences.defaultValue
    @State private var pathError: String?

    private var installedTools: [WorkbenchTool] {
        WorkbenchTool.agentTools.filter { !manager.record(for: $0).installations.isEmpty }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 15) {
            SettingsSurface(theme: theme) {
                VStack(alignment: .leading, spacing: 15) {
                    HStack(alignment: .center, spacing: 12) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Agent 管理").font(.system(size: 17, weight: .semibold))
                            Text(manager.hasScanned
                                 ? "已安装 \(installedTools.count) 个 · 共 \(WorkbenchTool.agentTools.count) 个"
                                 : "检查本机 CLI 版本与安装位置")
                                .font(.system(size: 11)).foregroundStyle(OneStyle.mutedText(theme))
                        }
                        Spacer()
                        Text(manager.lastCheckedAt.map {
                            "上次检查 " + $0.formatted(date: .omitted, time: .shortened)
                        } ?? (manager.isScanning ? "正在检查…" : "尚未检查"))
                            .font(.system(size: 11)).foregroundStyle(OneStyle.mutedText(theme))
                            .lineLimit(1)
                        if !manager.updateAvailableTools.isEmpty {
                            Button {
                                manager.updateAll()
                            } label: {
                                Label("全部升级（\(manager.updateAvailableTools.count)）", systemImage: "arrow.up.circle")
                            }
                            .controlSize(.regular)
                            .disabled(manager.updateAvailableTools.contains { manager.record(for: $0).operation != .idle })
                        }
                        Button {
                            manager.scan()
                        } label: {
                            Label(manager.isScanning ? "检测中" : "检查更新", systemImage: "arrow.clockwise")
                        }
                        .disabled(manager.isScanning)
                        .controlSize(.regular)
                    }
                    agentTable
                }
            }
        }
        .onAppear { if !manager.hasScanned { manager.scan() } }
        .alert("无法设置路径", isPresented: Binding(get: { pathError != nil }, set: { if !$0 { pathError = nil } })) {
            Button("好", role: .cancel) { pathError = nil }
        } message: {
            Text(pathError ?? "")
        }
    }

    private var agentTable: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("Agent").frame(maxWidth: .infinity, alignment: .leading)
                Text("版本").frame(width: 154, alignment: .leading)
                Text("显示").frame(width: 62, alignment: .center)
                Text("操作").frame(width: 88, alignment: .center)
                Color.clear.frame(width: 28, height: 1)
            }
            .font(.system(size: 10, weight: .medium))
            .foregroundStyle(OneStyle.mutedText(theme))
            .padding(.horizontal, 13)
            .frame(height: 32)
            .background(OneStyle.promptSurface(theme).opacity(0.72))

            ForEach(Array(WorkbenchTool.agentTools.enumerated()), id: \.element.id) { index, tool in
                AgentToolRow(tool: tool, record: manager.record(for: tool), manager: manager, theme: theme,
                             visibleAgentIDs: $visibleAgentIDs, addPath: { choosePath(for: tool) })
                if index < WorkbenchTool.agentTools.count - 1 {
                    Rectangle().fill(OneStyle.edgeStroke(theme).opacity(0.62)).frame(height: 1).padding(.leading, 56)
                }
            }
        }
        .background(OneStyle.promptSurface(theme).opacity(0.48), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous)
            .strokeBorder(OneStyle.edgeStroke(theme).opacity(0.66), lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func choosePath(for tool: WorkbenchTool) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.treatsFilePackagesAsDirectories = true
        panel.prompt = "添加版本"
        panel.message = "选择 \(tool.title) 的可执行 CLI 文件，可添加 PATH 中未检测到的版本。"
        panel.directoryURL = manager.record(for: tool).executablePath.map {
            URL(fileURLWithPath: $0).deletingLastPathComponent()
        } ?? FileManager.default.homeDirectoryForCurrentUser
        guard panel.runModal() == .OK, let url = panel.url else { return }
        guard manager.addInstallation(tool, path: url.path) else {
            pathError = "所选文件不可执行，请选择 Agent 的 CLI 文件。"
            return
        }
    }
}

private struct AgentToolRow: View {
    let tool: WorkbenchTool
    let record: AgentToolRecord
    @ObservedObject var manager: AgentToolManager
    let theme: String
    @Binding var visibleAgentIDs: String
    let addPath: () -> Void

    private var muted: Color { OneStyle.mutedText(theme) }
    private var isBusy: Bool {
        switch record.operation {
        case .checking, .installing, .updating: return true
        default: return false
        }
    }
    private var updateAvailable: Bool {
        guard let current = record.version, let latest = record.latestVersion else { return false }
        return current != latest
    }

    private var operationLabel: String? {
        switch record.operation {
        case .idle: return nil
        case .checking: return "检查版本…"
        case .installing: return "安装中…"
        case .updating: return "升级中…"
        case .failed(let message): return message
        case .complete(let message): return message
        }
    }

    var body: some View {
        HStack(spacing: 10) {
            OneToolGlyph(tool: tool, size: 24)
                .frame(width: 32, height: 32)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 7) {
                    Text(tool.title).font(.system(size: 12, weight: .semibold)).lineLimit(1)
                    if record.executablePath != nil {
                        Text(record.npmManaged ? "npm" : "本机")
                            .font(.system(size: 9, weight: .medium)).foregroundStyle(muted)
                            .padding(.horizontal, 6).padding(.vertical, 2)
                            .overlay(Capsule().strokeBorder(OneStyle.edgeStroke(theme), lineWidth: 1))
                    }
                }
                if let path = record.executablePath {
                    Text(verbatim: path)
                        .font(.system(size: 10, design: .monospaced)).foregroundStyle(muted)
                        .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                } else {
                    Text(recordError ? (operationLabel ?? "安装失败") : "尚未安装")
                        .font(.system(size: 10)).foregroundStyle(recordError ? Color.orange : muted).lineLimit(1)
                }
                if record.executablePath != nil, case .failed(let message) = record.operation {
                    Text(message).font(.system(size: 9)).foregroundStyle(Color.orange).lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            versionCell.frame(width: 154, alignment: .leading)
            Toggle(isOn: displayBinding) { EmptyView() }
                .labelsHidden().toggleStyle(.switch).controlSize(.small)
                .frame(width: 62, alignment: .center)
                .help("在 Agent 选择器中显示 \(tool.title)")
                .accessibilityLabel("显示 \(tool.title)")
            operationButton.frame(width: 88, alignment: .center)
            Menu {
                Button("添加指定路径…", action: addPath)
                if record.executablePath != nil {
                    if manager.supportsVersionUpdate(tool) {
                        Button("检查版本更新") { manager.checkForUpdates(tool) }
                    }
                    if UserDefaults.standard.string(forKey: tool.pathPreferenceKey) != nil {
                        Button("自动检测安装") {
                            UserDefaults.standard.removeObject(forKey: tool.pathPreferenceKey)
                            manager.scan()
                        }
                    }
                }
            } label: {
                Image(systemName: "ellipsis").font(.system(size: 14, weight: .medium)).foregroundStyle(muted)
                    .frame(width: 28, height: 30)
                    .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton)
            .accessibilityLabel("更多 \(tool.title) 操作")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(minHeight: 51)
    }

    private var displayBinding: Binding<Bool> {
        Binding(
            get: { AgentDisplayPreferences.isVisible(tool, in: visibleAgentIDs) },
            set: { visibleAgentIDs = AgentDisplayPreferences.setting($0, for: tool, in: visibleAgentIDs) }
        )
    }

    @ViewBuilder
    private var versionCell: some View {
        VStack(alignment: .leading, spacing: 2) {
            if record.installations.count > 1 {
                versionsMenu
            } else {
                Text(record.version.map { "v\($0)" } ?? (record.executablePath == nil ? "—" : "版本未知"))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(record.executablePath == nil ? muted : OneStyle.text(theme))
                    .lineLimit(1)
            }
            if updateAvailable {
                Text("新版 v\(record.latestVersion ?? "")")
                    .font(.system(size: 9, weight: .medium)).foregroundStyle(NWInk.amber).lineLimit(1)
            }
        }
    }

    @ViewBuilder
    private var versionsMenu: some View {
        Menu {
            ForEach(record.installations) { installation in
                Button {
                    manager.selectInstallation(tool, path: installation.path)
                } label: {
                    let label = "\(installation.version.map { "v\($0)" } ?? "版本未知") · \(installation.path)"
                    Label(label, systemImage: installation.path == record.executablePath ? "checkmark.circle.fill" : "circle")
                }
            }
            Divider()
            Button("添加指定路径…", action: addPath)
        } label: {
            HStack(spacing: 4) {
                Text(record.version.map { "v\($0)" } ?? "版本未知")
                    .font(.system(size: 11, design: .monospaced))
                Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold))
            }
            .foregroundStyle(NWInk.cyan)
        }
        .menuStyle(.borderlessButton)
        .accessibilityLabel("查看 \(tool.title) 的多个安装版本")
    }

    @ViewBuilder
    private var operationButton: some View {
        if isBusy {
            HStack(spacing: 7) {
                ProgressView().controlSize(.small)
                Button("取消") { manager.cancel(tool) }.controlSize(.small)
            }
        } else if record.executablePath == nil {
            Button("安装") { manager.installOrOpenGuide(tool) }.controlSize(.small)
        } else if updateAvailable {
            Button("升级") {
                if record.npmManaged { manager.update(tool) }
                else { manager.officialInstallGuide(for: tool) }
            }
            .controlSize(.small)
            .buttonStyle(.borderedProminent)
            .tint(NWInk.cyan)
        } else if record.executablePath != nil {
            Text("已安装").font(.system(size: 10)).foregroundStyle(muted)
        }
    }

    private var recordError: Bool {
        if case .failed = record.operation { return true }
        return false
    }
}

private struct PermissionsSettingsPage: View {
    let theme: String
    @State private var mode = AgentPermissions.currentMode

    var body: some View {
        VStack(alignment: .leading, spacing: 17) {
            SettingsSurface(theme: theme) {
                HStack(spacing: 13) {
                    Image(systemName: "lock.shield.fill").font(.system(size: 21)).foregroundStyle(OneStyle.accent(1, theme: theme))
                        .frame(width: 46, height: 46)
                        .background(OneStyle.accent(1, theme: theme).opacity(0.12), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    VStack(alignment: .leading, spacing: 4) {
                        Text("统一 Agent 权限").font(.system(size: 14, weight: .semibold))
                        Text("一个模式应用到所有 Agent，按各 CLI 支持的参数执行。")
                            .font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
                    }
                }
                HStack(spacing: 9) {
                    ForEach(AgentPermissionMode.allCases) { option in
                        AgentPermissionChoice(mode: option, selected: mode == option, theme: theme) {
                            mode = option
                            AgentPermissions.setMode(option)
                        }
                    }
                }
                Text("工作区读写会为 Codex 启用项目沙箱，为 Claude Code 启用 acceptEdits。没有等效模式的 CLI 会保留自身默认策略。")
                    .font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
            }
            SystemPermissionsSettings(theme: theme)
        }
    }
}

private struct CollaborationPolicySettingsPage: View {
    let theme: String
    @AppStorage("nullwave.collaboration.autoComplete") private var autoComplete = false
    @AppStorage("nullwave.collaboration.shadowReview") private var shadowReview = true
    @AppStorage("nullwave.collaboration.finalConfirmation") private var finalConfirmation = true
    @AppStorage("nullwave.collaboration.approval.file_write") private var fileWriteMode = "allow"
    @AppStorage("nullwave.collaboration.approval.command") private var commandMode = "approval"
    @AppStorage("nullwave.collaboration.approval.network") private var networkMode = "approval"
    @AppStorage("nullwave.collaboration.approval.credential") private var credentialMode = "approval"
    @AppStorage("nullwave.collaboration.approval.external_channel") private var externalChannelMode = "approval"
    @AppStorage("nullwave.collaboration.approval.publish") private var publishMode = "approval"
    @AppStorage("nullwave.collaboration.approval.delete") private var deleteMode = "approval"
    @AppStorage("nullwave.collaboration.approval.budget") private var budgetMode = "approval"
    @AppStorage("nullwave.collaboration.approval.conflict") private var conflictMode = "approval"
    @AppStorage("nullwave.collaboration.budget.modelCost") private var modelCost = ""
    @AppStorage("nullwave.collaboration.budget.requestCount") private var requestCount = ""
    @AppStorage("nullwave.collaboration.budget.runtimeSeconds") private var runtimeSeconds = ""
    @AppStorage("nullwave.collaboration.budget.concurrency") private var concurrency = ""
    @AppStorage("nullwave.collaboration.budget.toolCalls") private var toolCalls = ""
    @AppStorage("nullwave.collaboration.budget.onLimit") private var budgetOnLimit = "approval"

    private func budgetValue(_ text: String) -> Any {
        guard let value = Double(text), value.isFinite, value >= 0 else { return NSNull() }
        return value
    }

    private func persist() {
        let values: [String: Any] = [
            "completion": [
                "userConfirmation": finalConfirmation,
                "lowRiskAutoComplete": autoComplete
            ],
            "approvals": [
                "file_write": fileWriteMode,
                "command": commandMode,
                "network": networkMode,
                "credential": credentialMode,
                "external_channel": externalChannelMode,
                "publish": publishMode,
                "delete": deleteMode,
                "budget": budgetMode,
                "conflict": conflictMode,
                "final_confirmation": finalConfirmation ? "approval" : "allow"
            ],
            "shadowReview": ["security": shadowReview, "release": shadowReview],
            "budget": [
                "modelCost": budgetValue(modelCost),
                "requestCount": budgetValue(requestCount),
                "runtimeSeconds": budgetValue(runtimeSeconds),
                "concurrency": budgetValue(concurrency),
                "toolCalls": budgetValue(toolCalls),
                "onLimit": budgetOnLimit
            ]
        ]
        NotificationCenter.default.post(name: .collaborationPolicyChanged, object: values)
    }

    private var muted: Color { OneStyle.mutedText(theme) }
    private var accent: Color { OneStyle.accent(1, theme: theme) }

    var body: some View {
        VStack(alignment: .leading, spacing: 17) {
            SettingsSurface(theme: theme) {
                HStack(spacing: 12) {
                    Image(systemName: "point.3.connected.trianglepath.dotted").font(.system(size: 21)).foregroundStyle(accent)
                        .frame(width: 46, height: 46).background(accent.opacity(0.12), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    VStack(alignment: .leading, spacing: 4) {
                        Text("任务协作室策略").font(.system(size: 14, weight: .semibold))
                        Text("控制多 Agent 任务的完成方式、审查角色和人工介入。")
                            .font(.system(size: 10)).foregroundStyle(muted)
                    }
                }
                policyToggle("主任务最终确认", detail: "默认要求用户在正式任务收敛后确认完成。", value: $finalConfirmation)
                policyToggle("低风险自动完成", detail: "仅在任务风险和其他策略均满足条件时生效。", value: $autoComplete)
                policyToggle("安全与发布影子审查", detail: "安全和发布任务默认加入独立审查 Agent。", value: $shadowReview)
            }
            SettingsSurface(theme: theme) {
                Text("人工收件箱类别").font(.system(size: 13, weight: .semibold))
                Text("每一类操作都可以单独进入人工收件箱，项目和任务可以覆盖这些默认值。")
                    .font(.system(size: 10)).foregroundStyle(muted)
                approvalChoice("文件写入", detail: "共享目录或敏感路径的写入请求。", value: $fileWriteMode)
                approvalChoice("命令执行", detail: "构建、测试、脚本和其他终端命令。", value: $commandMode)
                approvalChoice("网络访问", detail: "需要网络或外部资料的工具调用。", value: $networkMode)
                approvalChoice("凭据访问", detail: "读取、使用或传递访问凭据。", value: $credentialMode)
                approvalChoice("外部渠道", detail: "向微信或其他外部渠道发送信息。", value: $externalChannelMode)
                approvalChoice("发布", detail: "合并、发布或改变外部环境的动作。", value: $publishMode)
                approvalChoice("删除", detail: "删除文件、任务或外部资源的动作。", value: $deleteMode)
                approvalChoice("预算超限", detail: "费用、调用、运行时长、并发或工具次数达到设置值。", value: $budgetMode)
                approvalChoice("协作冲突", detail: "任务、产物或工作区发生并发冲突。", value: $conflictMode)
            }
            SettingsSurface(theme: theme) {
                Text("运行预算").font(.system(size: 13, weight: .semibold))
                Text("留空表示不限制。运行期间持续检查时长和可用的模型费用估算，结束时校正累计用量。工具次数统计协作工具和 Codex 报告的原生工具调用。")
                    .font(.system(size: 10)).foregroundStyle(muted)
                budgetField("模型费用", placeholder: "不限制", value: $modelCost, suffix: "美元")
                budgetField("模型调用次数", placeholder: "不限制", value: $requestCount, suffix: "次")
                budgetField("运行时长", placeholder: "不限制", value: $runtimeSeconds, suffix: "秒")
                budgetField("同时运行的 Agent", placeholder: "不限制", value: $concurrency, suffix: "个")
                budgetField("协作工具调用次数", placeholder: "不限制", value: $toolCalls, suffix: "次")
                HStack {
                    Text("达到限制后").font(.system(size: 11))
                    Spacer()
                    Picker("达到限制后", selection: $budgetOnLimit) {
                        Text("请求批准").tag("approval")
                        Text("暂停任务").tag("pause")
                        Text("拒绝启动").tag("deny")
                    }.labelsHidden().frame(width: 140)
                }
                .onChange(of: modelCost) { _ in persist() }
                .onChange(of: requestCount) { _ in persist() }
                .onChange(of: runtimeSeconds) { _ in persist() }
                .onChange(of: concurrency) { _ in persist() }
                .onChange(of: toolCalls) { _ in persist() }
                .onChange(of: budgetOnLimit) { _ in persist() }
            }
            SettingsSurface(theme: theme) {
                HStack {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("协作规模").font(.system(size: 13, weight: .semibold))
                        Text("任务层级、Agent 数量和并发不设产品默认上限。资源背压由机器能力和用户预算策略处理。")
                            .font(.system(size: 10)).foregroundStyle(muted).fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer()
                    Label("无默认上限", systemImage: "infinity").font(.system(size: 10, weight: .medium)).foregroundStyle(accent)
                }
            }
        }
        .onChange(of: autoComplete) { _ in persist() }
        .onChange(of: finalConfirmation) { _ in persist() }
        .onChange(of: shadowReview) { _ in persist() }
        .onChange(of: fileWriteMode) { _ in persist() }
        .onChange(of: commandMode) { _ in persist() }
        .onChange(of: networkMode) { _ in persist() }
        .onChange(of: credentialMode) { _ in persist() }
        .onChange(of: externalChannelMode) { _ in persist() }
        .onChange(of: publishMode) { _ in persist() }
        .onChange(of: deleteMode) { _ in persist() }
        .onChange(of: budgetMode) { _ in persist() }
        .onChange(of: conflictMode) { _ in persist() }
    }

    private func policyToggle(_ title: String, detail: String, value: Binding<Bool>) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 12, weight: .medium))
                Text(detail).font(.system(size: 10)).foregroundStyle(muted)
            }
            Spacer()
            Toggle(title, isOn: value).labelsHidden().toggleStyle(.switch).controlSize(.small)
        }
        .padding(.vertical, 4)
    }

    private func approvalChoice(_ title: String, detail: String, value: Binding<String>) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 12, weight: .medium))
                Text(detail).font(.system(size: 10)).foregroundStyle(muted)
            }
            Spacer()
            Picker(title, selection: value) {
                Text("允许").tag("allow")
                Text("请求批准").tag("approval")
                Text("拒绝").tag("deny")
            }.labelsHidden().frame(width: 130)
        }
        .padding(.vertical, 4)
    }

    private func budgetField(_ title: String, placeholder: String,
                             value: Binding<String>, suffix: String) -> some View {
        HStack(spacing: 10) {
            Text(title).font(.system(size: 11))
            Spacer()
            TextField(placeholder, text: value).textFieldStyle(.roundedBorder).frame(width: 112)
                .onChange(of: value.wrappedValue) { newValue in
                    let filtered = String(newValue.filter { $0.isNumber || $0 == "." })
                    if filtered != newValue { value.wrappedValue = filtered }
                }
            Text(suffix).font(.system(size: 10)).foregroundStyle(muted).frame(width: 30, alignment: .leading)
        }
    }
}

private struct AgentPermissionChoice: View {
    let mode: AgentPermissionMode
    let selected: Bool
    let theme: String
    let select: () -> Void

    private var detail: String {
        switch mode {
        case .toolDefault: return "沿用 Agent 自身的安全策略和确认流程。"
        case .workspace: return "启用 CLI 提供的工作区写入或自动接受编辑策略。"
        case .unrestricted: return "对支持的 CLI 关闭确认或沙箱限制。"
        }
    }

    var body: some View {
        Button(action: select) {
            VStack(alignment: .leading, spacing: 9) {
                HStack {
                    Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                        .font(.system(size: 14, weight: .medium))
                        .foregroundStyle(selected ? OneStyle.accent(1, theme: theme) : OneStyle.mutedText(theme))
                    Spacer(minLength: 0)
                }
                Text(mode.title).font(.system(size: 12, weight: .semibold)).lineLimit(1)
                Text(detail).font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
                    .fixedSize(horizontal: false, vertical: true).multilineTextAlignment(.leading)
            }
            .frame(maxWidth: .infinity, minHeight: 95, alignment: .topLeading)
            .padding(12)
            .background(selected ? OneStyle.accent(1, theme: theme).opacity(0.09) : OneStyle.background(theme).opacity(0.55),
                        in: RoundedRectangle(cornerRadius: 13, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous)
                .strokeBorder(selected ? OneStyle.accent(1, theme: theme).opacity(0.72) : OneStyle.edgeStroke(theme).opacity(0.7), lineWidth: 1))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(mode.title)
        .accessibilityValue(selected ? "已选择" : "")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private enum SystemPermissionState: Equatable {
    case checking
    case allowed
    case needed
    case notRequested
    case managedBySystem

    var title: String {
        switch self {
        case .checking: return "正在检查"
        case .allowed: return "已允许"
        case .needed: return "尚未授权"
        case .notRequested: return "尚未请求"
        case .managedBySystem: return "由 macOS 管理"
        }
    }
}

private struct SystemPermissionsSettings: View {
    let theme: String
    @State private var notifications: SystemPermissionState = .checking
    @State private var screenCapture: SystemPermissionState = .checking

    private var allAvailable: Bool { notifications == .allowed && screenCapture == .allowed }

    var body: some View {
        SettingsSurface(theme: theme) {
            HStack(alignment: .center) {
                SettingsGroupHeading(title: "系统权限", subtitle: "通知、文件访问和屏幕采集", theme: theme)
                Spacer()
                HStack(spacing: 6) {
                    Circle().fill(allAvailable ? OneStyle.accent(2, theme: theme) : OneStyle.accent(3, theme: theme))
                        .frame(width: 6, height: 6)
                    Text(allAvailable ? "通知与屏幕已授权" : "按需授权").font(.system(size: 10, weight: .medium))
                        .foregroundStyle(OneStyle.mutedText(theme))
                }
                Button { Task { await refresh() } } label: {
                    Image(systemName: "arrow.clockwise").font(.system(size: 11, weight: .medium))
                }
                .buttonStyle(.plain).foregroundStyle(OneStyle.mutedText(theme))
                .accessibilityLabel("重新检查系统权限")
                .help("重新检查系统权限")
            }

            SystemPermissionRow(
                title: "通知",
                detail: "任务完成或需要确认时推送提醒",
                symbol: "bell",
                state: notifications,
                theme: theme,
                actionTitle: notifications == .notRequested ? "请求授权" : "前往设置",
                action: notifications == .notRequested ? requestNotifications : openNotificationSettings
            )
            permissionDivider
            SystemPermissionRow(
                title: "文件访问",
                detail: "完全磁盘访问状态无法通过 macOS 公开接口读取，受保护文件需要访问时再授权。",
                symbol: "folder",
                state: .managedBySystem,
                theme: theme,
                actionTitle: "完全磁盘访问",
                action: { openPrivacyPane("Privacy_AllFiles") }
            )
            permissionDivider
            SystemPermissionRow(
                title: "屏幕与系统音频录制",
                detail: "截图分析和屏幕内容采集需要此权限。",
                symbol: "viewfinder",
                state: screenCapture,
                theme: theme,
                actionTitle: "前往设置",
                action: { openPrivacyPane("Privacy_ScreenCapture") }
            )
        }
        .task { await refresh() }
    }

    private var permissionDivider: some View {
        Rectangle().fill(OneStyle.edgeStroke(theme).opacity(0.55)).frame(height: 1).padding(.leading, 55)
    }

    @MainActor
    private func refresh() async {
        screenCapture = CGPreflightScreenCaptureAccess() ? .allowed : .needed
        let settings = await withCheckedContinuation { continuation in
            UNUserNotificationCenter.current().getNotificationSettings { continuation.resume(returning: $0) }
        }
        switch settings.authorizationStatus {
        case .authorized, .provisional:
            notifications = .allowed
        case .notDetermined:
            notifications = .notRequested
        case .denied:
            notifications = .needed
        @unknown default:
            notifications = .needed
        }
    }

    private func requestNotifications() {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in
            Task { @MainActor in await refresh() }
        }
    }

    private func openNotificationSettings() {
        let bundleID = Bundle.main.bundleIdentifier ?? ""
        guard let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=\(bundleID)") else { return }
        NSWorkspace.shared.open(url)
    }

    private func openPrivacyPane(_ pane: String) {
        guard let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(pane)") else { return }
        NSWorkspace.shared.open(url)
    }
}

private struct SystemPermissionRow: View {
    let title: String
    let detail: String
    let symbol: String
    let state: SystemPermissionState
    let theme: String
    let actionTitle: String
    let action: () -> Void

    private var statusColor: Color {
        switch state {
        case .allowed: return OneStyle.accent(2, theme: theme)
        case .needed: return OneStyle.accent(3, theme: theme)
        case .checking, .notRequested, .managedBySystem: return OneStyle.mutedText(theme)
        }
    }

    var body: some View {
        HStack(spacing: 13) {
            Image(systemName: symbol).font(.system(size: 16, weight: .medium))
                .foregroundStyle(statusColor)
                .frame(width: 42, height: 42)
                .background(statusColor.opacity(0.1), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    Text(title).font(.system(size: 12, weight: .semibold))
                    Text(state.title).font(.system(size: 9, weight: .medium)).foregroundStyle(statusColor)
                        .padding(.horizontal, 7).padding(.vertical, 3)
                        .background(statusColor.opacity(0.1), in: Capsule())
                }
                Text(detail).font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            Button(actionTitle, action: action).controlSize(.small)
                .buttonStyle(.bordered).tint(OneStyle.accent(1, theme: theme))
                .fixedSize()
        }
    }
}

private struct WorkspaceSettingsPage: View {
    let theme: String
    let collaboration: CollaborationState
    @AppStorage("oneRestore") private var restore = true
    @AppStorage(MenuBarNetworkStatus.preference) private var menuBarNetwork = true
    @AppStorage("nullwave.fileWordWrap") private var wordWrap = true
    @AppStorage("nullwave.editorTabSize") private var tabSize = 4
    @State private var directoryPath = AppDataDirectory.configuredDirectory.path
    @State private var alert: WorkspaceSettingsAlert?

    var body: some View {
        VStack(alignment: .leading, spacing: 15) {
            SettingsSurface(theme: theme) {
                SettingsGroupHeading(title: "应用数据目录", subtitle: "工作区会话、归档与定时任务会保存在这里", theme: theme)
                HStack(spacing: 12) {
                    Text(verbatim: directoryPath)
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(OneStyle.mutedText(theme))
                        .lineLimit(2)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button("更改目录", action: chooseDirectory).controlSize(.small)
                }
        Text("更改时会迁移工作区、归档、定时任务和任务协作室数据库，重启后切换到新目录。偏好设置与 Codex 自身数据保持在原位置。")
                    .font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
            }
            SettingsSurface(theme: theme) {
                SettingsGroupHeading(title: "工作区恢复", subtitle: "重新打开 Nullwave 时恢复最近的项目和会话", theme: theme)
                SettingsToggleRow(title: "启动时恢复工作区", detail: "恢复项目、会话和终端标签", value: $restore, theme: theme)
            }
            SettingsSurface(theme: theme) {
                SettingsGroupHeading(title: "编辑器", subtitle: "文件预览和编辑行为", theme: theme)
                SettingsToggleRow(title: "文件自动换行", detail: "按窗口宽度折行显示", value: $wordWrap, theme: theme)
                Rectangle().fill(OneStyle.edgeStroke(theme).opacity(0.55)).frame(height: 1)
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("缩进宽度").font(.system(size: 12, weight: .medium))
                        Text("新建缩进使用的空格数").font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
                    }
                    Spacer()
                    Picker("缩进宽度", selection: $tabSize) {
                        Text("2 空格").tag(2)
                        Text("4 空格").tag(4)
                        Text("8 空格").tag(8)
                    }
                    .labelsHidden().pickerStyle(.menu).frame(width: 100)
                }
            }
            SettingsSurface(theme: theme) {
                SettingsGroupHeading(title: "终端字体", subtitle: "调整终端与会话文本的阅读体验", theme: theme)
                TerminalTypographySettings(theme: theme)
            }
            SettingsSurface(theme: theme) {
                SettingsGroupHeading(title: "菜单栏", subtitle: "快速查看工作台的系统资源", theme: theme)
                SettingsToggleRow(title: "显示 CPU、内存和网速", detail: "在 macOS 菜单栏显示资源状态", value: $menuBarNetwork, theme: theme)
                    .accessibilityIdentifier("menu-bar-network-setting")
            }
        }
        .alert(item: $alert) { item in
            switch item {
            case .restart:
                return Alert(title: Text("数据迁移完成"),
                             message: Text("新目录已就绪，Nullwave 需要重启后切换。"),
                             primaryButton: .default(Text("立即重启"), action: restart),
                             secondaryButton: .cancel(Text("稍后")))
            case .failure(let message):
                return Alert(title: Text("无法迁移数据"), message: Text(message),
                             dismissButton: .default(Text("好")))
            }
        }
    }

    private func chooseDirectory() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.directoryURL = AppDataDirectory.configuredDirectory
        panel.prompt = "迁移到此目录"
        panel.message = "选择 Nullwave 保存工作区会话、归档和定时任务的位置。"
        guard panel.runModal() == .OK, let destination = panel.url else { return }
        guard destination.standardizedFileURL.resolvingSymlinksInPath() != AppDataDirectory.configuredDirectory else { return }
        Task {
            do {
                try await AppDataDirectory.migrate(to: destination) {
                    await collaboration.client.shutdownGracefully()
                }
                directoryPath = AppDataDirectory.configuredDirectory.path
                alert = .restart
            } catch {
                alert = .failure(error.localizedDescription)
            }
        }
    }

    private func restart() {
        if !AppDataDirectory.relaunch() {
            alert = .failure("无法自动重新启动，请手动退出并重新打开 Nullwave。")
        }
    }
}

private enum WorkspaceSettingsAlert: Identifiable {
    case restart
    case failure(String)

    var id: String {
        switch self {
        case .restart: return "restart"
        case .failure(let message): return "failure:" + message
        }
    }
}

private struct SettingsGroupHeading: View {
    let title: String
    let subtitle: String
    let theme: String

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.system(size: 14, weight: .semibold))
            Text(subtitle).font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
        }
    }
}

private struct SettingsToggleRow: View {
    let title: String
    let detail: String
    @Binding var value: Bool
    let theme: String

    var body: some View {
        HStack(spacing: 16) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 12, weight: .medium))
                Text(detail).font(.system(size: 10)).foregroundStyle(OneStyle.mutedText(theme))
            }
            Spacer()
            Toggle(title, isOn: $value).labelsHidden().toggleStyle(.switch).controlSize(.small)
        }
    }
}

private struct PluginSettingsPage: View {
    let theme: String
    let weChatClawBot: WeChatClawBotController
    @AppStorage("nullwave.plugin.gitLens.enabled") private var gitLensEnabled = false
    @AppStorage(WeChatClawBotController.preference) private var weChatClawBotEnabled = false
    @AppStorage("nullwave.plugin.gitLens.blame") private var gitLensBlame = true
    @AppStorage("nullwave.plugin.gitLens.history") private var gitLensHistory = true
    @AppStorage("nullwave.plugin.gitLens.compare") private var gitLensCompare = true
    @AppStorage("nullwave.plugin.gitLens.graph") private var gitLensGraph = true
    @AppStorage("nullwave.plugin.gitLens.changes") private var gitLensChanges = true

    var body: some View {
        VStack(alignment: .leading, spacing: 15) {
            PluginSettingsCard(title: "GitLens", description: "在文件与 Git 历史之间建立关联", symbol: "point.3.connected.trianglepath.dotted",
                               enabled: $gitLensEnabled, theme: theme) {
                VStack(spacing: 10) {
                    SettingsToggleRow(title: "当前行提交信息", detail: "显示所选行的提交作者和说明", value: $gitLensBlame, theme: theme).disabled(!gitLensEnabled)
                    SettingsToggleRow(title: "文件提交历史", detail: "查看文件的历史版本", value: $gitLensHistory, theme: theme).disabled(!gitLensEnabled)
                    SettingsToggleRow(title: "提交图", detail: "浏览分支与提交关系", value: $gitLensGraph, theme: theme).disabled(!gitLensEnabled)
                    SettingsToggleRow(title: "提交比较", detail: "比较两个提交之间的差异", value: $gitLensCompare, theme: theme).disabled(!gitLensEnabled)
                    SettingsToggleRow(title: "工作区改动审阅", detail: "按文件审阅当前未提交改动", value: $gitLensChanges, theme: theme).disabled(!gitLensEnabled)
                }
            }
            WeChatPluginCard(theme: theme, controller: weChatClawBot, enabled: $weChatClawBotEnabled)
        }
        .onChange(of: weChatClawBotEnabled) { weChatClawBot.setEnabled($0) }
    }
}

struct PluginSettingsCard<Actions: View, Details: View>: View {
    let title: String
    let description: String
    let symbol: String
    @Binding var enabled: Bool
    let theme: String
    let initiallyExpanded: Bool
    let actions: Actions
    let details: Details
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var expanded = false

    init(title: String, description: String, symbol: String, enabled: Binding<Bool>, theme: String,
         initiallyExpanded: Bool = false, @ViewBuilder actions: () -> Actions = { EmptyView() },
         @ViewBuilder details: () -> Details) {
        self.title = title
        self.description = description
        self.symbol = symbol
        self._enabled = enabled
        self.theme = theme
        self.initiallyExpanded = initiallyExpanded
        self.actions = actions()
        self.details = details()
        self._expanded = State(initialValue: initiallyExpanded)
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: symbol).font(.system(size: 18, weight: .medium)).foregroundStyle(OneStyle.accent(1, theme: theme))
                    .frame(width: 38, height: 38)
                    .background(OneStyle.accent(1, theme: theme).opacity(0.11), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                VStack(alignment: .leading, spacing: 4) {
                    Text(title).font(.system(size: 14, weight: .semibold))
                    Text(description).font(.system(size: 11)).foregroundStyle(OneStyle.mutedText(theme))
                }
                Spacer(minLength: 8)
                actions
                Toggle("启用 \(title)", isOn: $enabled).labelsHidden().toggleStyle(.switch).controlSize(.small)
                Button {
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { expanded.toggle() }
                } label: {
                    Image(systemName: "chevron.down")
                        .font(.system(size: 10, weight: .semibold))
                        .rotationEffect(.degrees(expanded ? 180 : 0))
                        .foregroundStyle(OneStyle.mutedText(theme))
                        .frame(width: 30, height: 30)
                        .background(OneStyle.background(theme).opacity(0.55), in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(expanded ? "收起 \(title) 设置" : "展开 \(title) 设置")
            }
            .padding(.horizontal, 18).padding(.vertical, 14)
            .onChange(of: enabled) { if $0 && initiallyExpanded { expanded = true } }
            if expanded {
                Rectangle().fill(OneStyle.edgeStroke(theme).opacity(0.55)).frame(height: 1).padding(.horizontal, 18)
                details.padding(.horizontal, 18).padding(.vertical, 14)
                    .transition(.opacity)
            }
        }
        .background(OneStyle.raisedSurface(theme).opacity(0.84), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous)
            .strokeBorder(OneStyle.edgeStroke(theme).opacity(0.72), lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

private struct TerminalTypographySettings: View {
    let theme: String
    @AppStorage(TerminalTypography.familyKey) private var family = ""
    @AppStorage(TerminalTypography.sizeKey) private var size = TerminalTypography.defaultSize
    @AppStorage(TerminalTypography.heightKey) private var height = TerminalTypography.defaultHeight
    @AppStorage(TerminalTypography.weightKey) private var weight = TerminalTypography.defaultWeight
    @AppStorage(TerminalTypography.trackingKey) private var tracking = TerminalTypography.defaultTracking
    @State private var families: [TerminalTypography.Family] = []
    @State private var picking = false
    @State private var query = ""
    @State private var advanced = false

    private var typography: TerminalTypography {
        .init(family: family, size: size, lineHeight: height, weight: weight, tracking: tracking)
    }
    private var familyLabel: String {
        if family.isEmpty { return "系统默认（等宽）" }
        return families.first { $0.id == family }?.label ?? family
    }
    private var filtered: [TerminalTypography.Family] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return needle.isEmpty ? families : families.filter {
            $0.id.localizedStandardContains(needle) || $0.label.localizedStandardContains(needle)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Text("字体").font(.system(size: 11, weight: .medium))
                Spacer()
                Button {
                    query = ""
                    families = TerminalTypography.installedFamilies()
                    picking = true
                } label: {
                    HStack(spacing: 7) { Text(verbatim: familyLabel).lineLimit(1); Image(systemName: "chevron.up.chevron.down").font(.system(size: 9)) }
                }
                .controlSize(.small).accessibilityLabel("选择字体").accessibilityValue(familyLabel)
                .popover(isPresented: $picking) { familyPicker }
            }
            HStack {
                Text("字号").font(.system(size: 11, weight: .medium))
                Spacer()
                Stepper(value: $size, in: TerminalTypography.sizeRange, step: 1) {
                    Text("\(Int(size)) pt").monospacedDigit()
                }
                .fixedSize().accessibilityLabel("终端字号").accessibilityValue("\(Int(size)) pt")
            }
            Text(verbatim: "Codex › 你好，世界\nClaude › 字 A1  中  B2")
                .font(typography.font(size: CGFloat(size)))
                .lineSpacing(typography.lineSpacing(size: CGFloat(size)))
                .tracking(typography.tracking)
                .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading).padding(14)
                .foregroundStyle(FileSyntaxPalette(theme).text)
                .background(OneStyle.background(theme), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous)
                    .strokeBorder(OneStyle.edgeStroke(theme).opacity(0.7)))
                .accessibilityLabel("字体预览").accessibilityValue("Codex 你好，世界。Claude 字 A1 中 B2")
            DisclosureGroup(isExpanded: $advanced) {
                VStack(spacing: 12) {
                    HStack {
                        Text("行高").font(.system(size: 11))
                        Spacer()
                        Stepper(value: $height, in: TerminalTypography.heightRange, step: 0.05) {
                            Text(height.formatted(.number.precision(.fractionLength(2))) + "×").monospacedDigit()
                        }.fixedSize()
                    }
                    HStack {
                        Text("字重").font(.system(size: 11))
                        Slider(value: $weight, in: TerminalTypography.weightRange, step: 0.05)
                        Text(weightLabel).font(.system(size: 10, design: .monospaced)).frame(width: 55, alignment: .trailing)
                    }
                    HStack {
                        Text("字间距").font(.system(size: 11))
                        Slider(value: $tracking, in: TerminalTypography.trackingRange, step: 0.1)
                        Text(String(format: "%+.1f", tracking)).font(.system(size: 10, design: .monospaced)).frame(width: 55, alignment: .trailing)
                    }
                    HStack {
                        Spacer()
                        Button("恢复字体默认值") {
                            family = ""
                            size = TerminalTypography.defaultSize
                            height = TerminalTypography.defaultHeight
                            weight = TerminalTypography.defaultWeight
                            tracking = TerminalTypography.defaultTracking
                        }
                        .controlSize(.small)
                    }
                }
                .padding(.top, 12)
            } label: {
                Text("高级排版").font(.system(size: 11, weight: .medium))
            }
            .tint(OneStyle.accent(1, theme: theme))
        }
    }

    private var familyPicker: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("搜索已安装字体", text: $query).textFieldStyle(.roundedBorder)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        familyRow(id: "", label: "系统默认（等宽）")
                        Divider().padding(.vertical, 3)
                    }
                    ForEach(filtered) { item in familyRow(id: item.id, label: item.label) }
                    if filtered.isEmpty { Text("没有匹配的已安装字体").font(.caption).foregroundStyle(.secondary).padding(8) }
                }
            }
        }
        .padding(12).frame(width: 300, height: 304)
    }

    private var weightLabel: String {
        switch weight {
        case ..<0.34: return "Light"
        case 0.34..<0.67: return "Regular"
        default: return "Semibold"
        }
    }

    private func familyRow(id: String, label: String) -> some View {
        Button {
            family = id
            picking = false
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "checkmark").opacity(id == family ? 1 : 0).frame(width: 14)
                Text(verbatim: label).lineLimit(1)
                Spacer()
            }
            .padding(.horizontal, 5).frame(height: 26).contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityLabel(label)
    }
}

struct SystemAppearanceReader: NSViewRepresentable {
    final class ReaderView: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            reportAppearance()
        }

        override func viewDidChangeEffectiveAppearance() {
            super.viewDidChangeEffectiveAppearance()
            reportAppearance()
        }

        private func reportAppearance() {
            let match = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua])
            ThemeAppearance.shared.updateSystemAppearance(isDark: match == .darkAqua)
        }
    }

    func makeNSView(context: Context) -> ReaderView { ReaderView(frame: CGRect(x: 0, y: 0, width: 1, height: 1)) }
    func updateNSView(_ view: ReaderView, context: Context) {}
}

// Preview state is transient. Persistent preferences change only after a click.
final class ThemeAppearance: ObservableObject {
    static let shared = ThemeAppearance()
    @Published var previewTheme: String?
    @Published private(set) var selectedTheme = UserDefaults.standard.string(forKey: "oneTheme") ?? "Obsidian"
    @Published private(set) var followsSystemAppearance = UserDefaults.standard.bool(forKey: "oneFollowSystemAppearance")
    // The app singleton can be created before NSApplication is available.
    // SystemAppearanceReader updates this as soon as a window enters its view hierarchy.
    @Published private(set) var systemIsDark = false

    var effectiveTheme: String {
        if let previewTheme { return previewTheme }
        if followsSystemAppearance {
            return OneStyle.themeForSystemAppearance(preferred: selectedTheme, isDark: systemIsDark)
        }
        return selectedTheme
    }

    func selectTheme(_ theme: String) {
        selectedTheme = theme
        setFollowsSystemAppearance(false)
    }

    func setFollowsSystemAppearance(_ follows: Bool) {
        guard followsSystemAppearance != follows else { return }
        followsSystemAppearance = follows
        UserDefaults.standard.set(follows, forKey: "oneFollowSystemAppearance")
    }

    func updateSystemAppearance(isDark: Bool) {
        guard systemIsDark != isDark else { return }
        systemIsDark = isDark
    }
}
