import SwiftUI

// The origin is the centre of the viewport. Zoom is in physical display pixels
// per image pixel. Zero and -1 follow the viewport (Fit and Fill).
struct CanvasPosition: Equatable {
    var zoom = 0.0
    var offset = CGSize.zero

    static func bounded(_ p: CGSize, image: CGSize, viewport: CGSize, ratio: CGFloat) -> CGSize {
        let dx = max(0,(image.width * ratio - viewport.width)/2)
        let dy = max(0,(image.height * ratio - viewport.height)/2)
        return CGSize(width:min(dx,max(-dx,p.width)),height:min(dy,max(-dy,p.height)))
    }

    mutating func magnify(_ factor: Double, at point: CGPoint, image: CGSize, viewport: CGSize, scale: CGFloat) {
        guard viewport.width > 0, viewport.height > 0, factor.isFinite else { return }
        let fit = min(viewport.width/image.width,viewport.height/image.height)
        let fill = max(viewport.width/image.width,viewport.height/image.height)
        let old = zoom == 0 ? fit : zoom < 0 ? fill : zoom/scale
        let next = min(max(8,fit*scale),max(min(fit*scale,0.1),old*scale*factor))
        let anchor = CGSize(width:point.x-viewport.width/2,height:point.y-viewport.height/2)
        let p = Self.bounded(offset,image:image,viewport:viewport,ratio:old)
        let change = next / (scale * old)
        let moved = CGSize(width:anchor.width+(p.width-anchor.width)*change,
                           height:anchor.height+(p.height-anchor.height)*change)
        offset = Self.bounded(moved,image:image,viewport:viewport,ratio:next/scale)
        zoom = next
    }
}

struct CanvasInput: NSViewRepresentable {
    @Binding var position: CanvasPosition
    let image: CGSize
    let scale: CGFloat

    final class Surface: NSView {
        var input: CanvasInput?
        override var isFlipped: Bool { true }
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
        override func resetCursorRects() { addCursorRect(bounds,cursor:.openHand) }
        func magnify(_ factor: Double, at point: CGPoint) {
            guard let input else { return }
            input.position.magnify(factor,at:point,image:input.image,viewport:bounds.size,scale:input.scale)
        }
        func pan(_ dx: CGFloat, _ dy: CGFloat) {
            guard let input else { return }
            let p = input.position
            let fill = max(bounds.width/input.image.width,bounds.height/input.image.height)
            guard p.zoom != 0 else { return }
            let next = CGSize(width:p.offset.width+dx,height:p.offset.height+dy)
            input.position.offset = CanvasPosition.bounded(next,image:input.image,viewport:bounds.size,
                                                           ratio:p.zoom < 0 ? fill : p.zoom/input.scale)
        }
        override func magnify(with event:NSEvent) {
            magnify(1+event.magnification,at:convert(event.locationInWindow,from:nil))
        }
        override func scrollWheel(with event:NSEvent) {
            if event.hasPreciseScrollingDeltas && !event.modifierFlags.contains(.option) {
                pan(event.scrollingDeltaX,event.scrollingDeltaY)
            } else {
                magnify(exp(event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 0.01 : 0.12)),
                        at:convert(event.locationInWindow,from:nil))
            }
        }
        override func mouseDragged(with event:NSEvent) { pan(event.deltaX,event.deltaY) }
        override func mouseDown(with event:NSEvent) {
            if event.clickCount == 2 { smartMagnify(with:event) }
        }
        override func smartMagnify(with event:NSEvent) {
            guard let input, bounds.width > 0, bounds.height > 0 else { return }
            if input.position.zoom == 0 {
                let fit = min(bounds.width/input.image.width,bounds.height/input.image.height)
                magnify(1/(fit*input.scale),at:convert(event.locationInWindow,from:nil))
            } else { input.position = CanvasPosition() }
        }
    }
    func makeNSView(context:Context) -> Surface { Surface() }
    func updateNSView(_ view:Surface,context:Context) { view.input = self }
}

struct FrameView: View {
    let image: NSImage
    let before: NSImage?
    @Binding var split: Double
    @Binding var position: CanvasPosition
    @Environment(\.displayScale) var scale
    var body: some View {
        GeometryReader { g in
            let size = image.size
            let fit = min(g.size.width / size.width, g.size.height / size.height)
            let fill = max(g.size.width / size.width, g.size.height / size.height)
            let ratio = position.zoom == 0 ? fit : position.zoom < 0 ? fill : position.zoom / scale
            let w = size.width * ratio, h = size.height * ratio
            let visible = CGSize(width:min(w,g.size.width),height:min(h,g.size.height))
            let offset = CanvasPosition.bounded(position.offset,image:size,viewport:g.size,ratio:ratio)
            ZStack {
                Image(nsImage:image).resizable().frame(width:w,height:h).offset(offset)
                if let before {
                    Image(nsImage:before).resizable().frame(width:w,height:h).offset(offset)
                        .frame(width:visible.width,height:visible.height)
                        .mask(alignment:.leading) { Rectangle().frame(width:visible.width * split) }
                }
            }.frame(width:visible.width,height:visible.height).clipped()
                .frame(width:g.size.width,height:g.size.height)
                .overlay { CanvasInput(position:$position,image:size,scale:scale) }
                .overlay {
                    if before != nil {
                        ComparisonDivider(split:$split).frame(width:visible.width,height:visible.height)
                    }
                }
                .onChange(of:g.size) { _,_ in position.offset = offset }
                .onChange(of:size) { _,_ in position = CanvasPosition() }
                .onReceive(NotificationCenter.default.publisher(for:.canvasZoom)) { note in
                    guard let factor = note.object as? Double else { return }
                    if factor == 0 { position = CanvasPosition() }
                    else { position.magnify(factor,at:CGPoint(x:g.size.width/2,y:g.size.height/2),
                                            image:size,viewport:g.size,scale:scale) }
                }
        }
    }
}

extension Notification.Name {
    static let canvasZoom = Notification.Name("DarkroomCanvasZoom")
}
