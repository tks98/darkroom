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
