import SwiftUI

struct Scan: Codable {
    let target, camera, filter: String
    var digest: String
    let look, reason: String
    let exposure: Double
    let count, flagged, duplicates: Int
    var library, issue: String?
    var dark: String?
    var darkDelta: Double?
    let starNet: Bool
    var imageFormat: String?
    var width, height: Int?
    var displayOnly, calibrate: Bool?
    var group: String?
    var priorCount, otherLights: Int?
    var priorLook, priorMode: String?
    var priorSeparate: Bool?
    var skipped, stacks, omitted: Int?
    var frames: [LightFrame]?
    var previews: [Data]?
    var groupDigest: String?
}

private struct CalibrationReview: Decodable {
    let digest: String
    let library, issue, dark: String?
    let darkDelta: Double?
}

struct ImportRequest: Codable {
    let subs: String
    var remembered, library, work, digest, look: String?
    var separate, skip_dark, resume: Bool?
    var recovery_id, image_mode: String?
    var group, mode, parent: String?
    var excluded: [Int]?
    var scan_detail, group_digest: String?
}

struct InterruptedImport: Codable, Identifiable {
    let id: UUID
    let folder: URL
    let request: ImportRequest
    let scan: Scan
    var adjustments: Settings?
    var stage = "prepare"

    var recoveryAction: String { scan.imageFormat == nil ? "Resume processing" : "Restart processing" }

    var sourceSummary: String {
        let source = URL(fileURLWithPath:request.subs, isDirectory:scan.imageFormat == nil)
        let name = source.lastPathComponent
        let location = source.pathComponents
        let label = location.count > 3 && location[1] == "Volumes" ? location[2] + " / " + name : name
        guard scan.imageFormat == nil else { return label }
        let count = scan.count - (request.excluded?.count ?? 0)
        let kind = request.parent == nil ? "selected" : "new"
        return "\(label)  ·  \(count) \(kind) " + (count == 1 ? "exposure" : "exposures")
    }

    func checkRecoveryFiles() throws {
        var required = [("source", request.subs), ("project", folder.path)]
        if let parent = request.parent { required.append(("previous project", parent)) }
        if let dark = request.library, request.skip_dark != true { required.append(("calibration", dark)) }
        if let (kind, path) = required.first(where:{ !FileManager.default.fileExists(atPath:$0.1) }) {
            throw NSError(domain:"Darkroom",code:4,userInfo:[NSLocalizedDescriptionKey:
                "The \(kind) is unavailable. Reconnect the drive or restore the original location, then choose \(recoveryAction). This import is still in the library.\n\n" + path])
        }
    }

    // A native assertion stops the helper before ONNX Runtime can return an
    // error. Retry only the known denoising abort, once in a fresh process.
    // Resume makes Rust recheck the input digest, marker, recipe and outputs.
    func process(resume: Bool, handle: OperationHandle, onRetry: () -> Void,
                 attempt: (ImportRequest) throws -> Void) throws {
        var payload = request
        payload.resume = resume
        if resume { try checkRecoveryFiles() }
        guard !handle.cancelled else { throw CancellationError() }
        do {
            try attempt(payload)
        } catch let failure as DenoiseAbort {
            guard !handle.cancelled else { throw CancellationError() }
            guard scan.imageFormat == nil, payload.image_mode == nil,
                  payload.work == folder.path, payload.recovery_id == id.uuidString else { throw failure }
            try checkRecoveryFiles()
            payload.resume = true
            onRetry()
            guard !handle.cancelled else { throw CancellationError() }
            try attempt(payload)
        }
    }

    var status: String {
        switch stage {
        case "prepare": return "Checking exposures"
        case "bge": return "Background removal"
        case "starnet": return "Star separation"
        default: return stage.capitalized
        }
    }
}

struct DenoiseAbort: LocalizedError {
    var errorDescription: String? {
        "Core ML stopped while reducing noise. Your originals are unchanged. You can try again from the project library."
    }

    static func matches(_ line: String) -> Bool {
        line.contains("MPSGraphTensorData") && line.contains("shape.count = 0 != strides.count = 4")
    }
}

struct WorkProgress {
    let unit: String
    let done, total: Int
    var fraction: Double { Double(done) / Double(total) }
    var startingDenoise: Bool { unit == "tiles" && done == 0 }
    var detail: String {
        if startingDenoise { return "Processing the first tiles…" }
        return "\(done) of \(total) \(unit)  ·  \(Int(fraction * 100))%"
    }
    var title: String {
        switch unit {
        case "frames": return "Checking exposures"
        case "rows": return "Combining rows"
        default: return "Reducing noise"
        }
    }

    init?(_ record: String) {
        let fields = record.split(separator:" ")
        guard fields.count == 3, ["frames","rows","tiles"].contains(fields[0]),
              let count = Int(fields[1]), let size = Int(fields[2]),
              size > 0, (0...size).contains(count) else { return nil }
        unit = String(fields[0])
        done = count
        total = size
    }

    static func elapsed(_ seconds: TimeInterval) -> String {
        guard seconds.isFinite, seconds < Double(Int.max) else { return "—" }
        let n = Int(max(0, seconds))
        return String(format:"%d:%02d:%02d", n / 3600, n / 60 % 60, n % 60)
    }
}

struct ImportJob {
    var stageImage: NSImage?
    var stageCaption = ""
    var started = ContinuousClock.now
    var progress: WorkProgress?
    var retryingDenoise = false

    mutating func update(_ value: WorkProgress) {
        guard stage == (value.unit == "tiles" ? "denoise" : "stack") else { return }
        // Parallel frame completions can arrive out of order. Zero starts a new attempt.
        if value.unit == "frames", value.done > 0, let last = progress,
           last.unit == "frames" && last.done >= value.done { return }
        progress = value
    }

    var request: ImportRequest
    var scan: Scan?
    var stage: String?
    var destination: URL
    var catalog: ExposureCatalog?
    var observations = [Observation]()
    var excluded = Set<Int>()
    var mode = StackMode.recommended
    var carryEdits = true
    var look = "galaxy"
    var separate = false
    func spokenStep(_ i: Int, current: Int) -> String {
        let title = i == current ? progress?.title ?? stages[i].1 : stages[i].1
        let state = i < current ? "Complete" : i == current ? "In progress" : "Waiting"
        return title + ", " + state
    }

    var stages: [(String, String)] {
        var steps = [("stack","Aligning and combining exposures"), ("bge","Removing sky gradients"),
                     ("color","Calibrating colour with Gaia stars"), ("denoise","Reducing noise"),
                     ("stretch","Revealing faint detail")]
        if let mode = request.image_mode {
            steps.removeAll { key, _ in
                mode == "display" || key == "stack" || (mode == "stretch" && key != "stretch") ||
                    (key == "color" && scan?.calibrate != true)
            }
        }
        if separate && look != "cluster" { steps.append(("starnet","Separating stars")) }
        return steps + [("finish","Finishing the image")]
    }
}

extension Engine {
    // Only explicit helper records drive the UI. Other lines are bounded diagnostics.
    static func run(_ request: ImportRequest, handle: OperationHandle, onProgress: @escaping (WorkProgress) -> Void = { _ in }, onStage: @escaping (String) -> Void) throws -> Inspection? {
        let data = try stream(["--session"], inputData:JSONEncoder().encode(request), handle:handle, onProgress:onProgress, onStage:onStage)
        if request.work != nil { return nil }
        let decoder = JSONDecoder()
        if let catalog = try? decoder.decode(ExposureCatalog.self,from:data) { return .catalog(catalog) }
        let scan = try decoder.decode(Scan.self,from:data)
        guard scan.imageFormat != nil || (scan.frames?.count == scan.count && scan.previews?.count == scan.count) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return .ready(scan)
    }

    static func processingFailure(_ diagnostic: String, denoising: Bool, signalled: Bool) -> String {
        if denoising && (signalled || diagnostic.isEmpty || diagnostic.hasPrefix("denoise backend:")) {
            return "Noise reduction stopped unexpectedly. Check free disk space, close other apps and resume processing from the library."
        }
        if signalled || diagnostic.isEmpty {
            return "Processing stopped unexpectedly. Check free disk space and the project logs."
        }
        return diagnostic
    }

    static func stream(_ arguments: [String], inputData: Data = Data(), handle: OperationHandle,
                       onProgress: @escaping (WorkProgress) -> Void = { _ in }, onStage: @escaping (String) -> Void) throws -> Data {
        let process = Process()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("workspace")
        process.arguments = arguments
        if let dir = UserDefaults.standard.string(forKey:"starNetFolder") {
            var environment = ProcessInfo.processInfo.environment
            environment["DARKROOM_STARNET_DIR"] = dir
            process.environment = environment
        }
        let input = Pipe(), output = Pipe()
        process.standardInput = input
        process.standardOutput = output
        process.standardError = output
        try process.run()
        input.fileHandleForWriting.write(inputData)
        input.fileHandleForWriting.closeFile()
        handle.attach(process)
        var pending = Data(), result: Data?
        var diagnostic = ""
        var denoising = false, shapeAssertion = false
        while true {
            let bytes = output.fileHandleForReading.availableData
            if bytes.isEmpty { break }
            // The contact sheet can span thousands of pipe reads. Search only
            // the new chunk and decode the JSON directly from UTF-8 data.
            var start = bytes.startIndex
            while let newline = bytes[start...].firstIndex(of:10) {
                pending.append(bytes[start..<newline])
                start = bytes.index(after:newline)
                if pending.starts(with:"@scan ".utf8) {
                    result = Data(pending.dropFirst(6))
                } else {
                    let line = String(decoding:pending,as:UTF8.self)
                    if line.hasPrefix("@stage ") {
                        denoising = line == "@stage denoise"
                        shapeAssertion = false
                        onStage(String(line.dropFirst(7)))
                    }
                    else if line.hasPrefix("@progress ") {
                        if let value = WorkProgress(String(line.dropFirst(10))) { onProgress(value) }
                    }
                    else if !line.isEmpty {
                        diagnostic = String(line.suffix(800))
                        if denoising && DenoiseAbort.matches(line) { shapeAssertion = true }
                    }
                }
                pending.removeAll(keepingCapacity:true)
            }
            pending.append(bytes[start...])
            if pending.count > 65536 && !pending.starts(with:"@scan ".utf8) { pending.removeAll() }
        }
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            // A process abort may leave its final diagnostic without a newline.
            let tail = String(decoding:pending, as:UTF8.self).trimmingCharacters(in:.whitespacesAndNewlines)
            if denoising, process.terminationReason == .uncaughtSignal, process.terminationStatus == SIGABRT,
               shapeAssertion || DenoiseAbort.matches(tail) {
                throw DenoiseAbort()
            }
            throw NSError(domain:"Darkroom", code:1, userInfo:[NSLocalizedDescriptionKey:
                processingFailure(tail.isEmpty ? diagnostic : String(tail.suffix(800)),
                                  denoising:denoising, signalled:process.terminationReason == .uncaughtSignal)])
        }
        return result ?? Data()
    }
}

extension Library {
    func chooseFolder(_ prompt: String) -> URL? {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = false
        panel.message = prompt
        return panel.runModal() == .OK ? panel.url : nil
    }

    var canChooseSource: Bool {
        indexRecovery == nil && setup == nil && job == nil && cropImage == nil && !busy && !opening &&
            !dragging && !comparingStacks && !exploring && !selecting && !analyzing
    }

    func chooseExposures() {
        guard canChooseSource else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.message = "Choose a Seestar folder, an existing project, or a FITS, TIFF, PNG or JPEG image."
        panel.prompt = "Import"
        if panel.runModal() == .OK, let url = panel.url { startImport(url) }
    }

    func drop(_ urls: [URL]) -> Bool {
        guard canChooseSource, let url = urls.first, url.isFileURL else { return false }
        guard urls.count == 1 else { error = "Drop one target folder at a time."; return false }
        return startImport(url)
    }

    @discardableResult
    func startImport(_ url: URL) -> Bool {
        guard !busy, prepareToLeave() else { return false }
        let folder = url.resolvingSymlinksInPath()
        let fm = FileManager.default
        if fm.fileExists(atPath: folder.appendingPathComponent("final.tif").path) &&
            fm.fileExists(atPath: folder.appendingPathComponent("darkroom.toml").path) {
            job = nil
            openProjects([folder])
            return true
        }
        closeLooks()
        before = nil
        let remembered = UserDefaults.standard.string(forKey:"darkLibrary")
        let pictures = fm.urls(for:.picturesDirectory, in:.userDomainMask)[0]
        let destination = pictures.appendingPathComponent("Darkroom", isDirectory:true)
        job = ImportJob(request:ImportRequest(subs:folder.path, remembered:remembered), destination:destination)
        inspect()
        return true
    }

    // The next stage starts only after its input has been fully written.
    // Never read a partial product or delay the pipeline for a preview.
    func previewInput(for stage: String, folder: URL, owner: OperationHandle) {
        guard importing === owner, !owner.cancelled else { return }
        let input: (String, String)
        switch stage {
        case "bge": input = ("stack", "Linear stack")
        case "color": input = ("bge", "Background corrected")
        case "denoise": input = job?.scan?.calibrate == false
            ? ("bge", "Background corrected") : ("color", "Colour calibrated")
        case "stretch": input = ("denoise", job?.request.image_mode == "stretch" ? "Linear input" : "Noise reduced")
        case "starnet", "finish":
            guard job?.request.image_mode != "display" else { return }
            input = ("stretch", "Stretched image")
        default: return
        }
        if job?.stageCaption == input.1 { return }
        let beforeColor = (input.0 == "stack" || input.0 == "bge") &&
            job?.stages.contains(where: { $0.0 == "color" }) == true
        stagePreviewHandle?.cancel()
        let handle = OperationHandle()
        stagePreviewHandle = handle
        DispatchQueue.global(qos:.utility).async {
            guard !handle.cancelled, let data = try? Engine.stagePreview(folder, input.0, handle, beforeColor:beforeColor) else { return }
            DispatchQueue.main.async {
                guard self.importing === owner, !owner.cancelled, self.stagePreviewHandle === handle,
                      let image = NSImage(data:data) else { return }
                self.job?.stageImage = image
                self.job?.stageCaption = input.1
            }
        }
    }

    func cancelImport() {
        guard let importing else { return }
        stopping = true
        stagePreviewHandle?.cancel()
        importing.cancel()
    }

    func inspect() {
        guard var request = job?.request, !busy else { return }
        if let job, let scan = job.scan, job.excluded.count < scan.count {
            request.excluded = job.excluded.sorted()
            request.group_digest = scan.groupDigest
        }
        let inspection = request
        stopPreview()
        busy = true
        let handle = OperationHandle()
        importing = handle
        let previous = job?.scan?.frames?.map(\.file)
        let firstScan = previous == nil
        job?.scan = nil
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result { try Engine.run(inspection, handle:handle) { _ in } }
            DispatchQueue.main.async {
                self.busy = false
                self.importing = nil
                self.stopping = false
                if handle.cancelled { self.job = nil; return }
                do {
                    guard let reply = try result.get() else { throw CocoaError(.fileReadCorruptFile) }
                    if case .catalog(let catalog) = reply {
                        self.job?.catalog = catalog
                        return
                    }
                    guard case .ready(let scan) = reply else { return }
                    if previous != scan.frames?.map(\.file) { self.job?.excluded = [] }
                    self.job?.request.group = scan.group
                    self.job?.observations = LightFrame.sessions(scan.frames ?? [])
                    self.job?.scan = scan
                    if firstScan {
                        self.job?.look = scan.priorLook ?? scan.look
                        self.job?.mode = StackMode(rawValue:scan.priorMode ?? "") ?? .recommended
                        self.job?.separate = scan.starNet && (inspection.parent == nil || scan.priorSeparate == true)
                    } else if !scan.starNet { self.job?.separate = false }
                    if let folder = scan.library { UserDefaults.standard.set(folder, forKey:"darkLibrary") }
                } catch {
                    self.job = nil
                    self.error = error.localizedDescription
                }
            }
        }
    }

    // Commit the exclusions and the reviewed calibration together. While the
    // helper reads headers, keep the previous review intact and disable Process.
    func reviewSelection(_ excluded: Set<Int>) {
        guard let job, let scan = job.scan, !busy, excluded != job.excluded else { return }
        guard excluded.count < scan.count else { self.job?.excluded = excluded; return }
        var request = job.request
        request.scan_detail = "calibration"
        request.group_digest = scan.groupDigest
        request.excluded = excluded.sorted()
        let review = request
        let handle = OperationHandle()
        importing = handle
        busy = true
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result {
                let data = try Engine.stream(["--session"], inputData:JSONEncoder().encode(review), handle:handle) { _ in }
                return try JSONDecoder().decode(CalibrationReview.self, from:data)
            }
            DispatchQueue.main.async {
                guard self.importing === handle else { return }
                self.importing = nil
                self.busy = false
                self.stopping = false
                guard !handle.cancelled else { return }
                do {
                    let match = try result.get()
                    var updated = scan
                    updated.digest = match.digest
                    updated.library = match.library
                    updated.dark = match.dark
                    updated.darkDelta = match.darkDelta
                    updated.issue = match.issue
                    self.job?.scan = updated
                    self.job?.excluded = excluded
                } catch { self.error = error.localizedDescription }
            }
        }
    }

    func process() {
        guard let job, var scan = job.scan, !busy, job.excluded.count < scan.count else { return }
        let slug = String(scan.target.filter { $0.isLetter || $0.isNumber }.prefix(32))
        let folder = job.destination.appendingPathComponent((slug.isEmpty ? "Session" : slug) + "-" + UUID().uuidString.prefix(8), isDirectory:true)
        var request = job.request
        request.mode = job.mode.rawValue
        request.excluded = job.excluded.sorted()
        scan.omitted = job.excluded.count
        // Recovery only needs the digest and selection, never the contact sheet.
        scan.frames = nil
        scan.previews = nil
        if let selected = scan.library { request.library = selected }
        request.digest = scan.digest
        request.work = folder.path
        request.look = job.look
        request.separate = job.separate && job.look != "cluster"
        let id = UUID()
        request.recovery_id = id.uuidString
        var pending = InterruptedImport(id:id,folder:folder,request:request,scan:scan)
        if let parent = request.parent {
            guard let current, current.id.path == parent else { return }
            if job.carryEdits && job.look == scan.priorLook {
                pending.adjustments = current.transferableEdits
            }
        }
        projects.interrupted = [pending] + (projects.interrupted ?? [])
        guard persistProjects() else {
            projects.interrupted?.removeFirst()
            return
        }
        runImport(pending, resume:false)
    }

    func resumeImport(_ pending: InterruptedImport) {
        guard !busy, job == nil, cropImage == nil,
              projects.interrupted?.contains(where:{ $0.id == pending.id }) == true, prepareToLeave() else { return }
        job = ImportJob(request:pending.request,scan:pending.scan,
                        destination:pending.folder.deletingLastPathComponent(),
                        look:pending.request.look ?? pending.scan.look,
                        separate:pending.request.separate == true)
        runImport(pending,resume:true)
    }

    func forgetImport(_ id: UUID) {
        guard !busy else { return }
        let previous = projects.interrupted
        projects.interrupted?.removeAll { $0.id == id }
        if !persistProjects() { projects.interrupted = previous }
    }

    private func runImport(_ pending: InterruptedImport, resume: Bool) {
        let folder = pending.folder
        busy = true
        let handle = OperationHandle()
        importing = handle
        job?.stageImage = nil
        job?.stageCaption = ""
        if let selection = job, let previews = selection.scan?.previews,
           let index = previews.indices.first(where:{ !selection.excluded.contains($0) && !previews[$0].isEmpty }) {
            job?.stageImage = NSImage(data:previews[index])
            job?.stageCaption = "Single exposure · before stacking"
        }
        job?.started = .now
        job?.progress = nil
        job?.stage = "prepare"
        job?.retryingDenoise = false
        DispatchQueue.global(qos:.userInitiated).async {
            let result = Result {
                try pending.process(resume:resume, handle:handle, onRetry:{
                    DispatchQueue.main.async {
                        guard self.importing === handle else { return }
                        self.job?.retryingDenoise = true
                        self.job?.progress = nil
                    }
                }) { payload in
                    _ = try Engine.run(payload, handle:handle, onProgress:{ value in
                        DispatchQueue.main.async {
                            guard self.importing === handle else { return }
                            self.job?.update(value)
                        }
                    }) { stage in
                        DispatchQueue.main.async {
                            guard self.importing === handle else { return }
                            self.job?.progress = nil
                            self.job?.stage = stage
                            self.previewInput(for:stage,folder:folder,owner:handle)
                            if let i = self.projects.interrupted?.firstIndex(where:{ $0.id == pending.id }) {
                                self.projects.interrupted?[i].stage = stage
                                self.persistProjects()
                            }
                        }
                    }
                }
                if handle.cancelled { throw CancellationError() }
                var result = try Session(folder)
                if let changes = pending.adjustments { try result.inherit(changes) }
                return result
            }
            let initialized = FileManager.default.fileExists(atPath:folder.appendingPathComponent(".darkroom-import.json").path)
            DispatchQueue.main.async {
                self.busy = false
                self.importing = nil
                self.stopping = false
                self.stagePreviewHandle?.cancel()
                self.stagePreviewHandle = nil
                if case .success(var session) = result, !handle.cancelled {
                    self.projects.interrupted?.removeAll { $0.id == pending.id }
                    session.scan = pending.scan
                    self.job = nil
                    self.activate(session)
                    self.openLooks()
                    return
                }
                if !resume && !initialized && self.job?.stage == "prepare" {
                    // No stage could have started. Keep the review open for a fresh attempt.
                    self.forgetImport(pending.id)
                    self.job?.stage = nil
                } else {
                    self.job = nil
                    self.showProjects()
                }
                if !handle.cancelled, case .failure(let error) = result {
                    self.error = error.localizedDescription + "\n\nProject destination: " + folder.path
                }
            }
        }
    }
}

struct ImportView: View {
    @ObservedObject var library: Library
    var body: some View {
        VStack(spacing: 18) {
            if let job = library.job {
                if let catalog = job.catalog, job.request.group == nil, !library.busy {
                    GroupChooser(library:library,catalog:catalog)
                } else if let scan = job.scan {
                    if let stage = job.stage {
                        processing(job, scan, stage)
                    } else if let format = scan.imageFormat {
                        imageReview(scan, format)
                    } else {
                        review(job, scan)
                    }
                } else {
                    ProgressView().controlSize(.large)
                    Text("Checking your exposures…").font(.title2.bold())
                    cancelButton
                    Text("Reading camera settings, measuring stars and checking calibration.").foregroundStyle(.secondary)
                }
            } else {
                VStack(spacing:20) {
                    Image(systemName:"moon.stars.fill")
                        .font(.system(size:44)).symbolRenderingMode(.hierarchical)
                        .foregroundStyle(Color(red:0.47,green:0.77,blue:1))
                        .frame(width:88,height:88).background(.blue.opacity(0.12),in:Circle())
                    VStack(spacing:10) {
                        Text("Drop an image or folder here").font(.largeTitle.bold())
                        Text("Choose a Seestar folder with Light files, a parent folder with several nights, or a single image.")
                            .foregroundStyle(.secondary).multilineTextAlignment(.center).frame(maxWidth:370)
                    }
                    Button { library.chooseExposures() } label: {
                        Label("Import…",systemImage:"folder").frame(minWidth:170)
                    }.controlSize(.large).buttonStyle(.borderedProminent)
                    Text("Seestar S30, S30 Pro, S50  ·  FITS, TIFF, PNG, JPEG").font(.caption).foregroundStyle(.secondary)
                }.padding(.vertical,45).frame(width:540)
                    .background(.blue.opacity(0.035),in:RoundedRectangle(cornerRadius:22))
                    .overlay { RoundedRectangle(cornerRadius:22).strokeBorder(.blue.opacity(0.45),
                        style:StrokeStyle(lineWidth:1.5,dash:[6,6])) }
                Button { library.open() } label: {
                    Label("Open existing projects…",systemImage:"folder.badge.gearshape")
                }.buttonStyle(.plain).foregroundStyle(.blue)
            }
        }.frame(maxWidth:.infinity,maxHeight:.infinity).background(Color(white:0.075))
    }

    func imageReview(_ scan: Scan, _ format: String) -> some View {
        VStack(alignment:.leading, spacing:16) {
            Label(scan.target, systemImage:"photo").font(.title.bold()).lineLimit(1)
            Text("\(format)  ·  \(scan.width ?? 0) × \(scan.height ?? 0)  ·  New project").foregroundStyle(.secondary)
            Divider()
            if scan.displayOnly != true {
                Text("How has this image been processed?").font(.headline)
                if min(scan.width ?? 0, scan.height ?? 0) >= 256 {
                    Button("1   Process a linear stack") { beginImage("linear") }.keyboardShortcut("1",modifiers:[])
                    Text(scan.calibrate == true ? "Remove gradients, calibrate colour with Gaia, denoise and stretch." :
                         "Remove gradients, keep the existing colour balance, denoise and stretch.")
                        .foregroundStyle(.secondary)
                }
                Button("2   Stretch only") { beginImage("stretch") }.keyboardShortcut("2",modifiers:[])
                Text("For a dark, linear image you’ve already cleaned and calibrated.").foregroundStyle(.secondary)
                Button("3   Edit an already stretched image") { beginImage("display") }.keyboardShortcut("3",modifiers:[])
                Text("Choose this if the photograph already looks bright and detailed.").foregroundStyle(.secondary)
            } else {
                Text("Edit this photograph without stretching it again. Your original stays unchanged.")
                Button("Open in editor") { beginImage("display") }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
            }
            Button("Cancel") { library.job = nil }.keyboardShortcut(.cancelAction)
        }.padding(24).frame(width:510).background(.quaternary,in:RoundedRectangle(cornerRadius:16))
    }

    func beginImage(_ mode: String) {
        library.job?.request.image_mode = mode
        library.process()
    }

    var cancelButton: some View {
        let stop = library.job?.scan?.imageFormat == nil ? "Stop and save progress" : "Stop processing"
        return Button(library.stopping ? "Stopping…" : library.job?.stage == nil ? "Cancel" : stop) { library.cancelImport() }
            .keyboardShortcut(.cancelAction).disabled(library.stopping)
    }

    func processing(_ job: ImportJob, _ scan: Scan, _ stage: String) -> some View {
        let index = job.stages.firstIndex { $0.0 == stage } ?? -1
        return VStack(spacing:14) {
            HStack {
                Text("Processing " + scan.target).font(.title.bold()).lineLimit(1)
                Spacer()
                TimelineView(.periodic(from:.now,by:1)) { _ in
                    let seconds = job.started.duration(to:.now).components.seconds
                    Text("Elapsed " + WorkProgress.elapsed(Double(seconds))).monospacedDigit()
                }
            }
            VStack(alignment:.leading,spacing:9) {
                HStack {
                    Text(index < 0 ? "Preparing project" : "Step \(index + 1) of \(job.stages.count)").foregroundStyle(.secondary)
                    Spacer()
                    if let p = job.progress {
                        Text(p.detail).monospacedDigit()
                    }
                }
                if let p = job.progress, !p.startingDenoise {
                    ProgressView(value:p.fraction).accessibilityLabel(p.title)
                } else {
                    ProgressView().progressViewStyle(.linear).accessibilityLabel(job.progress?.detail ?? "Processing")
                }
            }
            HStack(spacing:20) {
                if let image = job.stageImage {
                    VStack(spacing:6) {
                        Image(nsImage:image).resizable().scaledToFit()
                            .frame(maxWidth:.infinity,maxHeight:.infinity)
                            .background(.black,in:RoundedRectangle(cornerRadius:10))
                            .accessibilityLabel(job.stageCaption)
                        Text(job.stageCaption).font(.caption).foregroundStyle(.secondary)
                    }.frame(maxWidth:300)
                }
                ScrollView {
                    VStack(alignment:.leading,spacing:12) {
                        ForEach(job.stages.indices, id: \.self) { i in
                            Label(i == index ? job.progress?.title ?? job.stages[i].1 : job.stages[i].1,
                                  systemImage:i < index ? "checkmark.circle.fill" : i == index ? "circle.inset.filled" : "circle")
                                .accessibilityLabel(job.spokenStep(i,current:index))
                                .foregroundStyle(i < index ? Color.green : i == index ? Color.white : Color.secondary)
                        }
                        if stage == "denoise" && job.retryingDenoise {
                            Text("Core ML stopped. Retrying noise reduction once using the saved project.")
                        }
                        if stage == "color" {
                            Text("A new field may need a Gaia star catalogue download. Keep your internet connection active.")
                        }
                    }.frame(maxWidth:.infinity,alignment:.leading).padding(.vertical,8)
                }.frame(minWidth:280,maxWidth:370)
            }.frame(maxHeight:380)
            Text(scan.imageFormat == nil
                 ? "Resume from the library. Darkroom checks completed steps before reusing them."
                 : "If interrupted, restart from the library. Darkroom processes the image again from the beginning.")
                .foregroundStyle(.secondary)
            cancelButton
        }.frame(maxWidth:700).padding(20)
    }

    func review(_ job: ImportJob, _ scan: Scan) -> some View {
        ScrollView {
            VStack(alignment:.leading,spacing:18) {
                HStack {
                    Text(scan.target).font(.largeTitle.bold())
                    Spacer()
                    if job.catalog != nil {
                        Button("Other targets") {
                            library.job?.request.group = nil
                            library.job?.scan = nil
                            library.job?.excluded = []
                            library.job?.mode = .recommended
                            library.job?.request.library = nil
                            library.job?.request.skip_dark = nil
                        }
                    }
                }
                if job.request.parent != nil {
                    UpdateSummary(library:library, job:job, scan:scan)
                }
                StackReview(library:library, job:job, scan:scan)
                Text(scan.camera + "   ·   " + scan.filter + "   ·   " + String(format:"%d × %g s",scan.count,scan.exposure))
                    .foregroundStyle(.secondary)
                if scan.duplicates > 0 {
                    Label("Skipped \(scan.duplicates) duplicate exposures. Originals untouched.", systemImage:"doc.on.doc")
                }
                let warnings = scan.flagged == 1 ? "1 quality warning" : "\(scan.flagged) quality warnings"
                Label(scan.flagged == 0 ? "No quality warnings" : warnings + ". Final selection happens during stacking.",
                      systemImage:scan.flagged == 0 ? "checkmark.circle" : "info.circle")
                Divider()
                Text("Processing preset").font(.headline)
                Picker("Processing preset",selection:Binding(get:{ job.look },set:{ library.job?.look = $0 })) {
                    ForEach(["galaxy","nebula","cluster"],id:\.self) { key in
                        Text(key.capitalized + (key == scan.look ? " ★" : "")).tag(key)
                    }
                }.labelsHidden().pickerStyle(.segmented)
                Text(job.look == scan.look ? scan.reason : "Using your selected look.").foregroundStyle(.secondary)
                if scan.starNet && job.look != "cluster" {
                    Toggle("Separate stars with StarNet", isOn:Binding(get:{ job.separate },set:{ library.job?.separate = $0 }))
                }
                Divider()
                HStack {
                    Label(scan.dark != nil ? "Master dark selected" : job.request.skip_dark == true ? "Dark calibration skipped" :
                          scan.issue == nil ? "No dark library found" : "No compatible dark found",
                          systemImage:scan.dark == nil ? "exclamationmark.triangle" : "checkmark.circle")
                    Spacer()
                    if scan.dark != nil {
                        Button("Skip") { library.job?.request.skip_dark = true; library.inspect() }
                    }
                    if job.request.skip_dark == true {
                        Button("Restore") { library.job?.request.skip_dark = false; library.inspect() }
                    }
                    Button("Choose library…") {
                        if let url = library.chooseFolder("Choose the Seestar darklibrary folder.") {
                            library.job?.request.skip_dark = false
                            library.job?.request.library = url.path
                            library.inspect()
                        }
                    }
                }
                if let dark = scan.dark { Text(dark).font(.caption).foregroundStyle(.secondary) }
                if scan.dark == nil {
                    Text("Processing will continue without a dark to correct sensor noise.").foregroundStyle(.secondary)
                        .help(scan.issue ?? "")
                }
                if let delta = scan.darkDelta {
                    Text(String(format:"The nearest dark differs by %.1f °C.",delta) +
                         (delta > 5 ? " A closer match may reduce residual noise." : ""))
                        .foregroundStyle(delta > 5 ? Color.orange : Color.secondary).font(.callout)
                }
                HStack {
                    Label(job.destination.path(percentEncoded:false).replacingOccurrences(of:NSHomeDirectory(),with:"~"),systemImage:"folder")
                        .lineLimit(1).truncationMode(.middle)
                    Spacer()
                    Button("Change…") {
                        if let url = library.chooseFolder("Choose where to create the new project.") { library.job?.destination = url }
                    }
                }
                Text("A new project will hold the edits and final image. Darkroom may download models and star catalogues. Your photos stay on this Mac.")
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
            }.frame(maxWidth:490).padding(24).background(Color(white:0.135), in:RoundedRectangle(cornerRadius:18)).padding(16)
        }.safeAreaInset(edge:.bottom, spacing:0) {
            HStack {
                Button("Cancel") { library.job = nil }.keyboardShortcut(.cancelAction)
                Spacer()
                let selected = scan.count - job.excluded.count
                VStack(alignment:.trailing,spacing:2) {
                    Text(job.request.parent == nil ? "\(selected) selected" : "\(selected) new frames")
                    if let time = Info.exposureTime(Double(selected)*scan.exposure) {
                        Text("\(time) exposure").foregroundStyle(.secondary)
                    }
                }.font(.callout.monospacedDigit()).accessibilityElement(children:.combine)
                if library.busy { ProgressView("Checking dark…").controlSize(.small) }
                Button(job.request.parent == nil ? "Process" : "Create revision") { library.process() }.disabled(job.excluded.count >= scan.count).buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
            }.controlSize(.large).frame(maxWidth:490).padding(14).frame(maxWidth:.infinity).background(.bar)
        }.disabled(library.busy)
    }
}
