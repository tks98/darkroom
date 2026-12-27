import SwiftUI
import ImageIO
import UniformTypeIdentifiers

struct RecentProject: Codable, Identifiable {
    let id: URL
    var title: String
    var details: String
    var opened: Date
    var thumbnail: Data?
    var source: String?
    var history: String?
    var sources, ancestors: [String]?

    var revisionDetails: String {
        guard let ancestors, !ancestors.isEmpty else { return details }
        return "Revision " + String(ancestors.count + 1) + "  ·  " + details
    }

    // Downsample directly from the TIFF. Only the rendered pixels enter the cache.
    static func thumbnail(_ source: CGImageSource?) -> Data? {
        let options = [kCGImageSourceCreateThumbnailFromImageAlways:true,
                       kCGImageSourceThumbnailMaxPixelSize:520] as CFDictionary
        let data = NSMutableData()
        guard let source,
              let image = CGImageSourceCreateThumbnailAtIndex(source,0,options),
              let destination = CGImageDestinationCreateWithData(data,UTType.jpeg.identifier as CFString,1,nil) else { return nil }
        CGImageDestinationAddImage(destination,image,nil)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }
}

struct RecoveryPreview: Identifiable {
    let id: UUID
    let image: NSImage
    let message: String

    init(_ pending: InterruptedImport) throws {
        struct Response: Decodable { let jpeg: Data }
        guard pending.request.work == pending.folder.path,
              pending.request.recovery_id == pending.id.uuidString else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let response = try Engine.stream(["--recovery-preview"], inputData:JSONEncoder().encode(pending.request),
                                         handle:OperationHandle(), onStage:{ _ in })
        let bytes = try JSONDecoder().decode(Response.self,from:response).jpeg
        guard let image = NSImage(data:bytes) else { throw CocoaError(.fileReadCorruptFile) }
        self.image = image
        id = pending.id
        message = "This verified photograph may be from an earlier attempt. " +
            (pending.adjustments == nil ? "" : "Carried edits are still pending. ") +
            "Choose \(pending.recoveryAction) to finish."
    }
}

struct ProjectIndex: Codable {
    static let limit = 24
    static let file = FileManager.default.urls(for:.applicationSupportDirectory,in:.userDomainMask)[0]
        .appendingPathComponent("Darkroom/Library-v1.plist")
    var recent = [RecentProject]()
    var active: URL?
    var looks = false
    var interrupted: [InterruptedImport]?

    mutating func visit(_ item: Session) {
        let history = item.historyFile.lastPathComponent
        let previous = recent.first { $0.id == item.id && $0.history == history }
        recent.removeAll { $0.id == item.id }
        let details = item.info.details(for:item.id)
        recent.insert(RecentProject(id:item.id,title:item.title,details:details,opened:Date(),
                                    thumbnail:previous?.thumbnail,source:item.info.subs,history:history,
                                    sources:item.info.roots,ancestors:item.info.ancestors),at:0)
        recent = Array(recent.prefix(Self.limit))
        active = item.id
        looks = false
    }
}

struct IndexRecovery {
    let message: String
    var backupBytes: Data?
    var backup: ProjectIndex?
    var readable: ProjectIndex?
    var canReplace = false
}

extension ProjectIndex {
    static func read(_ file: URL) throws -> Data? {
        do {
            let attributes = try FileManager.default.attributesOfItem(atPath:file.path)
            guard attributes[.type] as? FileAttributeType == .typeRegular else {
                throw CocoaError(.fileReadUnknown)
            }
            return try Data(contentsOf:file)
        } catch CocoaError.fileReadNoSuchFile { return nil }
    }

    // A single bad record must not hide the other interrupted imports. Only
    // offer this partial list for explicit recovery, never as a normal load.
    static func salvage(_ bytes: Data) -> ProjectIndex? {
        guard let plist = try? PropertyListSerialization.propertyList(from:bytes,format:nil) as? [String:Any] else { return nil }
        func records<T: Decodable & Identifiable>(_ key: String) -> [T] {
            var seen = Set<T.ID>()
            return (plist[key] as? [Any] ?? []).compactMap {
                guard let data = try? PropertyListSerialization.data(fromPropertyList:$0,format:.binary,options:0),
                      let record = try? PropertyListDecoder().decode(T.self,from:data),
                      seen.insert(record.id).inserted else { return nil }
                return record
            }
        }
        let recent: [RecentProject] = records("recent")
        let interrupted: [InterruptedImport] = records("interrupted")
        guard !recent.isEmpty || !interrupted.isEmpty else { return nil }
        return ProjectIndex(recent:recent,interrupted:interrupted)
    }

    var summary: String { "Recent projects: \(recent.count) · Interrupted imports: \(interrupted?.count ?? 0)" }
}

extension Library {
    func loadProjects() {
        guard let indexFile else { return }
        do {
            indexBytes = try ProjectIndex.read(indexFile)
            let decoder = PropertyListDecoder()
            if let indexBytes, let index = try? decoder.decode(ProjectIndex.self,from:indexBytes) {
                projects = index
                indexRecovery = nil
                return
            }
            let copy = try ProjectIndex.read(indexFile.appendingPathExtension("backup"))
            if indexBytes == nil && copy == nil {
                indexRecovery = nil
                return
            }
            let backup = copy.flatMap { try? decoder.decode(ProjectIndex.self,from:$0) }
            let readable = indexBytes.flatMap(ProjectIndex.salvage) ??
                (backup == nil ? copy.flatMap(ProjectIndex.salvage) : nil)
            indexRecovery = IndexRecovery(
                message:indexBytes == nil ? "The library index is missing." : "The library index is damaged.",
                backupBytes:copy,backup:backup,readable:readable,canReplace:true)
        } catch {
            indexRecovery = IndexRecovery(message:"Couldn’t read the library. " + error.localizedDescription)
        }
    }

    func recoverProjects(_ replacement: ProjectIndex) {
        guard let indexFile, let recovery = indexRecovery, recovery.canReplace else { return }
        do {
            let backupFile = indexFile.appendingPathExtension("backup")
            guard try ProjectIndex.read(backupFile) == recovery.backupBytes else {
                error = "The backup changed. Choose Retry to check the library again."
                return
            }
            let folder = indexFile.deletingLastPathComponent().appendingPathComponent("Recovery-" + UUID().uuidString)
            try FileManager.default.createDirectory(at:folder,withIntermediateDirectories:false,
                                                    attributes:[.posixPermissions:0o700])
            try indexBytes?.write(to:folder.appendingPathComponent(indexFile.lastPathComponent),options:.withoutOverwriting)
            try recovery.backupBytes?.write(to:folder.appendingPathComponent(backupFile.lastPathComponent),options:.withoutOverwriting)
            try saveIndex(replacement,to:indexFile)
            projects = replacement
            indexRecovery = nil
        } catch {
            self.error = "Couldn’t recover the library. " + error.localizedDescription
        }
    }

    private func saveIndex(_ index: ProjectIndex, to file: URL) throws {
        try FileManager.default.createDirectory(at:file.deletingLastPathComponent(),withIntermediateDirectories:true)
        let bytes = try PropertyListEncoder().encode(index)
        guard try ProjectIndex.read(file) == indexBytes else {
            throw NSError(domain:"Darkroom",code:5,userInfo:[NSLocalizedDescriptionKey:
                "The library changed on disk. Reopen Darkroom before saving."])
        }
        try bytes.write(to:file,options:.atomic)
        indexBytes = bytes
        // A backup failure must not roll back an import already saved to the primary.
        do {
            try bytes.write(to:file.appendingPathExtension("backup"),options:.atomic)
        } catch {
            self.error = "Library saved, but the backup couldn’t be updated. " + error.localizedDescription
        }
    }

    @discardableResult
    func persistProjects() -> Bool {
        guard let indexFile else { return true }
        guard indexRecovery == nil else { return false }
        do {
            try saveIndex(projects,to:indexFile)
            return true
        } catch {
            self.error = "Could not save recent projects. " + error.localizedDescription
            return false
        }
    }

    func launch(_ paths: [URL], discoverIn root: URL? = nil) {
        guard indexRecovery == nil else { return }
        if !paths.isEmpty {
            openSelection(paths)
        } else if projects.interrupted?.isEmpty == false {
            // Let the user reconnect drives before resuming any expensive processing.
            return
        } else if let active = projects.active {
            openProjects([active], looks:projects.looks)
        } else if projects.recent.isEmpty, let root, let indexFile,
                  !FileManager.default.fileExists(atPath:indexFile.path) {
            // First launch after upgrading. Never crawl the user's home or external drives.
            projectQueue.async {
                let fm = FileManager.default
                let folders = (try? fm.contentsOfDirectory(at:root,includingPropertiesForKeys:[.contentModificationDateKey],
                                                          options:.skipsHiddenFiles)) ?? []
                let found = folders.compactMap { folder -> RecentProject? in
                    guard (try? folder.resourceValues(forKeys:[.isSymbolicLinkKey]).isSymbolicLink) == false,
                          fm.fileExists(atPath:folder.appendingPathComponent("darkroom.toml").path),
                          let date = try? folder.appendingPathComponent("final.tif")
                            .resourceValues(forKeys:[.contentModificationDateKey]).contentModificationDate else { return nil }
                    return RecentProject(id:projectID(folder),
                                         title:folder.lastPathComponent,details:"Processed project",opened:date)
                }.sorted { $0.opened > $1.opened }.prefix(ProjectIndex.limit)
                for var entry in found {
                    let url = entry.id.appendingPathComponent("final.tif")
                    entry.thumbnail = RecentProject.thumbnail(CGImageSourceCreateWithURL(url as CFURL,nil))
                    guard entry.thumbnail != nil else { continue }
                    if let info = try? JSONDecoder().decode(Info.self,from:Engine.request(entry.id)) {
                        entry.title = info.title(for:entry.id)
                        entry.details = info.details(for:entry.id)
                        entry.source = info.subs
                        entry.sources = info.roots
                        entry.ancestors = info.ancestors
                    }
                    let project = entry
                    DispatchQueue.main.async {
                        guard self.projects.recent.count < ProjectIndex.limit,
                              !self.projects.recent.contains(where:{ $0.id == project.id }) else { return }
                        self.projects.recent.append(project)
                        self.persistProjects()
                    }
                }
            }
        }
    }

    func updateThumbnail() {
        // A failed save may still be discarded. Keep Recents and existing
        // agent grants on the committed edit until the retry succeeds.
        guard let item = current, item.lastSavedHistory == nil,
              item.values == (item.rendered ?? item.initial) else { return }
        publishAgentEdit(item)
        let id = item.id, pixels = item.preview ?? item.original, history = item.historyFile.lastPathComponent
        projectQueue.async {
            guard let data = RecentProject.thumbnail(CGImageSourceCreateWithData(pixels as CFData,nil)) else { return }
            DispatchQueue.main.async {
                guard let i = self.projects.recent.firstIndex(where:{ $0.id == id && $0.history == history }) else { return }
                self.projects.recent[i].thumbnail = data
                self.persistProjects()
            }
        }
    }

    func showProjects() {
        guard !busy, cropImage == nil else { return }
        guard prepareToLeave() else { return }
        stopPreview()
        closeLooks()
        current = nil
        before = nil
        projects.active = nil
        projects.looks = false
        persistProjects()
    }

    func forget(_ id: URL) {
        guard !busy, id != current?.id else { return }
        let previous = projects
        projects.recent.removeAll { $0.id == id }
        if projects.active == id { projects.active = nil }
        guard persistProjects() else { projects = previous; return }
        unavailable.remove(id)
    }

    func activate(_ item: Session) {
        guard prepareToLeave() else { return }
        stopPreview()
        closeLooks()
        current = item
        if let notice = item.history.notice { error = notice }
        before = nil
        unavailable.remove(item.id)
        projects.visit(item)
        persistProjects()
        if item.values != item.initial { schedulePreview() }
        else { updateThumbnail() }
    }

    // Open serially, keeping just one full session. With multiple selections the
    // first one should be active and the rest should be available in Recents.
    func openProjects(_ urls: [URL], looks: Bool = false) {
        guard !busy, cropImage == nil, !urls.isEmpty else { return }
        if let pending = projects.interrupted?.first(where:{ entry in
            urls.contains { projectID($0) == projectID(entry.folder) }
        }) {
            guard urls.count == 1 else {
                error = "Open an interrupted project separately to see its read-only preview."
                return
            }
            // A Session would attach history and agent grants before the pending
            // carry-edits step. Keep this snapshot separate from editable projects.
            busy = true
            opening = true
            projectQueue.async {
                let result = Result { try RecoveryPreview(pending) }
                DispatchQueue.main.async {
                    self.busy = false
                    self.opening = false
                    do { self.recoveryPreview = try result.get() }
                    catch { self.error = "Couldn’t verify the last photograph. " + error.localizedDescription }
                }
            }
            return
        }
        guard prepareToLeave() else { return }
        busy = true
        opening = true
        let next = urls.last!
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result { try Session(next) }
            DispatchQueue.main.async {
                self.busy = false
                self.opening = false
                do {
                    self.activate(try result.get())
                    if looks { self.openLooks() }
                } catch {
                    if self.projects.recent.contains(where:{ $0.id == next }) {
                        self.unavailable.insert(next)
                        if self.projects.active == next && self.current == nil {
                            self.projects.active = nil
                            self.persistProjects()
                        }
                    }
                    self.error = "Couldn’t open \(next.lastPathComponent). Reconnect the drive or open the project folder again.\n\n" + error.localizedDescription
                }
                if urls.count > 1 { self.openProjects(Array(urls.dropLast())) }
            }
        }
    }
}

// Keep the helper and the UI together until the current file operation completes.
final class Lifecycle: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let library: Library
    init(_ library: Library) { self.library = library }

    func windowShouldClose(_ sender: NSWindow) -> Bool { canQuit() }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        canQuit() ? .terminateNow : .terminateCancel
    }
    private func canQuit() -> Bool {
        guard library.busy else {
            guard library.prepareToLeave() else { return false }
            library.stopPreview()
            return true
        }
        let alert = NSAlert()
        alert.messageText = "Darkroom is still working"
        alert.informativeText = "Wait for this operation to finish before closing the project."
        if library.importing != nil {
            alert.informativeText = "You can stop the operation. Any partial project will be kept."
            alert.addButton(withTitle:"Keep working")
            alert.addButton(withTitle:"Stop operation")
            if alert.runModal() == .alertSecondButtonReturn { library.cancelImport() }
        } else { alert.runModal() }
        return false
    }
}

struct ProjectCover: View {
    let project: RecentProject
    var body: some View {
        GeometryReader { g in
            if let data = project.thumbnail, let image = NSImage(data:data) {
                Image(nsImage:image).resizable().scaledToFill()
                    .frame(width:g.size.width,height:g.size.height).clipped()
            } else {
                Image(systemName:"moon.stars").font(.largeTitle).foregroundStyle(.secondary)
                    .frame(width:g.size.width,height:g.size.height)
            }
        }.background(.black)
    }
}

struct ProjectBrowser: View {
    @ObservedObject var library: Library
    var body: some View {
        ScrollView {
            VStack(alignment:.leading,spacing:24) {
                HStack {
                    VStack(alignment:.leading,spacing:6) {
                        Text("Recent projects").font(.largeTitle.bold())
                        Text("Open a project or drop an image or Seestar folder here.").foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Open projects…") { library.open() }
                    Button { library.chooseExposures() } label: {
                        Label("Import…",systemImage:"plus")
                    }.buttonStyle(.borderedProminent)
                }.controlSize(.large)
                ForEach(library.projects.interrupted ?? []) { pending in
                    HStack(spacing:16) {
                        Image(systemName:"pause.circle.fill").font(.largeTitle).foregroundStyle(.orange)
                        VStack(alignment:.leading,spacing:5) {
                            Text("Processing interrupted  ·  \(pending.scan.target)").font(.headline).lineLimit(1).truncationMode(.middle)
                            Text(pending.sourceSummary).lineLimit(1).truncationMode(.middle).help(pending.request.subs)
                            Text("\(pending.status)  ·  \(pending.folder.lastPathComponent)").foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(pending.folder.path)
                            Text(pending.scan.imageFormat == nil
                                 ? "Resume checks your files and reuses completed steps."
                                 : "Restart processes the original image again from the beginning.").font(.callout)
                        }
                        Spacer()
                        Button(pending.recoveryAction) { library.resumeImport(pending) }.buttonStyle(.borderedProminent).fixedSize()
                        .accessibilityLabel("\(pending.recoveryAction) \(pending.scan.target), \(pending.sourceSummary)")
                        Menu {
                            Button("View last photograph read-only") { library.openProjects([pending.folder]) }
                            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([pending.folder]) }
                            Button("Dismiss and keep files") { library.forgetImport(pending.id) }
                        } label: { Image(systemName:"ellipsis.circle") }
                        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                        .accessibilityLabel("Recovery options for \(pending.scan.target)")
                    }.padding(18).background(.white.opacity(0.07),in:RoundedRectangle(cornerRadius:14))
                }
                LazyVGrid(columns:[GridItem(.adaptive(minimum:260,maximum:390),spacing:20)],spacing:22) {
                    ForEach(library.projects.recent) { project in
                        VStack(spacing:0) {
                            Button { library.openProjects([project.id]) } label: {
                                VStack(alignment:.leading,spacing:0) {
                                    ProjectCover(project:project).aspectRatio(1.55,contentMode:.fit)
                                    VStack(alignment:.leading,spacing:5) {
                                        Text(project.title).font(.title3.bold()).lineLimit(1)
                                        Text(project.revisionDetails).foregroundStyle(.secondary).lineLimit(1)
                                        Text(project.id.lastPathComponent).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                    }.padding(14)
                                }.contentShape(Rectangle())
                            }.buttonStyle(.plain).help(project.id.path)
                            Divider()
                            HStack {
                                if library.unavailable.contains(project.id) {
                                    Label("Unavailable · retry",systemImage:"externaldrive.badge.exclamationmark").foregroundStyle(.orange)
                                } else {
                                    Text(project.opened,format:.relative(presentation:.named))
                                }
                                Spacer()
                                Menu {
                                    Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([project.id]) }
                                    Button("Remove from Recents") { library.forget(project.id) }
                                } label: { Image(systemName:"ellipsis.circle") }
                                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                                    .accessibilityLabel("Project options")
                            }.foregroundStyle(.secondary).font(.callout).padding(.horizontal,14).frame(height:40)
                        }.background(.white.opacity(0.065),in:RoundedRectangle(cornerRadius:14))
                            .clipShape(RoundedRectangle(cornerRadius:14))
                    }
                }
            }.padding(38)
        }.frame(maxWidth:.infinity,maxHeight:.infinity).background(Color(white:0.07))
    }
}

struct IndexRecoveryView: View {
    @ObservedObject var library: Library
    let recovery: IndexRecovery

    var body: some View {
        VStack(alignment:.leading,spacing:16) {
            Label("Recover your library",systemImage:"exclamationmark.triangle").font(.title.bold())
            Text(recovery.message)
            if recovery.canReplace {
                Text("Darkroom will keep the existing index files in a separate Recovery folder. Project files stay where they are.")
                if let backup = recovery.backup {
                    Button("Restore backup (\(backup.summary))") { library.recoverProjects(backup) }
                }
                if let readable = recovery.readable {
                    Button("Keep readable entries (\(readable.summary))") { library.recoverProjects(readable) }
                }
                if recovery.backup == nil && recovery.readable == nil {
                    Text("No usable backup or entries were found. A new library will have no recent projects or interrupted imports.")
                    Button("Start an empty library") { library.recoverProjects(ProjectIndex()) }
                }
            }
            HStack {
                Button("Retry") { library.loadProjects() }
                if let file = library.indexFile {
                    Button("Show library folder") { NSWorkspace.shared.open(file.deletingLastPathComponent()) }
                }
            }
        }.frame(maxWidth:560).padding(32).frame(maxWidth:.infinity,maxHeight:.infinity)
    }
}
