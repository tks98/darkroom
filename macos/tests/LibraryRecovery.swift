import Foundation

func testLibraryRecovery(_ root: URL) throws {
    let fm = FileManager.default
    let folder = root.appendingPathComponent("Library recovery")
    let file = folder.appendingPathComponent("index.plist")
    let backup = file.appendingPathExtension("backup")
    let source = folder.appendingPathComponent("offline.fit")
    let request = ImportRequest(subs:source.path)
    var scan = Scan(target:"Example",camera:"Test",filter:"",digest:"test",look:"galaxy",reason:"",
                    exposure:10,count:1,flagged:0,duplicates:0,library:nil,issue:nil,dark:nil,darkDelta:nil,starNet:false)
    let first = InterruptedImport(id:UUID(),folder:folder,request:request,scan:scan,stage:"denoise")
    scan.imageFormat = "FITS"
    let second = InterruptedImport(id:UUID(),folder:folder,request:request,scan:scan,stage:"denoise")
    precondition(first.recoveryAction == "Resume processing" && second.recoveryAction == "Restart processing")
    do {
        try second.checkRecoveryFiles()
        preconditionFailure("Expected a disconnected image")
    } catch {
        precondition(error.localizedDescription.contains("Restart processing"))
    }

    let initial = Library(indexFile:file)
    precondition(initial.indexRecovery == nil)
    initial.projects.interrupted = [first,second]
    precondition(initial.persistProjects())
    let valid = try Data(contentsOf:file)
    let mirror = try Data(contentsOf:backup)
    precondition(valid == mirror)

    // A broken entry in a valid plist must not silently discard either good job.
    var plist = try PropertyListSerialization.propertyList(from:valid,format:nil) as! [String:Any]
    var entries = plist["interrupted"] as! [Any]
    entries.insert(["stage":"denoise"],at:1)
    plist["interrupted"] = entries
    let partial = try PropertyListSerialization.data(fromPropertyList:plist,format:.binary,options:0)
    try partial.write(to:file)
    let damaged = Library(indexFile:file)
    damaged.launch([],discoverIn:folder)
    precondition(!damaged.canChooseSource && !damaged.persistProjects())
    let unchanged = try Data(contentsOf:file)
    precondition(unchanged == partial)
    precondition(damaged.indexRecovery?.readable?.interrupted?.map(\.id) == [first.id,second.id])
    guard let restored = damaged.indexRecovery?.backup else { fatalError("Missing verified backup") }
    damaged.recoverProjects(restored)
    precondition(damaged.indexRecovery == nil && damaged.canChooseSource)
    precondition(Library(indexFile:file).projects.interrupted?.map(\.id) == [first.id,second.id])
    let archive = try fm.contentsOfDirectory(at:folder,includingPropertiesForKeys:nil)
        .first { $0.lastPathComponent.hasPrefix("Recovery-") }!
    let saved = try Data(contentsOf:archive.appendingPathComponent(file.lastPathComponent))
    precondition(saved == partial)

    // When no backup decodes, offer only the readable records.
    let garbage = Data("not a property list".utf8)
    try garbage.write(to:file)
    try partial.write(to:backup)
    let partialBackup = Library(indexFile:file)
    precondition(partialBackup.indexRecovery?.backup == nil)
    precondition(partialBackup.indexRecovery?.readable?.interrupted?.map(\.id) == [first.id,second.id])
    try garbage.write(to:backup)
    try partial.write(to:file)
    let salvage = Library(indexFile:file)
    precondition(salvage.indexRecovery?.backup == nil)
    guard let readable = salvage.indexRecovery?.readable else { fatalError("Missing readable jobs") }
    salvage.recoverProjects(readable)
    precondition(Library(indexFile:file).projects.interrupted?.map(\.id) == [first.id,second.id])

    try fm.removeItem(at:file)
    let missing = Library(indexFile:file)
    precondition(missing.indexRecovery?.backup?.interrupted?.count == 2 && !missing.persistProjects())
    try garbage.write(to:file)
    missing.recoverProjects(readable)
    precondition(missing.error != nil && missing.indexRecovery != nil)
    let changed = try Data(contentsOf:file)
    precondition(changed == garbage)

    try fm.removeItem(at:backup)
    let broken = Library(indexFile:file)
    precondition(broken.indexRecovery?.canReplace == true && !broken.persistProjects())
    broken.recoverProjects(ProjectIndex())
    precondition(broken.indexRecovery == nil && broken.persistProjects())

    // An I/O failure offers Retry, never replacement.
    try fm.removeItem(at:file)
    try fm.createDirectory(at:file,withIntermediateDirectories:false)
    let inaccessible = Library(indexFile:file)
    precondition(inaccessible.indexRecovery?.canReplace == false && !inaccessible.persistProjects())
    try fm.removeItem(at:file)
    try valid.write(to:file)
    inaccessible.loadProjects()
    precondition(inaccessible.indexRecovery == nil && inaccessible.projects.interrupted?.count == 2)
    // A failed backup must leave the primary committed and retry on the next save.
    try fm.removeItem(at:backup)
    try fm.createDirectory(at:backup,withIntermediateDirectories:false)
    inaccessible.projects.interrupted = [second]
    precondition(inaccessible.persistProjects() && inaccessible.error?.contains("backup") == true)
    precondition(Library(indexFile:file).projects.interrupted?.map(\.id) == [second.id])
    try fm.removeItem(at:backup)
    precondition(inaccessible.persistProjects())
    let repaired = try Data(contentsOf:backup)
    let primary = try Data(contentsOf:file)
    precondition(repaired == primary)

    // Another instance saved. Dismissing a card must not pretend it was removed.
    try valid.write(to:file)
    inaccessible.error = nil
    inaccessible.forgetImport(second.id)
    precondition(inaccessible.projects.interrupted?.map(\.id) == [second.id])
    precondition(inaccessible.error?.contains("changed on disk") == true)
    let newer = try Data(contentsOf:file)
    precondition(newer == valid)
    print("Library recovery checks passed")
}
