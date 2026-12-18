---
title: Presets
description: The 21 built-in presets, where presets appear (toolbar, Presets menu, Finder menu), and how to edit, share and script preset files.
permalink: /presets/
---

# Presets

<p class="applies">Applies to {% include pills.html on="both" %}</p>

<p class="lead">A preset is a saved set of options; the app, the Finder menu and the command line all use the same ones.</p>

## Built-in presets

{% comment %}TODO(screenshots): retake settings-presets in the screenshot pass: the list now shows where each preset appears (toolbar, Presets menu and Finder icons) instead of stars, the editor has a "Show In" section, and each option says "Your default: ... Change in Settings…" / "This preset sets this ... Use Default".{% endcomment %}
{% include shot.html src="settings-presets" w=820 h=592 alt="Settings, Presets pane: a list of presets with icons for where each appears, and the selected preset's options" caption="Settings → Presets. The icons on each row show where it appears; Show In changes that." %}

There are 21 built-in presets: every output format (Preserve, JPEG XL, AVIF, HEIC, WebP, JPEG, PNG) at every
quality (Lossless, Visually lossless, Smaller). Their names look like "JPEG XL · Smaller" and their ids like
`jxl-smaller`. See [Formats and quality]({{ site.baseurl }}/formats/) for what they do.

The built-in presets set only the format and the quality. Everything else, such as what happens to originals and where
results go, comes from [your defaults](#your-defaults). Out of the box, a result is kept only when it is smaller, it is
written in place, and the original it replaces:

- **on macOS** goes to the Trash (a converted `photo.jpg` next to its new `photo.jxl`, or a same-format file that the
  smaller result replaces). Put Back in the Finder restores it, and the app also keeps an [undo copy]({{ site.baseurl }}/undo/) for 24 hours.
- **on Linux** stays put when the format changes (`photo.jxl` is written next to `photo.jpg`); a same-format result
  overwrites the file. Add `--backup-dir` to keep copies.

To change this for every preset at once, change your default. To change it for one preset, set it in that preset.

## Where presets appear
{: .mac}

Every preset appears in one of two places in the main window, and can also be in the Finder menu:

| Where | Which presets | Change it in Settings → Presets → Show In |
|---|---|---|
| The toolbar's **Format** and **Quality** controls | Presets with a format and a quality, with **Format and Quality controls** on. All 21 built-ins start here. | **Format and Quality controls** |
| The toolbar's **Presets** menu and the **Process** menu (⌃⌘1–9) | Every other preset: your own, copies, and any built-in you turned off above | (turn the one above off) |
| The **Finder** menu | Presets with **Finder menu** on. Out of the box: Preserve · Lossless, Preserve · Smaller and JPEG XL · Visually lossless | **Finder menu** |

So picking JPEG XL and Smaller in the toolbar runs the "JPEG XL · Smaller" preset. In the preset list, an icon at the
end of each row shows where it appears. The Format menu's **Choose Which Appear…** opens that list.

You can also make your own presets. In the main window, change options in the inspector and choose
**Save as Preset…**, or use the Presets menu in the toolbar. Manage them in Settings → Presets.

## Your defaults

A preset stores only the options it sets. Every option it leaves out comes from your defaults, and those fall back to the
built-in ones. So to say "move replaced originals to the Trash" (or "keep them", or "save results in a folder") for all
presets at once, set it once as a default instead of making a new set of presets.

{% comment %}TODO(screenshots): new shot "settings-defaults" of Settings → Defaults (light and dark), showing the
Originals row with "Not used by preset ..., which sets this itself" under it. Add it here with include shot.html.{% endcomment %}

The order, from bottom to top:

1. Built-in defaults (originals: Trash on macOS, Keep on Linux).
2. Your defaults: `defaults.json` beside the Presets folder.
3. The preset.
4. Changes for one run: the inspector in the app, or `--options-file` and flags on the command line.

{: .mac}
In the app, edit your defaults in **Settings → Defaults**. Under each option it lists the presets that set that option
themselves, which your default does not reach. Per-format defaults (JPEG, PNG, ...) are under **Format Defaults**.
In the preset editor (Settings → Presets) every option says where its value comes from:

- *Your default: Move to Trash. Change in Settings…* means the preset follows your default. The link opens the pane
  where that default is set. Pop-up menus have a **Use Default** item at the top for the same thing.
- *This preset sets this. Your default: Keep. Use Default* means the preset overrides it. **Use Default** removes the
  option from the preset, so it follows your default again.

In the main window's inspector, an option whose value is not your default says so. *Preset “Web” sets this. Your
default: Keep. Use Default* means the preset chose something else; **Use Default** uses your default for this run.
*Changed for this run. Otherwise: ...* means you changed it in the inspector; ↺ puts it back. To see these hints on
every option (*Your default: ... Change in Settings…* where nothing changes it), or on none, choose **Always** or
**Off** for **Show default hints in the inspector** at the bottom of Settings → Defaults.

{% comment %}TODO(screenshots): retake "options-inspector" so it shows a "Your default" hint under an option the
preset changes.{% endcomment %}

Your defaults are shared: the Finder menu and the `imgcompress` command use the same file. Presets you made earlier
keep any option they set, even one equal to the default at the time, so changing a default never changes what such a
preset explicitly chose. Use **Use Default** on those options if you want them to follow your default.

{: .cli}
On the command line:

```bash
imgcompress defaults set --originals trash   # any option flags
imgcompress defaults show                    # what you set; --all for every option
imgcompress defaults unset originals         # back to the built-in default
imgcompress defaults reset                   # remove all of them
imgcompress defaults path                    # print the file
imgcompress run --no-defaults ...            # ignore them for one run
```

`defaults.json` is a plain options object, like an `--options-file`:

```json
{
  "originals": "trash",
  "metadata": "exif-no-gps"
}
```

## Show in Finder menu
{: .mac}

A preset marked **Show in Finder menu** appears in the Finder right-click submenu
(see [Get started]({{ site.baseurl }}/getting-started/)). The built-in ones marked this way are:

- Preserve · Lossless (`keep-lossless`)
- Preserve · Smaller (`keep-smaller`)
- JPEG XL · Visually lossless (`jxl-visually-lossless`)

Turn the setting on or off per preset in Settings → Presets.

## The Presets folder

Every preset is one JSON file. The file name, without `.json`, is the preset's id.

| System | Folder |
| --- | --- |
| macOS | `~/Library/Group Containers/3D9SMH4RWM.com.nickvance.imagecompress/Presets` |
| Linux | `$XDG_CONFIG_HOME/imgcompress/Presets`, usually `~/.config/imgcompress/Presets` |

Set the `IMGCOMPRESS_CONFIG` environment variable to a folder to use that folder instead. The Presets folder is
then inside it.

The app creates the folder when it starts. Until the folder exists, the built-in presets are used.
In Settings → Presets, **Show Preset File in Finder** takes you to a file. On the command line, `imgcompress presets path`
prints the folder.

## Edit and share preset files

You can edit the files in any text editor and copy them to another Mac. A file only needs the options that
differ from your defaults. Here is a complete preset:

```json
{
  "name": "Web photos",
  "show_in_finder": true,
  "options": {
    "format": "webp",
    "target-quality": 75,
    "max-dimension": 2000,
    "metadata": "none"
  }
}
```

Save it as `web-photos.json` in the Presets folder. Its id is then `web-photos`.

- `name` is what the app shows. If it is missing, the file name is used.
- `show_in_finder` puts the preset in the Finder menu.
- `options` uses the same names as the command line flags (without `--`). Run `imgcompress options schema` to see them all.
  A name that is not an option is an error, and that file is skipped.
- A value of `null` switches an option off, for example `"jpeg-quality": null` means lossless JPEG
  (a repack of JPEG files; other images converted to JPEG at lossless are skipped).

Files that cannot be read are skipped, so one typo never breaks the rest. Two presets cannot share a name.
Presets made by the app also have a `toolbar` entry (format, quality, and `favorite`, which is the **Format and Quality controls** switch). The app uses it; you can leave it out of files you write by hand.

Here is a built-in preset as `imgcompress presets export keep-smaller` prints it:

```json
{
  "name": "Preserve · Smaller",
  "show_in_finder": true,
  "options": {
    "format": "keep",
    "png-quantize": [70, 90],
    "target-quality": 70
  },
  "toolbar": {
    "favorite": true,
    "format": "keep",
    "quality": "smaller"
  }
}
```

## Presets on the command line
{: .cli}

```bash
imgcompress presets list                     # ids and names; [finder] marks the Finder menu
imgcompress presets show keep-smaller        # all options, expanded over your defaults; "sets" lists the preset's own
imgcompress presets export keep-smaller > my.json   # one shareable file
imgcompress presets export > all.json        # every preset as one bundle
imgcompress presets import my.json           # copy a file or bundle into the Presets folder
imgcompress presets delete web-photos
imgcompress presets reset                    # restore the built-ins, keep your own
imgcompress presets reset --all              # also remove your own presets
imgcompress presets path                     # print the Presets folder
```

Use a preset when compressing:

```bash
imgcompress run --preset keep-smaller ~/Pictures
imgcompress run --preset ./my.json photo.png      # a preset file, anywhere
```

`--preset` takes an id, a name, or the path of a preset file. Flags you add after it win over the preset, and the
preset wins over your defaults. To save the options of a run as a preset, add `--save-preset "My preset"`. It
stores the preset you started from plus your options file and flags, not your defaults. With no paths it only saves the preset. With paths it saves and then compresses:

```bash
imgcompress run --format avif --quality 60 --save-preset "Small AVIF" photo.png
```

The older preset ids `lossless`, `lossy`, `jpg`, `png`, `heic`, `avif` and `jxl` still work in scripts; they point to the
matching built-in presets.

See the [command line reference]({{ site.baseurl }}/cli/) for every option.
