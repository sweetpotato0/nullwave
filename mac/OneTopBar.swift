import SwiftUI

struct OneTopBar: View {
    let sidebar: Bool
    let run: (Action) -> Void

    var body: some View {
        GeometryReader { proxy in
            let compact = proxy.size.width < 1140
            let narrow = proxy.size.width < 910
            HStack(spacing: narrow ? 5 : compact ? 10 : 18) {
                HStack(spacing: 6) {
                    NullwaveMark().frame(width: 30, height: 30)
                    if !compact {
                        Text("NULLWAVE").font(.system(size: 17, weight: .heavy)).italic()
                            .tracking(1.05).foregroundStyle(NWInk.text)
                    }
                }.fixedSize().accessibilityElement(children: .ignore).accessibilityLabel("Nullwave")

                HStack(spacing: compact ? 3 : 6) {
                    launch(.launcher, title: "新会话", symbol: "plus.circle.fill", tint: NWInk.green, primary: true, dense: narrow)
                    launch(.new, title: "Codex", symbol: "command", tint: NWInk.green, dense: narrow)
                    launch(.newClaude, title: compact ? "Claude" : "Claude Code", symbol: "sun.max.fill", tint: NWInk.amber, dense: narrow)
                    launch(.newShell, title: "Shell", symbol: "terminal", tint: OneStyle.ink(0x8de8d5), dense: narrow)
                    launch(.codexCLI, title: "Codex CLI", symbol: "chevron.left.forwardslash.chevron.right", tint: OneStyle.ink(0xb9b7ff), dense: narrow)
                }.fixedSize(horizontal: true, vertical: false)

                Spacer(minLength: 0)

                HStack(spacing: compact ? 2 : 6) {
                    utility(.palette, symbol: "command", text: compact ? nil : "命令")
                    utility(.sidebar, symbol: "sidebar.left", active: sidebar)
                    utility(.settings, symbol: "slider.horizontal.3")
                }.fixedSize(horizontal: true, vertical: false)
            }
            .padding(.leading, 77).padding(.trailing, compact ? 8 : 15)
            .frame(width: proxy.size.width, height: proxy.size.height, alignment: .leading)
        }
        .frame(height: 49)
        .background(LinearGradient(colors: [NWInk.raised, NWInk.panel, NWInk.base], startPoint: .topLeading, endPoint: .bottomTrailing))
        .overlay(alignment: .bottom) { NWInk.edge.frame(height: 1) }
    }

    private func launch(_ action: Action, title: String, symbol: String, tint: Color, primary: Bool = false, dense: Bool = false) -> some View {
        Button { run(action) } label: {
            HStack(spacing: dense ? 4 : 6) {
                if primary || !dense {
                    Image(systemName: symbol).font(.system(size: 12, weight: .bold))
                        .foregroundStyle(primary ? NWInk.base : tint)
                }
                Text(title).font(.system(size: 12, weight: .semibold)).lineLimit(1)
                StationKeycap(text: action.shortcut, onAccent: primary)
            }
            .padding(.horizontal, dense ? 5 : 8).frame(height: 30).contentShape(Rectangle())
        }
        .buttonStyle(TopControlStyle(tint: tint, primary: primary))
        .accessibilityLabel(action.title).accessibilityHint(action.shortcut)
        .help(action.title + "  " + action.shortcut)
    }

    private func utility(_ action: Action, symbol: String, text: String? = nil, active: Bool = false) -> some View {
        Button { run(action) } label: {
            HStack(spacing: 5) {
                Image(systemName: symbol).font(.system(size: 13, weight: .medium))
                    .foregroundStyle(active ? NWInk.green : NWInk.text)
                if let text { Text(text).font(.system(size: 11, weight: .medium)) }
                StationKeycap(text: action.shortcut)
            }.padding(.horizontal, 4).frame(height: 30).contentShape(Rectangle())
        }
        .buttonStyle(TopControlStyle(tint: NWInk.green, utility: true))
        .accessibilityLabel(action.title).accessibilityHint(action.shortcut)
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
                        in: RoundedRectangle(cornerRadius: 3))
            .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(ink.opacity(0.28)))
    }
}

private struct TopControlStyle: ButtonStyle {
    var tint: Color
    var primary = false
    var utility = false

    func makeBody(configuration: Configuration) -> some View {
        Surface(label: configuration.label, tint: tint, primary: primary, utility: utility, pressed: configuration.isPressed)
    }

    private struct Surface: View {
        let label: ButtonStyleConfiguration.Label
        let tint: Color
        let primary: Bool
        let utility: Bool
        let pressed: Bool
        @State private var hover = false
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @AppStorage("oneStill") private var still = false

        var body: some View {
            let background: Color = primary ? tint : tint.opacity(pressed ? 0.21 : hover ? 0.13 : utility ? 0 : 0.045)
            label
                .foregroundStyle(primary ? NWInk.base : NWInk.text)
                .background(background, in: RoundedRectangle(cornerRadius: 5))
                .overlay(RoundedRectangle(cornerRadius: 5)
                    .strokeBorder(tint.opacity(hover || pressed ? 0.65 : primary || utility ? 0 : 0.21)))
                .overlay(alignment: .bottom) {
                    if hover || pressed {
                        Capsule().fill(LinearGradient(colors: [.clear, primary ? NWInk.base : tint, .clear],
                                                      startPoint: .leading, endPoint: .trailing))
                            .frame(height: 2).padding(.horizontal, 5).allowsHitTesting(false)
                    }
                }
                .shadow(color: tint.opacity(hover && !utility ? 0.29 : 0), radius: 5)
                .brightness(pressed ? -0.11 : 0)
                .scaleEffect(pressed && !reduceMotion && !still ? 0.96 : 1)
                .animation(reduceMotion || still ? nil : .easeOut(duration: 0.14), value: hover)
                .animation(reduceMotion || still ? nil : .easeOut(duration: 0.09), value: pressed)
                .onHover { hover = $0 }
        }
    }
}
