import SwiftUI

/// Renders the options in `specs` that exist in the schema. `edited` is the layer being edited
/// (a preset's partial options, the base options, or one-run overrides); `inherited` supplies the
/// values shown when a key is not set in `edited`.
struct OptionsForm: View {
    let schema: OptionsSchema
    let specs: [OptionSpec]
    let inherited: Options
    @Binding var edited: Options
    var allowReset = true
    /// What `edited` holds when untouched (the toolbar pair's values); a row only counts as changed when it differs.
    var baseline = Options()
    /// How the rows relate to your defaults (a preset following or overriding them, or the defaults themselves).
    var role: DefaultsRole = .none

    private var visible: [OptionSpec] { specs.filter { schema.has($0.key) } }

    var body: some View {
        ForEach(visible) { spec in
            OptionRow(spec: spec, schema: schema, inherited: inherited, edited: $edited, allowReset: allowReset, baseline: baseline, role: role)
        }
    }
}

/// The `inspectorDefaultCaptions` preference (Settings → Defaults): no captions, captions where a row differs from
/// your default (the default), or on every row.
enum InspectorCaptions: String, CaseIterable {
    case off, differs, always
    static let key = "inspectorDefaultCaptions"
    static let standard = InspectorCaptions.differs
    var title: String {
        switch self {
        case .off: "Off"
        case .differs: "When different"
        case .always: "Always"
        }
    }
}

/// What a row says about your defaults.
enum DefaultsRole {
    case none
    /// Editing a preset: a key the preset does not set follows `inherited` (your defaults over the built-in
    /// ones). `openDefaults` shows where that default is changed.
    case preset(openDefaults: (String) -> Void)
    /// Editing your defaults: the names of the presets that set this option themselves.
    case defaults(overriddenBy: (String) -> [String])
    /// The main window's inspector (one-run changes) over `presetOptions` and `defaults` (your defaults resolved
    /// over the built-in ones). Set by the `inspectorDefaultCaptions` preference; `.none` when it is off.
    /// `onlyDiffering`: caption only the rows whose value is not your default.
    case run(onlyDiffering: Bool, preset: String?, presetOptions: Options, defaults: Options, openDefaults: (String) -> Void)
}

struct OptionRow: View {
    let spec: OptionSpec
    let schema: OptionsSchema
    let inherited: Options
    @Binding var edited: Options
    var allowReset: Bool
    var baseline = Options()
    var role: DefaultsRole = .none

    private var value: JSONValue { edited[spec.key] ?? fallback }
    /// What the row shows when `edited` does not set the key.
    private var fallback: JSONValue { inherited[spec.key] ?? schema.defaultValue(spec.key) ?? .null }
    /// Picking what the row shows untouched is "no change", not a pinned copy of it, so changing an option and back
    /// leaves nothing to reset. A preset keeps the copy: there, setting your default's value pins it.
    private func set(_ v: JSONValue) {
        edited[spec.key] = !isPreset && v == (baseline[spec.key] ?? fallback) ? baseline[spec.key] : v
    }
    private var isSet: Bool { edited[spec.key] != baseline[spec.key] }
    private var isPreset: Bool { if case .preset = role { true } else { false } }
    private func useDefault() { edited[spec.key] = nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline) {
                Text(spec.title).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 12)
                if !wideControl { labelledControl }
                // In a preset the caption's Use Default does this, in words.
                if allowReset && !isPreset {
                    Button { edited[spec.key] = baseline[spec.key] } label: { Image(systemName: "arrow.uturn.backward") }
                        .buttonStyle(.borderless)
                        .help(roleIsDefaults ? "Use the built-in default (\(OptionRow.describe(spec, schema.defaultValue(spec.key) ?? .null)))" : "Use the inherited value")
                        .accessibilityLabel(roleIsDefaults ? "Use the built-in default for \(spec.title)" : "Use the inherited value for \(spec.title)")
                        .opacity(isSet ? 1 : 0).disabled(!isSet)
                }
            }
            if wideControl { labelledControl.frame(maxWidth: .infinity, alignment: .leading) }
            Text(spec.hint).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            defaultsCaption
        }
        .padding(.vertical, 2)
    }

    private var roleIsDefaults: Bool { if case .defaults = role { true } else { false } }

    private var labelledControl: some View {
        control
            .accessibilityLabel(spec.title)
            .accessibilityValue(accessibilityState)
    }

    private var accessibilityState: String {
        let v = OptionRow.describe(spec, value)
        switch role {
        case .preset: return isSet ? "\(v), set by this preset; your default is \(OptionRow.describe(spec, fallback))" : "\(v), your default"
        default: return v
        }
    }

    /// The lighter line under a row: where the value comes from, and how to change that.
    @ViewBuilder private var defaultsCaption: some View {
        switch role {
        case .none: EmptyView()
        case .preset(let open):
            if isSet {
                caption("This preset sets this. Your default: \(OptionRow.describe(spec, fallback)).") {
                    useDefaultButton(hint: "Stops this preset setting \(spec.title), so it follows your default") { useDefault() }
                }
            } else {
                caption("Your default: \(OptionRow.describe(spec, fallback)).", link: settingsLink(open))
            }
        case .run(let onlyDiffering, let preset, let presetOptions, let defaults, let open):
            let mineValue = defaults[spec.key] ?? schema.defaultValue(spec.key) ?? .null
            let mine = OptionRow.describe(spec, mineValue)
            if !onlyDiffering || value != mineValue {
                if isSet {
                    // The title row's ↺ puts it back.
                    caption("Changed for this run. Otherwise: \(OptionRow.describe(spec, fallback)).")
                } else if presetOptions[spec.key] != nil {
                    caption("Preset “\(preset ?? "")” sets this. Your default: \(mine).") {
                        useDefaultButton(hint: "Uses your default for \(spec.title) in this run") {
                            if let v = defaults[spec.key] ?? schema.defaultValue(spec.key) { set(v) } else { edited[spec.key] = nil }
                        }
                    }
                } else {
                    caption("Your default: \(mine).", link: settingsLink(open))
                }
            }
        case .defaults(let overriddenBy):
            let names = overriddenBy(spec.key)
            if !names.isEmpty {
                let shown = names.prefix(3).map { "“\($0)”" }.joined(separator: ", ")
                let more = names.count > 3 ? " and \(names.count - 3) more" : ""
                Label("Not used by \(names.count == 1 ? "preset" : "presets") \(shown)\(more), \(names.count == 1 ? "which sets this itself" : "which set this themselves")", systemImage: "arrow.turn.down.right")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    .help(names.joined(separator: "\n"))
                    .accessibilityLabel("Presets that set \(spec.title) themselves: \(names.joined(separator: ", "))")
            }
        }
    }

    /// A caption line, wrapping at the full width of the help text above it, with an action under it:
    /// a small push button, since it changes the value (a link only goes somewhere).
    private func caption<Action: View>(_ text: String, @ViewBuilder action: () -> Action) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            captionText(text)
            action()
        }
        .padding(.bottom, 2)
    }

    private func caption(_ text: String) -> some View { captionText(text) }

    /// A caption with a link after it: on the same line when it fits, otherwise on the next.
    @ViewBuilder private func caption(_ text: String, link: (some View)?) -> some View {
        if let link {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline, spacing: 4) { captionText(text).fixedSize(); link }
                VStack(alignment: .leading, spacing: 2) { captionText(text); link }
            }
        } else {
            captionText(text)
        }
    }

    private func captionText(_ text: String) -> some View {
        Text(text).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
    }

    /// "Change in Settings…" when there is a pane for this option's default; a link, in the accent colour.
    private func settingsLink(_ open: @escaping (String) -> Void) -> (some View)? {
        SettingsPane.forOption(spec.key) == nil ? nil :
            Button("Change in Settings…") { open(spec.key) }
                .buttonStyle(.link).font(.caption)
                .accessibilityHint("Shows where your default for \(spec.title) is set")
    }

    private func useDefaultButton(hint: String, _ action: @escaping () -> Void) -> some View {
        Button("Use Default", action: action)
            .buttonStyle(.bordered).controlSize(.small)
            .help("Use your default for \(spec.title)")
            .accessibilityLabel("Use Default for \(spec.title)")
            .accessibilityHint(hint)
    }

    /// A value as the row's control would show it, for captions and VoiceOver.
    static func describe(_ spec: OptionSpec, _ v: JSONValue) -> String {
        switch spec.control {
        case .toggle: return v.boolValue == true ? "On" : "Off"
        case .int, .intChoice: return v.intValue.map(String.init) ?? "–"
        case .optionalInt(_, let nullLabel, _): return v.isNull ? nullLabel : v.intValue.map(String.init) ?? nullLabel
        case .range(_, let nullLabel):
            if case .array(let a) = v, a.count == 2, let lo = a[0].intValue, let hi = a[1].intValue { return "\(lo)–\(hi)" }
            return nullLabel
        case .choice: return v.stringValue.map { OptionCatalog.choiceTitle(spec.key, $0) } ?? "–"
        case .destination:
            switch v.stringValue ?? "in-place" {
            case "in-place": return "Replace in place"
            case "alongside": return "Alongside the original"
            case let p: return "Folder “\((p as NSString).lastPathComponent)”"
            }
        case .text: return "“\(v.stringValue ?? "")”"
        case .kilobytes: return "\((v.intValue ?? 0) / 1024) KB"
        }
    }

    private static let defaultTag = "\u{1}default"

    /// Slider-based controls get their own line so they never squeeze the title.
    private var wideControl: Bool {
        switch spec.control {
        case .int, .optionalInt, .range: return true
        default: return false
        }
    }

    /// A switch for options that can be off. Where no number means something else (Lossless), a pop-up names both
    /// choices: beside a switch that is off, "Lossless" reads as if lossless were off.
    @ViewBuilder private func onOff(_ nullLabel: String, _ setLabel: String, on: JSONValue) -> some View {
        let isOn = Binding(get: { !value.isNull }, set: { if $0 == value.isNull { set($0 ? on : .null) } })
        if nullLabel == "Off" {
            Toggle("", isOn: isOn).toggleStyle(.switch).labelsHidden().controlSize(.small)
            if value.isNull { Text(nullLabel).foregroundStyle(.secondary) }
        } else {
            Picker("", selection: isOn) { Text(nullLabel).tag(false); Text(setLabel).tag(true) }.labelsHidden().fixedSize()
        }
    }

    @ViewBuilder private var control: some View {
        switch spec.control {
        case .toggle:
            Toggle("", isOn: Binding(get: { value.boolValue ?? false }, set: { set(.bool($0)) })).labelsHidden()
        case .int(let r):
            IntField(value: Binding(get: { value.intValue ?? r.lowerBound }, set: { set(.int($0)) }), range: r)
        case .optionalInt(let r, let nullLabel, let whenOn):
            HStack(spacing: 8) {
                onOff(nullLabel, "Fixed quality", on: .int(whenOn))
                if !value.isNull {
                    IntField(value: Binding(get: { value.intValue ?? whenOn }, set: { set(.int($0)) }), range: r)
                }
                Spacer(minLength: 0)
            }
        case .range(let r, let nullLabel):
            let pair: [Int] = { if case .array(let a) = value, a.count == 2 { return a.compactMap(\.intValue) } else { return [] } }()
            HStack(spacing: 8) {
                onOff(nullLabel, "Quality range", on: .array([.int(65), .int(85)]))
                if pair.count == 2 {
                    IntField(value: Binding(get: { pair[0] }, set: { set(.array([.int(min($0, pair[1])), .int(pair[1])])) }), range: r, width: 100)
                    Text("to")
                    IntField(value: Binding(get: { pair[1] }, set: { set(.array([.int(pair[0]), .int(max($0, pair[0]))])) }), range: r, width: 100)
                }
                Spacer(minLength: 0)
            }
        case .choice where isPreset:
            // A preset's pop-up starts with Use Default, like the system's own "Default" menu items.
            Picker("", selection: Binding(get: { edited[spec.key]?.stringValue ?? Self.defaultTag },
                                          set: { $0 == Self.defaultTag ? useDefault() : set(.string($0)) })) {
                Text("Use Default (\(OptionRow.describe(spec, fallback)))").tag(Self.defaultTag)
                Divider()
                ForEach(schema.properties[spec.key]?.enumValues ?? [], id: \.self) { Text(OptionCatalog.choiceTitle(spec.key, $0)).tag($0) }
            }.labelsHidden().fixedSize()
        case .choice:
            Picker("", selection: Binding(get: { value.stringValue ?? "" }, set: { set(.string($0)) })) {
                ForEach(schema.properties[spec.key]?.enumValues ?? [], id: \.self) { Text(OptionCatalog.choiceTitle(spec.key, $0)).tag($0) }
            }.labelsHidden().fixedSize()
        case .intChoice(let options):
            Picker("", selection: Binding(get: { value.intValue ?? options[0] }, set: { set(.int($0)) })) {
                ForEach(options, id: \.self) { Text("\($0)").tag($0) }
            }.labelsHidden().pickerStyle(.segmented).fixedSize()
        case .destination:
            DestinationControl(value: Binding(get: { value.stringValue ?? "in-place" }, set: { set(.string($0)) }))
        case .text:
            // focusing the field re-sends its text: only a real edit sets the option
            TextField("", text: Binding(get: { value.stringValue ?? "" }, set: { if $0 != (value.stringValue ?? "") { set(.string($0)) } }))
                .textFieldStyle(.roundedBorder).frame(minWidth: 90, idealWidth: 160, maxWidth: 220)
        case .kilobytes:
            IntField(value: Binding(get: { (value.intValue ?? 0) / 1024 }, set: { set(.int($0 * 1024)) }), range: 0...1_000_000, slider: false)
        }
    }
}

/// A slider paired with a numeric field.
struct IntField: View {
    @Binding var value: Int
    let range: ClosedRange<Int>
    var width: CGFloat = 220
    var slider = true

    var body: some View {
        HStack(spacing: 6) {
            if slider {
                Slider(value: Binding(get: { Double(value) }, set: { value = Int($0.rounded()) }),
                       in: Double(range.lowerBound)...Double(range.upperBound), step: 1)
                    .frame(minWidth: 60, idealWidth: min(width, 120), maxWidth: width)
            }
            TextField("", value: Binding(get: { value }, set: { value = min(max($0, range.lowerBound), range.upperBound) }), format: .number)
                .textFieldStyle(.roundedBorder).frame(width: 64).multilineTextAlignment(.trailing)
        }
    }
}

/// In place / Alongside / a chosen folder. The folder comes from an open panel, never typed.
struct DestinationControl: View {
    @Binding var value: String

    private enum Mode: Hashable { case inPlace, alongside, folder }
    private var mode: Mode { value == "in-place" ? .inPlace : value == "alongside" ? .alongside : .folder }

    var body: some View {
        HStack(spacing: 8) {
            Picker("", selection: Binding(get: { mode }, set: { select($0) })) {
                Text("Replace in place").tag(Mode.inPlace)
                Text("Alongside the original").tag(Mode.alongside)
                Text(mode == .folder ? "Folder: \((value as NSString).lastPathComponent)" : "Folder…").tag(Mode.folder)
            }.labelsHidden().fixedSize()
            if mode == .folder { Button("Choose…") { chooseFolder() } }
            Spacer(minLength: 0)
        }
    }

    private func select(_ m: Mode) {
        switch m {
        case .inPlace: value = "in-place"
        case .alongside: value = "alongside"
        case .folder: chooseFolder()
        }
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true; panel.canChooseFiles = false
        panel.canCreateDirectories = true; panel.allowsMultipleSelection = false
        panel.prompt = "Choose"; panel.message = "Choose where the results are saved."
        if mode == .folder { panel.directoryURL = URL(fileURLWithPath: value) }
        if panel.runModal() == .OK, let url = panel.url { value = url.path }
    }
}
