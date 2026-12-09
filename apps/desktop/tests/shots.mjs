// Takes pictures of the window's content in headless Chrome, with a stand-in for the
// app behind it (fake-bridge.js) feeding each state (scenes.mjs).
//
// This is how the window is looked at for Windows, which cannot be run on the Mac this
// was written on: Chrome is of the same engine family as Windows' web view. The
// pictures show the window's content only, in the Mac's fonts. They are not pictures
// of the app running on Windows.
//
//   node tests/shots.mjs <folder> [--system windows|linux] [--only <part of a name>] [--theme light|dark]
//
// Needs Node 22 or later and Google Chrome. Nothing is installed.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { scenes } from "./scenes.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const ui = join(here, "..", "ui");
const args = process.argv.slice(2);
const flag = name => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const out = args[0];
if (!out || out.startsWith("--")) {
  console.error("usage: node tests/shots.mjs <folder> [--system windows|linux] [--only <name>] [--theme light|dark]");
  process.exit(1);
}
const system = flag("--system") ?? "windows";
const only = flag("--only");
const themes = flag("--theme") ? [flag("--theme")] : ["light", "dark"];
const chromePath =
  process.env.CHROME ??
  ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser"].find(path => existsSync(path));
mkdirSync(out, { recursive: true });

// The window's own files, served as they are.
const types = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".woff2": "font/woff2", ".txt": "text/plain" };
const server = createServer((request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
  try {
    const body = readFileSync(join(ui, path === "/" ? "index.html" : path));
    response.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream", "cache-control": "no-store" });
    response.end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise(done => server.listen(0, "127.0.0.1", done));
const page = `http://127.0.0.1:${server.address().port}/index.html`;

const port = 9400 + Math.floor(Math.random() * 400);
const chrome = spawn(chromePath, ["--headless=new", "--hide-scrollbars", "--no-first-run", `--remote-debugging-port=${port}`, "--window-size=720,560", "about:blank"], { stdio: "ignore" });
const sleep = ms => new Promise(done => setTimeout(done, ms));
let target;
for (let i = 0; i < 60 && !target; i++) {
  await sleep(200);
  try {
    target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(t => t.type === "page");
  } catch {}
}
if (!target) {
  console.error("Chrome did not start");
  process.exit(1);
}
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise(done => socket.addEventListener("open", done));
let next = 0;
const waiting = new Map();
const problems = [];
socket.addEventListener("message", event => {
  const message = JSON.parse(event.data);
  if (message.id && waiting.has(message.id)) {
    waiting.get(message.id)(message);
    waiting.delete(message.id);
  }
  if (message.method === "Runtime.exceptionThrown") problems.push(message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text);
  if (message.method === "Runtime.consoleAPICalled" && message.params.type === "error") problems.push(message.params.args.map(a => a.value ?? a.description).join(" "));
});
const send = (method, params = {}) =>
  new Promise(done => {
    const id = ++next;
    waiting.set(id, done);
    socket.send(JSON.stringify({ id, method, params }));
  });

await send("Page.enable");
await send("Runtime.enable");
const about = system === "windows" ? { system: "windows", computer: "This PC", this_computer: "this PC" } : { system: "linux", computer: "This computer", this_computer: "this computer" };
const bridge = readFileSync(join(here, "fake-bridge.js"), "utf8");
const codes = readFileSync(join(here, "codes.js"), "utf8");
let taken = 0;

for (const item of scenes(system)) {
  if (only && !item.name.includes(only)) continue;
  for (const theme of item.themes ?? themes) {
    const [width, height] = item.size ?? [720, 560];
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
    await send("Emulation.setEmulatedMedia", {
      features: [
        { name: "prefers-color-scheme", value: theme },
        { name: "prefers-reduced-motion", value: item.reduce ? "reduce" : "no-preference" },
      ],
    });
    const scene = { ...item.scene, about: { ...about, ...item.scene.about } };
    const source = `window.__SCENE__ = ${JSON.stringify(scene)};\n${item.before ?? ""}\n${codes}\n${bridge}`;
    const { result: added } = await send("Page.addScriptToEvaluateOnNewDocument", { source });
    await send("Page.navigate", { url: "about:blank" });
    await send("Page.navigate", { url: page });
    const started = Date.now();
    for (const [at, what] of item.steps) {
      await sleep(Math.max(0, at - (Date.now() - started)));
      if (what.startsWith("shot:")) {
        const shot = await send("Page.captureScreenshot", { format: "png" });
        writeFileSync(join(out, `${what.slice(5)}-${theme}.png`), Buffer.from(shot.result.data, "base64"));
        taken++;
      } else {
        const answer = await send("Runtime.evaluate", { expression: what, awaitPromise: true });
        if (answer.result?.exceptionDetails) problems.push(`${item.name}: ${answer.result.exceptionDetails.exception?.description ?? answer.result.exceptionDetails.text}`);
      }
    }
    await send("Page.removeScriptToEvaluateOnNewDocument", { identifier: added.identifier });
  }
}

socket.close();
chrome.kill();
server.close();
console.log(`${taken} pictures in ${out}`);
if (problems.length) {
  console.error("Problems in the page:\n" + [...new Set(problems)].join("\n"));
  process.exit(2);
}
