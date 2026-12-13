// Append to main.swift before app.run() in a disposable test build.
let m = delegate.model
delegate.monitorReports = false
m.disk = DiskUsage(total:500000000000,free:80000000000)
precondition(DiskUsage(total: 100, free: 25).fraction == 0.75)
precondition(DiskUsage(total: 100, free: 0).used == 100)
precondition(DiskUsage(total: 100, free: 100).fraction == 0)
m.minutes = 30; m.schedule = "report"
m.toggle(true)
precondition(m.prompt?.args == ["start","30","yolo"])
m.prompt = nil
let mock = Entry(path:home.path+"/Developer/Sample/target/debug/incremental",kind:"RustIncremental",decision:"approve",reason:"verified",action:"reported",candidate_id:"1",bytes:1486352384,days_idle:10,snapshot:.init(path:home.path+"/Developer/Sample/target/debug/incremental",kind:"RustIncremental",bytes:1486352384,cargo:.init(project:home.path+"/Developer/Sample")))
let fixtureData = #"[{"report_id":"101","candidate_id":"1","label":"safe","category":"missed_opportunity"},{"report_id":"101","candidate_id":"2","label":null,"category":null}]"#.data(using: .utf8)!
let feedback = try decodeFeedback(fixtureData)
precondition(feedback[FeedbackKey(report:"101",candidate:"1")]?.label == .safe)
precondition(feedback[FeedbackKey(report:"101",candidate:"1")]?.category == .missedOpportunity)
precondition(feedback[FeedbackKey(report:"101",candidate:"2")]?.label == nil)
precondition(FeedbackCategory.highRebuildCost.argument == "high-rebuild-cost")
let malformed = #"[{"report_id":"101","candidate_id":"1","label":"safe","category":null}]"#.data(using: .utf8)!
precondition((try? decodeFeedback(malformed)) == nil)
let duplicate = #"[{"report_id":"101","candidate_id":"1","label":null,"category":null},{"report_id":"101","candidate_id":"1","label":null,"category":null}]"#.data(using: .utf8)!
precondition((try? decodeFeedback(duplicate)) == nil)
let captured = #"[{"report_id":"101","candidate_id":"7","context":{"category":"cargo_artifact","allocated_mib":216,"days_idle":2,"verified_layout":true,"no_external_links":false,"signals":{"build_activity":"lock_unavailable"}}}]"#.data(using: .utf8)!
let example = try decodeFeedback(captured).values.first!
precondition(example.context?.title == "Cargo dependency artifacts")
precondition(example.context!.facts.contains("Shared files") && example.context!.facts.contains("Lock unavailable"))
m.feedback = feedback
m.report = Report(id:"101",timestamp_unix: Date().timeIntervalSince1970 - 300,items:[mock])
var completionCalled = false
m.reviewing = true
m.saveFeedback(reportID: "101", candidateID: "missing", verdict: .unsafe, category: .other) { _ in completionCalled = true }
precondition(!m.busy && !completionCalled && m.message.contains("Report changed"))
m.reviewing = false
m.saveFeedback(reportID: "old", candidateID: "1", verdict: .safe, category: .none) { _ in completionCalled = true }
precondition(!m.busy && !completionCalled && m.message.contains("Report changed"))
precondition(FeedbackKey(report:"101",candidate:"1") != FeedbackKey(report:"102",candidate:"1"))
m.message = ""
let blocked = Entry(path:home.path+"/target/debug/deps",kind:"RustDeps",decision:"reject",reason:"not eligible",action:"kept",candidate_id:"2",bytes:900000000,days_idle:30,snapshot:nil)
let artifact = home.path + "/Developer/Another/.runtime/cargo-target/release/deps"
let second = Entry(path:artifact,kind:"CargoArtifactGroup",decision:"approve",reason:"verified",action:"reported",candidate_id:"3",bytes:654311424,days_idle:0,snapshot:.init(entries:123,path:artifact,kind:"CargoArtifactGroup",bytes:654311424,cargo:.init(project:home.path+"/Developer/Another",target:home.path+"/Developer/Another/.runtime/cargo-target")))
let review = WorktreeReview(path:home.path+"/.codex/worktrees/001/Sample",decision:"keep",reason:"This worktree contains uncommitted changes.")
let unique = WorktreeReview(path:"/test/unique",decision:"approve",reason:"",evidence:.init(locked:false, dirty_or_untracked_or_ignored:false, unique_commits:1, head_commit_days_idle:90))
precondition(unique.status == "Protected" && unique.explanation.contains("1 commit is"))
let fixture = Report(id:"101",timestamp_unix:Date().timeIntervalSince1970,items:[blocked,mock,second],decision_schema:"3",worktree_reviews:[review])
precondition(second.summaryLine == "Build cache · 123 files")
precondition(mock.summaryLine == "Build cache · Rust incremental")
precondition(blocked.cleanupType == "Build output" && !blocked.ready)
for (kind, expected) in [("GoLint", "Tool cache"), ("CargoFingerprint", "Build metadata"),
                         ("Document", "Document"), ("Video", "Video"), ("Image", "Image"), ("Unknown", "Other")] {
    let item = Entry(path: "/example/debug/image.png", kind: kind, decision: "approve", reason: "", action: "reported", bytes: 2000, days_idle: 5, snapshot: nil)
    precondition(item.cleanupType == expected && !item.ready)
}
precondition(second.title == "Another · cargo-target" && second.subtitle == "Release · 123 compiled files")
precondition(fixture.worktrees.count == 1 && fixture.cleanCommand(row: 3) == nil)
let legacy = Report(id:"100",timestamp_unix:0,items:[second],decision_schema:"2")
precondition(legacy.approved.isEmpty && legacy.cleanCommand(row:0)==nil)
precondition(fixture.total == 1486352384 + 654311424)
let partial = Entry(path:artifact,kind:"CargoArtifactGroup",decision:"reject",reason:"Moved 2 of 123 files.",action:"partially moved to Trash",bytes:654311424,days_idle:0,snapshot:second.snapshot)
let interrupted = Report(id:"103",timestamp_unix:0,items:[partial],decision_schema:"3",worktree_reviews:[review])
precondition(interrupted.approved.isEmpty && interrupted.total == 0)
precondition(interrupted.cleanupResult.contains("2 of 123") && interrupted.cleanCommand(row:0) == nil)
let worktreesOnly = Report(id:"104",timestamp_unix:0,items:[],decision_schema:"3",worktree_reviews:[review])
precondition(worktreesOnly.approved.isEmpty && worktreesOnly.total == 0)
precondition(worktreesOnly.cleanCommand(row:0) == nil)
m.report = fixture
precondition(fixture.suggestions.map { $0.offset } == [1,2])
precondition(fixture.cleanCommand(row:0)==nil && fixture.cleanCommand(row:3)==nil)
precondition(fixture.cleanCommand(row:1)==["clean","101","1"])
m.clean(reportID:"older", row:1)
m.clean(reportID:"101", row:0)
precondition(!m.busy && m.prompt == nil)
m.cleanAll(reportID:"101")
precondition(m.prompt?.args == ["clean","101","all"])
m.prompt = nil
if CommandLine.arguments.contains("--worktrees") { m.details = true; m.showWorktrees = true }
if CommandLine.arguments.contains("--saved") { m.reviewing = true }
if CommandLine.arguments.contains("--details") { m.details = true }
if CommandLine.arguments.contains("--current") { m.reload() }
if CommandLine.arguments.contains("--light") { app.appearance = NSAppearance(named: .aqua) }
let view = NSHostingView(rootView: Content(model: m).background(Color(nsColor:.windowBackgroundColor)))
let frame = NSRect(x:0,y:0,width:440,height:410)
let window = NSWindow(contentRect:frame,styleMask:.borderless,backing:.buffered,defer:false)
window.contentView = view
view.frame = frame
view.layoutSubtreeIfNeeded()
let rep = view.bitmapImageRepForCachingDisplay(in: frame)!
view.cacheDisplay(in:frame,to:rep)
try rep.representation(using:.png,properties:[:])!.write(to:URL(fileURLWithPath:"target/preview.png"))
let editor = NSHostingView(rootView: FeedbackControl(model: m, reportID: "101", candidateID: "1", startEditing: true).padding(16).frame(width: 440).background(Color(nsColor: .windowBackgroundColor)))
let editorFrame = NSRect(x: 0, y: 0, width: 440, height: 105)
let editorWindow = NSWindow(contentRect: editorFrame, styleMask: .borderless, backing: .buffered, defer: false)
editorWindow.contentView = editor
editor.frame = editorFrame
editor.layoutSubtreeIfNeeded()
let editorRep = editor.bitmapImageRepForCachingDisplay(in: editorFrame)!
editor.cacheDisplay(in: editorFrame, to: editorRep)
try editorRep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "target/preview-feedback.png"))
delegate.applicationDidFinishLaunching(Notification(name:NSApplication.didFinishLaunchingNotification))
precondition(delegate.item.button?.image != nil)
m.report = fixture
precondition(delegate.item.button?.title == " 2")
m.report = Report(id:"102", timestamp_unix:0, items:[blocked])
precondition(delegate.item.button?.title == "")
precondition(delegate.item.button?.action == #selector(Delegate.toggle))
precondition(delegate.item.button?.target === delegate)
precondition(delegate.panel.contentViewController != nil)
precondition(delegate.panel.contentSize.width == 440)
print("Menu button, popover, individual/bulk selection and YOLO confirmation verified")
