# Changelog

## 2026.12.27.3 — 2026-12-27

- Docs: add an AppleScript reference page
- Fix the AppleScript descriptions of re-adding images, cancelling, and quality reading custom
- Linux builds and tests clean up after themselves on a shared build host

## 2026.12.27.2 — 2026-12-27

- Docs: screenshots of the main window, the Options inspector and the Compress Again bar show the percentage saved
- Add AppleScript support: add images, choose presets and output, process and wait for results
- License the project's own source under MIT (released apps and tools remain GPL because of bundled libraries)
- Docs: the notices say the project's source is MIT; corrected when compression starts and what happens to replaced originals
- Release build no longer fails if writing the bundled options file hits an I/O error
- Add make test-linux: run the Rust tests on Linux in Docker
- Linux tests: fewer parallel links and no debug info, so the linker is not killed for memory
- Fix the release build failing to write the app's bundled options file
- Linux: build x86_64 on a native host (LINUX_AMD64_HOST) instead of emulating it; run tests without root's file-permission override

## 2026.12.27.1 — 2026-12-27

- Docs: home page no longer says to star a preset; Get started explains the Options pane (button, View menu, ⌥⌘I)
- Docs: new screenshots of Settings → Presets, Settings → Defaults, the Options inspector's changed-for-this-run note and the Format menu's Choose Which Appear…; screenshot TODOs removed (dark mode still to do)
- Docs: dark-mode screenshots for every shot that has a light one (shown when the visitor's system is dark); screenshots retaken and compressed with imgcompress
- Docs: Finder menu and Settings → Finder screenshots in light and dark (the Finder one no longer shows a warning about local build copies)
- Docs: the format comparison charts JPEG made with jpegli and with MozJPEG as separate lines
- JPEGs with a quality target are made with both jpegli and MozJPEG, measured with SSIMULACRA2 and Butteraugli, and the better one is kept (slower: choose one encoder to save time); Before / After shows both results; a job queue starts files by available memory and CPU load, on macOS and Linux; transparent images no longer give oversized JPEGs; `imgcompress score` prints Butteraugli too (scripts should use --json)
- Docs: a page on the two JPEG encoders with test results from 153 images, how files are queued, new Before / After screenshots, and credits for butteraugli and fast-ssim2
- Settings: the Quality rows say Lossless or Fixed quality in a pop-up, instead of a switch that read as if lossless were off, and explain when each is used
- Choosing an action in the Finder menu while ImageCompress is closed opens its window, instead of compressing with nothing on screen
- The total at the bottom of the window also shows the percentage saved

## 2026.12.18.1 — 2026-12-18

- Options pane: no launch animation or late fill-in; options schema is bundled at build time (options-schema.json) instead of read from the CLI at launch; launch focus stays off the inspector's Suffix field
- Options pane: Advanced rows are built one beat after the window, so a launch with Advanced open is about 0.6 s quicker; nothing is built for a collapsed Advanced
- Presets: each preset appears in the toolbar's Format and Quality controls or its Presets menu (Settings → Presets shows where, with a Show In section replacing the star); Format menu gains Choose Which Appear…

## 2026.12.01.2 — 2026-12-01

- Inspector: changing an option back to its inherited value by hand now counts as no change, so "Custom options" and Reset go away and the row's ↺ hides (Use Default too); a preset still pins a value equal to your default; finished rows gain a Before / After button, with Undo now the rightmost button after Reveal and Before / After
- Settings banner: changing only Originals, Destination, Suffix or Preserve dates after a run now offers to apply that to the finished files (Delete Originals… with a confirmation, Move to Trash, Put Back, Rename, Move, Set Dates) instead of compressing again; run-only options (Parallel jobs, history, recursive, hidden files, minimum size, if the file exists, keep results) offer nothing; only settings changed since the window's settings were last acknowledged count, so a Finder hand-off's own format no longer turns an Originals change into Compress Again; new hidden imgcompress apply command (compress_core::undo::apply) keeps the undo record correct so Undo still works afterwards
- Settings bar choice and wording move into JobStore (banner, applyWording, deleteConfirmation) so unit tests cover which bar shows (larger conversions, then Compress Again, then apply file settings) and what each says and does; docs/BUILDING.md gains a Tests section with a someday note for a single UI smoke test
- App icon is now a layered Liquid Glass icon (macos/App/AppIcon.icon: gradient background with the arrows and bar as glass layers, light, dark, tinted and clear appearances); macOS 15 gets a flat icon Xcode generates from it, so the old AppIcon.appiconset is removed

## 2026.12.01.1 — 2026-12-01

- Preview: a single-file preview now uses every core (jobs = 0), so oxipng and imagequant share the whole thread pool instead of running on one worker
- Batch speed: each file's AVIF and JXL encoders share the CPUs instead of each starting one thread per core (max(1, cores / files running at once), set per file on the worker thread; a lone file or preview still gets every core), so a 16-file batch on a 16-core Ryzen runs AVIF 15% and JXL 11% faster with 18 threads at peak instead of 274; M1 unchanged; AVIF output bytes can differ slightly since libaom depends on its thread count
- Linux HEIC through the system's libheif tools: the Linux imgcompress reads and writes HEIC by running heif-enc and heif-dec (or heif-convert) from the distribution, with no HEVC code of its own; a HEIC input it cannot handle is skipped with the reason, --format heic without the tools stops once up front, 16-bit PNG/TIFF keep 10-bit precision as on macOS, and HEIC sequences are detected by their ftyp brands; docs gain a HEIC on Linux page with install commands per distribution, and notices, packaging and the build scripts drop the bundled LGPL HEIC feature
- Your defaults under every preset (Settings → Defaults, imgcompress defaults, shared with the Finder menu); on macOS replaced originals now go to the Trash by default, including a same-name result in place (Put Back restores it), while Linux keeps them; presets show "Your default: …" with Use Default; a file on a volume with no Trash fails and says how to choose instead of being kept or deleted
- Inspector caption experiment is now three-way: the inspectorDefaultCaptions preference takes off (the default), differs (a caption only on options whose value is not your default, because the preset or this run changed it) or always (every option)
- Inspector and preset-editor captions: Use Default is now a small push button on its own row under the caption, so the caption wraps at full width like the help text above it instead of beside a floating link; Change in Settings… stays a link in the accent colour (the caption's grey no longer dulls it), after the caption when it fits and on the next line when it does not; rows changed for this run keep the title row's ↺
- Inspector default hints are on by default as "When different": with the inspectorDefaultCaptions preference unset, options whose value is not your default (set by the preset or changed for this run) say so, with Use Default where the preset sets something else; Settings → Defaults gains "Show default hints in the inspector: Off / When different / Always" so the choice no longer needs defaults write; docs/presets.md describes the inspector hints, with a TODO(screenshots) note for the inspector shot

## 2026.11.28.2 — 2026-11-28

- Build: no linker warnings for the x86_64 CLI (a nasm wrapper stamps mozjpeg, dav1d and libaom assembly with the macOS deployment target; meson's cross file now lives under target/ so reconfigures keep working); cargo deny no longer warns about license allowances only optional features use; fix a Swift capture warning in the job runner

## 2026.11.28.1 — 2026-11-28

- Conversions to a larger format: a "Keep results: If smaller, or converted" setting (now in the inspector's Common section; --replace-if smaller-or-converted) keeps files that change format whatever their size; after a run that skipped larger conversions a bar offers Convert Anyway; skipped files are offered again when the settings change instead of needing the list cleared; a PNG that could not get a colour palette says why

## 2026.11.25.1 — 2026-11-25

- Docs site: contents sidebar, real screenshots, macOS/CLI pills, star nudge and a format comparison page
- Format comparison: a zoomable split viewer, a Quality 25 breakdown strip, and PNG for every photo
- Format comparison: true lossless results, a size-against-quality chart, wider text and an easier divider
- Docs: JPEG XL now shows in Chrome, Firefox and Opera; link caniuse for current support
- Skip JPEG conversions at lossless quality instead of writing a lossy JPEG
- Docs: say what Safari's partial JPEG XL support leaves out
- JPEG: skip only when lossless was asked for; a plain --format jpeg converts at quality 85 again
- Plan: name the re-encode when a lossless JPEG has to be resized or converted to sRGB
- Docs: say JPEG is encoded with jpegli by default, what it improves on mozjpeg, and which encoder the comparison used
- Docs: tighten the jpegli wording (images not photos, compare at a score, the measured gap)
- Docs home: stop the compare viewer's .tag style floating the tagline over the header; add a jpegli-vs-mozjpeg card
- Docs: Open Graph and Twitter card tags with a 1200x630 social card, so links unfurl with an image in Slack, Mastodon and the like
- Docs home: a Free and open source badge in the hero and a short section on what that means
- Docs home: the requirements line names both the Mac app and the macOS/Linux command line
- Docs home: drop the hero badge; say Free and open source in the requirements line instead, linking to that section
- Docs: say plainly what built-in presets do to originals; a home-page section on making your own presets
- Finder menu: offer to turn it on at first launch, a Turn On button and pluginkit-based status in Settings → Finder, a warning listing other app copies, and docs for each way to enable it
- Install Command Line Tool: say where imgcompress is already installed (Homebrew, /usr/local/bin, ~/.local/bin) instead of failing; ask for an administrator password when /usr/local/bin is not writable
- Install Command Line Tool: show each install's path in monospace with its version and source in plain words, and the get-started command on its own line
- Before / After: open at once from the Undo copy and the result on disk, zoom to 1×–8× with a navigator map, Slider / Side by Side / Difference views, and a SSIMULACRA2 similarity score in plain words; new `imgcompress score`; row Undo and Reveal buttons no longer take keyboard focus, so Space can never press them
- Compress again from the original: adding a result again (drop, Add Files, Open With, Finder menu) or choosing Compress Again from Original puts the original back from its Undo copy first and compresses that with the current settings, including renamed results (photo.avif maps back to photo.png); a quiet, dismissible bar offers it when settings change; a refused restore compresses nothing and says why; docs for the app and the CLI
- Compress again: a refused restore is shown as a notice that survives the next run; the bar sits below the list content (not over the last row), slides in, and comes back after the next run; a Finder hand-off with nothing left to run gives the window its settings back
- Screenshot thumbnail drops: drag the floating screenshot thumbnail onto the window or Dock icon and it is moved out of macOS's temporary folder into the screenshot location (com.apple.screencapture location, else Desktop; " 2" if the name is taken), then compressed; window drops now read file URLs straight off the pasteboard, because SwiftUI's drop handling failed on drags that also carry a file promise
- Release: use local copies of the App Store Connect key and the repository signing key when ASC_KEY_PATH and REPO_KEY_FILE are set (from the gitignored release.local.env), so a release can run without a 1Password prompt
- Docs: retake the Before / After screenshot with the new comparison sheet (Slider at 2× with the navigator and the similarity verdict) and add a screenshot of the settings-changed Compress Again bar to the Undo page

## 2026.11.23.1 — 2026-11-23

- Show the release version in imgcompress --version, and fix build warnings
- Give the app its real version number, so Sparkle stops offering the installed release
- Draft the release summary with claude -p directly instead of the cldp shell alias
- Ask for 1Password approval at the start of a release, and retry timed-out prompts

## 2026.11.22.1 — 2026-11-22

- First release: the native Mac app with its Finder extension, the `imgcompress` command line tool for macOS and Linux, and Homebrew, apt and dnf packages.


