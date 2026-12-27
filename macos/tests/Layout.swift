import SwiftUI

// Mount the real editor without activating the app or capturing the desktop.
// A custom zoom adds a fifth segment, the case that used to overlap Versions.
func checkWorkspaceLayout(_ session: Session) {
    let library = Library()
    library.current = session
    precondition(library.shown === session.image)
    let window = NSWindow(contentRect:NSRect(x:0,y:0,width:980,height:520),
                          styleMask:.borderless, backing:.buffered, defer:false)
    func views(_ root:NSView) -> [NSView] {
        [root] + root.subviews.flatMap { views($0) }
    }
    for (width, looks, sidebar) in [(980,true,false), (980,false,true), (1085,true,false),
                                    (1120,true,false), (1080,false,false), (1360,false,false)] {
        library.showingLooks = looks
        library.before = looks ? nil : session.image
        let host = NSHostingView(rootView:Workspace(library:library,sidebar:sidebar))
        window.contentView = host
        window.setContentSize(NSSize(width:width,height:520))
        func layout() {
            RunLoop.current.run(until:Date().addingTimeInterval(0.05))
            host.layoutSubtreeIfNeeded()
        }
        layout()
        guard let canvas = views(host).compactMap({ $0 as? CanvasInput.Surface }).first,
              let input = canvas.input else {
            fatalError("Missing canvas at width \(width)")
        }
        // Absolute zoom is independent of the fixture size and display scale.
        input.position = CanvasPosition(zoom:1.03)
        layout()
        let children = views(host).filter { !$0.isHiddenOrHasHiddenAncestor }
        guard let versions = children.first(where:{ $0 is VersionPicker.PickerButton }) else {
            fatalError("Missing canvas or Versions at width \(width)")
        }
        precondition(canvas.input?.position.zoom == 1.03)
        let bounds = canvas.convert(canvas.bounds,to:host)
        let button = versions.convert(versions.bounds,to:host)
        precondition(bounds.width > 300 && bounds.height > 200 && host.bounds.contains(bounds))
        precondition(button.minX >= bounds.minX && button.maxX <= bounds.maxX)
        if session.info.nativeProject == true && bounds.width >= 740 {
            // Leave room to the left of Versions for the project name, a
            // single-line status, Nights, the sky button and header spacing.
            precondition(button.minX - bounds.minX >= 340, "Custom zoom crowded the project header")
        }
        if let zoom = children.compactMap({ $0 as? NSSegmentedControl }).first(where:{ $0.segmentCount >= 4 }) {
            precondition(zoom.segmentCount == 5 && zoom.selectedSegment == 4)
            let rect = zoom.convert(zoom.bounds,to:host)
            precondition(rect.minX >= button.maxX && rect.maxX <= bounds.maxX, "Zoom overlaps Versions or the inspector")
        } else {
            precondition(bounds.maxX - button.maxX >= 94, "No room for the compact zoom menu")
            precondition(bounds.width < 1000 || session.title.count > 100, "Wide canvas lost zoom shortcuts")
        }
        NotificationCenter.default.post(name:.canvasZoom,object:0.0)
        layout()
        precondition(canvas.input?.position.zoom == 0, "Fit did not reset custom zoom")
        window.contentView = nil
    }
    print("Editor layout passed at compact, transition and wide widths")
}

// The Sonoma workaround must leave normal Tab and Shift-Tab traversal alone.
func checkKeyboardToggle() {
    func matches(_ key: UInt16, _ flags: NSEvent.ModifierFlags) -> Bool {
        let event = NSEvent.keyEvent(with:.keyDown,location:.zero,modifierFlags:flags,
            timestamp:0,windowNumber:0,context:nil,characters:"",charactersIgnoringModifiers:"",
            isARepeat:false,keyCode:key)!
        return WorkspaceWindow.togglesKeyboardNavigation(event)
    }
    precondition(matches(98,[.control,.function]))
    precondition(!matches(98,[]) && !matches(98,[.command]))
    precondition(!matches(48,[]) && !matches(48,[.shift]))
}

private struct KeyboardEllipseFixture: View {
    let image: NSImage
    let changed: (EllipseDraft) -> Void
    @State private var draft = EllipseDraft()
    var body: some View {
        DrawEllipse(image:image,draft:$draft,commit:{ _ in fatalError("Arrow key committed the draft") })
            .onChange(of:draft.rect) { _,_ in changed(draft) }
    }
}

// Dispatch through AppKit, including the distinction between Command-1
// (select a point) and 1 (change the mask). No desktop access is needed.
func checkCurveKeyboard(_ session: Session) {
    let window = NSWindow(contentRect:NSRect(x:0,y:0,width:305,height:345),
                          styleMask:.borderless,backing:.buffered,defer:false)
    var edits: Settings = [:], drawing = false, renders = 0
    let host = NSHostingView(rootView:Curves(histogram:session.image,
        values:Binding(get:{edits},set:{edits=$0}),
        drawing:Binding(get:{drawing},set:{drawing=$0}),
        ellipse:.constant(EllipseDraft()),mask:.constant(false),render:{renders += 1}))
    window.contentView = host
    func press(_ key: String, _ code: UInt16, _ mods: NSEvent.ModifierFlags = []) {
        RunLoop.current.run(until:Date().addingTimeInterval(0.05))
        host.layoutSubtreeIfNeeded()
        let event = NSEvent.keyEvent(with:.keyDown,location:.zero,modifierFlags:mods,
            timestamp:0,windowNumber:window.windowNumber,context:nil,characters:key,
            charactersIgnoringModifiers:key,isARepeat:false,keyCode:code)!
        precondition(window.performKeyEquivalent(with:event), "Unhandled curve key \(key)")
    }
    press("1",18,.command)
    press("=",24)
    press("3",20,.command)
    press("-",27)
    press("2",19,.command)
    press("=",24)
    precondition(edits == ["curveRGB1":0.1,"curveRGB2":0.1,"curveRGB3":-0.1] && renders == 3)
    press("1",18)
    press("d",2)
    precondition(edits["maskMode"] == 1 && drawing && renders == 4)
    window.contentView = nil

    var draft = EllipseDraft()
    let photo = NSHostingView(rootView:KeyboardEllipseFixture(image:session.image) { draft = $0 })
    window.contentView = photo
    func arrow(_ key: String, _ code: UInt16, resize: Bool = false) {
        RunLoop.current.run(until:Date().addingTimeInterval(0.05))
        photo.layoutSubtreeIfNeeded()
        let flags: NSEvent.ModifierFlags = resize ? [.numericPad,.function,.shift] : [.numericPad,.function]
        let event = NSEvent.keyEvent(with:.keyDown,location:.zero,modifierFlags:flags,
            timestamp:0,windowNumber:window.windowNumber,context:nil,characters:key,
            charactersIgnoringModifiers:key,isARepeat:false,keyCode:code)!
        window.sendEvent(event)
    }
    arrow("\u{f703}",124) // right
    arrow("\u{f700}",126) // up
    arrow("\u{f702}",123,resize:true) // narrower
    arrow("\u{f701}",125,resize:true) // taller
    RunLoop.current.run(until:Date().addingTimeInterval(0.05))
    precondition(draft.x == 0.51 && draft.y == 0.49 && draft.width == 0.49 && draft.height == 0.51)
    window.contentView = nil
    // Round-trip a draft through the cropped photograph's source coordinates.
    let settings = ellipseSettings(draft.rect,item:session)
    let restored = EllipseDraft(item:session,values:settings)
    precondition(abs(restored.x-draft.x) < 1e-9 && abs(restored.y-draft.y) < 1e-9)
    precondition(abs(restored.width-draft.width) < 1e-9 && abs(restored.height-draft.height) < 1e-9)
    draft.set(\.x,1)
    draft.set(\.y,0)
    precondition(draft.rect.maxX == 1 && draft.rect.minY == 0)
    draft.set(\.height,0)
    precondition(draft.height == 0.01)
    draft.set(\.width,1)
    draft.set(\.height,1)
    draft.nudge(.leftArrow,resize:false)
    precondition(draft.rect == CGRect(x:0,y:0,width:1,height:1))
    print("Curve shortcuts and cropped keyboard ellipse checks passed")
}
