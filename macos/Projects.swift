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

extension Library {
    @discardableResult
    func persistProjects() -> Bool {
        guard let indexFile else { return true }
        do {
            try FileManager.default.createDirectory(at:indexFile.deletingLastPathComponent(),withIntermediateDirectories:true)
            try PropertyListEncoder().encode(projects).write(to:indexFile,options:.atomic)
            return true
        } catch {
            self.error = "Could not save recent projects. " + error.localizedDescription
            return false
        }
    }

    func launch(_ paths: [URL], discoverIn root: URL? = nil) {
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
        guard let item = current, item.values == (item.rendered ?? item.initial) else { return }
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
        finishGesture()
        stopPreview()
        closeLooks()
        current = nil
        shown = nil
        before = nil
        projects.active = nil
        projects.looks = false
        persistProjects()
    }

    func forget(_ id: URL) {
        guard !busy, id != current?.id else { return }
        projects.recent.removeAll { $0.id == id }
        if projects.active == id { projects.active = nil }
        unavailable.remove(id)
        persistProjects()
    }

    func activate(_ item: Session) {
        finishGesture()
        stopPreview()
        closeLooks()
        current = item
        if let notice = item.history.notice { error = notice }
        before = nil
        display()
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
        finishGesture()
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
                            Text("Resume checks your files and reuses completed steps.").font(.callout)
                        }
                        Spacer()
                        Button("Resume processing") { library.resumeImport(pending) }.buttonStyle(.borderedProminent).fixedSize()
                        .accessibilityLabel("Resume processing \(pending.scan.target), \(pending.sourceSummary)")
                        Menu {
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
