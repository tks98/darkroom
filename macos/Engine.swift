import AppKit

typealias Settings = [String: Double]

struct Engine {
    static func request(_ work: URL, output: URL? = nil, edits: Settings = [:]) throws -> Data {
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

    static func render(_ work: URL, edits: Settings) throws -> Data {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let render = folder.appendingPathComponent("render")
        _ = try request(work, output: render, edits: edits)
        return try Data(contentsOf: render.appendingPathComponent("preview.tif"))
    }
}

struct Info: Decodable {
    let values: Settings
    let target, camera, look, subs: String?
    let count, exposure: Double?
}

func pixelImage(_ data: Data) -> NSImage? {
    guard let image = NSImage(data: data), let rep = image.representations.first else { return nil }
    // TIFF resolution is in dots per inch. The canvas works in pixels.
    image.size = NSSize(width: rep.pixelsWide, height: rep.pixelsHigh)
    return image
}

struct Session: Identifiable {
    let info: Info
    let id: URL
    let original: Data
    let image: NSImage
    let initial: Settings
    var values: Settings
    var preview: Data?
    var rendered: Settings?
    var name: String {
        guard let target = info.target, !target.isEmpty else { return id.lastPathComponent }
        if target.uppercased().replacingOccurrences(of:" ",with:"") == "NGC3031" { return "M81" }
        return target.hasPrefix("M ") ? "M" + target.dropFirst(2) : target
    }
    var title: String {
        ["M42":"Orion Nebula", "M31":"Andromeda", "M81":"Bode’s Galaxy", "M110":"Messier 110"][name] ?? name
    }
    init(_ work: URL) throws {
        id = work
        let file = work.appendingPathComponent("final.tif")
        original = try Data(contentsOf: file)
        guard let loaded = pixelImage(original) else { throw CocoaError(.fileReadCorruptFile) }
        image = loaded
        info = try JSONDecoder().decode(Info.self, from: Engine.request(work))
        initial = info.values
        values = initial
    }
}

final class Library: ObservableObject {
    @Published var job: ImportJob?
    @Published var items = [Session]()
    @Published var selected = 0
    @Published var busy = false
    @Published var error: String?
    @Published var saved = false
    @Published var shown: NSImage?
    var current: Session? { items.indices.contains(selected) ? items[selected] : nil }
    func display() {
        guard let item = current else { return }
        shown = saved ? item.image : (item.preview.flatMap(pixelImage) ?? item.image)
    }
    func select(_ index: Int) {
        selected = index
        saved = false
        display()
    }
    func add(_ url: URL) {
        if let i = items.firstIndex(where: { $0.id == url }) { select(i); return }
        do { items.append(try Session(url)); select(items.count - 1) }
        catch { self.error = error.localizedDescription }
    }
    func open() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.message = "Choose processed darkroom work folders containing final.tif."
        if panel.runModal() == .OK { panel.urls.forEach(add) }
    }
    func render() {
        guard let item = current, !busy else { return }
        busy = true
        let index = selected
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try Engine.render(item.id, edits: item.values) }
            DispatchQueue.main.async {
                self.busy = false
                do {
                    self.items[index].preview = try result.get()
                    self.items[index].rendered = item.values
                    if self.selected == index { self.saved = false; self.display() }
                } catch { self.error = error.localizedDescription }
            }
        }
    }
    func export(jpeg: Bool) {
        guard let item = current else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = jpeg ? [.jpeg] : [.tiff]
        panel.nameFieldStringValue = item.name.replacingOccurrences(of:"/", with:"-") + (jpeg ? "-edit.jpg" : "-edit.tif")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let destination = url.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL
        for path in items.compactMap({ $0.info.subs }) where !path.isEmpty {
            let raw = URL(fileURLWithPath:path).resolvingSymlinksInPath().standardizedFileURL
            if destination.pathComponents.starts(with:raw.pathComponents) {
                self.error = "Save the export outside the raw exposure folder."
                return
            }
        }
        let pixels = saved ? item.original : item.preview ?? item.original
        busy = true
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result {
                let data = jpeg ? try Engine.jpeg(pixels) : pixels
                try data.write(to:url, options:.withoutOverwriting)
            }
            DispatchQueue.main.async {
                self.busy = false
                if case let .failure(error) = result { self.error = error.localizedDescription }
                else { NSWorkspace.shared.activateFileViewerSelecting([url]) }
            }
        }
    }
}
