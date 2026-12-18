import Foundation
import Observation

/// The engine's Options schema; the Settings UI renders only the options that exist in it.
@MainActor @Observable
final class SchemaStore {
    static let shared = SchemaStore()
    /// The schema bundled at build time (scripts/embed_cli.sh runs the embedded CLI), so the first frame is complete.
    /// Not used when IMGCOMPRESS_BIN swaps the CLI, which is then asked directly.
    var schema: OptionsSchema = SchemaStore.bundled() ?? OptionsSchema()
    var error: String?

    nonisolated static func bundled() -> OptionsSchema? {
        guard ProcessInfo.processInfo.environment["IMGCOMPRESS_BIN"] == nil,
              let url = Bundle.main.url(forResource: "options-schema", withExtension: "json"),
              let data = try? Data(contentsOf: url) else { return nil }
        return OptionsSchema.parse(data)
    }

    /// Asks the CLI only when there is no bundled schema.
    func load() async {
        guard schema.isEmpty else { return }
        let r = await CLI.exec(["options", "schema"])
        if r.ok, let s = OptionsSchema.parse(r.stdout) { schema = s; error = nil }
        else { error = r.stderr.isEmpty ? "Could not read the option schema from imgcompress." : r.stderr }
    }
}
