// The scenes `shots.mjs` takes pictures of: what the stand-in app says (see
// fake-bridge.js), what is pressed when, and when a picture is taken.
//
// A step is [milliseconds after the page loaded, what to do]. What to do is either
// "shot:<name>" or JavaScript run in the page (`fake` drives the stand-in).

const minutesAgo = minutes => new Date(Date.now() - minutes * 60000).toISOString();

const recent = [
  { at: minutesAgo(2), sign_in_host: "claude.ai", cli: "claude auth login", result: "accepted", detail: "" },
  { at: minutesAgo(64), sign_in_host: "github.com", cli: "gh auth login", result: "accepted", detail: "" },
  { at: minutesAgo(190), sign_in_host: "login.microsoftonline.com", cli: "az login", result: "denied", detail: "" },
  { at: minutesAgo(60 * 26), sign_in_host: "accounts.google.com", cli: "gcloud auth login", result: "expired", detail: "" },
];
const paired = { phone: "Sam's iPhone", relay: "wss://relay.example.com/v1", recent };
const remotes = [
  { id: "9f2c", name: "build-box", added: "2026-12-02T10:11:12Z" },
  { id: "41aa", name: "gpu-runner-2", added: "2026-11-28T08:00:00Z" },
];
const browsers = system =>
  system === "windows"
    ? [{ id: "MSEdgeHTM", name: "Microsoft Edge" }, { id: "ChromeHTML", name: "Google Chrome" }, { id: "FirefoxURL", name: "Firefox" }]
    : [{ id: "firefox.desktop", name: "Firefox" }, { id: "chromium.desktop", name: "Chromium" }];
const settings = (system, more = {}) => ({
  browser: { available: true, registered: true, is_default: false, browsers: browsers(system), chosen: browsers(system)[0].id, chosen_name: null, ...more.browser },
  command: { on_path: true, offer: null, ...more.command },
  open_at_login: more.open_at_login ?? true,
  tray: more.tray ?? true,
});
const code = { stage: "code", host: "relay.example.com", hosted: false, seconds: 118 };
const withCode = `Object.assign(${JSON.stringify(code)}, { squares: window.__CODES__.pairing })`;
const firstRun = step => ({ first_run: { done: false, step } });

// Each scene is made for one system: the words "this PC" and the list of browsers differ.
export function scenes(system) {
  const s = more => settings(system, more);
  return [
    // Home
    { name: "home", scene: { status: paired, settings: s() }, steps: [[900, "shot:home"]] },
    {
      name: "home-waiting",
      scene: { status: { ...paired, waiting: [{ sign_in_host: "claude.ai", cli: "claude auth login", since: 0 }] }, settings: s() },
      before: "window.__SCENE__.status.waiting[0].since = Date.now() - 48000;",
      steps: [[900, "shot:home-waiting"]],
    },
    {
      // A sign-in goes out and comes back while the window is watched: the loop moves.
      name: "home-loop",
      scene: { status: paired, settings: s() },
      steps: [
        [2300, "fake.status({ waiting: [{ sign_in_host: 'claude.ai', cli: 'claude auth login', since: Date.now() - 1000 }] })"],
        [4250, "shot:motion-out-1"], [4400, "shot:motion-out-2"], [4550, "shot:motion-out-3"], [4900, "shot:motion-out-4"],
        [5200, "fake.status({ waiting: [], recent: [{ at: new Date().toISOString(), sign_in_host: 'claude.ai', cli: 'claude auth login', result: 'accepted', detail: '' }].concat(fake.state.status.recent.slice(1)) })"],
        [6300, "shot:motion-back-1"], [6500, "shot:motion-back-2"], [6700, "shot:motion-back-3"], [7000, "shot:motion-back-4"],
        [7600, "shot:home-signed-in"],
        [9500, "shot:motion-rest"],
      ],
    },
    {
      name: "home-out-of-reach",
      scene: { status: { ...paired, relay: undefined, tunnel: { state: "up", address: "https://lake-example.trycloudflare.com" }, phone_problem: "the tunnel has a new address since the phone was paired. Pair again: farloop pair" }, settings: s() },
      steps: [[900, "shot:home-out-of-reach"]],
    },
    { name: "home-no-phone", scene: { status: { relay: "wss://relay.example.com/v1" }, settings: s() }, steps: [[900, "shot:home-no-phone"]] },
    { name: "home-not-running", scene: { status: null, settings: s() }, steps: [[4600, "shot:home-not-running"]] },
    { name: "home-empty", scene: { status: { ...paired, recent: [] }, settings: s() }, steps: [[900, "shot:home-nothing-yet"]] },

    // Devices
    { name: "devices", scene: { status: { ...paired, remotes }, settings: s() }, steps: [[600, "fake.press('tab-devices')"], [1400, "shot:devices"]] },
    { name: "devices-empty", scene: { status: { relay: "wss://relay.example.com/v1" }, settings: s() }, steps: [[600, "fake.press('tab-devices')"], [1400, "shot:devices-empty"]] },

    // Settings
    {
      name: "settings",
      scene: { status: paired, settings: s({ browser: { is_default: true } }) },
      steps: [[600, "fake.press('tab-settings')"], [1500, "shot:settings-default"], [1600, "document.getElementById('main').scrollTop = 9999"], [2000, "shot:settings-default-lower"]],
    },
    { name: "settings-not-default", scene: { status: paired, settings: s({ open_at_login: false }) }, steps: [[600, "fake.press('tab-settings')"], [1500, "shot:settings-not-default"]] },
    {
      name: "settings-no-tray",
      scene: { status: { ...paired, relay: undefined, tunnel: { state: "up" } }, settings: s({ tray: false, command: { on_path: false, offer: system === "windows" ? "Add it to the PATH" : "Put it in ~/.local/bin" } }) },
      steps: [[600, "fake.press('tab-settings')"], [1200, "document.getElementById('main').scrollTop = 9999"], [1700, "shot:settings-lower-no-tray"]],
    },
    {
      name: "settings-waiting",
      scene: { status: paired, settings: s({ browser: { available: false, registered: false, browsers: [], chosen: null } }) },
      steps: [[600, "fake.press('tab-settings')"], [1500, "shot:settings-cannot-be-default"]],
    },

    // Pairing
    { name: "pair-choosing", scene: { status: {}, settings: s() }, steps: [[600, "fake.press('home-action')"], [1500, "shot:pair-choosing"]] },
    {
      name: "pair",
      scene: { status: { relay: "wss://relay.example.com/v1" }, settings: s(), pairing: [[60000, {}]] },
      steps: [
        [600, "fake.press('home-action')"],
        [1300, "shot:pair-preparing"],
        [1400, `fake.emit('pairing', ${withCode})`],
        [2300, "shot:pair-code"],
        [2400, "fake.status({ phone: \"Sam's iPhone\" }); fake.emit('pairing', { stage: 'paired', phone: \"Sam's iPhone\", hosted: false })"],
        [4400, "shot:pair-paired"],
      ],
    },
    {
      name: "pair-tunnel",
      scene: { status: { tunnel: { state: "waiting" } }, settings: s() },
      steps: [
        [600, "fake.press('home-action')"],
        [900, `fake.emit('pairing', { stage: 'preparing', message: 'Opening a tunnel to ' + fake.state.about.this_computer + '…' })`],
        [1700, "shot:pair-tunnel-preparing"],
        [1800, "fake.status({ phone: 'Pixel 9' }); fake.emit('pairing', { stage: 'paired', phone: 'Pixel 9', hosted: true })"],
        [3800, "shot:pair-paired-tunnel"],
      ],
    },
    {
      name: "pair-expired",
      scene: { status: { relay: "wss://relay.example.com/v1" }, settings: s() },
      steps: [[600, "fake.press('home-action')"], [900, "fake.emit('pairing', { stage: 'failed', message: 'the pairing code expired' })"], [2200, "shot:pair-expired"]],
    },
    {
      name: "pair-cloudflared",
      scene: { status: { tunnel: { state: "failed" } }, settings: s() },
      steps: [[600, "fake.press('home-action')"], [900, "fake.emit('pairing', { stage: 'failed', message: 'cloudflared is not installed. Install it and pair again' })"], [2200, "shot:pair-no-cloudflared"]],
    },

    // Adding a remote machine
    {
      name: "remote",
      scene: { status: { ...paired, remotes: remotes.slice(1) }, settings: s() },
      steps: [
        [600, "fake.press('tab-devices')"],
        [1100, "fake.press('remote-add')"],
        [1700, "shot:remote-name-empty"],
        [1800, "fake.type('remote-name', 'build-box')"],
        [2100, "shot:remote-name"],
        [2200, "fake.press('remote-continue')"],
        [2500, "fake.emit('remote', { stage: 'asking', phone: \"Sam's iPhone\", seconds: 300 })"],
        [3900, "shot:remote-approve"],
        [4000, "fake.status({ remotes: " + JSON.stringify(remotes) + " }); fake.emit('remote', { stage: 'key', name: 'build-box', shown: 'flkey1_Qm9vdGg…dC1rZQ', install: 'curl -fsSL https://farloop.dev/install.sh | sh' })"],
        [4900, "shot:remote-key"],
        [5000, "fake.press('remote-copy')"],
        [5400, "shot:remote-key-copied"],
      ],
    },
    {
      name: "remote-declined",
      scene: { status: paired, settings: s() },
      steps: [
        [600, "fake.press('tab-devices')"], [1100, "fake.press('remote-add')"], [1500, "fake.type('remote-name', 'build-box')"], [1600, "fake.press('remote-continue')"],
        [1900, "fake.emit('remote', { stage: 'asking', phone: \"Sam's iPhone\", seconds: 300 })"],
        [2600, "fake.emit('remote', { stage: 'failed', message: \"It was declined on Sam's iPhone.\" })"],
        [3500, "shot:remote-declined"],
      ],
    },
    {
      name: "remote-needs-relay",
      scene: { status: { ...paired, relay: undefined, tunnel: { state: "up" } }, settings: s() },
      steps: [
        [600, "fake.press('tab-devices')"], [1100, "fake.press('remote-add')"], [1500, "fake.type('remote-name', 'build-box')"], [1600, "fake.press('remote-continue')"],
        [1900, "fake.emit('remote', { stage: 'failed', message: 'This computer is paired through its own tunnel. Remote machines need a relay: choose one under Settings, How the phone connects.' })"],
        [2900, "shot:remote-needs-relay"],
      ],
    },
    {
      name: "remote-no-clipboard",
      scene: { status: paired, settings: s(), clipboardFails: true },
      steps: [
        [600, "fake.press('tab-devices')"], [1100, "fake.press('remote-add')"], [1500, "fake.type('remote-name', 'build-box')"], [1600, "fake.press('remote-continue')"],
        [1900, "fake.emit('remote', { stage: 'key', name: 'build-box', shown: 'flkey1_Qm9vdGg…dC1rZQ', install: 'curl -fsSL https://farloop.dev/install.sh | sh' })"],
        [2600, "fake.press('remote-copy')"],
        [3300, "shot:remote-key-whole"],
      ],
    },

    // First run
    { name: "first-1", scene: { status: { relay: "wss://relay.example.com/v1" }, settings: s(), about: firstRun(0) }, steps: [[900, "shot:first-run-1"]] },
    { name: "first-2", scene: { status: { relay: "wss://relay.example.com/v1" }, settings: s(), about: firstRun(2) }, steps: [[900, "shot:first-run-2"]] },
    {
      name: "first-3",
      scene: { status: { relay: "wss://relay.example.com/v1" }, settings: s(), about: firstRun(3) },
      steps: [
        [700, `fake.emit('pairing', ${withCode})`],
        [1700, "shot:first-run-3"],
        [1800, "fake.status({ phone: \"Sam's iPhone\" }); fake.emit('pairing', { stage: 'paired', phone: \"Sam's iPhone\", hosted: false })"],
        [3800, "shot:first-run-3-paired"],
      ],
    },
    { name: "first-4", scene: { status: paired, settings: s(), about: firstRun(4) }, steps: [[900, "shot:first-run-4"]] },
    { name: "first-5", scene: { status: paired, settings: s(), about: firstRun(5) }, steps: [[900, "shot:first-run-5"]] },

    // With Reduce Motion: the same change of state, with nothing travelling.
    {
      name: "reduced",
      reduce: true,
      scene: { status: paired, settings: s() },
      steps: [
        [2300, "fake.status({ waiting: [{ sign_in_host: 'claude.ai', cli: 'claude auth login', since: Date.now() - 1000 }] })"],
        [4150, "shot:reduced-out-1"], [4300, "shot:reduced-out-2"], [4700, "shot:reduced-out-3"],
      ],
    },
  ];
}
