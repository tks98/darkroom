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
