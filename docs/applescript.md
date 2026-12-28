---
title: AppleScript
description: "Script the ImageCompress Mac app: queue images, choose settings, compress them and read the results."
permalink: /applescript/
---

# AppleScript

<p class="applies">Applies to {% include pills.html on="mac" %}</p>

<p class="lead">Scripts can queue images, choose how to compress them, run, and read the results. They drive the same window you see.</p>

To compress from a shell script, on macOS or Linux, you can also use the [command line]({{ site.baseurl }}/cli/),
which needs no window.

## A first script

Paste this into Script Editor and run it:

```applescript
tell application "ImageCompress"
    clear queue
    set preset to "webp-smaller"
    set destination to "alongside"
    set originals to "keep" -- otherwise they may go to the Trash
    add images (choose file with multiple selections allowed)
    with timeout of 3600 seconds
        set summary to process images
    end timeout
    get {processed, skipped, failed} of summary
end tell
```

- The first time an app such as Script Editor or Terminal controls ImageCompress, macOS asks you to allow it.
- By default on macOS, an original moves to the Trash once a smaller result replaces it, even when the result is
  written alongside or to another folder. Set `originals` to `keep` to leave it where it is. See
  [what happens to originals]({{ site.baseurl }}/undo/#what-happens-to-originals).
- AppleScript stops waiting for a reply after two minutes. Put `process images` inside `with timeout` for large batches.
- To see the dictionary, choose **File → Open Dictionary** in Script Editor and pick ImageCompress.

## Commands

| Command | What it does | Result |
| --- | --- | --- |
| `add images` *files* | Queue files or folders: files, aliases or POSIX paths, one or a list. Nothing is compressed yet. | How many rows were added |
| `add images` *files* `processing true` | Queue them and start at once, without waiting. During a run, they are processed after it. | How many rows were added |
| `process images` | Compress the waiting images and return when the run has finished. | A [run result](#run-results) |
| `process images waiting false` | Start and return at once. | A run result of all zeros |
| `stop processing` | Stop the run in progress. Images already being compressed finish; the rest stay `waiting`. A folder processed only in part is marked `skipped`. | |
| `clear queue` | Remove every image from the list. | |
| `reset options` | Drop your changes to `destination`, `suffix`, `originals` and other inspector options. See [Properties](#properties). | |
| `revert compression` | Put back the originals of the compressed images in the list. | How many were restored |
| `open` *files* | The same as dropping the files on the Dock icon. See [below](#adding-an-image-again). | |

`add images` checks every path first. If one does not exist, nothing is added. Use full paths; `~` is expanded.

`revert compression` uses the app's [undo copies]({{ site.baseurl }}/undo/), which are kept for 24 hours. With
**Keep undo copies of replaced originals** turned off in Settings, there is nothing to restore and it returns 0. It
only restores images that are still in the list.

### Adding an image again

An image that is waiting or being compressed is not queued twice. One that is already done, skipped or failed goes
back to waiting:

- `add images` queues the file as it is now, without putting the original back. It does not count in the result, because no row was added. If the original was moved or deleted, this fails with
  "No such file".
- `open` first puts the original back, if there is an undo copy, so the original is compressed again. It also starts at
  once, unless you turned off **Start compressing as soon as files are added** in Settings.

A folder that is already in the list is left as it is. Use `clear queue` first to add it again.

## Properties

These are properties of the application. Reading one gives the value the next run would use, including
[your defaults]({{ site.baseurl }}/presets/#your-defaults).

| Property | Values |
| --- | --- |
| `preset` | A preset's name, or `""` for none. You can set it with a name or an id, such as `"webp-smaller"`; reading it gives the name, such as "WebP · Smaller". |
| `preset names` | A list of every preset's name. Read only. |
| `output format` | `keep`, `jxl`, `avif`, `heic`, `webp`, `jpeg` or `png`. |
| `quality` | `lossless`, `visually lossless` or `smaller`. Reads `custom` when the settings match none of them. |
| `destination` | `in place`, `alongside`, or the POSIX path of a folder that exists. |
| `suffix` | Added to the names of files written alongside. It cannot contain `/`. |
| `originals` | `keep`, `trash` or `delete`. See [Undo and safety]({{ site.baseurl }}/undo/#what-happens-to-originals). |
| `busy` | `true` while a run is in progress. Read only. |
| `last error` | The window's last error message, or `""`. Read only. |

```applescript
tell application "ImageCompress"
    set preset to "keep-smaller" -- first: this drops other changes
    set output format to "avif"
    set quality to "visually lossless"
    set destination to POSIX path of (choose folder)
    set suffix to "-small"
    set originals to "keep"
    get {preset, output format, quality, destination, suffix, originals}
end tell
```

- **Set `preset` first.** Setting it to a preset drops your other changes, even if that preset was already in use.
  `set preset to ""` does nothing when no preset is in use.
- **Format and quality** work like the toolbar controls, and also accept their labels, such as "JPEG XL" or
  "Visually lossless". They offer what the toolbar offers: the presets with
  [**Format and Quality controls**]({{ site.baseurl }}/presets/#where-presets-appear) turned on.
- **`reset options` keeps the toolbar choice**, including an `output format` or `quality` that you set. To go back to a
  preset as saved, set `preset` again.
- Settings cannot be changed during a run.

For preset ids, run `imgcompress presets list` if you have the
[command line tool]({{ site.baseurl }}/getting-started/).

## Queued images

Each row in the list is a `queued image`. A folder you add has a row of its own, and the images in it get rows as
they are processed. All properties are read only.

| Property | Value |
| --- | --- |
| `id` | Identifies the row. Adding a finished image again gives it a new one. |
| `name` | The file name. |
| `file path` | The path of the input file. |
| `status` | `waiting`, `running`, `done`, `skipped` or `failed`. |
| `status message` | Why it was skipped or failed, or the current step while running. |
| `original size` | Bytes; 0 until compressed. |
| `new size` | Bytes; 0 until compressed. |
| `output path` | Where the result is; `""` until compressed. |

```applescript
tell application "ImageCompress"
    get count of queued images
    get {name, status, status message} of every queued image
    get output path of every queued image whose status is "done"
end tell
```

### Run results

`process images` returns a record with `processed`, `skipped` and `failed` (numbers of images), and `original size`
and `new size` (bytes, for the processed images). Folder rows are not counted. If a run was already going when you
called it, images that had started by then are not counted either.

A file that fails does not make the command fail: check `failed`.

## Errors and confirmations

The app still asks before it deletes originals. It also asks before trashing them if you turned on
**Ask before moving originals to the Trash**, or if some files are on a volume that has no Trash. If you choose Cancel,
`process images` fails with error number -128. With `add images ... processing true`, the images stay waiting and
there is no error.

```applescript
tell application "ImageCompress"
    try
        with timeout of 3600 seconds
            set summary to process images
        end timeout
    on error errorText number errorNumber
        if errorNumber is -128 then return "Cancelled"
        display alert "Compression failed" message errorText
        return
    end try
    if failed of summary > 0 then
        get {name, status message} of every queued image whose status is "failed"
    end if
end tell
```

| Message | Cause |
| --- | --- |
| Cancelled. (number -128) | You chose Cancel when `process images` asked about originals. |
| ImageCompress is busy. Wait for the run to finish or use stop processing. | A setting was changed during a run. |
| ImageCompress is busy. | `clear queue`, `reset options` or `revert compression` during a run. |
| add images needs files or POSIX paths. | Nothing usable was given to `add images`. |
| No such file: *path* | `add images` was given a path that does not exist. |
| There is no preset named “*name*”. | `preset` got an unknown name or id. |
| Unknown format “*value*”. Use one of: ... | `output format` got a value the toolbar does not offer. |
| Unknown quality “*value*”. Use one of: ... | `quality` got a value the toolbar does not offer. |
| The destination must be “in place”, “alongside” or the POSIX path of an existing folder. | `destination` got anything else. |
| A suffix cannot contain “/”. | `suffix` contains `/`. |
| Originals must be keep, trash or delete. | `originals` got another value. |
| Could not undo *name*: *reason* | `revert compression` could not restore an image, for example because it changed since. Several failures are joined with `;`. |
| Some originals could not be restored. | `revert compression` restored fewer images than it tried, with no other error to report. |

## More examples

Compress the files selected in the Finder:

```applescript
tell application "Finder" to set chosen to selection as alias list
if chosen is {} then return
tell application "ImageCompress"
    add images chosen processing true
end tell
```

Compress a folder into another folder, and report the space saved:

```applescript
set inFolder to POSIX path of (choose folder with prompt "Images to compress")
set outFolder to POSIX path of (choose folder with prompt "Save results in")

tell application "ImageCompress"
    clear queue
    set preset to "jxl-visually-lossless"
    set destination to outFolder
    set originals to "keep"
    add images inFolder
    with timeout of 3600 seconds
        set summary to process images
    end timeout
    set savedBytes to (original size of summary) - (new size of summary)
    return "Compressed " & (processed of summary) & " images, saving " & (savedBytes div 1000) & " KB"
end tell
```
