import SwiftUI

let app = NSApplication.shared
app.setActivationPolicy(.regular)
app.appearance = NSAppearance(named: .darkAqua)
let menu = NSMenu()
let application = NSMenu()
application.addItem(withTitle: "About Darkroom", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
application.addItem(.separator())
application.addItem(withTitle: "Quit Darkroom", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
let appItem = NSMenuItem()
menu.addItem(appItem)
appItem.submenu = application
app.mainMenu = menu

let library = Library(indexFile:ProjectIndex.file)
// AppKit owns the main menu. A shortcut nested inside a SwiftUI Menu is
// otherwise only available while that menu is open on Sonoma.
final class WorkspaceCommands: NSObject, NSMenuItemValidation {
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        guard library.current != nil, library.setup == nil, library.job == nil,
              !library.busy, !library.opening, !library.dragging, library.cropImage == nil,
              NSApp.modalWindow == nil else { return false }
        switch item.action {
        case #selector(jpeg), #selector(tiff): return library.canExport
        case #selector(undoEdit): return library.current?.history.canUndo == true
        case #selector(redoEdit): return library.current?.history.canRedo == true
        case #selector(reset): return library.current?.adjustmentCount != 0
        default: return true
        }
    }
    @objc func jpeg() { library.export(jpeg:true) }
    @objc func tiff() { library.export(jpeg:false) }
    @objc func undoEdit() { library.step(-1) }
    @objc func redoEdit() { library.step(1) }
    @objc func reset() {
        if let item = library.current { library.edit(item.withoutAdjustments) }
    }
    @objc func brighter() { changeBrightness(0.01) }
    @objc func darker() { changeBrightness(-0.01) }
    private func changeBrightness(_ delta: Double) {
        guard let mid = library.current?.values["mid"] else { return }
        if library.showingLooks { library.closeLooks() }
        library.adjust("mid",to:mid-delta,in:0.01...0.99)
    }
    func add(_ title:String, _ entries:[(String,Selector,String,Bool)]) {
        let submenu = NSMenu(title:title)
        menu.addItem(withTitle:title,action:nil,keyEquivalent:"").submenu = submenu
        for (name,action,key,shift) in entries {
            let item = submenu.addItem(withTitle:name,action:action,keyEquivalent:key)
            item.target = self
            item.keyEquivalentModifierMask = shift ? [.command,.shift] : .command
        }
    }
}
let commands = WorkspaceCommands()
commands.add("File", [
    ("Export JPEG for Sharing…",#selector(WorkspaceCommands.jpeg),"e",false),
    ("Export 16-bit TIFF…",#selector(WorkspaceCommands.tiff),"e",true)
])
commands.add("Edit", [
    ("Undo Adjustment",#selector(WorkspaceCommands.undoEdit),"z",false),
    ("Redo Adjustment",#selector(WorkspaceCommands.redoEdit),"z",true),
    ("Decrease Brightness",#selector(WorkspaceCommands.darker),"[",false),
    ("Increase Brightness",#selector(WorkspaceCommands.brighter),"]",false),
    ("Reset Adjustments",#selector(WorkspaceCommands.reset),"",false)
])

let paths = CommandLine.arguments.dropFirst().filter { !$0.hasPrefix("-") }
let pictures = FileManager.default.urls(for:.picturesDirectory,in:.userDomainMask)[0]
library.start(paths.map { URL(fileURLWithPath:$0,isDirectory:true) },
               discoverIn:pictures.appendingPathComponent("Darkroom"))
let screen = NSScreen.main?.visibleFrame.size ?? NSSize(width: 1360, height: 880)
let window = NSWindow(contentRect:NSRect(x:0,y:0,width:min(1360, screen.width),height:min(880, screen.height)),
    styleMask:[.titled,.closable,.miniaturizable,.resizable,.fullSizeContentView],backing:.buffered,defer:false)
window.titlebarAppearsTransparent = true
window.titleVisibility = .hidden
window.title = Bundle.main.object(forInfoDictionaryKey:"CFBundleName") as? String ?? "Darkroom"
window.minSize = NSSize(width: min(980,screen.width),height:min(520,screen.height))
window.isReleasedWhenClosed = false
let host = NSHostingView(rootView: Workspace(library:library))
window.contentView = host
window.center()
// Keep the helper and the UI together until the current file operation completes.
final class Lifecycle: NSObject, NSApplicationDelegate, NSWindowDelegate {
    func windowShouldClose(_ sender: NSWindow) -> Bool { canQuit() }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        canQuit() ? .terminateNow : .terminateCancel
    }
    private func canQuit() -> Bool {
        library.finishGesture()
        guard library.busy else {
            library.stopPreview()
            return true
        }
        let alert = NSAlert()
        alert.messageText = "Darkroom is still working"
        alert.informativeText = "Wait for this operation to finish before closing the project."
        if library.importing != nil {
            alert.informativeText = "You can stop the operation. Any partial project will be kept."
            alert.addButton(withTitle:"Keep working")
            alert.addButton(withTitle:"Stop operation")
            if alert.runModal() == .alertSecondButtonReturn { library.cancelImport() }
        } else { alert.runModal() }
        return false
    }
}
let lifecycle = Lifecycle()
app.delegate = lifecycle
window.delegate = lifecycle
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
NotificationCenter.default.addObserver(forName:NSWindow.willCloseNotification,object:window,queue:.main) { _ in app.terminate(nil) }
app.run()
