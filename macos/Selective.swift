import SwiftUI

private enum Region: Int, CaseIterable {
    case subject = 1, stars, sky

    var title: String { ["Subject","Stars","Background"][rawValue-1] }
    var key: String { ["subject","stars","sky"][rawValue-1] }
    var light: String { key + "Light" }
    var color: String { key + "Color" }
}

func hasSelectiveEdits(_ values: Settings) -> Bool {
    neutralRegions.keys.contains { values[$0,default:0] != 0 }
}

struct SelectiveSheet: View {
    @ObservedObject var library: Library
    let item: Session
    let base: NSImage
    var curves:Bool { library.curves }
    @State private var drawing=false
    @State private var ellipse = EllipseDraft()
    @State private var region = Region.subject
    @State private var proposal: Settings = [:]
    @State private var mask = false
    @State private var compare = false
    @State private var split = 0.5
    @State private var position = CanvasPosition()
    @State private var operation: OperationHandle?
    @State private var image: NSImage?
    @State private var displayedMask = 0
    @State private var result: PreviewFrame?
    @State private var failure: String?

    var body: some View {
        VStack(spacing:12) {
            HStack {
                Label(curves ? "Curves & levels" : "Selective edits",systemImage:"circle.lefthalf.filled").font(.title2.bold())
                Spacer()
                Text(curves ? (drawing ? "Adjust the outline or drag to replace it" : "⌘1–3 select a curve point · − / + adjust") : "Automatic masks · On this Mac").foregroundStyle(.secondary)
            }
            HStack(spacing:18) {
                VStack {
                    if drawing {
                        DrawEllipse(image:base,draft:$ellipse,commit:useEllipse)
                    } else {
                    FrameView(image:image ?? base, before:compare && !mask && image != nil ? base : nil,
                              split:$split,position:$position)
                        .background(.black).clipShape(RoundedRectangle(cornerRadius:8))
                    HStack {
                        Toggle("Before / After",isOn:$compare).disabled(mask || image == nil)
                            .keyboardShortcut("b",modifiers:[])
                        Spacer()
                        Button("Fit") { position = CanvasPosition() }
                        Button("100%") { position = CanvasPosition(); position.zoom = 1 }
                    }
                    }
                }
                if curves {
                    Curves(histogram:mask ? base : image ?? base,values:$proposal,drawing:$drawing,ellipse:$ellipse,mask:$mask,render:render)
                } else {
                VStack(alignment:.leading,spacing:9) {
                    HStack(spacing:5) {
                        ForEach(Region.allCases,id:\.self) { choice in
                            Button(choice.title) {
                                region = choice
                                if mask { render() }
                            }.buttonStyle(.borderedProminent)
                                .tint(choice == region ? Color.accentColor : Color.gray.opacity(0.4))
                                .keyboardShortcut(KeyEquivalent(Character(String(choice.rawValue))),modifiers:[])
                        }
                    }
                    Toggle("Show mask",isOn:Binding(get:{ mask },set:{ mask = $0; render() }))
                        .keyboardShortcut("m",modifiers:[])
                    Text(mask ? "White gets the full adjustment. Grey gets a partial adjustment." :
                         "Inspect the mask first. Bright cores and dense stars can overlap.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
                    Divider()
                    control("Brightness",region.light)
                    control("Saturation",region.color)
                    if region == .subject {
                        control("Detail","subjectDetail")
                        HStack {
                            Button("Smooth") { change("subjectDetail",-0.35) }
                                .keyboardShortcut("s",modifiers:[])
                            Button("Neutral") { change("subjectDetail",0) }
                            Button("Enhance") { change("subjectDetail",0.45) }
                                .keyboardShortcut("d",modifiers:[])
                        }.controlSize(.small).help("Smooth fine grain or enhance local contrast in extended light. Inspect at 100%.")
                    }
                    HStack {
                        Button("Reset region") {
                            proposal[region.light] = 0
                            proposal[region.color] = 0
                            if region == .subject { proposal["subjectDetail"] = 0 }
                            mask = false
                            render()
                        }
                        Spacer()
                        Button("−") { nudge(-0.15) }.keyboardShortcut("-",modifiers:[]).help("Decrease brightness")
                        Button("+") { nudge(0.15) }.keyboardShortcut("=",modifiers:[]).help("Increase brightness")
                    }
                    Spacer(minLength:0)
                }.frame(width:278)
                }
            }
            HStack {
                if drawing {
                    Text("Return previews the mask. Escape keeps the previous ellipse.")
                        .foregroundStyle(.secondary)
                } else if operation != nil {
                    ProgressView().controlSize(.small)
                    Text(mask ? "Finding regions…" : "Rendering full resolution…")
                } else if let failure {
                    Text(failure).foregroundStyle(.orange)
                    Button("Retry") { render() }
                } else {
                    Text(mask ? "Turn off Show mask to review your edit." : curves && (proposal["levelBlack",default:0] > 0 || proposal["levelWhite",default:0] > 0) ? "Levels can clip shadows and highlights. Check at 100%." : "Apply adds one undoable edit.")
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if drawing {
                    Button("Cancel drawing") { drawing=false }.keyboardShortcut(.cancelAction)
                    Button("Use ellipse") { useEllipse(ellipse.rect) }.keyboardShortcut(.defaultAction)
                } else {
                    Button("Cancel") { close() }.keyboardShortcut(.cancelAction)
                    Button("Apply") {
                        if !mask, let result { library.acceptPreview(result,settings:proposal,source:item) }
                        close()
                    }.keyboardShortcut(.defaultAction).disabled(mask || result == nil)
                }
            }
        }.padding(18).frame(width:840,height:450)
        .onAppear { proposal = item.values }
        .onChange(of:drawing) { _,active in
            if active { ellipse = EllipseDraft(item:item,values:proposal) }
        }
        .onDisappear { operation?.cancel() }
    }

    private func useEllipse(_ box: CGRect) {
        proposal.merge(ellipseSettings(box,item:item)) { _,v in v }
        if proposal["maskMode",default:0] == 0 { proposal["maskMode"] = 1 }
        drawing = false
        mask = true
        render()
    }

    private func control(_ title:String,_ key:String) -> some View {
        VStack(spacing:4) {
            HStack {
                Text(title)
                Spacer()
                Text(String(format:"%+.0f",proposal[key,default:0]*100)).monospacedDigit()
            }
            Slider(value:Binding(get:{ proposal[key,default:0] },set:{ change(key,$0) }),
                   in:-1...1,step:0.01).accessibilityLabel(title)
        }
    }

    private func nudge(_ amount:Double) {
        change(region.light,min(1,max(-1,proposal[region.light,default:0]+amount)))
    }

    private func change(_ key:String,_ value:Double) {
        proposal[key] = (value*100).rounded()/100
        mask = false
        render()
    }

    private func close() {
        operation?.cancel()
        library.selecting = false
    }

    private func render() {
        operation?.cancel()
        operation = nil
        result = nil
        failure = nil
        // Keep comparison steady while the next edit renders. Only a new
        // result may be applied, and a mask must never stand in for a photo.
        let nextMask = mask ? (curves ? 4 : region.rawValue) : 0
        if displayedMask != nextMask { image = nil }
        guard mask || proposal != item.values else { image = nil; return }
        let settings = mask ? proposal.merging(["showMask":Double(nextMask)]) { _,v in v } : proposal
        let handle = OperationHandle(), work = item.id
        operation = handle
        library.previewQueue.asyncAfter(deadline:.now()+0.16) {
            guard !handle.cancelled else { return }
            let response = Result {
                let data = try Engine.render(work,edits:settings,handle:handle)
                guard !handle.cancelled else { throw CancellationError() }
                return try PreviewFrame(data)
            }
            DispatchQueue.main.async {
                guard !handle.cancelled else { return }
                operation = nil
                guard let frame = try? response.get(), frame.image.size == base.size else {
                    image = nil
                    failure = "Preview failed. Check project files and free space."
                    return
                }
                image = frame.image
                displayedMask = nextMask
                if nextMask == 0 { result = frame }
            }
        }
    }
}
