// A stand-in for the app behind the window, for looking at the window in a plain browser.
//
// The real window talks to Rust through `window.__TAURI__`. `shots.mjs` puts this file
// into the page before the window's own scripts run, with a scene: what the daemon would
// say, what the system would say, and what happens when a button is pressed. Nothing
// here is part of the app; `ui/` holds no trace of it.
(function () {
  "use strict";

  var scene = window.__SCENE__ || {};
  var copy = function (value) { return value === undefined ? undefined : JSON.parse(JSON.stringify(value)); };
  var handlers = {};
  var rounds = 0;
  var timers = [];

  var state = {
    about: Object.assign({ system: "windows", computer: "This PC", this_computer: "this PC", version: "0.1.0", first_run: { done: true, step: 5 } }, scene.about),
    status: scene.status === null ? null : Object.assign({ event: "status", version: "0.1.0", policy: "auto", waiting: [], recent: [], remotes: [] }, scene.status),
    settings: Object.assign({
      browser: { available: true, registered: true, is_default: false, browsers: [], chosen: null, chosen_name: null },
      open_at_login: false,
      command: { on_path: true, offer: null },
      tray: true,
    }, scene.settings),
    calls: [],
  };

  function emit(name, payload) {
    // An event sent by a scene's script belongs to the request made last.
    if (payload && payload.round === undefined) payload = Object.assign({ round: rounds }, payload);
    (handlers[name] || []).forEach(function (handler) { handler({ event: name, payload: copy(payload) }); });
  }

  // Plays a list of [milliseconds to wait, event] as the daemon's answers to one request.
  function play(name, script, round) {
    var at = 0;
    (script || []).forEach(function (step) {
      at += step[0];
      timers.push(setTimeout(function () { emit(name, Object.assign({ round: round }, step[1])); }, at));
    });
  }

  function chosenName() {
    var browser = state.settings.browser;
    var found = browser.browsers.filter(function (item) { return item.id === browser.chosen; })[0];
    browser.chosen_name = found ? found.name : null;
  }

  var commands = {
    about: function () { return state.about; },
    ui_ready: function () { setTimeout(function () { emit("shown", { then: null }); }, 0); },
    quit: function () {},
    status: function () {
      if (!state.status) return null;
      var status = copy(state.status);
      // A waiting sign-in given with `since` (a time) gets its `seconds` from the clock.
      status.waiting.forEach(function (login) {
        if (login.since !== undefined) login.seconds = Math.round((Date.now() - login.since) / 1000);
      });
      return status;
    },
    start_daemon: function () { state.status = state.status || Object.assign({ event: "status", version: "0.1.0", policy: "auto", waiting: [], recent: [], remotes: [] }, scene.started); },
    set_policy: function (args) { state.status.policy = args.policy; },
    pair_start: function () { var round = ++rounds; play("pairing", scene.pairing, round); return round; },
    pair_with_relay: function () { var round = ++rounds; play("pairing", scene.pairing, round); return round; },
    pair_cancel: function () { timers.forEach(clearTimeout); timers = []; },
    unpair: function () { delete state.status.phone; delete state.status.phone_problem; },
    remote_start: function () { var round = ++rounds; play("remote", scene.remote, round); return round; },
    remote_cancel: function () { timers.forEach(clearTimeout); timers = []; },
    remote_done: function () {},
    remote_copy: function () { if (scene.clipboardFails) throw "Copying did not work."; },
    remote_reveal: function () { return scene.key || "flkey1_" + new Array(28).join("Qm9vdGgtYm94"); },
    forget_remote: function (args) { state.status.remotes = state.status.remotes.filter(function (remote) { return remote.id !== args.id; }); },
    download_code: function () { return window.__CODES__ ? window.__CODES__.download : null; },
    set_first_run: function (args) { state.about.first_run = { step: args.step, done: state.about.first_run.done || args.done }; },
    settings: function () { chosenName(); return state.settings; },
    make_default_browser: function () {
      if (scene.defaultFails) throw scene.defaultFails;
      // On Windows only the person can confirm: the answer comes back unchanged.
      if (!scene.personConfirms) state.settings.browser.is_default = true;
      return commands.settings();
    },
    give_back_default_browser: function () { state.settings.browser.is_default = false; return commands.settings(); },
    choose_browser: function (args) { state.settings.browser.chosen = args.id; return commands.settings(); },
    set_open_at_login: function (args) { state.settings.open_at_login = args.on; return args.on; },
    install_command: function () { state.settings.command.on_path = true; return scene.installed || "Copied to ~/.local/bin/farloop."; },
    copy_hint: function () {},
    cloudflared_hint: function () { return state.about.system === "windows" ? "winget install --id Cloudflare.cloudflared" : null; },
    show_log: function () {},
  };

  window.__TAURI__ = {
    core: {
      invoke: function (name, args) {
        state.calls.push(name);
        return new Promise(function (resolve, reject) {
          setTimeout(function () {
            try {
              if (!commands[name]) throw "no such command: " + name;
              resolve(copy(commands[name](args || {})));
            } catch (error) {
              reject(error);
            }
          }, 8);
        });
      },
    },
    event: {
      listen: function (name, handler) {
        (handlers[name] = handlers[name] || []).push(handler);
        return Promise.resolve(function () {});
      },
    },
  };

  // For the script that drives a scene: change what the daemon says, send an event,
  // press something by its id or its words.
  window.fake = {
    state: state,
    emit: emit,
    status: function (change) { state.status = change === null ? null : Object.assign(state.status || {}, change); },
    settings: function (change) { Object.assign(state.settings, change); },
    press: function (target) {
      var element = document.getElementById(target);
      if (!element) {
        element = Array.prototype.filter.call(document.querySelectorAll("button"), function (button) {
          return button.textContent.trim() === target && button.offsetParent !== null;
        })[0];
      }
      if (!element) throw new Error("nothing to press: " + target);
      element.click();
    },
    type: function (id, text) {
      var field = document.getElementById(id);
      field.value = text;
      field.dispatchEvent(new Event("input", { bubbles: true }));
    },
  };
})();
