import AppKit
import CryptoKit
import ImageIO

typealias Settings = [String: Double]

struct Engine {
    static func request(_ work: URL?, output: URL? = nil, edits: Settings = [:], handle: OperationHandle? = nil) throws -> Data {
        let process = Process()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("workspace")
        process.arguments = work.map { [$0.path] + (output.map { [$0.path] } ?? []) } ?? ["--controls"]
        let input = Pipe(), response = Pipe()
        process.standardInput = input
        process.standardOutput = response
        process.standardError = response
        let payload = try JSONEncoder().encode(edits)
        try process.run()
        if output != nil { input.fileHandleForWriting.write(payload) }
        input.fileHandleForWriting.closeFile()
        handle?.attach(process)
        let data = response.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw NSError(domain: "Darkroom", code: 1, userInfo: [NSLocalizedDescriptionKey:
                String(decoding: data.prefix(600), as: UTF8.self)])
        }
        return data
    }

    static func stagePreview(_ folder: URL, _ stage: String, _ handle: OperationHandle, beforeColor: Bool = false) throws -> Data {
        let process = Process(), pipe = Pipe()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("workspace")
        process.arguments = ["--stage-preview", folder.path, stage] + (beforeColor ? ["--before-color"] : [])
        process.qualityOfService = .utility
        process.environment = ProcessInfo.processInfo.environment.merging(["RAYON_NUM_THREADS":"1"]) { _, new in new }
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        try process.run()
        handle.attach(process)
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw CocoaError(.fileReadCorruptFile) }
        return data
    }

    static func jpeg(_ tiff: Data) throws -> Data {
        try inspectPixels(tiff, analyze:false)
    }

    static func analyze(_ tiff: Data, handle: OperationHandle) throws -> Analysis {
        try JSONDecoder().decode(Analysis.self, from:inspectPixels(tiff, analyze:true, handle:handle))
    }

    private static func inspectPixels(_ tiff: Data, analyze: Bool, handle: OperationHandle? = nil) throws -> Data {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        try tiff.write(to: folder.appendingPathComponent("input.tif"), options:.withoutOverwriting)
        let process = Process()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("workspace")
        process.arguments = [analyze ? "--analyze" : "--jpeg", folder.path]
        try process.run()
        handle?.attach(process)
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw CocoaError(.fileWriteUnknown) }
        return try Data(contentsOf: folder.appendingPathComponent(analyze ? "analysis.json" : "share.jpg"))
    }

    static func render(_ work: URL, edits: Settings, handle: OperationHandle? = nil) throws -> Data {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let render = folder.appendingPathComponent("render")
        do {
            try PreviewWorker.shared.render(work,to:render,edits:edits,handle:handle)
        } catch is CocoaError where handle?.cancelled != true {
            // A stopped worker or an unavailable pipe should not lose the edit.
            let retry = folder.appendingPathComponent("retry")
            _ = try request(work,output:retry,edits:edits,handle:handle)
            return try Data(contentsOf:retry.appendingPathComponent("preview.tif"))
        }
        return try Data(contentsOf: render.appendingPathComponent("preview.tif"))
    }
}

struct Info: Decodable {
    let values: Settings
    let presets: [String:Settings]
    let target, camera, look, subs: String?
    var tiffDigest: String?
    let count, exposure: Double?
    var nativeProject: Bool?
    var ancestors, roots: [String]?
    var added: Int?

    func name(for id: URL) -> String {
        guard let target, !target.isEmpty else { return id.lastPathComponent }
        if target.uppercased().replacingOccurrences(of:" ",with:"") == "NGC3031" { return "M81" }
        return target.hasPrefix("M ") ? "M" + target.dropFirst(2) : target
    }
    func title(for id: URL) -> String {
        let name = name(for:id)
        return ["M42":"Orion Nebula", "M31":"Andromeda", "M81":"Bode’s Galaxy", "M110":"Messier 110"][name] ?? name
    }
    var integration: String? {
        guard let count, let seconds = exposure else { return nil }
        return Self.exposureTime(count * seconds)
    }

    static func exposureTime(_ duration: Double) -> String? {
        guard duration.isFinite, duration > 0, duration < 6e9 else { return nil }
        let total = Int(duration.rounded())
        if total == 0 { return "<1s" }
        var parts: [String] = []
        if total >= 3600 { parts.append("\(total/3600)h") }
        if total/60 % 60 > 0 { parts.append("\(total/60 % 60)m") }
        if total % 60 > 0 { parts.append("\(total % 60)s") }
        return parts.joined(separator:" ")
    }

    func details(for id: URL) -> String {
        [name(for:id),integration].compactMap { $0 }.joined(separator:"  ·  ")
    }
}

func pixelImage(_ data: Data) -> NSImage? {
    guard let image = NSImage(data: data), let rep = image.representations.first else { return nil }
    // TIFF resolution is in dots per inch. The canvas works in pixels.
    image.size = NSSize(width: rep.pixelsWide, height: rep.pixelsHigh)
    return image
}

// Only for the Rust helper's single-image, upright preview TIFFs. Decode on
// the render queue before publishing an immutable image to the canvas. Keep
// large mosaics lazy, and always export the unmodified 16-bit source bytes.
struct PreviewFrame {
    let pixels: Data
    let image: NSImage

    init(_ pixels: Data) throws {
        self.pixels = pixels
        // write_tiff_u16_rgb produces uncompressed RGB16 (six bytes/pixel).
        // Reading the properties on this source first can defer decoding to
        // the first draw even when ShouldCacheImmediately is set.
        if pixels.count <= 96 * 1024 * 1024,
           let source = CGImageSourceCreateWithData(pixels as CFData,nil),
           let cg = CGImageSourceCreateImageAtIndex(source,0,[kCGImageSourceShouldCacheImmediately:true] as CFDictionary) {
            image = NSImage(cgImage:cg,size:NSSize(width:cg.width,height:cg.height))
        } else {
            guard let loaded = pixelImage(pixels) else { throw CocoaError(.fileReadCorruptFile) }
            image = loaded
        }
    }
}

// Finder, directory enumeration and CLI paths may disagree about a trailing slash.
func projectID(_ work: URL) -> URL {
    URL(fileURLWithPath:work.resolvingSymlinksInPath().standardizedFileURL.path,isDirectory:true)
}

struct Session: Identifiable {
    var scan: Scan?
    let info: Info
    let id: URL
    let original: Data
    let image: NSImage
    let initial: Settings
    let historyFile: URL
    var history: History
    // A failed primary save keeps the full undo list and versions for discard.
    var lastSavedHistory: History?
    var values: Settings
    var frame: PreviewFrame?
    var preview: Data? { frame?.pixels }
    var rendered: Settings?
    var name: String { info.name(for:id) }
    var title: String { info.title(for:id) }
    var integration: String? { info.integration }
    init(_ work: URL) throws {
        id = projectID(work)
        let file = work.appendingPathComponent("final.tif")
        original = try Data(contentsOf: file)
        guard let loaded = pixelImage(original) else { throw CocoaError(.fileReadCorruptFile) }
        image = loaded
        info = try JSONDecoder().decode(Info.self, from: Engine.request(work))
        if let expected = info.tiffDigest,
           SHA256.hash(data:original).map({ String(format:"%02x",$0) }).joined() != expected {
            throw NSError(domain:"Darkroom",code:6,userInfo:[NSLocalizedDescriptionKey:
                "The finished TIFF no longer matches the project. Restore it or rerun Finish before exporting."])
        }
        guard EditContract.shared != nil else {throw CocoaError(.fileReadCorruptFile)}
        initial = info.values.merging(neutralRegions) { a,_ in a }.merging(noCrop) { a,_ in a }
        let defaults = info.values.filter { !newKeys.contains($0.key) }
        historyFile = try History.location(work:id,original:original,initial:defaults)
        history = try History.open(work:id,file:historyFile,original:original,defaults:defaults,initial:initial)
        values = history.values
    }
}

final class Library: ObservableObject {
    @Published var setup: SetupState?
    var afterSetup: (() -> Void)?
    var setupPreferences = UserDefaults.standard
    @Published var comparingStacks = false
    @Published var exploring = false
    var curves = false
    func openSelective(curves:Bool = false) {
        self.curves = curves
        selecting = true
    }
    @Published var selecting = false
    @Published var analyzing = false
    @Published var showingLooks = false
    @Published var thumbnails = [Look:NSImage]()
    let thumbnailQueue = DispatchQueue(label:"Darkroom.looks", qos:.utility)
    @Published var thumbnailFailed = Set<Look>()
    var lookHandle: OperationHandle?
    @Published var cropImage: NSImage?
    @Published var job: ImportJob?
    @Published var current: Session?
    var resolveUnsavedEdits: (String) -> UnsavedEditChoice = UnsavedEditChoice.prompt
    @Published var projects = ProjectIndex()
    @Published var indexRecovery: IndexRecovery?
    @Published var recoveryPreview: RecoveryPreview?
    var indexBytes: Data?
    @Published var opening = false
    @Published var unavailable = Set<URL>()
    let projectQueue = DispatchQueue(label:"Darkroom.projects",qos:.utility)
    let indexFile: URL?

    init(indexFile: URL? = nil) {
        self.indexFile = indexFile
        loadProjects()
    }
    let agentQueue = DispatchQueue(label:"Darkroom.agent",qos:.utility)
    let previewQueue = DispatchQueue(label:"Darkroom.preview", qos:.userInitiated)
    var pending: DispatchWorkItem?
    var previewHandle: OperationHandle?
    var stagePreviewHandle: OperationHandle?
    var importing: OperationHandle?
    let live = LivePreview()
    @Published var liveEnabled = !UserDefaults.standard.bool(forKey:"disableLiveDrafts") {
        didSet {
            UserDefaults.standard.set(!liveEnabled, forKey:"disableLiveDrafts")
            if !liveEnabled { clearDraft() }
        }
    }
    @Published var draft: NSImage?
    var dragging = false
    @Published var previewing = false
    @Published var stopping = false
    @Published var busy = false {
        didSet {
            // A project open can outlast the slider timer. Let the completion
            // activate or close its project before retrying the same edit.
            guard oldValue, !busy, let pending, let item = current else { return }
            let work = item.id, settings = item.values
            DispatchQueue.main.async { [weak self] in
                guard let self, self.pending === pending, self.current?.id == work,
                      self.current?.values == settings else { return }
                self.render()
            }
        }
    }
    @Published var error: String?
    @Published var before: NSImage?
    @Published var split = 0.5

    func toggleComparison() {
        if before != nil { before = nil; return }
        guard canFrame, let item = current, let rendered = item.rendered, let shown else { return }
        let crop = Framing(item.image.size,rendered).box
        guard crop.size == shown.size else {
            error = "These images have different framing and cannot be aligned."
            return
        }
        split = 0.5
        if crop.size == item.image.size { before = item.image; return }
        // CGImage works in top-left pixel coordinates, matching the Rust crop.
        guard let source = item.image.cgImage(forProposedRect:nil,context:nil,hints:nil),
              let region = source.cropping(to:crop) else {
            error = "Could not prepare the original image for comparison."
            return
        }
        before = NSImage(cgImage:region,size:crop.size)
    }
    var shown: NSImage? { current?.frame?.image ?? current?.image }
    func open() {
        guard canChooseSource else { return }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.message = "Choose a Seestar folder or an existing Darkroom project. You can open several finished projects together."
        if panel.runModal() == .OK { openSelection(panel.urls) }
    }

    func openSelection(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        if urls.count == 1 {
            startImport(urls[0])
        } else if urls.allSatisfy({ FileManager.default.fileExists(atPath:$0.appendingPathComponent("final.tif").path) }) {
            openProjects(urls)
        } else {
            error = "Choose one exposure folder at a time, or select the parent folder to scan multiple nights."
        }
    }
    var canExport: Bool {
        canFrame && !exploring && !selecting && !comparingStacks && !analyzing && !opening && !dragging && job == nil && setup == nil && cropImage == nil
    }

    func export(jpeg: Bool) {
        guard canExport, let item = current else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = jpeg ? [.jpeg] : [.tiff]
        panel.title = jpeg ? "Export JPEG" : "Export 16-bit TIFF"
        panel.message = jpeg ? "Share a full-size photo without camera metadata." : "Keep full precision for further editing. Treat TIFF files as private."
        panel.prompt = "Export"
        panel.isExtensionHidden = false
        do {
            let pictures = try FileManager.default.url(for:.picturesDirectory,in:.userDomainMask,appropriateFor:nil,create:false)
            let target = try ExportDestination(self).suggested(in:pictures,name:item.name,jpeg:jpeg)
            panel.directoryURL = target.deletingLastPathComponent()
            panel.nameFieldStringValue = target.lastPathComponent
        } catch {
            // Keep export available when Pictures is read-only or itself contains the subs.
            panel.directoryURL = FileManager.default.homeDirectoryForCurrentUser
            panel.nameFieldStringValue = jpeg ? "Darkroom-edit.jpg" : "Darkroom-edit.tif"
        }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        writeExport(to:url, jpeg:jpeg)
    }
    func writeExport(to url: URL, jpeg: Bool, reveal: Bool = true) {
        guard canExport, let item = current else { return }
        do { try ExportDestination(self).check(url.deletingLastPathComponent()) }
        catch { self.error = error.localizedDescription; return }
        guard !FileManager.default.fileExists(atPath:url.path) else {
            error = "This file already exists. Choose another name to keep both copies."
            return
        }
        let pixels = item.preview ?? item.original
        busy = true
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result {
                let data = jpeg ? try Engine.jpeg(pixels) : pixels
                try ExportDestination.save(data, to:url)
            }
            DispatchQueue.main.async {
                self.busy = false
                if case let .failure(error) = result { self.error = error.localizedDescription }
                else if reveal { NSWorkspace.shared.activateFileViewerSelecting([url]) }
            }
        }
    }
}

// The last Open panel may have visited a raw folder. Never inherit its location.
struct ExportDestination {
    let protected: [URL]

    // Write beside the destination so a full disk never leaves a partial photo.
    // Another app can create the destination while we encode or write it.
    static func save(_ data: Data, to url: URL) throws {
        try publish(to:url) { try data.write(to:$0, options:.withoutOverwriting) }
    }

    static func publish(to url: URL, write: (URL) throws -> Void) throws {
        let folder = url.deletingLastPathComponent().appendingPathComponent(".darkroom-" + UUID().uuidString, isDirectory:true)
        let file = folder.appendingPathComponent("export")
        do {
            try FileManager.default.createDirectory(at:folder,withIntermediateDirectories:false,attributes:[.posixPermissions:0o700])
            defer {
                _ = unlink(file.path)
                _ = rmdir(folder.path)
            }
            try write(file)
            guard renamex_np(file.path, url.path, UInt32(RENAME_EXCL)) == 0 else {
                throw NSError(domain:NSPOSIXErrorDomain,code:Int(errno))
            }
        } catch {
            let e = error as NSError
            if e.domain == NSPOSIXErrorDomain && [ENOTSUP, EOPNOTSUPP].contains(Int32(e.code)) {
                throw NSError(domain:"Darkroom",code:4,userInfo:[NSLocalizedDescriptionKey:
                    "This drive doesn’t support saving the photo safely. Export to a folder on your Mac, then copy the photo to the drive in Finder."])
            }
            if e.domain == NSCocoaErrorDomain && e.code == NSFileWriteOutOfSpaceError ||
                e.domain == NSPOSIXErrorDomain && e.code == ENOSPC {
                throw NSError(domain:"Darkroom",code:3,userInfo:[NSLocalizedDescriptionKey:
                    "There isn’t enough space to export this photo. Free up space or choose another drive, then export again. Your edits are still here."])
            }
            throw error
        }
    }

    init(_ library: Library) {
        let recent = library.projects.recent
        var folders = recent.map(\.id)
        if let item = library.current { folders.append(item.id) }
        let paths = recent.compactMap(\.source) + [library.current?.info.subs, library.current?.scan?.library, UserDefaults.standard.string(forKey:"darkLibrary")].compactMap { $0 }
        let sources = recent.flatMap { $0.sources ?? [] } + (library.current?.info.roots ?? [])
        folders += sources.map { URL(fileURLWithPath:$0,isDirectory:true) }
        folders += paths.filter { !$0.isEmpty }.map { URL(fileURLWithPath:$0,isDirectory:true) }
        for pending in library.projects.interrupted ?? [] {
            folders.append(pending.folder)
            for path in [pending.request.subs,pending.request.library].compactMap({ $0 }) where !path.isEmpty {
                folders.append(URL(fileURLWithPath:path,isDirectory:true))
            }
        }
        protected = folders.map(projectID)
    }

    func check(_ folder: URL) throws {
        let path = projectID(folder).pathComponents.map { $0.lowercased() }
        if protected.contains(where:{ path.starts(with:$0.pathComponents.map { $0.lowercased() }) }) {
            throw NSError(domain:"Darkroom",code:2,userInfo:[NSLocalizedDescriptionKey:
                "Choose a folder outside your exposures, calibration files and processing projects."])
        }
    }

    func suggested(in pictures: URL, name: String, jpeg: Bool) throws -> URL {
        let folder = pictures.appendingPathComponent("Darkroom Exports",isDirectory:true)
        try check(folder)
        let fm = FileManager.default
        try fm.createDirectory(at:folder,withIntermediateDirectories:true)
        try check(folder)
        let base = name.replacingOccurrences(of:"/",with:"-").replacingOccurrences(of:":",with:"-")
        let extensions = jpeg ? ["jpg","jpeg"] : ["tif","tiff"]
        for i in 1...10000 {
            let stem = folder.appendingPathComponent(base + "-edit" + (i == 1 ? "" : "-\(i)"))
            if !extensions.contains(where:{ fm.fileExists(atPath:stem.appendingPathExtension($0).path) }) {
                return stem.appendingPathExtension(extensions[0])
            }
        }
        throw CocoaError(.fileWriteFileExists)
    }
}
