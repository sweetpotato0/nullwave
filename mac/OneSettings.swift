import SwiftUI
import AppKit

enum OneStyle {
    struct Scheme: Identifiable {
        let name: String
        let bg: Int
        let side: Int
        let swatches: [Int]
        var id: String { name }
    }
    static let schemes: [Scheme] = [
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
        .init(name: "纸白", bg: 0xf5f3ed, side: 0xe9e7df, swatches: [0x7765a8, 0x287f85, 0x427a42, 0xa05d27, 0xb04452]),
        .init(name: "雾蓝", bg: 0xeaf1f7, side: 0xdce7f0, swatches: [0x6556a5, 0x3974b8, 0x3c805c, 0x9a6a30, 0xb04c62]),
        .init(name: "薄荷奶油", bg: 0xeaf4ed, side: 0xdcebe1, swatches: [0x735da7, 0x287c78, 0x438044, 0x98702f, 0xb24f62]),
        .init(name: "暖沙", bg: 0xf4ede2, side: 0xe9dfd0, swatches: [0x76559b, 0x347781, 0x587640, 0xa05c26, 0xb34b50]),
    ]
    static func ink(_ rgb: Int) -> Color {
        Color(.sRGB, red: Double((rgb >> 16) & 255) / 255,
              green: Double((rgb >> 8) & 255) / 255, blue: Double(rgb & 255) / 255, opacity: 1)
    }
    private static func scheme(_ name: String) -> Scheme {
        schemes.first { $0.name == name } ?? schemes[0]
    }
    static func isLight(_ theme: String) -> Bool {
        let rgb = scheme(theme).bg
        return Double((rgb >> 16) & 255) * 0.2126 + Double((rgb >> 8) & 255) * 0.7152 + Double(rgb & 255) * 0.0722 > 160
    }
    static func fileSwatches(_ theme: String) -> [Color] { scheme(theme).swatches.map(ink) }
    static func text(_ theme: String) -> Color { ink(isLight(theme) ? 0x25352c : 0xe4eae0) }
    static func mutedText(_ theme: String) -> Color { ink(isLight(theme) ? 0x59685e : 0x91a095) }
    static func promptSurface(_ theme: String) -> Color { ink(isLight(theme) ? 0xdce8df : 0x18221a) }
    static func accent(_ index: Int, theme: String) -> Color {
        let swatches = scheme(theme).swatches
        return ink(swatches[min(max(index, 0), swatches.count - 1)])
    }
    static func background(_ theme: String) -> Color { ink(scheme(theme).bg) }
    static func sidebar(_ theme: String) -> Color { ink(scheme(theme).side) }
}

private enum SettingsCategory: String, CaseIterable, Identifiable {
    case appearance = "外观", general = "通用", plugins = "插件", agents = "Agents"
    var id: Self { self }
    var icon: String {
        switch self { case .appearance: return "paintpalette"; case .general: return "slider.horizontal.3"; case .plugins: return "puzzlepiece.extension"; case .agents: return "square.stack.3d.up" }
    }
    var caption: String {
        switch self {
        case .appearance: return "控制台配色、背景与终端字体"
        case .general: return "工作区与会话偏好"
        case .plugins: return "管理扩展功能"
        case .agents: return "启动器中的本机工具与可执行文件路径"
        }
    }
}

struct OneSettings: View {
    let onClose: () -> Void
    @ObservedObject private var appearanceState = ThemeAppearance.shared
    @AppStorage("oneTheme") private var theme = "Phosphor"
    @AppStorage("oneBackdrop") private var backdrop = "纯净深色"
    @AppStorage("oneStill") private var still = false
    @AppStorage("oneRestore") private var restore = true
    @AppStorage(AgentPermissions.preference) private var allowAllPermissions = true
    @AppStorage(MenuBarNetworkStatus.preference) private var menuBarNetwork = true
    @AppStorage("nullwave.plugin.gitLens.enabled") private var gitLensEnabled = false
    @AppStorage("nullwave.plugin.gitLens.blame") private var gitLensBlame = true
    @AppStorage("nullwave.plugin.gitLens.history") private var gitLensHistory = true
    @AppStorage("nullwave.plugin.gitLens.compare") private var gitLensCompare = true
    @AppStorage("nullwave.plugin.gitLens.graph") private var gitLensGraph = true
    @AppStorage("nullwave.plugin.gitLens.changes") private var gitLensChanges = true
    @State private var category = SettingsCategory.appearance
    @State private var previewTheme: String?
    @State private var installedTools: [WorkbenchTool: String] = [:]
    @State private var scanned = false
    @State private var checking = false
    private var subtle: Color { OneStyle.isLight(previewTheme ?? theme) ? OneStyle.ink(0x59685e) : NWInk.muted }
    private var accent: Color { OneStyle.isLight(previewTheme ?? theme) ? OneStyle.ink(0x356b32) : NWInk.green }
    private var panelFill: Color { OneStyle.isLight(previewTheme ?? theme) ? Color.black.opacity(0.035) : Color.white.opacity(0.025) }
    private var panelStroke: Color { OneStyle.isLight(previewTheme ?? theme) ? Color.black.opacity(0.10) : Color.white.opacity(0.083) }

    var body: some View {
        GeometryReader { box in
            let width = min(880, max(1, box.size.width - 28))
            VStack(spacing: 0) {
                ZStack(alignment: .trailing) {
                    HStack(spacing: 7) {
                        ForEach(SettingsCategory.allCases) { tab in
                            Button {
                                category = tab
                                if tab == .agents { detect() }
                            } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: tab == .appearance ? "sparkles" : tab.icon)
                                        .font(.system(size: 11, weight: .semibold))
                                    Text(tab.rawValue).fontWeight(category == tab ? .semibold : .regular)
                                    if tab == .agents && scanned {
                                        Text("\(installedTools.count)/\(WorkbenchTool.allCases.count)")
                                            .font(.system(size: 10, design: .monospaced)).foregroundColor(subtle)
                                    }
                                }
                                .padding(.horizontal, 13).frame(height: 34)
                            .background(category == tab ? accent.opacity(0.13) : panelFill,
                                            in: Capsule())
                                .overlay(Capsule().strokeBorder(category == tab ? accent.opacity(0.55) : panelStroke))
                                .foregroundColor(category == tab ? NWInk.text : subtle)
                                .contentShape(Capsule())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(category == tab ? .isSelected : [])
                            .help(tab.caption)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.vertical, 9)
                    Button(action: onClose) { Image(systemName: "xmark").frame(width: 26, height: 26) }
                        .buttonStyle(.plain).help("关闭设置").accessibilityLabel("关闭设置").keyboardShortcut(.cancelAction)
                        .padding(.trailing, 18)
                }
                .frame(height: 54)
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        switch category {
                        case .appearance: appearance
                        case .general: general
                        case .plugins: plugins
                        case .agents: agents
                        }
                    }
                    .padding(.horizontal, 24).padding(.vertical, 18)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                HStack(spacing: 6) {
                    Text("v" + (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.1.0"))
                        .font(.system(size: 10, design: .monospaced)).foregroundColor(accent)
                    Spacer(minLength: 0)
                    Text("⌘, 打开设置").font(.system(size: 10)).foregroundColor(subtle)
                }
                .padding(.horizontal, 24).frame(height: 30)
            }
            .font(.system(size: 12)).foregroundColor(NWInk.text)
            .background(OneStyle.background(previewTheme ?? theme))
            .clipShape(RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(panelStroke))
            .shadow(color: Color.black.opacity(0.40), radius: 24, y: 12)
            .frame(width: width, height: min(634, max(1, box.size.height - 28)))
            .position(x: box.size.width / 2, y: box.size.height / 2)
            .preferredColorScheme(OneStyle.isLight(previewTheme ?? theme) ? .light : .dark)
            .onAppear(perform: normalizeBackdrop)
            .onDisappear { appearanceState.previewTheme = nil }
        }
    }

    private func normalizeBackdrop() {
        let allowed = Set(OneBackdrop.scenes)
        if !allowed.contains(backdrop) { backdrop = "纯净深色" }
    }

    private func title(_ name: String, hint: String? = nil) -> some View {
        HStack {
            Text(name).font(.system(size: 13, weight: .semibold))
            Spacer()
            if let hint { Text(hint).font(.system(size: 10)).foregroundColor(subtle) }
        }
    }

    private func panel<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 19, content: content)
            .padding(16).frame(maxWidth: .infinity, alignment: .leading)
            .background(panelFill, in: RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(panelStroke))
    }

    private func themeCard(_ scheme: OneStyle.Scheme) -> some View {
        Button {
            theme = scheme.name
            appearanceState.selectTheme(scheme.name)
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                Canvas { canvas, size in
                    let c = scheme.swatches.map(OneStyle.ink)
                    func mark(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ color: Color) {
                        canvas.fill(Path(roundedRect: CGRect(x: x, y: y, width: width, height: 3), cornerRadius: 1.5), with: .color(color))
                    }
                    canvas.fill(Path(CGRect(x: 0, y: 0, width: 25, height: size.height)), with: .color(.black.opacity(0.2)))
                    mark(4, 5, 15, c[1]); mark(4, 12, 11, c[1].opacity(0.45)); mark(4, 18, 13, c[1].opacity(0.35))
                    mark(31, 6, 16, c[2]); mark(51, 6, 21, c[1])
                    for i in 0..<3 { canvas.fill(Path(ellipseIn: CGRect(x: 31 + i * 9, y: 30, width: 5, height: 5)), with: .color(c[(i + 1) % c.count])) }
                    mark(59, 31, 24, Color.gray)
                }.frame(height: 41)
                    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.white.opacity(0.12)))
                HStack(spacing: 2) {
                    Text(scheme.name).foregroundColor(OneStyle.ink(OneStyle.isLight(scheme.name) ? 0x26342e : 0xe4eae0)).font(.system(size: 11, weight: theme == scheme.name ? .semibold : .regular)).lineLimit(1)
                    if theme == scheme.name { Image(systemName: "checkmark").font(.system(size: 9)).foregroundColor(OneStyle.isLight(scheme.name) ? OneStyle.ink(0x356b32) : NWInk.green) }
                }
            }.padding(8).frame(maxWidth: .infinity, minHeight: 84, alignment: .leading)
                .background(OneStyle.ink(scheme.bg), in: RoundedRectangle(cornerRadius: 4))
                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(theme == scheme.name || previewTheme == scheme.name ? accent : .white.opacity(0.09)))
        }.buttonStyle(.plain).onHover { inside in
            if inside {
                previewTheme = scheme.name
                appearanceState.previewTheme = scheme.name
            } else if previewTheme == scheme.name {
                previewTheme = nil
                appearanceState.previewTheme = nil
            }
        }
    }

    private var appearance: some View {
        Group {
            panel {
                title("全局主题", hint: "悬停预览所有窗口 · 点击锁定")
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 119, maximum: 138), spacing: 8, alignment: .leading)], alignment: .leading, spacing: 8) {
                    ForEach(OneStyle.schemes) { themeCard($0) }
                }
            }
            panel {
                HStack {
                    Text("窗口背景").fontWeight(.semibold)
                    Spacer()
                    Button("无动态背景 (0 fps)") { backdrop = "纯净深色" }.controlSize(.small)
                }
                let options = [("星轨回廊", "star.leadinghalf.filled", "同心星轨 · 缓慢旋转", OneStyle.ink(0x91b8ff)),
                               ("潮汐流线", "water.waves", "多层流线 · 柔和呼吸", OneStyle.ink(0x63d8dc)),
                               ("轨道环", "circle.dashed.inset.filled", "轨道环带 · 节点运动", OneStyle.ink(0x82d9f1)),
                               ("霓虹地平线", "sun.horizon", "透视网格 · 落日霓虹", OneStyle.ink(0xe77bdb)),
                               ("流星跃迁", "sparkles", "放射星流 · 深空穿梭", OneStyle.ink(0x75baff)),
                               ("全息花瓣", "camera.macro", "旋转曲线 · 幻彩光环", OneStyle.ink(0xbb8aff))]
                LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                    ForEach(options, id: \.0) { name, icon, detail, tint in
                        Button { backdrop = name } label: {
                            VStack(alignment: .leading, spacing: 5) {
                                HStack {
                                    Image(systemName: icon).foregroundColor(tint)
                                    Spacer()
                                    if backdrop == name { Text("已启用").font(.system(size: 9)).foregroundColor(accent).padding(.horizontal, 4).padding(.vertical, 2).background(accent.opacity(0.14), in: Capsule()) }
                                }
                                Text(name).fontWeight(.semibold)
                    Text(detail).font(.system(size: 10)).foregroundColor(subtle).lineLimit(1)
                            }.padding(10).frame(maxWidth: .infinity, minHeight: 72, alignment: .leading)
                                .background(OneStyle.isLight(previewTheme ?? theme) ? Color.black.opacity(0.035) : tint.opacity(0.065), in: RoundedRectangle(cornerRadius: 4))
                                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(backdrop == name ? accent : panelStroke))
                        }.buttonStyle(.plain)
                    }
                }
                Divider()
                HStack {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("静态省电 (0 fps)")
                        Text("保留静态氛围画面；窗口遮挡时自动休眠").font(.system(size: 10)).foregroundColor(subtle)
                    }
                    Spacer()
                    Toggle("静态省电", isOn: $still).labelsHidden().toggleStyle(.switch).controlSize(.small)
                }
            }
            panel { AppearanceTypography(theme: previewTheme ?? theme) }
        }
    }

    private var general: some View {
        VStack(alignment: .leading, spacing: 12) {
            title("会话恢复")
            Divider()
            HStack {
                VStack(alignment: .leading, spacing: 5) {
                    Text("启动时恢复工作区").fontWeight(.medium)
                    Text("恢复项目、会话和终端标签。可在终端标签中重新启动进程。").font(.system(size: 11)).foregroundColor(subtle)
                }
                Spacer()
                Toggle("启动时恢复工作区", isOn: $restore).labelsHidden().toggleStyle(.switch).controlSize(.small)
            }
            title("菜单栏").padding(.top, 8)
            Divider()
            Toggle("在 macOS 菜单栏显示 CPU、内存和网速", isOn: $menuBarNetwork)
                .toggleStyle(.switch).controlSize(.small)
                .accessibilityIdentifier("menu-bar-network-setting")
        }
    }

    private var plugins: some View {
        VStack(alignment: .leading, spacing: 12) {
            title("插件")
            panel {
                HStack {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("GitLens").font(.system(size: 14, weight: .semibold))
                        Text("查看行提交归属、文件历史与提交比较").font(.system(size: 11)).foregroundColor(subtle)
                    }
                    Spacer()
                    Toggle("启用 GitLens", isOn: $gitLensEnabled).labelsHidden().toggleStyle(.switch).controlSize(.small)
                }
                Divider()
                Toggle("当前行提交信息", isOn: $gitLensBlame).disabled(!gitLensEnabled)
                Toggle("文件提交历史", isOn: $gitLensHistory).disabled(!gitLensEnabled)
                Toggle("提交图", isOn: $gitLensGraph).disabled(!gitLensEnabled)
                Toggle("提交比较", isOn: $gitLensCompare).disabled(!gitLensEnabled)
                Toggle("工作区改动审阅", isOn: $gitLensChanges).disabled(!gitLensEnabled)
            }
        }
    }

    private var agents: some View {
        VStack(alignment: .leading, spacing: 11) {
            Toggle("默认权限：全部允许", isOn: $allowAllPermissions)
                .toggleStyle(.switch).controlSize(.small)
            Text("允许 Agent 执行命令、修改和删除文件及访问网络。Codex 工作台下一轮生效，其他 CLI 下次启动生效；关闭后使用工具默认权限。")
                .font(.system(size: 11)).foregroundColor(subtle)
            HStack {
                title("本地 Agent 与 Shell")
                Button(action: detect) { Label("重新检测", systemImage: "arrow.clockwise") }
                    .disabled(checking).controlSize(.small)
            }
            ForEach(OneAgentWheel.tools) { tool in
                let path = installedTools[tool]
                HStack(spacing: 12) {
                    OneToolGlyph(tool: tool, size: 23)
                        .frame(width: 38, height: 38)
                        .background(.white.opacity(0.04), in: RoundedRectangle(cornerRadius: 4))
                    VStack(alignment: .leading, spacing: 5) {
                        Text(tool.title).font(.system(size: 14, weight: .semibold))
                        if let path {
                            Text(verbatim: path).font(.system(size: 11, design: .monospaced)).lineLimit(2)
                                .foregroundColor(subtle).textSelection(.enabled)
                        } else if scanned {
                            Text("可通过 " + tool.configurationVariable + " 指定路径")
                                .font(.system(size: 11)).foregroundColor(subtle).textSelection(.enabled)
                        }
                    }
                    Spacer(minLength: 2)
                    HStack(spacing: 5) {
                        Circle().fill(!scanned ? Color.yellow : path == nil ? Color.orange : Color.green)
                            .frame(width: 6, height: 6)
                        Text(!scanned ? "检测中…" : path == nil ? "未检测到" : "已安装")
                            .font(.system(size: 11)).foregroundColor(subtle)
                    }
                }.padding(11)
                    .background(.white.opacity(0.024), in: RoundedRectangle(cornerRadius: 4))
                    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.white.opacity(0.085)))
            }
        }
    }

    private func detect() {
        guard !checking else { return }
        checking = true
        Task {
            let paths = await Task.detached(priority: .utility) {
                Dictionary(uniqueKeysWithValues: WorkbenchTool.allCases.compactMap { tool in
                    tool.executableURL.map { (tool, $0.path) }
                })
            }.value
            installedTools = paths
            scanned = true
            checking = false
        }
    }
}

struct AppearanceTypography: View {
    let theme: String
    @AppStorage(TerminalTypography.familyKey) private var family = ""
    @AppStorage(TerminalTypography.sizeKey) private var size = TerminalTypography.defaultSize
    @AppStorage(TerminalTypography.heightKey) private var height = TerminalTypography.defaultHeight
    @AppStorage(TerminalTypography.weightKey) private var weight = TerminalTypography.defaultWeight
    @AppStorage(TerminalTypography.trackingKey) private var tracking = TerminalTypography.defaultTracking
    @AppStorage("nullwave.fileWordWrap") private var wordWrap = true
    @AppStorage("nullwave.editorTabSize") private var tabSize = 4
    @State private var families: [TerminalTypography.Family] = []
    @State private var picking = false
    @State private var query = ""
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
                Text("终端字体").font(.system(size: 13, weight: .semibold))
                Spacer()
                Button("恢复默认") {
                    family = ""
                    size = TerminalTypography.defaultSize
                    height = TerminalTypography.defaultHeight
                    weight = TerminalTypography.defaultWeight
                    tracking = TerminalTypography.defaultTracking
                    wordWrap = true
                    tabSize = 4
                }.controlSize(.small)
            }
            HStack {
                Text("字体")
                Spacer()
                Button {
                    query = ""
                    families = TerminalTypography.installedFamilies()
                    picking = true
                } label: {
                    HStack { Text(verbatim: familyLabel).lineLimit(1); Image(systemName: "chevron.up.chevron.down") }
                }.controlSize(.small).accessibilityLabel("选择字体").accessibilityValue(familyLabel)
                    .popover(isPresented: $picking) { familyPicker }
            }
            HStack {
                Text("终端字号")
                Spacer()
                Stepper(value: Binding(get: { Double(typography.pointSize) }, set: { size = $0 }),
                        in: TerminalTypography.sizeRange, step: 1) {
                    Text("\(Int(typography.pointSize)) pt").monospacedDigit()
                }.fixedSize().accessibilityLabel("终端字号").accessibilityValue("\(Int(typography.pointSize)) pt")
            }
            HStack {
                Text("行高 · Line Height")
                Spacer()
                Stepper(value: Binding(get: { typography.heightMultiplier }, set: { height = ($0 * 20).rounded() / 20 }),
                        in: TerminalTypography.heightRange, step: 0.05) {
                    Text(typography.heightMultiplier.formatted(.number.precision(.fractionLength(2))) + "×").monospacedDigit()
                }.fixedSize().accessibilityLabel("行高").accessibilityValue(typography.heightMultiplier.formatted())
            }
            HStack {
                Text("字重")
                Spacer()
                Slider(value: $weight, in: TerminalTypography.weightRange, step: 0.05)
                    .frame(width: 132)
                Text(weightLabel).font(.system(size: 11, design: .monospaced)).frame(width: 48, alignment: .trailing)
            }
            HStack {
                Text("字间距")
                Spacer()
                Slider(value: $tracking, in: TerminalTypography.trackingRange, step: 0.1)
                    .frame(width: 132)
                Text(String(format: "%+.1f", tracking)).font(.system(size: 11, design: .monospaced))
                    .frame(width: 48, alignment: .trailing)
            }
            Divider()
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("文件自动换行")
                    Text("在文件预览和编辑器中按窗口宽度折行").font(.system(size: 10)).foregroundStyle(NWInk.muted)
                }
                Spacer()
                Toggle("文件自动换行", isOn: $wordWrap).labelsHidden().toggleStyle(.switch).controlSize(.small)
            }
            HStack {
                Text("编辑器缩进")
                Spacer()
                Picker("编辑器缩进", selection: $tabSize) {
                    Text("2 空格").tag(2)
                    Text("4 空格").tag(4)
                    Text("8 空格").tag(8)
                }.labelsHidden().pickerStyle(.menu).frame(width: 92)
            }
            Text(verbatim: "Codex › 你好，世界\nClaude › 字 A1  中  B2")
                .font(typography.font(size: typography.pointSize))
                .lineSpacing(typography.lineSpacing(size: typography.pointSize))
                .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading).padding(12)
                .foregroundStyle(FileSyntaxPalette(theme).text)
                .background(OneStyle.background(theme), in: RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(.white.opacity(0.12)))
                .accessibilityLabel("字体预览").accessibilityValue("Codex 你好，世界。Claude 字 A1 中 B2")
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
                    if filtered.isEmpty {
                        Text("没有匹配的已安装字体").font(.caption).foregroundStyle(.secondary).padding(8)
                    }
                }
            }
        }.padding(12).frame(width: 300, height: 304)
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
            }.padding(.horizontal, 5).frame(height: 25).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel(label)
    }
}

// One transient preview is shared by every window; saved preferences change only on click.
final class ThemeAppearance: ObservableObject {
    static let shared = ThemeAppearance()
    @Published var previewTheme: String?
    @Published private(set) var selectedTheme = UserDefaults.standard.string(forKey: "oneTheme") ?? "Phosphor"
    var effectiveTheme: String { previewTheme ?? selectedTheme }
    func selectTheme(_ theme: String) { selectedTheme = theme }
}
