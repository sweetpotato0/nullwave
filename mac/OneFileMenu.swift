import SwiftUI

enum FileTreeAction: String, Identifiable {
    case quickLook = "快速预览", browse = "以此目录为浏览根", reference = "将路径插入终端", format = "格式化文件"
    case copyName = "复制名称", copyRelative = "复制项目相对路径", copyAbsolute = "复制路径"
    case reveal = "在 Finder 中显示", open = "用默认应用打开", independentWindow = "独立窗口打开"
    var id: Self { self }

    static func actions(for entry: FileEntry, readOnly: Bool = false) -> [Self] {
        let directory = entry.directory
        var actions: [Self] = [directory ? .browse : .quickLook]
        if !readOnly && ((entry.regular && !FileImagePreview.supports(entry.path)) || FileImagePreview.isSVG(entry.path)) {
            actions.append(.format)
        }
        if !readOnly { actions.append(.reference) }
        actions += [.copyName, .copyRelative, .copyAbsolute, .reveal]
        if !directory, !readOnly { actions.append(.independentWindow) }
        if !directory, !readOnly { actions.append(.open) }
        return actions
    }

    var icon: String {
        switch self {
        case .quickLook: return "doc.text"
        case .browse: return "folder"
        case .reference: return "terminal"
        case .format: return "wand.and.stars"
        case .copyName, .copyRelative, .copyAbsolute: return "square.on.square"
        case .reveal: return "folder"
        case .open: return "arrow.up.forward.square"
        case .independentWindow: return "macwindow"
        }
    }
}

struct OneFileMenu: View {
    let point: CGPoint
    let entry: FileEntry
    let theme: String
    var readOnly = false
    let choose: (FileTreeAction) -> Void
    let close: () -> Void
    @Environment(\.isEnabled) private var enabled
    @State private var selected: FileTreeAction?
    private var items: [FileTreeAction] { FileTreeAction.actions(for: entry, readOnly: readOnly) }
    private var palette: FileSyntaxPalette { FileSyntaxPalette(theme) }

    var body: some View {
        GeometryReader { box in
            let width = min(216, box.size.width - 8)
            let height = 8 + CGFloat(items.count) * 33.5
            ZStack(alignment: .topLeading) {
                Color.black.opacity(0.001).onTapGesture(perform: close)
                    .oneSecondaryAction("关闭菜单", in: "fileBrowser") { _ in close() }
                    .accessibilityHidden(true)
                menu.frame(width: width)
                    .background {
                        RoundedRectangle(cornerRadius: 9).fill(OneStyle.sidebar(theme).opacity(0.97)).brightness(-0.011)
                    }
                    .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(palette.muted.opacity(0.24)))
                    .shadow(color: .black.opacity(0.24), radius: 9, y: 3)
                    .offset(x: max(4, min(point.x, box.size.width - width - 4)),
                            y: max(4, min(point.y, box.size.height - height - 4)))
            }
        }
        .background(WindowMenuKeyboard { key in
            guard enabled else { return false }
            switch key {
            case 53: close()
            case 36, 76: choose(selected ?? items[0])
            case 125, 126, 48:
                let forward = key == 125 || (key == 48 && !NSEvent.modifierFlags.contains(.shift))
                if let selected, let index = items.firstIndex(of: selected) {
                    self.selected = items[(index + (forward ? 1 : items.count - 1)) % items.count]
                } else { self.selected = forward ? items.first : items.last }
            default: return false
            }
            return true
        })
    }

    private var menu: some View {
        VStack(spacing: 0) {
            ForEach(items) { action in
                Button { choose(action) } label: { label(for: action) }
                    .buttonStyle(.plain).onHover { over in
                        if over { selected = action } else if selected == action { selected = nil }
                    }
            }
        }.padding(4).foregroundColor(palette.text)
    }

    private func label(for action: FileTreeAction) -> some View {
        HStack(spacing: 9) {
            Image(systemName: action.icon).font(.system(size: 11, weight: .medium))
                .foregroundColor(palette.muted).frame(width: 13)
            Text(action.rawValue).font(.system(size: 13)).lineLimit(1)
            Spacer()
        }.padding(.horizontal, 10).frame(height: 33.5)
            .contentShape(Rectangle())
            .background(selected == action ? palette.blue.opacity(0.15) : .clear, in: RoundedRectangle(cornerRadius: 5))
    }

}
