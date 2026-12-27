---
title: Two JPEG encoders
description: ImageCompress tries both jpegli and MozJPEG on your picture, measures the results with SSIMULACRA2 and Butteraugli, and keeps the better one.
permalink: /jpeg-encoders/
---
{%- assign enc = site.data.jpeg_encoders -%}

# Two JPEG encoders, one winner

<p class="applies">Applies to {% include pills.html on="both" %}</p>

<p class="lead">Google and Mozilla each built an excellent JPEG encoder. ImageCompress puts both to work on your picture, measures the results and keeps the better one. You don't have to choose.</p>

## How it picks

Every picture gets its own contest:

1. Each [encoder](#the-two-encoders) finds its smallest file that reaches your quality target.
2. Both files are compared with the original using two measures of how different images look: [SSIMULACRA2]({{ site.baseurl }}/formats/#how-visually-lossless-and-smaller-work) and [Butteraugli](https://github.com/imazen/butteraugli).
3. The best balance of size and closeness wins. Both measures count equally, and a closer picture never wins if its file is over 10% larger.

This happens at Visually lossless, Smaller and any other target score. At a fixed quality number, jpegli is used.

### See the contest for yourself

In the app, select a finished JPEG and press Space. You get both encoders' numbers, and you can compare either picture with the original or the two with each other, down to single pixels.

{% include shot.html src="compare-encoders" w=1200 h=860 alt="The comparison sheet at 2× zoom on a lynx photo with jpegli on the left and MozJPEG on the right. Above it are both encoders' sizes and scores, with a green tick on jpegli, the one that was kept." caption="jpegli on the left, MozJPEG on the right. MozJPEG's file was smaller, but jpegli's was closer to the original by both measures, so jpegli won." %}

On the command line, `imgcompress run --verbose` prints both results and `--json` includes them. To measure any two files, run [`imgcompress score`]({{ site.baseurl }}/cli/#commands).

## Why try both?

Because the best encoder depends on the picture. We ran {{ enc.images }} images through both, and each encoder won some at every setting:

| Setting | jpegli kept | MozJPEG kept | Saves over always jpegli | Saves over always MozJPEG |
| --- | --- | --- | --- | --- |
| Visually lossless | 127 | 26 | under 1% | 11% |
| Smaller | 103 | 50 | 2% | 5% |
| Heavy compression (score 50) | 49 | 104 | 3% | 2% |

<p class="chart-note">Average saving in file size at equal quality, counting both measures.</p>

jpegli is better at high quality, MozJPEG at heavy compression. Where they cross depends on the picture:

<div class="chart enc-chart" data-chart="kinds"></div>
<p class="chart-note">Average over each kind of image, by SSIMULACRA2. Click a kind to show or hide its line.</p>

Up to 2.5 megapixels, trying both takes three to four times as long as jpegli alone. For bigger images the contest runs on sample tiles taken at full resolution, and only the winner encodes the whole picture. That costs much less: a 48-megapixel photo took 13 seconds instead of 11.

If speed matters more, choose one encoder in the JPEG options, or with [`--jpeg-encoder`]({{ site.baseurl }}/cli/#run-options).

## The two encoders

Both write ordinary JPEGs that open everywhere.

- **[jpegli](https://github.com/google/jpegli)** is from Google (2024) and uses ideas from JPEG XL. It drops more detail in busy areas and less in smooth ones.
- **[MozJPEG](https://github.com/mozilla/mozjpeg)** is from Mozilla (2014). It tries many ways of rounding each block and keeps the best trade of size for quality.

If the picture does not have to be a JPEG, a newer format usually saves far more: see the [Format comparison]({{ site.baseurl }}/compare/).

## The details

<details class="numbers">
<summary>Why two measures?</summary>
<p>They don't always agree. Butteraugli puts jpegli further ahead at high quality, and level with MozJPEG at heavy compression. jpegli comes from the people behind Butteraugli, so neither measure decides alone. For Butteraugli, 0 is identical and lower is better.</p>
<div class="chart enc-chart" data-chart="butteraugli"></div>
</details>

<details class="numbers">
<summary>Every image as a dot</summary>
<p>The upright line in each row marks the middle image.</p>
<div class="chart enc-chart" data-chart="dots"></div>
</details>

<details class="numbers">
<summary>Why quality numbers can't be compared</summary>
<p>Quality 25 in one encoder is not Quality 25 in the other. That is why ImageCompress aims for a score.</p>
<div class="chart enc-chart" data-chart="quality"></div>
</details>

### Colour size rules

A JPEG can store colour at full size (4:4:4) or half size (4:2:0). Half size saves space at lower qualities but softens small coloured text. On Automatic:

| Setting | Colour |
| --- | --- |
| Visually lossless, or a target score from 80 | Both are tried and the smaller file is kept |
| Smaller, or a target score below 80 | Half size, or full size if that is smaller for pictures where half size struggles |
| Fixed quality | Full size from quality 75 with jpegli and 90 with MozJPEG, half size below |

To always keep full colour, use 4:4:4 (`--jpeg-subsampling 444`).

<details class="numbers">
<summary>Half-size against full-size colour</summary>
<div class="chart enc-chart" data-chart="chroma"></div>
</details>

### How we tested

Each image was cropped to at most 1024×1024 pixels and encoded at twelve qualities with each encoder. The charts compare file sizes at the same score. MozJPEG uses quantization table 2, which made files 2 to 8% smaller than its default on images we had not tuned on. No one judged the results by eye, and most groups have only 12 to 25 images, so differences of a few percent there mean little.

The [test program]({{ site.repo }}/blob/main/crates/compress-core/examples/jpeg_ab.rs) and [report script]({{ site.repo }}/blob/main/scripts/jpeg_encoder_report.py) are in the source repository.

### All the images

All are free to use under the licence shown, and each name links to its source. Most were collected by the [QOI benchmark suite](https://qoiformat.org/benchmark/); the objects on white are Evan Amos's product photos. Games and web pages shown belong to their owners.

The numbers are jpegli's file size compared with MozJPEG's at the same SSIMULACRA2 score. Below zero is better for jpegli, above zero for MozJPEG. A dash means one of them could not reach the score.

{% for k in enc.kinds %}
<details class="numbers">
<summary>{{ k.name }} ({{ k.images.size }})</summary>
<div class="table-scroll">
<table class="demo-table">
  <thead><tr><th>Image</th><th>Licence</th><th>At Smaller (70)</th><th>At Visually lossless (88)</th></tr></thead>
  <tbody>{% for i in k.images %}<tr><th scope="row"><a href="{{ i.url | escape }}">{{ i.title | escape }}</a></th><td>{{ i.license }}</td><td>{% if i.s70 == nil %}–{% else %}{{ i.s70 }}%{% endif %}</td><td>{% if i.s88 == nil %}–{% else %}{{ i.s88 }}%{% endif %}</td></tr>{% endfor %}</tbody>
</table>
</div>
</details>
{% endfor %}

### Chart numbers

<details class="numbers">
<summary>Chart numbers as tables</summary>

<p class="table-title"><b>How much smaller or larger jpegli's files are than MozJPEG's at the same score, on average</b> "Smaller" (blue) is better for jpegli, "larger" (orange) is better for MozJPEG. Scores further right are closer to the original; 100 is identical.</p>
<div class="table-scroll">
<table class="enc-table" aria-label="How much smaller or larger jpegli's files are than MozJPEG's at the same score, on average">
  <thead><tr><th scope="col">Images</th>{% for t in enc.targets %}<th scope="col">Score {{ t }}{% if t == 70 %}<br><span class="muted">Smaller</span>{% elsif t == 88 %}<br><span class="muted">Visually lossless</span>{% endif %}</th>{% endfor %}</tr></thead>
  <tbody>
  {%- for r in enc.rows %}
    <tr{% if forloop.last %} class="all"{% endif %}><th scope="row">{{ r.name }} <span class="muted">({{ r.n }})</span></th>
    {%- for c in r.cells %}<td class="{% if c.pct < 0 %}win{% elsif c.pct > 0 %}lose{% endif %}" style="--p: {{ c.abs | times: 2 | at_most: 45 }}%" title="jpegli was smaller for {{ c.wins }} of {{ c.n }} images">{% if c.pct == 0 %}same{% else %}{{ c.abs }}% {% if c.pct < 0 %}smaller{% else %}larger{% endif %}{% endif %}</td>{% endfor %}</tr>
  {%- endfor %}
  </tbody>
</table>
</div>

<p class="table-title"><b>Average file size difference at the same score</b> First three columns: below zero is better for jpegli, above zero for MozJPEG. Last column: below zero is better for half-size colour. A score closer to 100 is closer to the original.</p>
<div class="table-scroll">
<table class="demo-table" aria-label="Average file size difference at the same score">
  <thead><tr><th>Score</th><th>jpegli and MozJPEG, all</th><th>Photos</th><th>Graphics</th><th>jpegli, half and full colour</th></tr></thead>
  <tbody>{% for r in enc.by_score %}<tr><th scope="row">{{ r.score }}</th><td>{{ r.all }}%</td><td>{{ r.photos }}%</td><td>{{ r.graphics }}%</td><td>{{ r.half }}%</td></tr>{% endfor %}</tbody>
</table>
</div>

<p class="table-title"><b>The same quality number in both encoders</b> A score closer to 100 is closer to the original. In the last column, below zero means jpegli's files are smaller.</p>
<div class="table-scroll">
<table class="demo-table" aria-label="The same quality number in both encoders">
  <thead><tr><th>Quality</th><th>jpegli score</th><th>MozJPEG score</th><th>jpegli file size against MozJPEG</th></tr></thead>
  <tbody>{% for r in enc.by_quality %}<tr><th scope="row">{{ r.q }}</th><td>{{ r.jpegli }}</td><td>{{ r.mozjpeg }}</td><td>{{ r.size }}%</td></tr>{% endfor %}</tbody>
</table>
</div>
</details>

{% include encoder-charts.html %}
