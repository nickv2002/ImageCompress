import SwiftUI
import FinderSync

enum SettingsPane: Hashable {
    case general, defaults, presets, format(String), tools, finder

    /// Where your default for an option is edited: the Defaults pane, or its format's pane. Nil for an option
    /// with no default in Settings (the output format, which the toolbar and presets choose).
    static func forOption(_ key: String) -> SettingsPane? {
        if DefaultsSettings.keys.contains(key) { return .defaults }
        guard let p = OptionCatalog.panels.first(where: { $0.specs.contains { $0.key == key } }),
              !DefaultsSettings.panelIDs.contains(p.id) else { return nil }
        return .format(p.id)
    }
}

/// Lets other windows (the toolbar's "Manage Presets…") choose the Settings pane before opening it.
@MainActor @Observable final class SettingsRouter {
    static let shared = SettingsRouter()
    var pane: SettingsPane = .general
}

struct SettingsView: View {
    @State private var router = SettingsRouter.shared
    private var selection: Binding<SettingsPane> { Binding(get: { router.pane }, set: { router.pane = $0 }) }
    @State private var schemaStore = SchemaStore.shared
    @AppStorage("settingsShowAdvancedDefaults") private var showAdvancedDefaults = false

    private var panels: [PanelSpec] {
        OptionCatalog.panels.filter { p in !DefaultsSettings.panelIDs.contains(p.id) && p.specs.contains { schemaStore.schema.has($0.key) } }
    }

    var body: some View {
        NavigationSplitView {
            List(selection: selection) {
                // Ordered by flow: defaults first, then presets built on them, then where they surface, then engine.
                Section("Everyday") {
                    Label("General", systemImage: "gearshape").tag(SettingsPane.general)
                    Label("Defaults", systemImage: "checklist").tag(SettingsPane.defaults)
                    Label("Presets", systemImage: "slider.horizontal.3").tag(SettingsPane.presets)
                    Label("Finder", systemImage: "folder").tag(SettingsPane.finder)
                }
                Section("Advanced") {
                    Label("Tools", systemImage: "wrench.and.screwdriver").tag(SettingsPane.tools)
                    // Defaults are tuned already; the per-format panes stay out of the way until asked for.
                    DisclosureGroup(isExpanded: $showAdvancedDefaults) {
                        ForEach(panels) { p in Label(p.title, systemImage: p.symbol).tag(SettingsPane.format(p.id)) }
                    } label: {
                        // the whole label toggles it (a sidebar disclosure only reacted to its chevron)
                        Text("Format Defaults").frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                            .onTapGesture { withAnimation { showAdvancedDefaults.toggle() } }
                    }
                }
            }
            // A fixed-width sidebar with no toggle: Settings panes are always one click away.
            .navigationSplitViewColumnWidth(190)
            .toolbar(removing: .sidebarToggle)
        } detail: {
            detail.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .frame(width: 820, height: 560)
        .task { await schemaStore.load() }
        // a "Change in Settings…" link to a format's default opens its (collapsed) group
        .onChange(of: router.pane, initial: true) { _, p in if case .format = p { showAdvancedDefaults = true } }
    }

    @ViewBuilder private var detail: some View {
        switch router.pane {
        case .general: GeneralSettings()
        case .defaults: DefaultsSettings()
        case .presets: PresetsSettings()
        case .format(let id):
            if let p = OptionCatalog.panels.first(where: { $0.id == id }) { BasePanel(panel: p) }
        case .tools: ToolsSettings()
        case .finder: FinderSettingsView()
        }
    }
}

/// A format's defaults: your defaults for its options, under every preset.
struct BasePanel: View {
    let panel: PanelSpec
    @State private var settings = AppSettings.shared
    @State private var schemaStore = SchemaStore.shared
    @State private var store = PresetStore.shared

    var body: some View {
        Form {
            Section {
                OptionsForm(schema: schemaStore.schema, specs: panel.specs, inherited: schemaStore.schema.defaults, edited: $settings.base,
                            role: .defaults(overriddenBy: store.presetNames(setting:)))
            } header: {
                Text("\(panel.title) defaults")
            } footer: {
                Text("Your defaults: every preset that does not set an option itself uses these. ↩ puts back the built-in default.")
            }
        }
        .formStyle(.grouped)
        .navigationTitle(panel.title)
    }
}

/// Your defaults for file handling: one place to say "move replaced originals to the Trash" (or anything else
/// here) for every preset that does not decide it itself. Stored in defaults.json beside the presets, so the
/// Finder menu and the imgcompress command use them too.
struct DefaultsSettings: View {
    @State private var settings = AppSettings.shared
    @State private var schemaStore = SchemaStore.shared
    @State private var store = PresetStore.shared
    @AppStorage(InspectorCaptions.key) private var inspectorCaptions = InspectorCaptions.standard

    /// Catalog panels shown here in full (Output without format, which the toolbar and presets own).
    static let panelIDs: Set<String> = ["output", "resize", "metadata"]
    static var keys: Set<String> {
        Set(OptionCatalog.panels.filter { panelIDs.contains($0.id) }.flatMap(\.specs).map(\.key)).subtracting(["format"])
            .union(OptionCatalog.general.map(\.key))
    }
    private func specs(_ id: String) -> [OptionSpec] {
        (OptionCatalog.panels.first { $0.id == id }?.specs ?? []).filter { $0.key != "format" }
    }
    private func form(_ specs: [OptionSpec]) -> some View {
        OptionsForm(schema: schemaStore.schema, specs: specs, inherited: schemaStore.schema.defaults, edited: $settings.base,
                    role: .defaults(overriddenBy: store.presetNames(setting:)))
    }

    var body: some View {
        Form {
            Section {
                form(specs("output"))
            } header: { Text("Files and originals") } footer: {
                Text("Every preset, the toolbar's Format and Quality, the Finder menu and the imgcompress command start from these. A preset can still set an option itself; those presets are named under it. ↩ puts back the built-in default.")
            }
            Section("Size") { form(specs("resize")) }
            Section("Metadata") { form(specs("metadata")) }
            Section {
                form(OptionCatalog.general)
            } header: { Text("Which files are processed") }
            Section {
                Picker("Show default hints in the inspector", selection: $inspectorCaptions) {
                    ForEach(InspectorCaptions.allCases, id: \.self) { Text($0.title).tag($0) }
                }
            } footer: {
                Text("Under an option in the main window's inspector, say what your default is, with Use Default where the preset sets something else. When different shows this only for options whose value is not your default.")
            }
            if let e = settings.saveError {
                Text(e).font(.caption).foregroundStyle(.red)
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Defaults")
        .onAppear { settings.reloadBase(); store.reload() }
    }
}

struct GeneralSettings: View {
    @State private var settings = AppSettings.shared
    @State private var store = PresetStore.shared
    @State private var schemaStore = SchemaStore.shared
    @State private var confirmForget = false

    var body: some View {
        Form {
            Section {
                Picker("Start with", selection: $settings.defaultPreset) {
                    Text("None (Format and Quality)").tag("")
                    ForEach(store.plainPresets) { Text($0.name).tag($0.name) }
                    if !settings.defaultPreset.isEmpty, store.preset(named: settings.defaultPreset) == nil {
                        Text("\(settings.defaultPreset) (deleted)").tag(settings.defaultPreset)
                    }
                }
            } header: { Text("Starting point") } footer: {
                Text("What the window starts with. None means just the toolbar's Format and Quality. Presets from the toolbar's Presets menu can be chosen here.")
            }
            Section {
                Toggle("Start compressing as soon as files are added", isOn: $settings.autoProcess)
                Toggle("Keep undo copies of replaced originals", isOn: $settings.keepUndo)
            } header: { Text("Behavior") } footer: {
                Text("Undo copies are kept for 24 hours, up to 1 GB, in a temporary folder. Restarting your Mac clears them, and macOS deletes any left after about three days, even if ImageCompress isn't opened.")
            }
            Section {
                Toggle("Ask before moving originals to the Trash", isOn: $settings.confirmTrash)
                Text("Permanently deleting originals always asks.").font(.caption).foregroundStyle(.secondary)
            } header: { Text("Confirmations") } footer: {
                Text("Moving replaced originals to the Trash is the built-in default (see Defaults). Turn this on to be asked before each run that does.")
            }
            Section {
                Toggle("Notify when a run finishes in the background", isOn: $settings.notifyOnCompletion)
                Toggle("Play a sound", isOn: $settings.playSound)
            } header: { Text("Notifications") } footer: {
                Text("Shown when ImageCompress is in the background, such as after a Finder menu run.")
            }
            if schemaStore.schema.has("history") {
                Section {
                    Button("Forget history…") { confirmForget = true }
                } header: { Text("History") } footer: {
                    Text("Clears the list behind “Remember processed files”.")
                }
            }
        }
        .formStyle(.grouped)
        .alert("Forget processed-file history?", isPresented: $confirmForget) {
            Button("Forget", role: .destructive) { Task { _ = await CLI.exec(["history", "clear"]) } }
            Button("Cancel", role: .cancel) {}
        } message: { Text("Files that were already optimized will be processed again.") }
    }
}

struct PresetsSettings: View {
    @State private var store = PresetStore.shared
    @State private var selection: String?
    @State private var confirmRestore = false

    var body: some View {
        VStack(spacing: 0) {
            Label("Presets build on your defaults (Settings → Defaults) and store only the options they change. Each preset is a choice in the toolbar's Format and Quality controls or an item in its Presets menu, and can also be in the Finder menu. The icons show where.", systemImage: "info.circle")
                .font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading).padding(10)
            Divider()
        HSplitView {
            VStack(spacing: 0) {
                List(selection: $selection) {
                    ForEach(store.presets) { p in
                        let a = store.axes(for: p)
                        HStack {
                            VStack(alignment: .leading, spacing: 0) {
                                Text(p.name)
                                if let f = a.format, let q = a.quality { Text("\(AxisTags.formatShort(f)), \(AxisTags.qualityTitle(q))").font(.caption2).foregroundStyle(.secondary) }
                            }
                            Spacer()
                            if p.originalsMode(over: AppSettings.shared.base) == "delete" {
                                Image(systemName: "trash.slash").foregroundStyle(.secondary).help("Deletes originals for good").accessibilityLabel("Deletes originals")
                            }
                            PresetPlaces(inFormatControls: store.inFormatControls(p), inFinder: p.showInFinder)
                        }.tag(p.name)
                    }
                    .onMove { store.move(from: $0, to: $1) }
                }
                Divider()
                HStack(spacing: 6) {
                    Button { selection = store.add().name } label: { Image(systemName: "plus") }.help("Add preset")
                    Button { if let s = selection { store.delete(s); selection = store.presets.first?.name } } label: { Image(systemName: "minus") }
                        .disabled(selection == nil).help("Delete preset")
                    Button { if let s = selection { selection = store.duplicate(s)?.name } } label: { Image(systemName: "plus.square.on.square") }
                        .disabled(selection == nil).help("Duplicate preset")
                    Spacer()
                    Menu {
                        Button("Show Preset File in Finder") { revealSelected() }
                            .disabled(selection.flatMap { store.preset(named: $0) }.flatMap(store.fileURL(for:)) == nil)
                        Button("Open Presets Folder") { openFolder() }
                        Divider()
                        Button("Restore Built-in Presets…") { confirmRestore = true }
                    } label: { Image(systemName: "ellipsis.circle") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .help("Preset files, and restoring the built-in presets")
                }
                .buttonStyle(.borderless).padding(8)
            }
            .frame(minWidth: 180, idealWidth: 200, maxWidth: 260)

            Group {
                if let name = selection, let i = store.index(of: name) {
                    PresetDetail(preset: $store.presets[i],
                                 axes: Binding(get: { store.preset(named: name).map { store.axes(for: $0) } ?? PresetAxes() }, set: { a in if let p = store.preset(named: name) { store.setAxes(a, for: p) } }),
                                 customFormats: store.customFormatTags, customQualities: store.customQualityTags, onChange: { store.commit() }, onRename: { selection = store.rename(name, to: $0) })
                        .id(name)
                } else {
                    Text("Select a preset").foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .frame(minWidth: 360)
        }
        }
        .onAppear { store.reload(); if selection == nil { selection = store.presets.first?.name } }
        .alert("Restore the built-in presets?", isPresented: $confirmRestore) {
            Button("Restore", role: .destructive) { store.restoreDefaults(); selection = store.presets.first?.name }
            Button("Cancel", role: .cancel) {}
        } message: { Text("This deletes every file in the Presets folder, including your own presets, and puts back the 21 built-in Format and Quality presets.") }
        .overlay(alignment: .bottom) {
            if let e = store.loadError ?? unknownKeysWarning {
                HStack {
                    Text(e).font(.caption).foregroundStyle(.red).textSelection(.enabled)
                    Button("Show File") { revealProblem() }.controlSize(.small)
                }.padding(6).background(.bar, in: .rect(cornerRadius: 6)).padding(.bottom, 44)
            }
        }
    }

    /// A misspelt option key in a hand-edited preset: the command line skips that preset until it is fixed.
    private var unknownKeysWarning: String? {
        let schema = SchemaStore.shared.schema
        guard !schema.properties.isEmpty else { return nil }
        let bad = store.presets.flatMap { p in p.options.values.keys.filter { !schema.has($0) }.sorted().map { "“\($0)” in \(p.name)" } }
        guard let first = bad.first else { return nil }
        return "Unknown option \(first)\(bad.count > 1 ? " and \(bad.count - 1) more" : ""). The command line skips that preset until it is fixed."
    }

    // Preset files are plain JSON shared with the CLI; edits and dropped-in files are picked up when the app
    // comes back to the front.
    private func openFolder() {
        store.ensureFile()
        NSWorkspace.shared.open(store.directory)
    }
    private func revealSelected() {
        store.ensureFile()
        if let p = selection.flatMap(store.preset(named:)), let u = store.fileURL(for: p) { NSWorkspace.shared.activateFileViewerSelecting([u]) }
    }
    /// The skipped file, or the selected preset's file for an unknown-option warning.
    private func revealProblem() {
        if let f = store.problems.first?.file {
            NSWorkspace.shared.activateFileViewerSelecting([store.directory.appendingPathComponent(f)])
        } else {
            let schema = SchemaStore.shared.schema
            let bad = store.presets.first { p in p.options.values.keys.contains { !schema.has($0) } }
            if let u = bad.flatMap(store.fileURL(for:)) { NSWorkspace.shared.activateFileViewerSelecting([u]) } else { openFolder() }
        }
    }
}

struct PresetDetail: View {
    @Binding var preset: Preset
    @Binding var axes: PresetAxes
    var customFormats: [String] = []
    var customQualities: [String] = []
    var onChange: () -> Void
    var onRename: (String) -> Void
    @State private var name = ""
    @AppStorage("presetShowAdvanced") private var showAdvanced = false
    @State private var settings = AppSettings.shared
    @State private var schemaStore = SchemaStore.shared

    private var inherited: Options { settings.base.merged(over: schemaStore.schema.defaults) }
    /// "Change in Settings…" goes to the pane where that default lives (this is the Settings window already).
    private var role: DefaultsRole { .preset(openDefaults: { if let p = SettingsPane.forOption($0) { SettingsRouter.shared.pane = p } }) }

    var body: some View {
        Form {
            Section {
                TextField("Name", text: $name).onSubmit { onRename(name) }
                if preset.originalsMode(over: settings.base) == "delete" {
                    Label("This preset deletes originals for good once a result replaces them.", systemImage: "exclamationmark.triangle")
                        .font(.caption).foregroundStyle(.orange)
                }
            }
            Section {
                Toggle("Format and Quality controls", isOn: Binding(get: { axes.favorite && axes.isTagged }, set: { axes.favorite = $0 }))
                    .disabled(!axes.isTagged)
                TagPicker(title: "Format", tag: $axes.format, known: AxisTags.knownFormats, custom: customFormats, label: AxisTags.formatTitle)
                TagPicker(title: "Quality", tag: $axes.quality, known: AxisTags.knownQualities, custom: customQualities, label: AxisTags.qualityTitle)
                if !axes.isTagged {
                    Text("Choose a format and a quality to make this preset a choice in the Format and Quality controls.").font(.caption).foregroundStyle(.secondary)
                }
                Toggle("Finder menu", isOn: Binding(get: { preset.showInFinder }, set: { preset.showInFinder = $0; onChange() }))
            } header: { Text("Show In") } footer: {
                Text(axes.favorite && axes.isTagged
                     ? "Picking \(AxisTags.formatTitle(axes.format ?? "")) and \(AxisTags.qualityTitle(axes.quality ?? "")) in the toolbar runs this preset."
                     : "Listed in the toolbar's Presets menu and in the Process menu.")
            }
            let edited = Binding(get: { preset.options }, set: { preset.options = $0; onChange() })
            Section {
                OptionsForm(schema: schemaStore.schema, specs: OptionCatalog.presetCommon, inherited: inherited, edited: edited, role: role)
            } header: { Text("Output") } footer: {
                Text("Options this preset does not set follow your defaults, so changing a default changes every such preset.")
            }
            Section {
                DisclosureGroup("Advanced", isExpanded: $showAdvanced) {
                    ForEach(OptionCatalog.presetAdvancedPanels) { panel in
                        if panel.specs.contains(where: { schemaStore.schema.has($0.key) }) {
                            Text(panel.title).font(.headline).padding(.top, 8)
                            OptionsForm(schema: schemaStore.schema, specs: panel.specs, inherited: inherited, edited: edited, role: role)
                        }
                    }
                }
            }
        }
        .formStyle(.grouped)
        .onAppear { name = preset.name }
        .onDisappear { if name != preset.name { onRename(name) } }
    }
}

/// A format or quality tag: the well-known ones, tags already used by other presets, None, and "Other…" for a new label.
struct TagPicker: View {
    let title: String
    @Binding var tag: String?
    let known: [String]
    let custom: [String]
    let label: (String) -> String
    @State private var other = ""
    @State private var entering = false
    private static let otherTag = "\u{1}other"

    var body: some View {
        Picker(title, selection: Binding(get: { tag }, set: { if $0 == Self.otherTag { other = ""; entering = true } else { tag = $0; entering = false } })) {
            Text("None").tag(String?.none)
            Divider()
            ForEach(known + custom, id: \.self) { Text(label($0)).tag(Optional($0)) }
            Divider()
            Text("Other…").tag(Optional(Self.otherTag))
        }
        if entering {
            TextField("\(title) label", text: $other)
                .onSubmit { commit() }
            HStack { Spacer(); Button("Cancel") { entering = false }; Button("Use Label") { commit() }.disabled(other.trimmingCharacters(in: .whitespaces).isEmpty) }
        }
    }
    private func commit() {
        let t = other.trimmingCharacters(in: .whitespaces)
        if !t.isEmpty { tag = t }
        entering = false
    }
}

struct ToolsSettings: View {
    @State private var output = "Loading…"
    @State private var showLicenses = false
    @State private var licenses = ""

    var body: some View {
        Form {
            Section {
              DisclosureGroup("Details") {
                Text(output).font(.system(.body, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                Text(CLI.executable().path).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
              }
            } header: { Text("Bundled engine") } footer: {
                Text("The helper tools that do the compressing. Nothing to configure here.")
            }
            Section {
                Button("Licenses…") {
                    Task { let r = await CLI.exec(["licenses"]); licenses = r.ok ? r.text : "License notices are not available in this build."; showLicenses = true }
                }
                Button("Install Command Line Tool…") { Task { await CLIInstaller.run() } }
            } footer: {
                Text("The command line tool shares your presets, so scripts can run the same presets as the app.")
            }
            Section("Updates") {
                Toggle("Check for updates automatically", isOn: Binding(get: { Updater.shared.automaticChecks }, set: { Updater.shared.automaticChecks = $0 }))
                Button("Check Now") { Updater.shared.checkForUpdates() }
            }
        }
        .formStyle(.grouped)
        .task {
            let r = await CLI.exec(["tools"])
            output = r.ok ? r.text.trimmingCharacters(in: .whitespacesAndNewlines) : "imgcompress could not be run: \(r.stderr)"
        }
        .sheet(isPresented: $showLicenses) {
            VStack {
                ScrollView { Text(licenses).font(.system(.caption, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }
                Button("Done") { showLicenses = false }.keyboardShortcut(.defaultAction)
            }.padding().frame(width: 640, height: 480)
        }
    }
}

struct FinderSettingsView: View {
    @State private var enabled = false
    @State private var others: [URL] = []
    @State private var working = false
    @State private var settings = FinderSettings.read()

    var body: some View {
        Form {
            Section {
                LabeledContent("Status") {
                    Label(enabled ? "Enabled" : "Not enabled", systemImage: enabled ? "checkmark.circle.fill" : "exclamationmark.circle")
                        .foregroundStyle(enabled ? .green : .orange)
                }
                if enabled {
                    LabeledContent("Menu missing in Finder?") {
                        Button("Restart Finder") { FinderExtension.restartFinder() }
                    }
                } else {
                    LabeledContent("Finder menu") {
                        Button(working ? "Turning On…" : "Turn On") {
                            working = true
                            Task { await FinderExtension.enable(); await refresh(); working = false }
                        }.disabled(working)
                    }
                }
                if !others.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        Label("Other copies of ImageCompress can stop Finder from showing the menu. Delete them, then restart Finder:",
                              systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                        ForEach(others, id: \.self) { url in
                            Button(url.path) { NSWorkspace.shared.activateFileViewerSelecting([url]) }
                                .buttonStyle(.link).font(.caption)
                        }
                    }
                }
                Button("Open Extensions Settings…") { FIFinderSyncController.showExtensionManagementInterface() }
                Text("Turn On does the same as the switch in System Settings → General → Login Items & Extensions, which some versions of macOS 15 do not show. Finder restarts briefly to load the menu. Managed Macs can block extensions silently.")
                    .font(.caption).foregroundStyle(.secondary)
            } header: { Text("Extension") } footer: {
                Text("The Finder menu runs the presets you mark “Show in Finder menu” in Presets.")
            }
            Section("Menu") {
                TextField("Menu title", text: Binding(get: { settings.menuTitle }, set: { settings.menuTitle = $0; save() }))
                Picker("Choosing a preset", selection: Binding(get: { settings.mode }, set: { settings.mode = $0; save() })) {
                    Text("Compress immediately with that preset").tag("presets")
                    Text("Open in ImageCompress…").tag("open")
                }
                Text("Which presets appear is set per preset with “Show in Finder menu”.").font(.caption).foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { await refresh() }
        }
        .task { await refresh() }
    }

    private func save() { try? settings.write() }

    private func refresh() async {
        let s = await FinderExtension.status()
        enabled = s.enabled
        others = s.otherCopies
    }
}

/// Where a preset appears, as small icons at the end of its row in Settings → Presets. Every preset is in the
/// Format and Quality controls or in the Presets menu; the Finder menu is extra.
struct PresetPlaces: View {
    let inFormatControls: Bool
    let inFinder: Bool

    var body: some View {
        HStack(spacing: 4) {
            if inFormatControls {
                Image(systemName: "menubar.rectangle").help("A choice in the toolbar's Format and Quality controls")
            } else {
                Image(systemName: "bookmark").help("In the toolbar's Presets menu")
            }
            Image(systemName: "folder").opacity(inFinder ? 1 : 0).help(inFinder ? "In the Finder menu" : "")
        }
        .font(.caption).foregroundStyle(.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([inFormatControls ? "In Format and Quality" : "In the Presets menu", inFinder ? "in the Finder menu" : nil].compactMap { $0 }.joined(separator: ", "))
    }
}
