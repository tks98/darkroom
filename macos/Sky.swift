import SwiftUI
import UniformTypeIdentifiers

struct SkyMap: Decodable {
    struct Object: Decodable, Identifiable {
        let id, name, kind: String
        let x,y: CGFloat
        let mag: Double?
        var star: Bool { kind == "Star" }
    }
    struct Segment: Decodable {
        let kind:String
        let points:[[CGFloat]]
    }
    let width,height: Int
    let scale: Double
    let checked,matched: Int
    let recovered: Int?
    let constellation:String
    let lines:[Segment]
    let objects:[Object]
    var size: CGSize { CGSize(width:width,height:height) }

    static func load(_ item:Session,download:Bool,handle:OperationHandle) throws -> SkyMap {
        let process = Process(), pipe = Pipe()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("darkroom-cli")
        let crop = ["cropX","cropY","cropW","cropH"].map { String(Int(item.values[$0,default:0])) }
        process.arguments = ["sky","--work",item.id.path,"--crop"] + crop + (download ? ["--download"] : [])
        process.standardOutput = pipe
        process.standardError = pipe
        try process.run()
        handle.attach(process)
        let bytes = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            let message = String(decoding:bytes.prefix(420),as:UTF8.self)
                .replacingOccurrences(of:"darkroom: error: ",with:"")
            throw NSError(domain:"Sky",code:message.contains("Sky catalogue required") ? 13 : 1,
                          userInfo:[NSLocalizedDescriptionKey:message])
        }
        return try JSONDecoder().decode(SkyMap.self,from:bytes)
    }
}

// Draw the same geometry for the interactive view and the full visible export.
struct SkyPlate: View {
    let map:SkyMap
    let image:NSImage
    let objects:[SkyMap.Object]
    let lines:Bool
    let selected:String?
    let zoom:CGFloat
    let unit:CGFloat
    let pick:(String)->Void
    struct Tag: Identifiable {
        let id:String
        let point:CGPoint
        let box:CGRect
        let colour:Color
    }

    func labels(_ ratio:CGFloat,_ origin:CGPoint,_ frame:CGRect) -> [Tag] {
        var tags = [Tag]()
        let ordered = objects.filter { $0.id == selected } + objects.filter { $0.id != selected }
        for obj in ordered {
            let p = CGPoint(x:origin.x+obj.x*ratio,y:origin.y+obj.y*ratio)
            guard frame.contains(p) else { continue }
            let width = CGFloat(obj.id.count*7+16)*unit
            let height = 19*unit
            let inset = frame.insetBy(dx:2*unit,dy:2*unit)
            for offset in [(1,-1),(-1,-1),(1,1),(-1,1)] {
                let rect = CGRect(x:p.x+(offset.0>0 ? 10*unit : -10*unit-width),
                                  y:p.y+(offset.1>0 ? 6*unit : -6*unit-height),width:width,height:height)
                if inset.contains(rect) && !tags.contains(where:{ $0.box.insetBy(dx:-3*unit,dy:-3*unit).intersects(rect) }) {
                    tags.append(Tag(id:obj.id,point:p,box:rect,colour:obj.id == selected ? .yellow : obj.star ? .mint : .cyan))
                    break
                }
            }
        }
        return tags
    }

    var body: some View {
        GeometryReader { g in
            let size = g.size
            let ratio = min(size.width/map.size.width,size.height/map.size.height)*zoom
            let w = map.size.width*ratio, h = map.size.height*ratio
            let focus = objects.first { $0.id == selected }
            let x = min(0,max(size.width-w,size.width/2-(focus?.x ?? map.size.width/2)*ratio))
            let y = min(0,max(size.height-h,size.height/2-(focus?.y ?? map.size.height/2)*ratio))
            let origin = CGPoint(x:w<=size.width ? (size.width-w)/2 : x,y:h<=size.height ? (size.height-h)/2 : y)
            let frame = CGRect(origin:origin,size:CGSize(width:w,height:h)).intersection(CGRect(origin:.zero,size:size))
            let tags = labels(ratio,origin,frame)
            ZStack(alignment:.topLeading) {
                Color.black
                Image(nsImage:image).resizable().frame(width:w,height:h).position(x:origin.x+w/2,y:origin.y+h/2)
                if lines {
                    ForEach(map.lines.indices,id:\.self) { index in
                        let segment = map.lines[index]
                        let boundary = segment.kind == "boundary"
                        Path { path in
                            for (i,p) in segment.points.enumerated() {
                                let point = CGPoint(x:origin.x+p[0]*ratio,y:origin.y+p[1]*ratio)
                                if i == 0 {path.move(to:point)} else {path.addLine(to:point)}
                            }
                        }.stroke(.white.opacity(0.65),style:StrokeStyle(lineWidth:unit,dash:boundary ? [4*unit,4*unit] : []))
                    }
                }
                ForEach(tags) { tag in
                    Path { path in
                        path.move(to:tag.point)
                        path.addLine(to:CGPoint(x:tag.box.midX,y:tag.box.midY))
                    }.stroke(tag.colour.opacity(0.75),lineWidth:unit)
                    Circle().stroke(tag.colour,lineWidth:unit).frame(width:10*unit,height:10*unit).position(tag.point)
                    Text(tag.id).font(.system(size:11*unit,weight:.semibold,design:.monospaced))
                        .foregroundStyle(tag.colour).frame(width:tag.box.width,height:tag.box.height)
                        .background(.black.opacity(0.8),in:RoundedRectangle(cornerRadius:4*unit))
                        .contentShape(Rectangle()).onTapGesture { pick(tag.id) }
                        .position(x:tag.box.midX,y:tag.box.midY)
                }
            }.frame(width:size.width,height:size.height).clipped()
        }
    }

    @MainActor func renderedTIFF() throws -> Data {
        let renderer = ImageRenderer(content:self.frame(width:map.size.width,height:map.size.height))
        renderer.scale = 1
        renderer.isOpaque = true
        guard let cg = renderer.cgImage,
              let bitmap = NSBitmapImageRep(bitmapDataPlanes:nil,pixelsWide:map.width,pixelsHigh:map.height,
                  bitsPerSample:8,samplesPerPixel:3,hasAlpha:false,isPlanar:false,colorSpaceName:.deviceRGB,
                  bytesPerRow:0,bitsPerPixel:24),
              let rgb = bitmap.bitmapData,
              let context = CGContext(data:nil,width:map.width,height:map.height,bitsPerComponent:8,
                  bytesPerRow:0,space:CGColorSpaceCreateDeviceRGB(),
                  bitmapInfo:CGImageAlphaInfo.noneSkipLast.rawValue),
              let pixels = context.data else { throw CocoaError(.fileWriteUnknown) }
        // Quartz renders RGBX. The engine reads packed RGB TIFF.
        context.draw(cg,in:CGRect(origin:.zero,size:map.size))
        for y in 0..<map.height {
            let src = pixels.advanced(by:y*context.bytesPerRow).assumingMemoryBound(to:UInt8.self)
            let dst = rgb.advanced(by:y*bitmap.bytesPerRow)
            for x in 0..<map.width {
                dst[3*x] = src[4*x]
                dst[3*x+1] = src[4*x+1]
                dst[3*x+2] = src[4*x+2]
            }
        }
        guard let tiff = bitmap.tiffRepresentation else { throw CocoaError(.fileWriteUnknown) }
        return tiff
    }
}

struct SkySheet: View {
    @ObservedObject var library:Library
    let item:Session
    let image:NSImage
    @State private var map:SkyMap?
    @State private var operation:OperationHandle?
    @State private var message:String?
    @State private var install=false
    @State private var selected:String?
    @State private var stars=false
    @State private var deep=true
    @State private var lines=true
    @State private var zoom:CGFloat=1
    @State private var exporting=false

    var body: some View {
        VStack(spacing:12) {
            HStack {
                Label("Explore the sky",systemImage:"sparkles").font(.title2.bold())
                Spacer()
                if let map {
                    Text(map.constellation).font(.headline)
                    Text(String(format:"%.2f° × %.2f°",Double(map.width)*map.scale/3600,Double(map.height)*map.scale/3600))
                        .foregroundStyle(.secondary)
                }
            }
            if let map {
                content(map)
            } else {
                Spacer()
                if operation != nil {
                    ProgressView(install ? "Verifying catalogue…" : "Checking star positions…")
                } else if install {
                    Text("Add the sky catalogue").font(.title2.bold())
                    Text("Download 9 MB of object and constellation data from D3-Celestial on GitHub. Darkroom verifies the files and keeps them on this Mac. Your photo and pointing stay local.")
                        .fixedSize(horizontal:false,vertical:true).frame(width:416)
                    Button("Download catalogue") { load(true) }.keyboardShortcut(.defaultAction)
                }
                Spacer()
            }
            if let message { Text(message).foregroundStyle(.orange).lineLimit(3).help(message) }
            HStack {
                if let map {
                    Text("\(map.matched) of \(map.checked) catalogue stars confirmed" +
                         (map.recovered.map { "  ·  Re-solved with \($0) Gaia stars" } ?? ""))
                    Spacer()
                    Button(exporting ? "Exporting…" : "Export annotated JPEG…") { save(map) }
                        .keyboardShortcut("e",modifiers:[]).disabled(exporting || (visible(map).isEmpty && (!lines || map.lines.isEmpty)))
                } else { Spacer() }
                Button("Done") { operation?.cancel(); library.exploring = false }.keyboardShortcut(.cancelAction).disabled(exporting)
            }
        }.padding(18).frame(width:880,height:464)
        .onAppear { load(false) }.onDisappear { operation?.cancel() }
    }

    func visible(_ map:SkyMap)->[SkyMap.Object] { map.objects.filter { $0.star ? stars : deep } }

    @ViewBuilder func content(_ map:SkyMap)->some View {
        let objects = visible(map)
        HStack(spacing:16) {
            SkyPlate(map:map,image:image,objects:objects,lines:lines,selected:selected,zoom:zoom,unit:1) { selected=$0; zoom=3 }
                .clipShape(RoundedRectangle(cornerRadius:8))
            VStack(alignment:.leading,spacing:8) {
                HStack {
                    Toggle("Deep sky",isOn:$deep).keyboardShortcut("d",modifiers:[])
                    Toggle("Stars",isOn:$stars).keyboardShortcut("s",modifiers:[])
                }
                Toggle("Constellation lines",isOn:$lines).disabled(map.lines.isEmpty)
                if map.lines.isEmpty { Text("No constellation segment crosses this field.").font(.caption).foregroundStyle(.secondary) }
                Picker("Zoom",selection:$zoom) {
                    Text("Fit").tag(CGFloat(1))
                    Text("3×").tag(CGFloat(3))
                    Text("6×").tag(CGFloat(6))
                }.pickerStyle(.segmented).labelsHidden()
                Divider()
                ScrollView {
                    LazyVStack(alignment:.leading,spacing:4) {
                        ForEach(objects) { obj in
                            Button { selected=obj.id; zoom=3 } label: {
                                VStack(alignment:.leading,spacing:3) {
                                    Text(obj.id == obj.name ? obj.id : obj.id+"  ·  "+obj.name).bold()
                                    Text(obj.kind+(obj.mag.map { String(format:"  ·  mag %.1f",$0) } ?? "")).foregroundStyle(.secondary)
                                }.frame(maxWidth:.infinity,alignment:.leading).padding(7)
                                    .background(selected == obj.id ? Color.blue.opacity(0.3) : .clear,in:RoundedRectangle(cornerRadius:7))
                            }.buttonStyle(.plain)
                        }
                    }
                }
                Text("Catalogue positions may include faint objects you can’t see.").font(.caption).foregroundStyle(.secondary)
            }.frame(width:244)
        }
    }

    func load(_ download:Bool) {
        let handle=OperationHandle()
        operation=handle
        message=nil
        library.previewQueue.async {
            let result=Result { try SkyMap.load(item,download:download,handle:handle) }
            DispatchQueue.main.async {
                guard !handle.cancelled else { return }
                operation=nil
                do {
                    let m=try result.get()
                    guard m.size == image.size else { throw CocoaError(.fileReadCorruptFile) }
                    map=m
                    stars = !m.objects.contains { !$0.star }
                } catch {
                    install = (error as NSError).code == 13 || (download && error.localizedDescription.contains("download"))
                    if !install || download { message=error.localizedDescription }
                }
            }
        }
    }

    @MainActor func save(_ map:SkyMap) {
        let panel=NSSavePanel()
        panel.title="Export annotated JPEG"
        panel.message="Save the entire edited frame with visible layers. Labels can reveal the target."
        panel.allowedContentTypes=[.jpeg]
        panel.nameFieldStringValue="Darkroom-sky.jpg"
        panel.directoryURL=try? ExportDestination(library).suggested(in:FileManager.default.urls(for:.picturesDirectory,in:.userDomainMask)[0],name:"Sky",jpeg:true).deletingLastPathComponent()
        guard panel.runModal() == .OK, let url=panel.url else {return}
        do {
            try ExportDestination(library).check(url.deletingLastPathComponent())
            guard !FileManager.default.fileExists(atPath:url.path) else { throw CocoaError(.fileWriteFileExists) }
            let unit=max(0.5,min(map.size.width,map.size.height)/520)
            let tiff=try SkyPlate(map:map,image:image,objects:visible(map),lines:lines,selected:selected,zoom:1,unit:unit,pick:{_ in}).renderedTIFF()
            exporting=true
            message=nil
            library.previewQueue.async {
                let result=Result { try Engine.jpeg(tiff).write(to:url,options:.withoutOverwriting) }
                DispatchQueue.main.async {
                    exporting=false
                    do {try result.get(); NSWorkspace.shared.activateFileViewerSelecting([url])}
                    catch {message=error.localizedDescription}
                }
            }
        } catch {message=error.localizedDescription}
    }
}
