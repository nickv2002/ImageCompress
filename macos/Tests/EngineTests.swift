import Foundation
import Testing

private let repoRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
private let cliBinary = repoRoot.appendingPathComponent("target/release/imgcompress")
/// The CLI and AppGroup read IMGCOMPRESS_CONFIG: point it at a scratch folder for the whole test process, so no
/// test (or engine run) ever reads or writes your real defaults.json or presets.
private let isolatedConfig: Void = {
    let d = FileManager.default.temporaryDirectory.appendingPathComponent("ic-test-config-" + String(getpid()))
    try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
    setenv("IMGCOMPRESS_CONFIG", d.path, 1)
}()
private func tempDir() throws -> URL {
    _ = isolatedConfig
    let d = FileManager.default.temporaryDirectory.appendingPathComponent("ic-test-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
    return d
}

struct EventTests {
    @Test func parsesEvents() throws {
        let lines = [
            #"{"event":"queued","files":2}"#,
            #"{"event":"started","path":"/a.png"}"#,
            #"{"event":"stage","path":"/a.png","stage":"quantize"}"#,
            #"{"event":"finished","path":"/a.png","output":"/a.png","in_bytes":1000,"out_bytes":400,"encoder":"oxipng","trace":[["decode",1000],["oxipng",400]]}"#,
            #"{"event":"finished","path":"/d.jpg","output":"/d.png","in_bytes":10,"out_bytes":50,"encoder":"oxipng","trace":[],"note":"no colour palette"}"#,
            #"{"event":"skipped","path":"/b.png","reason":"larger"}"#,
            #"{"event":"failed","path":"/c.png","error":"bad"}"#,
            #"{"event":"totals","processed":1,"skipped":1,"failed":1,"in_bytes":1000,"out_bytes":400}"#,
            #"{"event":"future_thing","x":1}"#,
        ]
        let ev = lines.compactMap(JobEvent.parse(line:))
        #expect(ev.count == 9)
        #expect(ev[0] == .queued(files: 2))
        #expect(ev[3] == .finished(path: "/a.png", output: "/a.png", inBytes: 1000, outBytes: 400, encoder: "oxipng",
                                   trace: [TraceEntry(stage: "decode", bytes: 1000), TraceEntry(stage: "oxipng", bytes: 400)]))
        #expect(ev[4] == .finished(path: "/d.jpg", output: "/d.png", inBytes: 10, outBytes: 50, encoder: "oxipng", trace: [], note: "no colour palette"))
        #expect(ev[7] == .totals(Totals(processed: 1, skipped: 1, failed: 1, inBytes: 1000, outBytes: 400)))
        #expect(ev[8] == .unknown("future_thing"))
        #expect(JobEvent.parse(line: "not json") == nil)
    }

    @Test func parsesBothEncodersResults() throws {
        let line = #"{"event":"finished","path":"/a.jpg","output":"/a.jpg","in_bytes":1000,"out_bytes":400,"encoder":"jpegli","trace":[],"contest":{"sampled":false,"entries":[{"encoder":"jpegli","kept":true,"bytes":400,"score":88.4,"butteraugli":0.52,"quality":89,"subsampling":"444"},{"encoder":"mozjpeg","kept":false,"bytes":440,"score":88.2,"butteraugli":0.6,"quality":90,"subsampling":"420"}]}}"#
        guard case .finished(_, _, _, _, _, _, _, _, let contest?)? = JobEvent.parse(line: line) else { Issue.record("no contest"); return }
        #expect(contest.kept?.encoder == "jpegli" && contest.other?.title == "MozJPEG")
        #expect(contest.otherSize == "10% larger")
        let o = Contest.options(for: try #require(contest.other), from: Options(["target-quality": .int(88), "max-dimension": .int(500)]))
        #expect(o["target-quality"] == .null && o.string("jpeg-encoder") == "mozjpeg" && o.int("jpeg-quality") == 90)
        #expect(o.string("jpeg-subsampling") == "420" && o.int("max-dimension") == 500)
    }

    @Test func splitsPartialLines() {
        var s = LineSplitter()
        #expect(s.feed(Data("{\"a\":".utf8)).isEmpty)
        #expect(s.feed(Data("1}\n{\"b\":2}\n{\"c".utf8)) == ["{\"a\":1}", "{\"b\":2}"])
        #expect(s.flush() == "{\"c")
    }
}

struct OptionsTests {
    @Test func partialRoundTripKeepsNullAndUnknownKeys() throws {
        let json = #"{"format":"jxl","jpeg-quality":82,"webp-quality":null,"future":{"a":[1,"x"]},"png-quantize":[60,80]}"#
        let o = try JSONDecoder().decode(Options.self, from: Data(json.utf8))
        #expect(o.string("format") == "jxl")
        #expect(o.int("jpeg-quality") == 82)
        #expect(o["webp-quality"] == .null)       // explicit null (lossless) is not "absent"
        #expect(o["recursive"] == nil)            // partial: nothing invented
        #expect(o["future"] != nil)
        let back = try JSONDecoder().decode(Options.self, from: JSONEncoder().encode(o))
        #expect(back == o)
    }

    @MainActor @Test func layering() {
        let base = Options(["recursive": .bool(false), "jpeg-quality": .int(80)])
        let preset = Preset(name: "P", options: Options(["jpeg-quality": .int(70), "originals": .string("trash")]))
        let over = Options(["jpeg-quality": .null])
        let eff = AppSettings.effective(base: base, preset: preset, overrides: over)
        #expect(eff["recursive"] == .bool(false))
        #expect(eff["jpeg-quality"] == .null)
        #expect(eff.originalsMode == "trash" && eff.isDestructive)
    }

    @Test func schemaParsing() throws {
        let json = #"""
        {"properties":{"format":{"$ref":"#/$defs/Format","default":"keep"},
          "metadata":{"$ref":"#/$defs/Metadata","default":"icc"},
          "jpeg-encoder":{"$ref":"#/$defs/JpegEncoder","default":"auto"},
          "jpeg-quality":{"type":["integer","null"],"default":null,"description":"d"}},
         "$defs":{"Format":{"type":"string","enum":["keep","jpeg"]},
           "Metadata":{"oneOf":[{"type":"string","const":"none"},{"type":"string","const":"icc"}]},
           "JpegEncoder":{"oneOf":[{"type":"string","enum":["jpegli","mozjpeg"]},{"type":"string","const":"auto","description":"d"}]}}}
        """#
        let s = try #require(OptionsSchema.parse(Data(json.utf8)))
        #expect(s.properties["format"]?.enumValues == ["keep", "jpeg"])
        #expect(s.properties["metadata"]?.enumValues == ["none", "icc"])
        #expect(s.properties["jpeg-encoder"]?.enumValues == ["jpegli", "mozjpeg", "auto"])
        #expect(s.defaultValue("jpeg-quality") == .null)
        #expect(s.has("format") && !s.has("nope"))
    }

    @Test func totalsShowThePercentageSaved() {
        #expect(Totals(processed: 1, inBytes: 4_200_000, outBytes: 3_100_000).savedPercent == " (26.2%)")
        #expect(Totals(processed: 1, inBytes: 100, outBytes: 200).savedPercent == "")
        #expect(Totals().savedPercent == "")
    }

    @Test func simpleChoiceStoredMigrates() {
        for f in [SimpleChoice.Format.keep] + SimpleChoice.targetFormats.map({ .change($0.id) }) {
            for q in SimpleChoice.Quality.allCases {
                let c = SimpleChoice(format: f, quality: q)
                #expect(SimpleChoice(stored: c.stored) == c)
            }
        }
        #expect(SimpleChoice(stored: "bogus|lossless") == nil)
    }

    private static func shipped() -> AxisSet {
        AxisSet(items: Preset.shippedAxisPresets.map { p in
            let a = Preset.shippedAxes(stableID: p.stableID)!
            return AxisPreset(preset: p, format: a.format!, quality: a.quality!)
        })
    }

    @Test func shippedPresetsMatchOldChoices() {
        let set = Self.shipped()
        #expect(set.items.count == 21)
        #expect(Set(set.items.map(\.preset.name)).count == 21 && Set(set.items.compactMap(\.preset.stableID)).count == 21)
        #expect(set.formats == ["keep", "jxl", "avif", "heic", "webp", "jpeg", "png"])
        #expect(set.qualities == ["lossless", "visually-lossless", "smaller"])
        for ap in set.items {
            #expect(ap.preset.showInFinder == Preset.finderDefaults.contains(ap.preset.stableID!) && ap.preset.options["originals"] == nil)
            #expect(PresetAxes(json: ap.preset.extra["toolbar"]) == PresetAxes(format: ap.format, quality: ap.quality, favorite: true))
            // identical to the old hard-coded SimpleChoice values
            let q = SimpleChoice.Quality.allCases.first { AxisTags.qualityTag($0) == ap.quality }!
            let f: SimpleChoice.Format = ap.format == "keep" ? .keep : .change(ap.format)
            #expect(ap.preset.options.values == SimpleChoice(format: f, quality: q).overrides)
        }
    }

    /// The default state (stock preset + default pair) must read as "no changes": Reset and Save as Preset
    /// disabled, the presets menu checks the active preset.
    @Test func baselineIsWhatTheToolbarPairWrites() {
        let set = Self.shipped()
        #expect(set.baseline(nil) == Options())
        var o = Options()
        set.apply(set.exact(format: "keep", quality: "lossless")!, to: &o)
        #expect(set.baseline(AxisSet.defaultChoice) == o)
        o["jpeg-quality"] = .int(70)   // an inspector edit on top of the pair
        #expect(set.baseline(AxisSet.defaultChoice) != o)
        // a pair that is no longer a favorite falls back the same way launch does
        #expect(set.baseline((format: "jxl", quality: "nonexistent")) == { var x = Options(); set.apply(set.resolve(format: "jxl", quality: "nonexistent", touched: .format)!, to: &x); return x }())
    }

    @Test func applyThenReadRoundTrips() {
        let set = Self.shipped()
        for ap in set.items {
            var o = Options(["jpeg-quality": .int(85), "originals": .string("trash"), "avif-quality": .int(30)])
            set.apply(ap, to: &o)
            #expect(set.matching(o)?.preset.name == ap.preset.name)
            #expect(o.string("originals") == "trash")  // never touches originals
        }
        #expect(set.matching(Options(["format": .string("tiff")])) == nil)
        #expect(set.matching(Options())?.preset.stableID == "keep-lossless")   // absent == null, absent format == keep
        let tiers = ["jxl", "avif", "heic", "keep"].map { f in Set(AxisTags.knownQualities.map { set.exact(format: f, quality: $0)!.preset.options.values.description }).count }
        #expect(tiers == [3, 3, 3, 3])
        let vl = set.exact(format: "heic", quality: "visually-lossless")!.preset.options
        #expect(vl["heic-quality"] == .int(90))
        #expect(set.exact(format: "avif", quality: "lossless")!.preset.options["avif-quality"] == .int(100))
        let keepVL = set.exact(format: "keep", quality: "visually-lossless")!.preset.options
        #expect(keepVL["target-quality"] == .int(88) && keepVL["png-quantize"] == .array([.int(80), .int(95)]))
        #expect(set.exact(format: "keep", quality: "smaller")!.preset.options["target-quality"] == .int(70))
    }

    @Test func favoritesDriveTheAxes() {
        var set = Self.shipped()
        // unfavoriting every "smaller" removes that quality; a custom pair appears after the known ones
        set.items.removeAll { $0.quality == "smaller" }
        #expect(set.qualities == ["lossless", "visually-lossless"])
        let custom = AxisPreset(preset: Preset(name: "Web", options: Options(["format": .string("webp"), "webp-quality": .int(60)])), format: "webp", quality: "web")
        set.items.append(custom)
        #expect(set.qualities == ["lossless", "visually-lossless", "web"])
        #expect(set.resolve(format: "webp", quality: "web", touched: .quality)?.preset.name == "Web")
        // missing pair: touched axis keeps its value, the other moves to the nearest tag
        #expect(set.resolve(format: "avif", quality: "web", touched: .quality)?.format == "webp")
        #expect(set.resolve(format: "webp", quality: "visually-lossless", touched: .format)?.quality == "visually-lossless")
        set.items.removeAll { $0.format == "png" && $0.quality == "lossless" }
        #expect(set.resolve(format: "png", quality: "lossless", touched: .format)?.quality == "visually-lossless")
        // custom format tags sort after the classic ones
        set.items.append(AxisPreset(preset: Preset(name: "Tiny"), format: "tiny", quality: "lossless"))
        #expect(set.formats.last == "tiny")
        #expect(AxisTags.formatGroup("tiny") == 3 && AxisTags.formatTitle("tiny") == "tiny" && AxisTags.formatTitle("avif") == "Convert to AVIF")
        // switching presets clears the keys a previous favorite set (here webp-quality)
        var o = Options()
        set.apply(custom, to: &o)
        #expect(o["webp-quality"] == .int(60))
        set.apply(set.exact(format: "keep", quality: "lossless")!, to: &o)
        #expect(o["webp-quality"] == .null)
    }
}

struct PresetTests {
    @Test func fileRoundTripPreservesUnknownKeys() throws {
        let dir = try tempDir().appendingPathComponent("Presets")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try Data(#"{"name":"Lossy","show_in_finder":true,"shortcut":"1","options":{"png-quantize":[65,85],"jpeg-quality":null}}"#.utf8)
            .write(to: dir.appendingPathComponent("lossy.json"))
        try Data(#"{"options":{}}"#.utf8).write(to: dir.appendingPathComponent("Hidden.json"))
        try Data("{".utf8).write(to: dir.appendingPathComponent(".tmp-x.json"))   // temp files are skipped
        let l = try #require(PresetFolder.load(from: dir, order: dir.appendingPathComponent("none")))
        #expect(l.problems.isEmpty)
        #expect(l.presets.map(\.name) == ["Hidden", "Lossy"])   // not built-ins: by name; a missing name is the file name
        let lossy = l.presets[1]
        #expect(lossy.showInFinder && !l.presets[0].showInFinder && lossy.stableID == "lossy")
        #expect(lossy.options["jpeg-quality"] == .null && lossy.extra["shortcut"] == .string("1"))
        try PresetFolder.write(lossy, in: dir)
        let raw = try JSONSerialization.jsonObject(with: Data(contentsOf: dir.appendingPathComponent("lossy.json"))) as! [String: Any]
        #expect(raw["id"] == nil && raw["show_in_finder"] as? Bool == true && raw["shortcut"] as? String == "1")
        #expect(try PresetFolder.read(dir.appendingPathComponent("lossy.json")) == lossy)
        #expect(Set(try FileManager.default.contentsOfDirectory(atPath: dir.path)) == ["lossy.json", "Hidden.json", ".tmp-x.json"])  // no temp files left
    }

    @Test func builtInsAreTheToolbarPresets() {
        #expect(Preset.builtIn.count == 21)
        // built-ins leave originals to your defaults, then the built-in default (the Trash on macOS)
        #expect(Preset.builtIn.allSatisfy { $0.options["originals"] == nil && $0.options["destination"] == nil })
        #expect(Preset.builtIn.allSatisfy { $0.originalsMode(over: Options()) == "trash" })
        #expect(Preset.builtIn.allSatisfy { $0.originalsMode(over: Options(["originals": .string("keep")])) == "keep" })
        #expect(Preset.builtIn.filter(\.showInFinder).compactMap(\.stableID) == ["keep-lossless", "keep-smaller", "jxl-visually-lossless"])
    }

    /// A broken or clashing file is listed as a problem, kept out of the list, and never written over.
    @MainActor @Test func badFilesAreSkippedNotOverwritten() throws {
        let root = try tempDir(), dir = root.appendingPathComponent("Presets")
        let store = PresetStore(directory: dir, order: root.appendingPathComponent("preset-order.json"))
        store.ensureFile()
        let broken = #"{"name":"X" "options":{}}"#
        try Data(broken.utf8).write(to: dir.appendingPathComponent("x.json"))
        try Data(#"{"name":"preserve · lossless"}"#.utf8).write(to: dir.appendingPathComponent("twin.json"))
        store.reload()
        #expect(store.presets.count == 21 && store.problems.map(\.file).sorted() == ["twin.json", "x.json"] && store.loadError != nil)
        let added = store.add(name: "X"); store.flush()
        #expect(added.stableID == "x-2")
        #expect(try String(contentsOf: dir.appendingPathComponent("x.json"), encoding: .utf8) == broken)   // untouched
        store.restoreDefaults()
        #expect(store.presets == Preset.builtIn && store.problems.isEmpty && PresetFolder.files(in: dir).count == 21)
    }

    /// Your defaults live in defaults.json (shared with the CLI); the old app-only preference moves there once.
    @MainActor @Test func defaultsFileMigrationAndReload() throws {
        let dir = try tempDir(), url = dir.appendingPathComponent("defaults.json")
        let ud = UserDefaults(suiteName: "ic-test-\(UUID().uuidString)")!
        ud.set(try JSONEncoder().encode(Options(["originals": .string("trash")])), forKey: "baseOptions")
        let s = AppSettings(defaultsURL: url, userDefaults: ud)
        #expect(s.base == Options(["originals": .string("trash")]))
        #expect(DefaultsFile.read(from: url) == s.base && ud.data(forKey: "baseOptions") == nil)
        s.base["metadata"] = .string("none")
        #expect(DefaultsFile.read(from: url)?["metadata"] == .string("none"))
        // an edit made elsewhere (imgcompress defaults set) is picked up
        try DefaultsFile.write(Options(["originals": .string("delete")]), to: url)
        s.reloadBase()
        #expect(s.base == Options(["originals": .string("delete")]))
        // a file written by the CLI wins over an old preference; no defaults is no file
        ud.set(try JSONEncoder().encode(Options(["jobs": .int(1)])), forKey: "baseOptions")
        #expect(AppSettings(defaultsURL: url, userDefaults: ud).base == Options(["originals": .string("delete")]))
        s.base = Options()
        #expect(!FileManager.default.fileExists(atPath: url.path))
    }

    /// The same file means the same thing to the CLI: a preset that does not set originals follows it.
    @Test func cliHonoursTheDefaultsFile() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let dir = try tempDir()
        try DefaultsFile.write(Options(["originals": .string("delete"), "metadata": .string("none")]), to: dir.appendingPathComponent("defaults.json"))
        let r = await CLI.exec(["presets", "show", "jxl-smaller"], executable: cliBinary, environment: ["IMGCOMPRESS_CONFIG": dir.path])
        let shown = try JSONDecoder().decode([String: JSONValue].self, from: r.stdout)
        guard case .object(let o)? = shown["options"] else { Issue.record("no options: \(r.stderr)"); return }
        #expect(o["originals"] == .string("delete") && o["metadata"] == .string("none") && o["format"] == .string("jxl"))
    }

    /// A file that cannot go to the Trash fails; the app's message points to its own controls, not to flags.
    @Test func noTrashFailureInAppWords() {
        let engine = "could not move the original to the Trash (network shares often have none), so nothing was changed. Choose another option for originals: --originals keep or --originals delete, or change your default with `imgcompress defaults set --originals keep`"
        let shown = JobStore.appWording(engine)
        #expect(shown.hasPrefix("could not move the original to the Trash") && shown.contains("Settings → Defaults") && !shown.contains("--"))
        #expect(JobStore.appWording("decode failed") == "decode failed")
    }

    /// Settings → Defaults names the presets that set an option themselves.
    @MainActor @Test func presetsSettingAnOption() {
        let store = PresetStore(directory: FileManager.default.temporaryDirectory.appendingPathComponent("ic-none-\(UUID().uuidString)"))
        store.presets = [Preset(name: "A", options: Options(["originals": .string("keep")])), Preset(name: "B")]
        #expect(store.presetNames(setting: "originals") == ["A"])
    }

    @Test func localVolumesHaveATrash() throws {
        let dir = try tempDir()
        #expect(UndoStore.volumesWithoutTrash([dir.path, dir.appendingPathComponent("missing.png").path]).isEmpty)
    }

    @MainActor @Test func storeEditing() throws {
        let root = try tempDir(), dir = root.appendingPathComponent("Presets"), order = root.appendingPathComponent("preset-order.json")
        let store = PresetStore(directory: dir, order: order)   // no folder yet: the built-ins, nothing written
        #expect(store.presets.count == 21 && store.plainPresets.isEmpty && store.axisSet.items.count == 21)
        #expect(store.resolve("jpg")?.stableID == "jpeg-visually-lossless" && store.resolve("preserve · smaller")?.stableID == "keep-smaller")
        #expect(!FileManager.default.fileExists(atPath: dir.path))
        store.ensureFile()
        #expect(PresetFolder.files(in: dir).count == 21 && !FileManager.default.fileExists(atPath: order.path))
        let dup = try #require(store.duplicate("Preserve · Smaller"))
        #expect(dup.stableID == "preserve-smaller-copy")   // its own file, not the original's
        #expect(dup.name == "Preserve · Smaller Copy" && store.index(of: dup.name) == (store.index(of: "Preserve · Smaller") ?? 0) + 1)
        #expect(store.axes(for: dup).favorite == false && store.axes(for: dup).quality == "smaller")   // a copy is not in the toolbar…
        #expect(store.plainPresets.map(\.name) == [dup.name])   // …so it is in the Presets menu
        let added = store.add(name: "Mine")
        #expect(store.add(name: "Mine").name == "Mine 2")
        #expect(store.plainPresets.map(\.name) == [dup.name, "Mine", "Mine 2"])
        store.move(from: IndexSet(integer: store.index(of: "Mine")!), to: 0)
        #expect(store.presets[0].name == "Mine")
        // tags and favorites: stored in the preset, survive a rename
        store.setAxes(PresetAxes(format: "webp", quality: "web", favorite: true), for: added)
        #expect(store.axisSet.items.count == 22 && store.plainPresets.map(\.name) == [dup.name, "Mine 2"])
        _ = store.rename("Mine", to: "Web")
        #expect(store.preset(named: "Web")?.stableID == "web")   // the file follows a name it was made from
        _ = store.rename("Preserve · Lossless", to: "Plain")
        #expect(store.preset(named: "Plain")?.stableID == "keep-lossless")   // built-ins keep their ids
        #expect(store.axes(for: store.preset(named: "Web")!).quality == "web")
        var star = store.axes(for: store.preset(named: "AVIF · Smaller")!); star.favorite = false
        store.setAxes(star, for: store.preset(named: "AVIF · Smaller")!)
        #expect(store.axisSet.items.count == 21 && store.axisSet.qualities.contains("smaller"))
        #expect(store.plainPresets.contains { $0.name == "AVIF · Smaller" })   // turned off in the controls: in the Presets menu, not hidden
        store.delete("Mine 2")
        store.flush()
        let files = Set(PresetFolder.files(in: dir).map(\.lastPathComponent))
        #expect(files.contains("web.json") && !files.contains("mine.json") && !files.contains("mine-2.json") && files.count == 23)
        let reread = PresetStore(directory: dir, order: order)
        #expect(reread.presets.map(\.name) == store.presets.map(\.name))   // order kept
        #expect(reread.axes(for: reread.preset(named: "AVIF · Smaller")!).favorite == false)
        #expect(reread.axes(for: reread.preset(named: "Web")!).quality == "web")
        #expect(store.rename("Web", to: "Plain") == "Web")  // duplicate names refused
        // a hand edit is picked up
        try Data(#"{"name":"Hand","options":{"jobs":1}}"#.utf8).write(to: dir.appendingPathComponent("hand.json"))
        store.reload()
        #expect(store.presets.last?.name == "Hand")
    }
}

struct JobFileTests {
    @Test func writeThenTakeDeletes() throws {
        let dir = try tempDir()
        let job = JobFile(preset: "Lossy", overrides: ["jpeg-quality": .int(70)], paths: ["/x.png", "/y dir"], start: true)
        let id = UUID()
        let url = try job.write(uuid: id, in: dir)
        #expect(url.absoluteString == "imagecompress://job/\(id.uuidString)")
        #expect(url.host == "job" && url.lastPathComponent == id.uuidString)
        let taken = try #require(JobFile.take(uuid: url.lastPathComponent, in: dir))
        #expect(taken == job)
        #expect(JobFile.take(uuid: id.uuidString, in: dir) == nil)   // consumed
    }

    @Test func acceptsLowercaseUUIDFromCLI() throws {
        let dir = try tempDir()
        let id = UUID().uuidString.lowercased()
        try Data(#"{"paths":["/x.png"]}"#.utf8).write(to: dir.appendingPathComponent("\(id).json"))
        #expect(JobFile.take(uuid: id, in: dir)?.paths == ["/x.png"])
    }

    @Test func refusesNonUUID() throws {
        let dir = try tempDir()
        #expect(JobFile.take(uuid: "../etc/passwd", in: dir) == nil)
        #expect(JobFile.take(uuid: "abc", in: dir) == nil)
    }
}

struct EngineIntegrationTests {
    /// Drift check: every key in the Rust schema must have a control in the option catalog.
    @Test func schemaCoveredByCatalog() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let r = await CLI.exec(["options", "schema"], executable: cliBinary)
        #expect(r.ok)
        let schema = try #require(OptionsSchema.parse(r.stdout))
        let catalogKeys = Set(OptionCatalog.all.map(\.key))
        let ignored: Set<String> = ["dry-run", "png-zopfli"]   // CLI only
        let missing = Set(schema.properties.keys).subtracting(catalogKeys).subtracting(ignored)
        #expect(missing.isEmpty, "Options without a Settings control: \(missing.sorted())")
        // Pop-ups need every value the engine takes: one alone means part of the schema was not read.
        for spec in OptionCatalog.all where schema.has(spec.key) {
            if case .choice = spec.control { #expect((schema.properties[spec.key]?.enumValues ?? []).count > 1, "\(spec.key) is missing values") }
        }
        #expect(schema.properties["jpeg-encoder"]?.enumValues == ["jpegli", "mozjpeg", "auto"])
    }

    /// The schema bundled into the app is the one the embedded CLI prints.
    @Test func bundledSchemaMatchesCLI() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { return }
        let r = await CLI.exec(["options", "schema"], executable: cliBinary)
        let live = try #require(OptionsSchema.parse(r.stdout))
        guard let url = Bundle.allBundles.compactMap({ $0.url(forResource: "options-schema", withExtension: "json") }).first else { return }
        #expect(OptionsSchema.parse(try Data(contentsOf: url)) == live)
    }

    /// Every preset the engine exports must decode (when the engine has `presets export`).
    @Test func decodesEnginePresetsExport() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { return }
        // Isolated from the real App Group Presets folder.
        let empty = try tempDir().path
        let r = await CLI.exec(["presets", "export"], executable: cliBinary, environment: ["IMGCOMPRESS_CONFIG": empty])
        guard r.ok else { return }   // engine without the preset layer yet
        let f = try JSONDecoder().decode(PresetsFile.self, from: r.stdout)
        #expect(!f.presets.isEmpty)
        // The Swift fallback list must mirror the engine's built-ins.
        #expect(f.presets == Preset.builtIn)
        let again = try JSONDecoder().decode(PresetsFile.self, from: JSONEncoder().encode(f))
        #expect(again == f)
    }

    /// Real engine: run one fixture through the preview path and expect a smaller result.
    @Test func previewShrinksFixture() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let src = repoRoot.appendingPathComponent("fixtures/png/flat_illustration.png")
        let res = try await Preview.render(file: src, options: Options(["png-quantize": .array([.int(65), .int(85)])]), executable: cliBinary)
        #expect(res.inBytes > 0 && res.outBytes > 0 && res.outBytes < res.inBytes)
        #expect(FileManager.default.fileExists(atPath: res.output.path))
        #expect(FileManager.default.fileExists(atPath: src.path))   // the original is never touched
    }

    /// Real engine: the exact options file the app writes is accepted by `run`.
    @Test func runStreamsEventsAndRewritesInPlace() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let dir = try tempDir()
        let file = dir.appendingPathComponent("p.png")
        try FileManager.default.copyItem(at: repoRoot.appendingPathComponent("fixtures/png/palette.png"), to: file)
        let before = Preview.size(file)
        let runner = EngineRunner(executable: cliBinary)
        var finished: UInt64?
        var sawTotals = false
        for try await e in runner.run(paths: [file.path], options: Options(["history": .bool(false), "originals": .string("keep")])) {
            if case .finished(_, _, _, let o, _, _, _, _, _) = e { finished = o }
            if case .totals = e { sawTotals = true }
        }
        #expect(sawTotals)
        let out = try #require(finished)
        #expect(out <= before && Preview.size(file) == out)
    }


    @MainActor @Test func freshStateSelectsPreserveLossless() throws {
        let root = try tempDir()
        let set = PresetStore(directory: root.appendingPathComponent("Presets"), order: root.appendingPathComponent("o.json")).axisSet
        // nothing stored: the default pair resolves, applies as overrides, and then matches itself
        let c = AxisSet.defaultChoice
        let p = try #require(set.resolve(format: c.format, quality: c.quality, touched: .format))
        var overrides = Options()
        set.apply(p, to: &overrides)
        let eff = AppSettings.effective(base: Options(["destination": .string("in-place")]), preset: nil, overrides: overrides)
        let m = try #require(set.matching(eff, prefer: c))
        #expect(m.format == "keep" && m.quality == "lossless")
        #expect(AxisSet.matches(p.preset, eff))
        for (k, v) in p.preset.options.values { #expect(eff[k] == v) }   // the engine really gets the lossless options
    }
}

@MainActor
struct UndoStoreTests {
    private func entry(_ name: String, age: TimeInterval, backup: String, size: Int) throws -> UndoEntry {
        try Data(count: size).write(to: URL(fileURLWithPath: backup))
        var e = UndoEntry(name: name, inBytes: 10, outBytes: 5,
                          undo: UndoInfo(output: "/x/\(name)", outSize: 5, outHash: "h", restore: [.init(path: "/x/\(name)", backup: backup)]))
        e.date = Date().addingTimeInterval(-age)
        return e
    }

    @Test func pruneDropsOldMissingAndOversizedEntries() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("undo-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = UndoStore(root: dir.appendingPathComponent("root"), tempRoot: dir.appendingPathComponent("tmp"))
        let old = try entry("old", age: 25 * 3600, backup: dir.appendingPathComponent("old").path, size: 10)
        let gone = try entry("gone", age: 60, backup: dir.appendingPathComponent("gone").path, size: 10)
        try FileManager.default.removeItem(atPath: dir.appendingPathComponent("gone").path)
        let a = try entry("a", age: 300, backup: dir.appendingPathComponent("a").path, size: 600)
        let b = try entry("b", age: 100, backup: dir.appendingPathComponent("b").path, size: 600)
        for e in [old, gone, a, b] { store.add(e) }
        store.prune(maxBytes: 1000)
        // old expired, gone has no backup, a is the oldest of the two that no longer fit under 1000 bytes
        #expect(store.entries.map(\.name) == ["b"])
        #expect(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("a").path))
        #expect(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("old").path))
    }

    /// Backups with no entry (the app was killed before saving its history) go once they are a day old.
    @Test func orphanedBackupsAreSweptAfterADay() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("undo-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = UndoStore(root: dir.appendingPathComponent("root"), tempRoot: dir.appendingPathComponent("tmp"))
        let fm = FileManager.default
        func slot(_ name: String, old: Bool = false) throws -> URL {
            let s = (old ? dir.appendingPathComponent("root/backups") : store.backupDir).appendingPathComponent(name)
            try fm.createDirectory(at: s, withIntermediateDirectories: true)
            try Data("x".utf8).write(to: s.appendingPathComponent("img.png"))
            return s
        }
        let orphan = try slot("orphan"), fresh = try slot("fresh"), kept = try slot("kept"), legacy = try slot("legacy", old: true)
        store.add(try entry("kept", age: 60, backup: kept.appendingPathComponent("img.png").path, size: 1))
        let later = Date().addingTimeInterval(UndoStore.maxAge + 60)
        try fm.setAttributes([.creationDate: Date().addingTimeInterval(-UndoStore.maxAge - 60)], ofItemAtPath: orphan.path)
        try fm.setAttributes([.creationDate: Date().addingTimeInterval(-UndoStore.maxAge - 60)], ofItemAtPath: legacy.path)
        store.sweepOrphans()
        #expect(!fm.fileExists(atPath: orphan.path) && !fm.fileExists(atPath: legacy.path))
        #expect(!fm.fileExists(atPath: dir.appendingPathComponent("root/backups").path))   // the old folder goes once empty
        #expect(fm.fileExists(atPath: fresh.path) && fm.fileExists(atPath: kept.path))
        store.sweepOrphans(now: later)   // a referenced backup is left to `prune`
        #expect(fm.fileExists(atPath: kept.path) && !fm.fileExists(atPath: fresh.path))
    }

    @Test func entriesSurviveARelaunch() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("undo-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let first = UndoStore(root: dir, tempRoot: dir.appendingPathComponent("tmp"))
        first.add(try { try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true); return try entry("k", age: 5, backup: dir.appendingPathComponent("k").path, size: 4) }())
        let second = UndoStore(root: dir, tempRoot: dir.appendingPathComponent("tmp"))
        #expect(second.entries.map(\.name) == ["k"])
    }

    // MARK: Adding a file again: which undo entry it maps to

    private func info(output: String, restore: [(String, String)]) -> UndoInfo {
        UndoInfo(output: output, outSize: 5, outHash: "h", restore: restore.map { .init(path: $0.0, backup: $0.1) })
    }
    private func keyed(_ es: [UndoEntry]) -> [UndoStore.Keyed] { es.map { .init(entry: $0, output: $0.undo.output, source: $0.sourcePath) } }

    @Test func inPlaceResultMapsToItsEntry() {
        let e = UndoEntry(name: "p.png", inBytes: 10, outBytes: 5, undo: info(output: "/x/p.png", restore: [("/x/p.png", "/b/1/p.png")]), source: "/x/p.png")
        #expect(UndoStore.plan(forKey: "/x/p.png", in: keyed([e]), isLive: { _ in true }) == .fromOriginal(e, source: "/x/p.png"))
        #expect(UndoStore.plan(forKey: "/x/other.png", in: keyed([e]), isLive: { _ in true }) == .asNew)
        // blocked (edited, moved, original gone): treated as a new file
        #expect(UndoStore.plan(forKey: "/x/p.png", in: keyed([e]), isLive: { _ in false }) == .asNew)
    }

    /// PNG → AVIF with originals kept: nothing is restored, yet photo.avif maps back to photo.png, and so
    /// does photo.png itself (its result is put away first, so the new one doesn't clash or pile up).
    @Test func renamedResultMapsBackToTheKeptOriginal() {
        let e = UndoEntry(name: "photo.png", inBytes: 10, outBytes: 5, undo: info(output: "/x/photo.avif", restore: []), source: "/x/photo.png")
        #expect(UndoStore.plan(forKey: "/x/photo.avif", in: keyed([e]), isLive: { _ in true }) == .fromOriginal(e, source: "/x/photo.png"))
        #expect(UndoStore.plan(forKey: "/x/photo.png", in: keyed([e]), isLive: { _ in true }) == .fromOriginal(e, source: "/x/photo.png"))
        // following a chain back only looks at what a job wrote
        #expect(UndoStore.plan(forKey: "/x/photo.png", in: keyed([e]), outputsOnly: true, isLive: { _ in true }) == .asNew)
    }

    /// PNG → AVIF with originals trashed, recorded before entries kept their source: the restore target is the original.
    @Test func olderEntriesFindTheirSourceInTheRestoreList() {
        let trashed = UndoEntry(name: "photo.png", inBytes: 10, outBytes: 5, undo: info(output: "/x/photo.avif", restore: [("/x/photo.png", "/b/1/photo.png")]))
        #expect(trashed.sourcePath == "/x/photo.png")
        #expect(UndoStore.plan(forKey: "/x/photo.avif", in: keyed([trashed]), isLive: { _ in true }) == .fromOriginal(trashed, source: "/x/photo.png"))
        let inPlace = UndoEntry(name: "p.png", inBytes: 10, outBytes: 5, undo: info(output: "/x/p.png", restore: [("/x/p.png", "/b/2/p.png")]))
        #expect(inPlace.sourcePath == "/x/p.png")
        // an index written by an older version (no "source") still loads
        let old = #"{"id":"\#(UUID().uuidString)","date":"2026-01-01T00:00:00Z","name":"p.png","inBytes":10,"outBytes":5,"undo":{"output":"/x/p.png","out_size":5,"out_hash":"h","restore":[]}}"#
        let dec = JSONDecoder(); dec.dateDecodingStrategy = .iso8601
        #expect((try? dec.decode(UndoEntry.self, from: Data(old.utf8)))?.source == nil)
    }

    /// The newest live entry wins: a second run on the same file shadows the first.
    @Test func newestLiveEntryWins() {
        let older = UndoEntry(name: "p.png", inBytes: 10, outBytes: 5, undo: info(output: "/x/p.webp", restore: []), source: "/x/p.png")
        let newer = UndoEntry(name: "p.png", inBytes: 10, outBytes: 4, undo: info(output: "/x/p.avif", restore: []), source: "/x/p.png")
        #expect(UndoStore.plan(forKey: "/x/p.png", in: keyed([newer, older]), isLive: { _ in true }) == .fromOriginal(newer, source: "/x/p.png"))
        #expect(UndoStore.plan(forKey: "/x/p.png", in: keyed([newer, older]), isLive: { $0.id == older.id }) == .fromOriginal(older, source: "/x/p.png"))
    }

    /// Real engine: compress in place with an undo copy, add the result again with other settings: the
    /// original is put back first, the row is queued for the original, and the new run starts from its bytes.
    @Test func addingAResultAgainStartsFromTheOriginal() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let undo = UndoStore(root: dir.appendingPathComponent("root"), tempRoot: dir.appendingPathComponent("tmp"))
        let presets = PresetStore(directory: dir.appendingPathComponent("Presets"), order: dir.appendingPathComponent("o.json"))
        let store = JobStore(presets: presets, defaults: UserDefaults(suiteName: "ic-test-\(UUID().uuidString)")!, undoStore: undo)
        let file = dir.appendingPathComponent("p.png")
        try FileManager.default.copyItem(at: repoRoot.appendingPathComponent("fixtures/png/flat_illustration.png"), to: file)
        let original = try Data(contentsOf: file)

        // first run: lossy, in place, with an undo copy; the row and entry are what `apply(.finished)` records
        // (apply itself also drives the Dock tile, which needs a running app)
        let lossy = Options(["history": .bool(false), "originals": .string("keep"), "png-quantize": .array([.int(40), .int(60)])])
        var row = JobItem(path: file.path, isDirectory: false)
        for try await e in EngineRunner(executable: cliBinary).run(paths: [file.path], options: lossy, backupDir: undo.backupDir) {
            guard case .finished(let p, let out, let i, let o, _, _, let info?, _, _) = e else { continue }
            let entry = UndoEntry(name: row.name, inBytes: i, outBytes: o, undo: info, source: p)
            undo.add(entry)
            row.status = .done; row.inBytes = i; row.outBytes = o; row.output = out; row.undoEntry = entry
        }
        store.items = [row]
        #expect(row.status == .done && row.undoEntry?.sourcePath == file.path)
        #expect(try Data(contentsOf: file) != original)
        #expect(store.canCompressAgain([row.id]))

        // adding the result again puts the original back and hands it on to be queued
        var queued: [URL] = []
        await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            store.prepareAgain([file], executable: cliBinary) { urls in queued = urls; store.add(urls); done.resume() }
        }
        #expect(queued.map(\.path) == [file.path])
        #expect(try Data(contentsOf: file) == original)
        #expect(undo.entries.isEmpty)
        #expect(store.items.count == 1 && store.items[0].status == .queued && store.items[0].undoEntry == nil)

        // the next run measures against the original
        var inBytes: UInt64?
        for try await e in EngineRunner(executable: cliBinary).run(paths: [file.path], options: Options(["history": .bool(false), "originals": .string("keep")]), backupDir: undo.backupDir) {
            if case .finished(_, _, let i, _, _, _, _, _, _) = e { inBytes = i }
        }
        #expect(inBytes == UInt64(original.count))
    }

    /// JPEG -> lossless PNG comes out larger: skipped by default; the banner offers Convert Anyway, which keeps
    /// conversions of any size from then on, and the skipped file (nothing was written) runs again as it is.
    @Test func largerConversionIsOfferedAndKeptOnRequest() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let undo = UndoStore(root: dir.appendingPathComponent("root"), tempRoot: dir.appendingPathComponent("tmp"))
        let presets = PresetStore(directory: dir.appendingPathComponent("Presets"), order: dir.appendingPathComponent("o.json"))
        let store = JobStore(presets: presets, defaults: UserDefaults(suiteName: "ic-test-\(UUID().uuidString)")!, undoStore: undo)
        let file = dir.appendingPathComponent("photo.jpg")
        try FileManager.default.copyItem(at: repoRoot.appendingPathComponent("fixtures/jpeg/baseline.jpg"), to: file)
        store.choose(try #require(presets.axisSet.exact(format: "png", quality: "lossless")))
        store.overrides["history"] = .bool(false)
        store.overrides["originals"] = .string("keep")
        let made = store.effectiveOptions

        var reason: String?
        for try await e in EngineRunner(executable: cliBinary).run(paths: [file.path], options: made, backupDir: nil) {
            if case .skipped(_, let r) = e { reason = r }
        }
        #expect(reason == "not smaller")
        var row = JobItem(path: file.path, isDirectory: false)
        row.status = .skipped("not smaller"); row.madeWith = made
        store.items = [row]
        #expect(JobStore.changesFormat(file.path, made))
        #expect(store.largerConversions == [row.id])
        #expect(store.redoOffer.isEmpty)          // same settings: nothing to redo yet
        #expect(store.canCompressAgain([row.id]))

        // Convert Anyway sets the option; the row then counts as made with other settings
        store.overrides["replace-if"] = .string("smaller-or-converted")
        #expect(store.largerConversions.isEmpty)
        #expect(store.redoOffer == [row.id])
        var kept: (UInt64, UInt64)?
        for try await e in EngineRunner(executable: cliBinary).run(paths: [file.path], options: store.effectiveOptions, backupDir: nil) {
            if case .finished(_, _, let i, let o, _, _, _, _, _) = e { kept = (i, o) }
        }
        let (i, o) = try #require(kept)
        #expect(o > i)
        #expect(FileManager.default.fileExists(atPath: dir.appendingPathComponent("photo.png").path))
        #expect(FileManager.default.fileExists(atPath: file.path))
    }

    /// A Finder hand-off converted with its own format, then the window got its own settings back. Changing
    /// Originals afterwards offers to apply that to the files (no Compress Again); run-only options offer
    /// nothing; an encoding option still offers Compress Again; a change made and taken back is no change.
    @Test func fileHandlingChangesAreAppliedWithoutCompressingAgain() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let undo = UndoStore(root: dir.appendingPathComponent("root"), tempRoot: dir.appendingPathComponent("tmp"))
        let presets = PresetStore(directory: dir.appendingPathComponent("Presets"), order: dir.appendingPathComponent("o.json"))
        let store = JobStore(presets: presets, defaults: UserDefaults(suiteName: "ic-test-\(UUID().uuidString)")!, undoStore: undo)
        let file = dir.appendingPathComponent("p.png")
        try FileManager.default.copyItem(at: repoRoot.appendingPathComponent("fixtures/png/flat_illustration.png"), to: file)
        let original = try Data(contentsOf: file)

        store.overrides["history"] = .bool(false)
        store.overrides["originals"] = .string("keep")
        let windowOwn = store.overrides
        store.overrides["format"] = .string("webp")   // the hand-off's own format
        let made = store.effectiveOptions
        var row = JobItem(path: file.path, isDirectory: false)
        for try await e in EngineRunner(executable: cliBinary).run(paths: [file.path], options: made, backupDir: undo.backupDir) {
            guard case .finished(let p, let out, let i, let o, _, _, let info?, _, _) = e else { continue }
            let entry = UndoEntry(name: row.name, inBytes: i, outBytes: o, undo: info, source: p)
            undo.add(entry)
            row.status = .done; row.inBytes = i; row.outBytes = o; row.output = out; row.undoEntry = entry
        }
        row.madeWith = made
        store.items = [row]
        let output = try #require(row.output)
        #expect(output.hasSuffix(".webp") && FileManager.default.fileExists(atPath: file.path))

        // the window's own settings come back (as `restoreAfterHandoff` does): nothing to offer
        store.overrides = windowOwn
        store.dismissRedoOffer()
        #expect(store.redoOffer.isEmpty && store.applyOffer.ids.isEmpty)

        store.overrides["jobs"] = .int(3)
        #expect(store.redoOffer.isEmpty && store.applyOffer.ids.isEmpty)

        store.overrides["originals"] = .string("delete")
        #expect(store.redoOffer.isEmpty)
        #expect(store.applyOffer.ids == [row.id] && store.applyOffer.keys == ["originals"])
        #expect(store.banner == .apply([row.id], JobStore.applyWording(["originals"], count: 1, originals: "delete")))
        if case .apply(_, let w) = store.banner { #expect(w.deletes && w.button == "Delete Originals…") }
        store.overrides["originals"] = .string("keep")
        #expect(store.applyOffer.ids.isEmpty && store.banner == .none)
        store.overrides["originals"] = .string("delete")

        await store.applyFileSettings([row.id], executable: cliBinary)
        #expect(store.lastError == nil)
        #expect(!FileManager.default.fileExists(atPath: file.path))
        #expect(FileManager.default.fileExists(atPath: output))
        #expect(store.applyOffer.ids.isEmpty && store.redoOffer.isEmpty)
        #expect(store.items[0].undoEntry?.undo.restore.count == 1)

        // an encoding option still means compressing again
        store.overrides["png-optimize-level"] = .int(1)
        #expect(store.redoOffer == [row.id] && store.applyOffer.ids.isEmpty)
        #expect(store.banner == .redo([row.id]))
        // with a file-handling change as well, compressing again wins (it puts the original back first)
        store.overrides["suffix"] = .string("-x")
        #expect(store.banner == .redo([row.id]))
        store.overrides["suffix"] = nil
        store.overrides["png-optimize-level"] = nil

        // Undo still brings the deleted original back
        try await undo.undo(try #require(store.items[0].undoID), executable: cliBinary)
        #expect(try Data(contentsOf: file) == original)
        #expect(!FileManager.default.fileExists(atPath: output))
    }

    /// The apply bar's text and button for each kind of file-handling change; deleting asks first.
    @Test func applyBannerWording() {
        typealias W = JobStore.ApplyWording
        let w = JobStore.applyWording
        #expect(w(["originals"], 1, "delete") == W(text: "Originals are now deleted. Delete this image's original?", button: "Delete Originals…", deletes: true))
        #expect(w(["originals"], 3, "delete").text == "Originals are now deleted. Delete the originals of these 3 images?")
        #expect(w(["originals"], 2, "trash") == W(text: "Originals now go to the Trash. Move the originals of these 2 images there?", button: "Move to Trash", deletes: false))
        #expect(w(["originals"], 1, "keep") == W(text: "Originals are now kept. Put this image's original back?", button: "Put Back", deletes: false))
        #expect(w(["suffix"], 1, "trash") == W(text: "The suffix changed. Rename this result?", button: "Rename", deletes: false))
        #expect(w(["destination"], 4, "trash") == W(text: "The destination changed. Move these 4 results there?", button: "Move", deletes: false))
        #expect(w(["destination", "suffix"], 1, "trash").button == "Move")
        #expect(w(["preserve-dates"], 2, "trash") == W(text: "Give these 2 results their originals' dates?", button: "Set Dates", deletes: false))
        #expect(w(["suffix", "preserve-dates"], 1, "trash") == W(text: "File settings changed. Apply them to this image's files?", button: "Apply", deletes: false))
        // several changes that include deleting originals still ask first
        #expect(w(["originals", "suffix"], 2, "delete") == W(text: "File settings changed. Apply them to the files of these 2 images?", button: "Apply…", deletes: true))
        // a suffix change while originals are set to delete deletes nothing
        #expect(!w(["suffix"], 1, "delete").deletes)

        let one = JobStore.deleteConfirmation(count: 1, keepUndo: true)
        #expect(one.title == "Delete the original?" && one.message.contains("Undo can still bring them back for 24 hours"))
        let many = JobStore.deleteConfirmation(count: 5, keepUndo: false)
        #expect(many.title == "Delete 5 originals?" && !many.message.contains("Undo"))
    }

    /// Images skipped because the conversion came out larger get their own bar; any settings change replaces it.
    @Test func largerConversionsBannerComesFirst() throws {
        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let presets = PresetStore(directory: dir.appendingPathComponent("Presets"), order: dir.appendingPathComponent("o.json"))
        let store = JobStore(presets: presets, defaults: UserDefaults(suiteName: "ic-test-\(UUID().uuidString)")!,
                             undoStore: UndoStore(root: dir.appendingPathComponent("root"), tempRoot: dir.appendingPathComponent("tmp")))
        store.overrides["format"] = .string("webp")
        var row = JobItem(path: dir.appendingPathComponent("a.png").path, isDirectory: false)
        row.status = .skipped("not smaller")
        row.madeWith = store.effectiveOptions
        store.items = [row]
        #expect(store.banner == .larger([row.id]))
        store.dismissRedoOffer()
        #expect(store.banner == .none)
    }

    @Test func sameFormatIsNotAConversion() {
        #expect(!JobStore.changesFormat("/a/b.JPG", Options(["format": .string("jpeg")])))
        #expect(!JobStore.changesFormat("/a/b.heif", Options(["format": .string("heic")])))
        #expect(!JobStore.changesFormat("/a/b.png", Options()))
        #expect(JobStore.changesFormat("/a/b.jpg", Options(["format": .string("png")])))
    }

    /// When the engine refuses to put the original back, nothing is queued and the file is left alone.
    @Test func refusedRestoreQueuesNothing() async throws {
        guard FileManager.default.isExecutableFile(atPath: cliBinary.path) else { Issue.record("build the CLI first (make cli)"); return }
        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let undo = UndoStore(root: dir.appendingPathComponent("root"), tempRoot: dir.appendingPathComponent("tmp"))
        let presets = PresetStore(directory: dir.appendingPathComponent("Presets"), order: dir.appendingPathComponent("o.json"))
        let store = JobStore(presets: presets, defaults: UserDefaults(suiteName: "ic-test-\(UUID().uuidString)")!, undoStore: undo)
        let file = dir.appendingPathComponent("p.png"), backup = dir.appendingPathComponent("tmp/1/p.png")
        try FileManager.default.createDirectory(at: backup.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("original".utf8).write(to: backup)
        try Data("12345".utf8).write(to: file)   // same size as recorded, different bytes: only the engine's hash check catches it
        let e = UndoEntry(name: "p.png", inBytes: 8, outBytes: 5, undo: info(output: file.path, restore: [(file.path, backup.path)]), source: file.path)
        undo.add(e)
        let urls = await store.restoreOriginals([(file, .fromOriginal(e, source: file.path))], executable: cliBinary)
        #expect(urls.isEmpty)
        // a notice, carried into the next run (an error would be cleared when the other files start)
        #expect(store.notice?.contains("p.png") == true)
        #expect(try Data(contentsOf: file) == Data("12345".utf8))
        #expect(FileManager.default.fileExists(atPath: backup.path))
    }

    @Test func networkUndoCopiesLiveInAPrivateFolderClearedAtStartup() throws {
        let dir = UndoStore.bootTemporaryRoot()
        #expect(dir.path == "/private/tmp/ImageCompressUndo-\(getuid())")
        let attrs = try FileManager.default.attributesOfItem(atPath: dir.path)
        #expect((attrs[.posixPermissions] as? Int) == 0o700)
        #expect((attrs[.ownerAccountID] as? Int).map(UInt32.init) == getuid())
    }
}
