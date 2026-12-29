import AppKit
import CryptoKit

// Each operation owns one helper. Registration happens after stdin closes so
// cancelling during launch can't interrupt the app halfway through a pipe write.
final class OperationHandle {
    private let lock = NSLock()
    private var helper: Process?
    private var stopped = false
    var cancelled: Bool { lock.withLock { stopped } }
    var exitedPID: pid_t? {
        lock.withLock {
            guard let helper, !helper.isRunning else { return nil }
            return helper.processIdentifier
        }
    }

    func attach(_ process: Process) {
        lock.withLock {
            helper = process
            if stopped { interrupt() }
        }
    }

    func detach(_ process:Process) {
        lock.withLock { if helper === process { helper = nil } }
    }

    func cancel() {
        lock.withLock {
            stopped = true
            interrupt()
        }
    }

    private func interrupt() {
        guard let helper, helper.isRunning else { return }
        let pid = helper.processIdentifier
        if pid > 1 && getpgid(pid) == pid {
            // Only signal an isolated helper group, never the application's group.
            kill(-pid, SIGTERM)
        } else {
            helper.terminate()
        }
    }
}

struct History: Codable {
    // Recovery messages are transient and never become part of a saved edit.
    enum CodingKeys: String, CodingKey { case entries, index, versions, predecessors }
    // Only the value returned by save holds the new revision. A stale value
    // copy must never gain permission to overwrite a committed version.
    struct Revision {
        let digest: SHA256.Digest?
        init(_ data:Data?) { digest = data.map { SHA256.hash(data:$0) } }
    }
    // Last observed primary at each prior path. This survives undo, branching
    // and eviction from the bounded undo list. Keys are hashed filenames.
    var predecessors: [String:String]?
    var revision:Revision?
    var notice: String?
    var entries: [Settings]
    var index = 0
    var versions: [SavedVersion]?
    var values: Settings { entries[index] }
    var canUndo: Bool { index > 0 }
    var canRedo: Bool { index + 1 < entries.count }

    mutating func record(_ settings: Settings) {
        guard settings != values else { return }
        entries.removeSubrange((index + 1)...)
        entries.append(settings)
        if entries.count > 101 { entries.removeFirst() }
        index = entries.count - 1
    }

    // Keep edits outside projects, including read-only work directories.
    static func location(work: URL, original: Data, initial: Settings) throws -> URL {
        var hash = SHA256()
        hash.update(data: Data(work.path.utf8))
        hash.update(data: original)
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        hash.update(data: try encoder.encode(initial))
        let name = hash.finalize().map { String(format:"%02x", $0) }.joined()
        let base = try FileManager.default.url(for:.applicationSupportDirectory, in:.userDomainMask,
                                                appropriateFor:nil, create:true)
        return base.appendingPathComponent("Darkroom/History/v1").appendingPathComponent(name + ".json")
    }

    static func backup(_ file:URL) -> URL { file.appendingPathExtension("backup") }

    // An inode plus birth time tracks a rename on the same volume. Never
    // attach a copy by content alone or carry an agent grant to a new path.
    static func open(work:URL, file:URL, original:Data, defaults:Settings, initial:Settings) throws -> History {
        let fm = FileManager.default
        var source = file
        let dir = file.deletingLastPathComponent()
        try fm.createDirectory(at:dir,withIntermediateDirectories:true)
        let image = work.appendingPathComponent("final.tif")
        var statbuf = stat()
        var pointer:URL?
        if stat(image.path,&statbuf) == 0, statbuf.st_birthtimespec.tv_sec > 0,
           let volume = try? image.resourceValues(forKeys:[.volumeUUIDStringKey]).volumeUUIDString {
            let birth = statbuf.st_birthtimespec
            let identity = "\(volume)-\(statbuf.st_ino)-\(birth.tv_sec)-\(birth.tv_nsec)"
            let id = SHA256.hash(data:Data(identity.utf8)).map { String(format:"%02x",$0) }.joined()
            let ref = dir.appendingPathComponent(id+".location")
            pointer = ref
            if let old = try? String(contentsOf:ref,encoding:.utf8),
               old != work.path, !fm.fileExists(atPath:old) {
                let previous = try location(work:URL(fileURLWithPath:old),original:original,initial:defaults)
                if exists(previous) { source=previous }
            }
        }
        var restored = try load(file,initial:initial)
        if source != file {
            var moved = try load(source,initial:initial)
            let oldBytes = try moved.checkedPrimary(source)
            let localBytes = try restored.checkedPrimary(file)
            let known = moved.predecessors?[file.lastPathComponent]
            let same = restored.entries == moved.entries && restored.index == moved.index &&
                       (restored.versions ?? []) == (moved.versions ?? [])
            // Older releases had no lineage. Accept only an unambiguous
            // extension of the complete undo list and named versions.
            let extended = known == nil && !restored.canRedo && !moved.canRedo &&
                moved.entries.starts(with:restored.entries) &&
                Array((moved.versions ?? []).suffix(restored.versions?.count ?? 0)) == (restored.versions ?? [])
            if let localBytes, !same && !extended && known != digest(localBytes) {
                throw NSError(domain:"Darkroom",code:3,userInfo:[NSLocalizedDescriptionKey:
                    "This project has different edits at its current and previous locations. Both histories were kept. " +
                    "Move the project back to its previous location to open those edits. " +
                    "To keep the edits here, move the following file and its .backup out of the History folder before reopening.\n" + source.path])
            }
            if let localBytes, !same { try preserve(localBytes,at:file) }
            var predecessors = moved.predecessors ?? [:]
            predecessors.removeValue(forKey:file.lastPathComponent)
            predecessors[source.lastPathComponent] = oldBytes.map(digest)
            moved.predecessors = predecessors
            moved.revision = restored.revision
            let notices = [restored.notice,moved.notice]
            restored = try moved.save(file)
            restored.notice = (notices + [restored.notice,"Recovered edits after the project moved. The previous history is still available."]).compactMap{$0}.joined(separator:" ")
        }
        if let pointer { try work.path.write(to:pointer,atomically:true,encoding:.utf8) }
        return restored
    }

    private static func readIfPresent(_ file:URL) throws -> Data? {
        do {return try Data(contentsOf:file)}
        catch CocoaError.fileReadNoSuchFile {return nil}
    }

    private static func exists(_ file:URL) -> Bool {
        [file,backup(file)].contains { FileManager.default.fileExists(atPath:$0.path) }
    }

    private static func digest(_ bytes:Data) -> String {
        SHA256.hash(data:bytes).map {String(format:"%02x",$0)}.joined()
    }

    private static func preserve(_ data:Data, at file:URL) throws {
        let archive = file.appendingPathExtension(digest(data)+".recovery")
        if (try? Data(contentsOf:archive)) != data {
            try data.write(to:archive,options:.withoutOverwriting)
        }
    }

    // The primary is authoritative. Retry on every open and save, including
    // when the backup exists but a previous write left it out of date.
    private static func updateBackup(_ bytes:Data, at file:URL, onOpen:Bool) -> String? {
        do {
            let copy = backup(file)
            if onOpen, let existing = try readIfPresent(copy) {
                if existing == bytes { return nil }
                try preserve(existing,at:file)
            }
            try bytes.write(to:copy,options:.atomic)
            return nil
        } catch {
            return "Your edits are saved, but the recovery copy could not be updated. Darkroom will retry on the next edit or reopen. " + error.localizedDescription
        }
    }

    static func load(_ file: URL, initial: Settings) throws -> History {
        let current = Set(initial.keys)
        let previous = current.subtracting(toneDefaults.keys)
        let supported = [current, previous, previous.subtracting(["subjectDetail"]),
                         current.subtracting(neutralRegions.keys), current.subtracting(newKeys)]
        func compatible(_ values: Settings) -> Bool {
            supported.contains(Set(values.keys)) && neutralRegions.keys.allSatisfy {
                validLocal($0,values[$0, default:0])
            } && noCrop.keys.allSatisfy {
                let v = values[$0,default:0]
                return (0...Double(UInt32.max)).contains(v) && v.rounded() == v
            }
        }
        func decode(_ bytes:Data) -> History? {
            guard var restored = try? JSONDecoder().decode(History.self,from:bytes),
                  restored.entries.count <= 101, restored.entries.indices.contains(restored.index),
                  restored.entries.allSatisfy(compatible),
                  restored.versions?.allSatisfy({compatible($0.settings)}) ?? true else { return nil }
            restored.entries = restored.entries.map { initial.merging($0) { _,v in v } }
            restored.versions = restored.versions?.map {
                SavedVersion(id:$0.id,name:$0.name,settings:initial.merging($0.settings) { _,v in v })
            }
            return restored
        }
        var damaged = false
        for candidate in [file,backup(file)] {
            let data:Data
            do { data = try Data(contentsOf:candidate) }
            catch CocoaError.fileReadNoSuchFile { continue }
            if var valid = decode(data) {
                valid.revision = Revision(data)
                if candidate == file {
                    valid.notice = updateBackup(data,at:file,onOpen:true)
                } else {
                    try data.write(to:file,options:.atomic)
                    valid.notice = "Restored your edits and versions from the recovery copy." +
                        (damaged ? " The unreadable history was preserved." : "")
                }
                return valid
            }
            // Preserve each distinct incompatible payload once before permitting
            // a repair or a new save. An I/O error must never mean “no edits”.
            try preserve(data,at:file)
            damaged = true
        }
        var empty = History(entries:[initial])
        empty.revision = Revision(try readIfPresent(file))
        if damaged {
            empty.notice = "Could not read this edit history. Original history files were preserved in the History folder. Opening the unedited image."
        }
        return empty
    }

    private func checkedPrimary(_ file:URL) throws -> Data? {
        let bytes = try Self.readIfPresent(file)
        if let revision, bytes.map({ SHA256.hash(data:$0) }) != revision.digest {
            throw NSError(domain:"Darkroom",code:2,userInfo:[NSLocalizedDescriptionKey:
                "History changed on disk. Reopen the project before editing. Your current changes have not been saved."])
        }
        return bytes
    }

    @discardableResult func save(_ file: URL) throws -> History {
        try FileManager.default.createDirectory(at:file.deletingLastPathComponent(),withIntermediateDirectories:true)
        if revision != nil { _ = try checkedPrimary(file) }
        let bytes = try JSONEncoder().encode(self)
        // Keep a complete recovery copy, including the newest named version.
        try bytes.write(to:file,options:.atomic)
        var committed = self
        committed.revision = Revision(bytes)
        committed.notice = Self.updateBackup(bytes,at:file,onOpen:false)
        return committed
    }
}

enum UnsavedEditChoice {
    case retry, stay, discard

    static func prompt(_ message: String) -> Self {
        let alert = NSAlert()
        alert.messageText = "Couldn’t save your edits"
        alert.informativeText = message + "\n\nDiscarding loses all adjustments and versions since the last successful save."
        alert.addButton(withTitle:"Retry")
        alert.addButton(withTitle:"Stay").keyEquivalent = "\u{1b}"
        alert.addButton(withTitle:"Discard Unsaved Edits").hasDestructiveAction = true
        switch alert.runModal() {
        case .alertFirstButtonReturn: return .retry
        case .alertThirdButtonReturn: return .discard
        default: return .stay
        }
    }
}

extension Library {
    // Always retry the same revision. Reloading here would let a stale session
    // replace another writer’s changes. A backup warning still means committed.
    @discardableResult
    private func saveEdits(_ history: History, leaving: Bool = false) -> Bool {
        guard let item = current else { return true }
        while true {
            do {
                let committed = try history.save(item.historyFile)
                current?.history = committed
                current?.lastSavedHistory = nil
                if item.lastSavedHistory != nil { updateThumbnail() }
                if let notice = committed.notice { error = notice }
                return true
            } catch {
                let saved = item.lastSavedHistory ?? item.history
                current?.lastSavedHistory = saved
                current?.history = history
                guard leaving else {
                    self.error = "Could not save edit history. Darkroom will retry before you leave. " + error.localizedDescription
                    return false
                }
                switch resolveUnsavedEdits(error.localizedDescription) {
                case .retry: continue
                case .stay: return false
                case .discard:
                    current?.history = saved
                    current?.lastSavedHistory = nil
                    current?.values = saved.values
                    refresh()
                    return true
                }
            }
        }
    }

    func prepareToLeave() -> Bool { finishGesture(leaving:true) }

    // Slider events still coalesce while dragging. On release, submit the
    // pending frame now, leaving an already running final render alone.
    func endSliderGesture() {
        finishGesture()
        if pending != nil { render() }
    }

    @discardableResult
    func finishGesture(leaving: Bool = false) -> Bool {
        dragging = false
        guard let item = current, item.values != item.history.values ||
              (leaving && item.lastSavedHistory != nil) else { return true }
        var history = item.history
        history.record(item.values)
        return saveEdits(history, leaving:leaving)
    }

    func edit(_ settings: Settings) {
        guard !busy, let item = current, item.values != settings else { return }
        current?.values = settings
        if !dragging { finishGesture() }
        refresh()
    }

    func step(_ delta: Int) {
        guard !busy else { return }
        finishGesture()
        guard let item = current, item.history.entries.indices.contains(item.history.index + delta) else { return }
        var history = item.history
        history.index += delta
        current?.values = history.values
        saveEdits(history)
        refresh()
    }

    func refresh() {
        guard let item = current else { return }
        before = nil
        if item.values == item.initial {
            stopPreview()
            current?.frame = nil
            current?.rendered = nil
            updateThumbnail()
        } else if item.values == item.rendered {
            stopPreview()
        } else {
            schedulePreview()
            let base = item.rendered ?? item.initial
            guard liveEnabled, live.available, DraftRenderer.supports(base, item.values) else {
                clearDraft()
                return
            }
            if let shown {
                live.submit(shown, from:base, to:item.values) { [weak self] frame in
                    self?.draft = frame
                }
            }
        }
    }

    func clearDraft() {
        live.invalidate()
        draft = nil
    }

    func stopPreview() {
        clearDraft()
        cancelRender()
    }

    private func cancelRender() {
        pending?.cancel()
        pending = nil
        previewHandle?.cancel()
        previewHandle = nil
        previewing = false
    }

    // Coalesce slider events. Only the latest request may publish pixels.
    func schedulePreview() {
        pending?.cancel()
        previewHandle?.cancel()
        previewHandle = nil
        previewing = true
        let task = DispatchWorkItem { [weak self] in self?.render() }
        pending = task
        DispatchQueue.main.asyncAfter(deadline:.now() + 0.18, execute:task)
    }

    func render() {
        guard let item = current, !busy, job == nil else { return }
        cancelRender()
        let handle = OperationHandle()
        previewHandle = handle
        previewing = true
        let work = item.id, settings = item.values
        previewQueue.async {
            guard !handle.cancelled else { return }
            let result = Result {
                let pixels = try Engine.render(work, edits:settings, handle:handle)
                guard !handle.cancelled else { throw CancellationError() }
                return try PreviewFrame(pixels)
            }
            DispatchQueue.main.async {
                guard self.previewHandle === handle, self.current?.id == work,
                      self.current?.values == settings else { return }
                self.clearDraft()
                self.previewHandle = nil
                self.previewing = false
                do {
                    let frame = try result.get()
                    self.current?.frame = frame
                    self.current?.rendered = settings
                    self.updateThumbnail()
                } catch { self.error = error.localizedDescription }
            }
        }
    }
}

extension Session {
    var withoutAdjustments: Settings {
        var reset = initial
        for key in noCrop.keys { reset[key] = values[key] }
        return reset
    }

    var adjustmentCount: Int {
        values.filter { noCrop[$0.key] == nil && initial[$0.key] != $0.value }.count
    }
}

extension Library {
    func adjust(_ key: String, to value: Double, in range: ClosedRange<Double>) {
        guard var settings = current?.values, settings[key] != nil, value.isFinite else { return }
        settings[key] = min(range.upperBound,max(range.lowerBound,(value * 100).rounded() / 100))
        edit(settings)
    }
}

// A version is independent of the bounded undo list. It lives in the same
// atomic file, scoped to the source TIFF, project URL and initial settings.
struct SavedVersion: Codable, Identifiable, Equatable {
    let id: UUID
    let name: String
    let settings: Settings
}

extension Library {
    @discardableResult func saveVersion(_ text: String, settings: Settings? = nil) -> Bool {
        guard canExport, let item = current else { return false }
        let name = text.trimmingCharacters(in:.whitespacesAndNewlines)
        guard !name.isEmpty, name.count <= 80 else {
            error = "Give the version a name between 1 and 80 characters."
            return false
        }
        var history = item.history
        var versions = history.versions ?? []
        guard !versions.contains(where:{ $0.name.localizedCaseInsensitiveCompare(name) == .orderedSame }) else {
            error = "That name is already in use. Choose a different version name."
            return false
        }
        versions.insert(SavedVersion(id:UUID(),name:name,settings:settings ?? item.values),at:0)
        history.versions = versions
        return saveEdits(history)
    }

    func nameVersion() {
        guard canExport, let item = current else { return }
        let alert = NSAlert()
        alert.messageText = "Save a version of " + item.title
        alert.informativeText = "Save these adjustments and crop. You can keep editing and return to this version later."
        let field = NSTextField(frame:NSRect(x:0,y:0,width:280,height:24))
        field.stringValue = "Version " + String((item.history.versions?.count ?? 0) + 1)
        alert.accessoryView = field
        alert.addButton(withTitle:"Save Version")
        alert.addButton(withTitle:"Cancel")
        alert.window.initialFirstResponder = field
        field.selectText(nil)
        if alert.runModal() == .alertFirstButtonReturn { saveVersion(field.stringValue) }
    }

    func restoreVersion(_ id: UUID) {
        guard let version = current?.history.versions?.first(where:{ $0.id == id }),
              !busy, !dragging, cropImage == nil, job == nil, setup == nil else { return }
        if showingLooks { closeLooks() }
        edit(version.settings)
    }
}
