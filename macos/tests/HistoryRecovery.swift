import Foundation

func testHistoryRecovery(_ root:URL) throws {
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
