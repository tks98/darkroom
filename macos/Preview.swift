import Foundation

struct EditContract:Decodable {
    struct Control:Decodable {
        let minimum,maximum,`default`:Double
        let integer,tone:Bool
        func accepts(_ value:Double) -> Bool {
            value >= minimum && value <= maximum && (!integer || value.rounded() == value)
        }
    }
    let version:Int
    let controls:[String:Control]

    static let shared:EditContract? = {
        guard let data = try? Engine.request(nil),
              let contract = try? JSONDecoder().decode(Self.self,from:data),
              contract.version == 1, !contract.controls.isEmpty else {return nil}
        return contract
    }()
}

let neutralRegions:Settings = EditContract.shared?.controls.mapValues { $0.default } ?? [:]
let toneDefaults = neutralRegions.filter { EditContract.shared?.controls[$0.key]?.tone == true }
let automaticDefaults = neutralRegions.filter { toneDefaults[$0.key] == nil }

func validLocal(_ key:String,_ value:Double) -> Bool {
    EditContract.shared?.controls[key]?.accepts(value) == true
}

// Only the active request can cancel this worker. Serialize access even for
// callers outside the editor queue (snapshots, comparisons and recommendations).
final class PreviewWorker {
    private struct Request: Encodable { let work,output:String; let edits:Settings }
    private struct Reply: Decodable { let error:String? }
    static let shared = PreviewWorker()
    private let lock = NSLock()
    private var process:Process?
    private var input:FileHandle?
    private var output:FileHandle?
    private var expiry:DispatchWorkItem?
    private var generation = 0

    private func stop() {
        try? input?.close()
        input=nil
        try? output?.close()
        output=nil
        if let process, process.isRunning { process.terminate() }
        process=nil
    }

    private func start() throws {
        stop()
        let child=Process(),request=Pipe(),response=Pipe()
        child.executableURL=Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("workspace")
        child.arguments=["--preview"]
        child.standardInput=request
        child.standardOutput=response
        child.standardError=FileHandle.nullDevice
        guard fcntl(request.fileHandleForWriting.fileDescriptor,F_SETNOSIGPIPE,1) == 0 else {
            throw CocoaError(.fileWriteUnknown)
        }
        try child.run()
        input=request.fileHandleForWriting
        output=response.fileHandleForReading
        process=child
    }

    func render(_ work:URL,to folder:URL,edits:Settings,handle:OperationHandle?) throws {
        lock.lock()
        defer { lock.unlock() }
        if handle?.cancelled == true { throw CancellationError() }
        expiry?.cancel()
        generation += 1
        let current = generation
        let task=DispatchWorkItem { [weak self] in
            guard let self else {return}
            self.lock.withLock { if self.generation == current {self.stop()} }
        }
        expiry=task
        defer { DispatchQueue.global().asyncAfter(deadline:.now()+30,execute:task) }
        if process?.isRunning != true {try start()}
        guard let process,let input,let output else {throw CocoaError(.fileReadUnknown)}
        var payload=try JSONEncoder().encode(Request(work:work.path,output:folder.path,edits:edits))
        payload.append(10)
        let reply:Reply
        do {
            try input.write(contentsOf:payload)
            handle?.attach(process)
            defer {handle?.detach(process)}
            var bytes=Data()
            // Read a single line without waiting for a persistent pipe to fill.
            var chunk = [UInt8](repeating:0,count:4096)
            while bytes.last != 10 {
                let count = Darwin.read(output.fileDescriptor,&chunk,4096)
                if count < 0 && errno == EINTR {continue}
                guard count > 0,bytes.count+count<=65536 else {throw CocoaError(.fileReadCorruptFile)}
                bytes.append(contentsOf:chunk.prefix(count))
            }
            reply=try JSONDecoder().decode(Reply.self,from:bytes)
        } catch {
            stop()
            throw error
        }
        if handle?.cancelled == true { stop(); throw CancellationError() }
        if let message=reply.error {
            throw NSError(domain:"Darkroom",code:1,userInfo:[NSLocalizedDescriptionKey:message])
        }
    }
}
