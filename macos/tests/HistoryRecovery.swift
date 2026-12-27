import AppKit

func testHistoryRecovery(_ root:URL) throws {
    try testPendingHistory(root)
    let fm = FileManager.default
    let a = root.appendingPathComponent("History A")
    let b = root.appendingPathComponent("History B")
    let copy = root.appendingPathComponent("History copy")
    try fm.copyItem(at:root.appendingPathComponent("Work Ω"),to:a)
    var first = try Session(a)
    try first.inherit(["mid":0.4])
    precondition(first.history.values["mid"] == 0.4)
    let access = AgentAccess(first)
    try fm.createDirectory(at:access.folder,withIntermediateDirectories:true)
    let grant = AgentAccess.Grant(title:"Test",revision:"test",parent:"test",neutralID:"test",pixelHash:"test")
    try JSONEncoder().encode(grant).write(to:access.marker)
    defer { try? fm.removeItem(at:access.marker) }

    try fm.moveItem(at:a,to:b)
    var moved = try Session(b)
    precondition(moved.values == first.values && AgentAccess(moved).grant == nil)
    moved.values["mid"] = 0.3
    moved.history.record(moved.values)
    // A history last edited by an older build has no predecessor digests.
    moved.history.predecessors = nil
    moved.history = try moved.history.save(moved.historyFile)
    try fm.copyItem(at:b,to:copy)
    let independent = try Session(copy)
    precondition(independent.values == independent.initial && AgentAccess(independent).grant == nil)
    // A branched undo history is no longer a prefix match. A known predecessor
    // still lets the app follow the move back to this project's first location.
    let renamed = root.appendingPathComponent("Renamed copy")
    var branched = independent.history
    branched.record(independent.values.merging(["mid":0.4]) { _,v in v })
    try branched.save(independent.historyFile)
    try fm.moveItem(at:copy,to:renamed)
    let away = try Session(renamed)
    branched = away.history
    branched.index -= 1
    branched.record(independent.values.merging(["mid":0.3]) { _,v in v })
    try branched.save(away.historyFile)
    try fm.moveItem(at:renamed,to:copy)
    let back = try Session(copy)
    precondition(back.values["mid"] == 0.3 && !back.history.canRedo)
    try fm.moveItem(at:b,to:a)
    var returned = try Session(a)
    precondition(returned.values == moved.values && returned.history.notice != nil)

    // A directory blocks only the recovery write, even when running as root.
    let backup = History.backup(returned.historyFile)
    try fm.removeItem(at:backup)
    try fm.createDirectory(at:backup,withIntermediateDirectories:false)
    let library = Library()
    returned.rendered = returned.values
    library.current = returned
    precondition(library.saveVersion("Keep after backup failure"))
    precondition(library.error?.contains("recovery copy") == true)
    precondition(library.current?.history.versions?.count == 1)
    do {
        try returned.history.save(returned.historyFile)
        fatalError("Stale value copy overwrote a committed version")
    } catch let error as NSError {
        precondition(error.domain == "Darkroom" && error.code == 2)
    }
    library.error = nil
    library.current?.values["mid"] = 0.2
    library.finishGesture()
    precondition(library.error?.contains("recovery copy") == true)
    library.resolveUnsavedEdits = { _ in fatalError("A backup warning blocked navigation") }
    library.showProjects()
    precondition(library.current == nil)
    let degraded = try Session(a)
    precondition(degraded.values["mid"] == 0.2 && degraded.history.versions?.count == 1)
    precondition(degraded.history.notice?.contains("recovery copy") == true)
    try fm.removeItem(at:backup)
    // A stale existing recovery copy needs the same retry as a missing one.
    try Data(contentsOf:moved.historyFile).write(to:backup)
    let repaired = try Session(a)
    let primary = try Data(contentsOf:repaired.historyFile)
    let recovery = try Data(contentsOf:backup)
    precondition(primary == recovery && repaired.history.notice == nil)

    // The earlier path changed independently. Keep both histories byte for byte.
    var fork = moved.history
    fork.record(moved.values.merging(["mid":0.6]) { _,v in v })
    try fork.save(moved.historyFile)
    let other = try Data(contentsOf:moved.historyFile)
    try fm.moveItem(at:a,to:b)
    do {
        _ = try Session(b)
        fatalError("Silently selected one of two divergent histories")
    } catch let error as NSError {
        precondition(error.domain == "Darkroom" && error.code == 3)
    }
    let afterA = try Data(contentsOf:repaired.historyFile)
    let afterB = try Data(contentsOf:moved.historyFile)
    precondition(afterA == primary && afterB == other)
    print("Round-trip moves, divergent edits, grant isolation and degraded history backups passed")
}

func testPendingHistory(_ root:URL) throws {
    let fm = FileManager.default
    let work = root.appendingPathComponent("Pending History")
    try fm.copyItem(at:root.appendingPathComponent("Work Ω"),to:work)
    let library = Library()
    let original = try Session(work)
    library.current = original
    precondition(original.values["mid"] == 0.45)
    precondition(library.saveVersion("Original"))
    let primary = original.historyFile
    let parked = primary.appendingPathExtension("parked")
    func blockPrimary() throws {
        try fm.moveItem(at:primary,to:parked)
        try fm.createDirectory(at:primary,withIntermediateDirectories:false)
    }
    func unblockPrimary() throws {
        try fm.removeItem(at:primary)
        try fm.moveItem(at:parked,to:primary)
    }

    try blockPrimary()
    library.adjust("mid",to:0.22,in:0.01...0.99)
    precondition(library.error != nil && library.current?.history.values["mid"] == 0.22)
    library.error = nil
    try unblockPrimary()
    library.showProjects()
    precondition(library.current == nil)
    let reopened = try Session(work)
    precondition(reopened.values["mid"] == 0.22, "Navigation dropped a failed autosave")
    precondition(reopened.history.versions?.first?.name == "Original")

    // Undo alone must still save the cursor. Stay keeps both the edit and its
    // redo entry, including when opening another project or starting an import.
    library.current = reopened
    try blockPrimary()
    library.step(-1)
    precondition(library.error != nil && library.current?.history.canRedo == true)
    library.error = nil
    let lifecycle = Lifecycle(library)
    let window = NSWindow(contentRect:.zero,styleMask:[],backing:.buffered,defer:true)
    var prompts = 0
    library.resolveUnsavedEdits = { _ in prompts += 1; return .stay }
    library.showProjects()
    library.openProjects([root.appendingPathComponent("Work Ω")])
    precondition(!library.drop([root.appendingPathComponent("exposures")]))
    precondition(!lifecycle.windowShouldClose(window))
    precondition(lifecycle.applicationShouldTerminate(.shared) == .terminateCancel)
    precondition(prompts == 5 && !library.busy && library.job == nil)
    precondition(library.current?.id == reopened.id && library.current?.values == original.values)
    library.resolveUnsavedEdits = { _ in
        try! unblockPrimary()
        return .retry
    }
    library.showProjects()
    let undone = try Session(work)
    precondition(undone.values == original.values && undone.history.canRedo)

    library.current = undone
    try blockPrimary()
    library.step(1)
    library.error = nil
    try unblockPrimary()
    precondition(lifecycle.applicationShouldTerminate(.shared) == .terminateNow)
    let redone = try Session(work)
    precondition(redone.values == reopened.values && !redone.history.canRedo)

    // A new version changes neither the cursor nor the rendered values.
    library.current = redone
    library.current?.rendered = redone.values
    try blockPrimary()
    precondition(!library.saveVersion("Pending"))
    library.error = nil
    try unblockPrimary()
    library.showProjects()
    let versioned = try Session(work)
    precondition(versioned.history.versions?.map(\.name) == ["Pending", "Original"])

    // A second writer commits while our adjustment is pending. Retrying must
    // use the original revision even after several failures or a Stay.
    library.current = versioned
    try blockPrimary()
    library.dragging = true
    library.adjust("mid",to:0.33,in:0.01...0.99)
    library.resolveUnsavedEdits = { _ in .stay }
    precondition(!library.prepareToLeave() && !library.dragging)
    try unblockPrimary()
    var other = versioned.history
    other.record(versioned.values.merging(["mid":0.66]) { _,v in v })
    try other.save(primary)
    let competing = try Data(contentsOf:primary)
    var attempts = 0
    library.resolveUnsavedEdits = { reason in
        precondition(reason.contains("changed on disk"))
        attempts += 1
        return attempts == 1 ? .retry : .stay
    }
    library.showProjects()
    precondition(attempts == 2 && library.current?.values["mid"] == 0.33)
    library.resolveUnsavedEdits = { _ in .discard }
    precondition(lifecycle.windowShouldClose(window))
    precondition(library.current?.history.entries == versioned.history.entries)
    precondition(library.current?.values == versioned.values)
    library.resolveUnsavedEdits = { _ in fatalError("Prompted twice after discard") }
    precondition(lifecycle.applicationShouldTerminate(.shared) == .terminateNow)
    library.showProjects()
    let intact = try Data(contentsOf:primary)
    precondition(intact == competing && library.current == nil)
    print("Pending edits, undo, redo, versions, retry, stay, discard and stale revisions passed")
}
