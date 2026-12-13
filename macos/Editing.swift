import AppKit
import CryptoKit

// Each operation owns one helper. Registration happens after stdin closes so
// cancelling during launch can't interrupt the app halfway through a pipe write.
final class OperationHandle {
    private let lock = NSLock()
    private var helper: Process?
    private var stopped = false
    var cancelled: Bool { lock.withLock { stopped } }

    func attach(_ process: Process) {
        lock.withLock {
            helper = process
            if stopped { interrupt() }
        }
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

    static func load(_ file: URL, initial: Settings) -> History {
        let current = Set(initial.keys)
        let previous = current.subtracting(toneDefaults.keys)
        let supported = [current, previous, previous.subtracting(["subjectDetail"]),
                         current.subtracting(neutralRegions.keys), current.subtracting(newKeys)]
        func compatible(_ values: Settings) -> Bool {
            supported.contains(Set(values.keys)) && neutralRegions.keys.allSatisfy {
                validLocal($0,values[$0, default:0])
            }
        }
        guard let data = try? Data(contentsOf:file),
              var restored = try? JSONDecoder().decode(History.self, from:data),
              restored.entries.count <= 101, restored.entries.indices.contains(restored.index),
              restored.entries.allSatisfy(compatible) else {
            return History(entries:[initial])
        }
        restored.entries = restored.entries.map { initial.merging($0) { _, value in value } }
        restored.versions = restored.versions?.filter { compatible($0.settings) }.map {
            SavedVersion(id:$0.id, name:$0.name, settings:initial.merging($0.settings) { _,v in v })
        }
        return restored
    }

    func save(_ file: URL) throws {
        try FileManager.default.createDirectory(at:file.deletingLastPathComponent(), withIntermediateDirectories:true)
        try JSONEncoder().encode(self).write(to:file, options:.atomic)
    }
}

extension Library {
    func saveEdits() {
        guard let item = current else { return }
        do { try item.history.save(item.historyFile) }
        catch { self.error = "Could not save edit history. " + error.localizedDescription }
    }

    func finishGesture() {
        dragging = false
        guard let item = current, item.values != item.history.values else { return }
        current?.history.record(item.values)
        saveEdits()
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
        current?.history.index += delta
        current?.values = item.history.entries[item.history.index + delta]
        saveEdits()
        refresh()
    }

    func refresh() {
        hoveringLook = nil
        guard let item = current else { return }
        before = nil
        if item.values == item.initial {
            stopPreview()
            current?.preview = nil
            current?.rendered = nil
            updateThumbnail()
            display()
        } else if item.values == item.rendered {
            stopPreview()
            display()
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
            let result = Result { try Engine.render(work, edits:settings, handle:handle) }
            DispatchQueue.main.async {
                guard self.previewHandle === handle, self.current?.id == work,
                      self.current?.values == settings else { return }
                self.clearDraft()
                self.previewHandle = nil
                self.previewing = false
                do {
                    let pixels = try result.get()
                    self.current?.preview = pixels
                    self.current?.rendered = settings
                    self.updateThumbnail()
                    self.display()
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
struct SavedVersion: Codable, Identifiable {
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
        do { try history.save(item.historyFile) }
        catch { self.error = "Could not save this version. " + error.localizedDescription; return false }
        current?.history = history
        return true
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
