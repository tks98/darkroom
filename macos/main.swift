import SwiftUI

let app = NSApplication.shared
app.setActivationPolicy(.regular)
app.appearance = NSAppearance(named: .darkAqua)
let menu = NSMenu()
let application = NSMenu()
application.addItem(withTitle: "Quit Darkroom", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
let appItem = NSMenuItem()
menu.addItem(appItem)
appItem.submenu = application
app.mainMenu = menu

let library = Library()
for path in CommandLine.arguments.dropFirst() where !path.hasPrefix("-") {
    library.add(URL(fileURLWithPath: path, isDirectory: true))
}
if !library.items.isEmpty { library.select(0) }
let screen = NSScreen.main?.visibleFrame.size ?? NSSize(width: 1360, height: 880)
let window = NSWindow(contentRect:NSRect(x:0,y:0,width:min(1360, screen.width),height:min(880, screen.height)),
    styleMask:[.titled,.closable,.miniaturizable,.resizable,.fullSizeContentView],backing:.buffered,defer:false)
window.titlebarAppearsTransparent = true
window.titleVisibility = .hidden
window.title = "Darkroom"
window.minSize = NSSize(width: 980,height:660)
window.isReleasedWhenClosed = false
let host = NSHostingView(rootView: Workspace(library:library))
window.contentView = host
window.center()
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
NotificationCenter.default.addObserver(forName:NSWindow.willCloseNotification,object:window,queue:.main) { _ in app.terminate(nil) }
app.run()
