import Foundation
import Observation

/// App-level settings. `base` is your defaults: engine options applied under every preset (Settings → Defaults
/// edits it); presets and one-run overrides layer on top. It lives in `defaults.json` in the shared config
/// folder, so the Finder menu and the `imgcompress` command use the same defaults.
@MainActor @Observable
final class AppSettings {
    static let shared = AppSettings()

    private enum Key {
        static let legacyBase = "baseOptions"   // before defaults.json: moved into the file once
        static let defaultPreset = "defaultPreset"
        static let confirmTrash = "confirmTrash"
        static let notify = "notifyOnCompletion"
        static let sound = "playSound"
        static let finderMode = "finderMode"
        static let autoProcess = "autoProcess"
        static let keepUndo = "keepUndo"
    }
    private let d: UserDefaults
    let defaultsURL: URL
    /// Set while `base` is being replaced from the file, so that is not written straight back.
    private var loading = false
    private(set) var saveError: String?

    var base: Options {
        didSet {
            guard !loading, base != oldValue else { return }
            do { try DefaultsFile.write(base, to: defaultsURL); saveError = nil }
            catch { saveError = "Could not save your defaults: \(error.localizedDescription)" }
        }
    }
    var defaultPreset: String { didSet { d.set(defaultPreset, forKey: Key.defaultPreset) } }
    /// Ask before moving originals to the Trash (deleting always asks).
    var confirmTrash: Bool { didSet { d.set(confirmTrash, forKey: Key.confirmTrash) } }
    var notifyOnCompletion: Bool { didSet { d.set(notifyOnCompletion, forKey: Key.notify) } }
    /// Start compressing as soon as files are dropped, added or opened.
    var autoProcess: Bool { didSet { d.set(autoProcess, forKey: Key.autoProcess) } }
    /// Keep a copy of every replaced or removed original for a day so a file can be restored.
    var keepUndo: Bool { didSet { d.set(keepUndo, forKey: Key.keepUndo) } }
    var playSound: Bool { didSet { d.set(playSound, forKey: Key.sound) } }

    init(defaultsURL: URL = AppGroup.defaultsURL, userDefaults: UserDefaults = .standard) {
        d = userDefaults
        self.defaultsURL = defaultsURL
        base = Self.loadBase(defaultsURL, userDefaults)
        defaultPreset = userDefaults.string(forKey: Key.defaultPreset) ?? ""   // "": no preset, the toolbar alone
        confirmTrash = userDefaults.bool(forKey: Key.confirmTrash)
        notifyOnCompletion = userDefaults.object(forKey: Key.notify) as? Bool ?? true
        playSound = userDefaults.bool(forKey: Key.sound)
        autoProcess = userDefaults.object(forKey: Key.autoProcess) as? Bool ?? true
        keepUndo = userDefaults.object(forKey: Key.keepUndo) as? Bool ?? true
    }

    /// The file; on first launch after the upgrade, the defaults the app kept in its own preferences move into it
    /// (only when there is no file yet, so a file written by the CLI wins).
    private static func loadBase(_ url: URL, _ ud: UserDefaults) -> Options {
        if FileManager.default.fileExists(atPath: url.path) { return DefaultsFile.read(from: url) ?? Options() }
        guard let data = ud.data(forKey: Key.legacyBase), let o = try? JSONDecoder().decode(Options.self, from: data) else { return Options() }
        if (try? DefaultsFile.write(o, to: url)) != nil { ud.removeObject(forKey: Key.legacyBase) }
        return o
    }

    /// Picks up edits made elsewhere (`imgcompress defaults set`, a text editor). Called when the app comes to
    /// the front and before every run, so what runs is what Settings shows.
    func reloadBase() {
        let o = FileManager.default.fileExists(atPath: defaultsURL.path) ? (DefaultsFile.read(from: defaultsURL) ?? base) : Options()
        guard o != base else { return }
        loading = true; base = o; loading = false
    }

    /// Your defaults < preset < one-run overrides.
    static func effective(base: Options, preset: Preset?, overrides: Options) -> Options {
        overrides.merged(over: (preset?.options ?? Options()).merged(over: base))
    }
}
