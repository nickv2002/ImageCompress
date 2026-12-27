import SwiftUI
import UserNotifications

/// SwiftUI opens the window on a normal launch, but not when a link starts the app (a Finder menu choice), nor when
/// one arrives while the window is closed. The work would then run with nothing on screen.
@MainActor enum MainWindow {
    static let id = "main"
    static var open: () -> Void = {}

    /// Opens the window if it is closed. Waits a turn, so that a launch in progress can put its own window up first.
    static func ensure() {
        Task {
            let there = NSApp.windows.contains { $0.identifier?.rawValue == id && ($0.isVisible || $0.isMiniaturized) }
            if !there { open() }
        }
    }
}

@MainActor final class AppDelegate: NSObject, NSApplicationDelegate {
    private let notifications = NotificationDelegate()
    private let services = ServicesProvider()

    private func installURLHandler() {
        // SwiftUI swallows URL-scheme events for a Window scene, so take them directly.
        NSAppleEventManager.shared().setEventHandler(self, andSelector: #selector(handleURLEvent(_:reply:)),
                                                     forEventClass: AEEventClass(kInternetEventClass), andEventID: AEEventID(kAEGetURL))
    }

    func applicationWillFinishLaunching(_ notification: Notification) { installURLHandler() }

    @objc func handleURLEvent(_ event: NSAppleEventDescriptor, reply: NSAppleEventDescriptor) {
        guard let s = event.paramDescriptor(forKeyword: keyDirectObject)?.stringValue, let url = URL(string: s) else { return }
        JobStore.shared.handleOpen([url])
        MainWindow.ensure()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        installURLHandler()  // SwiftUI installs its own handler during launch; take over afterwards
        UNUserNotificationCenter.current().delegate = notifications
        Feedback.setUp()
        PresetStore.shared.ensureFile()   // the Finder menu reads it, and it is there to open and edit
        NSApp.servicesProvider = services
        NSUpdateDynamicServices()
        // After the main window is up, offer (once) to turn on the Finder menu, which macOS leaves off.
        Task { try? await Task.sleep(for: .seconds(1)); await FinderExtension.offerOnce() }
    }

    func applicationWillTerminate(_ notification: Notification) { UndoStore.shared.flush() }

    // Dock drops, Open With, and imagecompress://job/<uuid> all arrive here
    // (avoids onOpenURL, which spawns extra windows).
    func application(_ application: NSApplication, open urls: [URL]) {
        JobStore.shared.handleOpen(urls)
        MainWindow.ensure()
    }
}

@main
struct ImageCompressApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    private let store = JobStore.shared
    private let presets = PresetStore.shared

    @AppStorage("showInspector") private var showInspector = false
    @Environment(\.openWindow) private var openWindow

    var body: some Scene {
        let _ = MainWindow.open = { openWindow(id: MainWindow.id) }
        Window("ImageCompress", id: MainWindow.id) {
            ContentView(store: store)
        }
        .windowToolbarStyle(.unified(showsTitle: false))
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Add Files…") { store.addViaPanel() }.keyboardShortcut("o")
            }
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") { Updater.shared.checkForUpdates() }
                Button("Install Command Line Tool…") { Task { await CLIInstaller.run() } }
            }
            ToolbarCommands()
            CommandGroup(after: .toolbar) {
                Toggle("Show Options", isOn: $showInspector).keyboardShortcut("i", modifiers: [.command, .option])
            }
            CommandGroup(replacing: .help) {
                Button("ImageCompress Help") { NSWorkspace.shared.open(Links.help) }
                    .keyboardShortcut("?", modifiers: .command)
                Button("Command Line Reference") { NSWorkspace.shared.open(Links.cli) }
                Divider()
                Button("Release Notes") { NSWorkspace.shared.open(Links.releases) }
                Button("Report an Issue…") { NSWorkspace.shared.open(Links.issues) }
                Divider()
                Button("Acknowledgements") { NSWorkspace.shared.open(Links.acknowledgements) }
            }
            CommandMenu("Process") {
                Button("Recent Compressions & Undo…") { store.showUndoHistory = true }
                    .keyboardShortcut("z", modifiers: [.command, .option])
                Divider()
                Button("Compress Waiting Images") { store.process() }
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(store.isRunning || !store.hasQueued)
                Button("Stop") { store.stop() }
                    .keyboardShortcut(".", modifiers: .command)
                    .disabled(!store.isRunning)
                if !presets.plainPresets.isEmpty { Divider() }
                ForEach(Array(presets.plainPresets.enumerated()), id: \.element.id) { i, p in
                    if i < 9 {
                        Button(p.name) { store.choosePreset(p.name) }
                            .keyboardShortcut(KeyEquivalent(Character("\(i + 1)")), modifiers: [.command, .control])
                    } else {
                        Button(p.name) { store.choosePreset(p.name) }
                    }
                }
            }
        }
        Settings { SettingsView() }
    }
}
