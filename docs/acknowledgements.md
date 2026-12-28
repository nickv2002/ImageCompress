---
title: Acknowledgements
description: Licenses, the third-party software ImageCompress is built on, where to get the source code, and thanks.
permalink: /acknowledgements/
---

# Acknowledgements

<p class="lead">ImageCompress is free software, built on the work of many open source projects.</p>

## License

The ImageCompress app and the `imgcompress` command are licensed under the
**GNU General Public License, version 3 or (at your option) any later version** (GPL-3.0-or-later).
They link GPL-licensed libraries (libimagequant and jpegxl-rs), so the whole program is GPL.
The bundled gifsicle (GPL-2.0-only) runs as a separate program and is not linked.

The source code written for this project, in the [repository](https://github.com/nickv2002/ImageCompress), is
released under the permissive MIT license. Vendored third-party code keeps its own license.

## Get the source

The complete Corresponding Source of every release is attached to that release on GitHub as
`imgcompress-<version>-sources.tar.gz`. It includes the vendored Rust crates, the vendored jpegli source and the build
scripts. The source of the bundled gifsicle is attached as `gifsicle-<version>-src.tar.gz`.

Download them from the [releases page](https://github.com/nickv2002/ImageCompress/releases).

## Read the license notices

- In the app: Settings → Tools → **Licenses…**
- On the command line: `imgcompress licenses`
- In the folder named `Licenses` inside the app and in every command line download. It also has the full list of
  software the program uses (`THIRD_PARTY_LICENSES.html`).

## Required credits

This software is based in part on the work of the Independent JPEG Group.

ImageCompress is built on these projects, among others:

- **Independent JPEG Group, mozjpeg**: JPEG encoding (IJG, BSD-3-Clause and zlib licenses).
- **libaom, libavif, dav1d, libyuv**: AVIF (BSD-2-Clause or BSD-3-Clause, with the Alliance for Open Media Patent License 1.0).
- **libjxl, jpegli, libwebp**: JPEG XL, better JPEG encoding and WebP (BSD-3-Clause, with Google's Additional IP Rights Grant for patents).
- **libimagequant** (GPL-3.0-or-later, by Kornel Lesiński and others) and **jpegxl-rs** (GPL-3.0-or-later).
- **[butteraugli](https://github.com/imazen/butteraugli)** (BSD-3-Clause) and **[fast-ssim2](https://github.com/imazen/fast-ssim2)** (BSD-2-Clause, BSD-3-Clause and MIT), by Imazen: measuring how close a result looks to the original. The first is a Rust port of Butteraugli from Google's libjxl.
- **zopfli, libdeflater, oxipng** and other Rust crates: see `THIRD_PARTY_LICENSES.html`.
- **oxvg**, **resvg**, **usvg** and **tiny-skia**: SVG optimising and checking (MIT, Apache-2.0 or BSD-3-Clause).
  oxvg uses lightningcss, cssparser and selectors, which are MPL-2.0.
- **gifsicle**: GIF optimising (GPL-2.0-only), bundled as a separate program.
- **Sparkle**: the Mac app updater (MIT, with BSD-2-Clause, MIT and zlib parts).
- **musl libc, LLVM libunwind and the Rust standard library**: in the static Linux builds.
- On macOS, HEIC uses Apple's ImageIO. On Linux it uses your distribution's libheif tools, if installed; they are
  not part of ImageCompress ([HEIC on Linux]({{ site.baseurl }}/heic-linux/)).

## Sample photos

The photos in the screenshots and on the [Format comparison]({{ site.baseurl }}/compare/) page come from Wikimedia Commons.
All are CC0, so they are free to use. The copies here are resized. Thanks to their photographers:

- **Landscape of Granada Province, Andalusia, Spain** by Jebulon, CC0 1.0. [Source](https://commons.wikimedia.org/wiki/File:Landscape_of_Granada_Province,_Andalusia,_Spain.jpg)
- **Portrait of a Carpathian Lynx** by Wilfredor, CC0 1.0. [Source](https://commons.wikimedia.org/wiki/File:Portrait_of_a_Carpathian_Lynx.jpg)
- **Courtyard Zappeion Athens, Greece** by Jebulon, CC0 1.0. [Source](https://commons.wikimedia.org/wiki/File:Courtyard_Zappeion_Athens,_Greece.jpg)
- **Colorful Bell Peppers** by Gabriel Ghnassia, CC0 1.0. [Source](https://commons.wikimedia.org/wiki/File:Colorful_Bell_Peppers_(Unsplash).jpg)
- **Colorful lollipops at a Rio de Janeiro market, Brazil** by Wilfredor, CC0 1.0. [Source](https://commons.wikimedia.org/wiki/File:Colorful_lollipops_at_a_Rio_de_Janeiro_market,_Brazil.jpg)

## Patents

AV1 (libaom, dav1d), WebP and JPEG XL come with their royalty-free patent grants, which are included with the notices.
ImageCompress contains no HEVC (H.265) code. On macOS HEIC goes through Apple's ImageIO; on Linux through the
distribution's libheif tools, when installed, which may require HEVC patent licenses in some countries. This project
grants no patent license.
