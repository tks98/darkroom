// Draw at 2x and set the TIFF's logical size for Retina and standard displays.
import AppKit

let size = NSSize(width:640,height:390)
let bitmap = NSBitmapImageRep(bitmapDataPlanes:nil,pixelsWide:1280,pixelsHigh:780,bitsPerSample:8,
    samplesPerPixel:4,hasAlpha:true,isPlanar:false,colorSpaceName:.deviceRGB,bytesPerRow:0,bitsPerPixel:0)!
bitmap.size = size
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep:bitmap)!
let rect = NSRect(origin:.zero,size:size)
NSGradient(starting:NSColor(srgbRed:0.06,green:0.09,blue:0.19,alpha:1),
           ending:NSColor(srgbRed:0.19,green:0.14,blue:0.32,alpha:1))!.draw(in:rect,angle:30)
for i in 0..<140 {
    let r = CGFloat(i % 4 + 1) / 3
    NSColor.white.withAlphaComponent(0.12 + r * 0.2).setFill()
    NSBezierPath(ovalIn:NSRect(x:CGFloat(i * 137 % 640),y:CGFloat(i * i * 17 % 391),width:r,height:r)).fill()
}
func line(_ text:String, _ y:CGFloat, _ weight:NSFont.Weight, _ points:CGFloat) {
    let attrs: [NSAttributedString.Key:Any] = [.foregroundColor:NSColor.white,
        .font:NSFont.systemFont(ofSize:points,weight:weight)]
    let width = text.size(withAttributes:attrs).width
    text.draw(at:NSPoint(x:(size.width-width)/2,y:y),withAttributes:attrs)
}
line("Install Darkroom",324,.bold,28)
line("Drag Darkroom Alpha to Applications",294,.medium,16)
// Finder draws black item names over custom backgrounds, even in Dark Mode.
NSColor(srgbRed:0.90,green:0.94,blue:0.99,alpha:1).setFill()
NSRect(x:0,y:-40,width:640,height:306).fill()
let arrow = NSBezierPath()
arrow.move(to:NSPoint(x:269,y:206))
arrow.line(to:NSPoint(x:371,y:206))
arrow.move(to:NSPoint(x:355,y:222))
arrow.line(to:NSPoint(x:371,y:206))
arrow.line(to:NSPoint(x:355,y:190))
arrow.lineWidth = 4
arrow.lineCapStyle = .round
arrow.lineJoinStyle = .round
NSColor(srgbRed:0.13,green:0.36,blue:0.67,alpha:1).setStroke()
arrow.stroke()
try bitmap.tiffRepresentation!.write(to:URL(fileURLWithPath:CommandLine.arguments[1]))
