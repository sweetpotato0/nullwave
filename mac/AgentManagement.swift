import AppKit
import Darwin
import Foundation
import SwiftUI

struct AgentToolRecord: Identifiable, Equatable {
    enum Operation: Equatable {
        case idle
        case checking
        case installing
        case updating
        case failed(String)
        case complete(String)
    }

    struct Installation: Identifiable, Equatable {
        let path: String
        var version: String?
        var npmManaged = false

        var id: String { path }
    }

    let tool: WorkbenchTool
    var installations: [Installation] = []
    var selectedPath: String?
    var latestVersion: String?
    var operation: Operation = .idle

    var id: String { tool.id }

    var selectedInstallation: Installation? {
        installations.first(where: { $0.path == selectedPath }) ?? installations.first
    }

    var executablePath: String? { selectedInstallation?.path }
    var version: String? { selectedInstallation?.version }
    var npmManaged: Bool { selectedInstallation?.npmManaged ?? false }
}

enum AgentDisplayPreferences {
    static let storageKey = "nullwave.agent.visible"

    static var defaultValue: String {
        WorkbenchTool.agentTools.map(\.rawValue).joined(separator: ",")
    }

    static func visibleTools(in value: String) -> [WorkbenchTool] {
        let visibleIDs = Set(value.split(separator: ",").map(String.init))
        return WorkbenchTool.agentTools.filter { visibleIDs.contains($0.rawValue) }
    }

    static func isVisible(_ tool: WorkbenchTool, in value: String) -> Bool {
        visibleTools(in: value).contains(tool)
    }

    static func setting(_ visible: Bool, for tool: WorkbenchTool, in value: String) -> String {
        var visibleIDs = Set(value.split(separator: ",").map(String.init))
        if visible {
            visibleIDs.insert(tool.rawValue)
        } else {
            visibleIDs.remove(tool.rawValue)
        }
        return WorkbenchTool.agentTools.filter { visibleIDs.contains($0.rawValue) }
            .map(\.rawValue).joined(separator: ",")
    }
}

/// Rust owns the parallel, bounded local CLI probes. Swift only translates the
/// compact JSON result into the observable records used by the settings page.
private enum AgentCoreRunner {
    static func scan(_ configured: [WorkbenchTool: (active: String?, added: [String])], action: String = "agents") -> [WorkbenchTool: AgentToolRecord]? {
        guard let binary = Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("workbench-core"),
              FileManager.default.isExecutableFile(atPath: binary.path) else { return nil }
        let input = configured.flatMap { tool, paths -> [String] in
            var lines = paths.active.map { [(tool.rawValue, "active", $0)] } ?? []
            lines += paths.added.map { (tool.rawValue, "added", $0) }
            return lines.compactMap { id, role, path in
                guard !path.contains("\t"), !path.contains("\n"), !path.contains("\r"), path.hasPrefix("/") else { return nil }
                return id + "\t" + role + "\t" + path
            }
        }.sorted().joined(separator: "\n")
        guard input.utf8.count <= 64 * 1024 else { return nil }
        let process = Process()
        let output = Pipe()
        let inputPipe = Pipe()
        process.executableURL = binary
        process.arguments = [action, "--project", FileManager.default.homeDirectoryForCurrentUser.path]
        process.standardInput = inputPipe
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        let capture = AgentOutputCapture(limit: 64 * 1024)
        let reader = DispatchGroup()
        do {
            try process.run()
            reader.enter()
            DispatchQueue.global(qos: .utility).async {
                capture.read(output.fileHandleForReading, standardError: false)
                reader.leave()
            }
            let bytes = Data(input.utf8)
            if !bytes.isEmpty { try inputPipe.fileHandleForWriting.write(contentsOf: bytes) }
            try inputPipe.fileHandleForWriting.close()
            let deadline = Date().addingTimeInterval(15)
            while process.isRunning && Date() < deadline {
                Thread.sleep(forTimeInterval: 0.02)
            }
            if process.isRunning {
                process.terminate()
                let stopDeadline = Date().addingTimeInterval(0.5)
                while process.isRunning && Date() < stopDeadline {
                    Thread.sleep(forTimeInterval: 0.02)
                }
                if process.isRunning { kill(process.processIdentifier, SIGKILL) }
            }
            process.waitUntilExit()
            guard reader.wait(timeout: .now() + 1) == .success else { return nil }
            let (text, exceeded) = capture.snapshot()
            guard process.terminationStatus == 0, !exceeded else { return nil }
            guard let data = text.data(using: .utf8) else { return nil }
            guard let rows = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else { return nil }
            var records = Dictionary(uniqueKeysWithValues: WorkbenchTool.agentTools.map { tool in
                var record = AgentToolRecord(tool: tool)
                record.selectedPath = configured[tool]?.active
                    ?? UserDefaults.standard.string(forKey: tool.pathPreferenceKey)
                return (tool, record)
            })
            for row in rows {
                guard let id = row["id"] as? String, let tool = WorkbenchTool(rawValue: id) else { continue }
                guard let path = row["path"] as? String, !path.isEmpty else { continue }
                let installation = AgentToolRecord.Installation(
                    path: path,
                    version: row["version"] as? String,
                    npmManaged: row["source"] as? String == "npm"
                )
                if records[tool]?.installations.contains(where: { $0.path == path }) != true {
                    records[tool]?.installations.append(installation)
                }
            }
            return records
        } catch {
            if process.isRunning {
                process.terminate()
                let stopDeadline = Date().addingTimeInterval(0.5)
                while process.isRunning && Date() < stopDeadline {
                    Thread.sleep(forTimeInterval: 0.02)
                }
                if process.isRunning { kill(process.processIdentifier, SIGKILL) }
                process.waitUntilExit()
            }
            return nil
        }
    }
}

@MainActor
final class AgentToolManager: ObservableObject {
    @Published private(set) var records = Dictionary(
        uniqueKeysWithValues: WorkbenchTool.agentTools.map { ($0, AgentToolRecord(tool: $0)) }
    )
    @Published private(set) var isScanning = false
    @Published private(set) var hasScanned = false
    @Published private(set) var lastCheckedAt: Date? = UserDefaults.standard.object(forKey: "nullwave.agent.lastCheckedAt") as? Date

    private var scanTask: Task<Void, Never>?
    private var scanID: UUID?
    private var operations: [WorkbenchTool: Task<Void, Never>] = [:]
    private var operationIDs: [WorkbenchTool: UUID] = [:]
    private var updateAllTask: Task<Void, Never>?

    private func savedPaths(for tool: WorkbenchTool) -> (active: String?, added: [String]) {
        let defaults = UserDefaults.standard
        let preferred = defaults.string(forKey: tool.pathPreferenceKey)
        let environmentPath = ProcessInfo.processInfo.environment[tool.configurationVariable]
        var added = Array((defaults.stringArray(forKey: "nullwave.agent.paths." + tool.rawValue) ?? []).prefix(7))
        if let preferred, let environmentPath, preferred != environmentPath, !added.contains(environmentPath) {
            added.insert(environmentPath, at: 0)
        }
        let active = preferred ?? environmentPath
        return (active, added)
    }

    func record(for tool: WorkbenchTool) -> AgentToolRecord {
        records[tool] ?? AgentToolRecord(tool: tool)
    }

    func scan() {
        scanTask?.cancel()
        let id = UUID()
        scanID = id
        isScanning = true
        for tool in WorkbenchTool.agentTools {
            switch records[tool]?.operation {
            case .installing?, .updating?: continue
            default: break
            }
            operations[tool]?.cancel()
            operations[tool] = nil
            operationIDs[tool] = nil
            records[tool]?.operation = .checking
        }
        scanTask = Task { [weak self] in
            guard let self else { return }
            let configured = Dictionary(uniqueKeysWithValues: WorkbenchTool.agentTools.map { ($0, self.savedPaths(for: $0)) })
            let located = await Task.detached(priority: .utility) {
                AgentCoreRunner.scan(configured) ?? AgentLifecycleService.locateAll(configured: configured)
            }.value
            guard !Task.isCancelled, self.scanID == id else { return }
            for tool in WorkbenchTool.agentTools where self.operationIDs[tool] == nil {
                guard let record = located[tool] else { continue }
                self.records[tool] = record
                self.records[tool]?.operation = record.installations.isEmpty ? .idle : .checking
            }
            self.isScanning = false
            self.hasScanned = true

            let inspected: [WorkbenchTool: AgentToolRecord]
            if let rustRecords = await Task.detached(priority: .utility, operation: {
                AgentCoreRunner.scan(configured, action: "agent-versions")
            }).value {
                inspected = rustRecords
                for record in rustRecords.values {
                    guard self.scanID == id, self.operationIDs[record.tool] == nil else { continue }
                    self.records[record.tool] = record
                    self.records[record.tool]?.operation = .idle
                }
            } else {
                inspected = await AgentLifecycleService.inspectAll(located, checkLatest: false) { [weak self] record in
                    guard let self, self.scanID == id, self.operationIDs[record.tool] == nil else { return }
                    self.records[record.tool] = record
                    self.records[record.tool]?.operation = .idle
                }
            }
            guard !Task.isCancelled, self.scanID == id else { return }
            self.scanTask = nil
            self.scanID = nil
            for tool in WorkbenchTool.agentTools where self.operationIDs[tool] == nil {
                guard let record = inspected[tool] else { continue }
                self.records[tool] = record
                self.records[tool]?.operation = .idle
            }
            for tool in WorkbenchTool.agentTools where self.operationIDs[tool] == nil
                && inspected[tool]?.executablePath != nil
                && AgentLifecycleService.supportsVersionUpdate(tool, selectedPath: inspected[tool]?.executablePath) {
                self.checkLatestVersion(for: tool)
            }
            let checkedAt = Date()
            UserDefaults.standard.set(checkedAt, forKey: "nullwave.agent.lastCheckedAt")
            self.lastCheckedAt = checkedAt
        }
    }

    func checkForUpdates(_ tool: WorkbenchTool) {
        guard AgentLifecycleService.supportsVersionUpdate(tool, selectedPath: record(for: tool).executablePath) else { return }
        checkLatestVersion(for: tool)
    }

    private func checkLatestVersion(for tool: WorkbenchTool) {
        let current = record(for: tool)
        beginOperation(for: tool, operation: .checking) {
            var updated = current
            updated.latestVersion = try AgentLifecycleService.latestVersion(for: tool, selectedPath: current.executablePath)
            return updated
        }
    }

    func install(_ tool: WorkbenchTool) {
        beginOperation(for: tool, operation: .installing) {
            try AgentLifecycleService.installOrUpdate(tool)
        }
    }

    func installOrOpenGuide(_ tool: WorkbenchTool) {
        if supportsAutomaticInstall(tool) { install(tool) }
        else { officialInstallGuide(for: tool) }
    }

    func update(_ tool: WorkbenchTool) {
        let current = record(for: tool)
        guard current.npmManaged else { return }
        beginOperation(for: tool, operation: .updating) {
            try AgentLifecycleService.installOrUpdate(tool, selectedPath: current.executablePath)
        }
    }

    var updateAvailableTools: [WorkbenchTool] {
        WorkbenchTool.agentTools.filter { tool in
            let record = record(for: tool)
            guard record.executablePath != nil, record.npmManaged,
                  let current = record.version, let latest = record.latestVersion else { return false }
            return current != latest
        }
    }

    func updateAll() {
        guard updateAllTask == nil else { return }
        let pending = updateAvailableTools
        guard !pending.isEmpty else { return }
        updateAllTask = Task { [weak self] in
            for tool in pending {
                guard let self, !Task.isCancelled else { break }
                self.update(tool)
                while self.operationIDs[tool] != nil && !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 80_000_000)
                }
            }
            self?.updateAllTask = nil
        }
    }

    func selectInstallation(_ tool: WorkbenchTool, path: String) {
        guard record(for: tool).installations.contains(where: { $0.path == path }) else { return }
        UserDefaults.standard.set(path, forKey: tool.pathPreferenceKey)
        records[tool]?.selectedPath = path
        scan()
    }

    func addInstallation(_ tool: WorkbenchTool, path: String) -> Bool {
        let url = URL(fileURLWithPath: path).standardizedFileURL
        guard url.path.hasPrefix("/"), FileManager.default.isExecutableFile(atPath: url.path) else { return false }
        let key = "nullwave.agent.paths." + tool.rawValue
        var paths = UserDefaults.standard.stringArray(forKey: key) ?? []
        if !paths.contains(url.path) { paths.insert(url.path, at: 0) }
        paths = Array(paths.prefix(7))
        UserDefaults.standard.set(paths, forKey: key)
        UserDefaults.standard.set(url.path, forKey: tool.pathPreferenceKey)
        scan()
        return true
    }

    func cancel(_ tool: WorkbenchTool) {
        operations[tool]?.cancel()
        operations[tool] = nil
        operationIDs[tool] = nil
        records[tool]?.operation = .idle
    }

    private func beginOperation(
        for tool: WorkbenchTool,
        operation: AgentToolRecord.Operation,
        work: @escaping @Sendable () throws -> AgentToolRecord
    ) {
        operations[tool]?.cancel()
        let id = UUID()
        operationIDs[tool] = id
        records[tool]?.operation = operation
        let task = Task.detached(priority: .utility) { [weak self] in
            do {
                let updated = try work()
                await self?.finishOperation(tool, id: id, record: updated, operation: operation)
            } catch is CancellationError {
                await self?.cancelledOperation(tool, id: id)
            } catch {
                await self?.failedOperation(tool, id: id, error: error)
            }
        }
        operations[tool] = task
    }

    private func finishOperation(_ tool: WorkbenchTool, id: UUID, record: AgentToolRecord,
                                 operation: AgentToolRecord.Operation) {
        guard operationIDs[tool] == id else { return }
        if operation == .installing || operation == .updating, let selectedPath = record.selectedPath {
            UserDefaults.standard.set(selectedPath, forKey: tool.pathPreferenceKey)
        }
        records[tool] = record
        let userScoped = AgentLifecycleService.isUserScopedPackagePath(record.executablePath)
        let completion = operation == .installing
            ? (userScoped ? "安装完成（用户目录）" : "安装完成")
            : operation == .updating
                ? (userScoped ? "升级完成（用户目录）" : "升级完成")
                : "检查完成"
        records[tool]?.operation = .complete(completion)
        operations[tool] = nil
        operationIDs[tool] = nil
    }

    private func cancelledOperation(_ tool: WorkbenchTool, id: UUID) {
        guard operationIDs[tool] == id else { return }
        records[tool]?.operation = .idle
        operations[tool] = nil
        operationIDs[tool] = nil
    }

    private func failedOperation(_ tool: WorkbenchTool, id: UUID, error: Error) {
        guard operationIDs[tool] == id else { return }
        records[tool]?.operation = .failed(error.localizedDescription)
        operations[tool] = nil
        operationIDs[tool] = nil
    }
}

private enum AgentLifecycleService {
    private struct Installer {
        let package: String
        let npmPackagePath: String
    }

    private struct ToolInfo {
        let versionArguments: [String]
        let officialURL: URL
        let installer: Installer?
    }

    private static let info: [WorkbenchTool: ToolInfo] = [
        .codex: ToolInfo(versionArguments: ["--version"],
                         officialURL: URL(string: "https://developers.openai.com/codex/cli")!,
                         installer: Installer(package: "@openai/codex", npmPackagePath: "@openai/codex")),
        .claude: ToolInfo(versionArguments: ["--version"],
                          officialURL: URL(string: "https://docs.anthropic.com/en/docs/claude-code/setup")!,
                          installer: Installer(package: "@anthropic-ai/claude-code", npmPackagePath: "@anthropic-ai/claude-code")),
        .kimi: ToolInfo(versionArguments: ["--version"],
                        officialURL: URL(string: "https://www.kimi.com/code")!, installer: nil),
        .grok: ToolInfo(versionArguments: ["--version"],
                        officialURL: URL(string: "https://x.ai")!, installer: nil),
        .antigravity: ToolInfo(versionArguments: ["--version"],
                               officialURL: URL(string: "https://antigravity.google")!, installer: nil),
        .cursor: ToolInfo(versionArguments: ["--version"],
                          officialURL: URL(string: "https://cursor.com/cli")!, installer: nil),
        .codebuddy: ToolInfo(versionArguments: ["--version"],
                             officialURL: URL(string: "https://www.codebuddy.ai")!, installer: nil)
    ]

    static func locateAll(
        configured: [WorkbenchTool: (active: String?, added: [String])]
    ) -> [WorkbenchTool: AgentToolRecord] {
        Dictionary(uniqueKeysWithValues: WorkbenchTool.agentTools.map { tool in
            (tool, locate(tool, configured: configured[tool] ?? (nil, [])))
        })
    }

    static func inspectAll(
        _ located: [WorkbenchTool: AgentToolRecord],
        checkLatest: Bool,
        onUpdate: @MainActor @Sendable (AgentToolRecord) -> Void
    ) async -> [WorkbenchTool: AgentToolRecord] {
        let jobs = WorkbenchTool.agentTools.flatMap { tool -> [(WorkbenchTool, AgentToolRecord.Installation)] in
            (located[tool]?.installations ?? []).map { (tool, $0) }
        }
        guard !jobs.isEmpty else { return located }
        return await withTaskGroup(of: (WorkbenchTool, String, String?).self) { group in
            var nextIndex = 0
            for _ in 0..<min(3, jobs.count) {
                let (tool, installation) = jobs[nextIndex]
                nextIndex += 1
                group.addTask { (tool, installation.path, inspectInstallation(tool, installation)) }
            }

            var result = located
            while let (tool, path, version) = await group.next() {
                guard var record = result[tool],
                      let index = record.installations.firstIndex(where: { $0.path == path }) else { continue }
                record.installations[index].version = version
                result[tool] = record
                await onUpdate(record)
                guard nextIndex < jobs.count else { continue }
                let (nextTool, nextInstallation) = jobs[nextIndex]
                nextIndex += 1
                group.addTask { (nextTool, nextInstallation.path, inspectInstallation(nextTool, nextInstallation)) }
            }
            if checkLatest {
                for tool in WorkbenchTool.agentTools {
                    guard let selectedPath = result[tool]?.executablePath,
                          supportsVersionUpdate(tool, selectedPath: selectedPath) else { continue }
                    result[tool]?.latestVersion = try? latestVersion(for: tool, selectedPath: selectedPath)
                }
            }
            return result
        }
    }

    static func inspect(_ tool: WorkbenchTool, checkLatest: Bool) -> AgentToolRecord {
        inspect(locate(tool, configured: savedPaths(for: tool)), checkLatest: checkLatest)
    }

    private static func savedPaths(for tool: WorkbenchTool) -> (active: String?, added: [String]) {
        let defaults = UserDefaults.standard
        let preferred = defaults.string(forKey: tool.pathPreferenceKey)
        let environmentPath = ProcessInfo.processInfo.environment[tool.configurationVariable]
        var added = Array((defaults.stringArray(forKey: "nullwave.agent.paths." + tool.rawValue) ?? []).prefix(7))
        if let preferred, let environmentPath, preferred != environmentPath, !added.contains(environmentPath) {
            added.insert(environmentPath, at: 0)
        }
        return (preferred ?? environmentPath, added)
    }

    private static func locate(
        _ tool: WorkbenchTool,
        configured: (active: String?, added: [String])
    ) -> AgentToolRecord {
        var record = AgentToolRecord(tool: tool)
        record.selectedPath = configured.active
        var candidates = configured.active.map { [URL(fileURLWithPath: $0)] } ?? []
        candidates += configured.added.map { URL(fileURLWithPath: $0) }
        candidates += tool.discoveredExecutableURLs
        var seen = Set<String>()
        for executable in candidates where Self.isExecutable(executable) {
            let identity = executable.resolvingSymlinksInPath().standardizedFileURL.path
            guard seen.insert(identity).inserted else { continue }
            let npmManaged = info[tool]?.installer.map {
                executable.resolvingSymlinksInPath().path.contains("/node_modules/\($0.npmPackagePath)/")
            } ?? false
            record.installations.append(.init(path: executable.standardizedFileURL.path, npmManaged: npmManaged))
            if record.installations.count == 8 { break }
        }
        return record
    }

    private static func isExecutable(_ url: URL) -> Bool {
        var isDirectory: ObjCBool = false
        return FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory)
            && !isDirectory.boolValue
            && FileManager.default.isExecutableFile(atPath: url.path)
    }

    private static func inspect(_ located: AgentToolRecord, checkLatest: Bool,
                                preferredPath: URL? = nil) -> AgentToolRecord {
        var record = located
        if let preferredPath {
            let preferred = preferredPath.standardizedFileURL.path
            if let index = record.installations.firstIndex(where: { $0.path == preferred }) {
                record.selectedPath = record.installations[index].path
            } else if isExecutable(preferredPath) {
                let resolvedPath = preferredPath.resolvingSymlinksInPath().path
                let npmManaged = info[record.tool]?.installer.map {
                    resolvedPath.contains("/node_modules/\($0.npmPackagePath)/")
                } ?? false
                if record.installations.count == 8 {
                    record.installations.removeLast()
                }
                record.installations.insert(.init(path: preferred, npmManaged: npmManaged), at: 0)
                record.selectedPath = preferred
            }
        }
        for index in record.installations.indices where record.installations[index].version == nil {
            record.installations[index].version = inspectInstallation(record.tool, record.installations[index])
        }
        if checkLatest, supportsVersionUpdate(record.tool, selectedPath: record.executablePath) {
            record.latestVersion = try? latestVersion(for: record.tool, selectedPath: record.executablePath)
        }
        return record
    }

    private static func inspectInstallation(_ tool: WorkbenchTool, _ installation: AgentToolRecord.Installation) -> String? {
        guard let toolInfo = info[tool] else { return nil }
        let executable = URL(fileURLWithPath: installation.path)
        guard let output = try? AgentProcessRunner.run(executable, arguments: toolInfo.versionArguments,
                                                       timeout: 5, outputLimit: 8_192) else { return nil }
        return version(from: output)
    }

    static func latestVersion(for tool: WorkbenchTool, selectedPath: String? = nil) throws -> String? {
        guard let installer = info[tool]?.installer,
              let npm = npmExecutable(for: selectedPath) else {
            throw AgentLifecycleError.installerUnavailable
        }
        let cache = try prepareNpmCache()
        let output = try AgentProcessRunner.run(npm, arguments: ["view", installer.package, "version", "--cache", cache.path],
                                                timeout: 20, outputLimit: 4_096)
        return Self.version(from: output)
    }

    static func installOrUpdate(_ tool: WorkbenchTool, selectedPath: String? = nil) throws -> AgentToolRecord {
        guard let installer = info[tool]?.installer,
              let npm = npmExecutable(for: selectedPath) else {
            throw AgentLifecycleError.installerUnavailable
        }
        let cache = try prepareNpmCache()
        let globalPrefix = try configuredGlobalPrefix(using: npm, cache: cache)
        let installPrefix: URL
        if canWriteGlobalInstall(at: globalPrefix) {
            do {
                try runInstall(npm, package: installer.package, prefix: nil, cache: cache)
                installPrefix = globalPrefix
            } catch {
                guard isPermissionFailure(error) else { throw error }
                installPrefix = try installInUserPrefix(npm, package: installer.package, cache: cache)
            }
        } else {
            installPrefix = try installInUserPrefix(npm, package: installer.package, cache: cache)
        }

        guard let command = tool.commandNames.first else { throw AgentLifecycleError.executableNotFound }
        let preferredPath = installPrefix.appendingPathComponent("bin", isDirectory: true)
            .appendingPathComponent(command, isDirectory: false)
        guard isExecutable(preferredPath) else { throw AgentLifecycleError.executableNotFound }
        let located = locate(tool, configured: savedPaths(for: tool))
        let record = inspect(located, checkLatest: true, preferredPath: preferredPath)
        guard record.executablePath == preferredPath.standardizedFileURL.path else {
            throw AgentLifecycleError.executableNotFound
        }
        return record
    }

    static func isUserScopedPackagePath(_ path: String?) -> Bool {
        guard let path else { return false }
        let prefix = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".npm-global/bin", isDirectory: true).standardizedFileURL.path
        return URL(fileURLWithPath: path).standardizedFileURL.path.hasPrefix(prefix + "/")
    }

    private static func npmExecutable(for selectedPath: String?) -> URL? {
        if let selectedPath {
            let adjacent = URL(fileURLWithPath: selectedPath).deletingLastPathComponent()
                .appendingPathComponent("npm", isDirectory: false)
            if isExecutable(adjacent) { return adjacent }

            var directory = URL(fileURLWithPath: selectedPath).resolvingSymlinksInPath()
                .deletingLastPathComponent()
            while directory.path != "/" {
                if directory.lastPathComponent == "node_modules" {
                    let library = directory.deletingLastPathComponent()
                    if library.lastPathComponent == "lib" {
                        let prefix = library.deletingLastPathComponent()
                        let packageManager = prefix.appendingPathComponent("bin/npm", isDirectory: false)
                        if isExecutable(packageManager) { return packageManager }
                    }
                }
                directory = directory.deletingLastPathComponent()
            }
        }
        return WorkbenchTool.executable(named: "npm")
    }

    private static func prepareNpmCache() throws -> URL {
        let cache = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first!
            .appendingPathComponent("Nullwave/npm", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: cache, withIntermediateDirectories: true)
            return cache
        } catch {
            throw AgentLifecycleError.npmCacheUnavailable(error.localizedDescription)
        }
    }

    private static func configuredGlobalPrefix(using npm: URL, cache: URL) throws -> URL {
        let output = try AgentProcessRunner.run(npm, arguments: ["config", "get", "prefix", "--cache", cache.path],
                                                timeout: 15, outputLimit: 4_096)
        guard let value = output.split(whereSeparator: \.isNewline).first.map(String.init),
              value.hasPrefix("/") else {
            throw AgentLifecycleError.installerUnavailable
        }
        return URL(fileURLWithPath: value, isDirectory: true).standardizedFileURL
    }

    private static func canWriteGlobalInstall(at prefix: URL) -> Bool {
        canWriteOrCreateDirectory(prefix.appendingPathComponent("lib/node_modules", isDirectory: true))
            && canWriteOrCreateDirectory(prefix.appendingPathComponent("bin", isDirectory: true))
    }

    private static func canWriteOrCreateDirectory(_ directory: URL) -> Bool {
        let fileManager = FileManager.default
        var existing = directory
        while !fileManager.fileExists(atPath: existing.path) {
            let parent = existing.deletingLastPathComponent()
            guard parent.path != existing.path else { return false }
            existing = parent
        }
        var isDirectory: ObjCBool = false
        return fileManager.fileExists(atPath: existing.path, isDirectory: &isDirectory)
            && isDirectory.boolValue
            && fileManager.isWritableFile(atPath: existing.path)
    }

    private static func installInUserPrefix(_ npm: URL, package: String, cache: URL) throws -> URL {
        let prefix = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".npm-global", isDirectory: true).standardizedFileURL
        do {
            try runInstall(npm, package: package, prefix: prefix, cache: cache)
            return prefix
        } catch {
            throw AgentLifecycleError.userScopedInstallFailed(error.localizedDescription)
        }
    }

    private static func runInstall(_ npm: URL, package: String, prefix: URL?, cache: URL) throws {
        var arguments = ["install", "--global"]
        if let prefix {
            arguments += ["--prefix", prefix.path]
        }
        arguments += ["\(package)@latest", "--cache", cache.path]
        _ = try AgentProcessRunner.run(npm, arguments: arguments, timeout: 600, outputLimit: 65_536)
    }

    private static func isPermissionFailure(_ error: Error) -> Bool {
        let message = error.localizedDescription.lowercased()
        return message.contains("eacces") || message.contains("permission denied")
            || message.contains("operation not permitted")
    }

    static func officialURL(for tool: WorkbenchTool) -> URL? { info[tool]?.officialURL }
    static func packageName(for tool: WorkbenchTool) -> String? { info[tool]?.installer?.package }

    static func supportsVersionUpdate(_ tool: WorkbenchTool, selectedPath: String? = nil) -> Bool {
        packageName(for: tool) != nil && npmExecutable(for: selectedPath) != nil
    }

    private static func version(from output: String) -> String? {
        let expression = try? NSRegularExpression(pattern: "[0-9]+(?:\\.[0-9]+){1,3}(?:[-+][0-9A-Za-z.-]+)?")
        let range = NSRange(output.startIndex..<output.endIndex, in: output)
        guard let match = expression?.firstMatch(in: output, range: range),
              let swiftRange = Range(match.range, in: output) else { return nil }
        return String(output[swiftRange])
    }
}

private enum AgentLifecycleError: LocalizedError {
    case installerUnavailable
    case executableNotFound
    case npmCacheUnavailable(String)
    case userScopedInstallFailed(String)

    var errorDescription: String? {
        switch self {
        case .installerUnavailable: return "未找到 npm 或该工具没有受支持的自动安装来源。"
        case .executableNotFound: return "安装器已完成，但当前可执行文件路径仍未找到工具。请检查已设置的路径，或恢复自动检测。"
        case .npmCacheUnavailable(let reason): return "无法准备 Nullwave 的 npm 缓存目录。\(reason)"
        case .userScopedInstallFailed(let reason):
            return "全局安装目录不可写，用户目录安装也失败。没有请求管理员权限。\(reason)"
        }
    }
}

private enum AgentProcessError: LocalizedError {
    case launch(String)
    case timedOut
    case outputLimit
    case failed(Int32, String)

    var errorDescription: String? {
        switch self {
        case .launch(let reason): return "无法启动进程。\(reason)"
        case .timedOut: return "操作超时，进程已停止。"
        case .outputLimit: return "进程输出超过限制，操作已停止。"
        case .failed(let status, let output):
            let detail = output.trimmingCharacters(in: .whitespacesAndNewlines)
            return detail.isEmpty ? "进程退出码 \(status)。" : detail
        }
    }
}

private final class AgentOutputCapture {
    private let lock = NSLock()
    private let limit: Int
    private var stdout = Data()
    private var stderr = Data()
    private(set) var exceeded = false

    init(limit: Int) { self.limit = limit }

    func read(_ handle: FileHandle, standardError: Bool) {
        while true {
            let chunk = handle.readData(ofLength: 4_096)
            guard !chunk.isEmpty else { break }
            lock.lock()
            let currentCount = stdout.count + stderr.count
            let remaining = max(0, limit - currentCount)
            let accepted = chunk.prefix(remaining)
            if standardError { stderr.append(contentsOf: accepted) }
            else { stdout.append(contentsOf: accepted) }
            if accepted.count < chunk.count { exceeded = true }
            lock.unlock()
        }
        try? handle.close()
    }

    func snapshot() -> (String, Bool) {
        lock.lock()
        defer { lock.unlock() }
        let combined = stdout + Data("\n".utf8) + stderr
        return (String(decoding: combined, as: UTF8.self), exceeded)
    }
}

private enum AgentProcessRunner {
    static func run(_ executable: URL, arguments: [String], timeout: TimeInterval, outputLimit: Int) throws -> String {
        let process = Process()
        let stdout = Pipe()
        let stderr = Pipe()
        let capture = AgentOutputCapture(limit: outputLimit)
        let readers = DispatchGroup()
        process.executableURL = executable
        process.arguments = arguments
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = stdout
        process.standardError = stderr
        var environment = ProcessInfo.processInfo.environment
        environment["PATH"] = WorkbenchTool.path(for: executable)
        process.environment = environment

        do { try process.run() }
        catch { throw AgentProcessError.launch(error.localizedDescription) }

        readers.enter()
        DispatchQueue.global(qos: .utility).async {
            capture.read(stdout.fileHandleForReading, standardError: false)
            readers.leave()
        }
        readers.enter()
        DispatchQueue.global(qos: .utility).async {
            capture.read(stderr.fileHandleForReading, standardError: true)
            readers.leave()
        }

        let deadline = Date().addingTimeInterval(timeout)
        var timedOut = false
        while process.isRunning {
            if Task.isCancelled || capture.snapshot().1 {
                stop(process)
                break
            }
            if Date() >= deadline {
                timedOut = true
                stop(process)
                break
            }
            Thread.sleep(forTimeInterval: 0.08)
        }
        process.waitUntilExit()
        guard readers.wait(timeout: .now() + 1.5) == .success else {
            throw AgentProcessError.timedOut
        }
        let (output, exceeded) = capture.snapshot()
        if Task.isCancelled { throw CancellationError() }
        if timedOut { throw AgentProcessError.timedOut }
        if exceeded { throw AgentProcessError.outputLimit }
        guard process.terminationStatus == 0 else {
            throw AgentProcessError.failed(process.terminationStatus, output)
        }
        return output
    }

    private static func stop(_ process: Process) {
        guard process.isRunning else { return }
        process.terminate()
        let deadline = Date().addingTimeInterval(1.5)
        while process.isRunning && Date() < deadline { Thread.sleep(forTimeInterval: 0.05) }
        if process.isRunning {
            kill(process.processIdentifier, SIGKILL)
        }
    }
}

extension AgentToolManager {
    func officialInstallGuide(for tool: WorkbenchTool) {
        guard let url = AgentLifecycleService.officialURL(for: tool) else { return }
        NSWorkspace.shared.open(url)
    }

    func supportsAutomaticInstall(_ tool: WorkbenchTool) -> Bool {
        supportsVersionUpdate(tool)
    }

    func supportsVersionUpdate(_ tool: WorkbenchTool) -> Bool {
        AgentLifecycleService.supportsVersionUpdate(tool, selectedPath: record(for: tool).executablePath)
    }

    func automaticPackageName(for tool: WorkbenchTool) -> String? {
        AgentLifecycleService.packageName(for: tool)
    }
}
