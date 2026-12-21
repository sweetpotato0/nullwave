import Foundation
import Combine

enum WorkspaceAttention: Equatable {
    case approval
    case response
}

@MainActor
struct WorkspaceSlot: Identifiable {
    let id: UUID
    var session: Session
    fileprivate let target: SessionThread?
    fileprivate let sequence: Int
    var terminal: ToolTerminal? = nil
    var claude: ClaudeSession? = nil
    var isCodexTUI = false
    var customTitle: String? = nil
    var isCollaborationAgent = false
    var scheduledTaskID: UUID? = nil
    fileprivate var createdThreadID: String? = nil
    var tool: WorkbenchTool { claude != nil ? .claude : (terminal?.tool ?? .codex) }
    var isNativeCodex: Bool { claude == nil && (terminal == nil || isCodexTUI) }
    var messages: [SessionMessage] { isCodexTUI ? session.messages : (claude?.messages ?? session.messages) }
    var phase: SessionPhase {
        terminal?.badgePhase ?? claude?.phase ?? session.phase
    }
    var attention: WorkspaceAttention? {
        if claude?.approval != nil || session.approval != nil { return .approval }
        if session.userInputPrompt != nil || session.mcpElicitationPrompt != nil { return .response }
        guard let terminal, terminal.badgePhase == .waiting else {
            return session.phase == .waiting ? .response : nil
        }
        let status = terminal.badgeStatus.localizedLowercase
        if status.contains("授权") || status.contains("permission") || status.contains("approval") {
            return .approval
        }
        return .response
    }

    var isCompleted: Bool {
        guard attention == nil, phase != .running, phase != .waiting, phase != .failed else { return false }
        if terminal == nil && claude == nil && session.isRestoredTab { return false }
        let status = activityStatusText.localizedLowercase
        return status.contains("已完成") || status.contains("completed") || status == "已退出（0）"
    }

    var title: String {
        if let customTitle { return customTitle }
        if let claude { return claude.prompts.first.map { String($0.prefix(60)) } ?? "Claude Code" }
        if isCodexTUI {
            if let name = threadSummary?.title, name != "新会话" { return name }
            if let prompt = session.messages.first(where: { $0.role == "user" }) {
                return String(prompt.text.prefix(60))
            }
            return "新会话 \(sequence)"
        }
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
    var nativeID: String? { session.threadID ?? target?.id ?? createdThreadID }
    var workingDirectory: URL? {
        if let claude { return claude.projectURL }
        if isCodexTUI {
            return session.workingDirectory ?? threadSummary?.workingDirectory ?? session.projectURL
        }
        guard terminal == nil else { return nil }
        return session.workingDirectory ?? threadSummary?.workingDirectory ?? session.projectURL
    }
    // A newly created slot keeps its UUID when its first native ID arrives.
    var sidebarID: String { target?.id ?? id.uuidString }
    fileprivate var orderID: String { nativeID ?? sidebarID }
    var conversationID: String? {
        claude?.sessionID ?? terminal?.conversationID ?? nativeID
    }
    var contextMenuSessionID: String { conversationID ?? id.uuidString.lowercased() }

    var canClose: Bool { claude.map { !$0.isRunning } ?? (terminal != nil || session.canNavigate) }

    var promptMessages: [SessionMessage] {
        if isCodexTUI { return messages.filter { $0.role == "user" } }
        if let terminal {
            return terminal.prompts.enumerated().map { SessionMessage(id: "input-\($0.offset)", role: "user", text: $0.element) }
        }
        return messages.filter { $0.role == "user" }
    }
}

@MainActor
private protocol StreamingSession: ObservableObject {
    var publishingStream: Bool { get }
}

extension Session: StreamingSession {}
extension ClaudeSession: StreamingSession {}
extension ToolTerminal: StreamingSession {}

@MainActor
final class Workspace: ObservableObject {
    var statusInvalidated: (() -> Void)?
    @Published private(set) var slots: [WorkspaceSlot] = [] {
        didSet { statusInvalidated?() }
    }
    @Published private(set) var selectedID: UUID?
    @Published private(set) var splitTerminalID: UUID?
    @Published private(set) var codexTUISwitchState: CodexTUISwitchState = .idle

    // The directory browser supplies history for restored read-only tabs until a
    // selected tab takes over a connection as its live writer.
    @Published private(set) var browser = Session()
    private var browserObserver: AnyCancellable?
    private var observers: [UUID: AnyCancellable] = [:]
    private var codexTUITerminalObservers: [UUID: AnyCancellable] = [:]
    private var initialActions: [UUID: AnyCancellable] = [:]
    private var closing: [UUID: AnyCancellable] = [:]
    private var retiringSlots: [UUID: WorkspaceSlot] = [:]
    private var sequence = 0
    private var pendingRestore: SavedProject?
    @Published private var historyIndex: [SessionThread]?
    private var historyByID: [String: SessionThread] = [:]
    private var sidebarOrder: [String] = []
    @Published private var dismissedThreads: Set<String> = []
    @Published private var archivedThreads: Set<String> = []
    private var archivedSessionEntries: [String: SessionThread] = [:]
    private var assignedThreads: [String: SessionThread] = [:]
    private var movedThreadIDs: Set<String> = []
    private var pendingArchivedThreadRestore: Set<String> = []
    private var archivedTerminals: [SavedTerminal] = []
    private var collaborationThreadIDs: Set<String> = []
    private var historyStamp: CodexHistoryStamp?
    private var requestedStamp: CodexHistoryStamp?
    private var isCurrentProject = true
    private var previousNativeSelection: String?
    private var uiUpdateScheduled = false
    private var previewUpdate: Task<Void, Never>?
    private var codexTUISwitchTask: Task<Void, Never>?
    private var codexTUISlotID: UUID?
    private var codexTUICommandHint: CodexTUICommandHint?

    // Live transcripts observe their session directly. Share one trailing
    // preview refresh across background streams. Any prompt, approval or other
    // state change refreshes the whole workspace on the next run-loop turn.
    private func scheduleUIUpdate(backgroundStream: Bool = false) {
        guard !uiUpdateScheduled else { return }
        if backgroundStream {
            guard previewUpdate == nil else { return }
            previewUpdate = Task { [weak self] in
                try? await Task.sleep(nanoseconds: 200_000_000)
                guard !Task.isCancelled, let self else { return }
                self.previewUpdate = nil
                self.objectWillChange.send()
            }
            return
        }
        previewUpdate?.cancel()
        previewUpdate = nil
        uiUpdateScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.uiUpdateScheduled = false
            self.objectWillChange.send()
        }
    }

    init() {
        configureBrowser(browser)
    }

    private func configureBrowser(_ session: Session) {
        session.historyWillLoad = { [weak self, weak session] in
            guard let self, self.browser === session else { return }
            self.requestedStamp = CodexHistoryStamp.current()
        }
        session.historyDidLoad = { [weak self, weak session] rows in
            guard let self, let session, self.browser === session else { return }
            self.historyStamp = self.requestedStamp
            self.restoreTabs(from: rows)
            self.replaceHistory(rows)
        }
        browserObserver = session.objectWillChange.sink { [weak self, weak session] _ in
            guard let self, self.browser === session else { return }
            self.scheduleUIUpdate()
        }
    }

    /// Move an initialized history transport into a session slot. A replacement
    /// browser keeps the project index available while the selected chat resumes.
    private func replaceBrowserAfterPromotion(_ project: URL) {
        browser.historyWillLoad = nil
        browser.historyDidLoad = nil
        browserObserver = nil
        let replacement = Session()
        replacement.openProject(project)
        browser = replacement
        configureBrowser(replacement)
    }

    @discardableResult
    private func promoteBrowser(_ transport: Session, into slotID: UUID, target: SessionThread) -> Bool {
        guard browser === transport,
              transport.canPromoteHistoryTransport,
              let projectURL,
              transport.projectURL == projectURL,
              let index = slots.firstIndex(where: { $0.id == slotID }) else { return false }
        if slots[index].session !== transport {
            transport.preserveRestoredTranscript(from: slots[index].session, threadID: target.id)
            slots[index].session.close(force: true)
            slots[index].session = transport
            observers[slotID] = observe(transport, for: slotID)
        }
        replaceBrowserAfterPromotion(projectURL)
        transport.resumeThread(target.id, summary: target)
        return true
    }

    var projectURL: URL? { browser.projectURL }
    var history: [SessionThread] { historyIndex ?? [] }
    func historyThread(id: String) -> SessionThread? { historyByID[id] }
    var sidebarLoadError: String? {
        browser.historyLoadError ?? (browser.phase == .failed ? browser.errorMessage : nil)
    }
    var sidebarEntriesAreLoading: Bool { historyIndex == nil && sidebarLoadError == nil }
    var sidebarSelectedID: String? { selectedSlot?.sidebarID ?? pendingRestore?.selectedThread }
    private var hiddenCollaborationThreadIDs: Set<String> {
        collaborationThreadIDs.union(slots.filter(\.isCollaborationAgent).compactMap(\.nativeID))
    }

    /// A nil list keeps a cold launch from presenting a terminal-only subset.
    var sidebarEntries: [SidebarEntry]? {
        guard historyIndex != nil || sidebarLoadError != nil || !assignedThreads.isEmpty else { return nil }
        let live = Dictionary(slots.filter { !$0.isCollaborationAgent }.map { ($0.orderID, $0) }, uniquingKeysWith: { first, _ in first })
        var terminalThreadIDs = Set(slots.compactMap { slot -> String? in
            guard slot.terminal?.tool == .codex else { return nil }
            return slot.terminal?.codexSessionID
        })
        terminalThreadIDs.formUnion(archivedTerminals.compactMap(\.codexSessionID))
        return sidebarOrder.compactMap { id in
            guard !hiddenCollaborationThreadIDs.contains(id) else { return nil }
            guard !movedThreadIDs.contains(id) else { return nil }
            if let slot = live[id] { return .live(slot) }
            guard !terminalThreadIDs.contains(id) else { return nil }
            guard !dismissedThreads.contains(id), !archivedThreads.contains(id) else { return nil }
            if let row = assignedThreads[id] { return .saved(row) }
            guard let row = historyByID[id] else { return nil }
            return .saved(row)
        }
    }

    /// Codex sorts thread/list by activity. Keep existing positions and append discoveries once.
    private func replaceHistory(_ rows: [SessionThread]) {
        historyByID = Dictionary(rows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let live = Set(slots.map(\.orderID)).union(retiringSlots.values.map(\.orderID))
        sidebarOrder.removeAll {
            historyByID[$0] == nil && !assignedThreads.keys.contains($0)
                && !live.contains($0) && !dismissedThreads.contains($0)
        }
        var known = Set(sidebarOrder)
        for row in rows where !hiddenCollaborationThreadIDs.contains(row.id)
            && !movedThreadIDs.contains(row.id) && known.insert(row.id).inserted {
            sidebarOrder.append(row.id)
        }
        historyIndex = rows
        let readyToRestore = pendingArchivedThreadRestore.intersection(historyByID.keys)
        for id in readyToRestore {
            pendingArchivedThreadRestore.remove(id)
            resumeThread(id)
        }
    }

    private func addSlot(_ slot: WorkspaceSlot) {
        if !slot.isCollaborationAgent, !sidebarOrder.contains(slot.orderID) { sidebarOrder.append(slot.orderID) }
        slots.append(slot)
    }

    private func markCollaborationSession(_ id: UUID) {
        guard let index = slots.firstIndex(where: { $0.id == id }) else { return }
        slots[index].isCollaborationAgent = true
        if let threadID = slots[index].nativeID { collaborationThreadIDs.insert(threadID) }
        let sidebarID = slots[index].sidebarID
        let orderID = slots[index].orderID
        sidebarOrder.removeAll { $0 == sidebarID || $0 == orderID }
        objectWillChange.send()
    }

    func reorderSidebarEntry(_ entryID: String, relativeTo targetID: String, before: Bool) {
        guard entryID != targetID,
              let rows = sidebarEntries,
              let entry = rows.first(where: { $0.id == entryID }),
              let target = rows.first(where: { $0.id == targetID }) else { return }
        let movingID = Self.orderID(for: entry)
        let targetOrderID = Self.orderID(for: target)
        guard let reordered = Self.reorderedSidebarOrder(sidebarOrder, moving: movingID,
                                                          relativeTo: targetOrderID, before: before) else { return }
        sidebarOrder = reordered
        sortSlots(by: sidebarOrder)
        objectWillChange.send()
    }

    func moveSidebarEntryToEnd(_ entryID: String) {
        guard let entry = sidebarEntries?.first(where: { $0.id == entryID }) else { return }
        let movingID = Self.orderID(for: entry)
        guard let index = sidebarOrder.firstIndex(of: movingID), index < sidebarOrder.count - 1 else { return }
        sidebarOrder.remove(at: index)
        sidebarOrder.append(movingID)
        sortSlots(by: sidebarOrder)
        objectWillChange.send()
    }

    private func sortSlots(by order: [String]) {
        let ranks = Self.tabRanks(order)
        let previousRanks = Dictionary(slots.enumerated().map { ($0.element.id, $0.offset) }, uniquingKeysWith: min)
        slots.sort {
            let left = ranks[$0.orderID, default: .max]
            let right = ranks[$1.orderID, default: .max]
            return left == right
                ? previousRanks[$0.id, default: .max] < previousRanks[$1.id, default: .max]
                : left < right
        }
    }

    func removeSavedThreadForMove(_ id: String) -> SessionThread? {
        guard !slots.contains(where: { $0.nativeID == id }),
              let row = assignedThreads[id] ?? historyByID[id] else { return nil }
        assignedThreads.removeValue(forKey: id)
        movedThreadIDs.insert(id)
        sidebarOrder.removeAll { $0 == id }
        pendingRestore?.threads.removeAll { $0 == id }
        if pendingRestore?.selectedThread == id { pendingRestore?.selectedThread = nil }
        objectWillChange.send()
        return row
    }

    func acceptMovedThread(_ row: SessionThread, relativeTo targetID: String?, before: Bool) {
        movedThreadIDs.remove(row.id)
        dismissedThreads.remove(row.id)
        archivedThreads.remove(row.id)
        archivedSessionEntries.removeValue(forKey: row.id)
        assignedThreads[row.id] = row
        sidebarOrder.removeAll { $0 == row.id }
        let targetOrderID = targetID.flatMap { id in
            sidebarEntries?.first(where: { $0.id == id }).map { Self.orderID(for: $0) }
        } ?? targetID
        if let targetOrderID, let target = sidebarOrder.firstIndex(of: targetOrderID) {
            sidebarOrder.insert(row.id, at: target + (before ? 0 : 1))
        } else {
            sidebarOrder.append(row.id)
        }
        objectWillChange.send()
    }

    private static func orderID(for entry: SidebarEntry) -> String {
        switch entry {
        case .live(let slot): slot.orderID
        case .saved(let row): row.id
        }
    }

    static func reorderedSidebarOrder(_ order: [String], moving movingID: String,
                                      relativeTo targetID: String, before: Bool) -> [String]? {
        guard movingID != targetID, let source = order.firstIndex(of: movingID),
              order.contains(targetID) else { return nil }
        var result = order
        result.remove(at: source)
        guard let target = result.firstIndex(of: targetID) else { return nil }
        result.insert(movingID, at: target + (before ? 0 : 1))
        return result
    }

    private static func tabRanks(_ order: [String]) -> [String: Int] {
        Dictionary(order.enumerated().map { ($0.element, $0.offset) }, uniquingKeysWith: min)
    }
    var selectedSlot: WorkspaceSlot? { slots.first { $0.id == selectedID } }
    var outputTPS: Double {
        guard let slot = selectedSlot else { return browser.outputTPS }
        if let terminal = slot.terminal { return terminal.outputTPS }
        return slot.claude?.outputTPS ?? slot.session.outputTPS
    }
    var outputTPSIsEstimated: Bool {
        guard let slot = selectedSlot else { return browser.outputTPSIsEstimated }
        if let terminal = slot.terminal { return terminal.outputTPSIsEstimated }
        return slot.claude?.outputTPSIsEstimated ?? slot.session.outputTPSIsEstimated
    }
    var session: Session { selectedSlot?.session ?? browser }
    var codexTUISwitchMessage: String? { codexTUISwitchState.message }
    var shouldShowCodexTUISwitchControl: Bool {
        guard let slot = selectedSlot, slot.isNativeCodex else { return false }
        switch codexTUISwitchState {
        case .idle: return true
        case .failed: return codexTUISlotID == slot.id
        case .waitingForTurn, .handingOff, .active, .returning, .restoringWorkbench:
            return codexTUISlotID == slot.id && slot.terminal == nil
        }
    }
    var canChangeProject: Bool { browser.canNavigate && slots.allSatisfy(\.canClose) }
    var canOpenThread: Bool { projectURL != nil && browser.phase == .ready }
    var hasExecutingSessions: Bool {
        slots.contains { $0.phase == .running || $0.phase == .waiting }
            || retiringSlots.values.contains { $0.phase == .running || $0.phase == .waiting }
    }

    var savedProject: SavedProject? {
        guard let projectURL else { return nil }
        let hiddenCollaborationIDs = hiddenCollaborationThreadIDs
        // During reconnection the native history RPC may still be outstanding.
        // Preserve its known IDs, including the previous selection, until it arrives.
        var ids = (pendingRestore?.threads ?? []).filter { !hiddenCollaborationIDs.contains($0) }
        var seen = Set(ids)
        for slot in slots where !slot.isCollaborationAgent {
            if let id = slot.nativeID, seen.insert(id).inserted { ids.append(id) }
        }
        let selected: String?
        if let slot = selectedSlot, !slot.isCollaborationAgent {
            selected = slot.nativeID ?? previousNativeSelection ?? pendingRestore?.selectedThread
        } else {
            selected = pendingRestore?.selectedThread
        }
        let terminals = slots.filter { !$0.isCollaborationAgent }.compactMap { slot -> SavedTerminal? in
            guard !slot.isNativeCodex else { return nil }
            return SavedTerminal(id: slot.id, tool: slot.tool, name: slot.customTitle, sessionID: slot.claude?.sessionID,
                                 presentation: slot.claude != nil ? .transcript : .console,
                                 codexSessionID: slot.terminal?.codexSessionID,
                                 antigravitySessionID: slot.terminal?.antigravitySessionID,
                                 kimiSessionID: slot.terminal?.kimiSessionID)
        }
        let order = slots.filter { !$0.isCollaborationAgent }.compactMap { $0.isNativeCodex ? $0.nativeID : $0.id.uuidString }
        return SavedProject(path: projectURL.path, threads: ids,
                            selectedThread: selectedSlot?.isNativeCodex == true && selectedSlot?.isCollaborationAgent == false
                                ? selected.flatMap { ids.contains($0) ? $0 : nil }
                                : (selectedSlot == nil ? pendingRestore?.selectedThread : nil),
                            terminals: terminals.isEmpty ? nil : terminals,
                            selectedTerminal: selectedSlot.flatMap { $0.isNativeCodex || $0.isCollaborationAgent ? nil : $0.id },
                            tabOrder: pendingRestore?.tabOrder?.filter { !hiddenCollaborationIDs.contains($0) } ?? order,
                            sidebarOrder: sidebarOrder.filter { !hiddenCollaborationIDs.contains($0) },
                            historyIndex: historyIndex?.filter { !hiddenCollaborationIDs.contains($0.id) },
                            historyHome: CodexHistoryStamp.home.path, historyStamp: historyStamp,
                            assignedThreads: assignedThreads.isEmpty ? nil : assignedThreads.values.sorted { $0.id < $1.id },
                            movedThreadIDs: movedThreadIDs.isEmpty ? nil : movedThreadIDs.sorted(),
                            dismissedThreads: dismissedThreads.isEmpty ? nil : dismissedThreads.sorted(),
                            archivedThreads: archivedThreads.isEmpty ? nil : archivedThreads.sorted(),
                            archivedSessionEntries: archivedSessionEntries.values.sorted { $0.id < $1.id },
                            archivedTerminals: archivedTerminals.isEmpty ? nil : archivedTerminals,
                            collaborationThreadIDs: hiddenCollaborationIDs.isEmpty ? nil : hiddenCollaborationIDs.sorted())
    }

    func prepareRestoration(_ saved: SavedProject, stamp: CodexHistoryStamp?) {
        guard projectURL?.path == URL(fileURLWithPath: saved.path).standardizedFileURL.resolvingSymlinksInPath().path else { return }
        var saved = saved
        let collaborationIDs = Set(saved.collaborationThreadIDs ?? [])
        if !collaborationIDs.isEmpty {
            saved.threads.removeAll { collaborationIDs.contains($0) }
            saved.tabOrder?.removeAll { collaborationIDs.contains($0) }
            saved.sidebarOrder?.removeAll { collaborationIDs.contains($0) }
            saved.historyIndex?.removeAll { collaborationIDs.contains($0.id) }
            if let selected = saved.selectedThread, collaborationIDs.contains(selected) {
                saved.selectedThread = nil
            }
        }
        dismissedThreads = Set(saved.dismissedThreads ?? [])
        archivedThreads = Set(saved.archivedThreads ?? [])
        assignedThreads = Dictionary((saved.assignedThreads ?? []).map { ($0.id, $0) },
                                     uniquingKeysWith: { _, newest in newest })
        movedThreadIDs = Set(saved.movedThreadIDs ?? [])
        archivedSessionEntries = Dictionary((saved.archivedSessionEntries ?? []).map { ($0.id, $0) },
                                            uniquingKeysWith: { _, newest in newest })
        archivedTerminals = saved.archivedTerminals ?? []
        collaborationThreadIDs = Set(saved.collaborationThreadIDs ?? [])
        let localTools = (saved.terminals ?? []).map { $0.id.uuidString }
        var legacyOrder = saved.tabOrder ?? (localTools + saved.threads)
        if saved.sidebarOrder == nil, saved.historyHome == CodexHistoryStamp.home.path {
            legacyOrder += (saved.historyIndex ?? []).map(\.id)
        }
        var known = Set<String>()
        sidebarOrder = (saved.sidebarOrder ?? legacyOrder).filter {
            !collaborationThreadIDs.contains($0) && known.insert($0).inserted
        }
        let codexTerminals = (saved.terminals ?? []).filter { $0.tool == .codex }
        for spec in (saved.terminals ?? []).filter({ !archivedTerminals.contains($0) }) where !slots.contains(where: { $0.id == spec.id }) {
            if spec.tool == .claude, spec.presentation != .console, let id = spec.sessionID, UUID(uuidString: id) != nil {
                restoreClaudeTranscript(spec, sessionID: id)
            } else {
                // Recreate the row and session identity now. A dormant tab
                // needs neither a CLI process nor a WebKit renderer.
                let recoverLegacyCodex = spec.tool == .codex && spec.codexSessionID == nil
                    && codexTerminals.count == 1 && saved.selectedTerminal == spec.id
                openTerminal(spec.tool, id: spec.id, name: spec.name, codexSessionID: spec.codexSessionID,
                             antigravitySessionID: spec.antigravitySessionID,
                             kimiSessionID: spec.kimiSessionID,
                             select: false, deferred: true,
                             legacyThreadIDs: recoverLegacyCodex ? Set(saved.historyIndex?.map(\.id) ?? []) : nil)
            }
        }
        if let chosen = saved.selectedTerminal { selectSlot(chosen) }
        if saved.historyHome == CodexHistoryStamp.home.path, let stamp, saved.historyStamp == stamp,
           let index = saved.historyIndex,
           Set(saved.threads).isSubset(of: Set(index.map(\.id))) {
            historyStamp = stamp
            replaceHistory(index)
        }
        if !saved.threads.isEmpty {
            objectWillChange.send()
            pendingRestore = saved
            if let cachedHistory = historyIndex {
                restoreTabs(from: cachedHistory)
            }
        }
    }

    private func restoreTabs(from history: [SessionThread]) {
        guard let saved = pendingRestore else { return }
        let keepUserSelection = selectedID != nil
        objectWillChange.send()
        pendingRestore = nil
        let byID = Dictionary(history.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var opened = Set(slots.compactMap(\.nativeID))
        for id in saved.threads where !dismissedThreads.contains(id) && !archivedThreads.contains(id) {
            // Only reopen IDs returned by this project's cwd-filtered history.
            // This also verifies IDs migrated from the old global preference.
            if let row = byID[id], opened.insert(id).inserted {
                _ = openSlot(target: row, select: false)
            }
        }
        if let order = sidebarOrder.isEmpty ? (saved.sidebarOrder ?? saved.tabOrder) : sidebarOrder {
            let ranks = Self.tabRanks(order)
            let previousRanks = Dictionary(slots.enumerated().map { ($0.element.id, $0.offset) }, uniquingKeysWith: min)
            slots.sort {
                let left = ranks[$0.orderID, default: .max]
                let right = ranks[$1.orderID, default: .max]
                return left == right
                    ? previousRanks[$0.id, default: .max] < previousRanks[$1.id, default: .max]
                    : left < right
            }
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
        resetCodexTUISwitch()
        for slot in slots { slot.session.close(); slot.terminal?.close(); slot.claude?.close() }
        codexTUITerminalObservers = [:]
        observers = [:]
        initialActions = [:]
        for slot in retiringSlots.values {
            slot.session.close(force: true)
            slot.claude?.close()
        }
        closing = [:]
        retiringSlots = [:]
        slots = []
        selectedID = nil
        sequence = 0
        pendingRestore = nil
        historyIndex = nil
        historyByID = [:]
        sidebarOrder = []
        collaborationThreadIDs = []
        dismissedThreads = []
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
        // Each tab owns its own app-server connection and can open immediately.
        guard projectURL != nil else { return }
        openSlot(target: nil)
    }

    /// Open an independent conversation without changing the desktop's selection.
    func openBackgroundAgent(_ tool: WorkbenchTool, cli: Bool,
                             projectOverride: URL? = nil,
                             collaborationWorkspaceMode: String? = nil,
                             collaborationFileWriteMode: String? = nil,
                             collaborationContext: (workspaceID: String, taskID: String,
                                                    agentID: String, runID: String)? = nil,
                             resumeThreadID: String? = nil) -> WorkspaceSlot? {
        guard projectURL != nil, tool != .shell else { return nil }
        if cli {
            guard let id = openTerminal(tool, select: false) else { return nil }
            return slots.first { $0.id == id }
        }
        switch tool {
        case .codex:
            guard let projectURL else { return nil }
            let workingDirectory = projectOverride?.standardizedFileURL.resolvingSymlinksInPath() ?? projectURL
            if let resumeThreadID,
               let existing = slots.first(where: {
                   $0.nativeID == resumeThreadID && $0.terminal == nil && $0.claude == nil
               }),
               existing.workingDirectory?.standardizedFileURL.resolvingSymlinksInPath() == workingDirectory {
                existing.session.collaborationWorkspaceMode = collaborationWorkspaceMode
                existing.session.collaborationFileWriteMode = collaborationFileWriteMode
                existing.session.collaborationContext = collaborationContext
                if collaborationContext != nil { markCollaborationSession(existing.id) }
                return existing
            }
            let session = Session()
            session.collaborationWorkspaceMode = collaborationWorkspaceMode
            session.collaborationFileWriteMode = collaborationFileWriteMode
            session.collaborationContext = collaborationContext
            let target = resumeThreadID.map {
                SessionThread(id: $0, title: "任务协作室 Agent", updatedAt: nil, cwd: workingDirectory.path)
            }
            let slot = openSlot(target: target, using: session, select: false,
                                projectOverride: workingDirectory,
                                collaborationAgent: collaborationContext != nil)
            if collaborationContext != nil, let slot { markCollaborationSession(slot.id) }
            return slot
        case .claude:
            guard let projectURL else { return nil }
            let session = ClaudeSession(projectURL: projectURL)
            sequence += 1
            let slot = WorkspaceSlot(id: UUID(), session: Session(), target: nil, sequence: sequence, claude: session)
            addSlot(slot)
            observers[slot.id] = observe(session, for: slot.id)
            return slot
        default: return nil
        }
    }

    func prepareBackgroundAgent(_ slot: WorkspaceSlot) {
        guard let projectURL, slots.contains(where: { $0.id == slot.id && $0.session === slot.session }) else { return }
        if let terminal = slot.terminal {
            terminal.startIfDeferred()
        } else if slot.session.isRestoredTab, slot.session.canNavigate, let target = slot.target {
            slot.session.openProject(projectURL, destination: .resume(target))
        }
    }

    /// Creates or returns the background conversation slot owned by a scheduled
    /// task without changing the user's selected conversation.
    func scheduledTaskSlot(for task: ScheduledTask) -> WorkspaceSlot? {
        guard let projectURL,
              projectURL.path == URL(fileURLWithPath: task.projectPath).standardizedFileURL.resolvingSymlinksInPath().path
        else { return nil }

        if !task.newConversation,
           let index = slots.firstIndex(where: { $0.scheduledTaskID == task.id }) {
            let existing = slots[index]
            if existing.claude != nil, (existing.phase == .failed || existing.phase == .idle) {
                existing.claude?.close()
                let session = ClaudeSession(projectURL: projectURL,
                                            resumeID: task.conversationID ?? existing.claude?.sessionID)
                slots[index].claude = session
                slots[index].customTitle = "定时 · " + task.name
                observers[existing.id] = observe(session, for: existing.id)
                return slots[index]
            }
            if existing.claude == nil, (existing.session.phase == .failed || existing.session.phase == .idle) {
                let target = task.conversationID.map {
                    SessionThread(id: $0, title: "定时 · " + task.name, updatedAt: nil, cwd: projectURL.path)
                }
                existing.session.openProject(projectURL, destination: target.map(SessionDestination.resume) ?? .newThread)
            }
            return existing
        }

        let title = "定时 · " + task.name
        switch task.agent {
        case .codex:
            let target: SessionThread?
            if !task.newConversation, let id = task.conversationID {
                target = SessionThread(id: id, title: title, updatedAt: nil, cwd: projectURL.path)
            } else {
                target = nil
            }
            openSlot(target: target, select: false)
            guard let id = slots.last?.id, let index = slots.firstIndex(where: { $0.id == id }) else { return nil }
            slots[index].customTitle = title
            slots[index].scheduledTaskID = task.id
            if let target {
                slots[index].session.openProject(projectURL, destination: .resume(target))
            }
            return slots[index]
        case .claude:
            sequence += 1
            let session = ClaudeSession(projectURL: projectURL,
                                        resumeID: !task.newConversation ? task.conversationID : nil)
            let slot = WorkspaceSlot(id: UUID(), session: Session(), target: nil, sequence: sequence,
                                     claude: session, customTitle: title)
            addSlot(slot)
            slots[slots.count - 1].scheduledTaskID = task.id
            observers[slot.id] = observe(session, for: slot.id)
            return slots.last
        }
    }

    func openScheduledConversation(id: String, title: String, agent: ScheduledTaskAgent) {
        if let existing = slots.first(where: { $0.conversationID == id }) {
            selectSlot(existing.id)
            return
        }
        guard let projectURL else { return }
        let name = "定时 · " + title
        switch agent {
        case .codex:
            let target = SessionThread(id: id, title: name, updatedAt: nil, cwd: projectURL.path)
            openSlot(target: target, select: true)
        case .claude:
            sequence += 1
            let session = ClaudeSession(projectURL: projectURL, resumeID: id)
            let slot = WorkspaceSlot(id: UUID(), session: Session(), target: nil,
                                     sequence: sequence, claude: session, customTitle: name)
            addSlot(slot)
            observers[slot.id] = observe(session, for: slot.id)
            selectSlot(slot.id)
        }
    }

    func releaseScheduledTaskSlot(_ id: UUID) {
        guard let index = slots.firstIndex(where: { $0.id == id }),
              slots[index].scheduledTaskID != nil,
              selectedID != id else { return }
        let slot = slots.remove(at: index)
        initialActions[id] = nil
        observers[id] = nil
        codexTUITerminalObservers[id] = nil
        slot.session.close(force: true)
        slot.claude?.close()
        refreshHistory()
        objectWillChange.send()
    }

    /// Unbinds a task-owned slot after its configuration changes or the task is
    /// deleted. Selected or busy slots remain open as regular user conversations.
    func retireScheduledTaskSlot(for taskID: UUID) {
        guard let index = slots.firstIndex(where: { $0.scheduledTaskID == taskID }) else { return }
        let current = slots[index]
        let slotID = current.id
        if selectedID == slotID || !current.canClose
            || current.phase == .connecting || current.phase == .running || current.phase == .waiting {
            slots[index].scheduledTaskID = nil
            objectWillChange.send()
            return
        }
        let slot = slots.remove(at: index)
        initialActions[slotID] = nil
        observers[slotID] = nil
        codexTUITerminalObservers[slotID] = nil
        slot.session.close(force: true)
        slot.claude?.close()
        refreshHistory()
        objectWillChange.send()
    }

    /// Show the selected native Codex conversation in the official CLI TUI without
    /// replacing its workspace slot or creating another sidebar row.
    func enterCodexTUI(command: String? = nil) {
        guard codexTUISwitchState == .idle || isFailedCodexTUISwitch else { return }
        resetCodexTUISwitch()
        guard let slot = selectedSlot, slot.isNativeCodex, !slot.isCodexTUI,
              slot.terminal == nil, slot.claude == nil,
              let id = slot.session.threadID, slot.nativeID == id,
              UUID(uuidString: id) != nil else {
            codexTUISwitchState = .failed("请先打开一个已有 ID 的 Codex 工作台会话，再切换到 CLI。")
            return
        }
        codexTUISlotID = slot.id
        codexTUICommandHint = CodexTUICommandHint(command)
        codexTUISwitchState = .waitingForTurn
        waitForCodexTurnToFinish(slotID: slot.id, session: slot.session, threadID: id)
    }

    /// Stop the embedded CLI and reacquire its writer in the same Session object.
    func leaveCodexTUI() {
        if codexTUISwitchState == .waitingForTurn {
            resetCodexTUISwitch()
            return
        }
        guard codexTUISwitchState == .active,
              let slotID = codexTUISlotID,
              let terminal = slots.first(where: { $0.id == slotID })?.terminal,
              slots.first(where: { $0.id == slotID })?.isCodexTUI == true else { return }
        codexTUISwitchState = .returning
        terminal.close()
    }

    private var isFailedCodexTUISwitch: Bool {
        if case .failed = codexTUISwitchState { return true }
        return false
    }

    private func waitForCodexTurnToFinish(slotID: UUID, session: Session, threadID: String) {
        codexTUISwitchTask?.cancel()
        codexTUISwitchTask = Task { @MainActor [weak self, weak session] in
            while !Task.isCancelled {
                guard let self, let session,
                      self.codexTUISlotID == slotID,
                      self.selectedID == slotID,
                      let slot = self.slots.first(where: { $0.id == slotID }),
                      slot.session === session,
                      session.threadID == threadID else {
                    self?.failCodexTUISwitch("会话已切换，已取消 Codex CLI 交接。")
                    return
                }
                guard session.canReadHistory else {
                    if session.phase == .failed {
                        self.failCodexTUISwitch(session.errorMessage ?? "Codex 工作台连接已断开。")
                        return
                    }
                    try? await Task.sleep(nanoseconds: 100_000_000)
                    continue
                }
                if session.isReadOnly {
                    self.failCodexTUISwitch("当前会话由其他 Codex CLI 持有，无法安全切换。")
                    return
                }
                if session.canNavigate {
                    self.beginCodexTUIHandoff(slotID: slotID, session: session, threadID: threadID)
                    return
                }
                if session.phase == .failed {
                    self.failCodexTUISwitch(session.errorMessage ?? "当前 Codex 会话无法交接。")
                    return
                }
                try? await Task.sleep(nanoseconds: 100_000_000)
            }
        }
    }

    private func beginCodexTUIHandoff(slotID: UUID, session: Session, threadID: String) {
        guard let slot = slots.first(where: { $0.id == slotID }),
              slot.session === session, selectedID == slotID,
              let project = slot.workingDirectory ?? projectURL else {
            failCodexTUISwitch("无法确定 Codex 会话的项目目录。")
            return
        }
        codexTUISwitchTask?.cancel()
        codexTUISwitchState = .handingOff
        let handoffStartedAt = ProcessInfo.processInfo.systemUptime
        let openCLI = { [weak self, weak session] in
            guard let self, let session,
                  self.codexTUISlotID == slotID,
                  let index = self.slots.firstIndex(where: { $0.id == slotID }),
                  self.slots[index].session === session,
                  self.selectedID == slotID else { return }
            session.openInCodex { [weak self, weak session] in
                guard let self, let session,
                      self.codexTUISlotID == slotID,
                      let index = self.slots.firstIndex(where: { $0.id == slotID }),
                      self.slots[index].session === session,
                      self.selectedID == slotID else { return false }
                let terminal = ToolTerminal(tool: .codex, projectURL: project, id: slotID,
                                            codexSessionID: threadID, codexTUICommandHint: self.codexTUICommandHint)
                terminal.onReturnToWorkbench = { [weak self] in self?.leaveCodexTUI() }
                terminal.onCodexTUIExit = { [weak self, weak terminal] in
                    guard let self, let terminal else { return }
                    self.codexTUIProcessExited(slotID: slotID, session: session, terminal: terminal,
                                               threadID: threadID)
                }
                self.slots[index].terminal = terminal
                self.slots[index].isCodexTUI = true
                self.codexTUITerminalObservers[slotID] = self.observe(terminal, for: slotID)
                terminal.start()
                guard terminal.isRunning else {
                    self.codexTUITerminalObservers[slotID] = nil
                    self.slots[index].terminal = nil
                    self.slots[index].isCodexTUI = false
                    self.failCodexTUISwitch("Codex CLI 启动失败：" + terminal.statusText)
                    return false
                }
                self.codexTUISwitchState = .active
                self.objectWillChange.send()
                return true
            }
            self.monitorCodexTUIHandoff(slotID: slotID, session: session, startedAt: handoffStartedAt)
        }

        if session.messages.isEmpty, slot.threadSummary?.rolloutPath == nil {
            session.composerRequest("thread/name/set", ["threadId": threadID, "name": slot.title]) { [weak self] _, problem in
                guard let self, self.codexTUISlotID == slotID, self.selectedID == slotID else { return }
                if let problem {
                    self.failCodexTUISwitch("无法保存空会话，尚未切换到 Codex CLI：" + problem)
                    return
                }
                openCLI()
            }
        } else {
            openCLI()
        }
    }

    private func monitorCodexTUIHandoff(slotID: UUID, session: Session, startedAt: TimeInterval) {
        codexTUISwitchTask?.cancel()
        codexTUISwitchTask = Task { @MainActor [weak self, weak session] in
            var sawConnecting = false
            while !Task.isCancelled {
                guard let self, let session, self.codexTUISlotID == slotID else { return }
                if self.slots.first(where: { $0.id == slotID })?.terminal != nil { return }
                if session.phase == .connecting { sawConnecting = true }
                if sawConnecting, session.phase != .connecting {
                    self.failCodexTUISwitch(session.errorMessage ?? "Codex 未确认释放工作台 writer。")
                    return
                }
                if ProcessInfo.processInfo.systemUptime - startedAt > 30 {
                    self.failCodexTUISwitch("等待 Codex 工作台释放 writer 超时。")
                    return
                }
                try? await Task.sleep(nanoseconds: 100_000_000)
            }
        }
    }

    private func codexTUIProcessExited(slotID: UUID, session: Session, terminal: ToolTerminal,
                                       threadID: String) {
        guard let index = slots.firstIndex(where: { $0.id == slotID }),
              slots[index].session === session, slots[index].terminal === terminal,
              slots[index].isCodexTUI, codexTUISlotID == slotID else { return }
        codexTUITerminalObservers[slotID] = nil
        slots[index].terminal = nil
        slots[index].isCodexTUI = false
        codexTUISwitchState = .restoringWorkbench
        restoreCodexWorkbenchWriter(slotID: slotID, session: session, threadID: threadID)
    }

    private func restoreCodexWorkbenchWriter(slotID: UUID, session: Session, threadID: String) {
        codexTUISwitchTask?.cancel()
        codexTUISwitchTask = Task { @MainActor [weak self, weak session] in
            var retryCount = 0
            var firstRetryAt: TimeInterval?
            while !Task.isCancelled {
                guard let self, let session, self.codexTUISlotID == slotID,
                      self.slots.first(where: { $0.id == slotID })?.session === session else { return }
                guard session.threadID == threadID else {
                    if session.phase == .failed {
                        self.failCodexTUISwitch(session.errorMessage ?? "无法恢复原 Codex 会话。")
                        return
                    }
                    try? await Task.sleep(nanoseconds: 100_000_000)
                    continue
                }
                if session.canSend {
                    self.resetCodexTUISwitch()
                    self.objectWillChange.send()
                    return
                }
                if session.phase == .failed {
                    self.failCodexTUISwitch(session.errorMessage ?? "无法重新获取 Codex 会话 writer。")
                    return
                }
                if session.isReadOnly, session.canNavigate, session.canReadHistory {
                    let now = ProcessInfo.processInfo.systemUptime
                    if firstRetryAt == nil { firstRetryAt = now }
                    guard now - (firstRetryAt ?? now) < 30 else {
                        self.failCodexTUISwitch("会话仍由另一个 Codex writer 持有，工作台暂时保持只读。")
                        return
                    }
                    if retryCount == 0 || now - (firstRetryAt ?? now) >= Double(retryCount) * 1.5 {
                        retryCount += 1
                        session.retryWriting()
                    }
                }
                try? await Task.sleep(nanoseconds: 150_000_000)
            }
        }
    }

    private func failCodexTUISwitch(_ message: String) {
        codexTUISwitchTask?.cancel()
        codexTUISwitchTask = nil
        codexTUISwitchState = .failed(message)
        objectWillChange.send()
    }

    private func resetCodexTUISwitch() {
        codexTUISwitchTask?.cancel()
        codexTUISwitchTask = nil
        codexTUISlotID = nil
        codexTUICommandHint = nil
        codexTUISwitchState = .idle
    }

    private func cancelCodexTUISwitch(for slotID: UUID) {
        guard codexTUISlotID == slotID else { return }
        resetCodexTUISwitch()
        codexTUITerminalObservers[slotID] = nil
    }

    enum FileReferenceTarget {
        case restoring
        case connecting(WorkspaceSlot)
        case occupied(WorkspaceSlot)
        case ready(WorkspaceSlot)
    }

    func fileReferenceTarget() -> FileReferenceTarget {
        if selectedID == nil {
            // A restored sidebar selection may precede its live slot.
            if let saved = sidebarSelectedID { resumeThread(saved) }
            else { newThread() }
        }
        guard let slot = selectedSlot else { return .restoring }
        if slot.isNativeCodex, slot.nativeID != nil, slot.session.phase == .connecting {
            return .connecting(slot)
        }
        if slot.session.isReadOnly { return .occupied(slot) }
        return .ready(slot)
    }

    func displayTitle(for row: SessionThread) -> String {
        slots.first { $0.nativeID == row.id }?.customTitle ?? row.title
    }

    @discardableResult
    func openTerminal(_ tool: WorkbenchTool, id: UUID = UUID(), name: String? = nil, codexSessionID: String? = nil,
                      antigravitySessionID: String? = nil, kimiSessionID: String? = nil,
                      select: Bool = true, initialPrompt: String? = nil, restoring: Bool = false,
                      deferred: Bool = false, legacyThreadIDs: Set<String>? = nil,
                      reviewsUncommittedChanges: Bool = false) -> UUID? {
        guard let projectURL else { return nil }
        sequence += 1
        let terminal = ToolTerminal(tool: tool, projectURL: projectURL, id: id, codexSessionID: codexSessionID,
                                    antigravitySessionID: antigravitySessionID, kimiSessionID: kimiSessionID,
                                    reviewsUncommittedChanges: reviewsUncommittedChanges)
        let slot = WorkspaceSlot(id: id, session: Session(), target: nil, sequence: sequence,
                                 terminal: terminal, customTitle: name)
        addSlot(slot)
        observers[id] = observe(terminal, for: id)
        if deferred { terminal.deferLaunch(legacyThreadIDs: legacyThreadIDs) }
        if select { selectSlot(id) }
        if !deferred { terminal.start(initialPrompt: initialPrompt, restoring: restoring) }
        return id
    }

    var splitTerminal: ToolTerminal? {
        slots.first { $0.id == splitTerminalID }?.terminal
    }

    func prepareSplitShell() {
        if let splitTerminalID, splitTerminalID != selectedID, let splitTerminal {
            splitTerminal.startIfDeferred()
            return
        }
        if let existing = slots.first(where: { $0.id != selectedID && $0.terminal?.tool == .shell }) {
            existing.terminal?.startIfDeferred()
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
        slot.terminal?.startIfDeferred()
        splitTerminalID = id
    }

    private func restoreClaudeTranscript(_ spec: SavedTerminal, sessionID: String) {
        guard let projectURL else { return }
        sequence += 1
        let claude = ClaudeSession(projectURL: projectURL, resumeID: sessionID)
        addSlot(WorkspaceSlot(id: spec.id, session: Session(), target: nil, sequence: sequence,
                              claude: claude, customTitle: spec.name))
        observers[spec.id] = observe(claude, for: spec.id)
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
        if dismissedThreads.contains(id) { dismissedThreads.remove(id) }
        archivedThreads.remove(id)
        // Reserve the target ID before connecting: repeated clicks during
        // initialization must never create two writers for the same history.
        if let existing = slots.first(where: { $0.nativeID == id }) {
            if existing.session.threadID == nil && existing.session.phase == .failed,
               let projectURL, let target = existing.target {
                if !promoteBrowser(browser, into: existing.id, target: target) {
                    existing.session.openProject(projectURL, destination: .resume(target))
                }
            }
            selectSlot(existing.id)
            return
        }
        // Reuse the writer if its interrupt is still in flight.
        if let slot = retiringSlots.values.first(where: { $0.nativeID == id }) {
            closing[slot.id] = nil
            retiringSlots[slot.id] = nil
            addSlot(slot)
            selectSlot(slot.id)
            return
        }
        // Each native slot connects independently, including clicks on a restored index.
        guard let row = assignedThreads[id] ?? historyByID[id] else { return }
        if let projectURL, browser.canPromoteHistoryTransport, browser.projectURL == projectURL {
            let connectedBrowser = browser
            openSlot(target: row, using: connectedBrowser)
            guard let slot = slots.first(where: { $0.session === connectedBrowser }) else { return }
            _ = promoteBrowser(connectedBrowser, into: slot.id, target: row)
        } else {
            openSlot(target: row)
        }
    }

    @discardableResult
    private func observe<S: StreamingSession>(_ session: S, for id: UUID) -> AnyCancellable {
        session.objectWillChange.sink { [weak self, weak session] _ in
            guard let self, let session else { return }
            if !session.publishingStream { self.statusInvalidated?() }
            let background = !self.isCurrentProject || self.selectedID != id
            self.scheduleUIUpdate(backgroundStream: background && session.publishingStream)
        }
    }

    @discardableResult
    private func openSlot(target: SessionThread?, select: Bool = true,
                          collaborationAgent: Bool = false) -> WorkspaceSlot? {
        openSlot(target: target, using: Session(), select: select,
                 collaborationAgent: collaborationAgent)
    }

    @discardableResult
    private func openSlot(target: SessionThread?, using client: Session, select: Bool = true,
                          projectOverride: URL? = nil, collaborationAgent: Bool = false) -> WorkspaceSlot? {
        guard let projectURL else { return nil }
        let workingProject = projectOverride?.standardizedFileURL.resolvingSymlinksInPath() ?? projectURL
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: workingProject.path, isDirectory: &isDirectory),
              isDirectory.boolValue else { return nil }
        sequence += 1
        var slot = WorkspaceSlot(id: UUID(), session: client, target: target, sequence: sequence)
        slot.isCollaborationAgent = collaborationAgent
        if collaborationAgent, let threadID = target?.id { collaborationThreadIDs.insert(threadID) }
        addSlot(slot)
        client.onOpenCodexTUI = { [weak self, weak client] command in
            guard let self, let client, self.selectedSlot?.session === client else { return }
            self.enterCodexTUI(command: command)
        }
        if target == nil {
            let slotID = slot.id
            client.threadDidStart = { [weak self] id in
                guard let self else { return }
                let collaborationAgent = self.slots.first(where: { $0.id == slotID })?.isCollaborationAgent
                    ?? self.retiringSlots[slotID]?.isCollaborationAgent
                    ?? false
                if collaborationAgent {
                    self.collaborationThreadIDs.insert(id)
                } else {
                    // A closed row still owns its position until thread/start returns.
                    self.sidebarOrder.removeAll { $0 == id }
                    if let position = self.sidebarOrder.firstIndex(of: slotID.uuidString) {
                        self.sidebarOrder[position] = id
                    }
                }
                if self.retiringSlots[slotID] != nil {
                    self.retiringSlots[slotID]?.createdThreadID = id
                    if !collaborationAgent, !self.slots.contains(where: { $0.nativeID == id }) {
                        self.dismissThread(id)
                    }
                    return
                }
                guard let index = self.slots.firstIndex(where: { $0.id == slotID }) else { return }
                self.slots[index].createdThreadID = id
            }
        }
        observers[slot.id] = observe(client, for: slot.id)
        if let target, !select {
            client.prepareRestoredTab(target, via: browser)
        } else if target != nil, client === browser, client.canReadHistory {
            if select { selectSlot(slot.id) }
        } else {
            if select { selectSlot(slot.id) }
            client.openProject(workingProject, destination: target.map(SessionDestination.resume) ?? .newThread)
        }
        return slot
    }

    func setCurrentProject(_ current: Bool) {
        isCurrentProject = current
        if current { attachRestoredSelection() }
    }

    private func attachRestoredSelection() {
        guard isCurrentProject, let slot = selectedSlot else { return }
        slot.terminal?.startIfDeferred()
        guard slot.session.isRestoredTab,
              let target = slot.target, let projectURL else { return }
        guard promoteBrowser(browser, into: slot.id, target: target) else {
            slot.session.openProject(projectURL, destination: .resume(target))
            return
        }
    }

    func selectSlot(_ id: UUID) {
        guard let slot = slots.first(where: { $0.id == id }) else { return }
        previousNativeSelection = selectedSlot?.nativeID ?? previousNativeSelection
        selectedID = id
        attachRestoredSelection()
        if slot.session.phase == .failed, slot.session.threadID == nil,
           let target = slot.target, let projectURL {
            slot.session.openProject(projectURL, destination: .resume(target))
        }
    }

    func openCollaborationSession(threadID: String, workingDirectory: String? = nil) {
        guard !threadID.isEmpty else { return }
        collaborationThreadIDs.insert(threadID)
        if let index = slots.firstIndex(where: { $0.nativeID == threadID }) {
            slots[index].isCollaborationAgent = true
            let slotID = slots[index].id
            let sidebarID = slots[index].sidebarID
            sidebarOrder.removeAll { $0 == threadID || $0 == sidebarID }
            selectSlot(slotID)
            objectWillChange.send()
            return
        }
        guard let projectURL else { return }
        let directory = workingDirectory.flatMap { raw -> URL? in
            let candidate = URL(fileURLWithPath: raw).standardizedFileURL.resolvingSymlinksInPath()
            let projectRoot = projectURL.standardizedFileURL.resolvingSymlinksInPath()
            let managedRoot = AppDataDirectory.activeDirectory
                .appendingPathComponent("collaboration-worktrees", isDirectory: true)
                .standardizedFileURL.resolvingSymlinksInPath()
            let roots = [projectRoot.path, managedRoot.path]
            guard roots.contains(where: { root in
                candidate.path == root || candidate.path.hasPrefix(root.hasSuffix("/") ? root : root + "/")
            })
            else { return nil }
            return candidate
        }
        let target = assignedThreads[threadID] ?? historyByID[threadID]
            ?? SessionThread(id: threadID, title: "任务协作室 Agent", updatedAt: nil,
                             cwd: directory?.path ?? projectURL.path)
        _ = openSlot(target: target, using: Session(), select: true,
                     projectOverride: directory, collaborationAgent: true)
    }

    private func dismissThread(_ id: String) {
        if !dismissedThreads.contains(id) { dismissedThreads.insert(id) }
        pendingRestore?.threads.removeAll { $0 == id }
        pendingRestore?.tabOrder?.removeAll { $0 == id }
        if pendingRestore?.selectedThread == id { pendingRestore?.selectedThread = nil }
        if previousNativeSelection == id { previousNativeSelection = nil }
    }

    func archiveThread(_ id: String) {
        if let slot = slots.first(where: { $0.nativeID == id }) {
            archive(.live(slot))
            return
        }
        guard let summary = assignedThreads[id] ?? historyByID[id] else { return }
        archive(.saved(summary))
    }

    func deleteThread(_ id: String) {
        archivedSessionEntries.removeValue(forKey: id)
        archivedThreads.remove(id)
        dismissedThreads.remove(id)
        assignedThreads.removeValue(forKey: id)
        movedThreadIDs.remove(id)
        historyByID.removeValue(forKey: id)
        sidebarOrder.removeAll { $0 == id }
        pendingRestore?.threads.removeAll { $0 == id }
        pendingRestore?.tabOrder?.removeAll { $0 == id }
        if pendingRestore?.selectedThread == id { pendingRestore?.selectedThread = nil }
        if let slot = slots.first(where: { $0.nativeID == id }) {
            requestClose(slot.id)
        } else {
            if previousNativeSelection == id { previousNativeSelection = nil }
            objectWillChange.send()
        }
    }

    /// Permanently removes an archived conversation from this project's saved state.
    /// The conversation is hidden locally so a later history refresh cannot put the
    /// removed archive row back into the sidebar.
    func permanentlyDeleteArchivedThread(_ id: String) {
        guard archivedThreads.contains(id) || archivedSessionEntries[id] != nil else { return }
        archivedSessionEntries.removeValue(forKey: id)
        archivedThreads.remove(id)
        dismissedThreads.insert(id)
        assignedThreads.removeValue(forKey: id)
        movedThreadIDs.remove(id)
        historyByID.removeValue(forKey: id)
        historyIndex?.removeAll { $0.id == id }
        sidebarOrder.removeAll { $0 == id }
        pendingRestore?.threads.removeAll { $0 == id }
        pendingRestore?.tabOrder?.removeAll { $0 == id }
        if pendingRestore?.selectedThread == id { pendingRestore?.selectedThread = nil }
        if previousNativeSelection == id { previousNativeSelection = nil }
        objectWillChange.send()
    }

    /// Sends the native deletion request when this workspace has a live history
    /// connection, then purges the local archive row after the server confirms it.
    func permanentlyDeleteArchivedThread(_ id: String, completion: @escaping (String?) -> Void) {
        guard archivedThreads.contains(id) || archivedSessionEntries[id] != nil else {
            completion(nil)
            return
        }
        guard browser.canReadHistory else {
            permanentlyDeleteArchivedThread(id)
            completion(nil)
            return
        }
        browser.deleteThreadFromHistory(id) { [weak self] problem in
            guard let self else { completion(problem); return }
            if problem == nil { self.permanentlyDeleteArchivedThread(id) }
            completion(problem)
        }
    }

    /// Permanently removes an archived terminal from this project's saved state.
    func permanentlyDeleteArchivedTerminal(_ terminal: SavedTerminal) {
        let before = archivedTerminals.count
        archivedTerminals.removeAll { $0 == terminal }
        guard archivedTerminals.count != before else { return }
        objectWillChange.send()
    }

    func archive(_ entry: SidebarEntry) {
        switch entry {
        case .saved(let row):
            archivedSessionEntries[row.id] = row
            archivedThreads.insert(row.id)
            dismissedThreads.remove(row.id)
            if !sidebarOrder.contains(row.id) { sidebarOrder.append(row.id) }
        case .live(let slot):
            if let nativeID = slot.nativeID {
                let summary = historyByID[nativeID] ?? slot.threadSummary
                    ?? SessionThread(id: nativeID, title: slot.title, updatedAt: Date(), cwd: slot.workingDirectory?.path)
                archivedSessionEntries[nativeID] = summary
                archivedThreads.insert(nativeID)
                dismissedThreads.remove(nativeID)
                requestClose(slot.id)
                dismissedThreads.remove(nativeID)
                if !sidebarOrder.contains(nativeID) { sidebarOrder.append(nativeID) }
            } else if slot.isNativeCodex {
                // A new Codex composer can exist before the app-server assigns
                // its durable thread ID. Preserve its empty-session intent so
                // it can still be archived and restored safely.
                let id = slot.sidebarID
                let summary = SessionThread(id: id, title: slot.title, updatedAt: Date(), cwd: slot.workingDirectory?.path)
                archivedSessionEntries[id] = summary
                archivedThreads.insert(id)
                dismissedThreads.remove(id)
                if !sidebarOrder.contains(id) { sidebarOrder.append(id) }
                requestClose(slot.id)
                dismissedThreads.remove(id)
            } else if let terminal = savedTerminal(for: slot) {
                if !archivedTerminals.contains(terminal) { archivedTerminals.append(terminal) }
                requestClose(slot.id)
            }
        }
        objectWillChange.send()
    }

    func closeForArchiving() {
        resetCodexTUISwitch()
        codexTUITerminalObservers = [:]
        for slot in slots {
            slot.session.close(force: true)
            slot.terminal?.close()
            slot.claude?.close()
        }
        for slot in retiringSlots.values {
            slot.session.close(force: true)
            slot.terminal?.close()
            slot.claude?.close()
        }
        slots = []
        retiringSlots = [:]
        closing = [:]
        observers = [:]
        initialActions = [:]
        selectedID = nil
        splitTerminalID = nil
    }

    func restoreArchivedThread(_ id: String, summary providedSummary: SessionThread? = nil) {
        let summary = providedSummary ?? archivedSessionEntries.removeValue(forKey: id) ?? historyByID[id]
        archivedSessionEntries.removeValue(forKey: id)
        archivedThreads.remove(id)
        dismissedThreads.remove(id)
        if let summary {
            historyByID[id] = summary
            let isEmptyComposer = summary.title == "新会话" || summary.title.hasPrefix("新会话 ")
            if isEmptyComposer {
                // Empty Codex threads have no rollout to resume. Replace the
                // stale history row with a fresh native thread so selection
                // cannot attach to an ID that the app-server cannot load.
                historyByID.removeValue(forKey: id)
                sidebarOrder.removeAll { $0 == id }
                newThread()
            } else {
                if !sidebarOrder.contains(id) { sidebarOrder.append(id) }
                resumeThread(id)
            }
        } else {
            if !sidebarOrder.contains(id) { sidebarOrder.append(id) }
            pendingArchivedThreadRestore.insert(id)
            refreshHistory()
        }
        objectWillChange.send()
    }

    func restoreArchivedTerminal(_ terminal: SavedTerminal) {
        archivedTerminals.removeAll { $0 == terminal }
        guard projectURL != nil else { return }
        openTerminal(terminal.tool, id: terminal.id, name: terminal.name, codexSessionID: terminal.codexSessionID,
                     antigravitySessionID: terminal.antigravitySessionID, kimiSessionID: terminal.kimiSessionID,
                     select: true)
        objectWillChange.send()
    }

    private func savedTerminal(for slot: WorkspaceSlot) -> SavedTerminal? {
        guard !slot.isNativeCodex else { return nil }
        return SavedTerminal(id: slot.id, tool: slot.tool, name: slot.customTitle, sessionID: slot.claude?.sessionID,
                             presentation: slot.claude != nil ? .transcript : .console,
                             codexSessionID: slot.terminal?.codexSessionID,
                             antigravitySessionID: slot.terminal?.antigravitySessionID,
                             kimiSessionID: slot.terminal?.kimiSessionID)
    }

    func requestClose(_ entry: SidebarEntry) {
        switch entry {
        case .live(let slot): requestClose(slot.id)
        case .saved(let row):
            if let slot = slots.first(where: { $0.nativeID == row.id }) { requestClose(slot.id); return }
            // A warm launch can highlight its saved selection before a tab is attached.
            let neighbor = sidebarSelectedID == row.id ? neighboringEntry(to: row.id) : nil
            dismissThread(row.id)
            if let neighbor { selectEntry(neighbor) }
        }
    }

    private func neighboringEntry(to id: String) -> SidebarEntry? {
        guard let rows = sidebarEntries, let index = rows.firstIndex(where: { $0.id == id }) else { return nil }
        if index + 1 < rows.count { return rows[index + 1] }
        return index > 0 ? rows[index - 1] : nil
    }

    private func selectEntry(_ entry: SidebarEntry) {
        switch entry {
        case .live(let slot): selectSlot(slot.id)
        case .saved(let row): resumeThread(row.id)
        }
    }

    func requestClose(_ id: UUID) {
        guard let i = slots.firstIndex(where: { $0.id == id }) else { return }
        cancelCodexTUISwitch(for: id)
        let wasSelected = selectedID == id
        let neighbor = wasSelected ? neighboringEntry(to: slots[i].sidebarID) : nil
        let slot = slots.remove(at: i)
        if let nativeID = slot.nativeID {
            dismissThread(nativeID)
        } else if let threadID = slot.terminal?.codexSessionID,
                  !archivedTerminals.contains(where: { $0.id == slot.id }),
                  !slots.contains(where: { $0.nativeID == threadID }) {
            // A CLI tab has its own UUID. Keep its indexed conversation hidden after the tab closes.
            dismissThread(threadID)
        }
        pendingRestore?.tabOrder?.removeAll { $0 == slot.sidebarID }
        if splitTerminalID == id { splitTerminalID = nil }
        initialActions[id] = nil
        if wasSelected {
            if let neighbor { selectEntry(neighbor) }
            else {
                selectedID = slots.isEmpty ? nil : slots[min(i, slots.count - 1)].id
                attachRestoredSelection()
            }
        }
        let client = slot.session
        if slot.canClose || (client.phase == .connecting && (slot.nativeID != nil || !client.canReadHistory)) {
            release(slot)
            return
        }
        // An active turn may need to acknowledge an interrupt, or thread/start
        // may still owe us the new ID. Neither should block the sidebar.
        retiringSlots[id] = slot
        let changes = slot.claude?.$isRunning.map { _ in false }.eraseToAnyPublisher()
            ?? client.$phase.map { _ in false }.eraseToAnyPublisher()
        let deadline = Just(true).delay(for: .seconds(4), scheduler: DispatchQueue.main)
        closing[id] = changes.merge(with: deadline).receive(on: DispatchQueue.main)
            .sink { [weak self] timedOut in
                guard let self, let retiring = self.retiringSlots[id] else { return }
                if timedOut || retiring.canClose {
                    self.release(retiring)
                } else if let claude = retiring.claude {
                    claude.stop()
                } else {
                    retiring.session.stop()
                }
            }
    }

    private func release(_ slot: WorkspaceSlot) {
        if slot.nativeID == nil { sidebarOrder.removeAll { $0 == slot.sidebarID } }
        closing[slot.id] = nil
        retiringSlots[slot.id] = nil
        observers[slot.id] = nil
        codexTUITerminalObservers[slot.id] = nil
        slot.session.close(force: true)
        slot.terminal?.close()
        slot.claude?.close()
        refreshHistory()
    }
}
