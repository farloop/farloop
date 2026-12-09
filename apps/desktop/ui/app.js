// Farloop's window: Home, Devices, Settings, pairing, adding a remote machine, and first
// run. What it shows and says is fixed by the desktop spec, which the Mac app follows
// too. It asks the app (src/commands.rs) for everything; it reaches nothing else.
//
// Motion follows DECISIONS.md 037: the window opens on things as they stand, a change
// that arrives while it is watched moves, and only the loop has motion of its own.
(function () {
  "use strict";

  var bridge = window.__TAURI__;
  var invoke = bridge.core.invoke;
  var listen = bridge.event.listen;
  var Loop = window.Farloop.Loop;
  var swap = window.Farloop.swap;
  var reduced = window.Farloop.reduced;
  var $ = function (id) { return document.getElementById(id); };
  var root = document.documentElement;

  // How long a sign-in waits for the phone, in seconds (the daemon's number).
  var PATIENCE = 600;
  // How long the loop shows how a sign-in ended.
  var SHOWS_THE_END = 2200;
  var RECENT_SHOWN = 6;

  var about = { system: "linux", computer: "This computer", this_computer: "this computer", version: "", first_run: { done: true, step: 5 } };
  var model = {
    status: null, // the daemon's last answer
    asked: false, // false until the daemon has answered once, or was given time to
    taken: 0, // when the last answer came
    ended: null, // the sign-in that was out a moment ago, while the loop shows how it ended
    chosen: null, // the setting the person has just chosen, until the daemon's answers show it
    settings: null,
    tab: "home",
    first: 0, // the step of first run on screen, 0 when first run is not
    watching: false,
  };
  var polling = 0, resting = 0, settingsPolling = 0;
  var listening = Promise.resolve(); // settled once the app's events are being heard

  // MARK: Small tools

  function still(change) {
    root.classList.add("still");
    change();
    void document.body.offsetHeight;
    root.classList.remove("still");
  }

  function say(text) {
    var spoken = $("spoken");
    if (spoken.textContent === text) spoken.textContent = "";
    setTimeout(function () { spoken.textContent = text; }, 30);
  }

  function fold(element, open) {
    element.classList.toggle("open", !!open);
  }

  // Sets text that may hold `code` between backticks.
  function rich(element, text) {
    if (element.wantedRich === text) return;
    element.wantedRich = text;
    element.textContent = "";
    text.split("`").forEach(function (part, index) {
      if (!part) return;
      if (index % 2) element.appendChild(document.createElement("code")).textContent = part;
      else element.appendChild(document.createTextNode(part));
    });
  }

  function problem(element, message) {
    element.textContent = message || "";
    element.hidden = !message;
  }

  // The host a phone connects to, without the rest of the address.
  function hostOf(address) {
    var rest = (address || "").split("://").pop();
    return rest.split("/")[0];
  }

  // One stage of a screen replaces another: the old one leaves, then the new one
  // settles in its place. Focus follows when it was inside the stage that left.
  function showStage(container, next, instant, entered) {
    var current = container.shownStage;
    if (current === next) return;
    container.shownStage = next;
    clearTimeout(container.staging);
    // Focus follows when it was inside the stage that left, or nowhere: someone using
    // the keyboard is then at the new stage's button and not back at the top.
    var active = document.activeElement;
    var hadFocus = !instant && ((current && current.contains(active)) || (container.followsFocus && (!active || active === document.body)));
    Array.prototype.forEach.call(container.children, function (child) {
      if (child !== current && child !== next && child.classList.contains("stage-like")) {
        child.hidden = true;
        child.classList.remove("leaving", "entering");
      }
    });
    function enter() {
      if (current) {
        current.hidden = true;
        current.classList.remove("leaving");
      }
      next.hidden = false;
      if (!instant) {
        next.classList.add("entering");
        void next.offsetWidth;
        next.classList.remove("entering");
      }
      if (hadFocus) focusInto(next);
      if (entered) entered();
    }
    if (!current || instant || current.hidden) return enter();
    current.classList.add("leaving");
    container.staging = setTimeout(enter, 120);
  }

  function focusInto(element) {
    var target = element.querySelector("input:not([hidden]), .pill:not(:disabled):not([hidden]), button:not(:disabled):not([hidden])");
    if (target) target.focus({ preventScroll: true });
  }

  // The ink pill under the chosen one of a few choices.
  function placeThumb(group, instant) {
    var thumb = group.querySelector(".thumb");
    var chosen = group.querySelector('[aria-selected="true"], [aria-checked="true"]');
    if (!chosen) return thumb.classList.remove("placed");
    var move = function () {
      thumb.style.width = chosen.offsetWidth + "px";
      thumb.style.transform = "translateX(" + chosen.offsetLeft + "px)";
      thumb.classList.add("placed");
    };
    if (instant || !thumb.classList.contains("placed")) {
      thumb.style.transition = "none";
      move();
      void thumb.offsetWidth;
      thumb.style.transition = "";
    } else {
      move();
    }
  }

  // Left and right move through a group of choices, as in any set of tabs or radio buttons.
  function arrows(group, choose) {
    group.addEventListener("keydown", function (event) {
      var step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
      if (!step) return;
      var buttons = Array.prototype.slice.call(group.querySelectorAll("button"));
      var at = buttons.indexOf(document.activeElement);
      if (at < 0) return;
      event.preventDefault();
      var next = buttons[(at + step + buttons.length) % buttons.length];
      next.focus();
      choose(next);
    });
  }

  // "2 min. ago", the way the phone apps and the Mac app write it.
  function ago(stamp) {
    var at = Date.parse(stamp);
    if (isNaN(at)) return "";
    var seconds = Math.max(0, (Date.now() - at) / 1000);
    if (seconds < 60) return "just now";
    if (seconds < 3600) return Math.floor(seconds / 60) + " min. ago";
    if (seconds < 86400) return Math.floor(seconds / 3600) + " hr. ago";
    var days = Math.floor(seconds / 86400);
    return days === 1 ? "1 day ago" : days + " days ago";
  }

  function day(stamp) {
    var at = Date.parse(stamp);
    if (isNaN(at)) return "";
    return new Intl.DateTimeFormat("en", { day: "numeric", month: "long", year: "numeric" }).format(at);
  }

  function look(result) {
    if (result === "accepted") return { sign: "check", tone: "good", word: "Signed in" };
    if (result === "denied") return { sign: "minus", tone: "", word: "Denied on the phone" };
    if (result === "expired") return { sign: "minus", tone: "", word: "Nobody answered" };
    if (result === "listener_gone") return { sign: "minus", tone: "", word: "Finished another way" };
    return { sign: "cross", tone: "bad", word: "Did not go through" };
  }

  function icon(name, size) {
    var svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("width", size);
    svg.setAttribute("height", size);
    svg.setAttribute("aria-hidden", "true");
    svg.appendChild(document.createElementNS("http://www.w3.org/2000/svg", "use")).setAttribute("href", "#sign-" + name);
    return svg;
  }

  // Draws a QR code from its rows of squares, with the quiet border the card gives it.
  function drawCode(element, squares) {
    element.textContent = "";
    if (!squares) return;
    var rows = squares.rows, size = rows.length, d = "";
    for (var y = 0; y < size; y++) {
      for (var x = 0; x < size; x++) {
        if (rows[y][x] !== "1") continue;
        var run = 1;
        while (x + run < size && rows[y][x + run] === "1") run++;
        d += "M" + x + " " + y + "h" + run + "v1h-" + run + "z";
        x += run - 1;
      }
    }
    var svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 " + size + " " + size);
    svg.setAttribute("shape-rendering", "crispEdges");
    svg.setAttribute("aria-hidden", "true");
    svg.appendChild(document.createElementNS("http://www.w3.org/2000/svg", "path")).setAttribute("d", d);
    element.appendChild(svg);
  }

  // A dialog comes up over the window and goes with the window's own kind of motion.
  function openDialog(dialog) {
    if (dialog.open) return;
    dialog.showModal();
    void dialog.offsetWidth;
    dialog.classList.add("shown");
  }
  function closeDialog(dialog) {
    if (!dialog.open) return;
    dialog.classList.remove("shown");
    setTimeout(function () { dialog.close(); }, reduced() ? 0 : 120);
  }

  // MARK: What the daemon says

  // Gives each row a name that lasts from one answer to the next, so that a row that is
  // new can be told from one that was there already.
  function read(answer) {
    if (!answer) return null;
    var seen = {};
    var identity = function () {
      var key = Array.prototype.join.call(arguments, " ");
      seen[key] = (seen[key] || 0) + 1;
      return seen[key] === 1 ? key : key + " #" + seen[key];
    };
    var now = Date.now();
    answer.waiting = (answer.waiting || []).map(function (login) {
      var left = Math.max(0, PATIENCE - (login.seconds || 0));
      return { id: identity("waiting", login.sign_in_host, login.cli), host: login.sign_in_host || "?", cli: login.cli || "?", expires: now + left * 1000 };
    });
    answer.recent = (answer.recent || []).map(function (login) {
      return { id: identity(login.at, login.sign_in_host, login.cli, login.result), at: login.at, host: login.sign_in_host || "?", cli: login.cli || "?", result: login.result };
    });
    answer.remotes = answer.remotes || [];
    return answer;
  }

  // Takes in the daemon's answer. `watched` is false when nobody can have been looking,
  // as when the window is about to be shown.
  function take(answer, watched) {
    var next = read(answer), old = model.status;
    watched = watched && model.asked && Date.now() - model.taken < 5000;
    model.taken = Date.now();

    if (next && model.chosen && Date.now() - model.chosen.at < 1500) next.policy = model.chosen.policy;
    else model.chosen = null;

    // The time left is counted in the window, second by second, to a moment worked out
    // from the daemon's whole seconds. That moment is kept, or the count would stutter.
    if (next && old) {
      next.waiting.forEach(function (login) {
        var before = old.waiting.filter(function (other) { return other.id === login.id; })[0];
        if (before && Math.abs(before.expires - login.expires) < 3000) login.expires = before.expires;
      });
    }
    // A sign-in that was out and is now the latest of the finished ones.
    var outcome = null;
    if (watched && old && old.waiting[0] && next && !next.waiting.length && next.recent[0]) {
      var latest = next.recent[0];
      if ((!old.recent[0] || old.recent[0].id !== latest.id) && latest.host === old.waiting[0].host) outcome = latest;
    }
    model.status = next;
    if (outcome) {
      model.ended = outcome;
      clearTimeout(resting);
      resting = setTimeout(function () {
        model.ended = null;
        render(true);
      }, SHOWS_THE_END);
    } else if (!next || next.waiting.length || !next.phone) {
      // Another sign-in has set out, or there is no loop to show it on.
      model.ended = null;
    }
    render(watched);
  }

  function refresh(watched) {
    return invoke("status").then(function (answer) {
      if (answer) model.asked = true;
      take(answer, watched);
    }, function () {
      take(null, watched);
    });
  }

  function watch(on) {
    clearInterval(polling);
    clearInterval(settingsPolling);
    model.watching = on;
    if (!on) return;
    polling = setInterval(function () { refresh(true); }, 2000);
    // The default browser can be changed from outside the app at any time.
    settingsPolling = setInterval(function () {
      if (model.tab === "settings" || model.first === 4) loadSettings();
    }, 2500);
  }

  // MARK: Home

  var homeLoop, policyButtons;

  function route(status) {
    if (status.tunnel) {
      if (status.tunnel.state === "up") return "in reach, through a tunnel";
      return status.tunnel.state === "failed" ? "tunnel is down" : "tunnel is starting";
    }
    return status.relay ? "in reach, through " + relayName(status) : "in reach";
  }

  // The daemon's reason, as a sentence.
  function explain(reason) {
    if (reason.indexOf("new address") >= 0) return "The tunnel got a new address when " + about.this_computer + " restarted. The phone finds it again once it scans a new code.";
    if (reason.indexOf("still starting") >= 0) return "The tunnel is starting. The phone can reach " + about.this_computer + " in a few seconds.";
    return reason.charAt(0).toUpperCase() + reason.slice(1) + (/[.!?]$/.test(reason) ? "" : ".");
  }

  function minutes(expires) {
    var left = Math.floor(Math.max(0, expires - Date.now()) / 60000);
    return left >= 2 ? left + " minutes left" : left === 1 ? "1 minute left" : "Less than a minute left";
  }

  // What Home shows: the loop, the headline, the line under it and the one button.
  function home(status) {
    var me = { name: about.computer, note: "" };
    if (!status) {
      if (!model.asked) return { loop: { stage: "searching", near: me, far: { name: "", note: "" }, spoken: "Farloop is starting." }, headline: "Starting", line: "" };
      return {
        loop: { stage: "ended", near: { name: about.computer, note: "Farloop is not running" }, far: { name: "", note: "" }, spoken: "Farloop is not running." },
        headline: "Not running", line: "Sign-ins open in the browser as usual.", action: "Start it", act: startDaemon,
      };
    }
    var phone = status.phone;
    if (!phone) {
      return {
        loop: { stage: "pairing", near: me, far: { name: "No phone yet", note: "sign-ins stay on " + about.this_computer }, spoken: "Not joined with a phone yet." },
        headline: "Pair your phone.", line: "A tool's sign-in can then reach you when you are away.", action: "Pair a phone…", act: function () { openPairing(false); },
      };
    }
    if (model.ended) {
      // A sign-in has just come back, or will not: the loop shows which, for a moment.
      var ended = model.ended, went = ended.result === "accepted";
      return {
        loop: { stage: went ? "closed" : "ended", near: { name: about.computer, note: ended.cli }, far: { name: phone, note: ended.host }, spoken: went ? "The loop is closed. Signed in." : "The sign-in did not come back." },
        headline: look(ended.result).word, line: "Sign-in at " + ended.host + ", asked for by " + ended.cli + ".", settings: true,
      };
    }
    if (status.phone_problem) {
      var reason = status.phone_problem, moved = reason.indexOf("new address") >= 0;
      var why = moved ? "tunnel address changed" : reason.indexOf("starting") >= 0 ? "tunnel is starting" : "tunnel is down";
      return {
        loop: { stage: "broken", near: me, far: { name: phone, note: why, warm: true }, spoken: phone + " is out of reach." },
        headline: "Phone out of reach", line: explain(reason), action: moved ? "Show a new code…" : "", act: function () { openPairing(false); }, settings: true,
      };
    }
    var login = status.waiting[0];
    if (login) {
      return {
        loop: { stage: "out", expires: login.expires, near: { name: about.computer, note: login.cli }, far: { name: phone, note: login.host + " is with it" }, spoken: "A sign-in is with " + phone + ". " + minutes(login.expires) + "." },
        headline: "Waiting for your phone", line: login.cli + " wants to sign in at " + login.host + ".", settings: true,
      };
    }
    var line = status.policy === "local" ? "Nothing goes to the phone while this is set to Never."
      : status.policy === "phone" ? "The next time a tool asks you to sign in, " + phone + " will ask you."
      : "The next time a tool asks you to sign in while you are away, " + phone + " will ask you.";
    return { loop: { stage: "idle", near: me, far: { name: phone, note: route(status) }, spoken: phone + " is in reach." }, headline: "Watching for sign-ins", line: line, settings: true };
  }

  var POLICY = {
    auto: "Sign-ins go to the phone when the screen is locked or {computer} has been idle for a minute.",
    phone: "Every sign-in goes to the phone.",
    local: "Every sign-in opens in the browser on {computer}.",
  };

  var homeAct = null, spokenHeadline = "";

  function renderHome(moves) {
    var status = model.status, view = home(status);
    homeLoop.show(view.loop, !moves);
    swap($("home-headline"), view.headline, !moves);
    swap($("home-line"), view.line, !moves);
    if (moves && view.headline !== spokenHeadline && model.tab === "home" && !model.first) say(view.headline + ". " + view.line);
    spokenHeadline = view.headline;

    homeAct = view.act || null;
    if (view.action) $("home-action").textContent = view.action;
    fold($("home-action-fold"), !!view.action);
    fold($("home-policy-fold"), !!view.settings);
    if (!status) return;

    policyButtons.forEach(function (button) {
      var on = button.dataset.policy === status.policy;
      button.setAttribute("aria-checked", on ? "true" : "false");
      button.tabIndex = on ? 0 : -1;
    });
    placeThumb($("policy"), !moves);
    swap($("policy-detail"), (POLICY[status.policy] || "").replace("{computer}", about.this_computer), !moves);

    // Recent: a new row fades in at the top while the others make room.
    var list = $("recent"), shown = {};
    Array.prototype.forEach.call(list.children, function (row) { shown[row.dataset.id] = row; });
    var rows = status.recent.slice(0, RECENT_SHOWN).map(function (login) {
      var row = shown[login.id];
      if (!row) {
        var style = look(login.result);
        row = document.createElement("li");
        row.dataset.id = login.id;
        var sign = document.createElement("span");
        sign.className = "sign " + style.tone;
        sign.appendChild(icon(style.sign, 16));
        var words = document.createElement("div");
        words.appendChild(document.createElement("b")).textContent = login.host;
        var what = words.appendChild(document.createElement("span"));
        what.className = "what";
        what.textContent = style.word + " · " + login.cli;
        row.appendChild(sign);
        row.appendChild(words);
        row.appendChild(document.createElement("time"));
        if (moves) row.classList.add("entering");
      }
      row.lastChild.textContent = ago(login.at);
      delete shown[login.id];
      return row;
    });
    Object.keys(shown).forEach(function (id) { list.removeChild(shown[id]); });
    rows.forEach(function (row, index) {
      if (list.children[index] !== row) list.insertBefore(row, list.children[index] || null);
    });
    void list.offsetWidth;
    rows.forEach(function (row) { row.classList.remove("entering"); });
    $("recent-empty").hidden = rows.length > 0;
  }

  function startDaemon() {
    invoke("start_daemon").then(function () { setTimeout(function () { refresh(true); }, 800); });
  }

  function choosePolicy(button) {
    var policy = button.dataset.policy;
    if (!model.status || model.status.policy === policy) return;
    // Shown at once, then the daemon is told.
    model.chosen = { policy: policy, at: Date.now() };
    model.status.policy = policy;
    render(true);
    invoke("set_policy", { policy: policy }).then(function () { refresh(true); }, function () { model.chosen = null; refresh(true); });
  }

  // MARK: Devices

  // The relay by the name a person knows it under: Farloop's own, or the host of theirs.
  function relayName(status) {
    return status.relay_is_default ? "Farloop's relay" : hostOf(status.relay);
  }

  function renderDevices(moves) {
    var status = model.status, phone = status && status.phone;
    swap($("phone-name"), phone || "No phone yet", !moves);
    var how = "";
    if (phone) how = status.tunnel ? "Through a tunnel from " + about.this_computer : status.relay ? "Through " + relayName(status) : "";
    else if (!status && model.asked) how = "Farloop is not running.";
    swap($("phone-route"), how, !moves);
    $("phone-pair").textContent = phone ? "Pair another phone…" : "Pair a phone…";
    $("phone-pair").className = phone ? "pill tonal" : "pill";
    $("phone-pair").disabled = !status;
    $("phone-forget").hidden = !phone;

    var list = $("remotes"), remotes = (status && status.remotes) || [], shown = {};
    Array.prototype.forEach.call(list.children, function (row) { shown[row.dataset.id] = row; });
    remotes.forEach(function (remote, index) {
      var row = shown[remote.id];
      if (!row) {
        row = document.createElement("li");
        row.dataset.id = remote.id;
        var words = document.createElement("div");
        words.appendChild(document.createElement("b")).textContent = remote.name;
        var added = words.appendChild(document.createElement("span"));
        added.className = "fine";
        added.textContent = remote.added ? "Added " + day(remote.added) : "";
        var remove = document.createElement("button");
        remove.type = "button";
        remove.className = "pill tonal small";
        remove.textContent = "Remove from list";
        remove.setAttribute("aria-label", "Remove " + remote.name + " from list");
        remove.addEventListener("click", function () {
          remove.disabled = true;
          invoke("forget_remote", { id: remote.id }).then(function () { problem($("remotes-problem"), ""); return refresh(true); }, function (message) {
            remove.disabled = false;
            problem($("remotes-problem"), String(message));
          });
        });
        row.appendChild(words);
        row.appendChild(remove);
      }
      delete shown[remote.id];
      if (list.children[index] !== row) list.insertBefore(row, list.children[index] || null);
    });
    Object.keys(shown).forEach(function (id) { list.removeChild(shown[id]); });
    list.hidden = !remotes.length;
    $("remotes-hint").hidden = !remotes.length;
    $("remote-add").disabled = !status;
  }

  // MARK: Settings

  function loadSettings() {
    return invoke("settings").then(function (settings) {
      model.settings = settings;
      renderSettings();
      return settings;
    }, function () { return model.settings; });
  }

  function browserName() {
    var browser = model.settings && model.settings.browser;
    return (browser && browser.chosen_name) || "";
  }

  function renderSettings() {
    var settings = model.settings, status = model.status;
    $("version").textContent = "Farloop " + ((status && status.version) || about.version);
    $("connection-line").textContent = !status ? "Farloop is not running." : status.tunnel ? "A tunnel from " + about.this_computer : status.relay && !status.relay_is_default ? "The relay at " + hostOf(status.relay) : "Farloop's relay";
    $("connection-change").disabled = !status;
    if (!settings) return;

    var browser = settings.browser, name = browser.chosen_name;
    var action = $("browser-action");
    if (!browser.available) {
      rich($("browser-line"), "Farloop only sees sign-ins from commands you start with `farloop run`. This version cannot be the default browser on this system yet.");
      action.hidden = true;
    } else if (browser.is_default) {
      rich($("browser-line"), "Farloop is the default browser. Your links still open in " + (name || "your browser") + ".");
      action.textContent = "Make " + (name || "another browser") + " the default browser again…";
      action.className = "pill tonal";
      action.hidden = !name;
    } else {
      rich($("browser-line"), "Farloop only sees sign-ins from commands you start with `farloop run`.");
      action.textContent = "Make Farloop the default browser…";
      action.className = "pill";
      action.hidden = false;
    }
    action.parentNode.hidden = action.hidden;
    var choices = $("browsers");
    var listed = browser.browsers.map(function (item) { return item.id; }).join("\n");
    if (choices.listed !== listed) {
      choices.listed = listed;
      choices.textContent = "";
      browser.browsers.forEach(function (item) {
        var button = document.createElement("button");
        button.type = "button";
        button.setAttribute("role", "radio");
        button.dataset.id = item.id;
        button.textContent = item.name;
        button.addEventListener("click", function () { chooseBrowser(button); });
        choices.appendChild(button);
      });
    }
    Array.prototype.forEach.call(choices.children, function (button) {
      var on = button.dataset.id === browser.chosen;
      button.setAttribute("aria-checked", on ? "true" : "false");
      button.tabIndex = on || (!browser.chosen && button === choices.firstChild) ? 0 : -1;
    });
    $("browser-choice").hidden = !browser.available || !browser.browsers.length;

    $("login-switch").setAttribute("aria-checked", settings.open_at_login ? "true" : "false");
    var command = settings.command;
    if (!$("command-line").said) rich($("command-line"), command.on_path ? "A terminal finds it: try `farloop status`." : "A terminal does not find it yet.");
    $("command-action").textContent = command.offer || "";
    $("command-actions").hidden = command.on_path || !command.offer || !!$("command-line").said;
    $("quit").hidden = settings.tray;

    // First run, step 4, says the same thing in its own words.
    rich($("first-browser-line"), browser.available
      ? "Tools open a web page to sign you in. To see that page, Farloop has to be the default browser. Your links still open in " + (name || "your browser") + ", as before."
      : "Tools open a web page to sign you in. This version cannot be the default browser on this system yet. Until it can, start a tool with `farloop run` and its sign-in goes through Farloop.");
    $("first-browser-action").textContent = browser.available ? "Make Farloop the default browser…" : "Continue";
    $("first-browser-skip").hidden = !browser.available;
  }

  function chooseBrowser(button) {
    invoke("choose_browser", { id: button.dataset.id }).then(function (settings) {
      model.settings = settings;
      problem($("browser-problem"), "");
      renderSettings();
    }, function (message) { problem($("browser-problem"), String(message)); });
  }

  function changeDefault() {
    var browser = model.settings && model.settings.browser;
    if (!browser) return;
    var action = $("browser-action");
    // Marked busy and not switched off: a button that is switched off loses the
    // keyboard's place.
    if (action.getAttribute("aria-busy") === "true") return;
    action.setAttribute("aria-busy", "true");
    invoke(browser.is_default ? "give_back_default_browser" : "make_default_browser").then(function (settings) {
      model.settings = settings;
      problem($("browser-problem"), "");
    }, function (message) {
      problem($("browser-problem"), String(message));
    }).then(function () {
      action.removeAttribute("aria-busy");
      renderSettings();
      say($("browser-line").textContent);
    });
  }

  // MARK: Pairing
  //
  // The same stages as the Mac's pairing window, with the same words. One is built for
  // the dialog and one for step 3 of first run.

  var pairings = [];

  function Pairing(host, first) {
    var self = this;
    this.host = host;
    this.first = first;
    this.round = -1;
    this.active = false;
    this.left = 0;
    this.counting = 0;
    host.classList.add("stages");
    host.followsFocus = true;
    var stage = function (name) {
      var element = document.createElement("div");
      element.className = "stage stage-like";
      element.dataset.stage = name;
      element.hidden = true;
      host.appendChild(element);
      return element;
    };
    var add = function (parent, tag, className, text) {
      var element = parent.appendChild(document.createElement(tag));
      if (className) element.className = className;
      if (text) element.textContent = text;
      return element;
    };
    var button = function (parent, className, text, act) {
      var element = add(parent, "button", className, text);
      element.type = "button";
      element.addEventListener("click", act);
      return element;
    };
    this.stages = {};

    // Choosing how the phone connects.
    var choosing = (this.stages.choosing = stage("choosing"));
    add(choosing, "h1", "display", "How should your phone reach " + about.this_computer + "?");
    var ours = add(choosing, "div", "card");
    add(ours, "b", "", "Through Farloop's relay");
    add(ours, "p", "fine", "Nothing to set up. The relay passes sealed messages between " + about.this_computer + " and your phone, and can read none of them.");
    // An empty address means the default, and switches a tunnel off.
    button(ours, "pill", "Use Farloop's relay", function () { self.useRelay(""); });
    var tunnel = add(choosing, "div", "card");
    add(tunnel, "b", "", "Through a tunnel from " + about.this_computer);
    rich(add(tunnel, "p", "fine"), "No relay at all. It needs the free `cloudflared` program, and the phone hears of a request only while Farloop is open on it.");
    button(tunnel, "pill tonal", "Use a tunnel", function () { self.ask(true); });
    var relay = add(choosing, "div", "card");
    add(relay, "b", "", "Through a relay of your own");
    add(relay, "p", "fine", "A server you or your team run.");
    var enter = button(relay, "pill tonal", "Enter its address…", function () {
      enter.hidden = true;
      form.hidden = false;
      field.focus();
    });
    var form = add(relay, "form", "card-form");
    form.hidden = true;
    var field = add(form, "input", "field mono");
    field.type = "text";
    field.placeholder = "wss://relay.example.com/v1";
    field.setAttribute("aria-label", "The relay's address");
    field.autocomplete = "off";
    field.spellcheck = false;
    var use = add(form, "button", "pill tonal", "Use this relay");
    use.type = "submit";
    use.disabled = true;
    field.addEventListener("input", function () { use.disabled = !field.value.trim(); });
    form.addEventListener("submit", function (event) {
      event.preventDefault();
      if (field.value.trim()) self.useRelay(field.value);
    });

    // Waiting for the code.
    var preparing = (this.stages.preparing = stage("preparing"));
    this.waitingLoop = new Loop(add(preparing, "div"), { height: 56 });
    this.message = add(preparing, "h1", "display");
    this.takes = add(preparing, "p", "lede", "This takes about ten seconds.");

    // The code.
    var code = (this.stages.code = stage("code"));
    add(code, "h1", "display", first ? "Pair your phone." : "Close the first loop.");
    this.code = add(code, "div", "code");
    this.code.setAttribute("role", "img");
    this.code.setAttribute("aria-label", "Pairing code. Scan it with Farloop on your phone.");
    this.codeLoop = new Loop(add(code, "div"), { height: 44 });
    var clock = add(code, "p", "fine clock");
    clock.appendChild(document.createTextNode("This code works for "));
    this.clock = add(clock, "b");

    // How it ended.
    var paired = (this.stages.paired = stage("paired"));
    this.pairedLoop = new Loop(add(paired, "div"), { height: 56 });
    this.pairedHeadline = add(paired, "h1", first ? "display" : "display huge", "Paired.");
    this.pairedNote = add(paired, "p", "lede");
    this.hostedNote = add(paired, "p", "notice plain", "The phone reaches " + about.this_computer + " through the tunnel, and hears of a request while Farloop is open on it. After " + about.this_computer + " restarts, the tunnel has a new address: show the phone a new code then.");
    this.done = button(add(paired, "div", "actions stacked"), "pill", first ? "Continue" : "Done", function () { self.finish(); });

    var failed = (this.stages.failed = stage("failed"));
    this.failedLoop = new Loop(add(failed, "div"), { height: 56 });
    this.failedHeadline = add(failed, "h1", "display");
    this.failedNote = add(failed, "p", "lede");
    this.failedNote.setAttribute("role", "alert");
    var line = (this.copyLine = add(failed, "div", "copyline"));
    this.copyText = add(line, "span");
    this.copyButton = button(line, "pill tonal small", "Copy", function () {
      invoke("copy_hint", { what: "cloudflared" }).then(function () { flash(self.copyButton, "Copied"); }, function () {});
    });
    var after = add(failed, "div", "actions stacked");
    this.again = button(after, "pill", "Try again", function () { self.begin(); });
    this.another = button(after, "link", "Connect another way…", function () { self.choose(); });

    pairings.push(this);
  }

  Pairing.prototype.stage = function (name, instant) {
    this.shown = name;
    showStage(this.host, this.stages[name], instant);
    clearInterval(this.counting);
  };

  // Opens the first stage: the choice of a way to connect when none is set, a pairing
  // code otherwise.
  Pairing.prototype.begin = function (instant) {
    var self = this;
    this.claim();
    this.prepare("Asking for a pairing code…", instant);
    var mine = this.token;
    invoke("status").then(function (status) {
      if (mine !== self.token) return;
      if (!status) return self.fail("Farloop is not running. Start it from the Home tab and try again.");
      if (!status.relay && !status.tunnel) self.choose();
      else self.ask(false);
    }, function () { if (mine === self.token) self.fail("Farloop did not answer."); });
  };

  // Makes this the one pairing that listens, and abandons what was on screen.
  Pairing.prototype.claim = function () {
    pairings.forEach(function (other) { other.active = false; });
    this.active = true;
    this.round = -1;
    this.token = {};
  };

  Pairing.prototype.prepare = function (message, instant) {
    var near = { name: about.computer, note: "" }, far = { name: "Your phone", note: "" };
    this.waitingLoop.show({ stage: "searching", near: near, far: far, spoken: "Waiting." }, true);
    swap(this.message, message, instant || this.shown !== "preparing");
    this.takes.hidden = message.indexOf("tunnel") < 0;
    this.stage("preparing", instant);
  };

  // Asks the daemon for a pairing code. With `tunnel`, pairing is first switched to a
  // tunnel from this computer.
  Pairing.prototype.ask = function (tunnel) {
    var self = this;
    this.claim();
    this.prepare(tunnel ? "Opening a tunnel to " + about.this_computer + "…" : "Asking for a pairing code…");
    var mine = this.token;
    invoke("pair_start", { tunnel: tunnel }).then(function (round) { if (mine === self.token) self.round = round; });
  };

  Pairing.prototype.useRelay = function (address) {
    var self = this;
    this.claim();
    this.prepare("Asking for a pairing code…");
    var mine = this.token;
    invoke("pair_with_relay", { address: address }).then(function (round) { if (mine === self.token) self.round = round; });
  };

  // Goes back to the choice of how the phone connects.
  Pairing.prototype.choose = function (instant) {
    this.claim();
    invoke("pair_cancel");
    this.stage("choosing", instant);
  };

  // Abandons whatever is on screen: a late answer for it is ignored from now on.
  Pairing.prototype.abandon = function () {
    if (!this.active) return;
    this.active = false;
    this.round = -1;
    this.token = {};
    clearInterval(this.counting);
    if (this.shown !== "paired") invoke("pair_cancel");
  };

  Pairing.prototype.take = function (event) {
    // The round is told by the answer to `pair_start`, which can arrive after the
    // first event: an event for a later round than the one known is this one's too.
    if (!this.active || (this.round >= 0 && event.round !== this.round)) return;
    var self = this, near = about.computer;
    if (event.stage === "preparing") return this.prepare(event.message);
    if (event.stage === "code") {
      drawCode(this.code, event.squares);
      this.hosted = event.hosted;
      this.codeLoop.show({ stage: "pairing", near: { name: near, note: event.hosted ? event.host : "through " + event.host }, far: { name: "Your phone", note: "scan with Farloop" }, spoken: "Not joined with a phone yet." }, true);
      this.stage("code");
      this.expires = Date.now() + event.seconds * 1000;
      this.count(true);
      this.counting = setInterval(function () { self.count(false); }, 250);
      say("A pairing code is on screen. Scan it with Farloop on your phone.");
      return;
    }
    if (event.stage === "paired") {
      var far = { name: event.phone, note: event.hosted ? "in reach, through a tunnel" : "in reach" };
      // The first loop closes: out to the phone and back.
      this.pairedLoop.show({ stage: "pairing", near: { name: near, note: "" }, far: far, spoken: "Paired with " + event.phone + "." }, true);
      setTimeout(function () { self.pairedLoop.show({ stage: "idle", near: { name: near, note: "" }, far: far }); }, reduced() ? 0 : 320);
      this.pairedHeadline.textContent = this.first ? "Paired with " + event.phone + "." : "Paired.";
      this.pairedNote.textContent = "Sign-in requests go to " + event.phone + " when you are away from " + about.this_computer + ".";
      this.hostedNote.hidden = !event.hosted;
      this.stage("paired");
      say("Paired with " + event.phone + ".");
      refresh(true);
      if (this.onPaired) this.onPaired(event.phone);
      return;
    }
    this.fail(event.message || "Pairing did not work.");
  };

  Pairing.prototype.fail = function (message) {
    var self = this;
    var missing = message.indexOf("cloudflared is not installed") >= 0, expired = message.indexOf("expired") >= 0;
    this.failedLoop.show({ stage: "pairing", near: { name: about.computer, note: "" }, far: { name: "Your phone", note: "" }, spoken: "Pairing did not work." }, true);
    setTimeout(function () { self.failedLoop.show({ stage: "ended", near: { name: about.computer, note: "" }, far: { name: "Your phone", note: "" } }); }, reduced() ? 0 : 320);
    this.failedHeadline.textContent = expired ? "The code expired." : missing ? "cloudflared is not installed." : "Pairing did not work.";
    this.copyLine.hidden = true;
    if (missing) {
      rich(this.failedNote, "The tunnel is opened by Cloudflare's free `cloudflared` program. Install it, then try again.");
      invoke("cloudflared_hint").then(function (line) {
        if (!line) return rich(self.failedNote, "The tunnel is opened by Cloudflare's free `cloudflared` program. Install it from your distribution or from pkg.cloudflare.com, then try again.");
        rich(self.failedNote, "The tunnel is opened by Cloudflare's free `cloudflared` program. Install it, then try again:");
        self.copyText.textContent = line;
        self.copyLine.hidden = false;
      }, function () {});
    } else {
      this.failedNote.textContent = expired ? "" : message.charAt(0).toUpperCase() + message.slice(1) + (/[.!?]$/.test(message) ? "" : ".");
    }
    this.failedNote.hidden = expired;
    this.again.textContent = expired ? "Show a new code" : "Try again";
    this.another.hidden = expired;
    this.stage("failed");
  };

  Pairing.prototype.count = function (first) {
    var left = Math.max(0, Math.round((this.expires - Date.now()) / 1000));
    var text = Math.floor(left / 60) + ":" + ("0" + (left % 60)).slice(-2);
    this.clock.classList.toggle("low", left < 30);
    if (this.clock.textContent !== text) this.clock.textContent = text;
  };

  Pairing.prototype.finish = function () {
    this.active = false;
    if (this.onDone) this.onDone();
  };

  function flash(button, text) {
    var before = button.dataset.label || button.textContent;
    button.dataset.label = before;
    button.textContent = text;
    say(text + ".");
    clearTimeout(button.flashing);
    button.flashing = setTimeout(function () { button.textContent = before; }, 1800);
  }

  var dialogPairing, firstPairing;

  // `choosing` opens on the choice of how the phone connects, whatever is set now.
  function openPairing(choosing) {
    openDialog($("pair-dialog"));
    if (choosing) dialogPairing.choose(true);
    else dialogPairing.begin(true);
  }

  function closePairing() {
    dialogPairing.abandon();
    closeDialog($("pair-dialog"));
  }

  // MARK: Adding a remote machine

  var remote = { round: -1, name: "", loop: null, token: null };

  function remoteStage(name, instant) {
    var stages = $("remote-stages");
    showStage(stages, stages.querySelector('[data-stage="' + name + '"]'), instant);
    remote.shown = name;
  }

  function openRemote() {
    $("remote-name").value = "";
    $("remote-continue").disabled = true;
    remote.round = -1;
    remoteStage("name", true);
    openDialog($("remote-dialog"));
    $("remote-name").focus();
  }

  function askRemote() {
    var name = $("remote-name").value.trim();
    if (!name) return;
    remote.name = name;
    remote.round = -1;
    var mine = (remote.token = {});
    var phone = (model.status && model.status.phone) || "your phone";
    $("remote-asking-title").textContent = "Approve on " + phone + ".";
    remote.loop.show({ stage: "searching", near: { name: about.computer, note: "" }, far: { name: phone, note: "" }, spoken: "Waiting for " + phone + "." }, true);
    remoteStage("asking");
    invoke("remote_start", { name: name }).then(function (round) {
      if (mine === remote.token) remote.round = round;
    }, function (message) {
      if (mine === remote.token) failRemote(String(message));
    });
  }

  function takeRemote(event) {
    if (!$("remote-dialog").open || (remote.round >= 0 && event.round !== remote.round)) return;
    if (event.stage === "asking") {
      $("remote-asking-title").textContent = "Approve on " + event.phone + ".";
      remote.loop.show({ stage: "out", expires: Date.now() + event.seconds * 1000, near: { name: about.computer, note: remote.name }, far: { name: event.phone, note: "waiting for your tap" }, spoken: "The question is with " + event.phone + "." });
      say("Approve on " + event.phone + ". Open Farloop on your phone and tap Add.");
      return;
    }
    if (event.stage === "key") {
      $("remote-key-title").textContent = "Run this on each machine.";
      $("remote-lines").textContent = event.install + "\nfarloop join " + event.shown;
      $("remote-warning").textContent = "This key is shown once, and it sets up every machine you add as " + event.name + ". Treat it like a password: whoever has it can ask your phone to sign in as " + event.name + ".";
      problem($("remote-copy-problem"), "");
      remoteStage("key");
      say("Run this on each machine. The key is shown once.");
      refresh(true);
      return;
    }
    failRemote(event.message || "That did not work.");
  }

  function failRemote(message) {
    $("remote-problem").textContent = message;
    remoteStage("failed");
  }

  function closeRemote() {
    remote.token = {};
    remote.round = -1;
    invoke("remote_cancel");
    $("remote-lines").textContent = "";
    closeDialog($("remote-dialog"));
  }

  function copyRemote() {
    invoke("remote_copy").then(function () {
      flash($("remote-copy"), "Copied");
    }, function () {
      // The clipboard refused. The key is shown whole, once, for selecting by hand.
      invoke("remote_reveal").then(function (key) {
        $("remote-lines").textContent = $("remote-lines").textContent.split("\n")[0] + "\nfarloop join " + key;
        problem($("remote-copy-problem"), "Copying did not work. Select the two lines and copy them yourself.");
      }, function (message) { problem($("remote-copy-problem"), String(message)); });
    });
  }

  // MARK: First run

  function firstStage(step, instant) {
    model.first = step;
    var stages = $("first-stages");
    showStage(stages, stages.querySelector('[data-step="' + step + '"]'), instant);
    var dots = $("first-dots");
    dots.setAttribute("aria-label", "Step " + step + " of 5");
    Array.prototype.forEach.call(dots.children, function (dot, index) { dot.classList.toggle("now", index === step - 1); });
    invoke("set_first_run", { step: step, done: false });
    if (step === 3) {
      if (model.status && model.status.phone) return firstStage(4, instant);
      firstPairing.begin(instant);
    } else {
      firstPairing.abandon();
    }
    if (step === 4) loadSettings();
    var title = stages.querySelector('[data-step="' + step + '"] h1');
    if (!instant && title) say(title.textContent);
  }

  function finishFirstRun() {
    invoke("set_first_run", { step: 5, done: true });
    about.first_run.done = true;
    model.first = 0;
    $("tabs").hidden = false;
    // The keyboard goes to the tabs: the button it was on is gone.
    selectTab("home", true, true);
    placeThumb($("tabs"), true);
  }

  // First run shows when it was never finished and no phone is paired. Someone who
  // already paired a phone, from the command line say, never sees it.
  function startFirstRun() {
    var run = about.first_run;
    if (!run || run.done) return false;
    var paired = !!(model.status && model.status.phone);
    if (run.step === 0 && paired) {
      invoke("set_first_run", { step: 5, done: true });
      return false;
    }
    var step = Math.max(1, run.step);
    if (step <= 3 && paired) step = 4;
    $("tabs").hidden = true;
    showStage($("main"), $("first-run"), true);
    firstStage(step, true);
    return true;
  }

  // MARK: Tabs and the whole window

  function selectTab(name, focus, instant) {
    model.tab = name;
    Array.prototype.forEach.call($("tabs").querySelectorAll("button"), function (tab) {
      var on = tab.dataset.tab === name;
      tab.setAttribute("aria-selected", on ? "true" : "false");
      tab.tabIndex = on ? 0 : -1;
      if (on && focus) tab.focus();
    });
    placeThumb($("tabs"), instant);
    showStage($("main"), $("panel-" + name), instant, function () {
      $("main").scrollTop = 0;
      // Measured again now that it is on screen.
      placeThumb($("policy"), true);
    });
    if (name === "settings") loadSettings();
  }

  function render(moves) {
    var draw = function () {
      renderHome(moves);
      renderDevices(moves);
      renderSettings();
    };
    if (moves) draw();
    else still(draw);
  }

  function wire() {
    homeLoop = new Loop($("home-loop"), { height: 64 });
    new Loop($("first-loop"), { height: 44, labels: false }).show({ stage: "out", spoken: "A sign-in goes out to the phone." }, true);
    new Loop($("last-loop"), { height: 44, labels: false }).show({ stage: "closed", spoken: "The loop is closed." }, true);
    remote.loop = new Loop($("remote-loop"), { height: 56 });
    policyButtons = Array.prototype.slice.call($("policy").querySelectorAll("button"));
    Array.prototype.forEach.call(document.querySelectorAll("main > section"), function (section) { section.classList.add("stage-like"); });
    Array.prototype.forEach.call(document.querySelectorAll(".stages > .stage"), function (stage) { stage.classList.add("stage-like"); });
    $("main").shownStage = $("panel-home");
    $("first-stages").followsFocus = true;
    $("remote-stages").followsFocus = true;

    dialogPairing = new Pairing($("dialog-pairing"), false);
    dialogPairing.onDone = closePairing;
    firstPairing = new Pairing($("first-pairing"), true);
    firstPairing.onDone = function () { firstStage(4); };

    Array.prototype.forEach.call($("tabs").querySelectorAll("button"), function (tab) {
      tab.addEventListener("click", function () { selectTab(tab.dataset.tab, false); });
    });
    arrows($("tabs"), function (tab) { selectTab(tab.dataset.tab, false); });
    policyButtons.forEach(function (button) { button.addEventListener("click", function () { choosePolicy(button); }); });
    arrows($("policy"), choosePolicy);
    arrows($("browsers"), chooseBrowser);
    $("home-action").addEventListener("click", function () { if (homeAct) homeAct(); });

    $("phone-pair").addEventListener("click", function () { openPairing(false); });
    $("phone-forget").addEventListener("click", function () {
      invoke("unpair").then(function () { problem($("phone-problem"), ""); return refresh(true); }, function (message) { problem($("phone-problem"), String(message)); });
    });
    $("remote-add").addEventListener("click", openRemote);

    $("browser-action").addEventListener("click", changeDefault);
    $("login-switch").addEventListener("click", function () {
      var on = $("login-switch").getAttribute("aria-checked") !== "true";
      $("login-switch").setAttribute("aria-checked", on ? "true" : "false");
      invoke("set_open_at_login", { on: on }).then(function (now) {
        $("login-switch").setAttribute("aria-checked", now ? "true" : "false");
        if (model.settings) model.settings.open_at_login = now;
        problem($("settings-problem"), "");
      }, function (message) {
        $("login-switch").setAttribute("aria-checked", on ? "false" : "true");
        problem($("settings-problem"), String(message));
      });
    });
    $("command-action").addEventListener("click", function () {
      invoke("install_command").then(function (sentence) {
        $("command-line").said = true;
        $("command-line").wantedRich = null;
        $("command-line").textContent = sentence;
        $("command-actions").hidden = true;
        say(sentence);
      }, function (message) {
        $("command-line").said = true;
        $("command-line").textContent = String(message);
      });
    });
    $("connection-change").addEventListener("click", function () { openPairing(true); });
    $("show-log").addEventListener("click", function () {
      invoke("show_log").then(function () { problem($("settings-problem"), ""); }, function (message) { problem($("settings-problem"), String(message)); });
    });
    $("quit").addEventListener("click", function () { invoke("quit"); });

    // The dialogs. Escape and the backdrop's close button both give the flow up.
    $("pair-dialog").addEventListener("cancel", function (event) { event.preventDefault(); closePairing(); });
    $("pair-dialog").querySelector("[data-close]").addEventListener("click", closePairing);
    $("remote-dialog").addEventListener("cancel", function (event) { event.preventDefault(); closeRemote(); });
    Array.prototype.forEach.call($("remote-dialog").querySelectorAll("[data-cancel]"), function (button) { button.addEventListener("click", closeRemote); });
    $("remote-name").addEventListener("input", function () { $("remote-continue").disabled = !$("remote-name").value.trim(); });
    $("remote-stages").querySelector("form").addEventListener("submit", function (event) { event.preventDefault(); askRemote(); });
    $("remote-again").addEventListener("click", askRemote);
    $("remote-copy").addEventListener("click", copyRemote);
    $("remote-done").addEventListener("click", closeRemote);

    // First run.
    Array.prototype.forEach.call($("first-stages").querySelectorAll("[data-next]"), function (button) {
      button.addEventListener("click", function () {
        if (model.first >= 5) finishFirstRun();
        else firstStage(model.first + 1);
      });
    });
    $("first-browser-skip").addEventListener("click", function () { firstStage(5); });
    $("first-browser-action").addEventListener("click", function () {
      var browser = model.settings && model.settings.browser;
      if (!browser || !browser.available || browser.is_default) return firstStage(5);
      var action = $("first-browser-action");
      if (action.getAttribute("aria-busy") === "true") return;
      action.setAttribute("aria-busy", "true");
      invoke("make_default_browser").then(function (settings) {
        model.settings = settings;
        problem($("first-browser-problem"), "");
        renderSettings();
        // Where only the person can confirm the change (Windows), the step waits
        // here: it moves on by itself once the system says Farloop is the default.
        if (settings.browser.is_default) firstStage(5);
      }, function (message) {
        problem($("first-browser-problem"), String(message));
      }).then(function () { action.removeAttribute("aria-busy"); });
    });

    // The window is an app's, not a web page's: no page menu, except where text is
    // typed or selected.
    document.addEventListener("contextmenu", function (event) {
      if (!event.target.closest("input, pre, .copyline")) event.preventDefault();
    });
    window.addEventListener("resize", function () {
      placeThumb($("tabs"), true);
      placeThumb($("policy"), true);
    });

    var heard = [];
    heard.push(listen("pairing", function (event) { pairings.forEach(function (pairing) { pairing.take(event.payload); }); }));
    heard.push(listen("remote", function (event) { takeRemote(event.payload); }));
    // Shown, at the start or again after being hidden: it opens on things as they stand.
    heard.push(listen("shown", function (event) {
      refresh(false);
      if (model.tab === "settings" || model.first === 4) loadSettings();
      watch(true);
      if (model.first === 3 && !firstPairing.active) firstPairing.begin(true);
      if (event.payload && event.payload.then === "pair" && !model.first && !$("pair-dialog").open && !$("remote-dialog").open) openPairing(false);
    }));
    heard.push(listen("hidden", function () {
      watch(false);
      // Closing the window abandons the code on screen.
      if ($("pair-dialog").open && dialogPairing.shown !== "paired") closePairing();
      if (model.first === 3 && firstPairing.shown === "code") firstPairing.abandon();
    }));
    listening = Promise.all(heard).then(null, function () {});
  }

  // The daemon is started with the app and answers within a moment. The window waits
  // that moment, so that it opens on how things stand and not on "Starting".
  function firstAnswer(tries) {
    return invoke("status").then(function (answer) {
      if (answer || tries <= 0) return answer;
      return new Promise(function (resolve) { setTimeout(resolve, 150); }).then(function () { return firstAnswer(tries - 1); });
    }, function () { return null; });
  }

  function start() {
    invoke("about").then(function (answer) {
      about = answer || about;
    }, function () {}).then(function () {
      root.dataset.system = about.system;
      // Built once `about` is known: the words name this kind of computer.
      wire();
      return firstAnswer(8);
    }).then(function (answer) {
      model.asked = !!answer;
      model.status = read(answer);
      model.taken = Date.now();
      still(function () {
        if (!startFirstRun()) placeThumb($("tabs"), true);
        render(false);
      });
      // If no daemon answers after a while, the window says so.
      setTimeout(function () {
        if (!model.asked) {
          model.asked = true;
          render(true);
        }
      }, 1700);
      // What the system says about browsers takes a moment to find out. Nothing on the
      // first screen needs it.
      loadSettings();
      invoke("download_code").then(function (squares) { drawCode($("download-code"), squares); }, function () {});
      // The app shows the window now and says so ("shown"): from then on the daemon is
      // asked every two seconds. While the window is hidden, nothing is asked.
      return listening;
    }).then(function () {
      invoke("ui_ready");
    });
  }

  start();
})();
