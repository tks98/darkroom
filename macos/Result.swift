import SwiftUI
import ImageIO

let noCrop: Settings = ["cropX":0, "cropY":0, "cropW":0, "cropH":0]
let newKeys = Set(noCrop.keys).union(neutralRegions.keys).union(["yb","sharpen_radius","core_white"])

enum Look: String, CaseIterable {
    case natural = "Natural", balanced = "Balanced", dramatic = "Dramatic", soft = "Soft glow", vivid = "Vivid"

    var caption: String {
        switch self {
        case .natural: return "Quiet colour and light"
        case .balanced: return "Recommended starting point"
        case .dramatic: return "Brighter, stronger colour"
        case .soft: return "Gentle highlights"
        case .vivid: return "Richer colour"
        }
    }

    func settings(_ item: Session) -> Settings {
        var values = item.initial
        let galaxy = item.name == "M31" && item.info.look == "galaxy" && values["yb"] != nil
        if galaxy && self != .natural {
            values.merge(["mid":0.4,"black":0.06,"sat":2,"yb":2.1,"sharpen_radius":25,"core_white":0.75]) { _, v in v }
        }
        if self == .dramatic || (!galaxy && self == .natural) {
            let bold = self == .dramatic
            values["sat"] = min(3, values["sat",default:1] * (bold ? 1.25 : 0.8))
            values["mid"] = min(0.95,max(0.05,values["mid",default:0.5] + (bold ? -0.04 : 0.03)))
        }
        if self == .soft {
            values["hdr"] = min(1,values["hdr",default:0] + 0.25)
            values["sat"] = min(3,values["sat",default:1] * 0.92)
            if let detail = values["sharpen"] { values["sharpen"] = detail * 0.5 }
        } else if self == .vivid {
            values["sat"] = min(3,values["sat",default:1] * 1.35)
        }
        for key in Set(noCrop.keys).union(neutralRegions.keys) { values[key] = item.values[key] }
        return values
    }
}

extension Library {
    var canFrame: Bool {
        guard let item = current else { return false }
        return !busy && !previewing && item.values == (item.rendered ?? item.initial)
    }

    func applyLook(_ look: Look) {
        guard let item = current, !busy, cropImage == nil else { return }
        before = nil
        edit(look.settings(item))
    }

    func closeLooks() {
        lookHandle?.cancel()
        lookHandle = nil
        thumbnailFailed = []
        thumbnails = [:]
        showingLooks = false
        if projects.looks { projects.looks = false; persistProjects() }
    }

    func openLooks() {
        guard let item = current else { return }
        closeLooks()
        before = nil
        display()
        showingLooks = true
        projects.looks = true
        persistProjects()
        buildLookPreviews(item)
    }

    func buildLookPreviews(_ item: Session) {
        lookHandle?.cancel()
        thumbnails = [:]
        thumbnailFailed = []
        let handle = OperationHandle()
        lookHandle = handle
        let work = item.id, original = item.original, initial = item.initial
        for look in Look.allCases {
            let values = look.settings(item)
            thumbnailQueue.async { [weak self] in
                guard !handle.cancelled else { return }
                let data = values == initial ? original : try? Engine.render(work, edits:values, handle:handle)
                let options = [kCGImageSourceCreateThumbnailFromImageAlways:true,
                               kCGImageSourceThumbnailMaxPixelSize:900] as CFDictionary
                let thumb = data.flatMap { CGImageSourceCreateWithData($0 as CFData,nil) }
                    .flatMap { CGImageSourceCreateThumbnailAtIndex($0,0,options) }
                DispatchQueue.main.async {
                    guard let self, self.lookHandle === handle else { return }
                    if let thumb {
                        let crop = CGSize(width:values["cropW"] ?? 0,height:values["cropH"] ?? 0)
                        let size = crop.width > 0 ? crop : item.image.size
                        self.thumbnails[look] = NSImage(cgImage:thumb,size:size)
                    }
                    else { self.thumbnailFailed.insert(look) }
                }
            }
        }
    }

    func beginCrop() {
        guard canFrame, let item = current else { return }
        before = nil
        let full = item.values.merging(noCrop) { _, v in v }
        if full == item.values { cropImage = shown; return }
        if full == item.initial { cropImage = item.image; return }
        busy = true
        previewQueue.async {
            let result = Result { try Engine.render(item.id, edits:full) }
            DispatchQueue.main.async {
                self.busy = false
                guard self.current?.id == item.id else { return }
                do { self.cropImage = pixelImage(try result.get()) }
                catch { self.error = error.localizedDescription }
            }
        }
    }

    func applyCrop(_ rect: CGRect) {
        guard let image = cropImage, let item = current else { return }
        let full = CGRect(origin:.zero,size:image.size)
        guard !rect.isEmpty, full.contains(rect) else { return }
        let box = rect == full ? noCrop : ["cropX":rect.minX,"cropY":rect.minY,"cropW":rect.width,"cropH":rect.height]
        cropImage = nil
        edit(item.values.merging(box) { _,v in v })
    }
}

struct ResultPanel: View {
    @AccessibilityFocusState(for:.voiceOver) private var ready: Bool
    @State private var highlighted: Look?
    @ObservedObject var library: Library
    let item: Session
    var body: some View {
        ScrollView {
            VStack(alignment:.leading,spacing:14) {
                Label("Your image is ready",systemImage:"checkmark.circle.fill").font(.title2.bold()).foregroundStyle(.mint)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityFocused($ready)
                    .onAppear { if item.scan != nil { ready = true } }
                if let count = item.info.count {
                    let total = item.scan.map { " of \($0.count + ($0.priorCount ?? 0))" } ?? ""
                    Text("\(Int(count))\(total) frames used  ·  \(item.integration ?? "")")
                    if let omitted = item.scan?.omitted, omitted > 0 {
                        Text("\(omitted) left out during review").foregroundStyle(.secondary)
                    }
                    if let scan = item.scan, scan.duplicates > 0 {
                        Text("\(scan.duplicates) duplicates skipped").foregroundStyle(.secondary)
                    }
                }
                if item.info.nativeProject == true {
                    if item.revision > 1 {
                        Text("Revision \(item.revision)  ·  \(item.info.added ?? 0) new exposures").foregroundStyle(.mint)
                    }
                    HStack {
                        Button("Add night…") { library.addObservations() }
                        if !library.relatedStacks.isEmpty {
                            Button("Compare nights") { library.comparingStacks = true }
                        }
                    }.disabled(!library.canExport)
                    Text("Add a night to compare results. This project and its edits stay saved.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
                }
                Button("Show project in Finder") { NSWorkspace.shared.open(item.id) }.buttonStyle(.link)
                Text("Your original files are unchanged.").font(.callout).foregroundStyle(.secondary)
                Divider()
                Text("Choose a look").font(.headline)
                Text("Click to apply. Undo restores the previous look. Your crop stays in place.").font(.callout).foregroundStyle(.secondary)
                ForEach(Look.allCases,id:\.self) { look in
                    let values = look.settings(item)
                    let selected = item.values == values
                    Button {
                        library.applyLook(look)
                    } label: {
                        HStack(spacing:12) {
                            Group {
                                if let thumb = library.thumbnails[look] {
                                    Image(nsImage:thumb).resizable().scaledToFill()
                                } else if library.thumbnailFailed.contains(look) {
                                    Image(systemName:"photo")
                                } else { ProgressView().controlSize(.small) }
                            }.frame(width:128,height:102).clipped().cornerRadius(6)
                            VStack(alignment:.leading) {
                                Text(look.rawValue).fontWeight(.semibold)
                                Text(look.caption).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
                            }
                            Spacer()
                            if selected { Image(systemName:"checkmark.circle.fill").foregroundStyle(.blue) }
                        }.padding(6).background(Color.blue.opacity(selected ? 0.17 : highlighted == look ? 0.07 : 0.0), in:RoundedRectangle(cornerRadius:9))
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain).disabled(library.busy)
                    .onHover { inside in
                        if inside { highlighted = look }
                        else if highlighted == look { highlighted = nil }
                    }
                }
                Button("Adjust framing…") { library.beginCrop() }.disabled(!library.canFrame)
            }.padding(20)
        }.safeAreaInset(edge:.bottom,spacing:0) {
            VStack(spacing:10) {
                if !library.previewing && item.values != (item.rendered ?? item.initial) {
                    Button("Resume preview") { library.refresh() }.disabled(library.busy)
                }
                Button { library.export(jpeg:true) } label: {
                    Label("Export JPEG…",systemImage:"square.and.arrow.up").frame(maxWidth:.infinity)
                }.buttonStyle(.borderedProminent).controlSize(.large).disabled(!library.canFrame)
                HStack {
                    Button("Export TIFF…") { library.export(jpeg:false) }.disabled(!library.canFrame)
                    Spacer()
                    Button("Continue editing") { library.closeLooks() }
                }
            }.padding(.horizontal,20).padding(.vertical,12)
                .background(.bar)
        }.frame(width:344)
        .onChange(of:item.values.filter { noCrop[$0.key] != nil }) { _,_ in
            library.buildLookPreviews(item)
        }
    }
}

struct Framing {
    var size: CGSize
    var box: CGRect
    init(_ size: CGSize, _ settings: Settings) {
        self.size = size
        let full = CGRect(origin:.zero,size:size)
        let rect = CGRect(x:settings["cropX"] ?? 0,y:settings["cropY"] ?? 0,
                          width:settings["cropW"] ?? 0,height:settings["cropH"] ?? 0)
        box = !rect.isEmpty && full.contains(rect) ? rect : full
    }
    func moved(_ delta: CGSize) -> CGRect {
        CGRect(x:min(size.width-box.width,max(0,(box.minX+delta.width).rounded())),
               y:min(size.height-box.height,max(0,(box.minY+delta.height).rounded())),
               width:box.width,height:box.height)
    }
    mutating func resize(_ ratio: Double, _ scale: Double) {
        let width = min(size.width,size.height*ratio)*scale
        let center = CGPoint(x:box.midX,y:box.midY)
        let w = max(1,width.rounded()), h = max(1,(width/ratio).rounded())
        box = CGRect(x:center.x-w/2,y:center.y-h/2,width:w,height:h)
        box = moved(.zero)
    }
}

struct CropEditor: View {
    @ObservedObject var library: Library
    let image: NSImage
    @State var frame: Framing
    @State var ratio: Double
    @State var scale: Double
    @GestureState var drag = CGSize.zero
    init(library: Library, image: NSImage, settings: Settings) {
        self.library = library
        self.image = image
        let f = Framing(image.size,settings)
        _frame = State(initialValue:f)
        _ratio = State(initialValue:f.box.width/f.box.height)
        _scale = State(initialValue:max(f.box.width/image.size.width,f.box.height/image.size.height))
    }
    var body: some View {
        VStack(spacing:16) {
            HStack {
                Text("Drag to position the crop").font(.headline)
                Spacer()
                Text("\(Int(frame.box.width)) × \(Int(frame.box.height)) px").monospacedDigit()
                Button("Reset") {
                    frame = Framing(image.size,noCrop)
                    ratio = image.size.width/image.size.height
                    scale = 1
                }
            }
            GeometryReader { g in
                let fit = max(0.001,min((g.size.width-32)/image.size.width,(g.size.height-32)/image.size.height))
                let box = frame.moved(CGSize(width:drag.width/fit,height:drag.height/fit))
                let rect = box.applying(CGAffineTransform(scaleX:fit,y:fit))
                ZStack {
                    Image(nsImage:image).resizable()
                    Canvas { context,size in
                        var mask = Path(CGRect(origin:.zero,size:size))
                        mask.addRect(rect)
                        context.fill(mask,with:.color(.black.opacity(0.72)),style:FillStyle(eoFill:true))
                        let inset = min(0.75, rect.width/2, rect.height/2)
                        context.stroke(Path(rect.insetBy(dx:inset, dy:inset)),with:.color(.white),lineWidth:1.5)
                        var grid = Path()
                        for t in [1.0/3,2.0/3] {
                            let x = rect.minX+t*rect.width, y = rect.minY+t*rect.height
                            grid.move(to:CGPoint(x:x,y:rect.minY))
                            grid.addLine(to:CGPoint(x:x,y:rect.maxY))
                            grid.move(to:CGPoint(x:rect.minX,y:y))
                            grid.addLine(to:CGPoint(x:rect.maxX,y:y))
                        }
                        context.stroke(grid,with:.color(.white.opacity(0.5)),lineWidth:0.7)
                    }
                }.frame(width:image.size.width*fit,height:image.size.height*fit)
                    .contentShape(Rectangle())
                    .gesture(DragGesture().updating($drag) { value,state,_ in state = value.translation }
                        .onEnded { value in
                            frame.box = frame.moved(CGSize(width:value.translation.width/fit,height:value.translation.height/fit))
                        })
                    .position(x:g.size.width/2,y:g.size.height/2)
            }.background(.black)
            HStack {
                Button("Original ratio") { ratio = image.size.width/image.size.height; frame.resize(ratio,scale) }
                Button("2:3 Portrait") { ratio = 2.0/3; frame.resize(ratio,scale) }
                Button("Square") { ratio = 1; frame.resize(ratio,scale) }
                Button("3:2 Landscape") { ratio = 1.5; frame.resize(ratio,scale) }
                Slider(value:Binding(get:{scale},set:{scale = $0; frame.resize(ratio,$0)}),in:0.1...1) { Text("Size") }
                Button("Cancel") { library.cropImage = nil }.keyboardShortcut(.cancelAction)
                Button("Apply crop") { library.applyCrop(frame.box) }.keyboardShortcut(.defaultAction)
            }
        }.padding(20)
    }
}
