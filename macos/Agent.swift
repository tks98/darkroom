import AppKit
import CryptoKit

// A portable snapshot carries only pixels, regional settings and opaque hashes.
// It never grants a tool access to the project, history, library or raw folder.
struct AgentSnapshot {
    struct Manifest: Encodable {
        let version = 1
        let sha256: String
        let parent: String
        let crop: [Double]
        let settings: Settings
    }
    struct Proposal: Decodable {
        let version: Int
        let name, revision: String
        let settings: Settings
    }
    let manifest, pixels: Data
    var revision: String { Self.digest(manifest) }

    static func digest(_ bytes: Data) -> String {
        SHA256.hash(data:bytes).map { String(format:"%02x",$0) }.joined()
    }

    init(_ item: Session) throws {
        // Always use the same unmasked, uncropped TIFF the helper sees before
        // selective editing. Re-render on import to detect changed inputs.
        let neutral = item.values.merging(neutralRegions) { _,v in v }.merging(noCrop) { _,v in v }
        pixels = try Engine.render(item.id,edits:neutral)
        guard let frame = pixelImage(pixels), frame.size.width * frame.size.height <= 16_777_216 else {
            throw CocoaError(.fileReadTooLarge)
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let parent = Data(item.historyFile.lastPathComponent.utf8) + (try encoder.encode(item.values))
        let crop = ["cropX","cropY","cropW","cropH"].map { item.values[$0,default:0] }
        manifest = try encoder.encode(Manifest(sha256:Self.digest(pixels),parent:Self.digest(parent),
            crop:crop,settings:item.values.filter { neutralRegions[$0.key] != nil }))
    }

    func write(in folder: URL) throws -> URL {
        let dest = folder.appendingPathComponent("Darkroom-" + UUID().uuidString,isDirectory:true)
        try FileManager.default.createDirectory(at:dest,withIntermediateDirectories:false,
                                                 attributes:[.posixPermissions:0o700])
        try pixels.write(to:dest.appendingPathComponent("base.tif"),options:.withoutOverwriting)
        try manifest.write(to:dest.appendingPathComponent("session.json"),options:.withoutOverwriting)
        return dest
    }

    func validate(_ data: Data) throws -> Proposal {
        let p = try JSONDecoder().decode(Proposal.self,from:data)
        guard p.version == 1, p.revision == revision, p.settings.keys == neutralRegions.keys,
              p.settings.values.allSatisfy({ (-1.0...1.0).contains($0) }),
              p.name.rangeOfCharacter(from:.controlCharacters) == nil else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return p
    }
}

extension Library {
    func agentSnapshot(importing: Bool) {
        guard canExport, let item = current else { return }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = !importing
        panel.canChooseFiles = importing
        panel.canCreateDirectories = !importing
        panel.prompt = importing ? "Add Version" : "Create Snapshot"
        panel.message = importing
            ? "Select a proposal for this edit. It will appear in Versions without replacing your edit."
            : "Choose a private folder outside your originals. The snapshot includes the full uncropped photograph. An agent may send previews to its provider."
        if importing { panel.allowedContentTypes = [.json] }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        if !importing {
            do { try ExportDestination(self).check(url) }
            catch { self.error = error.localizedDescription; return }
        }
        busy = true
        previewQueue.async {
            let result = Result { () -> (URL?,AgentSnapshot.Proposal?) in
                if importing {
                    let attrs = try url.resourceValues(forKeys:[.isRegularFileKey,.fileSizeKey])
                    guard attrs.isRegularFile == true, let size = attrs.fileSize, size <= 16384 else {
                        throw CocoaError(.fileReadCorruptFile)
                    }
                    let data = try Data(contentsOf:url)
                    return (nil,try AgentSnapshot(item).validate(data))
                }
                return (try AgentSnapshot(item).write(in:url),nil)
            }
            DispatchQueue.main.async {
                self.busy = false
                guard self.current?.id == item.id, self.current?.values == item.values,
                      self.current?.historyFile == item.historyFile else { return }
                do {
                    let (folder,proposal) = try result.get()
                    if let folder { NSWorkspace.shared.activateFileViewerSelecting([folder]) }
                    if let proposal {
                        let settings = item.values.merging(proposal.settings) { _,v in v }
                        self.saveVersion(proposal.name,settings:settings)
                    }
                } catch {
                    self.error = importing
                        ? "Couldn’t verify the proposal. Open the exact edit used for the snapshot or create a new snapshot."
                        : "Couldn’t create the snapshot. Check the files, destination and 16 megapixel limit."
                }
            }
        }
    }
}
