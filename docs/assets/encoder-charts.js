// Charts for the jpegli and MozJPEG pages. window.encoderData is docs/_data/jpeg_encoders.json (scripts/jpeg_encoder_report.py).
// Markup: <div class="enc-chart" data-chart="score|kinds|butteraugli|chroma|quality|dots"></div>. Every value is also in a table on the page.
(function () {
  "use strict";
  var D = window.encoderData, NS = "http://www.w3.org/2000/svg";
  var signed = function (v) { return Math.abs(v) < 0.5 ? "same size" : Math.abs(Math.round(v)) + "% " + (v < 0 ? "smaller" : "larger"); };
  var axisPct = function (v) { return v === 0 ? "same" : (v > 0 ? "+" : "−") + Math.abs(v) + "%"; };
  var axisWords = function (v) { return v === 0 ? "same size" : Math.abs(v) + "% " + (v < 0 ? "smaller" : "larger"); };
  function node(tag, attrs, parent, text) {
    var n = document.createElementNS(NS, tag);
    for (var k in attrs) n.setAttribute(k, attrs[k]);
    if (text != null) n.textContent = text;
    parent.appendChild(n);
    return n;
  }
  var pick = function (rows, x, y) { return rows.map(function (r) { return [r[x], r[y]]; }); };

  var SHAPES = [  // one marker per kind of image, so colour is never the only key
    "M0,-5.5L5,4H-5Z", "M-4,0a4,4 0 1,0 8,0a4,4 0 1,0 -8,0Z", "M-4,-4H4V4H-4Z", "M0,-5.5L5.5,0L0,5.5L-5.5,0Z",
    "M0,-5L4.8,-1.5L2.9,4H-2.9L-4.8,-1.5Z", "M-1.7,-5H1.7V-1.7H5V1.7H1.7V5H-1.7V1.7H-5V-1.7H-1.7Z", "M0,5.5L5,-4H-5Z"];
  var lines = {
    score: { yTitle: ["jpegli's file size compared with MozJPEG's", "Lower is better for jpegli, higher is better for MozJPEG"], sides: ["← jpegli better", "MozJPEG better →"], label: "jpegli file size compared with MozJPEG, by quality score", x: [50, 90, 10], y: [-15, 15, 5], zero: true,
      xTitle: "Quality score (100 = identical to the original) →", fmt: signed, tick: axisWords, head: function (x) { return "Score " + x; }, refs: [[70, "Smaller"], [88, "Visually lossless"]],
      extra: function (x) { var r = D.by_score.filter(function (r) { return r.score === x; })[0]; return "All images: " + signed(r.all); },
      series: [{ name: "Graphics", cls: "s-graphics", pts: pick(D.by_score, "score", "graphics"), at: 0, dy: -12 }, { name: "Photos", cls: "s-photos", pts: pick(D.by_score, "score", "photos"), at: 0, dy: -9 }] },
    kinds: { yTitle: ["jpegli's file size compared with MozJPEG's, by kind of image", "Lower is better for jpegli, higher is better for MozJPEG"], sides: ["← jpegli better", "MozJPEG better →"], label: "jpegli file size compared with MozJPEG, by quality score and kind of image", x: [50, 90, 10], y: [-15, 20, 5], zero: true, toggle: true,
      xTitle: "Quality score (100 = identical to the original) →", fmt: signed, tick: axisWords, head: function (x) { return "Score " + x; }, refs: [[70, "Smaller"], [88, "Visually lossless"]],
      series: [{ name: "All images", cls: "s-all", pts: pick(D.by_score, "score", "all") }].concat(D.kinds.map(function (k, i) {
        return { name: k.name, cls: "s-kind" + i, shape: SHAPES[i], off: [1, 2, 5].indexOf(i) >= 0, pts: k.by_score.map(function (v, j) { return [D.by_score[j].score, v]; }) };
      })) },
    butteraugli: { yTitle: ["jpegli's file size compared with MozJPEG's, at the same Butteraugli distance", "Lower is better for jpegli, higher is better for MozJPEG"], sides: ["← jpegli better", "MozJPEG better →"], label: "jpegli file size compared with MozJPEG, by Butteraugli distance", x: [-3, -0.5, 0.5], y: [-15, 15, 5], zero: true,
      xTitle: "Butteraugli distance (0 = identical to the original) →", xTick: function (v) { return -v; }, fmt: signed, tick: axisWords, head: function (x) { return "Butteraugli " + -x; }, refs: [[-1.45, "Smaller, about 1.5"], [-0.55, "Visually lossless, about 0.5"]],
      series: [{ name: "All images", cls: "s-all", pts: D.by_ba.map(function (r) { return [-r.ba, r.all]; }).reverse(), at: 0, dy: -12 }] },
    chroma: { yTitle: ["File size with half-size colour compared with full-size colour", "Lower is better for half size, higher is better for full size"], sides: ["← Half size better", "Full size better →"], label: "jpegli with half-size colour compared with full-size colour, by quality score", x: [50, 90, 10], y: [-15, 15, 5], zero: true,
      xTitle: "Quality score (100 = identical to the original) →", fmt: signed, tick: axisWords, head: function (x) { return "Score " + x; }, refs: [[70, "Smaller"], [88, "Visually lossless"]],
      series: [{ name: "Half-size colour", cls: "s-jpegli", pts: pick(D.by_score, "score", "half"), at: 0, dy: -30 }] },
    quality: { yTitle: ["Quality score of the result", "Closer to 100 is closer to the original"], sides: ["Closer to the original →"], label: "Typical score at each quality number, for jpegli and MozJPEG", x: [20, 95, 10], y: [20, 100, 20],
      xTitle: "Quality number set in the encoder →", fmt: function (v) { return "score " + v; }, tick: String, head: function (x) { return "Quality " + x; }, refs: [],
      extra: function (x) { var r = D.by_quality.filter(function (r) { return r.q === x; })[0]; return "jpegli's files: " + signed(r.size); },
      series: [{ name: "jpegli", cls: "s-jpegli", pts: pick(D.by_quality, "q", "jpegli"), at: 2, dy: -12 }, { name: "MozJPEG", cls: "s-moz", pts: pick(D.by_quality, "q", "mozjpeg"), at: 2, dy: 22 }] }
  };

  function frame(box, label, title) {  // title: what the value axis shows, and which way is good
    var t = document.createElement("p"), b = document.createElement("b"); t.className = "chart-ytitle";
    b.textContent = title[0]; t.append(b, " " + title[1]); box.appendChild(t);
    var plot = document.createElement("div"); plot.className = "chart-plot"; box.appendChild(plot);
    var svg = node("svg", { role: "img", "aria-label": label }, plot);
    var tip = document.createElement("div"); tip.className = "chart-tip"; tip.hidden = true; plot.appendChild(tip);
    return { plot: plot, svg: svg, tip: tip };
  }
  function size(f, h) {
    var W = f.plot.clientWidth;
    f.svg.setAttribute("viewBox", "0 0 " + W + " " + h); f.svg.setAttribute("width", W); f.svg.setAttribute("height", h);
    f.svg.textContent = "";
    return W;
  }
  function showTip(f, x, y, head, rows, foot) {
    f.tip.textContent = "";
    var h = document.createElement("div"); h.textContent = head; f.tip.appendChild(h);
    rows.forEach(function (r) {
      var d = document.createElement("div"); d.className = "tip-row " + r[2];
      var key = document.createElement("i"), b = document.createElement("b"); b.textContent = r[0];
      d.append(key, b, " " + r[1]); f.tip.appendChild(d);
    });
    if (foot) { var p = document.createElement("div"); p.textContent = foot; f.tip.appendChild(p); }
    f.tip.hidden = false;
    var left = x + 14; if (left + f.tip.offsetWidth > f.plot.clientWidth) left = x - 14 - f.tip.offsetWidth;
    f.tip.style.left = Math.max(0, left) + "px"; f.tip.style.top = Math.max(0, y - f.tip.offsetHeight / 2) + "px";
  }

  // Buttons that show and hide each line, and are the key to its colour and marker.
  function legend(box, c, draw) {
    var bar = document.createElement("div"); bar.className = "legend"; bar.setAttribute("role", "group"); bar.setAttribute("aria-label", "Lines shown");
    c.series.forEach(function (s) {
      var b = document.createElement("button"); b.type = "button"; b.className = s.cls; b.setAttribute("aria-pressed", String(!s.off));
      var key = node("svg", { width: 20, height: 14, viewBox: "-10 -7 20 14", "aria-hidden": "true" }, b);
      node("line", { x1: -10, x2: 10, y1: 0, y2: 0, "class": "line " + s.cls }, key);
      if (s.shape) node("path", { d: s.shape, "class": "mark" }, key);
      b.append(s.name);
      b.addEventListener("click", function () { s.off = !s.off; b.setAttribute("aria-pressed", String(!s.off)); draw(); });
      bar.appendChild(b);
    });
    box.appendChild(bar);
  }

  function lineChart(box, c) {
    if (c.toggle) legend(box, c, function () { draw(); });
    var f = frame(box, c.label, c.yTitle), at = null, geo;
    f.svg.setAttribute("tabindex", "0");
    function draw() {
      var W = size(f, c.toggle ? 400 : 320), H = c.toggle ? 400 : 320, ends = [], m = { l: c.zero ? 98 : 52, r: c.toggle && W >= 600 ? 150 : 14, t: W < 480 && c.refs.length ? 42 : 26, b: 44 };
      var X = function (v) { return m.l + (v - c.x[0]) / (c.x[1] - c.x[0]) * (W - m.l - m.r); };
      var Y = function (v) { return H - m.b - (v - c.y[0]) / (c.y[1] - c.y[0]) * (H - m.t - m.b); };
      var v;
      for (v = c.y[0]; v <= c.y[1]; v += c.y[2]) {
        node("line", { x1: m.l, x2: W - m.r, y1: Y(v), y2: Y(v), "class": v === 0 && c.zero ? "zero" : "grid" }, f.svg);
        node("text", { x: m.l - 8, y: Y(v) + 4, "class": "tick", "text-anchor": "end" }, f.svg, c.tick(v));
      }
      // Along the axis, reading upwards: which side of zero is good for whom, or which way is better.
      c.sides.forEach(function (label, i) {
        var from = c.sides.length > 1 && i ? 0 : c.y[0], to = c.sides.length > 1 && !i ? 0 : c.y[1], mid = (Y(from) + Y(to)) / 2;
        node("text", { x: 12, y: mid, "class": "axis-title side", "text-anchor": "middle", transform: "rotate(-90 12 " + mid + ")" }, f.svg, label);
      });
      for (v = c.x[0]; v <= c.x[1]; v += c.x[2]) node("text", { x: X(v), y: H - m.b + 18, "class": "tick", "text-anchor": "middle" }, f.svg, c.xTick ? c.xTick(v) : v);
      node("text", { x: W < 480 ? W / 2 : m.l + (W - m.l - m.r) / 2, y: H - 6, "class": "axis-title", "text-anchor": "middle" }, f.svg, c.xTitle);
      c.refs.forEach(function (r, i) {  // on a narrow chart the labels take a row each
        node("line", { x1: X(r[0]), x2: X(r[0]), y1: m.t, y2: H - m.b, "class": "ref" }, f.svg);
        node("text", { x: X(r[0]), y: m.t - (W < 480 && !i ? 26 : 10), "class": "ref-label", "text-anchor": W < 480 || X(r[0]) > W * 0.7 ? "end" : "middle" }, f.svg, c.xTick ? r[1] : r[1] + " " + r[0]);
      });
      shown().forEach(function (s) {
        node("polyline", { "class": "line " + s.cls, points: s.pts.map(function (p) { return X(p[0]) + "," + Y(p[1]); }).join(" ") }, f.svg);
        if (s.shape) s.pts.forEach(function (p, i) { if (i % 5 === 0) node("path", { d: s.shape, "class": "mark " + s.cls, transform: "translate(" + X(p[0]) + "," + Y(p[1]) + ")" }, f.svg); });
        if (c.toggle) { ends.push({ y: Y(s.pts[s.pts.length - 1][1]) + 4, name: s.name }); return; }
        var p = s.pts[s.at];
        node("text", { x: X(p[0]) + 4, y: Y(p[1]) + s.dy, "class": "end-label" }, f.svg, s.name);
      });
      if (m.r > 14) {  // names at the right-hand end, pushed apart where lines finish close together
        ends.sort(function (a, b) { return a.y - b.y; });
        ends.forEach(function (e, i) { if (i) e.y = Math.max(e.y, ends[i - 1].y + 16); });
        for (var k = ends.length - 1, low = H - m.b + 4; k >= 0; k--) { ends[k].y = Math.min(ends[k].y, low); low = ends[k].y - 16; }
        ends.forEach(function (e) { node("text", { x: W - m.r + 10, y: e.y, "class": "end-label" }, f.svg, e.name.replace("Photos that were already", "Already")); });
      }
      geo = { X: X, Y: Y, top: m.t, bottom: H - m.b, over: node("g", {}, f.svg) };
      if (at != null) hot(at);
    }
    function shown() { return c.series.filter(function (s) { return !s.off; }); }
    function hot(i) {
      at = i; geo.over.textContent = "";
      if (i == null || !shown().length) { f.tip.hidden = true; return; }
      var x = c.series[0].pts[i][0];
      node("line", { x1: geo.X(x), x2: geo.X(x), y1: geo.top, y2: geo.bottom, "class": "cross" }, geo.over);
      shown().forEach(function (s) { node("circle", { cx: geo.X(x), cy: geo.Y(s.pts[i][1]), r: 5, "class": "dot " + s.cls }, geo.over); });
      showTip(f, geo.X(x), geo.top + 60, c.head(x), shown().sort(function (a, b) { return c.toggle ? b.pts[i][1] - a.pts[i][1] : 0; }).map(function (s) { return [c.fmt(s.pts[i][1]), s.name, s.cls]; }), c.extra && c.extra(x));
    }
    f.svg.addEventListener("pointermove", function (e) {
      var px = e.clientX - f.svg.getBoundingClientRect().left, best = 0, bd = Infinity;
      c.series[0].pts.forEach(function (p, i) { var d = Math.abs(geo.X(p[0]) - px); if (d < bd) { bd = d; best = i; } });
      hot(best);
    });
    f.svg.addEventListener("pointerleave", function () { hot(null); });
    f.svg.addEventListener("focus", function () { if (at == null && f.svg.matches(":focus-visible")) hot(0); });
    f.svg.addEventListener("blur", function () { hot(null); });
    f.svg.addEventListener("keydown", function (e) {
      var d = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
      if (!d) return;
      e.preventDefault(); hot(Math.min(Math.max((at == null ? -d : at) + d, 0), c.series[0].pts.length - 1));
    });
    draw(); return draw;
  }

  function dotChart(box) {
    var level = "88", bar = document.createElement("div"); bar.className = "seg"; bar.setAttribute("role", "group"); bar.setAttribute("aria-label", "Quality");
    [["88", "Visually lossless (88)"], ["70", "Smaller (70)"]].forEach(function (l) {
      var b = document.createElement("button"); b.type = "button"; b.textContent = l[1]; b.setAttribute("aria-pressed", String(l[0] === level));
      b.addEventListener("click", function () {
        level = l[0]; bar.querySelectorAll("button").forEach(function (o) { o.setAttribute("aria-pressed", String(o === b)); }); draw();
      });
      bar.appendChild(b);
    });
    box.appendChild(bar);
    var f = frame(box, "Each image's jpegli file size compared with MozJPEG, by kind of image", ["jpegli's file size compared with MozJPEG's, one dot per image", "Further left is better for jpegli, further right is better for MozJPEG"]), pts = [], R = 4;
    function draw() {
      f.tip.hidden = true;
      var rows = D.kinds.map(function (k) {
        var v = k.images.filter(function (i) { return i["s" + level] != null; }).map(function (i) { return [i["s" + level], i.title]; });
        return { name: k.name, values: v.sort(function (a, b) { return a[0] - b[0]; }) };
      }), band = 72, m = { l: 12, r: 12, t: 26, b: 44 }, H = m.t + rows.length * band + m.b, W = size(f, H);
      var X = function (v) { return m.l + (v + 40) / 80 * (W - m.l - m.r); };
      [-40, -20, 0, 20, 40].forEach(function (v) {
        node("line", { x1: X(v), x2: X(v), y1: m.t, y2: H - m.b, "class": v ? "grid" : "zero" }, f.svg);
        node("text", { x: X(v), y: H - m.b + 18, "class": "tick", "text-anchor": v === 40 ? "end" : v === -40 ? "start" : "middle" }, f.svg, axisPct(v));
      });
      node("text", { x: X(0) - 8, y: 14, "class": "axis-title", "text-anchor": "end" }, f.svg, "← jpegli smaller");
      node("text", { x: X(0) + 8, y: 14, "class": "axis-title" }, f.svg, "MozJPEG smaller →");
      node("text", { x: W / 2, y: H - 6, "class": "axis-title", "text-anchor": "middle" }, f.svg, "jpegli's file size compared with MozJPEG's");
      pts = [];
      rows.forEach(function (r, i) {
        var y0 = m.t + i * band, mid = y0 + 44, placed = [];
        node("text", { x: m.l, y: y0 + 14, "class": "end-label" }, f.svg, r.name);
        r.values.forEach(function (d) {  // swarm: the nearest free spot above or below the middle
          var v = d[0], x = X(v), y = mid, k = 0;
          var hit = function (p) { return Math.abs(p[0] - x) < 2 * R && Math.hypot(p[0] - x, p[1] - y) < 2 * R - 0.5; };
          while (placed.some(hit) && k < 10) { k++; y = mid + (k % 2 ? -1 : 1) * Math.ceil(k / 2) * 4; }
          placed.push([x, y]);
          var n = node("circle", { cx: x, cy: y, r: R, "class": "dot " + (v < 0 ? "s-jpegli" : "s-moz") }, f.svg);
          pts.push({ x: x, y: y, n: n, v: v, title: d[1] });
        });
        var s = r.values, med = (s[(s.length - 1) >> 1][0] + s[s.length >> 1][0]) / 2;
        node("line", { x1: X(med), x2: X(med), y1: mid - 15, y2: mid + 15, "class": "median" }, f.svg);
      });
    }
    var last = null;
    function clear() { if (last) last.n.setAttribute("r", R); last = null; f.tip.hidden = true; }
    f.svg.addEventListener("pointermove", function (e) {
      var b = f.svg.getBoundingClientRect(), x = e.clientX - b.left, y = e.clientY - b.top, best = null, bd = 24;
      pts.forEach(function (p) { var d = Math.hypot(p.x - x, p.y - y); if (d < bd) { bd = d; best = p; } });
      clear(); if (!best) return;
      last = best; best.n.setAttribute("r", 6);
      showTip(f, best.x, best.y, best.title, [[signed(best.v), "than MozJPEG", best.v < 0 ? "s-jpegli" : "s-moz"]]);
    });
    f.svg.addEventListener("pointerleave", clear);
    draw(); return draw;
  }

  document.querySelectorAll(".enc-chart").forEach(function (box) {
    var kind = box.dataset.chart, draw = kind === "dots" ? dotChart(box) : lineChart(box, lines[kind]), w = box.clientWidth;
    var fit = function () { if (box.clientWidth !== w) { w = box.clientWidth; draw(); } };
    window.addEventListener("resize", fit);
    if (box.closest("details")) box.closest("details").addEventListener("toggle", fit);  // a closed one has no width
  });
})();
