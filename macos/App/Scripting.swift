import AppKit

/// AppleScript support (`ImageCompress.sdef`). Everything goes through `JobStore`, so scripts behave like the window.
/// Cocoa scripting calls all of this on the main thread.

/// One row of the list, as a script sees it.
@objc(ScriptImage) final class ScriptImage: NSObject {
    @objc let uniqueID: String
    @objc let name: String
    @objc let filePath: String
    @objc let status: String
    @objc let statusMessage: String
    @objc let originalSize: Int
    @objc let newSize: Int
    @objc let outputPath: String

    init(_ item: JobItem) {
        uniqueID = item.id.uuidString
        name = item.name
        filePath = item.path
        switch item.status {
        case .queued: status = "waiting"; statusMessage = ""
        case .running(let stage): status = "running"; statusMessage = stage
        case .done: status = "done"; statusMessage = ""
        case .skipped(let why): status = "skipped"; statusMessage = why
        case .failed(let why): status = "failed"; statusMessage = why
        }
        originalSize = Int(item.inBytes ?? 0)
        newSize = Int(item.outBytes ?? 0)
        outputPath = item.output ?? ""
    }

    override var objectSpecifier: NSScriptObjectSpecifier? {
        guard let app = NSScriptClassDescription(for: NSApplication.self) else { return nil }
        return NSUniqueIDSpecifier(containerClassDescription: app, containerSpecifier: nil, key: "scriptImages", uniqueID: uniqueID)
    }
}

private func fail(_ message: String, code: Int = errOSAGeneralError) {
    let command = NSScriptCommand.current()
    command?.scriptErrorNumber = code
    command?.scriptErrorString = message
}

extension AppDelegate {
    func application(_ sender: NSApplication, delegateHandlesKey key: String) -> Bool { key.hasPrefix("script") }

    private var store: JobStore { .shared }

    @objc var scriptImages: [ScriptImage] { store.items.map(ScriptImage.init) }
    @objc var scriptBusy: Bool { store.isRunning }
    @objc var scriptLastError: String { store.lastError ?? "" }

    /// The toolbar and inspector are locked during a run; so are the script's setters.
    private func editable() -> Bool {
        if store.isRunning { fail("ImageCompress is busy. Wait for the run to finish or use stop processing.") }
        return !store.isRunning
    }

    @objc var scriptPresetNames: [String] {
        store.presets.reload()
        return store.presets.presets.map(\.name)
    }
    @objc var scriptPreset: String {
        get { store.presetName }
        set {
            guard editable() else { return }
            store.presets.reload()
            if newValue.isEmpty { store.chooseNoPreset() }
            else if let p = store.presets.resolve(newValue) {
                store.choosePreset(p.name)
                store.overrides = Options()   // also when it was already the preset in use
            } else { fail("There is no preset named “\(newValue)”.") }
        }
    }

    private var goal: GoalModel {
        GoalModel(store: store, inherited: AppSettings.effective(base: store.settings.base, preset: store.preset, overrides: Options()))
    }

    @objc var scriptFormat: String {
        get { store.effectiveOptions.string("format") ?? AxisTags.keep }
        set {
            guard editable() else { return }
            let tags = goal.axisSet.formats
            let match = tags.first { tag in
                [tag, AxisTags.formatShort(tag), AxisTags.formatTitle(tag)].contains { $0.caseInsensitiveCompare(newValue) == .orderedSame }
            }
            guard let match else { return fail("Unknown format “\(newValue)”. Use one of: \(tags.joined(separator: ", ")).") }
            goal.format.wrappedValue = match
        }
    }
    @objc var scriptQuality: String {
        get { goal.quality.wrappedValue.map { AxisTags.qualityTitle($0).lowercased() } ?? "custom" }
        set {
            guard editable() else { return }
            let tags = goal.axisSet.qualities
            let match = tags.first { tag in
                [tag, AxisTags.qualityTitle(tag)].contains { $0.caseInsensitiveCompare(newValue) == .orderedSame }
            }
            guard let match else { return fail("Unknown quality “\(newValue)”. Use one of: \(tags.map { AxisTags.qualityTitle($0).lowercased() }.joined(separator: ", ")).") }
            goal.quality.wrappedValue = match
        }
    }

    @objc var scriptDestination: String {
        get {
            let d = store.effectiveOptions.string("destination") ?? "in-place"
            return d == "in-place" ? "in place" : d
        }
        set {
            guard editable() else { return }
            switch newValue.lowercased() {
            case "in place", "in-place": store.overrides["destination"] = .string("in-place")
            case "alongside": store.overrides["destination"] = .string("alongside")
            default:
                let path = (newValue as NSString).expandingTildeInPath
                var isDir: ObjCBool = false
                guard path.hasPrefix("/"), FileManager.default.fileExists(atPath: path, isDirectory: &isDir), isDir.boolValue else {
                    return fail("The destination must be “in place”, “alongside” or the POSIX path of an existing folder.")
                }
                store.overrides["destination"] = .string(path)
            }
        }
    }
    @objc var scriptSuffix: String {
        get { store.effectiveOptions.string("suffix") ?? "-min" }
        set {
            guard editable() else { return }
            guard !newValue.contains("/") else { return fail("A suffix cannot contain “/”.") }
            store.overrides["suffix"] = .string(newValue)
        }
    }
    @objc var scriptOriginals: String {
        get { store.effectiveOptions.originalsMode }
        set {
            guard editable() else { return }
            let mode = newValue.lowercased()
            guard ["keep", "trash", "delete"].contains(mode) else { return fail("Originals must be keep, trash or delete.") }
            store.overrides["originals"] = .string(mode)
        }
    }
}

@objc(ImageCompressAddCommand) final class ImageCompressAddCommand: NSScriptCommand {
    override func performDefaultImplementation() -> Any? {
        let raw = (directParameter as? [Any]) ?? directParameter.map { [$0] } ?? []
        let urls: [URL] = raw.compactMap {
            if let u = $0 as? URL { return u }
            if let s = $0 as? String { return URL(fileURLWithPath: (s as NSString).expandingTildeInPath) }
            return nil
        }
        guard !urls.isEmpty, urls.count == raw.count else { fail("add images needs files or POSIX paths."); return nil }
        if let missing = urls.first(where: { !FileManager.default.fileExists(atPath: $0.path) }) {
            fail("No such file: \(missing.path)"); return nil
        }
        let start = evaluatedArguments?["processing"] as? Bool ?? false
        let added: Int = MainActor.assumeIsolated {
            let store = JobStore.shared
            let before = store.items.count
            store.add(urls)
            let added = store.items.count - before
            if start { if store.isRunning { store.processWhenFinished() } else { store.process() } }
            return added
        }
        return added
    }
}

@objc(ImageCompressProcessCommand) final class ImageCompressProcessCommand: NSScriptCommand {
    private static func result(_ items: [JobItem]) -> [String: Int] {
        var r = ["processed": 0, "skipped": 0, "failed": 0, "originalSize": 0, "newSize": 0]
        for i in items where !i.isDirectory {
            switch i.status {
            case .done: r["processed"]! += 1; r["originalSize"]! += Int(i.inBytes ?? 0); r["newSize"]! += Int(i.outBytes ?? 0)
            case .skipped: r["skipped"]! += 1
            case .failed: r["failed"]! += 1
            case .queued, .running: break
            }
        }
        return r
    }

    override func performDefaultImplementation() -> Any? {
        let wait = evaluatedArguments?["waiting"] as? Bool ?? true
        nonisolated(unsafe) let command = self   // only touched on the main thread
        MainActor.assumeIsolated {
            let store = JobStore.shared
            let finishedBefore = Set(store.items.filter { $0.status != .queued }.map(\.id))
            if store.isRunning {
                store.processWhenFinished()
            } else if store.hasQueued {
                store.process()
                // still waiting and not running: the Trash/Delete confirmation was cancelled
                if !store.isRunning { return fail("Cancelled.", code: userCanceledErr) }
            }
            guard wait, store.isRunning else { return }
            command.suspendExecution()
            Task { @MainActor in
                while store.isRunning { try? await Task.sleep(for: .milliseconds(100)) }
                command.resumeExecution(withResult: ImageCompressProcessCommand.result(store.items.filter { !finishedBefore.contains($0.id) }))
            }
        }
        return Self.result([])
    }
}

@objc(ImageCompressStopCommand) final class ImageCompressStopCommand: NSScriptCommand {
    override func performDefaultImplementation() -> Any? {
        MainActor.assumeIsolated { JobStore.shared.stop() }
        return nil
    }
}

@objc(ImageCompressClearCommand) final class ImageCompressClearCommand: NSScriptCommand {
    override func performDefaultImplementation() -> Any? {
        MainActor.assumeIsolated {
            if JobStore.shared.isRunning { fail("ImageCompress is busy.") } else { JobStore.shared.clear() }
        }
        return nil
    }
}

@objc(ImageCompressResetCommand) final class ImageCompressResetCommand: NSScriptCommand {
    override func performDefaultImplementation() -> Any? {
        MainActor.assumeIsolated {
            if JobStore.shared.isRunning { fail("ImageCompress is busy.") } else { JobStore.shared.resetOverrides() }
        }
        return nil
    }
}

@objc(ImageCompressRevertCommand) final class ImageCompressRevertCommand: NSScriptCommand {
    override func performDefaultImplementation() -> Any? {
        nonisolated(unsafe) let command = self   // only touched on the main thread
        MainActor.assumeIsolated {
            let store = JobStore.shared
            if store.isRunning { return fail("ImageCompress is busy.") }
            let ids = store.items.filter { $0.undoID != nil && !$0.restored }.map(\.id)
            command.suspendExecution()
            Task { @MainActor in
                await store.undo(ids).value
                let restored = store.items.filter { ids.contains($0.id) && $0.restored }.count
                if restored < ids.count {
                    command.scriptErrorNumber = errOSAGeneralError
                    command.scriptErrorString = store.lastError ?? "Some originals could not be restored."
                }
                command.resumeExecution(withResult: restored)
            }
        }
        return 0
    }
}
