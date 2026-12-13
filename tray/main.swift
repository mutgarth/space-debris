import AppKit
import SwiftUI
import Combine

let home = FileManager.default.homeDirectoryForCurrentUser
#if BUNDLED_SCANNER
let scannerExecutable = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/space-debris")
#else
let scannerExecutable = home.appendingPathComponent(".local/bin/space-debris")
#endif
let latest = home.appendingPathComponent("Library/Application Support/space-scout/latest.json")
let agent = home.appendingPathComponent("Library/LaunchAgents/local.space-scout.plist")
let casesURL = home.appendingPathComponent("Library/Application Support/space-scout/eval-cases.json")

// A template image follows the menu bar's light/dark appearance.
let orbitIcon: NSImage = {
    let icon = NSImage(size: NSSize(width: 21, height: 19), flipped: false) { _ in
        NSColor.black.set()
        NSBezierPath(ovalIn: NSRect(x: 15.6, y: 15.4, width: 2.4, height: 2.4)).fill()
        NSBezierPath(ovalIn: NSRect(x: 2, y: 2, width: 1.8, height: 1.8)).fill()
        NSGraphicsContext.saveGraphicsState()
        var transform = AffineTransform()
        transform.translate(x: 10.5, y: 9.5)
        transform.rotate(byDegrees: 30)
        (transform as NSAffineTransform).concat()
        let ring = NSBezierPath(ovalIn: NSRect(x: -10.6, y: -3, width: 21.2, height: 6))
        ring.lineWidth = 1.4
        ring.stroke()
        NSBezierPath(ovalIn: NSRect(x: -6.2, y: -6.2, width: 12.4, height: 12.4)).fill()
        let arc = NSBezierPath()
        arc.move(to: NSPoint(x: -6.5, y: -1.5))
        arc.curve(to: NSPoint(x: 6.5, y: -1.5), controlPoint1: NSPoint(x: -3, y: -2.55), controlPoint2: NSPoint(x: 3, y: -2.55))
        arc.lineWidth = 1.15
        NSGraphicsContext.current?.compositingOperation = .clear
        arc.stroke()
        NSGraphicsContext.restoreGraphicsState()
        return true
    }
    icon.isTemplate = true
    return icon
}()

func size(_ bytes: Int64) -> String {
    if bytes >= 1 << 30 { return String(format: "%.2f GiB", Double(bytes) / 1073741824) }
    if bytes > 0 && bytes < 1048576 { return "<1 MiB" }
    return "\(bytes / 1048576) MiB"
}

struct DiskUsage: Equatable {
    let total, free: Int64
    var used: Int64 { total - free }
    var fraction: Double { Double(used) / Double(total) }

    static func read() -> DiskUsage? {
        guard let attrs = try? FileManager.default.attributesOfFileSystem(forPath: home.path),
              let total = (attrs[.systemSize] as? NSNumber)?.int64Value,
              let free = (attrs[.systemFreeSize] as? NSNumber)?.int64Value,
              total > 0, (0...total).contains(free) else { return nil }
        return DiskUsage(total: total, free: free)
    }

    static func gb(_ bytes: Int64) -> String {
        String(format: "%.1f GB", Double(bytes) / 1_000_000_000)
    }
}

struct DiskHeader: View {
    let disk: DiskUsage
    var body: some View {
        VStack(spacing: 7) {
            HStack(alignment: .firstTextBaseline) {
                Text("\(DiskUsage.gb(disk.free)) free")
                    .font(.system(size: 22, weight: .semibold, design: .rounded))
                Spacer()
                Text("\(Int((disk.fraction * 100).rounded()))% used")
                    .font(.callout.weight(.medium)).foregroundStyle(.secondary)
            }
            Capsule().fill(.quaternary).frame(height: 7)
                .overlay(alignment: .leading) {
                    GeometryReader { geo in
                        Capsule().fill(disk.fraction >= 0.9 ? Color.orange : Color.accentColor)
                            .frame(width: geo.size.width * disk.fraction)
                    }
                }
            HStack {
                Text("\(DiskUsage.gb(disk.used)) used")
                Spacer()
                Text("\(DiskUsage.gb(disk.total)) total")
            }.font(.callout).foregroundStyle(.secondary)
        }.monospacedDigit().accessibilityElement(children: .combine)
            .help("Storage on the volume containing your home folder")
    }
}

struct Entry: Decodable, Identifiable {
    let path, kind, decision, reason, action: String
    var candidate_id: String? = nil
    let bytes: Int64?
    let days_idle: Int?
    struct Snapshot: Decodable {
        struct Cargo: Decodable {
            struct Worktree: Decodable { let checkout: String }
            let project: String
            var target: String? = nil
            var worktree: Worktree? = nil
        }
        var entries: Int? = nil
        let path, kind: String
        let bytes: Int64
        let cargo: Cargo?
    }
    let snapshot: Snapshot?
    var id: String { path }
    var ready: Bool {
        guard let snapshot, let bytes, snapshot.cargo != nil, bytes > 0 else { return false }
        if kind == "CargoArtifactGroup", (snapshot.entries ?? 0) < 1 { return false }
        return ["RustIncremental", "ObservedIncremental", "CargoArtifactGroup"].contains(kind)
            && decision == "approve" && (action == "reported" || action == "kept")
            && snapshot.path == path && snapshot.kind == kind && snapshot.bytes == bytes
    }
    var title: String {
        guard let cargo = snapshot?.cargo else { return label }
        let name = URL(fileURLWithPath: cargo.project).lastPathComponent
        if let checkout = cargo.worktree?.checkout {
            let root = URL(fileURLWithPath: checkout)
            let id = root.lastPathComponent == name ? root.deletingLastPathComponent().lastPathComponent : root.lastPathComponent
            return "\(name) · worktree \(id)"
        }
        if let target = cargo.target, target != cargo.project + "/target" {
            let folder = URL(fileURLWithPath: target).lastPathComponent
            return "\(name) · \(folder)"
        }
        return name
    }
    // The scanner identifies the contents. A folder name such as debug is only a build profile.
    var cleanupType: String {
        switch kind {
        case "RustIncremental", "ObservedIncremental", "CargoArtifact", "CargoArtifactGroup",
             "GoBuild", "Turbo", "Webpack", "Vite", "Xcode": return "Build cache"
        case "RustDeps", "ObservedDeps", "CargoBuild": return "Build output"
        case "CargoFingerprint": return "Build metadata"
        case "GoLint", "Node": return "Tool cache"
        case "Document", "Video", "Image": return kind
        default: return "Other"
        }
    }
    var summaryLine: String {
        if kind == "CargoArtifactGroup", let count = snapshot?.entries {
            return "\(cleanupType) · \(count.formatted()) \(count == 1 ? "file" : "files")"
        }
        return "\(cleanupType) · \(label)"
    }
    var subtitle: String {
        let profile = URL(fileURLWithPath: path).deletingLastPathComponent().lastPathComponent
        if kind == "CargoArtifactGroup", let count = snapshot?.entries {
            return "\(profile.capitalized) · \(count.formatted()) compiled \(count == 1 ? "file" : "files")"
        }
        return "Incremental · \(profile)"
    }
    var label: String {
        let names = ["RustDeps":"Cargo dependencies","RustIncremental":"Rust incremental",
            "CargoArtifactGroup":"Compiled Rust dependencies", "CargoArtifact":"Rust dependency file", "ObservedIncremental":"Cargo incremental", "ObservedDeps":"Cargo dependencies · review",
            "CargoBuild":"Cargo build outputs · review", "CargoFingerprint":"Cargo fingerprints · review",
            "GoBuild":"Go compiler","GoLint":"Go linter","Turbo":"Turborepo","Webpack":"Webpack",
            "Node":"Node tools","Xcode":"Xcode intermediates"]
        return names[kind] ?? kind
    }
    var location: String { (path as NSString).abbreviatingWithTildeInPath }
}

// A worktree review is informational. It has no cleanup snapshot or action.
struct WorktreeReview: Decodable, Identifiable {
    struct Evidence: Decodable {
        let locked: Bool
        let dirty_or_untracked_or_ignored: Bool?
        let unique_commits: UInt64?
        let head_commit_days_idle: UInt64?
    }
    let path, decision, reason: String
    var evidence: Evidence? = nil
    var model_error: Bool? = nil
    var id: String { path }
    var location: String { (path as NSString).abbreviatingWithTildeInPath }
    var protected: Bool {
        guard let evidence else { return true }
        return evidence.locked || evidence.dirty_or_untracked_or_ignored != false
            || evidence.unique_commits != 0 || evidence.head_commit_days_idle == nil
    }
    var status: String {
        if protected { return "Protected" }
        switch decision {
        case "approve": return "Possibly unused"
        case "reject": return "Keep"
        default: return "Check manually"
        }
    }
    var explanation: String {
        guard let evidence else { return reason }
        if evidence.locked { return "Git has locked this worktree." }
        if evidence.dirty_or_untracked_or_ignored == true {
            return "Contains local changes, untracked files or ignored files."
        }
        if let unique = evidence.unique_commits, unique > 0 {
            return "\(unique) \(unique == 1 ? "commit is" : "commits are") missing from the main checkout."
        }
        if protected { return "Couldn’t verify the checkout and its local files." }
        if model_error == true { return "The local model couldn’t complete this review." }
        guard let age = evidence.head_commit_days_idle else { return reason }
        let when = age == 0 ? "less than a day ago" : "\(age) \(age == 1 ? "day" : "days") ago"
        return "No local changes or unique commits. Last commit \(when)."
    }
    var title: String {
        let root = URL(fileURLWithPath: path)
        return root.lastPathComponent + " · " + root.deletingLastPathComponent().lastPathComponent
    }
}

struct Report: Decodable {
    let id: String
    let timestamp_unix: Double
    let items: [Entry]
    var decision_schema: String? = nil
    var worktree_reviews: [WorktreeReview]? = nil
    var worktrees: [WorktreeReview] { worktree_reviews ?? [] }
    var current: Bool { decision_schema == "3" }
    var suggestions: [(offset: Int, element: Entry)] {
        current ? items.enumerated().filter { $0.element.ready } : []
    }
    var moved: Int { items.filter { $0.action == "moved to Trash" }.count }
    var partial: Entry? { items.first { $0.action == "partially moved to Trash" } }
    var cleanupResult: String {
        if let partial { return "Cleanup incomplete. " + partial.reason }
        if moved == 0 { return "Nothing moved. Check scan details for the reason." }
        return "Moved \(moved) \(moved == 1 ? "cache" : "caches") to Trash. Empty Trash to free space."
    }
    var modelUnavailable: Bool { items.contains { $0.reason == "model unavailable or invalid" } }
    func cleanCommand(row: Int) -> [String]? {
        guard current, !id.isEmpty, items.indices.contains(row), items[row].ready else { return nil }
        return ["clean", id, String(row)]
    }
    var summary: String { "\(items.count) caches checked" }
    var approved: [Entry] { suggestions.map(\.element) }
    var total: Int64 { approved.reduce(0) { $0 + ($1.bytes ?? 0) } }
}

// These labels describe human evaluation only; they never grant cleanup approval.
enum FeedbackVerdict: String, CaseIterable, Codable {
    case safe, unsafe, uncertain
    var title: String { rawValue.capitalized }
}
enum FeedbackCategory: String, CaseIterable, Codable {
    case none, unsafeApproval = "unsafe_approval", missedOpportunity = "missed_opportunity"
    case activeBuild = "active_build", sharedFiles = "shared_files", unknownLayout = "unknown_layout"
    case recent, highRebuildCost = "high_rebuild_cost", insufficientEvidence = "insufficient_evidence", other
    var title: String { rawValue.replacingOccurrences(of: "_", with: " ").capitalized }
    var argument: String { rawValue.replacingOccurrences(of: "_", with: "-") }
}
struct SavedEvidence: Decodable {
    struct Signals: Decodable {
        let build_activity, reproducibility, linked_worktree: String?
        let entry_count: UInt64?
    }
    let category: String
    let allocated_mib, days_idle: UInt64
    let verified_layout, no_external_links: Bool
    let signals: Signals?

    var title: String {
        switch category {
        case "cargo_incremental": return "Cargo incremental"
        case "cargo_artifact": return "Cargo dependency artifacts"
        default: return category.replacingOccurrences(of: " (report only)", with: "")
        }
    }
    var facts: String {
        var parts = [verified_layout ? "Verified layout" : "Unverified layout"]
        if !no_external_links { parts.append("Shared files") }
        switch signals?.build_activity {
        case "lock_available_at_probe": parts.append("Lock free at scan")
        case "lock_unavailable": parts.append("Lock unavailable")
        default: parts.append("Lock unknown")
        }
        if signals?.linked_worktree == "confirmed_linked" { parts.append("Linked worktree") }
        switch signals?.reproducibility {
        case "recognized_incremental", "recognized_artifact": parts.append("Rebuildable")
        default: parts.append("Rebuild unknown")
        }
        return parts.joined(separator: " · ")
    }
}
struct FeedbackCase: Decodable {
    let context: SavedEvidence?
    var key: FeedbackKey { FeedbackKey(report: report_id, candidate: candidate_id) }
    var scanTitle: String {
        guard report_id.count == 19, let nanos = UInt64(report_id) else { return "Scan \(report_id)" }
        return Date(timeIntervalSince1970: Double(nanos) / 1e9).formatted(date: .abbreviated, time: .shortened)
    }
    let report_id, candidate_id: String
    let label: FeedbackVerdict?
    let category: FeedbackCategory?
}
struct FeedbackKey: Hashable {
    let report, candidate: String
}
func decodeFeedback(_ data: Data) throws -> [FeedbackKey: FeedbackCase] {
    let cases = try JSONDecoder().decode([FeedbackCase].self, from: data)
    var result: [FeedbackKey: FeedbackCase] = [:]
    for item in cases {
        let key = item.key
        guard result[key] == nil, (item.label == nil) == (item.category == nil) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        result[key] = item
    }
    return result
}

struct Prompt {
    let title, detail: String
    let args: [String]
}

class Model: ObservableObject {
    @Published var details = false
    @Published var reviewing = false
    @Published var showWorktrees = false
    @Published var disk: DiskUsage?
    @Published var report: Report?
    @Published var schedule = "off"
    @Published var minutes = 30
    @Published var busy = false
    @Published var completedScan: String?
    @Published var message = ""
    @Published var prompt: Prompt?
    @Published var feedback: [FeedbackKey: FeedbackCase] = [:]
    @Published var feedbackError: String?

    func loadFeedback() {
        do {
            let data = try Data(contentsOf: casesURL)
            feedback = try decodeFeedback(data)
            feedbackError = nil
        } catch {
            if (error as NSError).domain == NSCocoaErrorDomain && (error as NSError).code == NSFileReadNoSuchFileError {
                feedback = [:]
                feedbackError = nil
            } else {
                feedback = [:]
                feedbackError = "Saved evaluation feedback is unavailable. Check the case file before editing."
            }
        }
    }

    func saveFeedback(reportID: String, candidateID: String, verdict: FeedbackVerdict, category: FeedbackCategory, completion: @escaping (Bool) -> Void) {
        let pinned = feedback[FeedbackKey(report: reportID, candidate: candidateID)] != nil
        let current = report?.id == reportID && report?.items.filter({ $0.candidate_id == candidateID }).count == 1
        guard !busy, feedbackError == nil, reviewing ? pinned : current,
              !reportID.isEmpty, !candidateID.isEmpty else {
            message = "Report changed or candidate is unavailable. Review the latest scan."
            return
        }
        busy = true
        message = "Saving evaluation feedback…"
        DispatchQueue.global(qos: .userInitiated).async {
            func command(_ args: [String]) -> String? {
                let task = Process(), errors = Pipe()
                task.executableURL = scannerExecutable
                task.arguments = args
                task.standardOutput = FileHandle.nullDevice
                task.standardError = errors
                do {
                    try task.run()
                    let data = errors.fileHandleForReading.readDataToEndOfFile()
                    task.waitUntilExit()
                    if task.terminationStatus != 0 {
                        let detail = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                        return detail.isEmpty ? "Command failed (\(task.terminationStatus))." : detail
                    }
                    return nil
                } catch { return error.localizedDescription }
            }
            let captureError = pinned ? nil : command(["eval-capture", reportID, candidateID])
            let failure = captureError ?? command(["eval-label", reportID, candidateID, verdict.rawValue, category.argument])
            DispatchQueue.main.async {
                self.busy = false
                self.reload()
                self.message = failure.map { "Feedback not saved: \($0)" } ?? "Evaluation feedback saved. Cleanup decisions are unchanged."
                completion(failure == nil)
            }
        }
    }

    func reload() {
        let usage = DiskUsage.read()
        if usage != disk { disk = usage }
        guard !busy, prompt == nil else { return }
        if details || reviewing { loadFeedback() }
        if let data = try? Data(contentsOf: agent),
           let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String:Any],
           let args = plist["ProgramArguments"] as? [String], args.count >= 3,
           let seconds = plist["StartInterval"] as? Int {
            if schedule != args[2] { schedule = args[2] }
            if minutes != seconds/60 { minutes = seconds/60 }
        } else if schedule != "off" { schedule = "off" }
        refreshReport()
    }

    func refreshReport() {
        guard !busy, prompt == nil else { return }
        let next = try? JSONDecoder().decode(Report.self, from: Data(contentsOf: latest))
        if next?.id != report?.id { report = next }
    }

    func toggle(_ on: Bool) {
        let args = ["start", String(minutes), on ? "yolo" : "report"]
        if on {
            prompt = Prompt(title: "Enable YOLO", detail: "Scan now and every \(minutes) minutes. Only old, low-risk incremental caches can move to Trash automatically. Dependency groups and newer caches need your click.", args: args)
        } else { run(args) }
    }

    func clean(reportID: String, row: Int) {
        guard !busy, prompt == nil, let report, report.id == reportID,
              let command = report.cleanCommand(row: row) else { return }
        run(command)
    }

    func cleanAll(reportID: String) {
        guard !busy, prompt == nil, let r = report, r.id == reportID, !r.approved.isEmpty else { return }
        prompt = Prompt(title: "Move to Trash", detail: "Move \(r.approved.count) caches (\(size(r.total))) to Trash? Your next build may take longer. Empty Trash to reclaim space.", args: ["clean", r.id, "all"])
    }

    func run(_ args: [String]) {
        guard !busy else { return }
        #if BUNDLED_SCANNER
        if args.first == "start" {
            let location = Bundle.main.bundleURL.deletingLastPathComponent().standardizedFileURL.path
            guard ["/Applications", home.appendingPathComponent("Applications").path].contains(location) else {
                prompt = nil
                message = "Move Space Debris to Applications and reopen it before scheduling scans."
                return
            }
        }
        #endif
        prompt = nil
        busy = true
        completedScan = nil
        let previousID = report?.id
        switch args[0] {
        case "start", "stop": message = "Updating schedule…"
        case "clean": message = "Rechecking files and moving approved items to Trash…"
        default: message = "Checking what’s safe to clean…"
        }
        DispatchQueue.global(qos: .userInitiated).async {
            let task = Process(), errors = Pipe()
            task.executableURL = scannerExecutable
            task.arguments = args
            task.standardOutput = FileHandle.nullDevice
            task.standardError = errors
            var failure: String?
            do {
                try task.run()
                let data = errors.fileHandleForReading.readDataToEndOfFile()
                task.waitUntilExit()
                if task.terminationStatus != 0 {
                    failure = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                }
            } catch { failure = error.localizedDescription }
            let problem = failure
            DispatchQueue.main.async {
                self.busy = false
                self.reload()
                if let problem { self.message = problem }
                else if args[0] == "clean" {
                    self.message = self.report?.cleanupResult ?? "Check the latest report for cleanup results."
                } else if args[0] == "stop" { self.message = "Scheduled scans are paused." }
                else if args[0] == "start" { self.message = self.schedule == "yolo" ? "Automatic cleanup is on." : "You choose what to clean." }
                else if let id = self.report?.id, id != previousID {
                    self.completedScan = id
                    self.message = ""
                    DispatchQueue.main.asyncAfter(deadline: .now() + 4) {
                        if self.completedScan == id { self.completedScan = nil }
                    }
                } else { self.message = "No new report received. Try scanning again." }
            }
        }
    }
}

struct SavedReviews: View {
    @ObservedObject var model: Model
    var body: some View {
        let cases = model.feedback.values.sorted { a, b in
            if a.report_id != b.report_id { return a.report_id > b.report_id }
            return a.candidate_id.localizedStandardCompare(b.candidate_id) == .orderedAscending
        }
        HStack {
            Button { model.reviewing = false } label: { Label("Back", systemImage: "chevron.left") }
            Text("Saved cases").font(.headline)
            Spacer()
            Text("\(cases.filter { $0.label != nil }.count) of \(cases.count) reviewed").foregroundStyle(.secondary)
        }.padding(.horizontal, 16).padding(.vertical, 8)
        Divider()
        if let error = model.feedbackError {
            Text(error).foregroundStyle(.orange).padding()
            Spacer()
        } else if cases.isEmpty {
            Text("Give feedback in Scan details to save a case.").padding()
            Spacer()
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(cases, id: \.key) { item in
                        VStack(alignment: .leading, spacing: 4) {
                            if let c = item.context {
                                HStack {
                                    Text(c.title).fontWeight(.medium)
                                    Spacer()
                                    Text(c.allocated_mib == 0 ? "<1 MiB" : "\(c.allocated_mib) MiB").monospacedDigit()
                                }
                                Text("\(c.days_idle)d idle · \(c.facts)")
                                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                            } else {
                                Text("Evidence unavailable")
                            }
                            Text("\(item.scanTitle) · Case \(item.candidate_id)").help(item.report_id)
                                .font(.caption).foregroundStyle(.secondary)
                            FeedbackControl(model: model, reportID: item.report_id, candidateID: item.candidate_id)
                        }.padding(.horizontal, 16).padding(.vertical, 10)
                        Divider()
                    }
                }
            }
        }
    }
}

struct FeedbackControl: View {
    @ObservedObject var model: Model
    let reportID: String
    let candidateID: String?
    @State private var editing = false
    @State private var verdict: FeedbackVerdict = .uncertain
    @State private var category: FeedbackCategory = .insufficientEvidence

    init(model: Model, reportID: String, candidateID: String?, startEditing: Bool = false) {
        self.model = model
        self.reportID = reportID
        self.candidateID = candidateID
        _editing = State(initialValue: startEditing)
    }

    var key: FeedbackKey? {
        guard let candidateID, !candidateID.isEmpty, !reportID.isEmpty else { return nil }
        return FeedbackKey(report: reportID, candidate: candidateID)
    }
    var saved: FeedbackCase? { key.flatMap { model.feedback[$0] } }
    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                Image(systemName: "tag").foregroundStyle(.secondary)
                if let label = saved?.label, let reason = saved?.category {
                    Text(reason == .none ? label.title : "\(label.title) · \(reason.title)").foregroundStyle(.secondary)
                }
                Button(editing ? "Cancel" : (saved?.label == nil ? "Give feedback" : "Edit")) {
                    if !editing {
                        verdict = saved?.label ?? .uncertain
                        category = saved?.category ?? .insufficientEvidence
                    }
                    editing.toggle()
                }.buttonStyle(.link).disabled(key == nil || model.feedbackError != nil)
                    .help(key == nil ? "This older report has no candidate ID. Scan again to give feedback." : "Label this candidate for evaluation")
            }.font(.caption)
            if editing, let key {
                Text("Feedback never changes cleanup permissions.").font(.caption).foregroundStyle(.secondary)
                HStack(spacing: 6) {
                    Picker("Judgment", selection: $verdict) {
                        ForEach(FeedbackVerdict.allCases, id: \.self) { Text($0.title).tag($0) }
                    }.labelsHidden().frame(width: 105)
                    Picker("Reason", selection: $category) {
                        ForEach(FeedbackCategory.allCases, id: \.self) { Text($0.title).tag($0) }
                    }.labelsHidden()
                    Button("Save") {
                        model.saveFeedback(reportID: key.report, candidateID: key.candidate, verdict: verdict, category: category) { success in
                            if success { editing = false }
                        }
                    }.disabled(model.feedbackError != nil)
                }.controlSize(.small)
            }
            if let error = model.feedbackError {
                Text(error).font(.caption).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
        }.padding(.top, 2)
    }
}

struct WorktreeList: View {
    let reviews: [WorktreeReview]
    var body: some View {
        VStack(spacing: 0) {
            Label("Read only. Space Debris never removes worktrees.", systemImage: "lock")
                .font(.callout).foregroundStyle(.secondary).padding(.bottom, 10)
            Divider()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(reviews) { review in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(review.title).fontWeight(.semibold).lineLimit(1)
                                Spacer()
                                Text(review.status)
                                    .font(.callout).foregroundStyle(.secondary)
                            }
                            Text(review.explanation).font(.callout).lineLimit(3).fixedSize(horizontal: false, vertical: true)
                            Text(review.location).font(.caption).lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                        }.padding(.horizontal, 16).padding(.vertical, 10)
                            .help(review.location + "\n" + review.explanation)
                        Divider()
                    }
                }
            }
        }
    }
}

struct Panel: View {
    @ObservedObject var model: Model
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Image(nsImage: orbitIcon).renderingMode(.template).foregroundStyle(Color.accentColor)
                Text("Space Debris").font(.headline)
                Spacer()
                Toggle("YOLO · Auto-clean", isOn: Binding(get: {model.schedule == "yolo"}, set: model.toggle))
                    .toggleStyle(.switch).controlSize(.small)
                    .help("Automatically clean eligible old build caches")
            }.padding(.horizontal, 16).padding(.vertical, 12)
            Group {
                if let disk = model.disk {
                    DiskHeader(disk: disk)
                } else {
                    Text("Disk usage unavailable").foregroundStyle(.secondary)
                }
            }.padding(.horizontal, 16).padding(.bottom, 12)
            Divider()
            if let report = model.report, !report.approved.isEmpty, !model.details, !model.reviewing {
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("\(size(report.total)) ready to clean").font(.headline)
                        Text("Moves to Trash. Builds may take longer.").font(.callout).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if report.approved.count > 1 {
                        Button { model.cleanAll(reportID: report.id) } label: { Text("Clean All").frame(width: 56) }.buttonStyle(.borderedProminent)
                    }
                }.padding(.horizontal, 16).padding(.vertical, 10)
            }
        }.disabled(model.busy || model.prompt != nil)
        Divider()
        if let p = model.prompt {
            VStack(alignment: .leading, spacing: 8) {
                Text(p.detail).fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Cancel") { model.prompt = nil; model.reload() }.keyboardShortcut(.cancelAction)
                    Button(p.title) { model.run(p.args) }.buttonStyle(.borderedProminent)
                }
            }.padding(12).background(Color.orange.opacity(0.09))
        } else if !model.message.isEmpty {
            HStack {
                if model.busy { ProgressView().controlSize(.small) }
                Text(model.message).lineLimit(3).help(model.message)
                Spacer()
                if !model.busy { Button { model.message = "" } label: { Image(systemName: "xmark") }.buttonStyle(.plain) }
            }.font(.callout).padding(10)
        }
        Group {
            if model.reviewing {
                SavedReviews(model: model)
            } else if model.details, let report = model.report {
                HStack {
                    Button { model.details = false } label: { Label("Back", systemImage: "chevron.left") }
                    Spacer()
                    if report.worktrees.isEmpty {
                        Text(report.summary).foregroundStyle(.secondary)
                    } else {
                        Picker("Scan details", selection: $model.showWorktrees) {
                            Text("Caches (\(report.items.count))").tag(false)
                            Text("Worktrees (\(report.worktrees.count))").tag(true)
                        }.pickerStyle(.segmented).labelsHidden().fixedSize()
                    }
                }.padding(.horizontal, 16).padding(.vertical, 8)
                if model.showWorktrees && !report.worktrees.isEmpty {
                    WorktreeList(reviews: report.worktrees)
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(report.items) { item in
                                VStack(alignment: .leading, spacing: 4) {
                                    HStack {
                                        Text("\(item.cleanupType) · \(item.label)").fontWeight(.medium).lineLimit(1).truncationMode(.tail)
                                        Spacer()
                                        Text(item.bytes.map(size) ?? "Unknown").monospacedDigit().fixedSize()
                                    }
                                    Text(item.location).lineLimit(1).truncationMode(.middle).help(item.location)
                                    Text(item.action == "moved to Trash" ? "Moved to Trash" : report.current && item.ready ? "Ready to clean" : item.reason)
                                        .font(.caption).foregroundStyle(.secondary).lineLimit(2).help(item.reason)
                                    FeedbackControl(model: model, reportID: report.id, candidateID: item.candidate_id)
                                        .id(FeedbackKey(report: report.id, candidate: item.candidate_id ?? ""))
                                }.padding(.horizontal, 16).padding(.vertical, 9)
                                Divider()
                            }
                        }
                    }
                }
            } else if let report = model.report, !report.approved.isEmpty {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(report.suggestions, id: \.element.id) { i, item in
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(item.title).fontWeight(.semibold).lineLimit(1)
                                    Text(item.summaryLine).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                                }.help(item.location + "\n" + item.label + " · " + item.subtitle + "\n" + item.reason)
                                Spacer(minLength: 0)
                                Text(item.bytes.map(size) ?? "Unknown").monospacedDigit().fixedSize()
                                Button { model.clean(reportID: report.id, row: i) } label: { Text("Clean").frame(width: 56) }
                                    .buttonStyle(.borderedProminent).help("Recheck and move this cache to Trash")
                            }.padding(.horizontal, 16).padding(.vertical, 12)
                            Divider()
                        }
                    }
                }
            } else {
                VStack(spacing: 9) {
                    let moved = model.report?.moved ?? 0
                    let unavailable = model.report?.modelUnavailable == true
                    Image(systemName: unavailable ? "exclamationmark.circle" : moved > 0 ? "trash" : "checkmark.shield")
                        .font(.system(size: 28)).foregroundStyle(Color.accentColor)
                    Text(model.report == nil ? "No scan yet" : unavailable ? "Safety check unavailable" : moved > 0 ? "Moved to Trash" : "Nothing safe to clean right now")
                        .font(.headline)
                    Text(model.report == nil ? "Select Scan now to look for unused caches." : unavailable ? "Check Ollama and scan again." : moved > 0 ? "Empty Trash to reclaim space." : model.schedule == "off" ? "Automatic scans are paused." : model.schedule == "yolo" ? "Safe caches will move to Trash automatically." : "Scanning continues in the background.")
                        .foregroundStyle(.secondary).multilineTextAlignment(.center)
                }.padding(.horizontal, 16).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }.disabled(model.busy || model.prompt != nil)
        Divider()
        HStack {
            Button { model.run(["scan"]) } label: { Label("Scan now", systemImage: "arrow.clockwise") }
                .disabled(model.busy || model.prompt != nil)
            Spacer()
            if let completed = model.completedScan, completed == model.report?.id {
                Label("Scan complete", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
            } else if let r = model.report {
                Text("Last scan \(Date(timeIntervalSince1970: r.timestamp_unix).formatted(date: .omitted, time: .standard)) ·")
            }
            Text(model.schedule == "off" ? "Paused" : "Every \(model.minutes)m")
            Menu {
                if model.schedule == "off" {
                    Button("Start background scans (report only)") {
                        model.run(["start", String(model.minutes), "report"])
                    }
                } else {
                    Button("Pause background scans") { model.run(["stop"]) }
                }
                Divider()
                if !model.details, model.report != nil {
                    Button("Scan details") { model.reviewing = false; model.showWorktrees = false; model.loadFeedback(); model.details = true }
                }
                if !model.reviewing {
                    Button("Review saved cases") { model.details = false; model.loadFeedback(); model.reviewing = true }
                }
                Button("Open report in Finder") { NSWorkspace.shared.activateFileViewerSelecting([latest]) }
                Button("Quit menu bar app") { NSApp.terminate(nil) }
            } label: { Image(systemName:"ellipsis.circle") }.menuStyle(.borderlessButton).fixedSize()
        }.font(.callout).foregroundStyle(.secondary).padding(12)
    }
}

struct Content: View {
    @ObservedObject var model: Model
    var body: some View { VStack(spacing: 0) { Panel(model: model) }.frame(width: 440, height: 410) }
}

class Delegate: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    let panel = NSPopover(), model = Model()
    var timer: Timer?
    var badgeTimer: Timer?
    var reportObserver: AnyCancellable?
    var monitorReports = true
    func applicationDidFinishLaunching(_ notification: Notification) {
        guard let button = item.button else { return }
        button.image = orbitIcon
        reportObserver = model.$report.sink { [weak self] report in
            guard let self, let button = self.item.button else { return }
            let count = report?.approved.count ?? 0
            self.item.length = count == 0 ? NSStatusItem.squareLength : NSStatusItem.variableLength
            button.imagePosition = count == 0 ? .imageOnly : .imageLeading
            button.title = count == 0 ? "" : " \(count)"
            button.toolTip = count == 0 ? "Space Debris" : "Space Debris · \(size(report?.total ?? 0)) ready to clean"
        }
        // Read the saved report only. The scheduled scanner owns all background work.
        if monitorReports {
            model.refreshReport()
            badgeTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
                guard let self, !self.panel.isShown else { return }
                self.model.refreshReport()
            }
            badgeTimer?.tolerance = 10
        }
        button.setAccessibilityLabel("Space Debris")
        button.target = self
        button.action = #selector(toggle)
        panel.behavior = .transient
        panel.delegate = self
        panel.contentViewController = NSHostingController(rootView: Content(model: model))
        panel.contentSize = NSSize(width: 440, height: 410)
    }
    @objc func toggle() {
        if panel.isShown { panel.performClose(nil); return }
        guard let button = item.button else { return }
        model.reload()
        panel.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        timer = Timer.scheduledTimer(withTimeInterval: 3, repeats: true) { [weak self] _ in self?.model.reload() }
    }
    func popoverDidClose(_ notification: Notification) {
        timer?.invalidate()
        model.details = false
        model.reviewing = false
        model.prompt = nil
    }
}

#if BUNDLED_SCANNER
// Smoke-test the actual bundled path without starting a schedule or loading user data.
if CommandLine.arguments == [CommandLine.arguments[0], "--verify-scanner"] {
    let probe = Process()
    probe.executableURL = scannerExecutable
    probe.arguments = ["--help"]
    try probe.run()
    probe.waitUntilExit()
    exit(probe.terminationStatus)
}
#endif

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = Delegate()
app.delegate = delegate
app.run()
