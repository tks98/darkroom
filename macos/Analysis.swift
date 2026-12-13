import SwiftUI

struct Suggestion: Identifiable {
    let id, title, reason: String
    let value: Double
}

struct Analysis: Decodable {
    let median, upper, bright, clipped: Double
    let scatter: Double?

    func suggestions(for values: Settings) -> [Suggestion] {
        guard upper > median + 0.05 else { return [] }
        var choices = [Suggestion]()
        if bright >= 0.002, let hdr = values["hdr"], hdr < 0.45 {
            choices.append(Suggestion(id:"hdr", title:"Soften highlights",
                reason:"Broad bright areas may show more structure with compression.",
                value:min(0.5, hdr + 0.3)))
        }
        if let scatter, scatter >= 0.004, let chroma = values["chroma"], chroma < 0.6 {
            choices.append(Suggestion(id:"chroma", title:"Smooth colour noise",
                reason:"Colour varies in darker, even areas. Check fine detail at 100%.",
                value:min(0.65, chroma + (scatter > 0.01 ? 0.55 : 0.35))))
        }
        if let scatter, scatter < 0.01, median < 0.14, upper < 0.7,
           clipped < 0.0005, bright < 0.002, let mid = values["mid"], mid > 0.39 {
            choices.append(Suggestion(id:"mid", title:"Lift faint detail",
                reason:"The midtones are dark and there’s room to brighten them. Check the sky too.",
                value:mid - 0.025))
        }
        return choices
    }
}

extension Library {
    func acceptPreview(_ pixels: Data, settings: Settings, source: Session) {
        guard canFrame, current?.id == source.id, current?.values == source.values,
              settings != source.values else { return }
        current?.preview = pixels
        current?.rendered = settings
        edit(settings)
        updateThumbnail()
    }
}

struct AnalysisSheet: View {
    @ObservedObject var library: Library
    let item: Session
    let base: NSImage
    @State private var report: Analysis?
    @State private var operation: OperationHandle?
    @State private var proposal: Settings = [:]
    @State private var result: Data?
    @State private var image: NSImage?
    @State private var failure: String?
    @State private var split = 0.5
    @State private var compare = true
    @State private var position = CanvasPosition()

    var body: some View {
        VStack(spacing:12) {
            HStack {
                Label("Image analysis",systemImage:"wand.and.stars").font(.title2.bold())
                Spacer()
                Text("On this Mac · Current edit").foregroundStyle(.secondary)
            }
            HStack(spacing:16) {
                VStack {
                    FrameView(image:image ?? base, before:compare && image != nil ? base : nil,
                              split:$split,position:$position)
                        .background(.black).clipShape(RoundedRectangle(cornerRadius:8))
                    HStack {
                        Toggle("Before / After",isOn:$compare).disabled(image == nil)
                            .keyboardShortcut("b",modifiers:[])
                        Spacer()
                        Button("Fit") { position = CanvasPosition() }
                        Button("100%") { position = CanvasPosition(); position.zoom = 1 }
                    }
                }
                ScrollView {
                    VStack(alignment:.leading,spacing:10) {
                        if let report {
                            metrics(report)
                            Divider()
                            let choices = report.suggestions(for:item.values)
                            if choices.isEmpty {
                                Text("No automatic changes suggested.").font(.headline)
                                Text("Use the manual controls if you’d like a different look.")
                            } else {
                                Text("Preview one adjustment").font(.headline)
                                ForEach(choices) { choice in
                                    Button { preview(choice) } label: {
                                        VStack(alignment:.leading,spacing:4) {
                                            HStack {
                                                Text(choice.title).bold()
                                                Spacer()
                                                if proposal[choice.id] == choice.value {
                                                    Image(systemName:"checkmark.circle.fill").foregroundStyle(Color.accentColor)
                                                }
                                            }
                                            Text(choice.reason).foregroundStyle(.secondary)
                                            Text(change(choice)).font(.caption.monospacedDigit())
                                        }.multilineTextAlignment(.leading).fixedSize(horizontal:false,vertical:true)
                                        .padding(10).background(.quaternary,in:RoundedRectangle(cornerRadius:8))
                                    }.buttonStyle(.plain)
                                }
                            }
                        }
                        if let failure { Text(failure).foregroundStyle(.orange) }
                    }.frame(maxWidth:.infinity,alignment:.leading)
                }.frame(width:286)
            }
            HStack {
                if operation != nil {
                    ProgressView().controlSize(.small)
                    Text(report == nil ? "Reading pixels…" : "Rendering full resolution…")
                } else {
                    Text("Apply adds one undoable edit.").foregroundStyle(.secondary)
                }
                Spacer()
                Button("Cancel") { close() }.keyboardShortcut(.cancelAction)
                Button("Apply") {
                    if let result { library.acceptPreview(result,settings:proposal,source:item) }
                    close()
                }.keyboardShortcut(.defaultAction).disabled(result == nil)
            }
        }.padding(18).frame(width:840,height:450)
        .onAppear { analyze() }
        .onDisappear { operation?.cancel() }
    }

    private func change(_ choice: Suggestion) -> String {
        let name = ["hdr":"Compression","chroma":"Smoothing","mid":"Midtone level"][choice.id] ?? choice.id
        return name + String(format:"  %.3f → %.3f",item.values[choice.id] ?? 0,choice.value)
    }

    private func metrics(_ a: Analysis) -> some View {
        VStack(alignment:.leading,spacing:4) {
            Text("Sampled pixels").font(.headline)
            LabeledContent("Median brightness",value:String(format:"%.1f%%",a.median*100))
            LabeledContent("Broad highlights",value:String(format:"%.2f%%",a.bright*100))
            LabeledContent("Clipped in any channel",value:String(format:"%.2f%%",a.clipped*100))
            LabeledContent("Dark colour variation",value:a.scatter.map { String(format:"%.2f%%",$0*100) } ?? "Insufficient sky")
            if a.clipped >= 0.001 {
                Text("Detail lost during capture can’t be restored.").font(.caption).foregroundStyle(.secondary)
            }
        }.monospacedDigit()
    }

    private func close() {
        operation?.cancel()
        library.analyzing = false
    }

    private func analyze() {
        let handle = OperationHandle(), data = item.preview ?? item.original
        operation = handle
        library.previewQueue.async {
            let response = Result { try Engine.analyze(data,handle:handle) }
            DispatchQueue.main.async {
                guard !handle.cancelled else { return }
                operation = nil
                do {
                    let analysis = try response.get()
                    report = analysis
                    if let first = analysis.suggestions(for:item.values).first { preview(first) }
                } catch { failure = "Couldn’t analyze this image. " + error.localizedDescription }
            }
        }
    }

    private func preview(_ choice: Suggestion) {
        operation?.cancel()
        result = nil
        image = nil
        failure = nil
        let settings = item.values.merging([choice.id:choice.value]) { _, new in new }
        proposal = settings
        let handle = OperationHandle(), work = item.id
        operation = handle
        library.previewQueue.async {
            guard !handle.cancelled else { return }
            let response = Result { try Engine.render(work,edits:settings,handle:handle) }
            DispatchQueue.main.async {
                guard !handle.cancelled else { return }
                operation = nil
                do {
                    let data = try response.get()
                    guard let frame = pixelImage(data), frame.size == base.size else {
                        throw CocoaError(.fileReadCorruptFile)
                    }
                    image = frame
                    result = data
                } catch { failure = "Couldn’t preview this change. " + error.localizedDescription }
            }
        }
    }
}
