import SwiftUI

let curveChannels = ["RGB","Red","Green","Blue"]
let toneDefaults: Settings = Dictionary(uniqueKeysWithValues:
    (curveChannels.flatMap { channel in (1...3).map { "curve\(channel)\($0)" } } +
    ["levelBlack","levelWhite","maskMode","maskX","maskY","maskRX","maskRY","maskFeather"]).map { ($0,0.0) })

func validLocal(_ key:String, _ value:Double) -> Bool {
    switch key {
    case "maskMode": return [-1,0,1].contains(value)
    case "maskRX","maskRY","levelBlack","levelWhite": return (0...1).contains(value)
    default: return (-1...1).contains(value)
    }
}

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

struct DrawEllipse: View {
    let image:NSImage
    let commit:(CGRect)->Void
    @State private var box = CGRect.zero
    var body: some View {
        Image(nsImage:image).resizable().scaledToFit()
            .overlay {
                GeometryReader { g in
                    Ellipse().stroke(.cyan,style:StrokeStyle(lineWidth:2,dash:[4,3]))
                        .frame(width:box.width,height:box.height).position(x:box.midX,y:box.midY)
                    Color.clear.contentShape(Rectangle()).gesture(DragGesture(minimumDistance:1)
                        .onChanged { drag in
                            let a=drag.startLocation,b=drag.location
                            box=CGRect(x:a.x,y:a.y,width:b.x-a.x,height:b.y-a.y).standardized
                                .intersection(CGRect(origin:.zero,size:g.size))
                        }.onEnded { _ in
                            guard box.width>3, box.height>3 else {return}
                            commit(box.applying(CGAffineTransform(scaleX:1/g.size.width,y:1/g.size.height)))
                        })
                }
            }.frame(maxWidth:.infinity,maxHeight:.infinity).background(.black)
    }
}

struct Curves: View {
    let histogram:NSImage
    @Binding var values:Settings
    @Binding var drawing:Bool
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
        VStack(spacing:8) {
            Picker("Channel",selection:$channel) {
                ForEach(curveChannels,id:\.self) { Text($0).tag($0) }
            }.labelsHidden().pickerStyle(.segmented)
            graph
            HStack {
                Text("Point \(point*25)%")
                Button("−") { change(key,max(-1,values[key,default:0]-0.1)) }.keyboardShortcut("-",modifiers:[])
                Text(String(format:"%+.1f",12*values[key,default:0])).monospacedDigit()
                Button("+") { change(key,min(1,values[key,default:0]+0.1)) }.keyboardShortcut("=",modifiers:[])
                Spacer()
                Button("Reset channel") {
                    for i in 1...3 {values["curve\(channel)\(i)"]=0}
                    mask=false; render()
                }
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
                Button(drawing ? "Stop drawing" : "Draw ellipse") { drawing.toggle() }.keyboardShortcut("d",modifiers:[])
                Button("Invert") { change("maskMode",-mode) }.disabled(mode==0)
                    .keyboardShortcut("i",modifiers:[])
                Toggle("Show mask",isOn:Binding(get:{mask},set:{mask=$0; drawing=false;render()}))
                    .disabled(mode==0).keyboardShortcut("m",modifiers:[])
            }.controlSize(.small)
            HStack {
                Text("Feather")
                Slider(value:Binding(get:{values["maskFeather",default:0]},set:{change("maskFeather",$0)}),in:-1...1)
                    .disabled(mode==0)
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
                .accessibilityLabel(title+" point").help("Moving the endpoints inward can clip faint detail or bright stars.")
            Text(String(format:"%.1f%%",name=="levelBlack" ? v*49 : 100-v*49))
                .monospacedDigit().frame(width:60,alignment:.trailing)
        }.controlSize(.small)
    }
}
