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
    let neutralID, pixelHash: String
    var revision: String { Self.digest(manifest) }

    static func digest(_ bytes: Data) -> String {
        SHA256.hash(data:bytes).map { String(format:"%02x",$0) }.joined()
    }

    // Keep previous revision hashes and pending proposals valid at zero detail.
    static func compact(_ values: Settings) -> Settings {
        values.filter { ($0.key != "subjectDetail" && toneDefaults[$0.key] == nil) || $0.value != 0 }
    }

    static func parent(_ item:Session) throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return digest(Data(item.historyFile.lastPathComponent.utf8) + (try encoder.encode(compact(item.values))))
    }

    static func neutral(_ item: Session) -> Settings {
        item.values.merging(neutralRegions) { _,v in v }.merging(noCrop) { _,v in v }
    }

    static func neutralID(_ item: Session) throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return digest(try encoder.encode(compact(neutral(item))))
    }

    static func manifest(_ item:Session, pixelHash:String) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let crop = ["cropX","cropY","cropW","cropH"].map { item.values[$0,default:0] }
        return try encoder.encode(Manifest(sha256:pixelHash,parent:Self.parent(item),
            crop:crop,settings:compact(item.values).filter { neutralRegions[$0.key] != nil }))
    }

    init(_ item: Session) throws {
        // Always use the same unmasked, uncropped TIFF the helper sees before
        // selective editing. Re-render on import to detect changed inputs.
        neutralID = try Self.neutralID(item)
        pixels = try Engine.render(item.id,edits:Self.neutral(item))
        guard let frame = pixelImage(pixels), frame.size.width * frame.size.height <= 16_777_216 else {
            throw CocoaError(.fileReadTooLarge)
        }
        pixelHash = Self.digest(pixels)
        manifest = try Self.manifest(item,pixelHash:pixelHash)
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
        guard p.version == 1, p.revision == revision, (p.settings.keys == neutralRegions.keys ||
              p.settings.keys == automaticDefaults.keys || Set(p.settings.keys) == Set(automaticDefaults.keys).subtracting(["subjectDetail"])),
              p.settings.allSatisfy({ validLocal($0.key,$0.value) }),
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
        if importing { receiveAgentProposal(url,item:item); return }
        busy = true
        previewQueue.async {
            let result = Result { try AgentSnapshot(item).write(in:url) }
            DispatchQueue.main.async {
                self.busy = false
                do { NSWorkspace.shared.activateFileViewerSelecting([try result.get()]) }
                catch { self.error = "Couldn’t create the snapshot. Check the files, destination and 16 megapixel limit." }
            }
        }
    }

    func receiveAgentProposal(_ url:URL,item:Session,shared:Bool = false) {
        guard canExport else { return }
        busy = true
        previewQueue.async {
            let result = Result { () throws -> AgentSnapshot.Proposal in
                let data = try AgentAccess.readProposal(url)
                return try AgentSnapshot(item).validate(data)
            }
            DispatchQueue.main.async {
                self.busy = false
                guard self.current?.id == item.id, self.current?.values == item.values,
                      self.current?.historyFile == item.historyFile else { return }
                do {
                    let proposal = try result.get()
                    let settings = item.values.merging(proposal.settings) { _,v in v }
                    if self.saveVersion(proposal.name,settings:settings), shared {
                        try FileManager.default.removeItem(at:url)
                    }
                } catch {
                    self.error = "Couldn’t verify the proposal. Return to its original edit or discard it and request another."
                }
            }
        }
    }
}
