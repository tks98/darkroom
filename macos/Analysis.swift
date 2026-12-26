import SwiftUI

struct Suggestion: Identifiable {
    let id, title, reason: String
    let value: Double

    func settings(from base:Settings, gentle:Bool) -> Settings {
        var values = base
        values[id] = gentle ? ((base[id] ?? 0) + value) / 2 : value
        return values
    }
}

struct Analysis: Decodable {
    let median, upper, bright, clipped: Double
    let scatter: Double?
    var regions: [String:[Int]] = [:]
    var treatments: Settings = [:]

    func position(_ name: String, size: CGSize, scale: CGFloat) -> CanvasPosition {
        guard let r = regions[name], r.count == 4 else { return CanvasPosition() }
        let x = size.width / 2 - CGFloat(r[0]) - CGFloat(r[2]) / 2
        let y = size.height / 2 - CGFloat(r[1]) - CGFloat(r[3]) / 2
        return CanvasPosition(zoom:1,offset:CGSize(width:x/scale,height:y/scale))
    }

    func suggestions(for values: Settings) -> [Suggestion] {
        guard upper > median + 0.05 else { return [] }
        var choices = [Suggestion]()
        if bright >= 0.002 || (bright >= 0.001 && clipped >= 0.0001), let hdr = values["hdr"], hdr < 0.45 {
            choices.append(Suggestion(id:"hdr", title:"Soften highlights",
                reason:"Broad bright areas may show more structure with compression.",
                value:min(0.5, hdr + 0.3)))
        }
        if let scatter, scatter >= 0.004, let chroma = values["chroma"], chroma < 0.6 {
            choices.append(Suggestion(id:"chroma", title:"Smooth colour noise",
                reason:"Colour varies in darker, even areas. Check fine detail at 100%.",
                value:min(0.65, chroma + (scatter > 0.01 ? 0.55 : 0.35))))
        }
        for (key, title, reason) in [
            ("subjectLight","Reveal faint structure","The image is dim with room in the highlights. Lift the subject and check the edges for halos."),
            ("skyColor","Quiet the sky","The background varies in colour. Reduce saturation there and check that faint gas keeps its colour."),
            ("starsLight","Soften bright stars","Many compact peaks stand out. Dim the stars slightly and check that smaller stars remain visible.")
        ] {
            if let value = treatments[key], values[key] == 0 {
                choices.append(Suggestion(id:key,title:title,reason:reason,value:value))
            }
        }
        if let scatter, scatter < 0.01, median < 0.14, upper < 0.7,
           clipped < 0.0005, bright < 0.002, let mid = values["mid"], mid > 0.39 {
            choices.append(Suggestion(id:"mid", title:"Lift faint detail",
                reason:"The midtones are dark and there’s room to brighten them. Check the sky too.",
                value:mid - 0.025))
        }
        if values["subjectDetail"] == 0, let detail = treatments["subjectDetail"], (values["sharpen"] ?? 0) == 0 {
            choices.append(Suggestion(id:"subjectDetail",title:"Enhance structure",
                reason:"Try a little more contrast in extended light. Inspect at 100% for grain and outlines around stars.",
                value:detail))
        }
        return choices
    }
}

extension Library {
    func acceptPreview(_ frame: PreviewFrame, settings: Settings, source: Session) {
        guard canFrame, current?.id == source.id, current?.values == source.values,
              settings != source.values else { return }
        current?.frame = frame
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
    @State private var result: PreviewFrame?
    private var image: NSImage? { result?.image }
    @State private var failure: String?
    @State private var split = 0.5
    @State private var comparison = 0
    @State private var selected: Suggestion?
    @State private var measured: Analysis?
    @State private var gentle = false
    @Environment(\.displayScale) private var scale
    @State private var position = CanvasPosition()

    private let areas = ["Highlights","Detail","Stars","Sky","Top left","Top right","Bottom left","Bottom right"]

    var body: some View {
        VStack(spacing:12) {
            HStack {
                Label("Guided finishing",systemImage:"wand.and.stars").font(.title2.bold())
                Spacer()
                if let report, let selected {
                    let choices = report.suggestions(for:item.values)
                    if choices.count > 1 {
                        Button("Next treatment") {
                            let i = choices.firstIndex { $0.id == selected.id } ?? 0
                            preview(choices[(i+1) % choices.count])
                        }.keyboardShortcut("n",modifiers:[])
                    }
                }
                Picker("Compare",selection:$comparison) {
                    Text("Side by side").tag(0)
                    Text("Split").tag(1)
                    Text("Preview").tag(2)
                    Text("Inspect").tag(3)
                }.labelsHidden().pickerStyle(.segmented).frame(width:315)
                Button { comparison = (comparison + 1) % 4 } label: { Image(systemName:"arrow.triangle.2.circlepath") }
                    .keyboardShortcut("b",modifiers:[]).help("Cycle comparison views (B)")
            }
            HStack(spacing:16) {
                VStack(spacing:10) {
                    HStack(spacing:4) {
                        if comparison == 3, let report, let image {
                            inspection(report,image)
                        } else {
                            comparisonPanels
                        }
                    }.clipShape(RoundedRectangle(cornerRadius:8))
                    inspectionButtons
                }
                sidebar
            }
            footer
        }.padding(18).frame(width:880,height:454)
        .onAppear { analyze() }
        .onDisappear { operation?.cancel() }
    }

    @ViewBuilder private var comparisonPanels: some View {
        if comparison == 0 || comparison == 3 {
            panel(base, title:"Current")
        }
        if let image {
            panel(image,title:comparison == 1 ? "Current  /  Preview" : selected?.title ?? "Preview",
                  original:comparison == 1 ? base : nil)
        } else if comparison == 1 || comparison == 2 {
            panel(base,title:"Current")
        } else if operation != nil {
            ProgressView().frame(maxWidth:.infinity,maxHeight:.infinity).background(.black)
        }
    }

    private var inspectionButtons: some View {
        HStack {
            Button("Fit") { focus("Fit",nil) }.keyboardShortcut("f",modifiers:[])
            Button("100%") { focus("100%",nil) }
            Spacer()
            if let report {
                ForEach(Array(areas.prefix(4).enumerated()),id:\.offset) { i,area in
                    if report.regions[area] != nil {
                        Button(area) { focus(area,report) }
                            .keyboardShortcut(KeyEquivalent(Character(String(i+1))),modifiers:[])
                    }
                }
                Menu("Corners") {
                    ForEach(Array(areas.suffix(4)),id:\.self) { area in
                        Button(area) { focus(area,report) }
                    }
                }.fixedSize()
            }
        }.controlSize(.small)
    }

    private var sidebar: some View {
        VStack(alignment:.leading,spacing:9) {
            if let report {
                let choices = report.suggestions(for:item.values)
                if choices.isEmpty {
                    Text("Keep this edit").font(.headline)
                    Text("No clear improvement detected.").foregroundStyle(.secondary)
                } else {
                    Menu {
                        ForEach(choices) { choice in
                            Button(choice.title) { preview(choice) }
                        }
                    } label: {
                        Text(selected?.title ?? "Choose a treatment").bold()
                    }.controlSize(.large)
                    if let selected {
                        Text(selected.reason).fixedSize(horizontal:false,vertical:true)
                        Picker("Strength",selection:$gentle) {
                            Text("Gentle").tag(true)
                            Text("Standard").tag(false)
                        }.pickerStyle(.segmented).labelsHidden()
                        .onChange(of:gentle) { _,_ in preview(selected) }
                        Text(change(selected)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
                Divider()
                metrics(report)
            }
            if let failure { Text(failure).foregroundStyle(.orange).lineLimit(3).help(failure) }
            Spacer(minLength:0)
        }.frame(width:248,alignment:.leading)
    }

    private var footer: some View {
        HStack {
            if operation != nil {
                ProgressView().controlSize(.small)
                Text(report == nil ? "Reading pixels…" : "Checking the full image…")
            } else {
                Text("On this Mac  ·  Apply adds one undo step").foregroundStyle(.secondary)
            }
            Spacer()
            Button("Cancel") { close() }.keyboardShortcut(.cancelAction)
            Button("Apply") {
                if let result { library.acceptPreview(result,settings:proposal,source:item) }
                close()
            }.keyboardShortcut(.defaultAction).disabled(result == nil)
        }
    }

    private func inspection(_ report:Analysis, _ image:NSImage) -> some View {
        VStack(spacing:4) {
            ForEach([["Highlights","Detail"],["Stars","Sky"]],id:\.self) { row in
                HStack(spacing:4) {
                    ForEach(row,id:\.self) { key in
                        let area = report.regions[key] == nil ? "Top left" : key
                        Button { focus(area,report) } label: {
                            VStack(spacing:2) {
                                Text(area + "  ·  Current / Preview").font(.caption)
                                HStack(spacing:2) {
                                    tile(base,report,area)
                                    tile(image,report,area)
                                }
                            }
                        }.buttonStyle(.plain).help("Inspect at 100%")
                    }
                }
            }
        }.padding(4).background(.black)
    }

    private func tile(_ frame:NSImage,_ report:Analysis,_ area:String) -> some View {
        GeometryReader { geo in
            if let rect = report.regions[area], rect.count == 4 {
                let ratio = min(geo.size.width,geo.size.height) / CGFloat(rect[2])
                Image(nsImage:frame).resizable()
                    .frame(width:frame.size.width*ratio,height:frame.size.height*ratio)
                    .offset(x:-CGFloat(rect[0])*ratio,y:-CGFloat(rect[1])*ratio)
                    .frame(width:CGFloat(rect[2])*ratio,height:CGFloat(rect[3])*ratio,alignment:.topLeading)
                    .clipped().frame(width:geo.size.width,height:geo.size.height)
            }
        }
    }

    private func panel(_ frame:NSImage, title:String, original:NSImage? = nil) -> some View {
        FrameView(image:frame,before:original,split:$split,position:$position)
            .background(.black)
            .overlay(alignment:.topLeading) {
                Text(title).font(.caption.bold()).padding(6).background(.black.opacity(0.72),in:Capsule())
                    .padding(7).allowsHitTesting(false)
            }
    }

    private func focus(_ name:String,_ report:Analysis?) {
        if comparison == 3 { comparison = 0 }
        position = report?.position(name,size:base.size,scale:scale) ?? CanvasPosition(zoom:name == "100%" ? 1 : 0)
    }

    private func change(_ choice: Suggestion) -> String {
        let name = ["hdr":"Compression","chroma":"Smoothing","mid":"Midtone level",
                    "subjectDetail":"Detail","subjectLight":"Subject light","skyColor":"Sky saturation","starsLight":"Star light"][choice.id] ?? choice.id
        return name + String(format:"  %.3f → %.3f",item.values[choice.id] ?? 0,proposal[choice.id] ?? choice.value)
    }

    @ViewBuilder private func metrics(_ a: Analysis) -> some View {
        Grid(alignment:.trailing,horizontalSpacing:8,verticalSpacing:5) {
            GridRow {
                Text("Sampled").gridColumnAlignment(.leading)
                Text("Current")
                Text("Preview")
            }.font(.caption).foregroundStyle(.secondary)
            measure("Median",a.median,measured?.median)
            measure("Highlights",a.bright,measured?.bright)
            measure("Clipped",a.clipped,measured?.clipped)
            measure("Sky colour",a.scatter,measured?.scatter)
        }.monospacedDigit()
        .help("Sky colour measures local colour variation in dark, even areas. A dash means there were too few samples or no preview.")
        if let measured, measured.clipped > a.clipped {
            Text("Clipping increased. Check the highlights before applying.").font(.callout).foregroundStyle(.orange)
        } else if a.clipped >= 0.001 {
            Text("Lost highlight detail can’t be restored.").font(.callout).foregroundStyle(.secondary)
        }
    }

    private func measure(_ label:String,_ a:Double?,_ b:Double?) -> some View {
        GridRow {
            Text(label)
            Text(a.map { String(format:"%.3f%%",$0*100) } ?? "—")
            Text(b.map { String(format:"%.3f%%",$0*100) } ?? "—")
        }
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
        failure = nil
        selected = choice
        measured = nil
        let settings = choice.settings(from:item.values,gentle:gentle)
        proposal = settings
        let handle = OperationHandle(), work = item.id
        operation = handle
        library.previewQueue.async {
            guard !handle.cancelled else { return }
            let response = Result {
                let data = try Engine.render(work,edits:settings,handle:handle)
                guard !handle.cancelled else { throw CancellationError() }
                let metrics = try Engine.analyze(data,handle:handle)
                guard !handle.cancelled else { throw CancellationError() }
                return (try PreviewFrame(data),metrics)
            }
            DispatchQueue.main.async {
                guard !handle.cancelled else { return }
                operation = nil
                do {
                    let (frame,metrics) = try response.get()
                    guard frame.image.size == base.size else {
                        throw CocoaError(.fileReadCorruptFile)
                    }
                    measured = metrics
                    result = frame
                } catch { failure = "Couldn’t preview this change. " + error.localizedDescription }
            }
        }
    }
}
