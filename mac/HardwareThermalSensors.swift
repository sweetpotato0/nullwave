import Foundation
import IOKit

struct HardwareThermalReading: Sendable {
    /// Average of the available, generation-specific CPU die/core sensors.
    let cpuCelsius: Double?
    /// nil means unavailable, [] means the controller reported zero physical fans.
    /// An individual nil is unreadable. A measured zero means that fan is stopped.
    let fans: [Double?]?
}

/// The shared sampler serializes reads and keeps IOKit work off the UI thread.
/// Its sensor instance is touched by only one active sampling task.
final class HardwareThermalSensors: @unchecked Sendable {
    private var connection: io_connect_t = 0
    private var cpuKeys: [Key] = []
    private var fanKeys: [Key?]?

    init() {
        let service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AppleSMC"))
        guard service != 0 else { return }
        defer { IOObjectRelease(service) }
        guard IOServiceOpen(service, mach_task_self_, 0, &connection) == KERN_SUCCESS else { return }

        cpuKeys = Self.cpuSensorNames().compactMap { key(named: $0) }.filter {
            $0.format == .float || $0.format == .temperature
        }
        if let countKey = key(named: "FNum"), countKey.format == .count,
           let count = value(of: countKey), count <= 16 {
            fanKeys = (0..<Int(count)).map { index in
                guard let key = key(named: String(format: "F%XAc", index)),
                      key.format == .float || key.format == .fanSpeed else { return nil }
                return key
            }
        }
    }

    deinit {
        if connection != 0 { IOServiceClose(connection) }
    }

    func read() -> HardwareThermalReading {
        let temperatures = cpuKeys.compactMap { value(of: $0) }.filter { $0 > 0 && $0 < 130 }
        let average = temperatures.isEmpty ? nil : temperatures.reduce(0, +) / Double(temperatures.count)
        let fans = fanKeys?.map { key -> Double? in
            guard let key, let rpm = value(of: key), (0...40_000).contains(rpm) else { return nil }
            return rpm
        }
        return HardwareThermalReading(cpuCelsius: average, fans: fans)
    }

    // CPU sensor identities depend on the chip generation; e.g. Tp0P is not a CPU
    // sensor on Intel. The CPU-only key lists and processor variants are pinned here:
    // https://github.com/exelban/stats/blob/d3677f1abfeaf809d52c70f31d337f8161b9eaa1/Modules/Sensors/values.swift#L376-L389
    // https://github.com/exelban/stats/blob/d3677f1abfeaf809d52c70f31d337f8161b9eaa1/Modules/Sensors/values.swift#L424-L573
    // https://github.com/exelban/stats/blob/d3677f1abfeaf809d52c70f31d337f8161b9eaa1/Kit/plugins/SystemKit.swift#L79-L96
    private static func cpuSensorNames() -> [String] {
        var brand = [CChar](repeating: 0, count: 128)
        var count = brand.count
        guard sysctlbyname("machdep.cpu.brand_string", &brand, &count, nil, 0) == 0 else { return [] }
        let name = String(cString: brand)
        if name.contains("Intel") {
            return ["TC0D", "TCAC", "TCBC"] + (0...9).flatMap { ["TC\($0)c", "TC\($0)C"] }
        }
        let keys: String
        switch name {
        case "Apple M1", "Apple M1 Pro", "Apple M1 Max", "Apple M1 Ultra":
            keys = "Tp09 Tp0T Tp01 Tp05 Tp0D Tp0H Tp0L Tp0P Tp0X Tp0b"
        case "Apple M2", "Apple M2 Pro", "Apple M2 Max", "Apple M2 Ultra":
            keys = "Tp1h Tp1t Tp1p Tp1l Tp01 Tp05 Tp09 Tp0D Tp0X Tp0b Tp0f Tp0j"
        case "Apple M3", "Apple M3 Pro", "Apple M3 Max", "Apple M3 Ultra":
            keys = "Te05 Te0L Te0P Te0S Tf04 Tf09 Tf0A Tf0B Tf0D Tf0E Tf44 Tf49 Tf4A Tf4B Tf4D Tf4E"
        case "Apple M4", "Apple M4 Pro", "Apple M4 Max":
            keys = "Te05 Te0S Te09 Te0H Tp01 Tp05 Tp09 Tp0D Tp0V Tp0Y Tp0b Tp0e"
        case "Apple M5", "Apple M5 Pro", "Apple M5 Max", "Apple M5 Ultra":
            keys = "Tp00 Tp04 Tp08 Tp0C Tp0G Tp0K Tp0O Tp0R Tp0U Tp0X Tp0a Tp0d Tp0g Tp0j Tp0m Tp0p Tp0u Tp0y"
        case "Apple M6", "Apple M6 Pro", "Apple M6 Max":
            keys = "Tp0j Tp0g Tp09 Tp07 Tp0m Tp0L Tp0I Tp0d Tp0E Tp0G Tp0b Tp05 Te07 Te08 Te09 Te0c Te0h Te0i"
        default: return []
        }
        return keys.split(separator: " ").map(String.init)
    }

    private enum Format: UInt32 {
        case count = 0x75693820       // ui8
        case float = 0x666c7420       // flt  (native IEEE 754)
        case temperature = 0x73703738 // sp78 (signed big-endian, eight fractional bits)
        case fanSpeed = 0x66706532    // fpe2 (unsigned big-endian, two fractional bits)

        var length: Int {
            switch self {
            case .count: return 1
            case .float: return 4
            case .temperature, .fanSpeed: return 2
            }
        }
    }

    private struct Key {
        let code: UInt32
        let format: Format
    }

    private func key(named name: String) -> Key? {
        let code = name.utf8.reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
        guard let info = response(for: code, operation: .keyInfo),
              let format = Format(rawValue: info.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: 32, as: UInt32.self) }),
              info.withUnsafeBytes({ $0.loadUnaligned(fromByteOffset: 28, as: UInt32.self) }) == UInt32(format.length)
        else { return nil }
        return Key(code: code, format: format)
    }

    private func value(of key: Key) -> Double? {
        guard let result = response(for: key.code, operation: .read, size: key.format.length) else { return nil }
        return result.withUnsafeBytes { bytes in
            switch key.format {
            case .count: return Double(bytes[48])
            case .float: return Double(bytes.loadUnaligned(fromByteOffset: 48, as: Float.self))
            case .temperature: return Double(Int16(bigEndian: bytes.loadUnaligned(fromByteOffset: 48, as: Int16.self))) / 256
            case .fanSpeed: return Double(UInt16(bigEndian: bytes.loadUnaligned(fromByteOffset: 48, as: UInt16.self))) / 4
            }
        }
    }

    private enum Operation: UInt8 { case read = 5, keyInfo = 9 }

    // AppleSMC's user client struct is 80 bytes, selector 2. Encode the wire
    // offsets explicitly so Swift struct padding cannot change this protocol.
    private func response(for code: UInt32, operation: Operation, size: Int = 0) -> [UInt8]? {
        var request = [UInt8](repeating: 0, count: 80)
        request.withUnsafeMutableBytes { bytes in
            bytes.storeBytes(of: code, as: UInt32.self)
            bytes.storeBytes(of: UInt32(size), toByteOffset: 28, as: UInt32.self)
            bytes[42] = operation.rawValue
        }
        var result = [UInt8](repeating: 0, count: 80)
        var returned = result.count
        let error = IOConnectCallStructMethod(connection, 2, &request, request.count, &result, &returned)
        guard error == KERN_SUCCESS, returned == 80, result[40] == 0 else { return nil }
        return result
    }
}
