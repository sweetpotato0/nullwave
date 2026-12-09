import SwiftUI

struct OneTopBar: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    let branch: String?
    let page: OnePage
    @ObservedObject var telemetry: OneTelemetry
    let onOpen: () -> Void
    let onSidebar: () -> Void
    let onPrompts: () -> Void
    let onDashboard: () -> Void
    let onHandoff: () -> Void
    @AppStorage("oneTheme") private var theme = "Catppuccin Mocha"

    init(shelf: ProjectShelf, workspace: Workspace, branch: String?, page: OnePage, telemetry: OneTelemetry,
         onOpen: @escaping () -> Void, onSidebar: @escaping () -> Void, onPrompts: @escaping () -> Void,
         onDashboard: @escaping () -> Void, onHandoff: @escaping () -> Void) {
        self.shelf = shelf
        self.workspace = workspace
        self.branch = branch
        self.page = page
        self.telemetry = telemetry
        self.onOpen = onOpen
        self.onSidebar = onSidebar
        self.onPrompts = onPrompts
        self.onDashboard = onDashboard
        self.onHandoff = onHandoff
    }

    private let green = Color(red: 0.65, green: 0.86, blue: 0.64)
    private let rose = Color(red: 0.93, green: 0.58, blue: 0.68)
    private let blue = Color(red: 0.54, green: 0.71, blue: 0.98)
    private let amber = Color(red: 0.98, green: 0.82, blue: 0.56)
    private let mute = Color(red: 0.56, green: 0.57, blue: 0.67)
    private let light = Color(red: 0.82, green: 0.83, blue: 0.91)

    var body: some View {
        GeometryReader { geometry in
            let width = max(0, geometry.size.width - 20)
            let centerWidth = min(width * 0.39, 360)
            let sideWidth = max(0, (width - centerWidth) / 2)
            ZStack {
                Color.clear
                HStack(spacing: 0) {
                    left(width).frame(maxWidth: sideWidth, alignment: .leading)
                    Spacer(minLength: 0)
                    right(width).fixedSize(horizontal: true, vertical: false)
                }
                center(width).frame(maxWidth: centerWidth)
            }
            .padding(.horizontal, 10)
            .frame(height: 39)
        }
        .frame(height: 40)
        .foregroundColor(light)
        .background(OneStyle.background(theme).opacity(0.73))
        .overlay(alignment: .bottom) { Rectangle().fill(.white.opacity(0.075)).frame(height: 1) }
    }

    private func left(_ width: CGFloat) -> some View {
        HStack(spacing: width >= 750 ? 9 : 6) {
            Button(action: onOpen) {
                ZStack(alignment: .bottomTrailing) {
                    Image(systemName: "display").font(.system(size: 14, weight: .semibold))
                    Image(systemName: "person.fill").font(.system(size: 8, weight: .bold))
                        .background(Circle().fill(Color(red: 0.42, green: 0.41, blue: 0.91))).offset(x: 2, y: -1)
                }
                .foregroundColor(.white)
                .frame(width: width > 820 ? 65 : 42, height: 22)
                .background(LinearGradient(colors: [Color(red: 0.40, green: 0.38, blue: 0.88),
                                                    Color(red: 0.47, green: 0.44, blue: 0.98)],
                                           startPoint: .topLeading, endPoint: .bottomTrailing), in: Capsule())
                .overlay(Capsule().strokeBorder(.white.opacity(0.17), lineWidth: 0.7))
            }.buttonStyle(.plain).accessibilityLabel("打开项目").help("打开项目文件夹")
            Button(action: onSidebar) {
                Image(systemName: "sidebar.left").font(.system(size: 14, weight: .medium))
                    .frame(width: 20, height: 24).contentShape(Rectangle())
            }.buttonStyle(.plain).accessibilityLabel("显示或隐藏侧栏").help("显示或隐藏侧栏")
            if width >= 620 {
                Group {
                    switch page {
                    case .dashboard: Text("Dashboard").foregroundColor(light)
                    default:
                        if let project = workspace.projectURL {
                            Text(verbatim: "[" + project.lastPathComponent + "]")
                                .foregroundColor(green).truncationMode(.middle).help(project.path)
                        }
                    }
                }
                .font(.system(size: 13, weight: .semibold)).lineLimit(1)
                .padding(.leading, width >= 900 ? 10 : 2)
                if let branch, width >= 860, page != .dashboard {
                    HStack(spacing: 4) {
                        Image(systemName: "point.topleft.down.to.point.bottomright.curvepath")
                            .font(.system(size: 10, weight: .medium))
                        Text(branch).lineLimit(1).truncationMode(.middle)
                    }.font(.system(size: 12, weight: .medium)).foregroundColor(rose)
                }
            }
        }
    }

    @ViewBuilder private func center(_ width: CGFloat) -> some View {
        if page == .matrix {
            let slots = shelf.projects.flatMap(\.slots)
            let waiting = slots.filter { $0.phase == .waiting }.count
            let running = slots.filter { $0.phase == .running }.count
            HStack(spacing: 6) {
                Circle().fill(waiting > 0 ? amber : blue).frame(width: 5, height: 5)
                Text(waiting > 0 ? "\(waiting) Waiting" : "\(running) Running").lineLimit(1)
            }.font(.system(size: 11, weight: .medium)).foregroundColor(light)
                .padding(.horizontal, 8).frame(height: 21)
                .background(Capsule().fill(.white.opacity(0.045)))
                .overlay(Capsule().strokeBorder(.white.opacity(0.095), lineWidth: 0.7))
        } else if page != .dashboard, let slot = workspace.selectedSlot {
            if slot.tool == .codex {
                OneUsageBadge(session: slot.session, onDashboard: onDashboard, onPrompts: onPrompts, onHandoff: onHandoff)
                    .id(slot.id)
            } else {
                HStack(spacing: 6) {
                    OneToolGlyph(tool: slot.tool, size: 15)
                    Text(slot.tool.title).font(.system(size: 13, weight: .semibold))
                    Text(slot.claude?.statusText ?? slot.terminal?.statusText ?? "").font(.system(size: 11))
                }.foregroundColor(light).padding(.horizontal, 10).frame(height: 27)
                    .background(Capsule().fill(.white.opacity(0.05)))
                    .overlay(Capsule().strokeBorder(.white.opacity(0.11)))
            }
        }
    }

    private func right(_ width: CGFloat) -> some View {
        HStack(spacing: width >= 790 ? 7 : 4) {
            if width >= 550 {
                if width >= 710 { metricName("CPU") }
                if let cpu = telemetry.cpu {
                    Text("\(cpu)%").font(.system(size: 12, weight: .bold, design: .monospaced))
                        .foregroundColor(cpu >= 85 ? rose : (cpu >= 60 ? amber : blue)).fixedSize()
                        .help("系统 CPU 使用率")
                } else {
                    Text("—").font(.caption).foregroundColor(mute).help("等待 CPU 采样")
                }
                if width >= 650 {
                    HistorySparkline(samples: telemetry.samples, tint: (telemetry.cpu ?? 0) >= 60 ? amber : blue)
                        .frame(width: width >= 900 ? 24 : 18, height: 11)
                        .accessibilityHidden(true)
                }
                if width >= 685 {
                    Text("·").foregroundColor(mute)
                    metricName("MEM")
                    Text(telemetry.memoryGiB.map { String(format: "%.1fG", $0) } ?? "—")
                        .font(.system(size: 12, weight: .medium, design: .monospaced))
                        .foregroundColor(Color(red: 0.79, green: 0.66, blue: 0.94)).fixedSize()
                        .help("系统内存用量（GiB）")
                }
                Rectangle().fill(.white.opacity(0.12)).frame(width: 1, height: 14)
                    .padding(.horizontal, width >= 900 ? 7 : 1)
            }
            Button(action: onPrompts) {
                ZStack(alignment: .topTrailing) {
                    Image(systemName: "clock.arrow.circlepath").font(.system(size: 14, weight: .medium))
                        .frame(width: 24, height: 26)
                    let count = workspace.selectedSlot?.promptMessages.count ?? 0
                    if count > 0 {
                        Text(count < 100 ? String(count) : "99+").font(.system(size: 8, weight: .semibold))
                            .padding(.horizontal, 3).frame(minWidth: 10, minHeight: 10)
                            .foregroundColor(light).background(mute.opacity(0.42), in: Capsule())
                            .offset(x: 3)
                    }
                }.foregroundColor(mute)
            }.buttonStyle(.plain).accessibilityLabel("提示词足迹").help("查看当前会话的提示词足迹")
                .disabled(workspace.selectedID == nil)
        }
    }

    private func metricName(_ name: String) -> some View {
        Text(name).font(.system(size: 10, weight: .semibold)).foregroundColor(mute)
    }


}

private struct HistorySparkline: View {
    let samples: [Double]
    let tint: Color
    var body: some View {
        Canvas { context, size in
            let values = samples.suffix(20)
            guard !values.isEmpty else { return }
            let points = values.enumerated().map { index, sample in
                CGPoint(x: size.width * CGFloat(20 - values.count + index) / 19,
                        y: 1 + (size.height - 2) * (1 - min(1, max(0, sample))))
            }
            var path = Path()
            path.addLines(points)
            if let first = points.first, let last = points.last {
                var area = path
                area.addLine(to: CGPoint(x: last.x, y: size.height))
                area.addLine(to: CGPoint(x: first.x, y: size.height))
                area.closeSubpath()
                context.fill(area, with: .color(tint.opacity(0.15)))
            }
            context.stroke(path, with: .color(tint), style: StrokeStyle(lineWidth: 1.15, lineJoin: .round))
        }
    }
}

