#!/usr/bin/env python3
"""A stand-in for a CLI that signs in through the browser, for trying Farloop without an account.

It listens on a loopback port like a real CLI, hands Farloop an authorize URL, and reports
the callback it gets. A public redirector plays the identity provider.

    scripts/fake-cli.py              the "sign-in page" redirects at once
    scripts/fake-cli.py --consent    it first shows a page with an Approve button
    scripts/fake-cli.py --device     prints a device code instead, like `gh auth login`
"""
import argparse, http.server, os, secrets, subprocess, sys, threading, urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FARLOOP = os.environ.get("FARLOOP", os.path.join(ROOT, "target/debug/farloop"))
CONSENT_PORT = 8765
CONSENT_PAGE = b"""<!doctype html><meta name=viewport content="width=device-width,initial-scale=1">
<body style="font:17px -apple-system,sans-serif;margin:0;padding:48px 24px;text-align:center">
<h2>Demo identity provider</h2><p>A CLI on your computer wants to sign in as you.</p>
<p><a id=a style="display:block;padding:14px;border-radius:12px;background:#2563eb;color:#fff;text-decoration:none">Approve</a></p>
<script>document.getElementById('a').href = new URLSearchParams(location.search).get('to')</script>"""

parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
parser.add_argument("--consent", action="store_true")
parser.add_argument("--device", action="store_true")
options = parser.parse_args()

if options.device:
    script = "echo '! First copy your one-time code: 1A2B-3C4D'; echo 'Open this URL to continue in your web browser: https://github.com/login/device'; sleep 120"
    sys.exit(subprocess.run([FARLOOP, "run", "--phone", "--codes", "--", "sh", "-c", script]).returncode)

state = secrets.token_urlsafe(16)
got = []

class Callback(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        query = dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(self.path).query))
        ok = self.path.startswith("/callback?") and query.get("state") == state and "code" in query
        got.append(ok)
        self.send_response(200 if ok else 400); self.send_header("Content-Length", "0"); self.end_headers()
        threading.Thread(target=self.server.shutdown).start()

class Consent(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(CONSENT_PAGE))); self.end_headers(); self.wfile.write(CONSENT_PAGE)

listener = http.server.HTTPServer(("127.0.0.1", 0), Callback)
port = listener.server_address[1]
callback = f"http://127.0.0.1:{port}/callback?" + urllib.parse.urlencode({"code": "DEMO-CODE", "state": state})
landing = callback
if options.consent:
    consent = http.server.HTTPServer(("127.0.0.1", CONSENT_PORT), Consent)
    threading.Thread(target=consent.serve_forever, daemon=True).start()
    landing = f"http://127.0.0.1:{CONSENT_PORT}/?" + urllib.parse.urlencode({"to": callback})
authorize = "https://postman-echo.com/redirect-to?" + urllib.parse.urlencode({
    "url": landing, "response_type": "code", "client_id": "demo", "redirect_uri": f"http://127.0.0.1:{port}/callback", "state": state})
threading.Thread(target=listener.serve_forever, daemon=True).start()
print(f"fake-cli: waiting for a sign-in on port {port}", flush=True)
result = subprocess.run([FARLOOP, "open", "--phone", "--wait", authorize])
print("fake-cli: signed in" if got == [True] else f"fake-cli: not signed in (farloop exit {result.returncode}, callbacks {got})", flush=True)
sys.exit(0 if got == [True] else 1)
