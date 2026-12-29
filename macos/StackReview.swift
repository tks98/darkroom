import SwiftUI

enum Inspection {
    case catalog(ExposureCatalog)
    case ready(Scan)
}

struct ExposureCatalog: Decodable {
    struct Group: Decodable, Identifiable {
        struct Info: Decodable {
            let target, camera, filter: String
            let seconds: Double
            let gain: Double?
            let width, height: Int
        }
        let id: String
        let count: Int
        let info: Info
    }
    let groups: [Group]
    let stacks, skipped: Int
}

struct LightFrame: Codable {
    let file: String
    let date_obs: String?
    let fwhm, roundness, bkg: Double?
    let stars: Int
    let flags: [String]

    var warning: String {
        flags.map { ["few-stars":"Few stars","high-fwhm":"Soft","bright-sky":"Bright sky",
                     "trailed":"Trails"][$0] ?? $0 }.joined(separator:" · ")
    }

    func reviewLabel(number: Int) -> String {
        var parts = ["Frame \(number)", flags.isEmpty ? "No warnings" : warning, "\(stars) stars"]
        if let bkg { parts.append(String(format:"Sky %.2f percent", bkg * 100)) }
        if let fwhm { parts.append(String(format:"Width %.2f pixels", fwhm)) }
        if let roundness { parts.append(String(format:"Roundness %.2f", roundness)) }
        if let date_obs { parts.append(String(date_obs.prefix(19)).replacingOccurrences(of:"T",with:" ")) }
        return parts.joined(separator:", ")
    }

    static func sessions(_ frames: [LightFrame]) -> [Observation] {
        // A session can cross midnight. DATE-OBS has no reliable local zone.
        let parser = ISO8601DateFormatter()
        var known = [(Date,Int)](), unknown = [Int]()
        for (index,frame) in frames.enumerated() {
            if let stamp = frame.date_obs, let date = parser.date(from:String(stamp.prefix(19))+"Z") {
                known.append((date,index))
            } else { unknown.append(index) }
        }
        var result = [Observation]()
        var previous: Date?
        for (date,index) in known.sorted(by: { $0.0 < $1.0 }) {
            if previous.map({ date.timeIntervalSince($0) >= 6*3600 }) ?? true {
                result.append(Observation(label:String(parser.string(from:date).prefix(16)).replacingOccurrences(of:"T",with:" ")+" UTC"))
            }
            result[result.count-1].indices.append(index)
            previous = date
        }
        if !unknown.isEmpty { result.append(Observation(label:"Time unknown",indices:unknown)) }
        return result
    }
}

struct Observation {
    let label: String
    var indices = [Int]()
}

enum StackMode: String, CaseIterable {
    case recommended, detail, integration
    var title: String {
        switch self {
        case .recommended: return "Recommended"
        case .detail: return "Maximum detail"
        case .integration: return "Max integration"
        }
    }
    var hint: String {
        switch self {
        case .recommended: return "Balance sharpness and exposure. Keep the best 90% by star size and 90% by roundness."
        case .detail: return "Favour smaller, rounder stars. Keep the best 75% by star size and 85% by roundness."
        case .integration: return "Use all frames that register successfully, even those with softer stars or brighter skies."
        }
    }
}

struct GroupChooser: View {
    @ObservedObject var library: Library
    let catalog: ExposureCatalog
    func choose(_ group: ExposureCatalog.Group) {
        library.job?.request.group = group.id
        library.inspect()
    }
    var body: some View {
        VStack(alignment:.leading,spacing:12) {
            Text("Choose exposures to stack").font(.largeTitle.bold())
            Text("Each group has compatible camera settings. Counts include possible copies until inspection.")
                .foregroundStyle(.secondary)
            Text("\(catalog.groups.count) groups   ·   \(catalog.stacks) stacks skipped   ·   \(catalog.skipped) unsupported lights")
                .font(.callout)
            ScrollView {
                LazyVStack(spacing:8) {
                    ForEach(catalog.groups) { group in
                        let info = group.info
                        Button { choose(group) } label: {
                            HStack {
                                VStack(alignment:.leading,spacing:4) {
                                    Text(info.target).font(.title3.bold())
                                    Text("\(info.camera)  ·  \(info.filter)  ·  \(info.width) × \(info.height)")
                                    Text(String(format:"%g s  ·  Gain ",info.seconds) + (info.gain.map { String(format:"%g",$0) } ?? "unknown"))
                                        .foregroundStyle(.secondary)
                                }
                                Spacer()
                                Text("\(group.count) files")
                                Image(systemName:"chevron.right").foregroundStyle(.mint)
                            }.padding(14).background(.quaternary,in:RoundedRectangle(cornerRadius:12))
                        }.buttonStyle(.plain)
                            .focusable()
                            .onKeyPress(.space) { choose(group); return .handled }
                    }
                }
            }
            Button("Cancel") { library.job = nil }.keyboardShortcut(.cancelAction)
        }.frame(maxWidth:600).padding(24)
    }
}

struct StackReview: View {
    @ObservedObject var library: Library
    let job: ImportJob
    let scan: Scan
    @State private var reviewing = false
    var body: some View {
        VStack(alignment:.leading,spacing:10) {
            HStack {
                Label(job.observations.count == 1 ? "1 observing session" : "\(job.observations.count) observing sessions",systemImage:"moon.stars")
                Spacer()
                Button("Review frames…") { reviewing = true }.keyboardShortcut("r")
            }
            ForEach(job.observations.indices,id:\.self) { i in
                let night = job.observations[i]
                let left = night.indices.filter { !job.excluded.contains($0) }.count
                let warnings = night.indices.filter { scan.frames?[$0].flags.isEmpty == false }.count
                HStack {
                    Toggle(night.label,isOn:Binding(get:{ left > 0 },set:{ on in
                        library.reviewSelection(on ? job.excluded.subtracting(night.indices) :
                                                    job.excluded.union(night.indices))
                    }))
                    Spacer()
                    Text("\(left)/\(night.indices.count) selected")
                    if warnings > 0 {
                        Label("\(warnings)",systemImage:"exclamationmark.triangle").foregroundStyle(.orange)
                    }
                }.font(.callout).monospacedDigit()
            }
            if (scan.stacks ?? 0) + (scan.skipped ?? 0) > 0 {
                Text("Skipped \(scan.stacks ?? 0) stacks and \(scan.skipped ?? 0) unsupported lights.").foregroundStyle(.secondary)
            }
            if job.request.parent == nil && library.projects.recent.contains(where:{ $0.source == job.request.subs }) {
                Text("You’ve imported from this folder before. Processing creates a new project.").foregroundStyle(.mint)
            }
            Picker("Stacking",selection:Binding(get:{ job.mode },set:{ library.job?.mode = $0 })) {
                ForEach(StackMode.allCases,id:\.self) { Text($0.title).tag($0) }
            }.labelsHidden().pickerStyle(.segmented)
            Text(job.mode.hint).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal:false,vertical:true)
        }.sheet(isPresented:$reviewing) {
            ContactSheet(scan:scan,excluded:job.excluded) { selection in
                library.reviewSelection(selection)
            }
        }
    }
}

struct ContactSheet: View {
    let scan: Scan
    @State var excluded: Set<Int>
    let apply: (Set<Int>) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var filter = 0
    var body: some View {
        let frames = scan.frames ?? []
        let indices = frames.indices.filter { filter == 0 || (filter == 1 ? !frames[$0].flags.isEmpty : excluded.contains($0)) }
        VStack(spacing:12) {
            HStack {
                Text("Review frames").font(.title2.bold())
                Spacer()
                Picker("Show",selection:$filter) {
                    Text("All \(frames.count)").tag(0)
                    Text("Warnings \(scan.flagged)").tag(1)
                    Text("Excluded \(excluded.count)").tag(2)
                }.pickerStyle(.segmented).labelsHidden().frame(width:340)
            }
            Text("Click a frame or press Space to include or exclude it. Each preview is stretched separately. Smaller stars and roundness near 1 are better.")
                .font(.callout).foregroundStyle(.secondary)
            ScrollView {
                LazyVGrid(columns:Array(repeating:GridItem(.flexible()),count:4),spacing:10) {
                    ForEach(indices,id:\.self) { i in
                        FrameCard(index:i,frame:frames[i],preview:scan.previews?[i],included:!excluded.contains(i)) {
                            if !excluded.insert(i).inserted { excluded.remove(i) }
                        }
                    }
                }
                if indices.isEmpty { Text("No frames in this view.").padding() }
            }
            HStack {
                Button("Include all") { excluded = [] }.disabled(excluded.isEmpty)
                Button("Exclude warnings") {
                    excluded.formUnion(frames.indices.filter { !frames[$0].flags.isEmpty })
                }.keyboardShortcut("x",modifiers:[.command,.shift]).disabled(scan.flagged == 0)
                Spacer()
                Text("\(frames.count - excluded.count) selected").monospacedDigit()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Done") { apply(excluded); dismiss() }.keyboardShortcut(.defaultAction)
                    .disabled(excluded.count == frames.count)
            }
        }.padding(18).frame(width:870,height:450)
    }
}

struct FrameCard: View {
    let index: Int
    let frame: LightFrame
    let preview: Data?
    let included: Bool
    let toggle: () -> Void
    var body: some View {
        Button(action:toggle) {
            VStack(alignment:.leading,spacing:5) {
                ZStack(alignment:.topTrailing) {
                    Color.black
                    if let preview, let image = NSImage(data:preview) {
                        Image(nsImage:image).resizable().scaledToFit().frame(maxWidth:.infinity)
                            .opacity(included ? 1 : 0.35)
                    }
                    Image(systemName:included ? "checkmark.circle.fill" : "minus.circle.fill")
                        .foregroundStyle(included ? Color.mint : Color.orange).font(.title3).padding(6)
                }.frame(height:138).clipShape(RoundedRectangle(cornerRadius:6))
                Text("#\(index+1)  ·  " + String((frame.date_obs ?? "Unknown time").prefix(19)).replacingOccurrences(of:"T",with:" "))
                Text(String(format:"%d stars  ·  Sky %.2f%%",frame.stars,(frame.bkg ?? 0)*100))
                Text(String(format:"Width %.2f px  ·  Round %.2f",frame.fwhm ?? 0,frame.roundness ?? 0))
                Text(frame.flags.isEmpty ? "No warnings" : frame.warning)
                    .foregroundStyle(frame.flags.isEmpty ? Color.secondary : Color.orange).lineLimit(2)
            }.font(.caption.monospacedDigit()).padding(8).frame(maxWidth:.infinity,alignment:.leading)
                .background(.quaternary,in:RoundedRectangle(cornerRadius:10))
        }.buttonStyle(.plain)
            .focusable()
            .onKeyPress(.space) { toggle(); return .handled }
            .accessibilityLabel(frame.reviewLabel(number:index+1))
            .accessibilityValue(included ? "Included" : "Excluded")
            .accessibilityHint(included ? "Exclude from the stack" : "Include in the stack")
            .help(frame.file + "  " + frame.warning)
    }
}
