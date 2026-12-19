import SwiftUI

struct SetupFile: Decodable, Identifiable {
    let id, state, path: String
    let bytes: Int
    var title: String {
        switch id {
        case "bge": return "Background correction"
        case "denoise": return "Noise reduction"
        default: return "Camera colour profiles"
        }
    }
    var size: String { bytes == 0 ? "Siril database" : "\(Int(ceil(Double(bytes)/1e6))) MB" }

    // An abruptly terminated downloader cannot run its Rust cleanup. Restrict
    // recovery to a new, regular temp_beside file from this exact helper.
    var modelPartials: Set<URL> {
        guard id == "bge" || id == "denoise" else { return [] }
        let model = URL(fileURLWithPath:path)
        guard model.lastPathComponent == "model.onnx" else { return [] }
        let folder = model.deletingLastPathComponent()
        let files = (try? FileManager.default.contentsOfDirectory(at:folder,includingPropertiesForKeys:nil)) ?? []
        return Set(files.filter { $0.lastPathComponent.hasPrefix(".model.onnx.") && $0.pathExtension == "tmp" })
    }

    func discardPartial(from pid: pid_t, preserving previous: Set<URL>) {
        guard pid > 1 else { return }
        let prefix = ".model.onnx.\(pid)."
        for file in modelPartials.subtracting(previous) {
            let name = file.lastPathComponent
            let nonce = name.dropFirst(prefix.count).dropLast(4)
            guard name.hasPrefix(prefix), nonce.count == 8,
                  nonce.allSatisfy({ "0123456789abcdef".contains($0) }),
                  let attrs = try? FileManager.default.attributesOfItem(atPath:file.path),
                  attrs[.type] as? FileAttributeType == .typeRegular else { continue }
            // unlink cannot recursively delete a directory if the entry changes.
            _ = unlink(file.path)
        }
    }
}

struct SetupReport: Decodable {
    let gpu: String?
    let runtime: Bool
    let star: String
    let files: [SetupFile]
    var missing: [SetupFile] { files.filter { $0.state == "missing" } }
    var ready: Bool { runtime && files.allSatisfy { $0.state == "ready" } }
    var downloadLabel: String {
        let bytes = missing.reduce(0) { $0 + $1.bytes }
        return bytes == 0 ? "Download profiles" : "Download files · ~\(Int(ceil(Double(bytes)/1e6))) MB"
    }
}

struct SetupState {
    var report: SetupReport?
    var downloading: String?
    var progress = 0
    var stopAfterFile = false
    var failure: String?
    var diagnostic: String?
}

extension Library {
    func start(_ paths: [URL], discoverIn root: URL?, preferences: UserDefaults = .standard) {
        setupPreferences = preferences
        if preferences.bool(forKey:"completedSetupV1") {
            launch(paths,discoverIn:root)
            return
        }
        afterSetup = { [weak self] in
            self?.launch(paths,discoverIn:root)
        }
        checkSetup()
    }

    func leaveSetup() {
        guard !busy else { return }
        if setup?.report?.ready == true { setupPreferences.set(true,forKey:"completedSetupV1") }
        let next = afterSetup
        afterSetup = nil
        next?()
        setup = nil
    }

    func checkSetup() {
        guard !busy, job == nil else { return }
        busy = true
        setup = SetupState()
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result {
                let data = try Engine.stream(["--setup","check"],handle:OperationHandle()) { _ in }
                return try JSONDecoder().decode(SetupReport.self, from:data)
            }
            DispatchQueue.main.async {
                self.busy = false
                do { self.setup?.report = try result.get() }
                catch {
                    self.setup?.failure = "The processing engine couldn’t complete its checks. Try again or reopen Darkroom."
                    self.setup?.diagnostic = error.localizedDescription
                }
            }
        }
    }

    func downloadSetup() {
        guard !busy, let report = setup?.report, report.runtime, let file = report.missing.first else { return }
        busy = true
        setup?.failure = nil
        setup?.diagnostic = nil
        setup?.downloading = file.id
        setup?.progress = 0
        DispatchQueue.global(qos:.userInitiated).async {
            let previous = file.modelPartials
            let handle = OperationHandle()
            let result = Result {
                _ = try Engine.stream(["--setup",file.id],handle:handle) { value in
                    if let pct = Int(value) {
                        DispatchQueue.main.async { self.setup?.progress = pct }
                    }
                }
            }
            if case .failure = result, let pid = handle.exitedPID {
                file.discardPartial(from:pid, preserving:previous)
            }
            let destinationExists = FileManager.default.fileExists(atPath:file.path)
            DispatchQueue.main.async {
                self.busy = false
                self.setup?.downloading = nil
                if case let .failure(error) = result {
                    self.setup?.failure = destinationExists
                        ? "The destination for \(file.title.lowercased()) changed. Choose Check again to review the existing files."
                        : "Couldn’t install \(file.title.lowercased()). Check your connection and free space, then try again."
                    self.setup?.diagnostic = error.localizedDescription
                    self.setup?.stopAfterFile = false
                    return
                }
                let remaining = report.files.map { item in
                    item.id == file.id ? SetupFile(id:item.id,state:"ready",path:item.path,bytes:item.bytes) : item
                }
                self.setup?.report = SetupReport(gpu:report.gpu,runtime:report.runtime,star:report.star,files:remaining)
                if self.setup?.stopAfterFile == true || report.missing.count == 1 {
                    self.checkSetup()
                } else { self.downloadSetup() }
            }
        }
    }
}

struct SetupView: View {
    @ObservedObject var library: Library
    let state: SetupState
    @State private var instructions = false
    @State private var details = false
    var body: some View {
        ScrollView {
            VStack(alignment:.leading,spacing:18) {
                HStack(spacing:16) {
                    Image(systemName:"moon.stars.fill").font(.system(size:34)).foregroundStyle(.blue)
                    VStack(alignment:.leading,spacing:4) {
                        Text(library.afterSetup == nil ? "Processing setup" : "Welcome to Darkroom").font(.largeTitle.bold())
                        Text("Process Seestar photos on your Mac. Your images stay here.").foregroundStyle(.secondary)
                    }
                }
                if let report = state.report {
                    HStack {
                        Label(report.runtime ? "Engine ready" : "Engine unavailable",
                              systemImage:report.runtime ? "checkmark.circle.fill" : "exclamationmark.triangle")
                            .foregroundStyle(report.runtime ? Color.mint : .orange)
                        Spacer()
                        Text(report.gpu ?? "CPU processing · slower").foregroundStyle(.secondary)
                    }
                    VStack(alignment:.leading,spacing:14) {
                        Text("Files for processing").font(.headline)
                        ForEach(report.files) { file in
                            HStack {
                                Image(systemName:file.state == "ready" ? "checkmark.circle.fill" :
                                        file.state == "invalid" ? "exclamationmark.triangle" : "arrow.down.circle")
                                    .foregroundStyle(file.state == "ready" ? Color.mint : file.state == "invalid" ? .orange : .blue)
                                Text(file.title)
                                Spacer()
                                if file.id == state.downloading {
                                    if state.progress == 0 || state.progress == 100 {
                                        ProgressView().controlSize(.small)
                                        Text(state.progress == 100 ? "Verifying…" : "Downloading…")
                                    } else {
                                        ProgressView(value:Double(state.progress),total:100).frame(width:110)
                                        Text("\(state.progress)%").monospacedDigit()
                                    }
                                } else if file.state == "invalid" {
                                    Button("Review in Finder") {
                                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath:file.path)])
                                    }
                                } else {
                                    Text(file.state == "ready" ? "Ready" : file.size).foregroundStyle(.secondary)
                                }
                            }.help(file.path).accessibilityElement(children:.contain).accessibilityLabel(file.title)
                        }
                        Divider()
                        Text("Darkroom downloads and checks the GraXpert models and Siril colour profiles. You don’t need to install either app. The first colour calibration for each patch of sky also needs internet access for Gaia star data.").foregroundStyle(.secondary)
                        if !report.runtime {
                            Text("Reinstall Darkroom to restore the built-in processing engine.").foregroundStyle(.orange)
                        }
                        if report.files.contains(where:{ $0.state == "invalid" }) {
                            Text("A file failed its check. Move the highlighted file or folder aside, then check again. Your existing files were left in place.").foregroundStyle(.orange)
                        }
                    }.padding(18).background(.white.opacity(0.065),in:RoundedRectangle(cornerRadius:14))
                    if library.afterSetup == nil { starNet(report.star) }
                    if !library.busy && report.runtime && !report.missing.isEmpty {
                        Text("Choose Later to browse now. Processing will download any files it needs.").font(.callout).foregroundStyle(.secondary)
                    }
                } else if library.busy {
                    HStack { ProgressView().controlSize(.small); Text("Checking your Mac, models and colour profiles…") }
                }
                if let failure = state.failure {
                    Text(failure).foregroundStyle(.orange)
                    if let message = state.diagnostic {
                        DisclosureGroup("Technical details",isExpanded:$details) {
                            Text(message).font(.caption).textSelection(.enabled)
                        }
                    }
                }
            }.frame(width:580).padding(.horizontal,36).padding(.vertical,24).frame(maxWidth:.infinity)
        }.safeAreaInset(edge:.bottom, spacing:0) {
            actions.frame(width:580).padding(14).frame(maxWidth:.infinity).background(.bar)
        }.frame(maxWidth:.infinity,maxHeight:.infinity).background(Color(white:0.08))
            .preferredColorScheme(.dark)
            .onExitCommand { if !library.busy { library.leaveSetup() } }
    }

    func starNet(_ status: String) -> some View {
        VStack(alignment:.leading,spacing:10) {
            DisclosureGroup(isExpanded:$instructions) {
                VStack(alignment:.leading,spacing:10) {
                    Text("Download StarNet2 for macOS from its official site. Review and accept its terms yourself, then select the extracted command-line folder. Darkroom never installs StarNet automatically.")
                    HStack {
                        Link("Official StarNet downloads",destination:URL(string:"https://starnetastro.com/cli-tools/starnet/")!)
                        Spacer()
                        Button("Choose folder…") {
                            if let folder = library.chooseFolder("Choose the folder containing the StarNet command-line executable.") {
                                guard ["starnet2","starnet++"].contains(where:{
                                    FileManager.default.isExecutableFile(atPath:folder.appendingPathComponent($0).path)
                                }) else {
                                    library.setup?.failure = "Choose the folder containing the StarNet command-line program. You can also continue without it."
                                    library.setup?.diagnostic = nil
                                    return
                                }
                                UserDefaults.standard.set(folder.path,forKey:"starNetFolder")
                                library.checkSetup()
                            }
                        }
                        if UserDefaults.standard.string(forKey:"starNetFolder") != nil {
                            Button("Use automatic detection") {
                                UserDefaults.standard.removeObject(forKey:"starNetFolder")
                                library.checkSetup()
                            }
                        }
                    }
                }.padding(.top,8).disabled(library.busy)
            } label: {
                HStack {
                    Text("StarNet · Optional").font(.headline)
                    Spacer()
                    Text(status == "ready" ? "Available" : status == "blocked" ? "Unavailable" : "Not installed")
                        .foregroundStyle(.secondary)
                }
            }
            Text(status == "ready" ? "Separate stars for finer control over their brightness." :
                 status == "blocked" ? "This copy can’t run on your Mac. Keep stars in your image or choose another installation." :
                 "You can make a finished image without StarNet. Add it later to adjust stars separately.")
                .foregroundStyle(.secondary)
        }.padding(18).background(.white.opacity(0.05),in:RoundedRectangle(cornerRadius:14))
    }

    @ViewBuilder var actions: some View {
        HStack {
            if library.busy {
                if state.downloading != nil {
                    Button(state.stopAfterFile ? "Stopping after this file…" : "Stop after this file") {
                        library.setup?.stopAfterFile = true
                    }.disabled(state.stopAfterFile)
                }
            } else {
                Button("Check again") { library.checkSetup() }
                Spacer()
                let ready = state.report?.ready == true
                if let report = state.report, report.runtime, !report.missing.isEmpty {
                    Button("Later") { library.leaveSetup() }
                    Button(state.failure == nil ? report.downloadLabel : "Retry download") { library.downloadSetup() }
                        .buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
                } else {
                    Button(ready ? "Continue" : "Continue for now") { library.leaveSetup() }
                        .buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
                }
            }
        }.controlSize(.large)
    }
}
