import SwiftUI

private let panel = Color(white: 0.135)
private let accent = Color(red: 0.33, green: 0.68, blue: 1)
private let secondary = Color(white: 0.68)

struct FrameView: View {
    let image: NSImage
    @Binding var zoom: Double
    @State private var offset = CGSize.zero
    @GestureState private var drag = CGSize.zero
    @Environment(\.displayScale) var scale
    var body: some View {
        GeometryReader { g in
            let size = image.size
            let ratio = zoom == 0 ? min(g.size.width / size.width, g.size.height / size.height) : zoom / scale
            let w = size.width * ratio, h = size.height * ratio
            let dx = max(0, (w - g.size.width) / 2), dy = max(0, (h - g.size.height) / 2)
            Image(nsImage: image).resizable()
                .frame(width: w, height: h)
                .position(x: g.size.width/2, y: g.size.height/2)
                .offset(x: min(dx,max(-dx, offset.width + drag.width)), y: min(dy,max(-dy, offset.height + drag.height)))
                .frame(width: g.size.width, height: g.size.height).clipped()
                .contentShape(Rectangle())
                .gesture(DragGesture().updating($drag) { value,state,_ in state = value.translation }
                    .onEnded { value in
                        offset = CGSize(width: min(dx,max(-dx,offset.width + value.translation.width)),
                                        height: min(dy,max(-dy,offset.height + value.translation.height)))
                    })
                .onTapGesture(count: 2) { zoom = zoom == 0 ? 1 : 0 }
                .onChange(of: zoom) { _,_ in offset = .zero }
        }
    }
}

struct Histogram: View {
    let image: NSImage
    var body: some View {
        Canvas { context, size in
            guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return }
            var pixels = [UInt8](repeating: 0, count: 256*256*4)
            pixels.withUnsafeMutableBytes { bytes in
                let ctx = CGContext(data: bytes.baseAddress, width: 256, height: 256, bitsPerComponent: 8,
                    bytesPerRow: 1024, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
                ctx?.draw(cg, in: CGRect(x: 0,y: 0,width: 256,height: 256))
            }
            context.blendMode = .plusLighter
            for (channel, color) in [Color.red, .green, .blue].enumerated() {
                var bins = [Double](repeating: 0, count: 128)
                for i in stride(from: channel, to: pixels.count, by: 4) { bins[Int(pixels[i])/2] += 1 }
                let peak = log(1 + (bins.max() ?? 1))
                var path = Path()
                path.move(to: CGPoint(x: 0, y: size.height))
                for i in bins.indices {
                    path.addLine(to: CGPoint(x: size.width * Double(i)/127, y: size.height * (1 - log(1 + bins[i])/peak)))
                }
                context.stroke(path, with: .color(color.opacity(0.85)), lineWidth: 1)
                path.addLine(to: CGPoint(x: size.width, y: size.height))
                context.fill(path, with: .color(color.opacity(0.32)))
            }
        }.frame(height: 76).background(.black.opacity(0.32)).clipShape(RoundedRectangle(cornerRadius: 6))
        .accessibilityLabel("Sampled RGB histogram, log scale")
    }
}

struct Workspace: View {
    @ObservedObject var library: Library
    @State var advanced = false
    @State var zoom = 0.0
    @State var sidebar = true
    @State var hovering = false
    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 18) {
                Button { sidebar.toggle() } label: { Image(systemName:"sidebar.left") }.help("Toggle sessions")
                Text("Darkroom").font(.headline)
                Spacer()
                Button { library.chooseExposures() } label: { Label("Import", systemImage:"plus") }
                    .keyboardShortcut("i").disabled(library.busy)
                if let item = library.current, library.job == nil {
                    Button { library.step(-1) } label: { Image(systemName:"arrow.uturn.backward") }
                        .help("Undo").keyboardShortcut("z").disabled(!item.history.canUndo || library.busy)
                    Button { library.step(1) } label: { Image(systemName:"arrow.uturn.forward") }
                        .help("Redo").keyboardShortcut("z", modifiers:[.command,.shift]).disabled(!item.history.canRedo || library.busy)
                    Button { library.saved.toggle(); library.display() } label: {
                        Label(library.saved ? "Show edit" : "Compare", systemImage:"rectangle.split.2x1")
                    }.disabled(item.preview == nil || library.previewing).keyboardShortcut("b", modifiers: [])
                    Divider().frame(height: 18)
                    Button { NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath:item.id.path) } label: {
                        Image(systemName:"folder")
                    }.help("Show project in Finder")
                    Menu {
                        Button("JPEG for sharing…") { library.export(jpeg:true) }.keyboardShortcut("e")
                        Button("16-bit TIFF…") { library.export(jpeg:false) }
                    } label: { Label("Export", systemImage:"square.and.arrow.up") }
                        .fixedSize().disabled(library.busy || library.previewing || (!library.saved && item.values != (item.rendered ?? item.initial)))
                }
            }.buttonStyle(.plain).padding(.leading, 86).padding(.trailing,20).frame(height:52)
            Divider()
            HStack(spacing: 0) {
                if sidebar && library.job == nil && library.current != nil {
                    VStack(alignment:.leading, spacing: 10) {
                        Text("Sessions").font(.headline).foregroundStyle(secondary).padding(.leading,10)
                        ScrollView {
                            ForEach(Array(library.items.enumerated()), id: \.element.id) { i, item in
                                Button { library.select(i); zoom = 0 } label: {
                                    HStack(spacing: 11) {
                                        Image(nsImage:item.image).resizable().scaledToFill()
                                            .frame(width: 52,height: 54).clipShape(RoundedRectangle(cornerRadius: 6))
                                        VStack(alignment:.leading,spacing: 4) {
                                            Text(item.title).fontWeight(.medium).lineLimit(1)
                                            Text(item.name).font(.caption).foregroundStyle(secondary).lineLimit(1)
                                        }
                                        Spacer(minLength:0)
                                    }.padding(8).background(i == library.selected ? accent.opacity(0.22) : .clear,
                                        in: RoundedRectangle(cornerRadius: 10)).contentShape(Rectangle())
                                }.buttonStyle(.plain).help(item.id.path)
                            }
                        }
                        if let info = library.current?.info {
                            VStack(alignment:.leading, spacing:10) {
                                Text("Session details").font(.headline)
                                if let camera = info.camera {
                                    Label(camera == "seestar-s30-pro" ? "Seestar S30 Pro" : camera, systemImage:"camera")
                                }
                                if let count = info.count { Label(String(format:"%.0f frames",count), systemImage:"square.stack.3d.up") }
                                if let seconds = info.exposure { Label(String(format:"%g s exposure",seconds), systemImage:"timer") }
                                if let look = info.look { Label(look.capitalized + " look", systemImage:"wand.and.stars") }
                            }.foregroundStyle(secondary).padding(10)
                        }
                        Divider()
                        Button { library.open() } label: { Label("Open work folder…",systemImage:"folder.badge.plus") }
                            .buttonStyle(.plain).padding(10).keyboardShortcut("o")
                    }.padding(.horizontal,10).padding(.top,18).padding(.bottom,6).frame(width:222)
                    Divider()
                }
                if library.job == nil, let image = library.shown, let item = library.current {
                    VStack(spacing:0) {
                        HStack {
                            Text(item.title).font(.headline)
                            Text(library.saved || item.preview == nil ? "Saved" : "Preview").font(.caption).foregroundStyle(secondary)
                            Spacer()
                            Picker("Zoom", selection:$zoom) {
                                Text("Fit").tag(0.0)
                                Text("100%").tag(1.0)
                                Text("200%").tag(2.0)
                            }.pickerStyle(.segmented).labelsHidden().frame(width:174)
                        }.padding(.horizontal,17).frame(height:46)
                        FrameView(image:image,zoom:$zoom).id(item.id).background(Color(white:0.035))
                        HStack {
                            Text("\(Int(image.size.width)) × \(Int(image.size.height)) px")
                            Text("·   TIFF")
                            Spacer()
                            if library.previewing {
                                ProgressView().controlSize(.small)
                                Text("Updating preview…")
                                Button("Cancel") { library.stopPreview() }
                            } else if library.busy { ProgressView().controlSize(.small); Text("Working…") }
                            else { Text(zoom == 0 ? "Double-click to zoom" : "Drag to pan") }
                        }.font(.caption).foregroundStyle(secondary).padding(.horizontal,16).frame(height:32)
                    }.background(Color(white:0.095))
                    Divider()
                    inspector(item, image)
                } else {
                    ImportView(library:library)
                }
            }
        }.background(panel).ignoresSafeArea(.container, edges: .top).preferredColorScheme(.dark).tint(accent)
        .overlay { if hovering { RoundedRectangle(cornerRadius:14).stroke(.blue,lineWidth:4).allowsHitTesting(false) } }
        .dropDestination(for:URL.self) { urls, _ in
            library.drop(urls)
        } isTargeted: { hovering = $0 && !library.busy }
        .alert("Darkroom", isPresented: Binding(get:{ library.error != nil },set:{ if !$0 { library.error = nil } })) {
            Button("OK") { library.error = nil }
        } message: { Text(library.error ?? "") }
    }
    func inspector(_ item: Session, _ image: NSImage) -> some View {
        VStack(alignment:.leading,spacing:15) {
            HStack {
                Text("Adjustments").font(.title3.bold())
                Spacer()
                Button("Reset") { library.edit(item.initial) }
                    .buttonStyle(.plain).foregroundStyle(accent)
            }
            Picker("Mode",selection:$advanced) {
                Text("Basic").tag(false)
                Text("Advanced").tag(true)
            }.labelsHidden().pickerStyle(.segmented)
            ScrollView {
                VStack(alignment:.leading,spacing:14) {
                    Histogram(image:image)
                    Label("Light",systemImage:"sun.max").font(.headline)
                    control("mid","Midtone level",0.01...0.99)
                    control("hdr","Highlight compression",0...1)
                    if advanced { control("black","Black point",0...0.99) }
                    Divider()
                    Label("Colour",systemImage:"circle.lefthalf.filled").font(.headline)
                    control("sat","Saturation",0...3)
                    control("chroma","Colour noise reduction",0...1)
                    if advanced { control("green","Green removal",0...1) }
                    if item.values["sharpen"] != nil {
                        Divider()
                        Label("Detail",systemImage:"sparkles").font(.headline)
                        control("sharpen","Sharpening",0...2)
                        if advanced { control("gamma","Star gamma",0.1...3) }
                    }
                }.padding(.horizontal,2).padding(.bottom,8)
            }
            Divider()
            Text(item.values != (item.rendered ?? item.initial) && !library.previewing ? "Preview paused. Render to see and export your edits." : "Edits are saved on this Mac. The original stays unchanged.").font(.caption).foregroundStyle(secondary).fixedSize(horizontal:false,vertical:true)
            Button { library.render() } label: {
                Text(library.previewing ? "Updating…" : "Render preview").frame(maxWidth:.infinity)
            }.buttonStyle(.borderedProminent).controlSize(.large).keyboardShortcut(.return, modifiers:.command).disabled(library.previewing)
        }.disabled(library.busy).padding(18).frame(width:290)
    }
    @ViewBuilder func control(_ key:String,_ name:String,_ range:ClosedRange<Double>) -> some View {
        if let value = library.current?.values[key] {
            VStack(spacing:4) {
                HStack {
                    Text(name)
                    Spacer()
                    Text(String(format:"%.2f",value)).monospacedDigit().foregroundStyle(secondary)
                }
                Slider(value: Binding(get:{ library.current?.values[key] ?? value },
                    set:{ next in
                        guard var values = library.current?.values else { return }
                        values[key] = (next * 100).rounded() / 100
                        library.edit(values)
                    }), in: min(range.lowerBound,value)...max(range.upperBound,value),
                    onEditingChanged: { active in
                        if active { library.dragging = true } else { library.finishGesture() }
                    }).accessibilityLabel(name)
            }
        }
    }
}
