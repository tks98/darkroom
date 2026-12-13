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
    @objc func importSource() { library.chooseExposures() }
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(copyConfig) { return true }
        if item.action == #selector(revokeAll) {
            return !library.busy && NSApp.modalWindow == nil && FileManager.default.fileExists(atPath:AgentAccess.root.path)
        }
        guard (library.current != nil || item.action == #selector(importSource)), library.setup == nil, library.job == nil,
              !library.comparingStacks, !library.exploring, !library.selecting, !library.analyzing, !library.busy, !library.opening, !library.dragging, library.cropImage == nil,
              NSApp.modalWindow == nil else { return false }
        switch item.action {
        case #selector(importSource): return true
        case #selector(agentAccess):
            let shared = library.current.map { AgentAccess($0).grant != nil } ?? false
            item.title = shared ? "Stop Sharing This Project" : "Share Project with Agents…"
            return shared || library.canExport
        case #selector(addNight): return library.canExport && library.current?.info.nativeProject == true
        case #selector(compareNights): return library.canExport && !library.relatedStacks.isEmpty
        case #selector(restoreLatest): return library.current?.history.versions?.isEmpty == false
        case #selector(curves), #selector(explore), #selector(snapshot), #selector(proposal), #selector(selective), #selector(analyze), #selector(saveVersion), #selector(jpeg), #selector(tiff): return library.canExport
        case #selector(undoEdit): return library.current?.history.canUndo == true
        case #selector(redoEdit): return library.current?.history.canRedo == true
        case #selector(reset): return library.current?.adjustmentCount != 0
        default: return true
        }
    }
    @objc func addNight() { library.addObservations() }
    @objc func compareNights() { library.comparingStacks = true }
    @objc func agentAccess() { library.shareWithAgents() }
    @objc func copyConfig() { library.copyAgentConfiguration() }
    @objc func revokeAll() { library.stopAllSharing() }
    @objc func snapshot() { library.agentSnapshot(importing:false) }
    @objc func proposal() { library.agentSnapshot(importing:true) }
    @objc func selective() { library.openSelective() }
    @objc func curves() { library.openSelective(curves:true) }
    @objc func explore() { library.exploring = true }
    @objc func analyze() { library.analyzing = true }
    @objc func revealHistory() {
        guard let file = library.current?.historyFile else {return}
        if FileManager.default.fileExists(atPath:file.path) {
            NSWorkspace.shared.activateFileViewerSelecting([file])
        } else {
            NSWorkspace.shared.open(file.deletingLastPathComponent())
        }
    }
    @objc func saveVersion() { library.nameVersion() }
    @objc func restoreLatest() {
        if let id = library.current?.history.versions?.first?.id { library.restoreVersion(id) }
    }
    @objc func looks() { library.showingLooks ? library.closeLooks() : library.openLooks() }
    @objc func preset(_ sender:NSMenuItem) { library.applyLook(Look.allCases[sender.tag]) }
    @objc func zoomIn() { NotificationCenter.default.post(name:.canvasZoom,object:1.25) }
    @objc func zoomOut() { NotificationCenter.default.post(name:.canvasZoom,object:0.8) }
    @objc func fit() { NotificationCenter.default.post(name:.canvasZoom,object:0.0) }
    @objc func fullScreen() { NSApp.keyWindow?.toggleFullScreen(nil) }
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
    ("Import…",#selector(WorkspaceCommands.importSource),"i",false),
    ("Add Observations…",#selector(WorkspaceCommands.addNight),"a",true),
    ("Compare Nights…",#selector(WorkspaceCommands.compareNights),"y",false),
    ("Share Project with Agents…",#selector(WorkspaceCommands.agentAccess),"",false),
    ("Copy Agent Configuration",#selector(WorkspaceCommands.copyConfig),"",false),
    ("Stop All Agent Sharing…",#selector(WorkspaceCommands.revokeAll),"",false),
    ("Create Agent Snapshot…",#selector(WorkspaceCommands.snapshot),"",false),
    ("Import Agent Proposal…",#selector(WorkspaceCommands.proposal),"",false),
    ("Save Version…",#selector(WorkspaceCommands.saveVersion),"s",false),
    ("Show Edit History in Finder",#selector(WorkspaceCommands.revealHistory),"",false),
    ("Restore Latest Version",#selector(WorkspaceCommands.restoreLatest),"r",true),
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

commands.add("View", [
    ("Explore the Sky…",#selector(WorkspaceCommands.explore),"x",true),
    ("Zoom In",#selector(WorkspaceCommands.zoomIn),"=",false),
    ("Zoom Out",#selector(WorkspaceCommands.zoomOut),"-",false),
    ("Fit Image",#selector(WorkspaceCommands.fit),"0",false),
    ("Toggle Full Screen",#selector(WorkspaceCommands.fullScreen),"f",false)
])
menu.items.last?.submenu?.items.last?.keyEquivalentModifierMask = [.command,.control]
commands.add("Looks", [("Curves and Levels…",#selector(WorkspaceCommands.curves),"u",true),
                      ("Selective Edits…",#selector(WorkspaceCommands.selective),"m",true),
                      ("Guided Finishing…",#selector(WorkspaceCommands.analyze),"j",false),
                       ("Show or Hide Presets",#selector(WorkspaceCommands.looks),"k",false)])
if let presets = menu.items.last?.submenu {
    presets.addItem(.separator())
    for (i,look) in Look.allCases.enumerated() {
        let entry = presets.addItem(withTitle:look.rawValue,action:#selector(WorkspaceCommands.preset(_:)),keyEquivalent:String(i+1))
        entry.tag = i
        entry.target = commands
    }
}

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
