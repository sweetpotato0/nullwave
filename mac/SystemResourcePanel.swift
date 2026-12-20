import SwiftUI

enum NetworkRateFormat {
    /// Network counters measure bytes per second. Use decimal SI units throughout.
    static func string(_ bytesPerSecond: Double?, compact: Bool = false) -> String {
        guard var rate = bytesPerSecond, rate.isFinite, rate >= 0 else { return "—" }
        let prefixes = ["", "K", "M", "G", "T", "P"]
        var index = 0
        while index < prefixes.count - 1, rate >= (index == 0 ? 999.5 : 999.95) {
            rate /= 1_000
            index += 1
        }
        let unit = prefixes[index] + (compact && index > 0 ? "/s" : "B/s")
        return String(format: index == 0 ? "%.0f" : "%.1f", rate) + " " + unit
    }
}

struct SystemResourcePanel: View {
    @ObservedObject var telemetry: OneTelemetry
    let rankings: ResourceProcessRankings?
    let hardware: HardwareResourceReading?
    @State private var sort = ProcessOrder.cpu

    private enum ProcessOrder { case cpu, memory }

    var body: some View {
        let latest = telemetry.history.last
        let rows = sort == .cpu ? rankings?.byCPU : rankings?.byMemory
        let waitingForCPU = sort == .cpu && rows?.isEmpty == false && rows?.first?.cpuPercent == nil
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text("本机资源").font(.system(size: 15, weight: .bold))
                Spacer(minLength: 4)
                network("上传", symbol: "arrow.up", rate: latest?.uploadBytesPerSecond, id: "upload")
                network("下载", symbol: "arrow.down", rate: latest?.downloadBytesPerSecond, id: "download")
            }
            .padding(.horizontal, 16).frame(height: 42).background(CardInk.raised.opacity(0.52))
            separator
            HStack(spacing: 10) {
                metric("CPU", value: latest?.cpuFraction.map { percent($0 * 100) } ?? "—",
                       detail: "最近 60 秒", tint: CardInk.blue, id: "cpu", reading: { $0.cpuFraction })
                metric("内存", value: latest?.memoryUsedBytes.map { memory($0) } ?? "—",
                       detail: latest.map { "共 " + memory($0.memoryTotalBytes) } ?? "",
                       tint: CardInk.pink, id: "memory") { reading in
                    guard let used = reading.memoryUsedBytes, reading.memoryTotalBytes > 0 else { return nil }
                    return Double(used) / Double(reading.memoryTotalBytes)
                }
            }.padding(.horizontal, 14).padding(.vertical, 10)

            HardwareReadingsStrip(reading: hardware)
                .padding(.horizontal, 15).padding(.bottom, 5)

            HStack {
                Text("进程 Top 10").font(.system(size: 12, weight: .semibold))
                Spacer()
                if let restricted = rankings?.restrictedCount, restricted > 0 {
                    Label("仅含可读进程", systemImage: "lock")
                        .font(.system(size: 10)).foregroundStyle(CardInk.muted)
                        .help("系统限制读取 \(restricted) 个进程的资源数据")
                }
            }.padding(.horizontal, 17).frame(height: 23)

            HStack(spacing: 9) {
                Text("软件 / 进程").frame(maxWidth: .infinity, alignment: .leading)
                Text("PID").frame(width: 45, alignment: .trailing)
                sortHeader(.cpu, title: "CPU", width: 58)
                sortHeader(.memory, title: "内存", width: 71)
            }
            .font(.system(size: 10, weight: .medium)).foregroundStyle(CardInk.muted)
            .padding(.horizontal, 17).frame(height: 25)
            .background(CardInk.raised.opacity(0.48))

            VStack(spacing: 0) {
                if let rows, !rows.isEmpty, !waitingForCPU {
                    ForEach(rows.prefix(10), id: \.pid) { process in
                        processRow(process)
                    }
                } else {
                    let message = waitingForCPU ? "正在测量进程 CPU…" : (rankings == nil ? "正在读取进程…" : "暂时没有可读取的进程")
                    Text(message)
                        .font(.system(size: 12)).foregroundStyle(CardInk.muted).padding(.top, 14)
                }
                Spacer(minLength: 0)
            }.frame(height: 222)
        }
        .frame(width: 430)
        .foregroundStyle(CardInk.body)
        .background(CardInk.surface)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(CardInk.edge.opacity(0.72)))
        .shadow(color: .black.opacity(0.25), radius: 10, y: 5)
        .preferredColorScheme(.dark)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("system-resource-details")
    }

    private var separator: some View { Rectangle().fill(CardInk.edge.opacity(0.45)).frame(height: 1) }

    private func network(_ title: String, symbol: String, rate: Double?, id: String) -> some View {
        let value = NetworkRateFormat.string(rate)
        return HStack(spacing: 3) {
            Image(systemName: symbol)
            Text(verbatim: value)
        }
        .lineLimit(1).fixedSize().font(.system(size: 11, weight: .medium, design: .monospaced))
        .foregroundStyle(CardInk.muted)
        .help("整机" + title + "速度")
        .accessibilityElement(children: .ignore).accessibilityLabel(title + "速度")
        .accessibilityValue(value).accessibilityIdentifier("resource-network-" + id)
    }

    private func metric(_ title: String, value: String, detail: String, tint: Color, id: String,
                        reading: @escaping (SystemResourceReading) -> Double?) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(title).font(.system(size: 11, weight: .semibold))
                Spacer(minLength: 4)
                Text(verbatim: detail).font(.system(size: 10)).foregroundStyle(CardInk.muted)
            }
            Text(verbatim: value).font(.system(size: 20, weight: .semibold, design: .rounded))
                .monospacedDigit().lineLimit(1)
            ResourceTrend(history: telemetry.history, value: reading, tint: tint)
                .frame(height: 23)
        }
        .padding(.horizontal, 10).padding(.vertical, 7)
        .background(CardInk.raised.opacity(0.65), in: RoundedRectangle(cornerRadius: 9))
        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(CardInk.edge.opacity(0.56), lineWidth: 0.7))
        .help((id == "cpu" ? "整机全部核心合计为 100%" : "活跃、有线和压缩内存") + "；最近 60 秒，纵轴随采样范围调整")
        .accessibilityElement(children: .ignore).accessibilityLabel(title + "使用趋势")
        .accessibilityValue([value, detail].filter { !$0.isEmpty }.joined(separator: "，"))
        .accessibilityIdentifier("resource-" + id + "-history")
    }

    private func sortHeader(_ order: ProcessOrder, title: String, width: CGFloat) -> some View {
        let selected = sort == order
        return Button { sort = order } label: {
            HStack(spacing: 3) {
                Text(title)
                Image(systemName: selected ? "arrow.down" : "arrow.up.arrow.down")
                    .font(.system(size: 8, weight: .semibold))
            }
            .foregroundStyle(selected ? CardInk.blue : CardInk.muted)
            .frame(width: width, height: 23, alignment: .trailing).contentShape(Rectangle())
        }.buttonStyle(.plain)
        .help(order == .cpu ? "按 CPU 用量降序，每个逻辑核心为 100%" : "按进程物理内存降序")
        .accessibilityLabel("按" + (order == .cpu ? " CPU " : "内存") + "排序")
        .accessibilityValue(selected ? "降序" : "").accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier(order == .cpu ? "resource-sort-cpu" : "resource-sort-memory")
    }

    private func processRow(_ process: ResourceProcessRow) -> some View {
        let cpu = process.cpuPercent.map(percent) ?? "—"
        let used = memory(process.memoryBytes)
        return HStack(spacing: 9) {
            Text(verbatim: process.name).font(.system(size: 12, weight: .medium))
                .lineLimit(1).truncationMode(.tail).frame(maxWidth: .infinity, alignment: .leading)
            Text(verbatim: String(process.pid)).foregroundStyle(CardInk.muted)
                .frame(width: 45, alignment: .trailing)
            Text(verbatim: cpu).foregroundStyle(sort == .cpu ? CardInk.blue : CardInk.body)
                .frame(width: 58, alignment: .trailing)
            Text(verbatim: used).foregroundStyle(sort == .memory ? CardInk.pink : CardInk.body)
                .frame(width: 71, alignment: .trailing)
        }
        .lineLimit(1).font(.system(size: 11, weight: .regular, design: .monospaced))
        .padding(.horizontal, 17).frame(height: 21)
        .help(process.name + " · PID " + String(process.pid))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(process.name).accessibilityValue("PID \(process.pid)，CPU \(cpu)，内存 \(used)")
        .accessibilityIdentifier("resource-process-\(process.pid)")
    }

    private func percent(_ value: Double) -> String { String(format: "%.1f%%", value) }

    private func memory(_ bytes: UInt64) -> String {
        if bytes < 1024 { return "\(bytes) B" }
        let amount = Double(bytes)
        if bytes < 1_048_576 { return String(format: "%.0f KiB", amount / 1024) }
        if bytes < 1_073_741_824 { return String(format: "%.0f MiB", amount / 1_048_576) }
        let gib = amount / 1_073_741_824
        return String(format: gib == gib.rounded() ? "%.0f GiB" : "%.1f GiB", gib)
    }
}

private struct HardwareReadingsStrip: View {
    let reading: HardwareResourceReading?

    private var missing: String { reading?.thermalResolved == true ? "未提供" : "测量中…" }

    var body: some View {
        HStack(spacing: 10) {
            let temp = reading?.thermal?.cpuCelsius.map { String(format: "%.1f °C", $0) } ?? missing
            field("CPU 温度", value: temp, help: "可读取的 CPU 核心与裸片温度传感器的平均值", id: "temperature")
            let fans = reading?.thermal?.fans
            field("风扇转速", value: fanText(fans), help: fanDetails(fans), id: "fans")
            let disk = reading?.disk
            let title = disk.map { String(format: "启动盘占用 · %.0f%%", 100 * Double($0.used) / Double($0.total)) } ?? "启动盘占用"
            let usage = disk.map { String(format: "%.1f / %.1f GB", Double($0.used) / 1e9, Double($0.total) / 1e9) }
            field(title, value: usage ?? missing, help: (disk?.name ?? "启动盘") + " · 已用容量 / 总容量；已用容量按总容量减去当前可用空间计算", id: "disk")
                .frame(width: 150, alignment: .leading)
        }
    }

    private func field(_ title: String, value: String, help: String, id: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(verbatim: title).font(.system(size: 10)).foregroundStyle(CardInk.muted)
            Text(verbatim: value).font(.system(size: 11, weight: .semibold)).monospacedDigit()
        }
        .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
        .help(help)
        .accessibilityElement(children: .ignore).accessibilityLabel(title).accessibilityValue(value)
        .accessibilityIdentifier("resource-hardware-" + id)
    }

    private func fanText(_ fans: [Double?]?) -> String {
        guard let fans else { return missing }
        if fans.isEmpty { return "无风扇" }
        let speeds = fans.compactMap { $0.map { Int($0.rounded()) } }
        guard let low = speeds.min(), let high = speeds.max() else { return missing }
        return (low == high ? String(low) : "\(low)–\(high)") + " RPM"
    }

    private func fanDetails(_ fans: [Double?]?) -> String {
        guard let fans else { return "系统未提供风扇转速" }
        if fans.isEmpty { return "这台 Mac 没有风扇" }
        return fans.enumerated().map { index, speed in
            "风扇 \(index + 1) · " + (speed.map { String(format: "%.0f RPM", $0) } ?? "未提供")
        }.joined(separator: "\n")
    }
}

private struct ResourceTrend: View {
    let history: [SystemResourceReading]
    let value: (SystemResourceReading) -> Double?
    let tint: Color

    var body: some View {
        Canvas { context, size in
            let baseline = size.height - 2
            var guide = Path()
            guide.move(to: CGPoint(x: 0, y: baseline))
            guide.addLine(to: CGPoint(x: size.width, y: baseline))
            context.stroke(guide, with: .color(tint.opacity(0.22)), lineWidth: 0.7)
            guard let latest = history.last?.timestamp else { return }
            let samples = history.compactMap(value)
            guard let minimum = samples.min(), let maximum = samples.max() else { return }
            let lower = max(0, minimum - 0.02), upper = min(1, maximum + 0.02)
            var line = Path(), fill = Path(), first: CGPoint?, last: CGPoint?
            func finishSegment() {
                guard let start = first, let end = last else { return }
                fill.addLine(to: CGPoint(x: end.x, y: baseline))
                fill.addLine(to: CGPoint(x: start.x, y: baseline))
                fill.closeSubpath()
                first = nil
                last = nil
            }
            for reading in history {
                guard let fraction = value(reading) else { finishSegment(); continue }
                let elapsed = 60 + reading.timestamp.timeIntervalSince(latest)
                let x = (size.width - 3) * min(1, max(0, elapsed / 60)) + 1.5
                let y = baseline - (baseline - 2) * (fraction - lower) / (upper - lower)
                let point = CGPoint(x: x, y: y)
                if first == nil {
                    first = point
                    line.move(to: point)
                    fill.move(to: point)
                } else {
                    line.addLine(to: point)
                    fill.addLine(to: point)
                }
                last = point
            }
            if let last {
                context.fill(Path(ellipseIn: CGRect(x: last.x - 1.5, y: last.y - 1.5, width: 3, height: 3)),
                             with: .color(tint))
            }
            finishSegment()
            context.fill(fill, with: .linearGradient(Gradient(colors: [tint.opacity(0.32), tint.opacity(0.04)]),
                                                     startPoint: .zero, endPoint: CGPoint(x: 0, y: baseline)))
            context.stroke(line, with: .color(tint), style: StrokeStyle(lineWidth: 1.5, lineJoin: .round))
        }.accessibilityHidden(true)
    }
}
