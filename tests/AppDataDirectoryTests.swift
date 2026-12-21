import Foundation

/// Run with tests/run-macos-tests.sh app-data-directory.
@main
enum AppDataDirectoryTests {
    static func main() throws {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("NullwaveAppDataTests-\(UUID().uuidString)", isDirectory: true)
        let source = root.appendingPathComponent("source", isDirectory: true)
        let destination = root.appendingPathComponent("destination", isDirectory: true)
        try FileManager.default.createDirectory(at: source, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let defaultsName = "local.nullwave.tests.data-directory.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: defaultsName)!
        defer { defaults.removePersistentDomain(forName: defaultsName) }

        let expected = [
            "workspaces.json": Data("workspaces".utf8),
            "archived-projects.json": Data("archives".utf8),
            "scheduled-tasks.json": Data("tasks".utf8),
            "collaboration.sqlite3": Data("collaboration".utf8)
        ]
        for file in AppDataDirectory.managedFiles {
            defaults.set(expected[file.name], forKey: file.preferenceKey)
        }

        try AppDataDirectory.migrate(to: destination, defaults: defaults, sourceDirectory: source)
        precondition(defaults.string(forKey: AppDataDirectory.preferenceKey) == destination.path)
        for file in AppDataDirectory.managedFiles {
            let actual = try Data(contentsOf: destination.appendingPathComponent(file.name))
            precondition(actual == expected[file.name], "\(file.name) must be copied before selecting the new directory")
        }
        print("PASS migration copies workspace, archive, and scheduled task data before switching directories")

        let conflictSource = root.appendingPathComponent("conflict-source", isDirectory: true)
        let conflictTarget = root.appendingPathComponent("conflict-target", isDirectory: true)
        try FileManager.default.createDirectory(at: conflictSource, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: conflictTarget, withIntermediateDirectories: true)
        let conflictData = Data("existing user data".utf8)
        try conflictData.write(to: conflictTarget.appendingPathComponent("workspaces.json"))
        let conflictDefaultsName = "local.nullwave.tests.data-conflict.\(UUID().uuidString)"
        let conflictDefaults = UserDefaults(suiteName: conflictDefaultsName)!
        defer { conflictDefaults.removePersistentDomain(forName: conflictDefaultsName) }

        do {
            try AppDataDirectory.migrate(to: conflictTarget, defaults: conflictDefaults, sourceDirectory: conflictSource)
            fatalError("migration must preserve an existing destination record")
        } catch {
            precondition(conflictDefaults.string(forKey: AppDataDirectory.preferenceKey) == nil)
            let preservedData = try Data(contentsOf: conflictTarget.appendingPathComponent("workspaces.json"))
            precondition(preservedData == conflictData)
        }
        print("PASS conflicting destination data is preserved and the active directory stays unchanged")
    }
}
