---
title: HEIC on Linux
description: How the Linux imgcompress reads and writes HEIC with your distribution's libheif tools, and how to install them.
permalink: /heic-linux/
---

# HEIC on Linux

<p class="applies">Applies to {% include pills.html on="cli" %}</p>

<p class="lead">On Linux, imgcompress reads and writes HEIC with libheif's command-line tools from your distribution. Install them once and HEIC works.</p>

On macOS this page does not apply. The app and the command there use Apple's ImageIO for HEIC, which is part
of macOS.

## Why the tools come from your distribution

HEIC images are coded with HEVC (H.265), and HEVC is covered by patents in some countries. The Linux
`imgcompress` contains no HEVC code. When it meets a HEIC file, or you ask for `--format heic`, it runs libheif's
`heif-enc` and `heif-dec` (called `heif-convert` in older libheif), the same way it runs gifsicle for GIFs. Your
distribution's libheif does the HEVC work with its x265 plugin (to write) and its libde265 plugin (to read).

Whether you need a patent licence depends on where you live and what you do. This page is not legal advice.

## Install the tools

Pick your distribution. Each command was checked in a fresh container of that release.

| Distribution | Command |
| --- | --- |
| Ubuntu 24.04, 26.04 | `sudo apt install libheif-examples libheif-plugin-x265 libheif-plugin-libde265` |
| Debian 13 (trixie) | `sudo apt install libheif-examples` (the x265 and libde265 plugins come with it) |
| Debian 12 (bookworm) | `sudo apt install libheif-examples` (x265 and libde265 are built into libheif there) |
| Fedora | Turn on [RPM Fusion](https://rpmfusion.org/Configuration) (free), then `sudo dnf install libheif-tools libheif-freeworld` |
| Arch Linux | `sudo pacman -S libheif libpng libjpeg-turbo libtiff` |
| Alpine | `sudo apk add libheif-tools libheif-x265` |

On Ubuntu, `libheif-examples` alone is not enough: it brings the AV1 plugins but not the HEVC ones.

**Fedora:** Fedora's own `libheif` has no HEVC plugins, so without RPM Fusion the tools can neither read nor
write HEIC. `libheif-freeworld` from RPM Fusion adds them (x265 and libde265).

**Arch Linux:** `heif-enc` and `heif-dec` need libpng, libjpeg-turbo and libtiff, which `libheif` lists only as
optional. Without them the tools do not start.

On other distributions, install libheif's tools (`heif-enc`, `heif-dec` or `heif-convert`, and `heif-info`) and
its x265 and libde265 plugins. imgcompress looks for the tools next to itself, then in `/usr/local/bin` and
`/usr/bin`, then on your `PATH`.

## Check that it works

```bash
imgcompress tools
```

The `heic` line shows the libheif version, the HEVC encoder and where `heif-enc` is:

```text
heic        libheif 1.21.2 (x265)    /usr/bin/heif-enc
```

You can check the tools themselves too: `heif-enc --list-encoders` should list an encoder under
"HEIC encoders", and `heif-dec --list-decoders` (or `heif-convert --list-decoders`) a decoder under
"HEIC decoders". HEIC is optional, so `imgcompress tools --check` does not fail when it is missing.

## When something is missing

What `imgcompress tools` shows, and what happens to a run:

| Situation | `imgcompress tools` | HEIC files in a run | `--format heic` |
| --- | --- | --- | --- |
| Tools not installed | `missing` | skipped | error, exit code 3 |
| No HEVC encoder (x265 plugin) | `(read only)` | skipped when kept as HEIC; can be converted to other formats | error, exit code 3 |
| No HEVC decoder (libde265 plugin) | `no HEVC decoder` | skipped | error, exit code 3 |
| Tools installed but do not start | `(not working)` | skipped | error, exit code 3 |

Every message says which part is missing and links to this page. For example, on Ubuntu with only
`libheif-examples` installed:

```text
error: Writing HEIC needs HEVC support from libheif: libheif has no HEVC encoder (the x265 plugin), and libheif
has no HEVC decoder (the libde265 plugin); see https://nickv2002.github.io/ImageCompress/heic-linux/
```

A skipped HEIC file shows the same reason after `skipped`. Writing HEIC needs the decoder as well as the
encoder, because every result is decoded and checked before the original is replaced.

`--format heic` stops before any file is touched, with exit code 3. `--dry-run` prints its plan and then
stops with the same error. A run without `--format heic` still compresses every other file and skips only the
HEIC ones. `imgcompress preview` on a HEIC file, or with `--format heic`, stops with the same error.

## Quality and bit depth

`--heic-quality` (1 to 100, default 50) is passed straight to `heif-enc -q`. `--heic-depth 10` writes 10-bit
HEVC (Main 10). On macOS the same numbers are mapped onto ImageIO's quality scale, so sizes and quality there are
similar but not identical.

## What is the same as on macOS, and what is not

- HEIC image sequences and files with several images are skipped, never cut down to their first image.
- Metadata follows `--metadata`: the colour profile, EXIF and XMP are written into the HEIC, with GPS removed by
  `exif-no-gps`. When a HEIC file is the source, its EXIF and XMP are not carried over (the same as on macOS).
- Rotation stored in a HEIC file is applied when it is read, so converted images come out upright.
- Each `heif-enc` runs x265 with its own threads, so a run with several jobs can use more CPU than `--jobs`
  suggests.
