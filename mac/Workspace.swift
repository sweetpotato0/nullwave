import Foundation
import Combine

@MainActor
struct WorkspaceSlot: Identifiable {
    let id: UUID
    let session: Session
    fileprivate let target: SessionThread?
    fileprivate let sequence: Int
    var terminal: ToolTerminal? = nil
    var claude: ClaudeSession? = nil
    var customTitle: String? = nil
    var tool: WorkbenchTool { claude != nil ? .claude : (terminal?.tool ?? .codex) }
    var isNativeCodex: Bool { terminal == nil && claude == nil }
    var messages: [SessionMessage] { claude?.messages ?? session.messages }
    var phase: SessionPhase {
        if let terminal { return terminal.isRunning ? .running : .idle }
        return claude?.phase ?? session.phase
    }

    var title: String {
        if let customTitle { return customTitle }
        if let claude { return claude.prompts.first.map { String($0.prefix(60)) } ?? "Claude Code" }
        if let terminal {
            let name = terminal.tool == .shell ? terminal.shellName : terminal.tool.title
            return sequence == 1 ? name : "\(name) · \(sequence)"
        }
        if let name = threadSummary?.title, name != "新会话" { return name }
        if let prompt = session.messages.first(where: { $0.role == "user" }) {
            return String(prompt.text.prefix(60))
        }
        return "新会话 \(sequence)"
    }

    var threadSummary: SessionThread? { session.threads.first { $0.id == session.threadID } ?? target }
    var nativeID: String? { session.threadID ?? target?.id }
    // A newly created slot keeps its UUID when its first native ID arrives.
    var sidebarID: String { target?.id ?? id.uuidString }
    var conversationID: String? { claude?.sessionID ?? nativeID }

    var canClose: Bool { claude.map { !$0.isRunning } ?? (terminal != nil || session.canNavigate) }

    var promptMessages: [SessionMessage] {
        if let terminal {
            return terminal.prompts.enumerated().map { SessionMessage(id: "input-\($0.offset)", role: "user", text: $0.element) }
        }
        return messages.filter { $0.role == "user" }
    }
}

@MainActor
final class Workspace: ObservableObject {
    @Published private(set) var slots: [WorkspaceSlot] = []
    @Published private(set) var selectedID: UUID?
    @Published private(set) var splitTerminalID: UUID?

    // The directory browser never attaches to a thread. Each live tab owns its
    // own app-server connection, so its callbacks and approvals stay isolated.
    let browser = Session()
    private var browserObserver: AnyCancellable?
    private var observers: [UUID: AnyCancellable] = [:]
    private var initialActions: [UUID: AnyCancellable] = [:]
    private var closing: [UUID: AnyCancellable] = [:]
    private var sequence = 0
    private var pendingRestore: SavedProject?
    @Published private var historyIndex: [SessionThread]?
    private var historyStamp: CodexHistoryStamp?
    private var requestedStamp: CodexHistoryStamp?
    private var isCurrentProject = true
    private var previousNativeSelection: String?
    private var uiUpdateScheduled = false

    // Child sessions can publish many times while a streamed response or PTY
    // output is arriving. Coalesce those notifications into one SwiftUI
    // invalidation per main run-loop turn so sidebar, top bar, and terminal do
    // not all rebuild for every packet.
    private func scheduleUIUpdate() {
        guard !uiUpdateScheduled else { return }
        uiUpdateScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.uiUpdateScheduled = false
            self.objectWillChange.send()
        }
    }

    init() {
        browser.historyWillLoad = { [weak self] in self?.requestedStamp = CodexHistoryStamp.current() }
        browser.historyDidLoad = { [weak self] rows in
            guard let self else { return }
            self.historyStamp = self.requestedStamp
            self.restoreTabs(from: rows)
            self.historyIndex = rows
        }
        browserObserver = browser.objectWillChange.sink { [weak self] _ in
            self?.scheduleUIUpdate()
        }
    }

    var projectURL: URL? { browser.projectURL }
    var history: [SessionThread] { historyIndex ?? [] }
    var sidebarLoadError: String? {
        browser.historyLoadError ?? (browser.phase == .failed ? browser.errorMessage : nil)
    }
    var sidebarEntriesAreLoading: Bool { historyIndex == nil && sidebarLoadError == nil }
    var sidebarSelectedID: String? { selectedSlot?.sidebarID ?? pendingRestore?.selectedThread }

    /// Cached and connected rows use the same IDs and the same tab order.
    /// A nil list keeps a cold launch from presenting a terminal-only subset.
    var sidebarEntries: [SidebarEntry]? {
        var entries = slots.map(SidebarEntry.live)
        guard let historyIndex else { return sidebarLoadError == nil ? nil : entries }
        var openIDs = Set(slots.compactMap(\.nativeID))
        if let saved = pendingRestore {
            let byID = Dictionary(historyIndex.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            for id in saved.threads {
                if let row = byID[id], openIDs.insert(id).inserted { entries.append(.saved(row)) }
            }
            if let order = saved.tabOrder {
                let ranks = Self.tabRanks(order)
                entries.sort { ranks[$0.id, default: .max] < ranks[$1.id, default: .max] }
            }
        }
        entries.append(contentsOf: historyIndex.lazy.filter { !openIDs.contains($0.id) }.map(SidebarEntry.saved))
        return entries
    }

    private static func tabRanks(_ order: [String]) -> [String: Int] {
        Dictionary(order.enumerated().map { ($0.element, $0.offset) }, uniquingKeysWith: min)
    }
    var selectedSlot: WorkspaceSlot? { slots.first { $0.id == selectedID } }
    var session: Session { selectedSlot?.session ?? browser }
    var canChangeProject: Bool { browser.canNavigate && slots.allSatisfy(\.canClose) }
    var canOpenThread: Bool { projectURL != nil && browser.phase == .ready }

    var savedProject: SavedProject? {
        guard let projectURL else { return nil }
        // During reconnection the native history RPC may still be outstanding.
        // Preserve its known IDs, including the previous selection, until it arrives.
        var ids = pendingRestore?.threads ?? []
        var seen = Set(ids)
        for id in slots.compactMap(\.nativeID) where seen.insert(id).inserted { ids.append(id) }
        let selected: String?
        if let slot = selectedSlot {
            selected = slot.nativeID ?? previousNativeSelection ?? pendingRestore?.selectedThread
        } else {
            selected = pendingRestore?.selectedThread
        }
        let terminals = slots.compactMap { slot -> SavedTerminal? in
            guard !slot.isNativeCodex else { return nil }
            return SavedTerminal(id: slot.id, tool: slot.tool, name: slot.customTitle, sessionID: slot.claude?.sessionID,
                                 presentation: slot.claude != nil ? .transcript : .console)
        }
        let order = slots.compactMap { $0.isNativeCodex ? $0.nativeID : $0.id.uuidString }
        return SavedProject(path: projectURL.path, threads: ids,
                            selectedThread: selectedSlot?.isNativeCodex == true ? selected.flatMap { ids.contains($0) ? $0 : nil } : (selectedSlot == nil ? pendingRestore?.selectedThread : nil),
                            terminals: terminals.isEmpty ? nil : terminals,
                            selectedTerminal: selectedSlot.flatMap { $0.isNativeCodex ? nil : $0.id },
                            tabOrder: pendingRestore?.tabOrder ?? order,
                            historyIndex: historyIndex,
                            historyHome: CodexHistoryStamp.home.path, historyStamp: historyStamp)
    }

    func prepareRestoration(_ saved: SavedProject, stamp: CodexHistoryStamp?) {
        guard projectURL?.path == URL(fileURLWithPath: saved.path).standardizedFileURL.resolvingSymlinksInPath().path else { return }
        for spec in saved.terminals ?? [] where !slots.contains(where: { $0.id == spec.id }) {
            if spec.tool == .claude, spec.presentation != .console, let id = spec.sessionID, UUID(uuidString: id) != nil {
                restoreClaudeTranscript(spec, sessionID: id)
            } else {
                // Restored terminals are live workspace items. Start them as
                // soon as the project is available so their rows never sit in
                // a manual "waiting to launch" state.
                openTerminal(spec.tool, id: spec.id, name: spec.name, select: false, restoring: false)
            }
        }
        if let chosen = saved.selectedTerminal { selectSlot(chosen) }
        if saved.historyHome == CodexHistoryStamp.home.path, let stamp, saved.historyStamp == stamp,
           let index = saved.historyIndex,
           Set(saved.threads).isSubset(of: Set(index.map(\.id))) {
            historyStamp = stamp
            historyIndex = index
        }
        if !saved.threads.isEmpty {
            objectWillChange.send()
            pendingRestore = saved
        }
    }

    private func restoreTabs(from history: [SessionThread]) {
        guard let saved = pendingRestore else { return }
        let keepUserSelection = selectedID != nil
        objectWillChange.send()
        pendingRestore = nil
        let byID = Dictionary(history.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var opened = Set(slots.compactMap(\.nativeID))
        for id in saved.threads {
            // Only reopen IDs returned by this project's cwd-filtered history.
            // This also verifies IDs migrated from the old global preference.
            if let row = byID[id], opened.insert(id).inserted { openSlot(target: row, select: false) }
        }
        if let order = saved.tabOrder {
            let ranks = Self.tabRanks(order)
            slots.sort { ranks[$0.sidebarID, default: .max] < ranks[$1.sidebarID, default: .max] }
        }
        if !keepUserSelection, let chosen = saved.selectedThread {
            selectedID = slots.first { $0.nativeID == chosen }?.id
            attachRestoredSelection()
        }
    }

    func openProject(_ url: URL) {
        let next = url.standardizedFileURL.resolvingSymlinksInPath()
        if next.path == projectURL?.path {
            if browser.phase == .failed { browser.openProject(next) }
            else { refreshHistory() }
            return
        }
        guard canChangeProject else { return }
        var directory: ObjCBool = false
        guard next.isFileURL, FileManager.default.fileExists(atPath: next.path, isDirectory: &directory),
              directory.boolValue else {
            browser.openProject(url)
            return
        }
        for slot in slots { slot.session.close(); slot.terminal?.close(); slot.claude?.close() }
        observers = [:]
        initialActions = [:]
        closing = [:]
        slots = []
        selectedID = nil
        sequence = 0
        pendingRestore = nil
        historyIndex = nil
        previousNativeSelection = nil
        browser.openProject(next)
    }

    func backToList() {
        pendingRestore?.selectedThread = nil
        previousNativeSelection = nil
        selectedID = nil
        refreshHistory()
    }

    func refreshHistory() {
        if browser.phase == .failed, let projectURL { browser.openProject(projectURL) }
        else { browser.refreshThreads() }
    }

    func newThread() {
        guard canOpenThread else { return }
        openSlot(target: nil)
    }

    func displayTitle(for row: SessionThread) -> String {
        slots.first { $0.nativeID == row.id }?.customTitle ?? row.title
    }

    @discardableResult
    func openTerminal(_ tool: WorkbenchTool, id: UUID = UUID(), name: String? = nil, select: Bool = true,
                      initialPrompt: String? = nil, restoring: Bool = false) -> UUID? {
        guard let projectURL else { return nil }
        sequence += 1
        let terminal = ToolTerminal(tool: tool, projectURL: projectURL, id: id)
        let slot = WorkspaceSlot(id: id, session: Session(), target: nil, sequence: sequence,
                                 terminal: terminal, customTitle: name)
        slots.append(slot)
        observers[id] = terminal.objectWillChange.sink { [weak self] _ in self?.scheduleUIUpdate() }
        if select { selectSlot(id) }
        terminal.start(initialPrompt: initialPrompt, restoring: restoring)
        return id
    }

    var splitTerminal: ToolTerminal? {
        slots.first { $0.id == splitTerminalID }?.terminal
    }

    func prepareSplitShell() {
        if let splitTerminalID, splitTerminalID != selectedID, splitTerminal != nil { return }
        if let existing = slots.first(where: { $0.id != selectedID && $0.terminal?.tool == .shell }) {
            splitTerminalID = existing.id
        } else {
            splitTerminalID = openTerminal(.shell, select: false)
        }
    }

    func placeInSplit(_ id: UUID) {
        guard let slot = slots.first(where: { $0.id == id }), slot.terminal != nil else { return }
        if selectedID == id {
            previousNativeSelection = previousNativeSelection ?? slot.nativeID
            selectedID = slots.first(where: { $0.id != id })?.id
            attachRestoredSelection()
        }
        splitTerminalID = id
    }

    private func restoreClaudeTranscript(_ spec: SavedTerminal, sessionID: String) {
        guard let projectURL else { return }
        sequence += 1
        let claude = ClaudeSession(projectURL: projectURL, resumeID: sessionID)
        slots.append(WorkspaceSlot(id: spec.id, session: Session(), target: nil, sequence: sequence,
                                   claude: claude, customTitle: spec.name))
        observers[spec.id] = claude.objectWillChange.sink { [weak self] _ in self?.scheduleUIUpdate() }
    }

    func newCodexSession(whenReady action: @escaping (Session) -> Void) {
        guard canOpenThread else { return }
        openSlot(target: nil)
        guard let slot = selectedSlot else { return }
        let id = slot.id
        initialActions[id] = slot.session.$phase.receive(on: DispatchQueue.main).sink { [weak self, weak session = slot.session] _ in
            guard let self, let session else { return }
            if session.canSend {
                self.initialActions[id] = nil
                action(session)
            } else if session.phase == .failed { self.initialActions[id] = nil }
        }
    }

    func rename(slotID: UUID?, nativeID: String?, to title: String, completion: @escaping (String?) -> Void) {
        let name = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { completion("请输入会话名称。"); return }
        let slot = slots.first { slotID != nil && $0.id == slotID || nativeID != nil && $0.nativeID == nativeID }
        let setTitle = { [weak self] in
            if let self, let id = slot?.id, let index = self.slots.firstIndex(where: { $0.id == id }) {
                self.slots[index].customTitle = name
            }
        }
        if let id = slot?.nativeID ?? nativeID {
            let client = slot?.session.threadID == id ? slot?.session : nil
            (client ?? browser).renameThread(id, to: name) { [weak self] problem in
                if problem == nil { setTitle(); self?.refreshHistory() }
                completion(problem)
            }
        } else { setTitle(); completion(nil) }
    }

    func resumeThread(_ id: String) {
        // Reserve the target ID before connecting: repeated clicks during
        // initialization must never create two writers for the same history.
        if let existing = slots.first(where: { $0.target?.id == id || $0.session.threadID == id }) {
            if existing.session.threadID == nil && existing.session.phase == .failed,
               let projectURL, let target = existing.target {
                existing.session.openProject(projectURL, destination: .resume(target))
            }
            selectSlot(existing.id)
            return
        }
        // Each native slot connects independently, including clicks on a restored index.
        guard let row = history.first(where: { $0.id == id }) else { return }
        openSlot(target: row)
    }

    private func openSlot(target: SessionThread?, select: Bool = true) {
        guard let projectURL else { return }
        sequence += 1
        let client = Session()
        let slot = WorkspaceSlot(id: UUID(), session: client, target: target, sequence: sequence)
        slots.append(slot)
        observers[slot.id] = client.objectWillChange.sink { [weak self] _ in self?.scheduleUIUpdate() }
        if let target, !select {
            client.prepareRestoredTab(target, via: browser)
        } else {
            if select { selectSlot(slot.id) }
            client.openProject(projectURL, destination: target.map(SessionDestination.resume) ?? .newThread)
        }
    }

    func setCurrentProject(_ current: Bool) {
        isCurrentProject = current
        if current { attachRestoredSelection() }
    }

    private func attachRestoredSelection() {
        guard isCurrentProject, let slot = selectedSlot, slot.session.isRestoredTab,
              let target = slot.target, let projectURL else { return }
        slot.session.openProject(projectURL, destination: .resume(target))
    }

    func selectSlot(_ id: UUID) {
        guard let slot = slots.first(where: { $0.id == id }) else { return }
        previousNativeSelection = selectedSlot?.nativeID ?? previousNativeSelection
        selectedID = id
        attachRestoredSelection()
        // A restored terminal from an older saved layout may still carry the
        // pre-launch marker. Selecting it should attach immediately.
        if let terminal = slot.terminal, terminal.statusText == "等待启动" {
            terminal.start()
        }
    }

    func closeSlot(_ id: UUID) {
        guard let i = slots.firstIndex(where: { $0.id == id }), slots[i].canClose else { return }
        let slot = slots.remove(at: i)
        if let id = slot.nativeID {
            pendingRestore?.threads.removeAll { $0 == id }
            if pendingRestore?.selectedThread == id { pendingRestore?.selectedThread = nil }
        }
        pendingRestore?.tabOrder?.removeAll { $0 == slot.sidebarID }
        if splitTerminalID == id { splitTerminalID = nil }
        initialActions[id] = nil
        closing[id] = nil
        observers[id] = nil
        slot.session.close()
        slot.terminal?.close()
        slot.claude?.close()
        if selectedID == id {
            selectedID = slots.isEmpty ? nil : slots[min(i, slots.count - 1)].id
            attachRestoredSelection()
        }
        refreshHistory()
    }

    func requestClose(_ id: UUID) {
        guard let slot = slots.first(where: { $0.id == id }) else { return }
        if slot.canClose { closeSlot(id); return }
        if let claude = slot.claude {
            if closing[id] == nil {
                closing[id] = claude.$isRunning.first(where: { !$0 }).receive(on: DispatchQueue.main).sink { [weak self] _ in self?.closeSlot(id) }
            }
            claude.stop()
            return
        }
        initialActions[id] = nil
        if closing[id] == nil {
            closing[id] = slot.session.$phase.receive(on: DispatchQueue.main).sink { [weak self, weak session = slot.session] _ in
                guard let self, let session else { return }
                if session.canNavigate { self.closeSlot(id) }
                else if session.phase == .running || session.phase == .waiting { session.stop() }
            }
        } else { slot.session.stop() }
    }
}
