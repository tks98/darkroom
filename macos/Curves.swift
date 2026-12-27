import SwiftUI

let curveChannels = ["RGB","Red","Green","Blue"]
// The drawing rectangle is normalized to the visible image, excluding bars.
func ellipseSettings(_ rect:CGRect, item:Session) -> Settings {
    let full = item.image.size
    let v = item.values
    let w = v["cropW",default:0] > 0 ? v["cropW"]! : full.width
    let h = v["cropH",default:0] > 0 ? v["cropH"]! : full.height
    let x = v["cropX",default:0] + rect.midX*w
    let y = v["cropY",default:0] + rect.midY*h
    return ["maskX":2*x/full.width-1,"maskY":2*y/full.height-1,
            "maskRX":rect.width*w/(2*full.width),"maskRY":rect.height*h/(2*full.height)]
}

// Keep the draft in visible-image coordinates. Moving its outline does not
// start any full-resolution renders. Commit through the same crop transform
// as a pointer drag so an edit stays anchored to the original photograph.
struct EllipseDraft {
    var x = 0.5, y = 0.5, width = 0.5, height = 0.5
    var rect: CGRect { CGRect(x:x-width/2, y:y-height/2, width:width, height:height) }

    init() {}

    init(item: Session, values: Settings) {
        let full = item.image.size
        let crop = Framing(full, item.values).box
        let rx = values["maskRX",default:0], ry = values["maskRY",default:0]
        guard rx > 0, ry > 0 else { return }
        let cx = (values["maskX",default:0]+1)*full.width/2
        let cy = (values["maskY",default:0]+1)*full.height/2
        // A previous mask may extend beyond a new crop. Drawing a new
        // ellipse starts in view and leaves that original untouched on Cancel.
        let w = 2*rx*full.width/crop.width, h = 2*ry*full.height/crop.height
        let u = (cx-crop.minX)/crop.width, v = (cy-crop.minY)/crop.height
        guard u-w/2 >= -1e-10, u+w/2 <= 1+1e-10,
              v-h/2 >= -1e-10, v+h/2 <= 1+1e-10 else { return }
        width = min(w,1); height = min(h,1)
        x = u; y = v
        constrain()
    }

    private mutating func constrain() {
        x = min(1-width/2,max(width/2,x))
        y = min(1-height/2,max(height/2,y))
    }

    mutating func set(_ field: WritableKeyPath<Self,Double>, _ value: Double) {
        let minimum = field == \.width || field == \.height ? 0.01 : 0
        self[keyPath:field] = min(1,max(minimum,value))
        constrain()
    }

    mutating func nudge(_ key: KeyEquivalent, resize: Bool) {
        let horizontal = key == .leftArrow || key == .rightArrow
        let field: WritableKeyPath<Self,Double> = horizontal
            ? (resize ? \.width : \.x) : (resize ? \.height : \.y)
        let delta = key == .leftArrow || key == .upArrow ? -0.01 : 0.01
        set(field, self[keyPath:field] + delta)
    }
}

struct DrawEllipse: View {
    let image: NSImage
    @Binding var draft: EllipseDraft
    let commit: (CGRect) -> Void
    @GestureState private var dragBox: CGRect?
    @FocusState private var focused: Bool

    var body: some View {
        Image(nsImage:image).resizable().scaledToFit()
            .overlay {
                GeometryReader { g in
                    let box = dragBox ?? draft.rect.applying(
                        CGAffineTransform(scaleX:g.size.width,y:g.size.height))
                    Ellipse().strokeBorder(.cyan,style:StrokeStyle(lineWidth:2,dash:[4,3]))
                        .frame(width:box.width,height:box.height).position(x:box.midX,y:box.midY)
                    Color.clear.contentShape(Rectangle()).gesture(DragGesture(minimumDistance:1)
                        .updating($dragBox) { drag, box, _ in
                            box = dragged(drag, in:g.size)
                        }.onEnded { drag in
                            let rect = dragged(drag, in:g.size)
                            guard rect.width > 3, rect.height > 3 else { return }
                            commit(rect.applying(CGAffineTransform(scaleX:1/g.size.width,y:1/g.size.height)))
                        })
                }
            }.frame(maxWidth:.infinity,maxHeight:.infinity).background(.black)
            .focusable().focused($focused).onAppear { focused = true }
            .onKeyPress(keys:[.leftArrow,.rightArrow,.upArrow,.downArrow]) { press in
                guard press.modifiers.isDisjoint(with:[.command,.control,.option]) else { return .ignored }
                draft.nudge(press.key,resize:press.modifiers.contains(.shift))
                return .handled
            }
            .accessibilityElement(children:.ignore)
            .accessibilityLabel("Ellipse on photograph")
            .accessibilityValue(String(format:"Centre %.0f%% across, %.0f%% down, width %.0f%%, height %.0f%%",
                                       draft.x*100,draft.y*100,draft.width*100,draft.height*100))
            .accessibilityHint("Arrow keys move the ellipse. Shift and arrow keys resize it.")
    }

    private func dragged(_ drag: DragGesture.Value, in size: CGSize) -> CGRect {
        let a = drag.startLocation, b = drag.location
        return CGRect(x:a.x,y:a.y,width:b.x-a.x,height:b.y-a.y).standardized
            .intersection(CGRect(origin:.zero,size:size))
    }
}

private struct EllipseControls: View {
    @Binding var draft: EllipseDraft

    var body: some View {
        VStack(alignment:.leading,spacing:10) {
            Text("Position and size").font(.headline)
            Text("Use the arrow keys on the photo to move the ellipse. Hold Shift to resize it.")
                .foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
            adjustment("Centre from left", \.x)
            adjustment("Centre from top", \.y)
            adjustment("Width", \.width)
            adjustment("Height", \.height)
            Button("Centre ellipse") { draft.x = 0.5; draft.y = 0.5 }
        }.frame(width:305)
    }

    private func adjustment(_ title: String, _ field: WritableKeyPath<EllipseDraft,Double>) -> some View {
        let inset = field == \.x ? draft.width/2 : field == \.y ? draft.height/2 : 0
        let range = inset > 0 && inset < 0.5 ? inset...(1-inset) : 0...1
        let value = String(format:"%.1f%%",draft[keyPath:field]*100)
        return VStack(spacing:2) {
            HStack { Text(title); Spacer(); Text(value).monospacedDigit() }
                .accessibilityHidden(true)
            Slider(value:Binding(get:{draft[keyPath:field]},set:{draft.set(field,$0)}),
                   in:range, step:min(0.01,range.upperBound-range.lowerBound))
                .disabled(inset == 0.5)
                .accessibilityLabel("Ellipse \(title.lowercased())")
                .accessibilityValue(value)
        }
    }
}

struct Curves: View {
    let histogram:NSImage
    @Binding var values:Settings
    @Binding var drawing:Bool
    @Binding var ellipse:EllipseDraft
    @Binding var mask:Bool
    let render:()->Void
    @State private var channel = "RGB"
    @State private var point = 2
    @State private var handle:Int?
    private var key:String { "curve\(channel)\(point)" }
    private var mode:Double { values["maskMode",default:0] }
    private var tint:Color {
        switch channel { case "Red":return .red; case "Green":return .green; case "Blue":return .blue; default:return .white }
    }

    private func change(_ name:String,_ value:Double) {
        let next = (value*1000).rounded()/1000
        guard values[name] != next else {return}
        values[name]=next
        if name != "maskFeather" {mask=false}
        drawing=false
        render()
    }

    private func offset(_ i: Int) -> String {
        String(format:"%+.1f%%",12*values["curve\(channel)\(i)",default:0])
    }

    private func position(_ i:Int,_ size:CGSize)->CGPoint {
        let x=Double(i)/4
        let y=x+0.12*values["curve\(channel)\(i)",default:0]
        return CGPoint(x:x*size.width,y:(1-y)*size.height)
    }

    private var graph:some View {
        GeometryReader { g in
            let size=g.size
            let black=values["levelBlack",default:0]*0.49
            let white=1-values["levelWhite",default:0]*0.49
            ZStack(alignment:.topLeading) {
                Histogram(image:histogram).equatable()
                Canvas { ctx,s in
                    var line=Path()
                    line.move(to:position(0,s))
                    for i in 1...4 {line.addLine(to:position(i,s))}
                    ctx.stroke(line,with:.color(tint),lineWidth:2)
                    for i in 1...3 {
                        let p=position(i,s)
                        let circle=Path(ellipseIn:CGRect(x:p.x-5,y:p.y-5,width:10,height:10))
                        ctx.fill(circle,with:.color(i==point ? .orange : tint))
                    }
                    for x in [black,white] {
                        var marker=Path()
                        marker.move(to:CGPoint(x:x*s.width,y:0))
                        marker.addLine(to:CGPoint(x:x*s.width,y:s.height))
                        ctx.stroke(marker,with:.color(.orange),style:StrokeStyle(lineWidth:2,dash:[4,3]))
                    }
                }
            }.contentShape(Rectangle()).gesture(DragGesture(minimumDistance:0).onChanged { drag in
                let x=drag.location.x/size.width
                if handle == nil {
                    let index=min(3,max(1,Int((4*x).rounded())))
                    let left=abs(x-black),right=abs(x-white)
                    handle=min(left,right)<0.04 ? (left<right ? 0 : 4) : index
                }
                switch handle {
                case 0: change("levelBlack",min(1,max(0,x/0.49)))
                case 4: change("levelWhite",min(1,max(0,(1-x)/0.49)))
                default:
                    point=handle ?? 2
                    let offset=1-drag.location.y/size.height-Double(point)/4
                    change(key,min(1,max(-1,offset/0.12)))
                }
            }.onEnded { _ in handle=nil })
        }.frame(height:112)
    }

    var body:some View {
        if drawing {
            EllipseControls(draft:$ellipse)
        } else {
            adjustments
        }
    }

    private var adjustments:some View {
        VStack(spacing:8) {
            HStack(spacing:6) {
                Picker("Curve channel",selection:$channel) {
                    ForEach(curveChannels,id:\.self) { Text($0).tag($0) }
                }.labelsHidden().pickerStyle(.segmented)
                Button("Reset channel") {
                    for i in 1...3 {values["curve\(channel)\(i)"]=0}
                    mask=false; render()
                }
            }.controlSize(.small)
            graph.accessibilityHidden(true)
            HStack(spacing:5) {
                ForEach(1...3,id:\.self) { i in
                    Button("\(i*25)%") { point = i }
                        .buttonStyle(.borderedProminent)
                        .tint(point == i ? Color.accentColor : Color.gray.opacity(0.4))
                        .keyboardShortcut(KeyEquivalent(Character(String(i))),modifiers:.command)
                        .accessibilityLabel("\(channel) curve, \(i*25) percent input")
                        .accessibilityValue(offset(i))
                        .accessibilityAddTraits(point == i ? .isSelected : [])
                }
                Spacer(minLength:0)
                Button("−") { change(key,max(-1,values[key,default:0]-0.1)) }.keyboardShortcut("-",modifiers:[])
                    .accessibilityLabel("Lower \(channel) \(point*25) percent point").accessibilityValue(offset(point))
                Text(offset(point)).monospacedDigit().frame(width:48).accessibilityHidden(true)
                Button("+") { change(key,min(1,values[key,default:0]+0.1)) }.keyboardShortcut("=",modifiers:[])
                    .accessibilityLabel("Raise \(channel) \(point*25) percent point").accessibilityValue(offset(point))
            }.controlSize(.small)
            level("Black","levelBlack")
            level("White","levelWhite")
            Divider()
            HStack {
                maskChoice("Global",0,"0")
                maskChoice("Inside",1,"1")
                maskChoice("Outside",-1,"2")
            }
            HStack {
                Button("Draw ellipse") { drawing=true }.keyboardShortcut("d",modifiers:[])
                Button("Invert") { change("maskMode",-mode) }.disabled(mode==0)
                    .keyboardShortcut("i",modifiers:[])
                Toggle("Show mask",isOn:Binding(get:{mask},set:{mask=$0; drawing=false;render()}))
                    .disabled(mode==0).keyboardShortcut("m",modifiers:[])
            }.controlSize(.small)
            HStack {
                Text("Feather")
                Slider(value:Binding(get:{values["maskFeather",default:0]},set:{change("maskFeather",$0)}),in:-1...1)
                    .disabled(mode==0).accessibilityLabel("Mask feather")
                Button("Reset all") {
                    values.merge(toneDefaults) { _,v in v }
                    mask=false; drawing=false; render()
                }.controlSize(.small)
            }
        }.frame(width:305)
    }

    private func maskChoice(_ label:String,_ value:Double,_ shortcut:KeyEquivalent)->some View {
        Button { change("maskMode",value) } label: { Text(label).frame(maxWidth:.infinity) }
            .buttonStyle(.borderedProminent).tint(mode==value ? Color.accentColor : Color.gray.opacity(0.4))
            .keyboardShortcut(shortcut,modifiers:[])
    }

    private func level(_ title:String,_ name:String)->some View {
        let v=values[name,default:0]
        return HStack {
            Text(title).frame(width:40,alignment:.leading)
            Slider(value:Binding(get:{name=="levelBlack" ? v : 1-v},
                                  set:{change(name,name=="levelBlack" ? $0 : 1-$0)}),in:0...1)
                .accessibilityLabel(title+" point")
                .accessibilityValue(String(format:"%.1f%%",name=="levelBlack" ? v*49 : 100-v*49))
                .help("Moving the endpoints inward can clip faint detail or bright stars.")
            Text(String(format:"%.1f%%",name=="levelBlack" ? v*49 : 100-v*49))
                .monospacedDigit().frame(width:60,alignment:.trailing)
        }.controlSize(.small)
    }
}
