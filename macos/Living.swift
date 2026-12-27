import SwiftUI

extension Session {
    var revision: Int { (info.ancestors?.count ?? 0) + 1 }

    var transferableEdits: Settings {
        values.filter { noCrop[$0.key] == nil && initial[$0.key] != $0.value }
    }

    // Carry a single undoable edit. Crops and named versions belong to the
    // source image, whose pixel dimensions and orientation may differ.
    mutating func inherit(_ changes: Settings) throws {
        guard history.entries.count == 1, values == initial else { return }
        for (key,value) in changes where value.isFinite && initial[key] != nil && noCrop[key] == nil {
            values[key] = value
        }
        guard values != initial else { return }
        history.record(values)
        history = try history.save(historyFile)
    }
}

extension Library {
    func addObservations() {
        guard canExport, let item = current, item.info.nativeProject == true,
              let dir = chooseFolder("Choose a folder with more lights for " + item.title + ". Earlier frames are kept.") else { return }
        beginUpdate(dir)
    }

    func beginUpdate(_ dir: URL) {
        guard canExport, let item = current, item.info.nativeProject == true else { return }
        guard prepareToLeave() else { return }
        closeLooks()
        before = nil
        let request = ImportRequest(subs:projectID(dir).path,
            remembered:UserDefaults.standard.string(forKey:"darkLibrary"), parent:item.id.path)
        job = ImportJob(request:request,destination:item.id.deletingLastPathComponent())
        inspect()
    }

    // The marker keeps the complete ancestry independently of the recent list.
    // When revisiting a parent, offer descendants still known to the library.
    var relatedStacks: [URL] {
        guard let item = current else { return [] }
        var paths = Array((item.info.ancestors ?? []).reversed())
        for entry in projects.recent where entry.ancestors?.contains(item.id.path) == true {
            if !paths.contains(entry.id.path) { paths.append(entry.id.path) }
        }
        return paths.filter { $0 != item.id.path }.map { URL(fileURLWithPath:$0,isDirectory:true) }
    }
}

struct UpdateSummary: View {
    @ObservedObject var library: Library
    let job: ImportJob
    let scan: Scan

    var body: some View {
        let existing = scan.priorCount ?? 0
        let added = scan.count - job.excluded.count
        VStack(alignment:.leading,spacing:8) {
            Label("Add observations",systemImage:"moon.stars.fill").font(.headline).foregroundStyle(.mint)
            Text("\(existing) previous  +  \(added) new  =  \(existing + added) exposures")
                .font(.title3.weight(.medium).monospacedDigit())
            if let time = Info.exposureTime(Double(existing+added)*scan.exposure) {
                Text("Up to " + time + " total exposure before registration and quality cuts.")
            }
            if let others = scan.otherLights, others > 0 {
                Text("\(others) incompatible lights skipped.").foregroundStyle(.secondary)
            }
            Text("Only new frames appear below. A full restack creates a separate revision. Earlier edits and crops stay with their original image.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
            if let item = library.current, !item.transferableEdits.isEmpty {
                if job.look == scan.priorLook {
                    Toggle("Carry over compatible edits without the crop",isOn:Binding(
                        get:{ job.carryEdits },set:{ library.job?.carryEdits = $0 }))
                } else {
                    Text("Changing the processing preset starts with fresh adjustments.").foregroundStyle(.secondary)
                }
            }
        }.padding(12).frame(maxWidth:.infinity,alignment:.leading)
         .background(.mint.opacity(0.07),in:RoundedRectangle(cornerRadius:12))
    }
}

struct StackComparison: View {
    @ObservedObject var library: Library
    let item: Session
    let choices: [URL]
    @Environment(\.dismiss) private var dismiss
    @State private var index = 0
    @State private var other: Session?
    @State private var rendered: NSImage?
    @State private var edited = false
    @State private var failure: String?
    @State private var operation: OperationHandle?
    @State private var left = CanvasPosition()
    @State private var right = CanvasPosition()

    static func choiceLabel(_ folder: URL, details: String) -> String {
        let name = folder.lastPathComponent
        let short = name.count > 26 ? String(name.prefix(14)) + "…" + name.suffix(10) : name
        return short + "  ·  " + details
    }

    var body: some View {
        VStack(spacing:12) {
            HStack {
                Label("Compare nights",systemImage:"moon.stars").font(.title2.bold())
                Spacer()
                Toggle("Show edits",isOn:$edited).keyboardShortcut("e",modifiers:[])
                Button("Fit") { zoom(0) }
                Button("100%") { zoom(1) }
            }
            HStack(spacing:12) {
                VStack {
                    Picker("Compare",selection:$index) {
                        ForEach(choices.indices,id:\.self) { i in
                            let entry = library.projects.recent.first { $0.id == choices[i] }
                            Text(Self.choiceLabel(choices[i],details:entry?.details ?? item.name)).tag(i)
                        }
                    }.labelsHidden().frame(maxWidth:.infinity)
                        .help(choices.indices.contains(index) ? choices[index].path : "")
                    if let failure {
                        Text(failure).frame(maxWidth:.infinity,maxHeight:.infinity)
                    } else if let other, let rendered {
                        panel(other,rendered,$left)
                    } else {
                        ProgressView().frame(maxWidth:.infinity,maxHeight:.infinity)
                    }
                }.frame(maxWidth:.infinity)
                VStack {
                    Text("Current revision").font(.headline).frame(height:22)
                    panel(item,edited ? library.shown ?? item.image : item.image,$right)
                }.frame(maxWidth:.infinity)
            }
            HStack {
                Text(edited ? "Saved adjustments and crops · Pan each side independently" :
                    "Processed originals · Framing can differ between nights").foregroundStyle(.secondary)
                Spacer()
                Button("Open compared revision") {
                    guard let other else { return }
                    dismiss()
                    library.openProjects([other.id],looks:true)
                }.disabled(other == nil).keyboardShortcut("o",modifiers:[])
                Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }.padding(18).frame(width:880,height:450)
        .onExitCommand { dismiss() }
        .onAppear { load() }
        .onChange(of:index) { _,_ in load() }
        .onChange(of:edited) { _,_ in load() }
        .onDisappear { operation?.cancel() }
    }

    private func panel(_ session: Session, _ image: NSImage, _ position: Binding<CanvasPosition>) -> some View {
        VStack(spacing:6) {
            FrameView(image:image,before:nil,split:.constant(0.5),position:position)
                .background(.black).clipShape(RoundedRectangle(cornerRadius:8))
            Text("Revision \(session.revision)  ·  \(Int(session.info.count ?? 0)) frames  ·  \(session.integration ?? "—")")
                .font(.callout.monospacedDigit())
        }
    }

    private func zoom(_ value: Double) {
        left = CanvasPosition(zoom:value)
        right = CanvasPosition(zoom:value)
    }

    private func load() {
        operation?.cancel()
        guard choices.indices.contains(index) else { return }
        let path = choices[index], edits = edited, handle = OperationHandle()
        operation = handle
        other = nil
        failure = nil
        rendered = nil
        zoom(0)
        library.previewQueue.async {
            guard !handle.cancelled else { return }
            let result = Result { () throws -> (Session,NSImage) in
                let session = try Session(path)
                if edits && session.values != session.initial {
                    let pixels = try Engine.render(path,edits:session.values,handle:handle)
                    guard let image = pixelImage(pixels) else { throw CocoaError(.fileReadCorruptFile) }
                    return (session,image)
                }
                return (session,session.image)
            }
            DispatchQueue.main.async {
                guard !handle.cancelled else { return }
                do {
                    let pair = try result.get()
                    other = pair.0
                    rendered = pair.1
                } catch {
                    failure = "Couldn’t load this revision. Check the project drive. " + error.localizedDescription
                }
            }
        }
    }
}
