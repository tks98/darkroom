import AppKit

// A grant belongs to one history identity. New nights, changed source TIFFs
// and moved projects never inherit permission from their predecessors.
struct AgentAccess {
    struct Grant: Codable {
        let title, revision, parent, neutralID, pixelHash: String
    }
    static var root: URL {
        ProjectIndex.file.deletingLastPathComponent().appendingPathComponent("AgentLibrary",isDirectory:true)
    }
    let folder: URL
    var marker: URL { folder.appendingPathComponent("access.json") }
    var inbox: URL { folder.appendingPathComponent("proposal.json") }

    init(_ item: Session) {
        folder = Self.root.appendingPathComponent(item.historyFile.deletingPathExtension().lastPathComponent,isDirectory:true)
    }

    var grant: Grant? {
        guard let data = try? Data(contentsOf:marker) else { return nil }
        return try? JSONDecoder().decode(Grant.self,from:data)
    }

    var pending: AgentSnapshot.Proposal? {
        guard grant != nil, let data = try? Self.readProposal(inbox) else { return nil }
        return try? JSONDecoder().decode(AgentSnapshot.Proposal.self,from:data)
    }

    static func readProposal(_ url: URL) throws -> Data {
        let attrs = try url.resourceValues(forKeys:[.isRegularFileKey,.fileSizeKey,.isSymbolicLinkKey])
        guard attrs.isRegularFile == true, attrs.isSymbolicLink != true, let size = attrs.fileSize,
              size <= 16384 else { throw CocoaError(.fileReadCorruptFile) }
        return try Data(contentsOf:url)
    }

    // Publish the marker last. A reader racing an update either gets a
    // complete approved revision or fails a checksum and can retry.
    func publish(_ snapshot: AgentSnapshot, title:String, parent:String) throws {
        let fm = FileManager.default
        try fm.createDirectory(at:folder,withIntermediateDirectories:true,attributes:[.posixPermissions:0o700])
        let attrs = try folder.resourceValues(forKeys:[.isSymbolicLinkKey])
        guard attrs.isSymbolicLink != true else { throw CocoaError(.fileWriteNoPermission) }
        let grant = Grant(title:title, revision:snapshot.revision, parent:parent, neutralID:snapshot.neutralID, pixelHash:snapshot.pixelHash)
        try snapshot.pixels.write(to:folder.appendingPathComponent("base.tif"),options:.atomic)
        try snapshot.manifest.write(to:folder.appendingPathComponent("session.json"),options:.atomic)
        try JSONEncoder().encode(grant).write(to:marker,options:.atomic)
    }

    // Crop and regional changes reuse the same neutral pixels. Update just
    // the small manifest. Import independently validates a fresh full render.
    func refresh(_ item:Session, previous:Grant, parent:String) throws -> Bool {
        guard try AgentSnapshot.neutralID(item) == previous.neutralID,
              FileManager.default.fileExists(atPath:folder.appendingPathComponent("base.tif").path) else { return false }
        let data = try AgentSnapshot.manifest(item,pixelHash:previous.pixelHash)
        let grant = Grant(title:previous.title, revision:AgentSnapshot.digest(data), parent:parent,
                          neutralID:previous.neutralID, pixelHash:previous.pixelHash)
        try data.write(to:folder.appendingPathComponent("session.json"),options:.atomic)
        try JSONEncoder().encode(grant).write(to:marker,options:.atomic)
        return true
    }

    static func revoke(_ directory: URL) throws {
        let fm = FileManager.default
        let id = directory.lastPathComponent
        guard id.count == 64, id.allSatisfy({ $0.isHexDigit }),
              directory.deletingLastPathComponent().standardizedFileURL.path == root.standardizedFileURL.path,
              try directory.resourceValues(forKeys:[.isSymbolicLinkKey]).isSymbolicLink != true else {
            throw CocoaError(.fileWriteNoPermission)
        }
        // Only remove files created by this feature, never recursively delete a folder.
        for name in ["access.json","proposal.json","session.json","base.tif"] {
            let url = directory.appendingPathComponent(name)
            if fm.fileExists(atPath:url.path) {
                guard try url.resourceValues(forKeys:[.isRegularFileKey]).isRegularFile == true else {
                    throw CocoaError(.fileWriteNoPermission)
                }
                try fm.removeItem(at:url)
            }
        }
    }
}

extension Library {
    func copyAgentConfiguration() {
        guard let cli = Bundle.main.executableURL?.deletingLastPathComponent()
            .appendingPathComponent("darkroom-cli") else { return }
        let encoder = JSONEncoder()
        encoder.outputFormatting = .withoutEscapingSlashes
        let args = ["mcp","--library",AgentAccess.root.path,"--allow-proposals"]
        guard let command = try? encoder.encode(cli.path), let options = try? encoder.encode(args) else { return }
        let config = "[mcp_servers.darkroom]\ncommand = " + String(decoding:command,as:UTF8.self)
            + "\nargs = " + String(decoding:options,as:UTF8.self)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(config,forType:.string)
    }

    func shareWithAgents() {
        guard let item = current else { return }
        let access = AgentAccess(item)
        if access.grant != nil {
            stopSharing([access.folder])
            return
        }
        guard canExport else { return }
        let alert = NSAlert()
        alert.messageText = "Share this project with local agents?"
        alert.informativeText = "Agents connected to your shared library can read the name below, measurements and previews of this edit and future edits. Darkroom keeps an uncropped copy locally. Your agent may send previews to its provider. Stop sharing from File at any time."
        let field = NSTextField(frame:NSRect(x:0,y:0,width:280,height:24))
        field.stringValue = item.info.target ?? "Shared project"
        alert.accessoryView = field
        alert.addButton(withTitle:"Share Project")
        alert.addButton(withTitle:"Cancel")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let title = field.stringValue.trimmingCharacters(in:.whitespacesAndNewlines)
        guard !title.isEmpty, title.unicodeScalars.count <= 80,
              title.rangeOfCharacter(from:.controlCharacters) == nil else {
            error = "Choose a short name for the shared project."
            return
        }
        busy = true
        publishAgentEdit(item, title:title)
    }

    func stopSharing(_ folders:[URL]) {
        // Serialise deletion with any publish already in progress.
        busy = true
        agentQueue.async {
            let result = Result { for folder in folders { try AgentAccess.revoke(folder) } }
            DispatchQueue.main.async {
                self.busy = false
                if case .failure = result { self.error = "Couldn’t remove all shared files. Check the agent library." }
            }
        }
    }

    func stopAllSharing() {
        let alert = NSAlert()
        alert.messageText = "Stop sharing all projects?"
        alert.informativeText = "Pending proposals will be removed. Saved versions and original projects are kept."
        alert.addButton(withTitle:"Stop Sharing")
        alert.addButton(withTitle:"Cancel")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        do {
            let dirs = try FileManager.default.contentsOfDirectory(at:AgentAccess.root,includingPropertiesForKeys:nil)
            stopSharing(dirs.filter { $0.lastPathComponent.count == 64 && $0.lastPathComponent.allSatisfy { $0.isHexDigit } })
        } catch { self.error = "Couldn’t open the agent library." }
    }

    func publishAgentEdit(_ item:Session,title:String? = nil) {
        let access = AgentAccess(item)
        guard title != nil || access.grant != nil else { return }
        agentQueue.async {
            let result = Result { () throws -> Void in
                let previous = access.grant
                guard let label = title ?? previous?.title else { return }
                let parent = try AgentSnapshot.parent(item)
                if title == nil, let previous {
                    if previous.parent == parent { return }
                    if try access.refresh(item,previous:previous,parent:parent) { return }
                }
                let snapshot = try AgentSnapshot(item)
                try access.publish(snapshot,title:label,parent:parent)
            }
            DispatchQueue.main.async {
                if title != nil { self.busy = false }
                if case .failure = result {
                    self.error = "Couldn’t update the shared edit. Check available space and project files."
                }
            }
        }
    }
}
