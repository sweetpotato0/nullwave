import AppKit
import Foundation

enum AppDataDirectory {
    static let preferenceKey = "nullwave.appDataDirectory"
    static let willMigrateNotification = Notification.Name("nullwave.appDataDirectory.willMigrate")

    static let managedFiles: [(name: String, preferenceKey: String)] = [
        ("workspaces.json", "oneWorkspace.v1"),
        ("archived-projects.json", "oneArchivedProjects.v1"),
        ("scheduled-tasks.json", "scheduledTasks.v1"),
        ("collaboration.sqlite3", "collaboration.sqlite3.v1")
    ]

    static let activeDirectory: URL = normalized(
        UserDefaults.standard.string(forKey: preferenceKey).map { URL(fileURLWithPath: $0, isDirectory: true) }
            ?? defaultDirectory
    )

    static var collaborationDatabaseURL: URL {
        activeDirectory.appendingPathComponent("collaboration.sqlite3", isDirectory: false)
    }

    static var configuredDirectory: URL {
        normalized(UserDefaults.standard.string(forKey: preferenceKey).map {
            URL(fileURLWithPath: $0, isDirectory: true)
        } ?? defaultDirectory)
    }

    static var defaultDirectory: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Nullwave", isDirectory: true)
    }

    static func readData(fileName: String, legacyKey: String,
                         defaults: UserDefaults = .standard,
                         directory: URL? = nil) throws -> Data? {
        let root = directory ?? activeDirectory
        let url = root.appendingPathComponent(fileName, isDirectory: false)
        if FileManager.default.fileExists(atPath: url.path) {
            return try Data(contentsOf: url)
        }

        guard let legacyData = defaults.data(forKey: legacyKey) else { return nil }
        try? writeData(legacyData, fileName: fileName, legacyKey: legacyKey,
                       defaults: defaults, directory: root)
        return legacyData
    }

    static func writeData(_ data: Data, fileName: String, legacyKey: String,
                          defaults: UserDefaults = .standard,
                          directory: URL? = nil) throws {
        let root = directory ?? activeDirectory
        try write(data, to: root.appendingPathComponent(fileName, isDirectory: false))

        guard directory == nil, defaults === UserDefaults.standard else { return }
        let configured = configuredDirectory
        guard normalized(configured) != normalized(activeDirectory) else { return }
        try write(data, to: configured.appendingPathComponent(fileName, isDirectory: false))
    }

    static func migrate(to destination: URL, defaults: UserDefaults = .standard,
                        sourceDirectory: URL? = nil) throws {
        NotificationCenter.default.post(name: willMigrateNotification, object: nil)
        try migrateFiles(to: destination, defaults: defaults, sourceDirectory: sourceDirectory)
    }

    static func migrate(to destination: URL, defaults: UserDefaults = .standard,
                        sourceDirectory: URL? = nil,
                        beforeCopy: () async -> Void) async throws {
        await beforeCopy()
        try migrateFiles(to: destination, defaults: defaults, sourceDirectory: sourceDirectory)
    }

    private static func migrateFiles(to destination: URL, defaults: UserDefaults,
                                     sourceDirectory: URL?) throws {
        let source = normalized(sourceDirectory ?? activeDirectory)
        let target = normalized(destination)
        guard source != target else { return }
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)

        var pendingWrites: [(URL, Data)] = []
        for file in managedFiles {
            let sourceURL = source.appendingPathComponent(file.name, isDirectory: false)
            let sourceData: Data?
            if FileManager.default.fileExists(atPath: sourceURL.path) {
                sourceData = try Data(contentsOf: sourceURL)
            } else {
                sourceData = defaults.data(forKey: file.preferenceKey)
            }

            let targetURL = target.appendingPathComponent(file.name, isDirectory: false)
            if FileManager.default.fileExists(atPath: targetURL.path) {
                let targetData = try Data(contentsOf: targetURL)
                guard let sourceData, sourceData == targetData else {
                    throw AppDataDirectoryError.destinationContainsData(file.name)
                }
            } else if let sourceData {
                pendingWrites.append((targetURL, sourceData))
            }
        }

        for (url, data) in pendingWrites {
            try write(data, to: url)
        }

        defaults.set(target.path, forKey: preferenceKey)
    }

    @discardableResult
    static func relaunch() -> Bool {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        process.arguments = ["-n", Bundle.main.bundleURL.path, "--args"]
            + Array(ProcessInfo.processInfo.arguments.dropFirst())
        do {
            try process.run()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                NSApplication.shared.terminate(nil)
            }
            return true
        } catch {
            NSLog("Could not relaunch Nullwave: %@", error.localizedDescription)
            return false
        }
    }

    private static func write(_ data: Data, to url: URL) throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: url, options: .atomic)
    }

    private static func normalized(_ url: URL) -> URL {
        url.standardizedFileURL.resolvingSymlinksInPath()
    }
}

private enum AppDataDirectoryError: LocalizedError {
    case destinationContainsData(String)

    var errorDescription: String? {
        switch self {
        case .destinationContainsData(let file):
            return "目标目录已有 Nullwave 数据文件 \(file)，为保护原数据没有覆盖。请选空目录。"
        }
    }
}
