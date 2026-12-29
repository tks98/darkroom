// Opt-in integration check for a real, single-group Seestar session.
// The caller supplies a disposable directory containing lights/ and an installed model cache.
import SwiftUI
import ImageIO

let app = NSApplication.shared
let fm = FileManager.default
let root = URL(fileURLWithPath:CommandLine.arguments[1], isDirectory:true).resolvingSymlinksInPath()
let source = root.appendingPathComponent("lights",isDirectory:true)
let projects = root.appendingPathComponent("projects",isDirectory:true)
let index = root.appendingPathComponent("index.json")
let resume = CommandLine.arguments.dropFirst(2).first == "--resume"
if !resume {
    precondition(!fm.fileExists(atPath:index.path) && !fm.fileExists(atPath:index.path + ".backup"))
    try fm.createDirectory(at:projects, withIntermediateDirectories:false)
}
for name in ["result.jpg", "result.tif"] {
    precondition(!fm.fileExists(atPath:root.appendingPathComponent(name).path))
}
let library = Library(indexFile:index)
let window = WorkspaceWindow(contentRect:NSRect(x:0,y:0,width:1000,height:700),
                             styleMask:[.titled,.closable,.resizable],backing:.buffered,defer:false)
window.contentView = NSHostingView(rootView: Workspace(library:library))
window.makeKeyAndOrderFront(nil)
let start = ProcessInfo.processInfo.systemUptime
func log(_ message: String) {
    print(String(format:"%.2f s",ProcessInfo.processInfo.systemUptime-start),message)
    fflush(stdout)
}
func fail(_ error: String) -> Never {
    FileHandle.standardError.write(Data((error + "\n").utf8))
    exit(1)
}
var stage = ""
func wait(_ label:String, in active: Library = library, _ done:() -> Bool) {
    let end = Date().addingTimeInterval(1800)
    while !done() {
        if let error = active.error { fail(error) }
        if let next = active.job?.stage, stage != next {
            stage = next
            log(next)
        }
        precondition(Date() < end, "Timed out at " + label)
        RunLoop.current.run(until: Date().addingTimeInterval(0.03))
    }
    if let error = active.error { fail(error) }
    log(label)
}
if resume {
    guard let pending = library.projects.interrupted?.first,
          pending.folder.resolvingSymlinksInPath().deletingLastPathComponent().path == projects.path,
          pending.request.work == pending.folder.path,
          pending.request.subs == source.path, pending.request.separate != true else {
        fail("Expected the interrupted test import")
    }
    log("resume " + pending.stage)
    library.resumeImport(pending)
} else {
    precondition(library.drop([source]))
    library.job?.destination = projects
    wait("inspect") { !library.busy }
    guard let scan = library.job?.scan, scan.count > 0, scan.issue == nil else {
        fatalError("Use one compatible group with a valid dark library or no dark library")
    }
    precondition(library.job?.look == scan.look && library.job?.mode == .recommended)
    library.job?.separate = false
    log("frames \(scan.count), camera \(scan.camera), look \(scan.look), dark \(scan.dark != nil)")
    library.process()
}
wait("project ready") { !library.busy && library.job == nil && library.current != nil }
guard let item = library.current else { fatalError("No project") }
precondition(item.id.deletingLastPathComponent().path == projects.path)
precondition(library.projects.interrupted?.isEmpty != false)
wait("looks") { library.thumbnails.count + library.thumbnailFailed.count == Look.allCases.count }
precondition(library.thumbnailFailed.isEmpty)
let look = Look.vivid.settings(item)
precondition(look != item.values)
library.applyLook(.vivid)
library.closeLooks()
wait("render") { library.canExport }
precondition(library.current?.values == look && library.current?.preview != nil)
precondition(library.saveVersion("Review"))
let edited = library.current!.values
for jpeg in [true,false] {
    let url = root.appendingPathComponent(jpeg ? "result.jpg" : "result.tif")
    library.writeExport(to:url, jpeg:jpeg, reveal:false)
    wait(url.lastPathComponent) { !library.busy }
    let bytes = try Data(contentsOf:url)
    if jpeg {
        let image = CGImageSourceCreateWithData(bytes as CFData,nil)!
        let meta = CGImageSourceCopyPropertiesAtIndex(image,0,nil) as! [String:Any]
        precondition(meta[kCGImagePropertyGPSDictionary as String] == nil)
        precondition(meta[kCGImagePropertyExifDictionary as String] == nil)
        precondition(pixelImage(bytes)?.size == item.image.size)
    } else {
        precondition(bytes == (library.current!.preview ?? library.current!.original))
    }
}
let restored = Library(indexFile:index)
restored.openProjects([item.id])
wait("reopen", in:restored) { !restored.busy && !restored.previewing && !restored.opening }
precondition(restored.current?.values == edited)
precondition(restored.current?.history.versions?.contains(where:{ $0.name == "Review" }) == true)
log("PASS")
