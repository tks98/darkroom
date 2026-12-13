// Render each size directly. No photographs or external assets are bundled.
import AppKit

let folder = URL(fileURLWithPath:CommandLine.arguments[1])
let rgb = CGColorSpaceCreateDeviceRGB()
func color(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor {
    CGColor(colorSpace:rgb, components:[r,g,b,a])!
}

func render(_ pixels: Int) -> Data {
    let context = CGContext(data:nil,width:pixels,height:pixels,bitsPerComponent:8,bytesPerRow:0,
                            space:rgb,bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue)!
    context.scaleBy(x:CGFloat(pixels)/1024,y:CGFloat(pixels)/1024)
    let tile = CGPath(roundedRect:CGRect(x:100,y:100,width:824,height:824),cornerWidth:184,cornerHeight:184,transform:nil)
    context.saveGState()
    context.setShadow(offset:CGSize(width:0,height:-16),blur:24,color:color(0,0,0,0.35))
    context.addPath(tile)
    context.fillPath()
    context.restoreGState()
    context.addPath(tile)
    context.clip()
    let sky = CGGradient(colorsSpace:rgb,colors:[color(0.14,0.24,0.47),color(0.035,0.06,0.16),color(0.22,0.13,0.39)] as CFArray,locations:nil)!
    context.drawLinearGradient(sky,start:CGPoint(x:200,y:900),end:CGPoint(x:790,y:100),options:[])
    func star(_ x: Double,_ y: Double,_ radius: Double) {
        context.setFillColor(color(1,0.99,0.95))
        context.move(to:CGPoint(x:x,y:y+radius))
        for (dx,dy) in [(0.75,0.0),(0.0,-1.0),(-0.75,0.0),(0.0,1.0)] {
            context.addQuadCurve(to:CGPoint(x:x+radius*dx,y:y+radius*dy),control:CGPoint(x:x,y:y))
        }
        context.fillPath()
    }
    if pixels >= 64 {
        star(698,775,45)
        star(316,247,28)
        star(786,692,15)
        star(218,638,16)
    }
    context.translateBy(x:512,y:512)
    context.rotate(by:-0.62)
    let orbit = CGGradient(colorsSpace:rgb,colors:[color(0.43,0.94,1),color(0.48,0.61,1),color(0.97,0.61,0.92)] as CFArray,locations:nil)!
    context.setLineCap(.round)
    for side in [1.0,-1.0] {
        context.saveGState()
        context.scaleBy(x:side,y:side)
        context.move(to:CGPoint(x:-235,y:-170))
        context.addCurve(to:CGPoint(x:352,y:0),control1:CGPoint(x:45,y:-262),control2:CGPoint(x:352,y:-131))
        context.addCurve(to:CGPoint(x:169,y:109),control1:CGPoint(x:352,y:54),control2:CGPoint(x:275,y:100))
        context.setLineWidth(pixels <= 32 ? 68 : 54)
        context.replacePathWithStrokedPath()
        context.clip()
        context.drawLinearGradient(orbit,start:CGPoint(x:-220,y:0),end:CGPoint(x:330,y:0),
                                   options:[.drawsBeforeStartLocation,.drawsAfterEndLocation])
        context.restoreGState()
    }
    context.rotate(by:0.62)
    let glow = CGGradient(colorsSpace:rgb,colors:[color(1,0.85,0.7,0.65),color(0.7,0.58,1,0)] as CFArray,locations:nil)!
    context.drawRadialGradient(glow,startCenter:.zero,startRadius:0,endCenter:.zero,endRadius:185,options:[])
    star(0,0,pixels <= 32 ? 173 : 154)
    return NSBitmapImageRep(cgImage:context.makeImage()!).representation(using:.png,properties:[:])!
}
for points in [16,32,128,256,512] {
    for scale in 1...2 {
        let suffix = scale == 1 ? "" : "@2x"
        try render(points*scale).write(to:folder.appendingPathComponent("icon_\(points)x\(points)\(suffix).png"))
    }
}
