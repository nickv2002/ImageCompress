import Foundation
import Observation
import AppKit

enum JobStatus: Equatable {
    case queued, running(String), done, skipped(String), failed(String)
}

struct JobItem: Identifiable, Equatable {
    let id = UUID()
    var path: String
    var isDirectory: Bool
    var status: JobStatus = .queued
    var inBytes: UInt64?
    var outBytes: UInt64?
    var output: String?
    var trace: [TraceEntry] = []
    /// The engine's remark about this result (e.g. why a PNG got no colour palette).
    var note: String?
    /// Both JPEG encoders' results, when both were tried.
    var contest: Contest?
    var name: String { (path as NSString).lastPathComponent }
    var url: URL { URL(fileURLWithPath: path) }
    var savings: Double? {
        guard let i = inBytes, let o = outBytes, i > 0 else { return nil }
        return (Double(i) - Double(o)) / Double(i)
    }
    var revealURL: URL { URL(fileURLWithPath: output ?? path) }
    /// The undo entry for this result, and whether it has been undone.
    /// A copy of this result's undo entry, so rows never observe the whole undo list (that made every row
    /// re-render on every finished file: quadratic in big runs).
    var undoEntry: UndoEntry?
    var undoID: UUID? { undoEntry?.id }
    var restored = false
    /// The settings of the run that made this result or skipped this file (to offer processing it again when they change).
    var madeWith: Options?
    /// The symlink-resolved path, worked out once: matching engine events against it is a hot path.
    let key: String

    init(path: String, isDirectory: Bool) {
        self.path = path; self.isDirectory = isDirectory
        key = URL(fileURLWithPath: path).resolvingSymlinksInPath().path
    }
}

@MainActor @Observable
final class JobStore {
    static let shared = JobStore()

    var items: [JobItem] = []
    var presetName: String
    /// One-run overrides edited in the inspector (applied on top of the preset).
    var overrides = Options()
    var isRunning = false
    var totals: Totals?
    var lastError: String?
    /// A heads-up that is not an error (e.g. undo copies of network files are temporary).
    var notice: String?
    var showUndoHistory = false
    private var runOutputs: [URL] = []
    /// Rows of this run that have an undo record, for Edit > Undo.
    private var runUndoable: [UUID] = []
    /// Files of the last run that were put back since (shown in the footer).
    private(set) var undoneInRun = 0
    let undoStore: UndoStore
    /// A notice that must survive the start of the next run (it is about the files that run compresses).
    private var carryNotice: String?
    /// The settings showing when the Compress Again banner was dismissed (or when a Finder hand-off gave the
    /// window its own settings back): the banner stays hidden until they change or another run finishes.
    private var offerDismissedAt: Options?
    var progressDone = 0
    var progressTotal = 0
    private var runner: EngineRunner?
    private var stopRequested = false
    /// Files arrived while a run was in progress: start another run for them when it ends.
    private var runAgain = false
    /// What the window was set to before a Finder hand-off took over the preset.
    private struct Saved { var presetName: String; var overrides: Options; var choice: [String]?; var legacy: String? }
    private var handoffRestore: Saved?
    /// Finder hand-off ids already taken this session.
    private var usedJobs = Set<String>()

    let presets: PresetStore
    let settings: AppSettings

    private let defaults: UserDefaults

    init(presets: PresetStore = .shared, settings: AppSettings = .shared, defaults: UserDefaults = .standard, undoStore: UndoStore = .shared) {
        self.defaults = defaults
        self.undoStore = undoStore
        self.presets = presets
        self.settings = settings
        presetName = settings.defaultPreset
        if presets.preset(named: presetName) == nil { presetName = "" }
        restoreChoice(orDefault: isStock)
    }

    /// The Format/Quality toolbar choice is sticky: the (formatTag, qualityTag) pair is remembered across runs and launches.
    private static let choiceKey = "axisChoice"
    private static let legacyChoiceKey = "simpleChoice"   // pre-presets "keep|lossless" form, migrated on read
    /// What a fresh install (nothing stored) starts on: Preserve format + Lossless.
    static let defaultChoice = AxisSet.defaultChoice
    var axisChoice: (format: String, quality: String)? {
        let d = defaults
        if let a = d.stringArray(forKey: Self.choiceKey), a.count == 2 { return (a[0], a[1]) }
        if let c = d.string(forKey: Self.legacyChoiceKey).flatMap(SimpleChoice.init(stored:)) {
            return (AxisTags.formatTag(c.format), AxisTags.qualityTag(c.quality))
        }
        return nil
    }
    func rememberChoice(format: String, quality: String) {
        defaults.set([format, quality], forKey: Self.choiceKey)
        defaults.removeObject(forKey: Self.legacyChoiceKey)
    }
    /// Applies a favorite as this run's overrides and makes its pair the sticky choice.
    func choose(_ p: AxisPreset) {
        presets.axisSet.apply(p, to: &overrides)
        rememberChoice(format: p.format, quality: p.quality)
    }
    /// Re-applies the sticky pair. If no favorite has exactly that pair any more (it was unfavorited), the
    /// nearest one runs instead and the stored pair is left alone; unfavoriting while a pair is active
    /// never changes the current overrides (the pickers show Custom instead).
    /// `orDefault`: with nothing stored, fall back to Preserve + Lossless (launch only, and only when the stock preset is active).
    /// The sticky pair that Reset puts back for the current preset (only the stock preset falls back to the default pair).
    private var stickyChoice: (format: String, quality: String)? { isStock ? (axisChoice ?? Self.defaultChoice) : axisChoice }
    /// No saved preset underneath: the toolbar's Format and Quality are the whole recipe.
    var isStock: Bool { preset == nil }
    /// True when the inspector holds changes beyond the toolbar's own pair: Reset and Save as Preset have something to do.
    var hasOneRunChanges: Bool { overrides != restingOverrides }
    /// The overrides when nothing was edited: just the toolbar's pair.
    var restingOverrides: Options { presets.axisSet.baseline(stickyChoice) }
    /// The presets menu checks a preset only when it runs exactly as saved (its own format and quality, no edits).
    func isActive(_ p: Preset) -> Bool {
        presetName == p.name && overrides == presets.axisSet.baseline(nil)
    }

    func restoreChoice(orDefault: Bool = false) {
        let set = presets.axisSet
        guard let c = orDefault ? (axisChoice ?? Self.defaultChoice) : axisChoice else { return }
        if let p = set.resolve(format: c.format, quality: c.quality, touched: .format) { set.apply(p, to: &overrides) }
    }

    /// Drops one-run changes and goes back to the toolbar's pair. Same rule as launch: with no stored choice the
    /// stock preset's default pair is what the toolbar shows, so it must come back too (else it reads "Custom").
    func resetOverrides() {
        overrides = Options()
        restoreChoice(orDefault: isStock)
    }

    var preset: Preset? { presetName.isEmpty ? nil : presets.preset(named: presetName) }
    /// How alerts name what is about to run.
    var recipeName: String {
        if let p = preset { return "Preset “\(p.name)”" }
        if let c = axisChoice { return "“\(AxisTags.formatTitle(c.format)), \(AxisTags.qualityTitle(c.quality))”" }
        return "This setting"
    }
    var hasQueued: Bool { items.contains { $0.status == .queued } }
    var queuedCount: Int { items.count { $0.status == .queued } }
    var effectiveOptions: Options { AppSettings.effective(base: settings.base, preset: preset, overrides: overrides) }

    private static func key(_ p: String) -> String { URL(fileURLWithPath: p).resolvingSymlinksInPath().path }

    /// A file the engine found inside a dropped folder, spelled the way the user dropped that folder
    /// (e.g. /tmp/x rather than /private/tmp/x), so rows from the same place show the same folder.
    static func spelled(_ path: String, like folders: [String]) -> String {
        let k = key(path)
        for f in folders {
            let fk = key(f)
            if k.hasPrefix(fk + "/") { return f + k.dropFirst(fk.count) }
        }
        return path
    }

    /// Queues files. A file already in the list is queued again once it has finished (a folder, or a file
    /// that is waiting or running, is left as it is). `prepareAgain` has already put back the originals it could.
    func add(_ urls: [URL]) {
        var asIs: [String] = []
        for u in urls where u.isFileURL {
            let k = Self.key(u.path)
            // an earlier result whose original could not be put back is compressed as it is: say so
            if items.contains(where: { $0.status == .done && !$0.restored && $0.output.map(Self.key) == k }) { asIs.append(u.lastPathComponent) }
            if let n = items.firstIndex(where: { $0.key == k }) {
                let row = items[n]
                guard !row.isDirectory, isFinished(row.status) else { continue }
                items[n] = JobItem(path: row.path, isDirectory: false)
                continue
            }
            let dir = (try? u.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? false
            items.append(JobItem(path: u.path, isDirectory: dir))
        }
        if !asIs.isEmpty { sayCompressedAsIs(asIs) }
    }

    /// Drops, Add Files and Open With: queue the files and start right away (the Process button remains for
    /// anything left queued, e.g. after cancelling the Trash confirmation). Files added mid-run join the next run.
    /// Earlier results that can still be undone are put back to their originals first (see `prepareAgain`).
    func ingest(_ urls: [URL]) {
        // A dragged screenshot thumbnail first moves to where screenshots are saved.
        prepareAgain(urls.map { ScreenshotDrop.adopt($0) }) { [self] urls in
            add(urls)
            guard settings.autoProcess else { return }
            if isRunning { runAgain = hasQueued } else { process() }
        }
    }

    /// Removes finished/queued rows (never ones that are mid-run).
    func remove(ids: Set<UUID>) {
        items.removeAll { ids.contains($0.id) && !isRunningStatus($0.status) }
        if items.isEmpty { totals = nil; lastError = nil }
    }

    func clear() { if !isRunning { items.removeAll(); totals = nil; lastError = nil; progressDone = 0; progressTotal = 0 } }

    /// Dock drops, Open With, Services and imagecompress://job/<uuid> all end up here.
    func handleOpen(_ urls: [URL]) {
        var files: [URL] = []
        for u in urls {
            if u.scheme == AppGroup.urlScheme {
                let id = u.lastPathComponent
                guard u.host == "job", let job = JobFile.take(uuid: id) else {
                    // The same link can arrive twice (Apple Event and open-URLs); only an unseen one is an error.
                    if !usedJobs.contains(id) { notice = "That ImageCompress link has expired or was already used. Choose the action in Finder again." }
                    continue
                }
                usedJobs.insert(id)
                presets.reload()
                // The hand-off runs with its own preset, then the window goes back to what the user had chosen.
                if handoffRestore == nil {
                    handoffRestore = .init(presetName: presetName, overrides: overrides,
                                           choice: defaults.stringArray(forKey: Self.choiceKey), legacy: defaults.string(forKey: Self.legacyChoiceKey))
                }
                // A handed-off preset starts from itself: the toolbar's one-run overrides must not leak into it.
                if let p = job.preset {
                    if let resolved = presets.resolve(p) { choosePreset(resolved.name) }
                    else { notice = "The preset “\(p)” no longer exists, so the current settings were used." }
                }
                if let o = job.overrides { overrides = Options(o) }
                let start = job.start == true
                prepareAgain(job.paths.map { URL(fileURLWithPath: $0) }) { [self] urls in
                    add(urls)
                    if start { if isRunning { runAgain = true } else if hasQueued { process() } else { restoreAfterHandoff() } }
                }
            } else {
                files.append(u)
            }
        }
        if !files.isEmpty { ingest(files) }
    }

    private func restoreAfterHandoff() {
        guard let r = handoffRestore else { return }
        handoffRestore = nil
        presetName = r.presetName; overrides = r.overrides
        if let c = r.choice { defaults.set(c, forKey: Self.choiceKey) }
        if let l = r.legacy { defaults.set(l, forKey: Self.legacyChoiceKey) }
        offerDismissedAt = effectiveOptions   // the window's own settings coming back is no change to point out
    }

    func process() {
        guard !isRunning, hasQueued else { return }
        presets.reload()
        settings.reloadBase()
        let options = effectiveOptions
        let targets = items.filter { $0.status == .queued }
        // Cancelling the Trash/Delete confirmation of a hand-off also drops its preset.
        guard confirmOriginals(options, paths: targets.map(\.path)) else { restoreAfterHandoff(); return }
        let targetIDs = Set(targets.map(\.id))
        runOptions = effectiveOptions
        let runner = EngineRunner(executable: EngineRunner.bundledExecutable())
        self.runner = runner
        isRunning = true; totals = nil; lastError = nil; notice = carryNotice; carryNotice = nil; stopRequested = false; runOutputs = []; runUndoable = []; undoneInRun = 0
        let backupDir = settings.keepUndo ? undoStore.backupDir : nil
        progressDone = 0; progressTotal = targets.count
        Feedback.update(done: 0, total: progressTotal)
        let stream = runner.run(paths: targets.map(\.path), options: options, backupDir: backupDir)
        Task {
            do {
                // Events are applied in batches about ten times a second: one list update per batch instead of
                // three per file keeps the window responsive in big runs.
                // The enclosing task holds `self` for the whole run anyway, and `defer` cancels this one with it.
                let flusher = Task { @MainActor in
                    while !Task.isCancelled { try? await Task.sleep(for: .milliseconds(100)); self.flushEvents() }
                }
                defer { flusher.cancel() }
                for try await e in stream { pendingEvents.append(e) }
            } catch {
                lastError = error.localizedDescription
            }
            flushEvents()
            for i in items.indices {
                // only this run's folders: one dropped mid-run is still waiting for the next run
                if items[i].isDirectory, targetIDs.contains(items[i].id), items[i].status == .queued || isRunningStatus(items[i].status) {
                    // a stopped folder only had part of its files processed: don't call it done
                    items[i].status = stopRequested ? .skipped("Stopped before every file was processed") : .done
                }
                else if isRunningStatus(items[i].status) { items[i].status = .failed("Stopped") }
            }
            // A non-zero exit just means some images failed; say so plainly instead of the raw status.
            let failed = items.filter { if case .failed = $0.status { return !$0.isDirectory } else { return false } }.count
            if lastError != nil, failed > 0 { lastError = nil; if totals == nil { let done = items.filter { $0.status == .done && !$0.isDirectory }; totals = Totals(processed: done.count, skipped: 0, failed: failed, inBytes: done.reduce(0) { $0 + ($1.inBytes ?? 0) }, outBytes: done.reduce(0) { $0 + ($1.outBytes ?? 0) }) } }
            // Results arrive in completion order; settle into a stable, Finder-like order.
            items.sort { $0.path.localizedStandardCompare($1.path) == .orderedAscending }
            isRunning = false
            self.runner = nil
            // Inspector changes stay for the next drop (every drop is a run now); only a Finder hand-off is undone.
            offerDismissedAt = nil   // new results: a dismissed offer may show again
            if !(runAgain && !stopRequested) { restoreAfterHandoff() }
            undoStore.prune()
            registerRunUndo(runUndoable)
            Feedback.finish(totals: totals, error: lastError, revealing: runOutputs)
            if runAgain && !stopRequested { runAgain = false; process() } else { runAgain = false }
        }
    }

    /// Picking a preset starts from that preset: one-run changes made in the inspector are dropped,
    /// so the Goal control and the toolbar always agree.
    func choosePreset(_ name: String) {
        guard name != presetName || !overrides.values.isEmpty else { return }
        presetName = name
        overrides = Options()
        defaults.removeObject(forKey: Self.choiceKey)   // the preset's own format/quality win
        defaults.removeObject(forKey: Self.legacyChoiceKey)
    }

    /// Toolbar title: the preset, marked when the inspector has changed anything on top of it.
    var presetTitle: String { !hasOneRunChanges ? presetName : "\(presetName) + changes" }
    /// Back to no saved preset: just the toolbar's Format and Quality.
    func chooseNoPreset() {
        guard !presetName.isEmpty else { return }
        presetName = ""; overrides = Options(); restoreChoice(orDefault: true)
    }

    /// Puts one finished file back the way it was.
    func undo(_ id: UUID) { undo([id]) }

    /// The history sheet undid an entry: update its row, if it is in the list.
    func markRestored(undoID: UUID) {
        if let m = items.firstIndex(where: { $0.undoID == undoID }) { items[m].restored = true; items[m].undoEntry = nil }
    }

    /// Rows that can still be put back.
    func canUndo(_ ids: [UUID]) -> Bool { items.contains { ids.contains($0.id) && $0.undoID != nil && !$0.restored } }

    /// Puts several files back, one after another; rows already restored are skipped.
    @discardableResult
    func undo(_ ids: [UUID]) -> Task<Void, Never> {
        Task {
            var failures: [String] = []
            for id in ids {
                guard let n = items.firstIndex(where: { $0.id == id }), let uid = items[n].undoID, !items[n].restored else { continue }
                let name = items[n].name
                do {
                    try await undoStore.undo(uid)
                    if let m = items.firstIndex(where: { $0.id == id }) {
                        items[m].restored = true; items[m].undoEntry = nil
                        // the footer describes the last run: take this file back out of its savings
                        if runUndoable.contains(id), var t = totals {
                            t.processed = max(t.processed - 1, 0); undoneInRun += 1
                            t.inBytes -= min(t.inBytes, items[m].inBytes ?? 0); t.outBytes -= min(t.outBytes, items[m].outBytes ?? 0)
                            totals = t
                        }
                    }
                } catch { failures.append("\(name): \(error.localizedDescription)") }
            }
            lastError = failures.isEmpty ? nil : "Could not undo " + failures.joined(separator: "; ")
        }
    }

    /// Edit > Undo after a run: "Undo Compress 5 Images". Registered on the main window so ⌘Z works like Finder's.
    private func registerRunUndo(_ ids: [UUID]) {
        guard !ids.isEmpty else { return }
        let window = NSApp.windows.first { $0.identifier?.rawValue.hasPrefix("main") == true } ?? NSApp.mainWindow
        guard let um = window?.undoManager else { return }
        um.registerUndo(withTarget: self) { store in MainActor.assumeIsolated { store.undo(ids) } }
        let one = ids.count == 1 ? items.first { $0.id == ids[0] }?.name : nil
        um.setActionName(one.map { "Compress “\($0)”" } ?? "Compress \(ids.count) Images")
    }

    /// Files still waiting when the current run ends get a run of their own.
    func processWhenFinished() { if isRunning { runAgain = hasQueued } }

    func stop() { stopRequested = true; runner?.stop() }

    /// Asks before originals are deleted or trashed. When some files sit on a volume with no Trash (most network
    /// shares), says up front that those will fail: it never keeps or deletes them instead of trashing.
    private func confirmOriginals(_ o: Options, paths: [String]) -> Bool {
        if o.originalsMode == "trash", let volume = UndoStore.volumesWithoutTrash(paths).first {
            let alert = NSAlert()
            alert.messageText = "“\(volume)” has no Trash"
            alert.informativeText = "\(recipeName) moves replaced originals to the Trash, which this volume (usually a network share) does not have. Files there will fail and stay as they are; the rest are processed. To process them, \(Self.chooseOriginals)"
            alert.addButton(withTitle: "Continue")
            alert.addButton(withTitle: "Cancel")
            return alert.runModal() == .alertFirstButtonReturn
        }
        return confirmIfDestructive(o)
    }

    nonisolated static let chooseOriginals = "choose Keep or Delete for Originals in the inspector, the preset, or Settings → Defaults."
    /// The start of the engine's no-Trash error (`pipeline::NO_TRASH`), up to its command-line advice.
    nonisolated static let noTrashLead = "could not move the original to the Trash (network shares often have none), so nothing was changed."

    /// Engine errors in the app's words: the no-Trash failure points to the app's controls, not to flags.
    nonisolated static func appWording(_ error: String) -> String {
        error.hasPrefix(noTrashLead) ? "\(noTrashLead) To process it, \(chooseOriginals)" : error
    }

    private func confirmIfDestructive(_ o: Options) -> Bool {
        let mode = o.originalsMode
        guard mode == "delete" || (mode == "trash" && settings.confirmTrash) else { return true }
        let alert = NSAlert()
        alert.messageText = mode == "delete" ? "Permanently delete the original files?" : "Move the original files to the Trash?"
        alert.informativeText = mode == "delete"
            ? "\(recipeName) deletes each original once a smaller result has replaced it. Change this in Settings → Defaults, or in the preset."
            : "\(recipeName) moves each original to the Trash once a smaller result has replaced it."
        alert.addButton(withTitle: "Continue")
        alert.addButton(withTitle: "Cancel")
        if mode == "delete" { alert.alertStyle = .warning }
        return alert.runModal() == .alertFirstButtonReturn
    }

    private func isRunningStatus(_ s: JobStatus) -> Bool { if case .running = s { return true } else { return false } }
    private func isFinished(_ s: JobStatus) -> Bool { s != .queued && !isRunningStatus(s) }

    private func index(for path: String) -> Int {
        if let i = items.lastIndex(where: { $0.path == path }) { return i }   // same spelling: no file-system call
        let k = Self.key(path)
        if let i = items.firstIndex(where: { $0.key == k }) { return i }
        items.append(JobItem(path: Self.spelled(path, like: items.filter(\.isDirectory).map(\.path)), isDirectory: false))
        return items.count - 1
    }

    private func tick() {
        progressDone += 1
        Feedback.update(done: progressDone, total: max(progressTotal, progressDone))
    }

    private var pendingEvents: [JobEvent] = []
    /// The settings of the run in progress as the window had them (before a Keep Originals fallback).
    private var runOptions: Options?
    private func flushEvents() {
        guard !pendingEvents.isEmpty else { return }
        let batch = pendingEvents; pendingEvents = []
        for e in batch { apply(e) }
    }

    func apply(_ e: JobEvent) {
        switch e {
        case .queued(let n): progressTotal = max(progressTotal, n)
        case .started(let p): items[index(for: p)].status = .running("Starting")
        case .stage(let p, let s): items[index(for: p)].status = .running(s)
        case .finished(let p, let out, let i, let o, _, let trace, let undo, let note, let contest):
            let n = index(for: p)
            items[n].status = .done; items[n].inBytes = i; items[n].outBytes = o; items[n].output = out; items[n].trace = trace; items[n].note = note; items[n].contest = contest
            items[n].madeWith = runOptions
            runOutputs.append(URL(fileURLWithPath: out))
            if let undo {
                let e = UndoEntry(name: items[n].name, inBytes: i, outBytes: o, undo: undo, source: p)
                undoStore.add(e); items[n].undoEntry = e; items[n].restored = false; runUndoable.append(items[n].id)
            }
            tick()
        case .skipped(let p, let r):
            let n = index(for: p)
            items[n].status = .skipped(r); items[n].madeWith = runOptions; tick()
        case .failed(let p, let err): items[index(for: p)].status = .failed(Self.appWording(err)); tick()
        case .totals(let t): totals = t
        case .unknown: break
        }
    }

    // MARK: Compressing again from the original

    /// A file added again whose earlier result can still be undone (it is that result, or the original it was
    /// made from) is put back to its original first, so the original, not the earlier result, is compressed
    /// with the current settings. Then `body` gets the files to queue; with no such file it runs right away.
    func prepareAgain(_ urls: [URL], executable: URL? = nil, then body: @escaping @MainActor ([URL]) -> Void) {
        let busy = Set(items.filter { !isFinished($0.status) }.map(\.key))
        let files = urls.filter { $0.isFileURL && !busy.contains(Self.key($0.path)) }
        let found = undoStore.plans(for: files.map(\.path))
        guard found.contains(where: { $0 != .asNew }) else { body(urls); return }
        let plan = Dictionary(zip(files, found), uniquingKeysWith: { a, _ in a })
        Task { body(await restoreOriginals(urls.map { ($0, plan[$0] ?? .asNew) }, executable: executable)) }
    }

    /// Puts the originals back for `plans` and returns the files to queue: each original in place of the file
    /// that was added. A file whose original the engine refuses to put back (it checks more than `blocker`
    /// does) is left exactly as it is and not queued; the reason is shown in the footer.
    func restoreOriginals(_ plans: [(URL, AgainPlan)], executable: URL? = nil) async -> [URL] {
        let exe = executable ?? CLI.executable()
        var out: [URL] = [], failures: [String] = []
        for (u, plan) in plans {
            guard case .fromOriginal(let e, var source) = plan else { out.append(u); continue }
            do { try await undoStore.undo(e.id, executable: exe) }
            catch { failures.append("“\(u.lastPathComponent)”: \(error.localizedDescription)"); continue }
            var undone = [e]
            // The original may itself be an earlier result (compressed again before this existed): go back to the first.
            for _ in 0..<8 {
                guard case .fromOriginal(let older, let s) = undoStore.plans(for: [source], outputsOnly: true)[0],
                      (try? await undoStore.undo(older.id, executable: exe)) != nil else { break }
                undone.append(older); source = s
            }
            resetRows(undone: undone, source: source)
            out.append(URL(fileURLWithPath: source))
        }
        // A notice, not lastError: the run that starts next for the other files would clear an error.
        if !failures.isEmpty {
            let say = "Could not put the original back, so nothing was compressed or changed for " + failures.joined(separator: "; ")
            notice = [carryNotice, say].compactMap { $0 }.joined(separator: " ")
            carryNotice = notice
        }
        return out
    }

    /// The rows of the results just undone become one waiting row for their original.
    private func resetRows(undone: [UndoEntry], source: String) {
        let ids = Set(undone.map(\.id)), src = Self.key(source)
        let gone = Set(undone.map { Self.key($0.undo.output) })
        let hits = items.indices.filter { i in
            let r = items[i]
            return !r.isDirectory && !isRunningStatus(r.status) && (r.undoID.map(ids.contains) == true || r.key == src || gone.contains(r.key))
        }
        guard let first = hits.first else { return }
        let path = items[first].key == src ? items[first].path : source
        for i in hits.dropFirst().reversed() { items.remove(at: i) }
        items[first] = JobItem(path: path, isDirectory: false)
    }

    private func sayCompressedAsIs(_ names: [String]) {
        let one = names.count == 1
        let what = one ? "“\(names[0])” is" : "\(names.count) images are"
        let why = !settings.keepUndo ? "Undo copies are turned off, so no original was kept"
            : one ? "its original copy is no longer available" : "their original copies are no longer available"
        notice = [carryNotice, "\(what) compressed again as it is now: \(why)."].compactMap { $0 }.joined(separator: " ")
        carryNotice = notice
    }

    /// What Compress Again from Original does for a row, or nil when it can't.
    private func againPlan(for r: JobItem, live: Set<UUID>? = nil) -> AgainPlan? {
        guard !r.isDirectory else { return nil }
        // a skipped file was never changed: it is processed again as it is
        if case .skipped(let why) = r.status { return Self.redoableSkip(why) ? .asNew : nil }
        guard r.status == .done else { return nil }
        if r.restored { return .asNew }   // its original is already back
        guard let e = r.undoEntry, live?.contains(e.id) ?? undoStore.entries.contains(where: { $0.id == e.id }),
              undoStore.blocker(e) == nil else { return nil }
        return .fromOriginal(e, source: e.sourcePath)
    }

    func canCompressAgain(_ ids: [UUID]) -> Bool { items.contains { ids.contains($0.id) && againPlan(for: $0) != nil } }

    /// Compress Again from Original: puts the originals of these finished rows back and compresses them with
    /// the current settings. Rows whose original can't be put back are left alone.
    func compressAgain(_ ids: [UUID]) {
        let plans = items.filter { ids.contains($0.id) }.compactMap { r in againPlan(for: r).map { (r.url, $0) } }
        guard !plans.isEmpty else { return }
        Task {
            let urls = await restoreOriginals(plans)
            guard !urls.isEmpty else { return }
            add(urls)
            if isRunning { runAgain = hasQueued } else { process() }
        }
    }

    /// Skip reasons that other settings can change (not an empty file or an unsupported format).
    static func redoableSkip(_ why: String) -> Bool { why == "not smaller" || why == "unchanged since last run (history)" }

    // MARK: What a settings change means for finished rows

    /// Options that only decide where a result lives and what became of its original: a change is applied to
    /// the files on disk (`applyFileSettings`) instead of compressing again.
    static let fileHandlingKeys: Set<String> = ["originals", "destination", "suffix", "preserve-dates"]
    /// Options that only pick the inputs or pace a run, or decide whether a result is kept (it was): nothing to
    /// do for a finished file.
    static let ignoredWhenDone: Set<String> = ["jobs", "history", "recursive", "include-hidden", "min-size", "overwrite", "replace-if"]
    /// The same for a skipped file, which wrote nothing: what happens to originals, or the dates of results,
    /// can't matter, while the keep rule and history can decide whether it is processed at all.
    static let ignoredWhenSkipped: Set<String> = ["jobs", "recursive", "include-hidden", "min-size", "originals", "preserve-dates"]

    /// Keys whose values differ, a missing key counting as its default (`defaults`).
    static func changedKeys(_ a: Options, _ b: Options, defaults: Options = Options()) -> Set<String> {
        Set(a.values.keys).union(b.values.keys).filter { k in (a[k] ?? defaults[k]) != (b[k] ?? defaults[k]) }
    }

    enum RowChange: Equatable {
        case none
        /// Only file-handling options changed: these keys can be applied without encoding again.
        case apply(Set<String>)
        /// Something that changes the encoded image (or, for a skipped file, whether it is processed).
        case reencode
    }

    /// What the current settings change for a row. Only keys changed since the settings were last acknowledged
    /// count (the banner dismissed, or a Finder hand-off giving the window its own settings back), and only
    /// where they also differ from what the row was made with.
    func change(for r: JobItem, now: Options, defaults: Options) -> RowChange {
        guard let m = r.madeWith, !r.isDirectory else { return .none }
        var keys = Self.changedKeys(m, now, defaults: defaults)
        if let seen = offerDismissedAt { keys.formIntersection(Self.changedKeys(seen, now, defaults: defaults)) }
        if case .skipped = r.status { return keys.subtracting(Self.ignoredWhenSkipped).isEmpty ? .none : .reencode }
        keys.subtract(Self.ignoredWhenDone)
        // dates are only ever set from the original; turning that off has nothing to undo
        if (now["preserve-dates"] ?? defaults["preserve-dates"]) != .bool(true) { keys.remove("preserve-dates") }
        if keys.isEmpty { return .none }
        guard keys.isSubset(of: Self.fileHandlingKeys) else { return .reencode }
        // a result that took its original's name can't move: only compressing again from the original can
        if let e = r.undoEntry, e.undo.output == e.sourcePath, !keys.isDisjoint(with: ["destination", "suffix"]) { return .reencode }
        return .apply(keys)
    }

    private var schemaDefaults: Options { SchemaStore.shared.schema.defaults }

    /// Rows the settings banner offers to process again: finished with other image settings than the current
    /// ones and still undoable, or skipped under other settings (nothing was written, so they just run again).
    /// Empty during a run, and after the banner was dismissed until the settings change.
    var redoOffer: [UUID] {
        guard !isRunning, items.contains(where: { $0.madeWith != nil }) else { return [] }
        let now = effectiveOptions, defaults = schemaDefaults
        guard now != offerDismissedAt else { return [] }
        let live = Set(undoStore.entries.map(\.id))
        return items.filter { r in
            guard !r.restored, change(for: r, now: now, defaults: defaults) == .reencode, let plan = againPlan(for: r, live: live) else { return false }
            if case .fromOriginal = plan { return true }
            if case .skipped = r.status { return true }
            return false
        }.map(\.id)
    }

    /// Finished rows whose originals, destination, suffix or dates settings changed, and nothing else that
    /// matters: the banner offers to apply that to the files (no encoding). Needs the row's undo record.
    var applyOffer: (ids: [UUID], keys: Set<String>) {
        guard !isRunning, items.contains(where: { $0.madeWith != nil }) else { return ([], []) }
        let now = effectiveOptions, defaults = schemaDefaults
        guard now != offerDismissedAt else { return ([], []) }
        var ids: [UUID] = [], keys = Set<String>()
        for r in items where r.status == .done && !r.restored {
            guard let e = r.undoEntry, undoStore.blocker(e) == nil, case .apply(let k) = change(for: r, now: now, defaults: defaults) else { continue }
            ids.append(r.id); keys.formUnion(k)
        }
        return (ids, keys)
    }

    /// Applies the changed file-handling settings to these finished rows: moves or renames results, sends
    /// originals to the Trash, deletes them or puts them back, and sets dates. Nothing is encoded again.
    func applyFileSettings(_ ids: [UUID], executable: URL = CLI.executable()) async {
        let now = effectiveOptions, defaults = schemaDefaults
        var failures: [String] = []
        for id in ids {
            guard let n = items.firstIndex(where: { $0.id == id }), let m = items[n].madeWith, let e = items[n].undoEntry,
                  case .apply(let keys) = change(for: items[n], now: now, defaults: defaults) else { continue }
            let pick = { (o: Options) in Options(o.values.filter { Self.fileHandlingKeys.contains($0.key) }) }
            var to = pick(m)
            for k in keys { to[k] = now[k] ?? defaults[k] }
            let name = items[n].name
            do {
                let updated = try await undoStore.apply(e.id, from: pick(m), to: to, executable: executable)
                guard let i = items.firstIndex(where: { $0.id == id }) else { continue }
                items[i].undoEntry = updated
                items[i].output = updated.undo.output
                var made = m
                for k in keys { made[k] = to[k] }
                items[i].madeWith = made
            } catch { failures.append("\(name): \(error.localizedDescription)") }
        }
        lastError = failures.isEmpty ? nil : "Could not apply the new settings to " + failures.joined(separator: "; ")
        offerDismissedAt = effectiveOptions
    }

    /// Files of the last run that were skipped only because their new format came out larger, while the
    /// settings are unchanged since: the banner offers to keep those conversions (`keepLargerConversions`).
    var largerConversions: [UUID] {
        guard !isRunning else { return [] }
        let now = effectiveOptions
        guard now != offerDismissedAt, (now.string("replace-if") ?? "smaller") == "smaller" else { return [] }
        return items.filter { r in
            guard case .skipped("not smaller") = r.status, let m = r.madeWith, m == now else { return false }
            return Self.changesFormat(r.path, m)
        }.map(\.id)
    }

    /// Does `o` convert the file at `path` to another format?
    static func changesFormat(_ path: String, _ o: Options) -> Bool {
        let f = o.string("format") ?? "keep"
        guard f != "keep" else { return false }
        let ext = (path as NSString).pathExtension.lowercased()
        let same: [String: Set<String>] = ["jpeg": ["jpg", "jpeg"], "png": ["png"], "webp": ["webp"], "heic": ["heic", "heif"], "avif": ["avif"], "jxl": ["jxl"]]
        return !(same[f]?.contains(ext) ?? false)
    }

    /// Keeps converted files even when they are larger (Replace when: smaller, or any size when converting)
    /// and processes `ids` again with that.
    func keepLargerConversions(_ ids: [UUID]) {
        overrides["replace-if"] = .string("smaller-or-converted")
        compressAgain(ids)
    }

    /// What the settings banner shows. Only one at a time, in this order: larger conversions, then process
    /// again (it puts originals back and redoes everything, so it covers any file-handling change too), then
    /// apply the file-handling settings.
    enum Banner: Equatable {
        case none
        case larger([UUID])
        case redo([UUID])
        case apply([UUID], ApplyWording)
        var ids: [UUID] {
            switch self { case .none: []; case .larger(let i), .redo(let i), .apply(let i, _): i }
        }
    }
    var banner: Banner {
        let larger = largerConversions
        if !larger.isEmpty { return .larger(larger) }
        let redo = redoOffer
        if !redo.isEmpty { return .redo(redo) }
        let apply = applyOffer
        guard !apply.ids.isEmpty else { return .none }
        let originals = effectiveOptions.string("originals") ?? schemaDefaults.string("originals") ?? "trash"
        return .apply(apply.ids, Self.applyWording(apply.keys, count: apply.ids.count, originals: originals))
    }

    struct ApplyWording: Equatable {
        var text: String
        var button: String
        /// Deleting originals asks first; the button title then ends in "…".
        var deletes: Bool
    }

    /// What the apply offer says and does, from the file-handling options that changed and the current
    /// Originals setting.
    static func applyWording(_ keys: Set<String>, count n: Int, originals: String) -> ApplyWording {
        let deletes = keys.contains("originals") && originals == "delete"
        let one = n == 1
        if keys == ["originals"] {
            switch originals {
            case "delete": return .init(text: one ? "Originals are now deleted. Delete this image's original?" : "Originals are now deleted. Delete the originals of these \(n) images?", button: "Delete Originals…", deletes: true)
            case "keep": return .init(text: one ? "Originals are now kept. Put this image's original back?" : "Originals are now kept. Put the originals of these \(n) images back?", button: "Put Back", deletes: false)
            default: return .init(text: one ? "Originals now go to the Trash. Move this image's original there?" : "Originals now go to the Trash. Move the originals of these \(n) images there?", button: "Move to Trash", deletes: false)
            }
        }
        if keys == ["suffix"] { return .init(text: one ? "The suffix changed. Rename this result?" : "The suffix changed. Rename these \(n) results?", button: "Rename", deletes: false) }
        if keys.isSubset(of: ["destination", "suffix"]) { return .init(text: one ? "The destination changed. Move this result there?" : "The destination changed. Move these \(n) results there?", button: "Move", deletes: false) }
        if keys == ["preserve-dates"] { return .init(text: one ? "Give this result its original's date?" : "Give these \(n) results their originals' dates?", button: "Set Dates", deletes: false) }
        return .init(text: one ? "File settings changed. Apply them to this image's files?" : "File settings changed. Apply them to the files of these \(n) images?", button: deletes ? "Apply…" : "Apply", deletes: deletes)
    }

    /// Title and message of the confirmation before originals are deleted.
    static func deleteConfirmation(count n: Int, keepUndo: Bool) -> (title: String, message: String) {
        (n == 1 ? "Delete the original?" : "Delete \(n) originals?",
         keepUndo ? "They are removed now, also from the Trash. Undo can still bring them back for 24 hours." : "They are removed now, also from the Trash.")
    }

    /// Hides the banner until the settings change again or another run finishes.
    func dismissRedoOffer() { offerDismissedAt = effectiveOptions }

    func addViaPanel() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = true
        panel.canChooseFiles = true
        if panel.runModal() == .OK { ingest(panel.urls) }
    }
}
