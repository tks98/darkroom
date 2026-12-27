import SwiftUI

func cameraDisplayName(_ camera: String) -> String {
    switch camera {
    case "seestar-s30": return "Seestar S30"
    case "seestar-s30-pro": return "Seestar S30 Pro"
    case "seestar-s50": return "Seestar S50"
    default: return camera
    }
}

private let panel = Color(red:0.105, green:0.115, blue:0.135)
private let accent = Color(red: 0.38, green: 0.72, blue: 1)
private let secondary = Color(white: 0.68)

// Track in window coordinates so moving the handle never shifts the drag origin.
struct DividerHandle: NSViewRepresentable {
    @Binding var split: Double
    let width: CGFloat

    final class Handle: NSView {
        var split = Binding.constant(0.5)
        var imageWidth: CGFloat = 1
        private var startX: CGFloat = 0
        private var startSplit = 0.5
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
        override func resetCursorRects() { addCursorRect(bounds,cursor:.resizeLeftRight) }
        override func mouseDown(with event: NSEvent) {
            startX = event.locationInWindow.x
            startSplit = split.wrappedValue
        }
        override func mouseDragged(with event: NSEvent) {
            let delta = (event.locationInWindow.x - startX) / max(1,imageWidth)
            split.wrappedValue = min(1,max(0,startSplit + delta))
        }
    }
    func makeNSView(context: Context) -> Handle { Handle() }
    func updateNSView(_ view: Handle, context: Context) {
        view.split = $split
        view.imageWidth = width
    }
}

struct ComparisonDivider: View {
    @Binding var split: Double
    var body: some View {
        GeometryReader { g in
            let width = max(1,g.size.width)
            let x = width * split
            ZStack {
                HStack {
                    Text("Before")
                    Spacer()
                    Text("After")
                }.font(.callout.bold()).shadow(radius:3).padding(12)
                    .frame(maxHeight:.infinity,alignment:.top).allowsHitTesting(false)
                ZStack {
                    Rectangle().fill(.white).frame(width:1).shadow(color:.black,radius:2)
                    Image(systemName:"arrow.left.and.right").font(.headline)
                        .frame(width:34,height:34).background(.ultraThinMaterial,in:Circle())
                        .overlay(Circle().stroke(.white.opacity(0.8)))
                }.frame(width:44,height:g.size.height).contentShape(Rectangle())
                    .overlay { DividerHandle(split:$split,width:width) }
                    .position(x:x,y:g.size.height/2)
                    .accessibilityElement().accessibilityLabel("Before and after divider")
                    .accessibilityValue("\(Int(split*100)) percent before")
                    .accessibilityAdjustableAction { direction in
                        split = min(1,max(0,split + (direction == .increment ? 0.05 : -0.05)))
                    }
            }.frame(width:width,height:g.size.height)
        }
    }
}

// A new frame needs one downsample. Resizing the graph or dragging curve
// handles only redraws the cached bins. Keep AppKit access on the main actor.
struct Histogram: View, Equatable {
    static func == (lhs: Histogram, rhs: Histogram) -> Bool { lhs.image === rhs.image }
    let image: NSImage
    @State private var sample: (id: ObjectIdentifier, bins: [[Int]])?

    nonisolated static func bins(_ cg: CGImage) -> [[Int]] {
        var pixels = [UInt8](repeating: 0, count: 256*256*4)
        pixels.withUnsafeMutableBytes { bytes in
            let ctx = CGContext(data: bytes.baseAddress, width: 256, height: 256, bitsPerComponent: 8,
                bytesPerRow: 1024, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            ctx?.draw(cg, in: CGRect(x: 0,y: 0,width: 256,height: 256))
        }
        return (0..<3).map { channel in
            var bins = [Int](repeating: 0, count: 128)
            for i in stride(from: channel, to: pixels.count, by: 4) { bins[Int(pixels[i])/2] += 1 }
            return bins
        }
    }

    var body: some View {
        let id = ObjectIdentifier(image)
        let channels = sample?.id == id ? sample?.bins : nil
        Canvas { context, size in
            guard let channels else { return }
            context.blendMode = .plusLighter
            for (channel, color) in [Color.red, .green, .blue].enumerated() {
                let bins = channels[channel]
                let peak = log(1 + Double(bins.max() ?? 1))
                var path = Path()
                path.move(to: CGPoint(x: 0, y: size.height))
                for i in bins.indices {
                    path.addLine(to: CGPoint(x: size.width * Double(i)/127, y: size.height * (1 - log(1 + Double(bins[i]))/peak)))
                }
                context.stroke(path, with: .color(color.opacity(0.85)), lineWidth: 1)
                path.addLine(to: CGPoint(x: size.width, y: size.height))
                context.fill(path, with: .color(color.opacity(0.32)))
            }
        }.background(.black.opacity(0.32)).clipShape(RoundedRectangle(cornerRadius: 6))
        .task(id:id) {
            guard !Task.isCancelled, let cg = image.cgImage(forProposedRect:nil,context:nil,hints:nil) else { return }
            let bins = await Task.detached(priority:.userInitiated) { Self.bins(cg) }.value
            if !Task.isCancelled { sample = (id,bins) }
        }
        .accessibilityLabel("Sampled RGB histogram, log scale")
    }
}

struct Workspace: View {
    @ObservedObject var library: Library
    @State var advanced = false
    @State private var position = CanvasPosition()
    @State var sidebar = false
    @State private var histogramOpen = false
    @State var hovering = false
    var body: some View {
        if let setup = library.setup {
            SetupView(library:library,state:setup)
        } else {
            editor.sheet(item:$library.recoveryPreview) { preview in
                VStack(spacing:16) {
                    Text("Last photograph · Read only").font(.headline)
                    Image(nsImage:preview.image).resizable().scaledToFit().frame(width:620,height:400)
                    Text(preview.message).frame(maxWidth:600).multilineTextAlignment(.center)
                    Button("Close") { library.recoveryPreview = nil }.keyboardShortcut(.cancelAction)
                }.padding(24)
            }.sheet(isPresented:$library.comparingStacks) {
                if let item = library.current {
                    StackComparison(library:library,item:item,choices:library.relatedStacks)
                }
            }.sheet(isPresented:$library.exploring) {
                if let item = library.current, let shown = library.shown {
                    SkySheet(library:library,item:item,image:shown)
                }
            }.sheet(isPresented:$library.selecting) {
                if let item = library.current, let shown = library.shown {
                    SelectiveSheet(library:library,item:item,base:shown)
                }
            }.sheet(isPresented:$library.analyzing) {
                if let item = library.current, let shown = library.shown {
                    AnalysisSheet(library:library, item:item, base:shown)
                }
            }
        }
    }

    var editor: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                if library.current != nil && library.job == nil && !library.showingLooks {
                    Button { sidebar.toggle() } label: { Image(systemName:"sidebar.left") }.accessibilityLabel("Toggle recent projects").help("Toggle recent projects").keyboardShortcut("s",modifiers:[.command,.option])
                }
                Text("Darkroom").font(.headline)
                if library.job == nil {
                    Button { library.checkSetup() } label: { Image(systemName:"gearshape") }
                        .accessibilityLabel("Setup").help("Check downloads and optional tools")
                        .keyboardShortcut(",").disabled(library.busy || library.previewing)
                }
                if library.current != nil && library.job == nil {
                    Button { library.showProjects(); position = CanvasPosition() } label: {
                        Label("Library",systemImage:"square.grid.2x2")
                    }.keyboardShortcut("l").disabled(library.busy)
                }
                Spacer()
                if library.current != nil && library.job == nil {
                    Button { library.chooseExposures() } label: { Label("Import", systemImage:"plus") }
                        .disabled(!library.canChooseSource)
                    Divider().frame(height:18)
                }
                if let item = library.current, library.job == nil {
                    Button { library.analyzing = true } label: {
                        Label("Guide", systemImage:"wand.and.stars")
                    }.disabled(!library.canExport).help("Guided finishing (⌘J)")
                    Button { library.showingLooks ? library.closeLooks() : library.openLooks() } label: {
                        Label(library.showingLooks ? "Edit" : "Looks", systemImage:"photo.on.rectangle")
                    }
                    Button { position = CanvasPosition(); library.beginCrop() } label: { Label("Crop", systemImage:"crop") }
                        .disabled(!library.canFrame)
                    Button { library.step(-1) } label: { Image(systemName:"arrow.uturn.backward") }
                        .accessibilityLabel("Undo").help("Undo").keyboardShortcut("z").disabled(!item.history.canUndo || library.busy)
                    Button { library.step(1) } label: { Image(systemName:"arrow.uturn.forward") }
                        .accessibilityLabel("Redo").help("Redo").keyboardShortcut("z", modifiers:[.command,.shift]).disabled(!item.history.canRedo || library.busy)
                    Button { library.toggleComparison() } label: {
                        Label(library.before != nil ? "Done" : "Compare", systemImage:"rectangle.split.2x1")
                    }.disabled(item.preview == nil || !library.canFrame).keyboardShortcut("b", modifiers: [])
                    Divider().frame(height: 18)
                    Button { NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath:item.id.path) } label: {
                        Image(systemName:"folder")
                    }.accessibilityLabel("Show project in Finder").help("Show project in Finder")
                    Menu {
                        Button("JPEG for sharing…") { library.export(jpeg:true) }
                        Button("16-bit TIFF…") { library.export(jpeg:false) }
                    } label: {
                        HStack(spacing:6) {
                            Image(systemName:"square.and.arrow.up")
                            Text("Export")
                            Image(systemName:"chevron.down").font(.caption2.bold())
                        }.fontWeight(.semibold).padding(.horizontal,12).padding(.vertical,6)
                            .background(accent,in:Capsule()).foregroundStyle(Color(white:0.08))
                    }.menuStyle(.borderlessButton).menuIndicator(.hidden)
                        .fixedSize().disabled(!library.canExport)
                }
            }.disabled(library.cropImage != nil).buttonStyle(.plain).padding(.leading, 86).padding(.trailing,20).frame(height:52)
            Divider()
            HStack(spacing: 0) {
                if sidebar && !library.showingLooks && library.cropImage == nil && library.job == nil && library.current != nil {
                    VStack(alignment:.leading, spacing: 10) {
                        HStack {
                            Text("Recent projects").font(.headline)
                            Spacer()
                            Text("\(library.projects.recent.count)").font(.caption.monospacedDigit()).foregroundStyle(secondary)
                        }.padding(.horizontal,10)
                        ScrollView {
                            ForEach(library.projects.recent) { item in
                                Button { library.openProjects([item.id]); position = CanvasPosition() } label: {
                                    HStack(spacing: 11) {
                                        ProjectCover(project:item)
                                            .frame(width: 52,height: 54).clipShape(RoundedRectangle(cornerRadius: 6))
                                        VStack(alignment:.leading,spacing: 4) {
                                            Text(item.title).fontWeight(.medium).lineLimit(1)
                                            Text(item.revisionDetails)
                                                .font(.caption).foregroundStyle(secondary).lineLimit(1)
                                        }
                                        Spacer(minLength:0)
                                    }.padding(8).background(item.id == library.current?.id ? accent.opacity(0.22) : .clear,
                                        in: RoundedRectangle(cornerRadius: 10)).contentShape(Rectangle())
                                }.buttonStyle(.plain).help(item.id.path).disabled(library.busy || item.id == library.current?.id)
                            }
                        }
                        if let info = library.current?.info {
                            VStack(alignment:.leading, spacing:10) {
                                Text("Capture").font(.headline).foregroundStyle(.primary)
                                if let camera = info.camera {
                                    Label(cameraDisplayName(camera), systemImage:"camera")
                                }
                                if let count = info.count { Label(String(format:"%.0f frames",count), systemImage:"square.stack.3d.up") }
                                if let seconds = info.exposure { Label(String(format:"%g s exposure",seconds), systemImage:"timer") }
                                if let look = info.look { Label(look.capitalized + " look", systemImage:"wand.and.stars") }
                            }.foregroundStyle(secondary).padding(10)
                        }
                        Divider()
                        Button { library.open() } label: { Label("Open folder…",systemImage:"folder.badge.plus") }
                            .buttonStyle(.plain).padding(10)
                    }.padding(.horizontal,10).padding(.top,18).padding(.bottom,6).frame(width:222)
                    Divider()
                }
                if library.job == nil, let image = library.shown, let item = library.current {
                    if let full = library.cropImage {
                        CropEditor(library:library, image:full, settings:item.values)
                    } else {
                        VStack(spacing:0) {
                            GeometryReader { bounds in
                                let compact = bounds.size.width < 740
                                HStack(spacing:8) {
                                    if bounds.size.width >= 510 {
                                        Text(item.title).font(.headline).lineLimit(1).truncationMode(.middle)
                                            .frame(minWidth:compact ? 80 : 108,alignment:.leading)
                                            .help(item.title)
                                    }
                                    let draft = library.draft != nil
                                    Text(draft ? "Live draft" : library.before != nil ? "Before / After" : item.preview == nil ? "Processed" : "Edited")
                                        .font(.caption.weight(.medium)).foregroundStyle(draft ? Color.orange : accent)
                                        .fixedSize()
                                        .padding(.horizontal,8).padding(.vertical,3)
                                        .background((draft ? Color.orange : accent).opacity(0.13), in:Capsule())
                                        .help(draft ? "Approximate Metal preview. Wait for the full render to judge fine detail." : "Full-resolution image")
                                    Spacer()
                                    if item.info.nativeProject == true {
                                        Menu {
                                            Button("Add observations…") { library.addObservations() }
                                            Button("Compare nights…") { library.comparingStacks = true }
                                                .disabled(library.relatedStacks.isEmpty)
                                        } label: {
                                            if compact { Image(systemName:"moon.stars").accessibilityLabel("Nights") }
                                            else { Label("Nights",systemImage:"moon.stars") }
                                        }
                                        .fixedSize().disabled(!library.canExport)
                                    }
                                    Button { library.exploring = true } label: {
                                        Image(systemName:"sparkles").accessibilityLabel("Explore the sky")
                                    }.disabled(!library.canExport).help("Explore the sky (⇧⌘X)")
                                    VersionPicker(library:library,compact:compact)
                                        .frame(width:compact ? 66 : 124,height:24)
                                        .help("Save or restore versions")
                                    let zoom = Picker("Zoom", selection:Binding(get:{ position.zoom },set:{ position = CanvasPosition(zoom:$0) })) {
                                        Text("Fit").tag(0.0)
                                        Text("Fill").tag(-1.0)
                                        Text("100%").tag(1.0)
                                        Text("200%").tag(2.0)
                                        if ![0.0,-1.0,1.0,2.0].contains(position.zoom) {
                                            Text(String(format:"%.0f%%",position.zoom*100)).tag(position.zoom)
                                        }
                                    }.labelsHidden()
                                    // A custom zoom adds a fifth segment. Measure it with
                                    // the current title, status and optional Nights menu.
                                    ViewThatFits(in:.horizontal) {
                                        if !compact { zoom.pickerStyle(.segmented).fixedSize() }
                                        zoom.pickerStyle(.menu).frame(width:94)
                                    }
                                }.padding(.horizontal,12).frame(width:bounds.size.width,height:46)
                            }.frame(height:46)
                            .onChange(of:item.id) { _,_ in position = CanvasPosition() }
                            FrameView(image:library.draft ?? image,before:library.before,split:$library.split,position:$position).id(item.id).background(Color(white:0.035))
                            HStack {
                                Text("\(Int(image.size.width)) × \(Int(image.size.height)) px")
                                if let integration = item.integration { Text("·   " + integration) }
                                Spacer()
                                if library.previewing {
                                    ProgressView().controlSize(.small)
                                    Text(library.draft == nil ? "Updating preview…" : "Rendering full detail…")
                                    Button("Cancel") { library.stopPreview() }
                                } else if library.busy { ProgressView().controlSize(.small); Text("Working…") }
                                else if library.before != nil { Text("Drag the divider  ·  B to exit  ·  Exports use After") }
                                else { Text(position.zoom == 0 ? "Pinch or double-click to zoom" : "Drag or scroll to pan") }
                            }.font(.caption).foregroundStyle(secondary).padding(.horizontal,16).frame(height:32)
                        }.background(Color(white:0.095))
                        Divider()
                        if library.showingLooks { ResultPanel(library:library, item:item) }
                        else { inspector(item, image) }
                    }
                } else if let recovery = library.indexRecovery {
                    IndexRecoveryView(library:library,recovery:recovery)
                } else if library.job == nil && (!library.projects.recent.isEmpty || library.projects.interrupted?.isEmpty == false) {
                    ProjectBrowser(library:library)
                } else {
                    ImportView(library:library)
                }
            }
        }.background(panel).ignoresSafeArea(.container, edges: .top).preferredColorScheme(.dark).tint(accent)
        .disabled(library.opening)
        .overlay {
            if library.opening {
                ZStack {
                    Color.black.opacity(0.45)
                    ProgressView("Opening project…").padding(24).background(.regularMaterial,in:RoundedRectangle(cornerRadius:14))
                }
            }
        }
        .overlay { if hovering { RoundedRectangle(cornerRadius:14).stroke(.blue,lineWidth:4).allowsHitTesting(false) } }
        .dropDestination(for:URL.self) { urls, _ in
            library.drop(urls)
        } isTargeted: { hovering = $0 && library.canChooseSource }
        .alert("Darkroom", isPresented: Binding(get:{ library.error != nil },set:{ if !$0 { library.error = nil } })) {
            Button("OK") { library.error = nil }
        } message: { Text(library.error ?? "") }
    }
    func inspector(_ item: Session, _ image: NSImage) -> some View {
        VStack(alignment:.leading,spacing:15) {
            HStack {
                Text("Adjustments").font(.title3.bold())
                if item.adjustmentCount > 0 {
                    Text(String(item.adjustmentCount)).font(.caption.bold()).foregroundStyle(accent)
                        .padding(.horizontal,7).padding(.vertical,2).background(accent.opacity(0.15),in:Capsule())
                        .accessibilityLabel("Changed settings: " + String(item.adjustmentCount))
                }
                Spacer()
                Button("Reset") { library.edit(item.withoutAdjustments) }.disabled(item.adjustmentCount == 0)
                    .help("Reset adjustments and keep your crop")
                    .buttonStyle(.plain).foregroundStyle(accent)
            }
            Button { library.openSelective() } label: {
                Label(automaticDefaults.keys.contains(where:{item.values[$0,default:0] != 0}) ? "Selective edits · Edited" : "Selective edits…",
                      systemImage:"circle.lefthalf.filled").frame(maxWidth:.infinity)
            }.disabled(!library.canExport).help("Adjust the subject, stars or background (⇧⌘M)")
            Picker("Mode",selection:$advanced) {
                Text("Basic").tag(false)
                Text("Advanced").tag(true)
            }.labelsHidden().pickerStyle(.segmented)
            ScrollView {
                VStack(alignment:.leading,spacing:14) {
                    if advanced {
                        Button { library.openSelective(curves:true) } label: {
                            Label("Curves, levels & mask…",systemImage:"chart.xyaxis.line").frame(maxWidth:.infinity)
                        }.disabled(!library.canExport)
                    }
                    DisclosureGroup(isExpanded:$histogramOpen) {
                        Histogram(image:image).equatable().frame(height:76).padding(.top,6)
                    } label: {
                        HStack {
                            Text("Histogram").font(.callout.weight(.medium))
                            Spacer()
                            Text(library.draft == nil ? "RGB  ·  Log" : "Last render  ·  RGB").font(.caption).foregroundStyle(secondary)
                        }
                    }.padding(10).background(.white.opacity(0.045),in:RoundedRectangle(cornerRadius:10))
                    Label("Light",systemImage:"sun.max").font(.headline).foregroundStyle(.primary,accent)
                    control("mid", advanced ? "Midtone level" : "Brightness",0.01...0.99)
                    control("hdr","Highlight compression",0...1)
                    if advanced { control("black","Finish black point",0...0.99) }
                    else { Text("Raise compression to bring out detail in bright cores.").font(.caption).foregroundStyle(secondary) }
                    Divider()
                    Label("Colour",systemImage:"circle.lefthalf.filled").font(.headline).foregroundStyle(.primary,accent)
                    control("sat","Saturation",0...3)
                    control("chroma","Colour noise reduction",0...1)
                    if advanced { control("green","Green removal",0...1) }
                    else { Text("Reduce coloured speckles in the background without fading the whole image.").font(.caption).foregroundStyle(secondary) }
                    if item.values["sharpen"] != nil {
                        Divider()
                        Label("Detail",systemImage:"sparkles").font(.headline).foregroundStyle(.primary,accent)
                        control("sharpen","Sharpening",0...2)
                        if advanced { control("gamma","Star gamma",0.1...3) }
                    }
                }.padding(.horizontal,2).padding(.bottom,8)
            }
            Divider()
            if item.values != (item.rendered ?? item.initial) && !library.previewing {
                Button("Resume preview") { library.render() }.keyboardShortcut(.return,modifiers:.command)
            } else {
                Toggle("Live drafts",isOn:$library.liveEnabled)
                    .toggleStyle(.switch).controlSize(.small)
                    .disabled(!library.live.available)
                    .help("Estimate brightness, black point and colour on the GPU. Detail and highlight controls always use the full render.")
            }
        }.disabled(library.busy).padding(18).frame(width:304)
            .background(Color(red:0.115,green:0.125,blue:0.15))
    }
    @ViewBuilder func control(_ key:String,_ name:String,_ range:ClosedRange<Double>) -> some View {
        if let value = library.current?.values[key] {
            let invert = key == "mid" && !advanced
            let changed = library.current?.initial[key] != value
            VStack(spacing:4) {
                HStack {
                    Text(name)
                    if changed {
                        Button {
                            guard let item = library.current else { return }
                            var settings = item.values
                            settings[key] = item.initial[key]
                            library.edit(settings)
                        } label: { Image(systemName:"arrow.counterclockwise").font(.caption) }
                            .buttonStyle(.plain).foregroundStyle(accent).help("Reset " + name)
                            .accessibilityLabel("Reset " + name)
                    }
                    Spacer()
                    let displayed = invert ? 1-value : value
                    let limits = min(range.lowerBound,displayed)...max(range.upperBound,displayed)
                    HStack(spacing:5) {
                        ForEach([-1,1],id:\.self) { direction in
                            if direction == 1 {
                                Text(String(format:"%.2f",displayed)).monospacedDigit().fontWeight(.medium)
                                    .foregroundStyle(changed ? accent : .primary).frame(width:38)
                            }
                            Button {
                                let next = displayed + Double(direction) / 100
                                library.adjust(key,to:invert ? 1-next : next,in:range)
                            } label: {
                                Image(systemName:direction < 0 ? "minus" : "plus").font(.caption.bold())
                                    .frame(width:21,height:22).contentShape(Rectangle())
                            }.buttonStyle(.plain)
                                .disabled(direction < 0 ? displayed <= limits.lowerBound : displayed >= limits.upperBound)
                                .accessibilityLabel((direction < 0 ? "Decrease " : "Increase ") + name)
                        }
                    }.background(.black.opacity(0.25),in:RoundedRectangle(cornerRadius:7))
                }
                Slider(value: Binding(get:{ invert ? 1-value : value },
                    set:{ next in library.adjust(key,to:invert ? 1-next : next,in:range) }),
                    in: min(range.lowerBound,invert ? 1-value : value)...max(range.upperBound,invert ? 1-value : value),
                    onEditingChanged: { active in
                        if active { library.dragging = true } else { library.endSliderGesture() }
                    }).accessibilityLabel(name)
            }
        }
    }
}

// Keep a stable AppKit responder while a restore changes the editor's controls.
// Populate on open so updates during keyboard navigation never replace its menu.
struct VersionPicker: NSViewRepresentable {
    let library: Library
    let compact: Bool

    final class PickerButton: NSPopUpButton, NSMenuDelegate {
        weak var library: Library?

        func menuNeedsUpdate(_ menu: NSMenu) {
            guard let library, let item = library.current else { return }
            while menu.numberOfItems > 1 { menu.removeItem(at:1) }
            menu.autoenablesItems = false
            let save = menu.addItem(withTitle:"Save Version…",action:#selector(saveVersion),keyEquivalent:"")
            save.target = self
            save.isEnabled = library.canExport
            if let proposal = AgentAccess(item).pending {
                menu.addItem(.separator())
                let add = menu.addItem(withTitle:"Save Agent Version · " + proposal.name,action:#selector(acceptAgent),keyEquivalent:"")
                add.target = self
                add.isEnabled = library.canExport
                let discard = menu.addItem(withTitle:"Discard Agent Proposal",action:#selector(discardAgent),keyEquivalent:"")
                discard.target = self
                discard.isEnabled = library.canExport
            }
            guard let versions = item.history.versions, !versions.isEmpty else { return }
            menu.addItem(.separator())
            for version in versions {
                let entry = menu.addItem(withTitle:version.name,action:#selector(restore(_:)),keyEquivalent:"")
                entry.target = self
                entry.representedObject = version.id
                entry.state = version.settings == item.values ? .on : .off
            }
        }

        func menuDidClose(_ menu: NSMenu) {
            // Escape does not invoke a menu action. Leaving this AppKit
            // control focused can trap Sonoma in key-view traversal when
            // keyboard navigation is switched off inside the SwiftUI host.
            if window?.firstResponder === self { window?.makeFirstResponder(nil) }
        }

        @objc private func acceptAgent() {
            guard let library, let item = library.current else { return }
            library.receiveAgentProposal(AgentAccess(item).inbox,item:item,shared:true)
        }

        @objc private func discardAgent() {
            guard let library, let item = library.current else { return }
            do { try FileManager.default.removeItem(at:AgentAccess(item).inbox) }
            catch { library.error = "Couldn’t discard the proposal." }
        }

        @objc private func saveVersion() {
            window?.makeFirstResponder(nil)
            library?.nameVersion()
        }
        @objc private func restore(_ sender:NSMenuItem) {
            guard let id = sender.representedObject as? UUID else { return }
            window?.makeFirstResponder(nil)
            library?.restoreVersion(id)
        }
    }

    func makeNSView(context:Context) -> PickerButton {
        let button = PickerButton(frame:.zero,pullsDown:true)
        button.addItem(withTitle:"Versions")
        button.item(at:0)?.image = NSImage(systemSymbolName:"clock.arrow.circlepath", accessibilityDescription:nil)
        button.setAccessibilityLabel("Versions")
        button.menu?.delegate = button
        return button
    }

    func updateNSView(_ button:PickerButton,context:Context) {
        button.library = library
        button.item(at:0)?.title = compact ? "" : "Versions"
        button.isEnabled = !library.busy
    }
}

// Sonoma asks the hosting view to advance focus while Control-F7 is
// disabling keyboard navigation. With a popup focused, AppKit and SwiftUI
// can loop indefinitely. End that focus transition at the window instead.
final class WorkspaceWindow: NSWindow {
    static func togglesKeyboardNavigation(_ event: NSEvent) -> Bool {
        event.type == .keyDown && event.keyCode == 98 &&
            event.modifierFlags.intersection([.control,.command,.option,.shift]) == .control
    }

    override func selectNextKeyView(_ sender: Any?) {
        if #unavailable(macOS 15), let event = NSApp.currentEvent,
           Self.togglesKeyboardNavigation(event), firstResponder is NSPopUpButton {
            makeFirstResponder(nil)
            return
        }
        super.selectNextKeyView(sender)
    }
}
