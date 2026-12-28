// Offline integration checks with a synthetic RGB TIFF, no models or external tools.
import SwiftUI

precondition(cameraDisplayName("seestar-s50") == "Seestar S50")
precondition(cameraDisplayName("seestar-s30-pro") == "Seestar S30 Pro")
precondition(cameraDisplayName("Custom") == "Custom")

let spokenFrame = LightFrame(file:"private.fit", date_obs:"2026-12-24T06:07:08.000",
                             fwhm:2.5, roundness:1, bkg:0.0123, stars:53, flags:["trailed"])
precondition(spokenFrame.reviewLabel(number:7) ==
             "Frame 7, Trails, 53 stars, Sky 1.23 percent, Width 2.50 pixels, Roundness 1.00, 2026-12-24 06:07:08")
precondition(LightFrame(file:"private.fit", date_obs:nil, fwhm:nil, roundness:nil,
                        bkg:nil, stars:0, flags:[]).reviewLabel(number:1) == "Frame 1, No warnings, 0 stars")

let app = NSApplication.shared
let root = URL(fileURLWithPath:CommandLine.arguments[1], isDirectory:true)
let work = root.appendingPathComponent("Work Ω")
try FileManager.default.createDirectory(at:work, withIntermediateDirectories:false)
let bitmap = NSBitmapImageRep(bitmapDataPlanes:nil, pixelsWide:96, pixelsHigh:96, bitsPerSample:8,
    samplesPerPixel:3, hasAlpha:false, isPlanar:false, colorSpaceName:.deviceRGB,
    bytesPerRow:288, bitsPerPixel:24)!
for i in 0..<(96 * 288) { bitmap.bitmapData![i] = UInt8((i * 17) % 193 + 20) }
let original = bitmap.representation(using:.tiff, properties:[:])!
for name in ["stretched.tif", "final.tif"] {
    try original.write(to:work.appendingPathComponent(name))
}
try "[finish]\nstars = \"keep\"\n".write(to:work.appendingPathComponent("darkroom.toml"), atomically:true, encoding:.utf8)
func wait(_ done: () -> Bool) {
    let limit = Date().addingTimeInterval(15)
    while !done() {
        precondition(Date() < limit, "Timed out waiting for workspace")
        RunLoop.current.run(until:Date().addingTimeInterval(0.02))
    }
}

let library = Library()
precondition(!library.drop([work, work]))
library.error = nil
precondition(library.drop([work]))
wait { !library.busy }
guard let session = library.current else { fatalError(library.error ?? "Open failed") }
defer { try? FileManager.default.removeItem(at:session.historyFile) }
checkKeyboardToggle()
checkWorkspaceLayout(session)
let longName = root.appendingPathComponent(String(repeating:"Andromeda Galaxy · ",count:9),isDirectory:true)
try FileManager.default.copyItem(at:work,to:longName)
// A native import adds the Nights menu, absent on CLI-only projects.
try #"{"import":{}}"#.write(to:longName.appendingPathComponent(".darkroom-import.json"),atomically:true,encoding:.utf8)
let longProject = try Session(longName)
precondition(longProject.title.count > 100)
checkWorkspaceLayout(longProject)
try "[target]\nname = \"M 42\"\n[finish]\nstars = \"keep\"\n".write(
    to:longName.appendingPathComponent("darkroom.toml"),atomically:true,encoding:.utf8)
let orion = try Session(longName)
precondition(orion.info.nativeProject == true && orion.title == "Orion Nebula")
checkWorkspaceLayout(orion)
let labels = (1...5).map { n in
    StackComparison.choiceLabel(root.appendingPathComponent(longProject.title + "-night-\(n)"),details:"15m 30s")
}
precondition(Set(labels).count == 5 && labels.allSatisfy { $0.count < 45 })
try FileManager.default.removeItem(at:longName)
precondition(Set(session.info.presets.keys) == Set(Look.allCases.map(\.rawValue)))
var values = session.initial
for key in ["sharpen", "hdr", "gamma"] {
    precondition(!DraftRenderer.supports([key:0.2], [key:0.5]))
}
if library.live.available {
    guard let gpu = DraftRenderer(), let image = session.image.cgImage(forProposedRect:nil, context:nil, hints:nil)
    else { fatalError("Metal draft pipeline unavailable") }
    let source: Settings = ["mid":0.5]
    let neutral = gpu.draw(image, from:source, to:source)!
    let brighter = gpu.draw(image, from:source, to:["mid":0.35])!
    let before = neutral.dataProvider!.data! as Data
    let after = brighter.dataProvider!.data! as Data
    precondition(before != after && zip(before,after).allSatisfy { $0 <= $1 })
    let live = LivePreview()
    var delivered = [Int]()
    for i in 0...20 {
        live.submit(session.image, from:source, to:["mid":0.35]) { _ in delivered.append(i) }
    }
    wait { delivered.last == 20 }
    precondition(delivered == [0,20])
    live.submit(session.image, from:source, to:source) { _ in delivered.append(21) }
    live.invalidate()
    RunLoop.current.run(until:Date().addingTimeInterval(0.1))
    precondition(delivered == [0,20])
    print("Metal draft checks passed")
}
library.dragging = true
for i in 1...11 {
    values["sat"] = Double(i) / 10
    library.edit(values)
}
precondition(library.pending != nil)
library.endSliderGesture()
precondition(library.pending == nil && library.previewHandle != nil)
precondition(library.current!.history.index == 1)
values["sat"] = 1.95
library.edit(values)
library.writeExport(to:root.appendingPathComponent("pending.tif"), jpeg:false, reveal:false)
precondition(!library.busy && !FileManager.default.fileExists(atPath:root.appendingPathComponent("pending.tif").path))
wait { !library.previewing }
precondition(library.draft == nil)
let direct = try Engine.render(work, edits:values)
precondition(library.current?.preview == direct)
// Display the 16-bit helper TIFF without changing its channel order, pixel
// dimensions or exported bytes. Compare histogram samples to the AppKit path.
let oldDisplay = pixelImage(direct)!
let firstDisplay = library.shown!
precondition(oldDisplay.size == firstDisplay.size)
let cgBefore = oldDisplay.cgImage(forProposedRect:nil,context:nil,hints:nil)!
let cgAfter = firstDisplay.cgImage(forProposedRect:nil,context:nil,hints:nil)!
precondition(cgBefore.bitsPerComponent == 16 && cgAfter.bitsPerComponent == 16)
let channels = Histogram.bins(cgAfter)
precondition(channels.count == 3 && channels.allSatisfy { $0.count == 128 && $0.reduce(0,+) == 256*256 })
precondition(channels == Histogram.bins(cgBefore))
library.refresh()
precondition(library.shown === firstDisplay && !library.previewing)
precondition((try? PreviewFrame(Data())) == nil)
print("Prepared preview and histogram checks passed")
library.step(-1)
library.step(-1)
precondition(library.current!.values == session.initial && library.current!.preview == nil)

let restored = Library()
restored.openProjects([work])
wait { !restored.busy }
precondition(restored.current!.history.canRedo)
restored.step(1)
restored.step(1)
wait { !restored.previewing }
precondition(restored.current?.preview == direct)
for jpeg in [true,false] {
    let dest = root.appendingPathComponent(jpeg ? "image.jpg" : "image.tif")
    restored.writeExport(to:dest,jpeg:jpeg,reveal:false)
    wait { !restored.busy }
    let bytes = try Data(contentsOf:dest)
    precondition(jpeg ? pixelImage(bytes) != nil : bytes == direct)
    restored.writeExport(to:dest,jpeg:jpeg,reveal:false)
    wait { !restored.busy }
    precondition(restored.error != nil)
    restored.error = nil
}
// Simulate a partial write, then a competing save during the retry.
let exportDir = root.appendingPathComponent("Recovery exports")
try FileManager.default.createDirectory(at:exportDir,withIntermediateDirectories:false)
let retryURL = exportDir.appendingPathComponent("M31.tif")
do {
    try ExportDestination.publish(to:retryURL) { file in
        try original.prefix(8).write(to:file)
        throw CocoaError(.fileWriteOutOfSpace)
    }
    preconditionFailure("Disk-full export succeeded")
} catch { precondition(error.localizedDescription.contains("Free up space")) }
// Some external volumes reject exclusive renames. Keep the no-overwrite
// guarantee and explain how to finish the export on a local volume.
do {
    try ExportDestination.publish(to:retryURL) { file in
        try direct.write(to:file)
        throw NSError(domain:NSPOSIXErrorDomain,code:Int(ENOTSUP))
    }
    preconditionFailure("Unsupported export succeeded")
} catch { precondition(error.localizedDescription.contains("Finder")) }
let leftovers = try FileManager.default.contentsOfDirectory(atPath:exportDir.path)
precondition(leftovers.isEmpty)
do {
    try ExportDestination.publish(to:retryURL) { file in
        try direct.write(to:file)
        try original.write(to:retryURL,options:.withoutOverwriting)
    }
    preconditionFailure("Replaced another export")
} catch { precondition((error as NSError).code == EEXIST) }
let existing = try Data(contentsOf:retryURL)
precondition(existing == original)
print("Disk-full cleanup and concurrent export protection passed")
restored.step(-1)
values["sat"] = 0.8
restored.edit(values)
precondition(!restored.current!.history.canRedo)
restored.stopPreview()
RunLoop.current.run(until:Date().addingTimeInterval(0.3))
precondition(!restored.previewing && restored.current!.preview == direct)
let untouched = try Data(contentsOf:work.appendingPathComponent("final.tif"))
precondition(untouched == original)
var history = History(entries:[session.initial])
for i in 0..<130 { history.record(["mid": Double(i)]) }
precondition(history.entries.count == 101 && history.index == 100)
let handle = OperationHandle()
handle.cancel()
let child = Process()
child.executableURL = URL(fileURLWithPath:"/bin/sleep")
child.arguments = ["10"]
try child.run()
handle.attach(child)
child.waitUntilExit()
precondition(child.terminationReason == .uncaughtSignal)
restored.edit(session.initial)
restored.openLooks()
wait { restored.thumbnails.count == Look.allCases.count }
let natural = Look.natural.settings(session)
restored.edit(natural)
wait { restored.canFrame }
restored.beginCrop()
var framing = Framing(restored.cropImage!.size,natural)
framing.resize(2.0/3,1)
framing.box = framing.moved(CGSize(width:500,height:-500))
precondition(framing.box == CGRect(x:32,y:0,width:64,height:96))
restored.applyCrop(framing.box)
wait { restored.canFrame }
precondition(restored.shown?.size == framing.box.size)
let cropped = try Session(work)
checkCurveKeyboard(cropped)
precondition(cropped.values == restored.current!.values)
precondition(Look.dramatic.settings(cropped)["cropX"] == 32)
restored.beginCrop()
wait { !restored.busy }
precondition(restored.cropImage?.size == session.image.size)
restored.cropImage = nil
restored.step(-1)
wait { restored.canFrame }
precondition(restored.shown?.size == session.image.size)
restored.step(1)
wait { restored.canFrame }
precondition(restored.shown?.size == framing.box.size)
restored.closeLooks()
let after = try Data(contentsOf:work.appendingPathComponent("final.tif"))
precondition(after == original)
let previous13 = cropped.values.filter { toneDefaults[$0.key] == nil }
try History(entries:[previous13]).save(session.historyFile)
let restored13 = try Session(work)
precondition(restored13.values == cropped.values)
let box14 = ellipseSettings(CGRect(x:0,y:0,width:0.5,height:0.5),item:cropped)
precondition(abs(box14["maskX"]!) < 0.00001 && abs(box14["maskRX"]! - 16/96.0) < 0.00001)
var edits14 = cropped.values.merging(box14) { _,v in v }
edits14["maskMode"] = 1
edits14["curveBlue2"] = 0.3
edits14["levelWhite"] = 0.01
let pixels14 = try Engine.render(work,edits:edits14)
precondition(pixelImage(pixels14)?.size == framing.box.size)
precondition(!DraftRenderer.supports(cropped.values,edits14))
try History(entries:[edits14]).save(session.historyFile)
let reopened14 = try Session(work)
precondition(reopened14.values == edits14)
let alpha11 = cropped.values.filter { $0.key != "subjectDetail" && toneDefaults[$0.key] == nil }
let saved11 = SavedVersion(id:UUID(),name:"Earlier edit",settings:alpha11)
try History(entries:[alpha11],versions:[saved11]).save(session.historyFile)
let from11 = try Session(work)
precondition(from11.values == cropped.values && from11.history.versions?.first?.settings == cropped.values)
precondition(from11.values["subjectDetail"] == 0)
precondition(AgentSnapshot.compact(from11.values) == alpha11)
let alpha7 = cropped.values.filter { neutralRegions[$0.key] == nil }
let oldVersion = SavedVersion(id:UUID(),name:"First night",settings:alpha7)
try History(entries:[alpha7],versions:[oldVersion]).save(session.historyFile)
var upgraded = try Session(work)
precondition(upgraded.values == cropped.values && upgraded.history.versions?.first?.settings == cropped.values)
precondition(upgraded.history.versions?.first?.id == oldVersion.id)
upgraded.values["subjectDetail"] = 0.45
precondition(hasSelectiveEdits(upgraded.values) && Look.dramatic.settings(upgraded)["subjectDetail"] == 0.45)
precondition(!DraftRenderer.supports(upgraded.initial,upgraded.values))
upgraded.values["skyLight"] = -0.4
precondition(Look.dramatic.settings(upgraded)["skyLight"] == -0.4)
precondition(!DraftRenderer.supports(upgraded.values,upgraded.values))
let masked = try Engine.render(work,edits:upgraded.values)
precondition(pixelImage(masked)?.size == framing.box.size)
let legacy = session.initial.filter { !newKeys.contains($0.key) }
try History(entries:[legacy,legacy.merging(["sat":1.7]) { _,v in v }],index:1).save(session.historyFile)
let migrated = try Session(work)
precondition(migrated.values["sat"] == 1.7 && migrated.values["cropW"] == 0)
print("Workspace checks passed")

// Use an isolated index. A fresh controller must recover the last rendered edit
// from history even when only a thumbnail is stored in the library.
let index = root.appendingPathComponent("test-library.plist")
let other = root.appendingPathComponent("Other",isDirectory:true)
try FileManager.default.copyItem(at:work,to:other)
let browser = Library(indexFile:index)
browser.launch([],discoverIn:root)
wait { browser.projects.recent.count == 2 }
precondition(browser.projects.recent.allSatisfy { $0.thumbnail != nil })
browser.openProjects([work,other])
wait { !browser.busy && !browser.previewing && browser.current?.id == session.id }
precondition(browser.projects.recent.count == 2 && browser.projects.recent[0].id == session.id)
browser.openLooks()
browser.beginCrop()
browser.applyCrop(CGRect(x:10,y:1,width:60,height:90))
wait { browser.canFrame && browser.projects.recent.first?.thumbnail.flatMap(pixelImage)?.size == CGSize(width:60,height:90) }
let expected = browser.current!.preview!
browser.toggleComparison()
precondition(browser.before?.size == CGSize(width:60,height:90) && browser.split == 0.5)
let handleView = DividerHandle.Handle()
handleView.imageWidth = 400
handleView.split = Binding(get:{ browser.split },set:{ browser.split = $0 })
func pointer(_ type: NSEvent.EventType, _ x: CGFloat) -> NSEvent {
    NSEvent.mouseEvent(with:type,location:CGPoint(x:x,y:100),modifierFlags:[],
                       timestamp:ProcessInfo.processInfo.systemUptime,windowNumber:0,context:nil,
                       eventNumber:1,clickCount:1,pressure:1)!
}
handleView.mouseDown(with:pointer(.leftMouseDown,300))
handleView.mouseDragged(with:pointer(.leftMouseDragged,200))
precondition(browser.split == 0.25)
handleView.mouseDragged(with:pointer(.leftMouseDragged,50))
precondition(browser.split == 0)
handleView.mouseDragged(with:pointer(.leftMouseDragged,600))
precondition(browser.split == 1)
let compared = root.appendingPathComponent("compared.tif")
browser.writeExport(to:compared,jpeg:false,reveal:false)
wait { !browser.busy }
let afterOnly = try Data(contentsOf:compared)
precondition(afterOnly == expected)
browser.toggleComparison()
precondition(browser.before == nil && browser.current?.preview == expected)
browser.lookHandle?.cancel()
let resumed = Library(indexFile:index)
resumed.launch([])
wait { !resumed.busy && !resumed.previewing }
precondition(resumed.showingLooks && resumed.current?.preview == expected)
resumed.showProjects()
precondition(resumed.current == nil && resumed.shown == nil && resumed.projects.active == nil)
let atHome = Library(indexFile:index)
atHome.launch([])
precondition(!atHome.busy && atHome.current == nil)
atHome.openProjects([other])
wait { !atHome.busy && atHome.projects.recent.first?.thumbnail != nil }
let moved = root.appendingPathComponent("Moved",isDirectory:true)
try FileManager.default.moveItem(at:other,to:moved)
let offline = Library(indexFile:index)
offline.launch([])
wait { !offline.busy }
precondition(offline.current == nil && offline.unavailable.count == 1 && offline.projects.active == nil)
precondition(offline.projects.recent.count == 2 && offline.error != nil)
offline.forget(offline.projects.recent[0].id)
let remaining = Library(indexFile:index)
precondition(remaining.projects.recent.map(\.id) == [session.id])
precondition(FileManager.default.fileExists(atPath:moved.appendingPathComponent("final.tif").path))
print("Project library checks passed")

// A missing exposure drive must leave the job available after another launch.
let scan = Scan(target:"M 31",camera:"Test",filter:"IRCUT",digest:"test",look:"galaxy",
                reason:"",exposure:30,count:10,flagged:0,duplicates:0,library:nil,issue:nil,
                dark:nil,darkDelta:nil,starNet:false)
let token = UUID()
let missing = root.appendingPathComponent("Disconnected")
let request = ImportRequest(subs:missing.path,work:work.path,digest:scan.digest,
                            look:scan.look,recovery_id:token.uuidString)
let interrupted = InterruptedImport(id:token,folder:work,request:request,scan:scan,stage:"denoise")
precondition(interrupted.sourceSummary == "Disconnected  ·  10 selected exposures")
var addedNight = request
addedNight.parent = work.path
addedNight.excluded = Array(1...9)
let updateJob = InterruptedImport(id:token,folder:work,request:addedNight,scan:scan)
precondition(updateJob.sourceSummary.hasSuffix("1 new exposure"))
remaining.projects.interrupted = [interrupted]
remaining.projects.active = session.id
precondition(remaining.persistProjects())
let retry = Library(indexFile:index)
retry.launch([])
precondition(retry.current == nil && !retry.busy)
retry.resumeImport(retry.projects.interrupted!.first!)
wait { !retry.busy }
precondition(retry.error?.contains("source is unavailable") == true && retry.job == nil)
precondition(retry.error?.contains(missing.path) == true)
try FileManager.default.createDirectory(at:missing,withIntermediateDirectories:false)
try interrupted.checkRecoveryFiles()
// A backend announcement is not a diagnosis when the helper disappears.
for signalled in [true, false] {
    let message = Engine.processingFailure("denoise backend: CoreML (load 7s)", denoising:true, signalled:signalled)
    precondition(message.contains("resume processing") && !message.contains("CoreML"))
}
precondition(Engine.processingFailure("Cannot write image", denoising:true, signalled:false) == "Cannot write image")
precondition(Engine.processingFailure("Reading frames", denoising:false, signalled:true).contains("logs"))
// Inject a helper failure without crashing the test process. A retry must
// preserve the complete request and use the same validated recovery path.
precondition(DenoiseAbort.matches("MPSGraphTensorData.mm:266: shape.count = 0 != strides.count = 4"))
precondition(!DenoiseAbort.matches("MPSGraphTensorData.mm: another error"))
precondition(!DenoiseAbort.matches("shape.count = 0 != strides.count = 4"))
do {
    var attempts = [ImportRequest]()
    var retries = 0
    try interrupted.process(resume:false, handle:OperationHandle(), onRetry:{ retries += 1 }) { payload in
        attempts.append(payload)
        if attempts.count == 1 { throw DenoiseAbort() }
    }
    precondition(retries == 1 && attempts.count == 2)
    precondition(attempts[0].resume == false && attempts[1].resume == true)
    var expected = request
    expected.resume = true
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    let actualBytes = try encoder.encode(attempts[1])
    let expectedBytes = try encoder.encode(expected)
    precondition(actualBytes == expectedBytes)

    attempts.removeAll()
    do {
        try interrupted.process(resume:true, handle:OperationHandle(), onRetry:{}) { payload in
            attempts.append(payload)
            throw DenoiseAbort()
        }
        preconditionFailure("Repeated failure hidden")
    } catch is DenoiseAbort { precondition(attempts.count == 2) }

    let cancelled = OperationHandle()
    do {
        try interrupted.process(resume:false, handle:cancelled, onRetry:{ preconditionFailure() }) { _ in
            cancelled.cancel()
            throw DenoiseAbort()
        }
        preconditionFailure("Cancelled operation restarted")
    } catch is CancellationError {}
    do {
        try interrupted.process(resume:false, handle:OperationHandle(), onRetry:{ preconditionFailure() }) { _ in
            throw CocoaError(.fileWriteOutOfSpace)
        }
        preconditionFailure("Disk error hidden")
    } catch let error as CocoaError { precondition(error.code == .fileWriteOutOfSpace) }

    var singleRequest = request
    singleRequest.image_mode = "linear"
    let single = InterruptedImport(id:token, folder:work, request:singleRequest, scan:scan)
    do {
        try single.process(resume:false, handle:OperationHandle(), onRetry:{ preconditionFailure() }) { _ in
            throw DenoiseAbort()
        }
        preconditionFailure("Single-image import restarted")
    } catch is DenoiseAbort {}
    print("Bounded Core ML recovery and cancellation passed")
}
func recoveryWithDark(skip: Bool) -> InterruptedImport {
    var payload = request
    payload.library = root.appendingPathComponent("Missing darks").path
    payload.skip_dark = skip
    return InterruptedImport(id:token,folder:work,request:payload,scan:scan,stage:"denoise")
}
do {
    try recoveryWithDark(skip:false).checkRecoveryFiles()
    preconditionFailure("Missing calibration ignored")
} catch { precondition(error.localizedDescription.contains("calibration")) }
try recoveryWithDark(skip:true).checkRecoveryFiles()
let again = Library(indexFile:index)
precondition(again.projects.interrupted?.first?.stage == "denoise")
again.forgetImport(token)
precondition(Library(indexFile:index).projects.interrupted?.isEmpty == true)
let intact = try Data(contentsOf:work.appendingPathComponent("final.tif"))
precondition(intact == original)
print("Comparison and recovery checks passed")

// macos/test.sh redirects all helper paths into this test's private directory.
let welcome = Library()
let suite = "darkroom.setup.tests." + UUID().uuidString
let prefs = UserDefaults(suiteName:suite)!
defer { prefs.removePersistentDomain(forName:suite) }
welcome.start([],discoverIn:nil,preferences:prefs)
wait { !welcome.busy }
let missingFiles = welcome.setup!.report!
precondition(missingFiles.missing.map(\.id) == ["bge", "denoise", "color"])
precondition(missingFiles.star == "missing" && !missingFiles.ready)
precondition(missingFiles.downloadLabel.contains("696"))
precondition(!welcome.drop([work]))
welcome.leaveSetup()
precondition(!prefs.bool(forKey:"completedSetupV1"))
welcome.checkSetup()
wait { !welcome.busy }
let home = root.appendingPathComponent("home")
let bge = home.appendingPathComponent("background/model.onnx")
precondition(missingFiles.files.first?.path == bge.path)
// Only a newly created partial belonging to the exited downloader is disposable.
let setupFile = missingFiles.files[0]
let parentDir = bge.deletingLastPathComponent()
try FileManager.default.createDirectory(at:parentDir,withIntermediateDirectories:true)
let prior = parentDir.appendingPathComponent(".model.onnx.123.aaaaaaaa.tmp")
try Data([1]).write(to:prior)
let parts = setupFile.modelPartials
let partial = parentDir.appendingPathComponent(".model.onnx.123.31f05acb.tmp")
let concurrent = parentDir.appendingPathComponent(".model.onnx.1234.31f05acb.tmp")
let unrelated = parentDir.appendingPathComponent(".model.onnx.123.original.tmp")
let setupLink = parentDir.appendingPathComponent(".model.onnx.123.00000001.tmp")
let directory = parentDir.appendingPathComponent(".model.onnx.123.00000002.tmp")
for url in [partial, concurrent, unrelated] { try Data([2]).write(to:url) }
try FileManager.default.createSymbolicLink(at:setupLink,withDestinationURL:prior)
try FileManager.default.createDirectory(at:directory,withIntermediateDirectories:false)
setupFile.discardPartial(from:123,preserving:parts)
precondition(!FileManager.default.fileExists(atPath:partial.path))
for url in [prior, concurrent, unrelated, setupLink, directory] {
    precondition(FileManager.default.fileExists(atPath:url.path))
}
// Create a conflict after inspection. The downloader must fail before opening a connection.
try FileManager.default.createDirectory(at:bge,withIntermediateDirectories:true)
welcome.downloadSetup()
wait { !welcome.busy }
precondition(welcome.setup?.failure?.contains("Check again") == true && welcome.setup?.downloading == nil)
try FileManager.default.removeItem(at:bge)
let bad = Data("damaged".utf8)
try bad.write(to:bge)
let db = home.appendingPathComponent("colour")
for part in ["osc_sensors","wb_refs"] {
    try FileManager.default.createDirectory(at:db.appendingPathComponent(part),withIntermediateDirectories:true)
}
welcome.checkSetup()
wait { !welcome.busy }
let invalid = welcome.setup!.report!
precondition(invalid.files.map(\.state) == ["invalid","missing","invalid"])
let retained = try Data(contentsOf:bge)
precondition(retained == bad)
let verified = missingFiles.files.map { SetupFile(id:$0.id,state:"ready",path:$0.path,bytes:$0.bytes) }
welcome.setup?.report = SetupReport(gpu:nil,runtime:true,star:"missing",files:verified)
welcome.leaveSetup()
precondition(prefs.bool(forKey:"completedSetupV1"))
let returning = Library()
returning.start([work],discoverIn:nil,preferences:prefs)
wait { !returning.busy }
precondition(returning.setup == nil && returning.current?.id == session.id)
returning.stopPreview()
print("First-launch checks passed")

let timed = Info(values:[:],presets:[:],target:"M42",camera:nil,look:nil,subs:nil,count:31,exposure:30)
precondition(timed.integration == "15m 30s")
precondition(Info.exposureTime(330) == "5m 30s" && Info.exposureTime(0) == nil)
precondition(WorkProgress.elapsed(.infinity) == "—")
precondition(WorkProgress.elapsed(0) == "0:00:00")
precondition(WorkProgress.elapsed(3661) == "1:01:01")
for invalid in ["tiles 1 0", "tiles -1 5", "rows 8 7", "frames 2", "unknown 1 2", "tiles 1 2 extra"] {
    precondition(WorkProgress(invalid) == nil)
}
var processing = ImportJob(request:ImportRequest(subs:root.path),stage:"stack",destination:root)
precondition(processing.spokenStep(0,current:3).hasSuffix(", Complete"))
precondition(processing.spokenStep(3,current:3) == "Reducing noise, In progress")
precondition(processing.spokenStep(4,current:3).hasSuffix(", Waiting"))
processing.update(WorkProgress("frames 8 10")!)
processing.update(WorkProgress("frames 6 10")!)
precondition(processing.progress?.done == 8)
processing.update(WorkProgress("rows 2 8")!)
processing.update(WorkProgress("tiles 8 200")!)
precondition(processing.progress?.fraction == 0.25)
processing.stage = "denoise"
processing.update(WorkProgress("tiles 8 200")!)
precondition(processing.progress?.fraction == 0.04)
precondition(processing.progress?.detail == "8 of 200 tiles  ·  4%")
processing.update(WorkProgress("tiles 0 144")!)
precondition(processing.progress?.startingDenoise == true)
precondition(processing.progress?.detail == "Processing the first tiles…")
precondition(WorkProgress("frames 0 20")?.startingDenoise == false)
print("Processing progress checks passed")

// The Open panel must inspect exposure folders before trying to load final.tif.
let inputs = root.appendingPathComponent("Night one")
try FileManager.default.createDirectory(at:inputs,withIntermediateDirectories:false)
let opener = Library()
opener.openSelection([inputs])
precondition(opener.job?.request.subs == inputs.path && !opener.opening)
wait { !opener.busy }
precondition(opener.error?.contains("Light") == true)
precondition(opener.error?.hasPrefix("Error:") == false)
opener.openSelection([work, inputs])
precondition(!opener.busy && opener.error?.contains("one exposure folder") == true)
opener.error = nil
opener.openSelection([work])
wait { !opener.busy }
precondition(opener.current?.id == session.id && opener.job == nil)

// The preview helper samples a complete RGB FITS, flips bottom-up rows and
// ignores stale results from stopped jobs. No models or real photos needed.
let cards = ["SIMPLE  =                    T", "BITPIX  =                  -32",
             "NAXIS   =                    3", "NAXIS1  =                  513",
             "NAXIS2  =                   64", "NAXIS3  =                    3", "END"]
let header = cards.map { $0.padding(toLength:80,withPad:" ",startingAt:0) }.joined()
var source = Data(header.padding(toLength:2880,withPad:" ",startingAt:0).utf8)
let product = inputs.appendingPathComponent("stretched.fit")
try source.write(to:product)
let incomplete = try? Engine.stagePreview(inputs,"stretch",OperationHandle())
precondition(incomplete == nil)
for _ in 0..<3 {
    for y in 0..<64 {
        var value = Float(y < 32 ? 0.1 : 0.9).bitPattern.bigEndian
        let bytes = withUnsafeBytes(of:&value) { Data($0) }
        for _ in 0..<513 { source.append(bytes) }
    }
}
try source.write(to:product)
let picture = try Engine.stagePreview(inputs,"stretch",OperationHandle())
let pixels = NSBitmapImageRep(data:picture)!
precondition(pixels.pixelsWide == 257 && pixels.pixelsHigh == 32)
precondition(pixels.colorAt(x:30,y:4)!.redComponent > 0.8 && pixels.colorAt(x:30,y:27)!.redComponent < 0.2)
// Unlabelled data takes SPCC's visual orientation only when calibration is
// planned. An explicit row order always wins, including for linear imports.
for stage in ["stack", "bge"] {
    let path = inputs.appendingPathComponent(stage == "stack" ? "stack.fit" : "bge.fits")
    for (order, beforeColor, brightTop) in [(nil as String?,true,false), (nil,false,true),
                                             ("BOTTOM-UP",true,true), ("TOP-DOWN",false,false)] {
        var fixture = source
        if let order {
            let tag = "ROWORDER= '\(order)'".padding(toLength:80,withPad:" ",startingAt:0)
            let end = (cards.count - 1) * 80
            fixture.replaceSubrange(end..<end+80,with:tag.utf8)
            fixture.replaceSubrange(end+80..<end+83,with:"END".utf8)
        }
        try fixture.write(to:path)
        let jpeg = try Engine.stagePreview(inputs,stage,OperationHandle(),beforeColor:beforeColor)
        let preview = NSBitmapImageRep(data:jpeg)!
        let top = preview.colorAt(x:30,y:4)!.redComponent
        let bottom = preview.colorAt(x:30,y:27)!.redComponent
        precondition(brightTop ? top > bottom : bottom > top)
    }
}
let monitor = Library(), owner = OperationHandle()
monitor.job = processing
monitor.job?.stage = nil
monitor.job?.excluded = [1]
precondition(!monitor.drop([work]) && monitor.job?.excluded == [1])
monitor.job?.stage = "finish"
monitor.importing = owner
monitor.previewInput(for:"finish",folder:inputs,owner:owner)
wait { monitor.job?.stageImage != nil }
precondition(monitor.job?.stageCaption == "Stretched image")
monitor.cancelImport()
monitor.previewInput(for:"color",folder:inputs,owner:owner)
precondition(monitor.stagePreviewHandle?.cancelled == true)
print("Open routing, preview sampling, orientation and cancellation passed")


// Independent scenarios reuse this synthetic folder. Install their starting
// history and reopen it so each writer holds the current on-disk revision.
func fixtureSession(_ item:Session) throws -> Session {
    try History(entries:[item.values]).save(item.historyFile)
    return try Session(item.id)
}
// Hold the library busy past the coalescing deadline, as when opening
// an unavailable recent project. No extra interaction should be required.
do {
    let switching = Library()
    switching.current = try fixtureSession(session)
    switching.adjust("sat",to:1.8,in:0...3)
    wait { !switching.previewing }
    switching.adjust("sat",to:1.6,in:0...3)
    switching.busy = true
    RunLoop.current.run(until:Date().addingTimeInterval(0.30))
    precondition(switching.pending != nil && !switching.canFrame)
    switching.busy = false
    wait { !switching.previewing }
    precondition(switching.canFrame && switching.current?.rendered?["sat"] == 1.6)
    let expected = try Engine.render(work,edits:switching.current!.values)
    precondition(switching.current?.preview == expected)
    let recovered = root.appendingPathComponent("after-switch.tif")
    switching.writeExport(to:recovered,jpeg:false,reveal:false)
    wait { !switching.busy }
    let exported = try Data(contentsOf:recovered)
    precondition(exported == expected)
    switching.adjust("sat",to:1.4,in:0...3)
    switching.openProjects([root.appendingPathComponent("missing-project")])
    wait { !switching.busy }
    precondition(switching.error != nil && switching.current?.id == session.id)
    switching.adjust("sat",to:1.3,in:0...3)
    wait { !switching.previewing }
    precondition(switching.current?.rendered?["sat"] == 1.3 && switching.canFrame)
    switching.adjust("sat",to:1.2,in:0...3)
    switching.busy = true
    switching.busy = false
    switching.stopPreview()
    RunLoop.current.run(until:Date().addingTimeInterval(0.25))
    precondition(!switching.previewing && switching.previewHandle == nil)

    let other = root.appendingPathComponent("other-project",isDirectory:true)
    try FileManager.default.createDirectory(at:other,withIntermediateDirectories:false)
    for file in ["stretched.tif", "final.tif", "darkroom.toml"] {
        try FileManager.default.copyItem(at:work.appendingPathComponent(file),to:other.appendingPathComponent(file))
    }
    switching.adjust("sat",to:1.1,in:0...3)
    switching.openProjects([other])
    wait { !switching.busy && !switching.previewing }
    RunLoop.current.run(until:Date().addingTimeInterval(0.25))
    precondition(switching.current?.id == projectID(other) && switching.current?.preview == nil)
    precondition(switching.canFrame)
    print("Pending preview recovery, export and project switch checks passed")
}
let edits = Library()
edits.current = try fixtureSession(cropped)
let frameBefore = cropped.values.filter { noCrop[$0.key] != nil }
edits.adjust("sat",to:2.236,in:0...3)
precondition(edits.current?.values["sat"] == 2.24)
edits.adjust("sat",to:5,in:0...3)
precondition(edits.current?.values["sat"] == 3)
edits.edit(edits.current!.withoutAdjustments)
precondition(edits.current?.adjustmentCount == 0)
precondition(edits.current!.values.filter { noCrop[$0.key] != nil } == frameBefore)
edits.step(-1)
precondition(edits.current?.values["sat"] == 3)
edits.stopPreview()

let rawFolder = root.appendingPathComponent("Raw")
try FileManager.default.createDirectory(at:rawFolder,withIntermediateDirectories:false)
edits.projects.visit(cropped)
edits.projects.recent[0].source = rawFolder.path
let link = root.appendingPathComponent("linked")
try FileManager.default.createSymbolicLink(at:link,withDestinationURL:rawFolder)
let policy = ExportDestination(edits)
for protected in [work,rawFolder,link] {
    do { try policy.check(protected); preconditionFailure("Unsafe export destination") }
    catch { precondition(error.localizedDescription.contains("outside")) }
}
let target = try policy.suggested(in:root,name:"M/31",jpeg:true)
precondition(target.lastPathComponent == "M-31-edit.jpg")
try original.write(to:target.deletingPathExtension().appendingPathExtension("jpeg"))
let nextExport = try policy.suggested(in:root,name:"M/31",jpeg:true)
precondition(nextExport.lastPathComponent == "M-31-edit-2.jpg")
let precise = try policy.suggested(in:root,name:"M/31",jpeg:false)
precondition(precise.lastPathComponent == "M-31-edit.tif")
print("Precision edits, crop retention and export destination checks passed")

// Positions are in points, but 100% means one physical pixel per source pixel.
let photoSize = CGSize(width:2000,height:1200)
let viewport = CGSize(width:500,height:300)
var camera = CanvasPosition()
camera.magnify(2,at:CGPoint(x:350,y:100),image:photoSize,viewport:viewport,scale:2)
precondition(camera.zoom == 1 && camera.offset == CGSize(width:-100,height:50))
camera.magnify(0.5,at:CGPoint(x:350,y:100),image:photoSize,viewport:viewport,scale:2)
precondition(camera.zoom == 0.5 && camera.offset == .zero)
precondition(CanvasPosition.bounded(CGSize(width:999,height:-999),image:photoSize,viewport:viewport,ratio:0.5) == CGSize(width:250,height:-150))
camera.magnify(100,at:.zero,image:photoSize,viewport:viewport,scale:2)
precondition(camera.zoom == 8)
let versions = Library()
versions.current = try fixtureSession(cropped)
versions.refresh()
wait { versions.canFrame }
precondition(versions.saveVersion("  Portrait  "))
precondition(!versions.saveVersion("portrait"))
versions.error = nil
let saved = versions.current!.history.versions!.first!
precondition(saved.name == "Portrait")
versions.edit(cropped.initial)
wait { versions.canFrame }
let reopened = try Session(work)
precondition(reopened.history.versions?.first?.id == saved.id)
versions.current = reopened
versions.restoreVersion(saved.id)
wait { versions.canFrame }
precondition(versions.current?.values == cropped.values && versions.shown?.size == framing.box.size)
versions.step(-1)
precondition(versions.current?.values == cropped.initial)
versions.step(1)
wait { versions.canFrame }
versions.openLooks()
wait { versions.thumbnails.count == Look.allCases.count }
for look in Look.allCases {
    precondition(look.settings(cropped)["cropX"] == 32)
    precondition(versions.thumbnails[look]?.size == framing.box.size)
}
precondition(versions.current?.values == cropped.values)
versions.applyLook(.vivid)
wait { versions.canFrame }
precondition(versions.current?.values == Look.vivid.settings(cropped))
versions.closeLooks()
var many = versions.current!.history
for i in 0..<110 { many.record(["mid": Double(i)]) }
precondition(many.versions?.first?.settings == cropped.values)
let unchanged = try Data(contentsOf:work.appendingPathComponent("final.tif"))
precondition(unchanged == original)
print("Canvas, presets and saved versions passed")

// A version change must not replace the focused control as SwiftUI redraws.
let versionButton = VersionPicker.PickerButton(frame:.zero,pullsDown:true)
versionButton.addItem(withTitle:"Versions")
versionButton.library = versions
let versionMenu = versionButton.menu!
versionButton.menuNeedsUpdate(versionMenu)
versionButton.menuNeedsUpdate(versionMenu)
precondition(versionMenu.items.last?.representedObject as? UUID == saved.id)
precondition(versionMenu.numberOfItems == 4)
versionMenu.performActionForItem(at:3)
wait { versions.canFrame }
precondition(versions.current?.values == saved.settings)
print("Version menu passed")

// A provisional full-resolution render must leave the session untouched.
let measurement = try Engine.analyze(original,handle:OperationHandle())
precondition(measurement.upper > measurement.median)
let advice = Analysis(median:0.12,upper:0.84,bright:0.012,clipped:0.003,scatter:0.009)
let suggestions = advice.suggestions(for:session.initial)
precondition(suggestions.map(\.id) == ["hdr","chroma"])
precondition(Analysis(median:0,upper:0,bright:0,clipped:0,scatter:nil).suggestions(for:session.initial).isEmpty)
precondition(measurement.regions["Highlights"] == [0,0,96,96])
var guided = Analysis(median:0.12,upper:0.52,bright:0,clipped:0,scatter:0.006,
                      regions:["Detail":[40,100,256,256]],treatments:["subjectLight":0.18])
let zoomed = guided.position("Detail",size:CGSize(width:600,height:800),scale:2)
precondition(zoomed.zoom == 1 && zoomed.offset == CGSize(width:66,height:86))
let starting = session.initial.merging(["cropX":10,"skyLight":0.3]) { _,new in new }
let lift = guided.suggestions(for:starting).first { $0.id == "subjectLight" }!
let gentle = lift.settings(from:starting,gentle:true)
precondition(gentle["subjectLight"] == 0.09 && gentle["cropX"] == 10 && gentle["skyLight"] == 0.3)
precondition(!guided.suggestions(for:gentle).contains { $0.id == "subjectLight" })
let testLibrary = Library()
testLibrary.current = try fixtureSession(session)
let proposed = session.initial.merging(["hdr":0.3]) { _, new in new }
let provisional = try Engine.render(work, edits:proposed)
precondition(testLibrary.current?.preview == nil && testLibrary.current?.values == session.initial)
let prepared = try PreviewFrame(provisional)
testLibrary.acceptPreview(prepared,settings:proposed,source:session)
precondition(testLibrary.shown === prepared.image)
precondition(testLibrary.current?.preview == provisional && !testLibrary.previewing)
precondition(testLibrary.current?.history.index == 1)
testLibrary.acceptPreview(try PreviewFrame(original),settings:gentle,source:session)
precondition(testLibrary.shown === prepared.image)
precondition(testLibrary.current?.preview == provisional && testLibrary.current?.values == proposed)
testLibrary.step(-1)
precondition(testLibrary.current?.preview == nil && testLibrary.current?.values == session.initial)

func light(_ timestamp: String?) -> LightFrame {
    LightFrame(file:"Light_test.fit",date_obs:timestamp,fwhm:2,roundness:0.95,bkg:0.02,stars:100,flags:[])
}
let nights = LightFrame.sessions([light("2026-01-02T00:01:00.123"),light("2026-01-01T23:59:00"),
                                  light(nil),light("2026-01-03T02:00:00")])
precondition(nights.map(\.indices) == [[1,0],[3],[2]])
let legacyImport = try JSONDecoder().decode(ImportRequest.self,from:Data(#"{"subs":"test"}"#.utf8))
precondition(legacyImport.mode == nil && legacyImport.excluded == nil)
let batch = ImportRequest(subs:"test",group:"M31",mode:StackMode.detail.rawValue,excluded:[2,5])
let roundTrip = try JSONDecoder().decode(ImportRequest.self,from:JSONEncoder().encode(batch))
precondition(roundTrip.excluded == [2,5] && roundTrip.mode == "detail")
print("Observing sessions and selection recovery passed")

let nextFolder = root.appendingPathComponent("Next revision")
try FileManager.default.copyItem(at:work,to:nextFolder)
let originalHistory = try Data(contentsOf:session.historyFile)
var revision = try Session(nextFolder)
let inheritedMid = revision.initial["mid"] == 0.33 ? 0.41 : 0.33
try revision.inherit(["mid":inheritedMid,"cropX":20,"cropW":50,"unknown":1])
precondition(revision.history.index == 1 && revision.transferableEdits == ["mid":inheritedMid])
precondition(revision.values["cropW"] == 0 && revision.history.versions == nil)
let restoredRevision = try Session(nextFolder)
precondition(restoredRevision.values == revision.values)
let previousHistory = try Data(contentsOf:session.historyFile)
precondition(originalHistory == previousHistory)
let revisionLibrary = Library()
revisionLibrary.activate(revision)
wait { revisionLibrary.canFrame }
revisionLibrary.step(-1)
precondition(revisionLibrary.current?.values == revision.initial)
print("Independent revision edits and crop reset passed")

// Reopening a parent must retain navigation back to the new revision.
// Protect both source folders after a cold library reload.
let earlierLights = root.appendingPathComponent("Earlier lights",isDirectory:true)
let laterLights = root.appendingPathComponent("Later lights",isDirectory:true)
let lineage = ["import":["ancestors":[session.id.path],"roots":[earlierLights.path,laterLights.path]]]
try JSONEncoder().encode(lineage).write(to:nextFolder.appendingPathComponent(".darkroom-import.json"))
let linked = try Session(nextFolder)
let lineageIndex = root.appendingPathComponent("Living.plist")
let timeline = Library(indexFile:lineageIndex)
timeline.activate(linked)
precondition(linked.revision == 2 && timeline.relatedStacks == [session.id])
timeline.activate(session)
precondition(timeline.relatedStacks == [linked.id])
let cold = Library(indexFile:lineageIndex)
cold.activate(session)
precondition(cold.relatedStacks == [linked.id])
precondition(cold.projects.recent.first(where:{ $0.id == linked.id })?.revisionDetails.hasPrefix("Revision 2") == true)
for directory in [earlierLights,laterLights] {
    do {
        try ExportDestination(cold).check(directory)
        fatalError("Allowed export into an observation folder")
    } catch { precondition((error as NSError).code == 2) }
}
print("Revision navigation and source protection passed")

// A scoped edit can travel through the CLI without disclosing the project path.
let agentLibrary = Library()
agentLibrary.current = try fixtureSession(cropped)
agentLibrary.refresh()
wait { agentLibrary.canExport }
let snap = try AgentSnapshot(cropped)
let snapshotFolder = try snap.write(in:root)
precondition(!String(decoding:snap.manifest,as:UTF8.self).contains(root.path))
let proposalURL = root.appendingPathComponent("proposal.json")
let candidate = Process()
candidate.executableURL = root.appendingPathComponent("darkroom-cli")
candidate.arguments = ["agent","--session",snapshotFolder.path,"--proposal",proposalURL.path]
let requestPipe = Pipe()
candidate.standardInput = requestPipe
candidate.standardOutput = FileHandle.nullDevice
try candidate.run()
let call: [String:Any] = ["name":"darkroom_propose","arguments":[
    "name":"Faint arms","settings":["subjectLight":0.25,"subjectDetail":0.45,"curveGreen1":0.2,"maskMode":1.0],"revision":snap.revision] as [String:Any]]
try requestPipe.fileHandleForWriting.write(contentsOf:JSONSerialization.data(withJSONObject:call))
requestPipe.fileHandleForWriting.closeFile()
candidate.waitUntilExit()
precondition(candidate.terminationStatus == 0)
let proposalData = try Data(contentsOf:proposalURL)
let proposal = try AgentSnapshot(cropped).validate(proposalData)
precondition(proposal.settings["subjectDetail"] == 0.45 && proposal.settings["curveGreen1"] == 0.2 && proposal.settings["maskMode"] == 1)
let proposedValues = cropped.values.merging(proposal.settings) { _,v in v }
precondition(agentLibrary.saveVersion(proposal.name,settings:proposedValues))
precondition(agentLibrary.current?.values == cropped.values)
let resumedCandidate = try Session(work)
precondition(resumedCandidate.history.versions?.first?.settings == proposedValues)
precondition(resumedCandidate.history.versions?.first?.name == "Faint arms")
var changedAgentSession = cropped
changedAgentSession.values["skyLight"] = 0.5
let changedSnapshot = try AgentSnapshot(changedAgentSession)
precondition((try? changedSnapshot.validate(proposalData)) == nil)
print("Agent handoff, version persistence and stale edit checks passed")

// One explicit grant follows this edit only. The app owns the version inbox.
let shared = AgentAccess(cropped)
try shared.publish(snap,title:"Test field",parent:AgentSnapshot.parent(cropped))
precondition(shared.grant?.revision == snap.revision)
let incoming = Process()
incoming.executableURL = root.appendingPathComponent("darkroom-cli")
incoming.arguments = ["agent","--library",AgentAccess.root.path,"--allow-proposals"]
let incomingPipe = Pipe()
incoming.standardInput = incomingPipe
incoming.standardOutput = FileHandle.nullDevice
try incoming.run()
let sharedCall: [String:Any] = ["name":"darkroom_propose","arguments":[
    "project":shared.folder.lastPathComponent,"name":"Gentle sky","settings":["skyColor":-0.3],"revision":snap.revision] as [String:Any]]
try incomingPipe.fileHandleForWriting.write(contentsOf:JSONSerialization.data(withJSONObject:sharedCall))
incomingPipe.fileHandleForWriting.closeFile()
incoming.waitUntilExit()
precondition(incoming.terminationStatus == 0 && shared.pending?.name == "Gentle sky")
versionButton.library = agentLibrary
versionButton.menuNeedsUpdate(versionMenu)
guard let offer = versionMenu.items.firstIndex(where:{ $0.title.contains("Gentle sky") }) else { fatalError("No shared proposal") }
versionMenu.performActionForItem(at:offer)
wait { !agentLibrary.busy }
precondition(agentLibrary.current?.values == cropped.values && shared.pending == nil)
precondition(agentLibrary.current?.history.versions?.first?.settings["skyColor"] == -0.3)
agentLibrary.edit(proposedValues)
wait { agentLibrary.canExport && shared.grant?.revision != snap.revision }
agentLibrary.stopSharing([shared.folder])
wait { !agentLibrary.busy }
precondition(shared.grant == nil && !FileManager.default.fileExists(atPath:shared.folder.appendingPathComponent("base.tif").path))
print("Agent sharing, Versions inbox, refresh and revocation passed")

for (type, format) in [(NSBitmapImageRep.FileType.tiff,"TIFF"), (.png,"PNG"), (.jpeg,"JPEG")] {
    let source = root.appendingPathComponent("Andromeda Ω." + format.lowercased())
    let bytes = bitmap.representation(using:type,properties:[:])!
    try bytes.write(to:source)
    let importer = Library()
    precondition(importer.drop([source]))
    wait { !importer.busy }
    guard let scan = importer.job?.scan else { fatalError(importer.error ?? "Missing image review") }
    precondition(scan.imageFormat == format && scan.width == 96 && scan.height == 96)
    precondition(scan.displayOnly == (format != "TIFF"))
    importer.job?.destination = root
    importer.job?.request.image_mode = "display"
    precondition(importer.job?.stages.map { $0.0 } == ["finish"])
    importer.process()
    wait { !importer.busy }
    guard let photo = importer.current else { fatalError(importer.error ?? "Import failed") }
    precondition(photo.info.nativeProject == false && photo.scan?.imageFormat == format)
    if format == "PNG" {
        // Reopen the index as it stood immediately before the library update.
        let checkpoint = try Data(contentsOf:photo.id.appendingPathComponent(".darkroom-import.json"))
        let marker = try JSONSerialization.jsonObject(with:checkpoint) as! [String:Any]
        let identity = marker["import"] as! [String:Any]
        let id = UUID(uuidString:identity["id"] as! String)!
        var job = ImportRequest(subs:source.path,work:photo.id.path,digest:scan.digest)
        job.recovery_id = id.uuidString
        job.image_mode = "display"
        let pending = InterruptedImport(id:id,folder:photo.id,request:job,scan:scan,adjustments:["mid":0.37])
        let index = root.appendingPathComponent("Interrupted.plist")
        let offline = Library(indexFile:index)
        offline.projects.interrupted = [pending]
        precondition(offline.persistProjects())
        let before = try Data(contentsOf:index)
        try FileManager.default.removeItem(at:source)
        let restarted = Library(indexFile:index)
        restarted.openProjects([photo.id])
        wait { !restarted.busy }
        precondition(restarted.recoveryPreview?.id == id, restarted.error ?? "No recovery preview")
        precondition(restarted.current == nil && restarted.projects.recent.isEmpty)
        precondition(restarted.projects.interrupted?.first?.adjustments == ["mid":0.37])
        let unchanged = try Data(contentsOf:index)
        precondition(before == unchanged)
        try bytes.write(to:source)
    }
    // The Mac presents the loaded TIFF, including when the project is reopened
    // manually after an interrupted import. Never silently accept stale bytes.
    let record = photo.id.appendingPathComponent("logs/finish.params.json")
    let saved = try Data(contentsOf:record)
    try Data(#"{"stage":"finish","incomplete":true}"#.utf8).write(to:record)
    precondition((try? Session(photo.id)) == nil)
    try saved.write(to:record)
    let finished = photo.id.appendingPathComponent("final.tif")
    var recordCopy = try JSONSerialization.jsonObject(with:saved) as! [String:Any]
    var fingerprints = recordCopy["finals"] as! [String:[String:Any]]
    fingerprints["final.tif"]?["sha256"] = String(repeating:"0",count:64)
    recordCopy["finals"] = fingerprints
    try JSONSerialization.data(withJSONObject:recordCopy).write(to:record)
    precondition((try? Session(photo.id)) == nil)
    try saved.write(to:record)
    let restored = try Session(photo.id)
    precondition(restored.original == photo.original && FileManager.default.fileExists(atPath:finished.path))
    precondition(!FileManager.default.fileExists(atPath:photo.id.appendingPathComponent("stack.fit").path))
    let after = try Data(contentsOf:source)
    precondition(after == bytes)
}
print("Standalone TIFF, JPEG and PNG imports passed")

// Exercise the real SwiftUI renderer and metadata-free JPEG encoder.
let skyFixture = SkyMap(width:640,height:480,scale:2,checked:8,matched:7,recovered:nil,
    constellation:"Test",lines:[SkyMap.Segment(kind:"figure",points:[[0,0],[300,300]])],
    objects:[SkyMap.Object(id:"Object",name:"Object",kind:"Galaxy",x:120,y:180,mag:nil)])
let plate = SkyPlate(map:skyFixture,image:session.image,objects:skyFixture.objects,
                     lines:true,selected:nil,zoom:1,unit:1,pick:{ _ in })
let tags = plate.labels(2,CGPoint(x:10,y:20),CGRect(x:0,y:0,width:1280,height:960))
precondition(tags.count == 1 && tags[0].point == CGPoint(x:250,y:380))
let skyPixels = try MainActor.assumeIsolated { try plate.renderedTIFF() }
let skyJPEG = try Engine.jpeg(skyPixels)
precondition(pixelImage(skyJPEG)?.size == skyFixture.size)
for tag in ["Exif","ICC_PROFILE","xmpmeta"] {
    precondition(skyJPEG.range(of:Data(tag.utf8)) == nil)
}
print("Sky labels and full-size annotated export passed")

// The bundled Rust executable owns the shared edit contract.
precondition(neutralRegions.count == 27 && automaticDefaults.count == 7)
precondition(!validLocal("maskMode",0.5) && !validLocal("maskRX",-0.01))
precondition(validLocal("curveRGB2",-1) && !validLocal("futureSetting",0))

let recoveryFolder = root.appendingPathComponent("Recovery project")
try FileManager.default.copyItem(at:work,to:recoveryFolder)
let recovery = try Session(recoveryFolder)
var changed = recovery.initial
changed["curveRed2"] = 0.4
let keep = SavedVersion(id:UUID(),name:"Keep this",settings:changed)
try History(entries:[recovery.initial,changed],index:1,versions:[keep]).save(recovery.historyFile)
let broken = Data("{truncated".utf8)
try broken.write(to:recovery.historyFile)
let repaired = try Session(recoveryFolder)
precondition(repaired.history.notice != nil && repaired.values == changed)
precondition(repaired.history.versions?.first?.id == keep.id && repaired.history.canUndo)
let archives = try FileManager.default.contentsOfDirectory(at:recovery.historyFile.deletingLastPathComponent(),includingPropertiesForKeys:nil)
precondition(archives.contains { $0.pathExtension == "recovery" && (try? Data(contentsOf:$0)) == broken })
try FileManager.default.removeItem(at:recovery.historyFile)
let missingPrimary = try Session(recoveryFolder)
precondition(missingPrimary.values == changed)
let movedFolder = root.appendingPathComponent("Renamed project")
try FileManager.default.moveItem(at:recoveryFolder,to:movedFolder)
let movedSession = try Session(movedFolder)
precondition(movedSession.values == changed && movedSession.history.versions?.first?.id == keep.id)
precondition(movedSession.historyFile != recovery.historyFile)
let isolated = root.appendingPathComponent("Separate copy")
try FileManager.default.copyItem(at:movedFolder,to:isolated)
let independent = try Session(isolated)
precondition(independent.values == independent.initial && independent.history.versions == nil)
var incompatible = changed
incompatible["futureSetting"] = 1
let future = SavedVersion(id:UUID(),name:"Future",settings:incompatible)
try History(entries:[changed],versions:[future]).save(movedSession.historyFile)
let unknown = try Session(movedFolder)
precondition(unknown.history.notice != nil && unknown.values == unknown.initial)
let protectedData = try Data(contentsOf:movedSession.historyFile)
try unknown.history.save(movedSession.historyFile)
let preserved = try FileManager.default.contentsOfDirectory(at:movedSession.historyFile.deletingLastPathComponent(),includingPropertiesForKeys:nil)
precondition(preserved.contains { $0.pathExtension == "recovery" && (try? Data(contentsOf:$0)) == protectedData })
print("History repair, preserved versions, rename and copy isolation passed")

let firstRender = try Engine.render(isolated,edits:changed)
let sourceFile = isolated.appendingPathComponent("stretched.tif")
let fileDate = try FileManager.default.attributesOfItem(atPath:sourceFile.path)[.modificationDate] as! Date
bitmap.bitmapData![0] = 250
let replacement = bitmap.representation(using:.tiff,properties:[:])!
try replacement.write(to:sourceFile)
try FileManager.default.setAttributes([.modificationDate:fileDate],ofItemAtPath:sourceFile.path)
let differentRender = try Engine.render(isolated,edits:changed)
precondition(differentRender != firstRender)
try original.write(to:sourceFile)
let freshHandle = OperationHandle()
let lastRender = try Engine.render(isolated,edits:changed,handle:freshHandle)
freshHandle.cancel()
let directWorker = root.appendingPathComponent("worker-check")
try PreviewWorker.shared.render(isolated,to:directWorker,edits:changed,handle:nil)
let cachedRender = try Data(contentsOf:directWorker.appendingPathComponent("preview.tif"))
precondition(firstRender == lastRender && lastRender == cachedRender)
precondition(!FileManager.default.fileExists(atPath:directWorker.appendingPathComponent("preview.jpg").path))
print("Shared renderer, same-date replacement and completed cancellation passed")
let staleSession = try Session(isolated)
try History(entries:[independent.initial,changed],index:1).save(independent.historyFile)
do {
    try staleSession.history.save(staleSession.historyFile)
    fatalError("Overwrote another session's edit")
} catch {}
let intactSession = try Session(isolated)
precondition(intactSession.values == changed)
print("Stale history write rejected")

try testLibraryRecovery(root)
try testHistoryRecovery(root)
