// Farloop's site. Its jobs: draw the loop (the apps' own drawing, see docs/brand), point
// the download buttons at the latest release, copy a command when asked, and the little
// that moves: the sky behind the first screen, and parts coming in as they are scrolled
// to. Every page uses this one file, and nothing is loaded from anyone else.
(function () {
  "use strict";

  // Links only the owner knows. Empty means "not there yet": the page says so.
  var links = {
    testflight: "", // the public TestFlight link for the iPhone app
    play: "", // the Google Play page for the Android app; the APK is offered until then
    brew: "", // the Homebrew line, for example "brew install --cask farloop"
  };

  // Real screenshots, for when there are some. Empty means: keep the drawing made in HTML.
  // A path is counted from the site's root, for example "img/desktop-home.webp".
  var pictures = {
    desktop: "", // the desktop app's Home tab while a sign-in is with the phone
    request: "", // the request on the phone
  };

  var NS = "http://www.w3.org/2000/svg";
  var root = document.documentElement;
  var query = new URLSearchParams(location.search);
  var still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var masks = 0;
  // Where the site's root is, whichever page this is: next to this file.
  var home = (document.currentScript && document.currentScript.src) || location.href;
  var releases = "https://github.com/farloop/farloop/releases";

  function make(name, attributes, parent) {
    var node = document.createElementNS(NS, name);
    for (var key in attributes) node.setAttribute(key, attributes[key]);
    if (parent) parent.appendChild(node);
    return node;
  }
  function all(selector, within) {
    return Array.prototype.slice.call((within || document).querySelectorAll(selector));
  }

  // The loop between two stations: the computer on the left, the phone on the right. The
  // upper edge is the way out, the lower edge is the way back. Each edge is a path of its
  // own, so that it can be drawn by itself; the dots are set one by one, evenly, clear of
  // the stations and of the time left. Which parts show is decided in style.css, by the
  // `data-track` on the drawing.
  function drawTrack(svg, o) {
    var w = o.w, r = o.r, sw = o.sw, st = o.st;
    var pad = st * 1.9 + 2, x0 = pad, x1 = w - pad, y = o.top + r;
    var h = y + r + (o.labels ? 54 : o.bottom);
    svg.textContent = "";
    svg.setAttribute("viewBox", "0 0 " + w + " " + h);
    if (o.sized) svg.setAttribute("height", h);

    var id = "holes-" + ++masks;
    var mask = make("mask", { id: id, maskUnits: "userSpaceOnUse", x: 0, y: 0, width: w, height: h }, svg);
    make("rect", { width: w, height: h, fill: "#fff" }, mask);
    // A station that is a ring hides the line under it.
    make("circle", { class: "hole near", cx: x0, cy: y, r: st + sw / 2 }, mask);
    make("circle", { class: "hole far", cx: x1, cy: y, r: st + sw / 2 }, mask);

    var edges = {
      top: "M" + x0 + " " + y + " A" + r + " " + r + " 0 0 1 " + (x0 + r) + " " + (y - r) + " H" + (x1 - r) + " A" + r + " " + r + " 0 0 1 " + x1 + " " + y,
      bottom: "M" + x1 + " " + y + " A" + r + " " + r + " 0 0 1 " + (x1 - r) + " " + (y + r) + " H" + (x0 + r) + " A" + r + " " + r + " 0 0 1 " + x0 + " " + y,
    };
    var dots = { top: make("g", { class: "t-dots top" }, svg), bottom: make("g", { class: "t-dots bottom" }, svg) };
    var lines = make("g", { mask: "url(#" + id + ")" }, svg);
    var size = o.time ? Math.max(12.5, Math.min(18, r * 0.12)) : 0;

    ["top", "bottom"].forEach(function (edge) {
      var path = make("path", { class: "t-line " + edge, d: edges[edge], pathLength: 1, "stroke-width": sw }, lines);
      var length = path.getTotalLength();
      var period = sw * 3 + 0.1, margin = period / 2;
      // How far along the curved end a dot is this far from the station it starts at.
      var along = function (away) { return 2 * r * Math.asin(Math.min(1, away / (2 * r))); };
      var ring = along(st + sw / 2 + margin), halo = along(st * 1.9 + margin);
      var from = edge === "top" ? ring : halo, to = length - (edge === "top" ? halo : ring);
      var stretches = [[from, to]];
      if (edge === "bottom" && o.time) {
        var gap = size * 6.6;
        stretches = [[from, length / 2 - gap / 2 - margin], [length / 2 + gap / 2 + margin, to]];
      }
      stretches.forEach(function (stretch) {
        if (stretch[1] <= stretch[0]) return;
        var steps = Math.max(1, Math.round((stretch[1] - stretch[0]) / period));
        for (var i = 0; i <= steps; i++) {
          var point = path.getPointAtLength(stretch[0] + (i * (stretch[1] - stretch[0])) / steps);
          make("circle", { cx: point.x.toFixed(2), cy: point.y.toFixed(2), r: sw / 2 }, dots[edge]);
        }
      });
    });

    make("circle", { class: "t-ring near", cx: x0, cy: y, r: st, "stroke-width": sw }, svg);
    make("circle", { class: "t-ring far" + (o.unreached ? " unreached" : ""), cx: x1, cy: y, r: st, "stroke-width": sw, "stroke-dasharray": o.unreached ? "2.5 4" : "none" }, svg);
    make("circle", { class: "t-halo", cx: x1, cy: y, r: st * 1.9 }, svg);
    make("circle", { class: "t-lit", cx: x1, cy: y, r: st + 0.5 }, svg);
    var check = make("g", { class: "t-check" }, svg), u = (st * 1.9) / 12;
    make("circle", { cx: x0, cy: y, r: st * 1.9 }, check);
    make("path", { d: "M" + (x0 - 5 * u) + " " + (y + 0.5 * u) + " L" + (x0 - 1.5 * u) + " " + (y + 4 * u) + " L" + (x0 + 5.5 * u) + " " + (y - 4 * u), "stroke-width": 2.4 * u }, check);
    if (o.time) {
      var text = make("text", { class: "t-time", x: w / 2, y: y + r, dy: ".36em" }, svg);
      text.style.fontSize = size + "px";
      text.textContent = o.time;
    }
    if (o.labels) {
      [[o.labels[0], 2, "start"], [o.labels[1], w - 2, "end"]].forEach(function (label) {
        make("text", { class: "t-name", x: label[1], y: y + r + 30, "text-anchor": label[2] }, svg).textContent = label[0][0];
        make("text", { class: "t-note", x: label[1], y: y + r + 47, "text-anchor": label[2] }, svg).textContent = label[0][1] || "";
      });
    }
  }

  // The tracks that stand still: the small ones beside a step, and the ones inside a
  // drawing of an app. Those are drawn once at the width the app would give them
  // (`data-w`) and scale with the drawing.
  function drawStill() {
    all("svg.track").forEach(function (svg) {
      var data = svg.dataset;
      if (svg.classList.contains("mini")) {
        drawTrack(svg, { w: 58, r: 10, sw: 2.3, st: 4, top: 3, bottom: 3, unreached: data.track === "sending" });
      } else {
        drawTrack(svg, {
          w: +data.w, r: +data.r || 30, sw: +data.sw || 3, st: +data.st || 9, top: 12, bottom: 12, time: data.time,
          labels: data.left ? [data.left.split("|"), data.right.split("|")] : null,
        });
      }
    });
  }

  // A real screenshot in place of a drawing, where `pictures` names one.
  function realPictures() {
    for (var name in pictures) {
      if (!pictures[name]) continue;
      all('[data-picture="' + name + '"]').forEach(function (frame) {
        var drawing = frame.firstElementChild, image = new Image();
        image.alt = (drawing && drawing.getAttribute("aria-label")) || "";
        image.loading = "lazy";
        image.decoding = "async";
        image.src = new URL(pictures[name], home).href;
        frame.textContent = "";
        frame.appendChild(image);
      });
    }
  }

  // The hero's loop: a sign-in goes out, is with the phone, comes back, and the loop
  // rests. It runs only while it is on screen, and not at all with Reduce Motion.
  function hero() {
    var loop = document.getElementById("hero-loop");
    if (!loop) return;
    var art = loop.querySelector(".loop-art");
    var notes = { left: loop.querySelector('[data-note="left"]'), right: loop.querySelector('[data-note="right"]') };
    var stages = [
      { name: "out", lasts: 4600, left: "Claude Code is waiting", right: "claude.ai is with you" },
      { name: "closed", lasts: 3200, left: "signed in", right: "sent back" },
      { name: "idle", lasts: 2400, left: "watching for sign-ins", right: "in reach" },
    ];
    var at = 0, timer = 0, ticking = 0, seconds = 598, drawn = "", watching = false;

    function time() {
      return Math.floor(seconds / 60) + ":" + ("0" + (seconds % 60)).slice(-2) + " left";
    }
    function build() {
      var style = getComputedStyle(loop);
      var o = { w: Math.round(art.getBoundingClientRect().width), r: parseFloat(style.getPropertyValue("--r")), sw: parseFloat(style.getPropertyValue("--line")), st: parseFloat(style.getPropertyValue("--station")), top: 22, bottom: 22, time: time() };
      var key = o.w + "/" + o.r;
      if (!o.w || key === drawn) return;
      drawn = key;
      drawTrack(art, o);
      art.dataset.track = stages[at].name;
    }
    function show(stage) {
      art.dataset.track = stage.name;
      ["left", "right"].forEach(function (side) {
        var note = notes[side];
        if (note.textContent === stage[side]) return;
        note.classList.add("swapping");
        setTimeout(function () { note.textContent = stage[side]; note.classList.remove("swapping"); }, still ? 0 : 130);
      });
      clearInterval(ticking);
      if (stage.name === "out") {
        seconds = 598;
        var text = art.querySelector(".t-time");
        if (text) text.textContent = time();
        ticking = setInterval(function () {
          seconds -= 1;
          var text = art.querySelector(".t-time");
          if (text) text.textContent = time();
        }, 1000);
      }
    }
    function next() {
      at = (at + 1) % stages.length;
      show(stages[at]);
      timer = setTimeout(next, stages[at].lasts);
    }
    function run(on) {
      if (still || on === watching) return;
      watching = on;
      clearTimeout(timer);
      if (on) timer = setTimeout(next, stages[at].lasts);
      else clearInterval(ticking);
    }

    build();
    if ("ResizeObserver" in window) new ResizeObserver(build).observe(loop);
    else window.addEventListener("resize", build);
    if (still) return;
    var seen = true;
    if ("IntersectionObserver" in window) {
      new IntersectionObserver(function (entries) { seen = entries[0].isIntersecting; run(seen && !document.hidden); }, { threshold: 0.15 }).observe(loop);
    } else {
      run(true);
    }
    document.addEventListener("visibilitychange", function () { run(seen && !document.hidden); });
  }

  // The sky behind the first screen: the loop's own shape, echoed outwards in rings of
  // dots, as far as the first screen goes. A slow swell travels out through the rings,
  // and the dots near the pointer come forward. The dots keep clear of the words. With
  // Reduce Motion they stand still, and nothing is drawn while the sky is out of sight.
  function sky() {
    var loop = document.getElementById("hero-loop"), section = loop && loop.closest(".hero");
    if (!section || !window.requestAnimationFrame) return;
    var canvas = document.createElement("canvas"), pen = canvas.getContext && canvas.getContext("2d");
    if (!pen) return;
    canvas.className = "sky";
    canvas.setAttribute("aria-hidden", "true");
    document.body.insertBefore(canvas, document.body.firstChild);

    var GAP = 30, STEP = 15, REACH = 190, FAR = 620;
    var dots = [], swell = [], width = 0, height = 0, ratio = 1, ink = "#14161A", go = "#00A865";
    var pointer = { x: 0, y: 0, on: false }, close = { x: 0, y: 0, by: 0 };
    var frame = 0, last = 0, seen = true, drawn = "";

    function ease(from, to, at) {
      var t = Math.max(0, Math.min(1, (at - from) / (to - from)));
      return t * t * (3 - 2 * t);
    }
    function colours() {
      var style = getComputedStyle(root);
      ink = style.getPropertyValue("--ink").trim() || ink;
      go = style.getPropertyValue("--go").trim() || go;
    }
    // Where everything is, counted from the top left of the page.
    function build() {
      var box = loop.querySelector(".loop-art").getBoundingClientRect(), style = getComputedStyle(loop);
      var r = parseFloat(style.getPropertyValue("--r")), st = parseFloat(style.getPropertyValue("--station"));
      var w = root.clientWidth, h = Math.ceil(section.getBoundingClientRect().bottom + window.scrollY);
      if (!box.width || !r || !w || !h) return;
      // The words: a dot fades as it nears them. A line of words is measured by its words,
      // not by the row it sits in. An end's note changes, so its box is given room.
      var words = [];
      all(".top .brand, .top nav, .hero .eyebrow, .hero h1, .hero .end, .hero .lede, .hero .actions > :not([hidden]), .hero .fine").forEach(function (part) {
        var b = part.getBoundingClientRect();
        if (!part.matches(".brand, nav, .pill") && document.createRange) {
          var range = document.createRange();
          range.selectNodeContents(part);
          b = range.getBoundingClientRect();
        }
        if (!b.width || !b.height) return;
        var left = b.left, right = b.right;
        if (part.classList.contains("end")) {
          if (part.classList.contains("right")) left = Math.min(left, right - 190);
          else right = Math.max(right, left + 190);
        }
        words.push([Math.round(left + window.scrollX), Math.round(b.top + window.scrollY), Math.round(right + window.scrollX), Math.round(b.bottom + window.scrollY)]);
      });
      var key = [w, h, r, Math.round(box.left), Math.round(box.top + window.scrollY), Math.round(box.width), words.join()].join("/");
      if (key === drawn) return;
      drawn = key;
      width = w; height = h;
      ratio = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(w * ratio);
      canvas.height = Math.round(h * ratio);
      canvas.style.height = h + "px";

      // The loop is two half circles of radius r around a and b, joined by two straight edges.
      var pad = st * 1.9 + 2, y = box.top + window.scrollY + 22 + r;
      var ax = box.left + window.scrollX + pad + r, bx = box.right + window.scrollX - pad - r, straight = Math.max(0, bx - ax);
      dots = []; swell = [];
      // Where the loop is the small one under the headline, on a phone, there is no room
      // for its echo between the words: the sky stays clear.
      for (var k = 1; r >= 100 && k * GAP < FAR; k++) {
        var away = k * GAP, R = r + away, turn = Math.PI * R, around = 2 * straight + 2 * turn;
        var count = Math.round(around / STEP), fall = Math.pow(1 - away / FAR, 1.25);
        swell.push(0);
        for (var i = 0; i < count; i++) {
          var s = ((i + (k % 2) / 2) / count) * around, x, py, a;
          if (s < straight) { x = ax + s; py = y - R; }
          else if (s < straight + turn) { a = (s - straight) / R; x = bx + R * Math.sin(a); py = y - R * Math.cos(a); }
          else if (s < 2 * straight + turn) { x = bx - (s - straight - turn); py = y + R; }
          else { a = (s - 2 * straight - turn) / R; x = ax - R * Math.sin(a); py = y + R * Math.cos(a); }
          if (x < -4 || x > w + 4 || py < -4 || py > h + 4) continue;
          var clear = ease(h, h - 200, py);
          for (var n = 0; n < words.length && clear > 0.02; n++) {
            var b = words[n], dx = Math.max(b[0] - x, 0, x - b[2]), dy = Math.max(b[1] - py, 0, py - b[3]);
            clear *= ease(8, 44, Math.sqrt(dx * dx + dy * dy));
          }
          if (fall * clear > 0.02) dots.push({ x: x, y: py, k: k - 1, f: fall * clear });
        }
      }
      draw(performance.now());
      canvas.classList.add("up");
    }
    function draw(now) {
      var t = now / 1000, i, dot;
      // The swell: a soft band that leaves the loop and travels out, ring after ring.
      for (i = 0; i < swell.length; i++) {
        var wave = still ? 0.35 : 0.5 + 0.5 * Math.cos((2 * Math.PI * ((i + 1) * GAP - 30 * t)) / 330);
        swell[i] = 0.42 + 0.8 * wave * wave;
      }
      // The pointer is followed a little behind, and let go of slowly.
      close.x += (pointer.x - close.x) * 0.18;
      close.y += (pointer.y + window.scrollY - close.y) * 0.18;
      close.by += ((pointer.on ? 1 : 0) - close.by) * (pointer.on ? 0.1 : 0.05);
      var lit = [];
      pen.setTransform(ratio, 0, 0, ratio, 0, 0);
      pen.clearRect(0, 0, width, height);
      pen.fillStyle = ink;
      for (i = 0; i < dots.length; i++) {
        dot = dots[i];
        var alpha = 0.27 * dot.f * swell[dot.k], size = 1.2, x = dot.x, y = dot.y;
        if (close.by > 0.01) {
          var dx = x - close.x, dy = y - close.y, far = dx * dx + dy * dy;
          if (far < REACH * REACH) {
            far = Math.sqrt(far);
            var pull = ease(REACH, 0, far) * close.by * Math.min(1, dot.f * 3);
            // Forward, and a little aside, as if the pointer leaned on the sky.
            alpha += 0.3 * pull; size += 1.25 * pull;
            if (far > 0.5) { x += (dx / far) * 5 * pull; y += (dy / far) * 5 * pull; }
            if (pull > 0.05) lit.push(x, y, size, pull);
          }
        }
        pen.globalAlpha = alpha;
        pen.beginPath();
        pen.arc(x, y, size, 0, 6.2832);
        pen.fill();
      }
      // The nearest ones take the colour of what is live.
      pen.fillStyle = go;
      for (i = 0; i < lit.length; i += 4) {
        pen.globalAlpha = Math.min(1, lit[i + 3] * 0.85);
        pen.beginPath();
        pen.arc(lit[i], lit[i + 1], lit[i + 2], 0, 6.2832);
        pen.fill();
      }
      pen.globalAlpha = 1;
    }
    function tick(now) {
      frame = 0;
      if (!seen || document.hidden) return;
      // The swell alone is slow: half as many pictures do. With the pointer near, all of them.
      if (pointer.on || close.by > 0.01 || now - last > 30) { last = now; draw(now); }
      frame = requestAnimationFrame(tick);
    }
    function run() {
      if (still || frame || !seen || document.hidden) return;
      frame = requestAnimationFrame(tick);
    }

    colours();
    build();
    if ("ResizeObserver" in window) { var sizes = new ResizeObserver(build); sizes.observe(section); sizes.observe(loop); }
    window.addEventListener("resize", build);
    if (document.fonts && document.fonts.ready) document.fonts.ready.then(build);
    // The buttons under the headline settle once the release is known.
    if ("MutationObserver" in window) new MutationObserver(function () { drawn = ""; build(); }).observe(root, { attributes: true, attributeFilter: ["data-release", "data-theme"] });
    var scheme = window.matchMedia("(prefers-color-scheme: dark)");
    var recolour = function () { colours(); draw(performance.now()); };
    if (scheme.addEventListener) scheme.addEventListener("change", recolour);
    if (still) return;

    window.addEventListener("pointermove", function (event) {
      if (event.pointerType === "touch") return;
      if (!pointer.on && close.by < 0.02) { close.x = event.clientX; close.y = event.clientY + window.scrollY; }
      pointer.x = event.clientX; pointer.y = event.clientY;
      pointer.on = event.clientY + window.scrollY < height + REACH;
    }, { passive: true });
    root.addEventListener("pointerleave", function () { pointer.on = false; });
    window.addEventListener("blur", function () { pointer.on = false; });
    if ("IntersectionObserver" in window) {
      new IntersectionObserver(function (entries) { seen = entries[0].isIntersecting; run(); }).observe(canvas);
    }
    document.addEventListener("visibilitychange", run);
    run();
  }

  // Parts of a page come in as they are scrolled to: a short rise, once. What is already
  // on screen when the page opens stays where it is, and so does everything with Reduce
  // Motion, or in a browser that cannot say what is on screen.
  function arriving() {
    if (still || !("IntersectionObserver" in window)) return;
    var groups = ".story, .proofs, .downloads, .cards, .steps, .pair, .shots, .split, .path, .rows", parts = [];
    all(".band, .chapter").forEach(function (band) {
      all(":scope > *", band).forEach(function (part) {
        if (part.matches(groups)) parts = parts.concat(all(":scope > *", part));
        else parts.push(part);
      });
    });
    var edge = window.innerHeight * 0.94;
    parts = parts.filter(function (part) { return !part.hidden && part.getBoundingClientRect().top > edge; });
    if (!parts.length) return;
    function settle(part) {
      part.classList.remove("arrives", "here");
      part.style.transitionDelay = "";
    }
    var watch = new IntersectionObserver(function (entries) {
      var nth = 0;
      entries.forEach(function (entry) {
        if (!entry.isIntersecting) return;
        var part = entry.target, wait = Math.min(nth++, 5) * 70;
        watch.unobserve(part);
        part.style.transitionDelay = wait + "ms";
        part.classList.add("here");
        // Then it is an ordinary part of the page again, with its own way of moving.
        setTimeout(function () { settle(part); }, wait + 900);
      });
    }, { rootMargin: "0px 0px -48px 0px", threshold: 0.06 });
    parts.forEach(function (part) { part.classList.add("arrives"); watch.observe(part); });
    // Printing, or a jump to a part of the page by its name, must never find it hidden.
    window.addEventListener("beforeprint", function () { parts.forEach(settle); });
  }

  // A guide (servers/). Two ways to do one step become tabs. The list beside the chapters
  // says which one is being read. And a part that is folded away opens when a link, on
  // this page or another, names it or something inside it.
  function guide() {
    all("[data-ways]").forEach(function (group, g) {
      var panels = all(":scope > section", group);
      if (panels.length < 2) return;
      var bar = document.createElement("div");
      bar.className = "picker";
      bar.setAttribute("role", "tablist");
      bar.setAttribute("aria-label", group.dataset.ways);
      var tabs = panels.map(function (panel, i) {
        var name = panel.querySelector("h4"), tab = document.createElement("button");
        tab.type = "button";
        tab.id = "way-" + g + "-" + i;
        tab.setAttribute("role", "tab");
        tab.textContent = name ? name.textContent : "";
        if (name) name.hidden = true;
        panel.setAttribute("role", "tabpanel");
        panel.setAttribute("aria-labelledby", tab.id);
        bar.appendChild(tab);
        return tab;
      });
      function choose(n, focus) {
        tabs.forEach(function (tab, i) {
          tab.setAttribute("aria-selected", i === n ? "true" : "false");
          tab.tabIndex = i === n ? 0 : -1;
          panels[i].hidden = i !== n;
        });
        if (focus) tabs[n].focus();
      }
      tabs.forEach(function (tab, i) {
        tab.addEventListener("click", function () { choose(i); });
        tab.addEventListener("keydown", function (event) {
          var to = event.key === "ArrowRight" ? i + 1 : event.key === "ArrowLeft" ? i - 1 : null;
          if (to === null) return;
          event.preventDefault();
          choose((to + tabs.length) % tabs.length, true);
        });
      });
      group.insertBefore(bar, panels[0]);
      choose(0);
    });

    var links = all('.onpage a[href^="#"]'), chapters = links.map(function (link) { return document.getElementById(link.getAttribute("href").slice(1)); });
    if (links.length) {
      var asked = 0;
      var mark = function () {
        asked = 0;
        // The chapter being read is the last one whose heading has passed a third of the
        // way down the window; at the very end of the page it is the last one.
        var line = window.innerHeight * 0.34, at = 0;
        chapters.forEach(function (chapter, i) { if (chapter && chapter.getBoundingClientRect().top <= line) at = i; });
        if (window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 4) at = chapters.length - 1;
        links.forEach(function (link, i) {
          if (i === at) link.setAttribute("aria-current", "true");
          else link.removeAttribute("aria-current");
        });
      };
      window.addEventListener("scroll", function () { if (!asked) asked = requestAnimationFrame(mark); }, { passive: true });
      window.addEventListener("resize", mark);
      mark();
    }

    function unfold() {
      var name = decodeURIComponent(location.hash.slice(1)), target = name && document.getElementById(name);
      var fold = target && target.closest("details");
      if (!fold || fold.open) return;
      fold.open = true;
      target.scrollIntoView();
    }
    window.addEventListener("hashchange", unfold);
    unfold();
  }

  // Which app the person looking at this page most likely wants first. To look at the
  // page as another system sees it, add ?os=windows (or mac, linux, ios, android, other).
  function platform() {
    var asked = query.get("os");
    if (/^(mac|windows|linux|ios|android|other)$/.test(asked || "")) return asked;
    var agent = navigator.userAgent || "", name = navigator.platform || "";
    if (/iPhone|iPad|iPod/.test(agent) || (name === "MacIntel" && navigator.maxTouchPoints > 1)) return "ios";
    if (/Android/.test(agent)) return "android";
    if (/Mac/.test(name) || /Macintosh/.test(agent)) return "mac";
    if (/Win/.test(name) || /Windows/.test(agent)) return "windows";
    if (/Linux|X11/.test(name + agent) && !/CrOS/.test(agent)) return "linux";
    return "other";
  }

  // A release's files, by what each name ends with. A name is matched whole, so that
  // "linux-x86_64" does not stand for the package, the AppImage and the archive at once.
  var files = {
    mac: /^Farloop-.+\.dmg$/,
    windows: /^farloop-.+-windows-x64-setup\.exe$/,
    android: /^farloop-.+-android\.apk$/,
    "linux-x86_64-deb": /^farloop-.+-linux-x86_64\.deb$/,
    "linux-x86_64-rpm": /^farloop-.+-linux-x86_64\.rpm$/,
    "linux-x86_64-AppImage": /^farloop-.+-linux-x86_64\.AppImage$/,
    "linux-aarch64-deb": /^farloop-.+-linux-aarch64\.deb$/,
    "linux-aarch64-rpm": /^farloop-.+-linux-aarch64\.rpm$/,
    "linux-aarch64-AppImage": /^farloop-.+-linux-aarch64\.AppImage$/,
    // The command by itself, for servers.
    "command-linux-x86_64": /^farloop-.+-linux-x86_64\.tar\.gz$/,
    "command-linux-aarch64": /^farloop-.+-linux-aarch64\.tar\.gz$/,
    "command-macos": /^farloop-.+-macos\.tar\.gz$/,
  };
  function fileOf(release, kind) {
    var rule = files[kind];
    if (!rule || !release || !release.assets) return null;
    return release.assets.filter(function (asset) { return rule.test(asset.name); })[0] || null;
  }

  // A button either leads somewhere or says, dimmed, why it does not.
  function lead(button, href, words) {
    button.setAttribute("href", href);
    button.removeAttribute("aria-disabled");
    if (words) button.textContent = words;
  }
  function hold(button, words) {
    button.removeAttribute("href");
    button.setAttribute("aria-disabled", "true");
    button.textContent = words;
  }

  // The download buttons. In the page as written each one leads to the releases page.
  // `release.json`, written when the site is published (scripts/site-release.mjs), names
  // the latest release's files: with it the buttons download directly. With no release
  // yet they say "Coming soon", and the button at the top gives way to "See how it works".
  function downloads() {
    var primary = document.querySelector('[data-download="primary"]');
    var second = document.querySelector('[data-download="second"]');
    var line = document.querySelector("[data-version]");
    var here = platform();
    var names = { mac: "Mac", windows: "Windows", linux: "Linux", ios: "iPhone", android: "Android" };
    var waiting = primary || line || all("[data-asset], [data-unreleased], [data-released]").length;
    if (!waiting) return;

    all("[data-system]").forEach(function (card) { card.classList.toggle("yours", card.dataset.system === here); });
    // On a phone, the phone apps come first, this phone's own before the other.
    var shelf = document.querySelector(".downloads");
    if (shelf && (here === "ios" || here === "android")) {
      all(".card.phone", shelf)
        .sort(function (one, other) { return (one.dataset.system === here) - (other.dataset.system === here); })
        .forEach(function (card) { shelf.insertBefore(card, shelf.firstChild); });
    }
    // What each button says when it has something to give.
    all("[data-asset]").forEach(function (button) { if (!button.dataset.words) button.dataset.words = button.textContent.trim(); });

    // The stores, when their links are known. These do not wait for a release.
    var testflight = document.querySelector('[data-store="testflight"]');
    if (testflight && links.testflight) lead(testflight, links.testflight, "Get it on TestFlight");
    var play = document.querySelector('[data-store="play"]');
    if (play && links.play) {
      lead(play, links.play, "Get it on Google Play");
      delete play.dataset.asset;
      all("[data-apk]").forEach(function (words) { words.remove(); });
    }
    var brew = document.querySelector("[data-brew]");
    if (brew && links.brew) {
      brew.querySelector("[data-brew-line]").textContent = links.brew;
      brew.hidden = false;
    }

    // Linux: one of three packages, for one of two kinds of computer.
    var linux = document.querySelector('[data-system="linux"]');
    var machine = /aarch64|arm64|armv8/i.test((navigator.userAgent || "") + (navigator.platform || "")) ? "aarch64" : "x86_64";
    var release = null;
    function linuxKind() {
      var chosen = linux && linux.querySelector('input[name="linux-package"]:checked');
      return chosen ? chosen.value : "deb";
    }
    function showLinux() {
      if (!linux || !release || release.released === false) return;
      var button = linux.querySelector('[data-asset="linux"]'), kind = linuxKind();
      var file = fileOf(release, "linux-" + machine + "-" + kind);
      if (file) lead(button, file.url, "Download " + (kind === "AppImage" ? "the AppImage" : "the ." + kind));
      else hold(button, "Not in this release");
      var words = linux.querySelector("[data-machine]"), other = linux.querySelector("[data-machine-other]");
      if (words) words.textContent = machine === "x86_64" ? "For Intel or AMD." : "For Arm.";
      if (other) other.textContent = machine === "x86_64" ? "On Arm instead?" : "On Intel or AMD instead?";
    }
    if (linux) {
      if (/Fedora|Red Hat|CentOS|SUSE/i.test(navigator.userAgent || "")) {
        var rpm = linux.querySelector('input[name="linux-package"][value="rpm"]');
        if (rpm) rpm.checked = true;
      }
      all('input[name="linux-package"]', linux).forEach(function (input) { input.addEventListener("change", showLinux); });
      var other = linux.querySelector("[data-machine-other]");
      if (other) other.addEventListener("click", function () { machine = machine === "x86_64" ? "aarch64" : "x86_64"; showLinux(); });
      // Chrome can say what the processor is; most others cannot.
      if (navigator.userAgentData && navigator.userAgentData.getHighEntropyValues) {
        navigator.userAgentData.getHighEntropyValues(["architecture"]).then(function (values) {
          if (values.architecture === "arm" && here === "linux") { machine = "aarch64"; showLinux(); }
        }).catch(function () {});
      }
    }

    function settle(found) {
      release = found;
      var state = !release ? "unknown" : release.released === false ? "none" : "out";
      var version = release && release.tag ? "Version " + String(release.tag).replace(/^v/, "") : "";

      all("[data-unreleased]").forEach(function (part) { part.hidden = state !== "none"; });
      all("[data-released]").forEach(function (part) { part.hidden = state !== "out"; });

      // The cards.
      all("[data-asset]").forEach(function (button) {
        if (button === primary || state === "unknown") return;
        if (state === "none") return hold(button, "Coming soon");
        if (button.dataset.asset === "linux") return showLinux();
        var file = fileOf(release, button.dataset.asset);
        if (file) lead(button, file.url, button.dataset.words);
        else hold(button, button.dataset.missing || "Coming soon");
      });

      // The button at the top, for this visitor's system.
      if (primary) {
        var target = null;
        if (state === "out") {
          if (here === "mac" || here === "windows") target = fileOf(release, here);
          if (here === "android") target = links.play ? { url: links.play, words: "Get it on Google Play" } : fileOf(release, "android");
          if (here === "ios" && links.testflight) target = { url: links.testflight, words: "Get it on TestFlight" };
          if (here === "linux") target = { url: "#linux" };
        }
        if (state === "none") {
          // Nothing to offer yet: the other button becomes the one to press.
          primary.hidden = true;
          if (second) second.classList.remove("tonal");
        } else {
          primary.hidden = false;
          if (second) second.classList.add("tonal");
          if (state === "unknown" && names[here] && here !== "ios") lead(primary, releases, "Download for " + names[here]);
          else if (target) lead(primary, target.url, target.words || "Download for " + names[here]);
          else lead(primary, "#download", "See the downloads");
        }
      }
      if (line) {
        if (state === "none") line.textContent = "The first release is being prepared, so there is nothing to download yet.";
        else if (state === "out" && version) {
          var preview = here === "windows" || here === "linux" ? ", a preview on " + names[here] : "";
          line.textContent = version + preview + ". ";
          var more = document.createElement("a");
          more.href = "#download";
          more.textContent = "All downloads";
          line.appendChild(more);
        }
      }
      root.dataset.release = state;
    }

    fetch(new URL("release.json", home).href, { cache: "no-cache" })
      .then(function (answer) { return answer.ok ? answer.json() : null; })
      .then(settle)
      .catch(function () { settle(null); });
  }

  // "Copy" beside a command: it copies `data-copy`, says so for a moment, and goes back.
  function copying() {
    all("button[data-copy]").forEach(function (button) {
      var words = button.querySelector("span") || button, was = words.textContent, timer = 0;
      function say(text) {
        if (words.textContent === text) return;
        button.classList.add("swapping");
        setTimeout(function () { words.textContent = text; button.classList.remove("swapping"); }, still ? 0 : 130);
      }
      function copied() {
        say("Copied");
        clearTimeout(timer);
        timer = setTimeout(function () { say(was); }, 1800);
      }
      // The older way, for a browser that refuses the newer one.
      function byHand() {
        var area = document.createElement("textarea");
        area.value = button.dataset.copy;
        area.setAttribute("readonly", "");
        area.style.cssText = "position:fixed;top:0;left:0;opacity:0";
        document.body.appendChild(area);
        area.select();
        var done = false;
        try { done = document.execCommand("copy"); } catch (problem) {}
        area.remove();
        button.focus();
        if (done) copied();
      }
      button.addEventListener("click", function () {
        if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(button.dataset.copy).then(copied, byHand);
        else byHand();
      });
    });
  }

  realPictures();
  drawStill();
  hero();
  sky();
  downloads();
  copying();
  guide();
  arriving();
})();
