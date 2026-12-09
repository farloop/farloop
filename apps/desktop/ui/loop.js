// The loop between two stations: this computer on the left, the phone on the right. The
// upper edge is the way out, the lower edge is the way back, and the drawing says where
// a sign-in is. It is the one picture every Farloop screen shares, and the one thing with
// motion of its own. The numbers are the Mac app's (apps/macos/Sources/LoopTrack.swift)
// and the drawing is the homepage's (site/site.js): each edge is a path of its own, so
// that it can be drawn by itself, and the dots are set one by one.
//
// Which parts show in which state is decided in app.css, by `data-track` on the drawing.
// The states: idle, out, closed, ended, broken, pairing, searching.
(function () {
  "use strict";

  var NS = "http://www.w3.org/2000/svg";
  var drawings = 0;

  function make(name, attributes, parent) {
    var node = document.createElementNS(NS, name);
    for (var key in attributes) node.setAttribute(key, attributes[key]);
    if (parent) parent.appendChild(node);
    return node;
  }

  function reduced() {
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches || document.documentElement.dataset.motion === "reduce";
  }

  // `root` is an empty element. `options.height` is the loop's height; the stations and
  // the line follow from it. `options.labels: false` leaves out the names under it.
  function Loop(root, options) {
    options = options || {};
    this.root = root;
    this.height = options.height || 64;
    this.stage = "idle";
    this.expires = 0;
    this.width = 0;
    this.shownTime = "";
    this.ticking = 0;

    root.classList.add("loop");
    root.setAttribute("role", "img");
    this.svg = make("svg", { class: "track", "data-track": "idle", "aria-hidden": "true", focusable: "false" }, root);
    this.time = document.createElement("div");
    this.time.className = "t-time";
    this.time.setAttribute("aria-hidden", "true");
    root.appendChild(this.time);
    if (options.labels !== false) {
      this.ends = document.createElement("div");
      this.ends.className = "loop-ends";
      this.ends.setAttribute("aria-hidden", "true");
      this.texts = {};
      ["near", "far"].forEach(function (side) {
        var end = document.createElement("div");
        end.className = "end " + side;
        var name = document.createElement("b"), note = document.createElement("span");
        end.appendChild(name);
        end.appendChild(note);
        this.ends.appendChild(end);
        this.texts[side] = { name: name, note: note };
      }, this);
      root.appendChild(this.ends);
    }
    var self = this;
    if ("ResizeObserver" in window) new ResizeObserver(function () { self.draw(); }).observe(root);
    this.draw();
  }

  // Lays the drawing out for the width it has now.
  Loop.prototype.draw = function () {
    var width = Math.round(this.root.getBoundingClientRect().width);
    if (!width || width === this.width) return;
    this.width = width;
    var svg = this.svg;
    var h = this.height, r = h / 2, sw = Math.max(2, h * 0.065), st = h * 0.175;
    var pad = st * 1.9 + 2, x0 = pad, x1 = width - pad, top = sw + 2, y = top + r, tall = h + 2 * top;
    svg.textContent = "";
    svg.setAttribute("viewBox", "0 0 " + width + " " + tall);
    svg.setAttribute("height", tall);
    this.time.style.top = y + r + "px";
    this.time.style.fontSize = Math.max(11, Math.min(14, h * 0.22)) + "px";

    var id = "loop-" + ++drawings;
    // A station that is a ring hides the line under it.
    var holes = make("mask", { id: id + "-holes", maskUnits: "userSpaceOnUse", x: 0, y: 0, width: width, height: tall }, svg);
    make("rect", { width: width, height: tall, fill: "#fff" }, holes);
    make("circle", { class: "hole near", cx: x0, cy: y, r: st + sw / 2, fill: "#000" }, holes);
    make("circle", { class: "hole far", cx: x1, cy: y, r: st + sw / 2, fill: "#000" }, holes);

    var edges = {
      top: "M" + x0 + " " + y + " A" + r + " " + r + " 0 0 1 " + (x0 + r) + " " + (y - r) + " H" + (x1 - r) + " A" + r + " " + r + " 0 0 1 " + x1 + " " + y,
      bottom: "M" + x1 + " " + y + " A" + r + " " + r + " 0 0 1 " + (x1 - r) + " " + (y + r) + " H" + (x0 + r) + " A" + r + " " + r + " 0 0 1 " + x0 + " " + y,
    };
    var span = Math.max(x1 - x0, 2 * r);
    var length = Math.PI * r + span - 2 * r;
    // Along an edge, as a share of its length: where the line gives way to dots when the
    // far end is out of reach (55 % of the way across).
    this.cut = ((Math.PI * r) / 2 + 0.55 * span - r) / length;

    var period = sw * 3 + 0.1, margin = period / 2;
    // How far along the curved end a dot is this far from the station it starts at.
    var along = function (away) { return 2 * r * Math.asin(Math.min(1, away / (2 * r))); };
    var ring = along(st + sw / 2 + margin), halo = along(st * 2 + margin);
    var gap = parseFloat(this.time.style.fontSize) * 6.4;
    var cut = this.cut * length;

    var paths = {};
    ["top", "bottom"].forEach(function (edge) { paths[edge] = make("path", { d: edges[edge] }); });
    svg.appendChild(paths.top); // measured, then drawn again below as the lines
    function dots(edge, kind, stretches) {
      var group = make("g", { class: "t-dots " + edge + " " + kind }, svg);
      stretches.forEach(function (stretch) {
        if (stretch[1] <= stretch[0]) return;
        var steps = Math.max(1, Math.round((stretch[1] - stretch[0]) / period));
        for (var i = 0; i <= steps; i++) {
          var point = paths[edge].getPointAtLength(stretch[0] + (i * (stretch[1] - stretch[0])) / steps);
          make("circle", { cx: point.x.toFixed(2), cy: point.y.toFixed(2), r: sw / 2 }, group);
        }
      });
    }
    svg.appendChild(paths.bottom);
    // Each layout of the dots keeps clear of what is drawn in the states it is for.
    dots("top", "whole", [[ring, length - ring]]);
    dots("top", "past", [[cut + 3 * sw, length - ring]]);
    dots("bottom", "plain", [[ring, length - ring]]);
    dots("bottom", "timed", [[halo, length / 2 - gap / 2 - margin], [length / 2 + gap / 2 + margin, length - ring]]);
    dots("bottom", "past", [[ring, length - cut - 3 * sw]]);
    svg.removeChild(paths.top);
    svg.removeChild(paths.bottom);

    // Waiting for the other side: the dots travel round the loop, out along the top and
    // back along the bottom. They fade as they near a station.
    var fade = make("radialGradient", { id: id + "-fade" }, svg);
    make("stop", { offset: "0.62", "stop-color": "#000" }, fade);
    make("stop", { offset: "1", "stop-color": "#fff" }, fade);
    var clear = make("mask", { id: id + "-clear", maskUnits: "userSpaceOnUse", x: 0, y: 0, width: width, height: tall }, svg);
    make("rect", { width: width, height: tall, fill: "#fff" }, clear);
    make("circle", { cx: x0, cy: y, r: (st + sw) * 1.75, fill: "url(#" + id + "-fade)" }, clear);
    make("circle", { cx: x1, cy: y, r: (st + sw) * 1.75, fill: "url(#" + id + "-fade)" }, clear);
    var travel = make("g", { mask: "url(#" + id + "-clear)" }, svg);
    ["top", "bottom"].forEach(function (edge) {
      make("path", { class: "t-travel " + edge, d: edges[edge], "stroke-width": sw, "stroke-dasharray": "0 " + period }, travel);
    });
    svg.style.setProperty("--step", -period + "px");

    var lines = make("g", { mask: "url(#" + id + "-holes)" }, svg);
    this.lines = {
      top: make("path", { class: "t-line top", d: edges.top, pathLength: 1, "stroke-width": sw }, lines),
      bottom: make("path", { class: "t-line bottom", d: edges.bottom, pathLength: 1, "stroke-width": sw }, lines),
    };

    make("circle", { class: "t-ring near", cx: x0, cy: y, r: st, "stroke-width": sw }, svg);
    make("circle", { class: "t-ring far ink", cx: x1, cy: y, r: st, "stroke-width": sw }, svg);
    make("circle", { class: "t-ring far amber", cx: x1, cy: y, r: st, "stroke-width": sw }, svg);
    make("circle", { class: "t-ring far dashed", cx: x1, cy: y, r: st, "stroke-width": sw, "stroke-dasharray": "2.5 4" }, svg);
    // The halo breathes between 1.6 and 2 times the station.
    make("circle", { class: "t-halo", cx: x1, cy: y, r: st * 1.6 }, svg);
    make("circle", { class: "t-lit", cx: x1, cy: y, r: st + 0.5 }, svg);
    var check = make("g", { class: "t-check" }, svg), u = (st * 1.9) / 12;
    make("circle", { cx: x0, cy: y, r: st * 1.9 }, check);
    make("path", { d: "M" + (x0 - 5 * u) + " " + (y + 0.5 * u) + " L" + (x0 - 1.5 * u) + " " + (y + 4 * u) + " L" + (x0 + 5.5 * u) + " " + (y - 4 * u), "stroke-width": 2.4 * u }, check);

    this.settle(function () { this.line(this.stage); });
  };

  // Runs a change with nothing moving.
  Loop.prototype.settle = function (change) {
    this.root.classList.add("still");
    change.call(this);
    void this.svg.getBoundingClientRect();
    void getComputedStyle(this.lines.bottom).strokeDashoffset;
    this.root.classList.remove("still");
  };

  // How much of each edge is a solid line in a state. The upper edge is drawn from this
  // computer; the lower one is a stretch that starts `offset` along the way back.
  Loop.prototype.line = function (stage, zeroAtFar) {
    var cut = this.cut, top = 1, bottom = 1, offset = 0;
    if (stage === "out" || stage === "ended") bottom = 0;
    if (stage === "broken") { top = cut; bottom = cut; offset = 1 - cut; }
    if (stage === "pairing" || stage === "searching") {
      top = 0;
      bottom = 0;
      // With nothing drawn, the lower edge's empty stretch sits at this computer's
      // station, so that a half that holds can grow out of it. Before the first loop
      // closes it is moved to the phone's end, where the way back begins.
      offset = zeroAtFar ? 0 : 1;
    }
    this.lines.top.style.strokeDasharray = top + " 1";
    this.lines.bottom.style.strokeDasharray = bottom + " 1";
    this.lines.bottom.style.strokeDashoffset = -offset;
  };

  // Shows a state. `what` holds: stage, near and far ({ name, note, warm }), expires (a
  // time in milliseconds, with "out"), spoken (what a screen reader is told). With
  // `instant` nothing moves: a screen opens on things as they stand.
  Loop.prototype.show = function (what, instant) {
    var self = this, before = this.stage, stage = what.stage;
    instant = instant || !this.lines;
    if (what.spoken && this.root.getAttribute("aria-label") !== what.spoken) this.root.setAttribute("aria-label", what.spoken);
    if (this.texts) {
      ["near", "far"].forEach(function (side) {
        var text = what[side] || {};
        swap(self.texts[side].name, text.name || "", instant);
        swap(self.texts[side].note, text.note || "", instant);
        self.texts[side].note.classList.toggle("warm", !!text.warm);
      });
    }
    this.expires = stage === "out" ? what.expires || 0 : 0;
    this.svg.classList.toggle("untimed", !this.expires);
    this.tick(true);
    clearInterval(this.ticking);
    // Nothing runs while nothing happens: the time is counted only while one is shown.
    if (this.expires) this.ticking = setInterval(function () { self.tick(false); }, 250);
    if (stage === before) return;
    this.stage = stage;
    if (!this.lines) {
      // Not laid out yet (it is not on screen): `draw` sets the lines when it is.
      this.svg.dataset.from = "";
      this.svg.dataset.track = stage;
      return;
    }
    var apply = function () {
      self.svg.dataset.from = instant ? "" : before;
      self.svg.dataset.track = stage;
      self.line(stage);
    };
    if (instant) return this.settle(apply);
    if ((before === "pairing" || before === "searching") && stage !== "broken" && stage !== "pairing" && stage !== "searching") {
      this.settle(function () { this.line(before, true); });
    }
    apply();
  };

  // The time left, second by second: "9:12 left". Its digits change in figures of one
  // width, so the words beside them do not shift.
  Loop.prototype.tick = function (first) {
    var time = this.time;
    if (!this.expires) return;
    var seconds = Math.max(0, Math.round((this.expires - Date.now()) / 1000));
    var text = Math.floor(seconds / 60) + ":" + ("0" + (seconds % 60)).slice(-2) + " left";
    time.classList.toggle("low", seconds < 60);
    if (text === this.shownTime) return;
    var rolls = !first && !reduced() && text.length === this.shownTime.length;
    if (!rolls || time.children.length !== text.length) {
      time.textContent = "";
      for (var i = 0; i < text.length; i++) time.appendChild(document.createElement("i")).textContent = text[i];
    } else {
      for (var j = 0; j < text.length; j++) {
        if (text[j] === this.shownTime[j]) continue;
        var figure = document.createElement("i");
        figure.textContent = text[j];
        figure.className = "rolls";
        time.replaceChild(figure, time.children[j]);
      }
    }
    this.shownTime = text;
  };

  // Words replaced in place: the old ones go, then the new ones come.
  function swap(element, text, instant) {
    if (element.wanted === text || (element.wanted === undefined && element.textContent === text)) return;
    element.wanted = text;
    clearTimeout(element.swapping);
    if (instant || reduced() || !element.textContent || !element.offsetParent) {
      element.classList.remove("out");
      element.textContent = text;
      return;
    }
    element.classList.add("swaps", "out");
    element.swapping = setTimeout(function () {
      element.textContent = text;
      element.classList.remove("out");
    }, 120);
  }

  window.Farloop = { Loop: Loop, swap: swap, reduced: reduced };
})();
