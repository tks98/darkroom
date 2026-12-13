import AppKit

typealias Settings = [String: Double]

struct Engine {
    static func request(_ work: URL, output: URL? = nil, edits: Settings = [:], handle: OperationHandle? = nil) throws -> Data {
        let process = Process()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("workspace")
        process.arguments = [work.path] + (output.map { [$0.path] } ?? [])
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

    static func jpeg(_ tiff: Data) throws -> Data {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        try tiff.write(to: folder.appendingPathComponent("input.tif"), options:.withoutOverwriting)
        let process = Process()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("workspace")
        process.arguments = ["--jpeg", folder.path]
        try process.run()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw CocoaError(.fileWriteUnknown) }
        return try Data(contentsOf: folder.appendingPathComponent("share.jpg"))
    }

    static func render(_ work: URL, edits: Settings, handle: OperationHandle? = nil) throws -> Data {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let render = folder.appendingPathComponent("render")
        _ = try request(work, output: render, edits: edits, handle:handle)
        return try Data(contentsOf: render.appendingPathComponent("preview.tif"))
    }
}

struct Info: Decodable {
    let values: Settings
    let target, camera, look, subs: String?
    let count, exposure: Double?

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
        let minutes = (count * seconds / 60).rounded()
        guard minutes.isFinite, minutes > 0, minutes < 1e8 else { return nil }
        let total = Int(minutes)
        return total < 60 ? "\(total)m" : "\(total/60)h \(total%60)m"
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
    var values: Settings
    var preview: Data?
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
        initial = info.values.merging(noCrop) { a,_ in a }
        historyFile = try History.location(work:id, original:original, initial:info.values.filter { !newKeys.contains($0.key) })
        history = History.load(historyFile, initial:initial)
        values = history.values
    }
}

final class Library: ObservableObject {
    @Published var setup: SetupState?
    var afterSetup: (() -> Void)?
    var setupPreferences = UserDefaults.standard
    @Published var showingLooks = false
    @Published var thumbnails = [Look:NSImage]()
    let thumbnailQueue = DispatchQueue(label:"Darkroom.looks", qos:.utility)
    @Published var thumbnailFailed = Set<Look>()
    var lookHandle: OperationHandle?
    @Published var cropImage: NSImage?
    @Published var job: ImportJob?
    @Published var current: Session?
    @Published var projects: ProjectIndex
    @Published var opening = false
    @Published var unavailable = Set<URL>()
    let projectQueue = DispatchQueue(label:"Darkroom.projects",qos:.utility)
    let indexFile: URL?

    init(indexFile: URL? = nil) {
        self.indexFile = indexFile
        projects = indexFile.flatMap { try? Data(contentsOf:$0) }
            .flatMap { try? PropertyListDecoder().decode(ProjectIndex.self,from:$0) } ?? ProjectIndex()
    }
    let previewQueue = DispatchQueue(label:"Darkroom.preview", qos:.userInitiated)
    var pending: DispatchWorkItem?
    var previewHandle: OperationHandle?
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
    @Published var busy = false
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
    @Published var shown: NSImage?
    func display() {
        guard let item = current else { return }
        shown = item.preview.flatMap(pixelImage) ?? item.image
    }
    func open() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.message = "Choose processed darkroom work folders containing final.tif."
        if panel.runModal() == .OK { openProjects(panel.urls) }
    }
    func export(jpeg: Bool) {
        guard cropImage == nil, !busy, !previewing, let item = current,
              item.values == (item.rendered ?? item.initial) else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = jpeg ? [.jpeg] : [.tiff]
        panel.nameFieldStringValue = item.name.replacingOccurrences(of:"/", with:"-") + (jpeg ? "-edit.jpg" : "-edit.tif")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        writeExport(to:url, jpeg:jpeg)
    }
    func writeExport(to url: URL, jpeg: Bool, reveal: Bool = true) {
        guard cropImage == nil, !busy, !previewing, let item = current,
              item.values == (item.rendered ?? item.initial) else { return }
        let destination = url.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL
        for path in projects.recent.compactMap({ $0.source }) where !path.isEmpty {
            let raw = URL(fileURLWithPath:path).resolvingSymlinksInPath().standardizedFileURL
            if destination.pathComponents.starts(with:raw.pathComponents) {
                self.error = "Save the export outside the raw exposure folder."
                return
            }
        }
        let pixels = item.preview ?? item.original
        busy = true
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result {
                let data = jpeg ? try Engine.jpeg(pixels) : pixels
                try data.write(to:url, options:.withoutOverwriting)
            }
            DispatchQueue.main.async {
                self.busy = false
                if case let .failure(error) = result { self.error = error.localizedDescription }
                else if reveal { NSWorkspace.shared.activateFileViewerSelecting([url]) }
            }
        }
    }
}
