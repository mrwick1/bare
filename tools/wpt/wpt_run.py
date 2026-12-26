#!/usr/bin/env python3
"""Run web-platform-tests in bare and count the results.

usage:
  wpt_run.py BARE_DRIVE WPT_DIR [GLOB ...] [--select] [--skip TEXT,...] [--workers N] [--runs N] [--timeout S]
         [--out DIR] [--json FILE] [--store FILE] [--compare FILE]
  wpt_run.py compare OLD NEW

WPT_DIR is a checkout of web-platform-tests (`tools/wpt/setup.sh` makes one at the pinned commit). A GLOB is relative to it, for example
`css/css-display/display-contents-*.html`. `--select` adds the fixed selection (`SELECTION` below). A file that is a reference, a
support file or a manual test is not a test.

Each test runs in a new bare-drive process, over a local HTTP server on WPT_DIR:
- A script test (it loads `testharness.js`, or it is a `.any.js` or `.window.js` file, which the server wraps in a page): the server gives its
  own `testharnessreport.js`. It keeps the results of `add_completion_callback` in `window.__wpt`. The test is PASS when the harness and
  every subtest pass. Otherwise it is FAIL, and the note gives the passed and all subtests.
- A reftest (`<link rel=match>`): bare takes a screenshot of the test and of its reference. The test is PASS when the two PNG files are the
  same bytes. Both pages render in bare: this checks bare against itself, not against Chrome. `rel=mismatch` passes when the files differ.
- A crashtest (`crashtests/` or `-crash.` in the path): CRASHTEST_OK when the page loads. This is not a pass.
- Any other page: UNKNOWN when it loads. bare cannot say if it is right, so it is never a pass.
- A test that needs a server feature that the harness lacks (Python handlers, `.sub.` files, `.headers` files, workers, WebDriver): SKIP.

Classes: PASS, FAIL, ERROR (no result, a crash or a timeout), UNKNOWN, CRASHTEST_OK, SKIP, FLAKY (`--runs 2` or more, the runs differ).
Output: one line for each test, then the counts. `--store` writes the baseline file; `compare` and `--compare` show lost and new passes.
"""
import argparse
import concurrent.futures
import functools
import glob
import http.server
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

# The fixed selection, relative to the WPT checkout. `css/css-scoping` is `css/css-shadow` upstream now.
SELECTION = ["dom", "html/semantics/forms", "css/selectors", "css/css-cascade", "css/css-shadow", "shadow-dom", "fetch/api"]
CLASSES = ("PASS", "FAIL", "ERROR", "UNKNOWN", "CRASHTEST_OK", "SKIP", "FLAKY")
PIN = os.path.join(os.path.dirname(os.path.abspath(__file__)), "PIN")

# The setInterval is a workaround: when the page finishes while `wait js` is idle, bare-drive does not poll again before the next page timer
# (the 10 s harness timer), so every test took 10 s. A timer every 25 ms wakes the poll. See docs/internal/progress/2026-12-26-wpt-baseline.md.
REPORT = b"""setInterval(function () {}, 25);
add_completion_callback(function (tests, status) {
  window.__wpt = { status: status.status, tests: tests.map(function (t) { return [t.name, t.status]; }) };
});
"""

TEST_EXT = (".html", ".htm", ".xht", ".xhtml", ".any.js", ".window.js")
NOT_TEST_DIR = {"resources", "support", "tools", "reference", "references", "helpers", "include", "common", "assets", "images", "fonts"}
# A text in a test that shows a feature of the WPT server that the harness lacks.
SERVER_NEEDS = re.compile(
    r"\.py\b|/stash/|get-host-info|\bhttp-rp\b|\.sub\.|\{\{(?:host|ports|domains|location)|token\(\)|testdriver|wpt_flags|\.serviceworker|new SharedWorker|navigator\.serviceWorker"
)


def skip_reason(rel, text, wpt):
    """Why the harness cannot run this test, or None."""
    if re.search(r"\.(worker|sharedworker|serviceworker)(\.|$)", rel) or "/serviceworker" in rel:
        return "worker test"
    if ".sub." in rel:
        return "needs .sub. substitution"
    if os.path.exists(os.path.join(wpt, rel + ".headers")):
        return "needs .headers file"
    m = SERVER_NEEDS.search(text)
    if m:
        return "needs server feature: " + m.group(0)
    if re.search(r"""<meta[^>]+name=["']?flags["']?[^>]*content=["']?[^"'>]*\b(?:manual|interact)\b""", text):
        return "manual test"
    if rel.endswith(".any.js") or rel.endswith(".window.js"):
        g = re.search(r"^// META: global=(.*)$", text, re.M)
        if g and "window" not in g.group(1) and rel.endswith(".any.js"):
            return "worker-only global " + g.group(1).strip()
    return None


def is_test_path(rel):
    name = os.path.basename(rel)
    parts = rel.split("/")
    if not rel.endswith(TEST_EXT) or name.startswith("."):
        return False
    if any(p in NOT_TEST_DIR for p in parts[:-1]):
        return False
    if re.search(r"-(ref|notref|manual)\.|-ref\d*\.", name) or name.startswith("reference"):
        return False
    return True


def discover(wpt, roots):
    found = []
    for r in roots:
        top = os.path.join(wpt, r)
        for dirpath, dirs, files in os.walk(top):
            dirs.sort()
            for f in files:
                rel = os.path.relpath(os.path.join(dirpath, f), wpt)
                if is_test_path(rel):
                    found.append(rel)
    return sorted(set(found))


def wrapper_page(wpt, rel_js):
    """The page that the WPT server builds around `name.any.js` or `name.window.js`."""
    text = open(os.path.join(wpt, rel_js), encoding="utf-8", errors="replace").read()
    metas = "".join(f'<script src="{s}"></script>\n' for s in re.findall(r"^// META: script=(.*)$", text, re.M))
    base = os.path.basename(rel_js)
    return (
        '<!doctype html>\n<meta charset="utf-8">\n<script>self.GLOBAL = {isWindow: function() { return true; }, isWorker: function() { return false; }, isShadowRealm: function() { return false; }};</script>\n'
        '<script src="/resources/testharness.js"></script>\n<script src="/resources/testharnessreport.js"></script>\n'
        f'{metas}<div id="log"></div>\n<script src="{base}"></script>\n'
    ).encode()


class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.unquote(self.path.split("?")[0])
        body = None
        if path == "/resources/testharnessreport.js":
            body, kind = REPORT, "text/javascript"
        else:
            m = re.match(r"(.*)\.(any|window)\.html$", path)
            if m and not os.path.exists(self.translate_path(path)):
                js = f"{m.group(1)}.{m.group(2)}.js"
                if os.path.exists(self.translate_path(js)):
                    body, kind = wrapper_page(self.directory, js.lstrip("/")), "text/html"
        if body is not None:
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        super().do_GET()

    def log_message(self, format, *args):
        pass


def drive(binary, steps, out, limit):
    with tempfile.NamedTemporaryFile("w", suffix=".steps", delete=False) as f:
        f.write(steps)
    try:
        r = subprocess.run(
            [binary, "--out", out, "--size", "800x600", "--profile-mode", "memory", f.name],
            capture_output=True, text=True, timeout=limit,
        )
        return r.returncode, r.stdout + r.stderr
    except subprocess.TimeoutExpired:
        return -1, "timeout"
    finally:
        os.unlink(f.name)


def classify_harness(res):
    """The verdict of a testharness result `{status, tests: [[name, status]]}`. Status 0 is PASS; 1 FAIL; 2 TIMEOUT; 3 NOTRUN; 4 PRECONDITION_FAILED."""
    tests = res["tests"]
    passed = sum(1 for _, s in tests if s == 0)
    ok = res["status"] == 0 and tests and passed == len(tests)
    return ("PASS" if ok else "FAIL"), f"{passed}/{len(tests)} subtests" + ("" if res["status"] == 0 else f" harness status {res['status']}")


def parse_harness(text):
    """The result in a console text `WPT <encoded JSON>`, or None."""
    m = re.search(r"WPT (\S+)", text)
    if not m:
        return None
    try:
        return json.loads(urllib.parse.unquote(m.group(1)))
    except ValueError:
        return None


def console_text(out):
    """The console lines of a run: bare-drive writes them in OUT/result.json, not on stdout."""
    try:
        return "\n".join(c.get("text", "") for c in json.load(open(os.path.join(out, "result.json"))).get("console", []))
    except (OSError, ValueError):
        return ""


def run_one(binary, base, rel, html, work, timeout):
    long = bool(re.search(r"""<meta[^>]+name=["']?timeout["']?[^>]*content=["']?long|^// META: timeout=long""", html, re.M))
    limit = timeout * (3 if long else 1)
    step = f"timeout {limit * 1000 - 5000}\n"
    page = rel
    if rel.endswith(".any.js") or rel.endswith(".window.js"):
        page = re.sub(r"\.js$", ".html", rel)
    url = f"{base}/{page}"
    out = os.path.join(work, re.sub(r"[^A-Za-z0-9_-]", "_", rel))
    os.makedirs(out, exist_ok=True)
    if "testharness.js" in html or page != rel:
        js = "window.__wpt ? (console.log('WPT ' + encodeURIComponent(JSON.stringify(window.__wpt))), true) : false"
        code, text = drive(binary, f'{step}open {url}\nwait js "{js}"\n', out, limit)
        res = parse_harness(console_text(out))
        if res is None:
            return "ERROR", "timeout" if text == "timeout" else "no result: " + " ".join(text[-200:].split())
        return classify_harness(res)
    m = re.search(r"<link[^>]+rel=[\"']?(match|mismatch)[\"']?[^>]*>", html)
    if m:
        href = re.search(r"href=[\"']?([^\"' >]+)", m.group(0)).group(1)
        ref = os.path.normpath(os.path.join(os.path.dirname(rel), href))
        code, text = drive(binary, f"{step}open {url}\nshot test\nopen {base}/{ref}\nshot ref\n", out, limit)
        a, b = os.path.join(out, "test.png"), os.path.join(out, "ref.png")
        if code != 0 or not (os.path.exists(a) and os.path.exists(b)):
            return "ERROR", "timeout" if text == "timeout" else " ".join(text[-200:].split())
        same = open(a, "rb").read() == open(b, "rb").read()
        return ("PASS" if same == (m.group(1) == "match") else "FAIL"), ref
    code, text = drive(binary, f'{step}open {url}\nexpect js "true"\n', out, limit)
    if code != 0:
        return "ERROR", "timeout" if text == "timeout" else " ".join(text[-200:].split())
    if "/crashtests/" in rel or "-crash." in rel:
        return "CRASHTEST_OK", "loaded"
    return "UNKNOWN", "not a script test, reftest or crashtest; loaded"


def run_test(binary, base, wpt, rel, work, timeout):
    html = open(os.path.join(wpt, rel), encoding="utf-8", errors="replace").read()
    why = skip_reason(rel, html, wpt)
    if why:
        return "SKIP", why
    return run_one(binary, base, rel, html, work, timeout)


def run_all(binary, base, wpt, tests, work, timeout, workers):
    results = {}
    with concurrent.futures.ThreadPoolExecutor(workers) as pool:
        futs = {pool.submit(run_test, binary, base, wpt, t, work, timeout): t for t in tests}
        for f in concurrent.futures.as_completed(futs):
            rel = futs[f]
            try:
                results[rel] = f.result()
            except Exception as e:  # a harness bug must not stop the run
                results[rel] = ("ERROR", f"runner: {e!r}")
            v, note = results[rel]
            print(f"{v:12} {rel}  {note}", flush=True)
    return results


def merge_runs(runs):
    """One result for each test from several runs. A test whose class differs between runs is FLAKY."""
    out = {}
    for rel in runs[0]:
        classes = [r[rel][0] for r in runs]
        if len(set(classes)) == 1:
            out[rel] = runs[0][rel]
        else:
            out[rel] = ("FLAKY", "|".join(classes))
    return out


def format_baseline(results, header):
    lines = [f"# {h}" for h in header]
    for rel in sorted(results):
        v, note = results[rel]
        m = re.match(r"(\d+/\d+) subtests", note)
        extra = m.group(1) if v in ("PASS", "FAIL") and m else note if v in ("SKIP", "FLAKY") else ""
        lines.append(f"{v} {rel}" + (f" # {extra}" if extra else ""))
    return "\n".join(lines) + "\n"


def parse_baseline(text):
    """`{path: class}` from a baseline file."""
    out = {}
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        cls, rest = line.split(" ", 1)
        out[rest.split(" # ")[0]] = cls
    return out


def compare(old, new):
    """`(lost, gained, missing)`: tests that were PASS and are not, tests that are PASS and were not, tests in OLD that NEW does not have.
    A FLAKY test in either file counts as neither lost nor gained."""
    lost, gained = [], []
    for rel, cls in sorted(new.items()):
        before = old.get(rel)
        if "FLAKY" in (before, cls):
            continue
        if before == "PASS" and cls != "PASS":
            lost.append((rel, cls))
        elif cls == "PASS" and before != "PASS":
            gained.append((rel, before or "new"))
    return lost, gained, sorted(set(old) - set(new))


def print_compare(old, new):
    lost, gained, missing = compare(old, new)
    for rel, cls in lost:
        print(f"LOST   {rel}  (now {cls})")
    for rel, before in gained:
        print(f"GAINED {rel}  (was {before})")
    print(f"lost {len(lost)}, gained {len(gained)}, not in the new run {len(missing)}")
    return len(lost)


def counts_by_dir(results, roots):
    rows = []
    for root in roots:
        sub = [v for rel, (v, _) in results.items() if rel == root or rel.startswith(root + "/")]
        rows.append((root, len(sub), {c: sub.count(c) for c in CLASSES}))
    return rows


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "compare":
        read = lambda p: parse_baseline(open(p, encoding="utf-8").read())
        return 1 if print_compare(read(sys.argv[2]), read(sys.argv[3])) else 0
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("wpt")
    ap.add_argument("glob", nargs="*")
    ap.add_argument("--select", action="store_true", help="add the fixed selection")
    ap.add_argument("--skip", default="")
    ap.add_argument("--workers", type=int, default=4, help="at most 6")
    ap.add_argument("--runs", type=int, default=1, help="run the selection N times; a test that differs is FLAKY")
    ap.add_argument("--timeout", type=int, default=30, help="seconds for each test (3 times for timeout=long)")
    ap.add_argument("--out")
    ap.add_argument("--json")
    ap.add_argument("--store", help="write the baseline file")
    ap.add_argument("--compare", help="compare with this baseline file")
    a = ap.parse_args()
    a.workers = max(1, min(a.workers, 6))
    skip = [s for s in a.skip.split(",") if s]
    if os.path.exists(PIN):
        pin = open(PIN).read().split()[0]
        head = subprocess.run(["git", "-C", a.wpt, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
        if head != pin:
            print(f"warning: {a.wpt} is at {head or 'no commit'}, the pin is {pin}", file=sys.stderr)
    tests = set()
    for g in a.glob:
        tests.update(os.path.relpath(p, a.wpt) for p in glob.glob(os.path.join(a.wpt, g)) if is_test_path(os.path.relpath(p, a.wpt)))
    if a.select:
        tests.update(discover(a.wpt, SELECTION))
    tests = sorted(t for t in tests if not any(s in t for s in skip))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=os.path.abspath(a.wpt)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    work = a.out or tempfile.mkdtemp(prefix="wpt-")
    binary = os.path.abspath(a.binary)
    start = time.time()
    runs = [run_all(binary, base, a.wpt, tests, work, a.timeout, a.workers) for _ in range(max(1, a.runs))]
    seconds = time.time() - start
    server.shutdown()
    results = merge_runs(runs)
    for cls in CLASSES:
        n = sum(1 for v, _ in results.values() if v == cls)
        if n:
            print(f"{cls:12} {n}")
    print(f"total {len(results)} in {seconds:.0f}s, {a.workers} workers, {len(runs)} run(s)")
    if a.json:
        json.dump({k: list(v) for k, v in results.items()}, open(a.json, "w"), indent=1, sort_keys=True)
    if a.store:
        pin = open(PIN).read().split()[0] if os.path.exists(PIN) else "unpinned"
        header = [f"wpt {pin}", f"runs {len(runs)}", "format: CLASS path # note"]
        open(a.store, "w", encoding="utf-8").write(format_baseline(results, header))
    if a.compare:
        new = {k: v for k, (v, _) in results.items()}
        print_compare(parse_baseline(open(a.compare, encoding="utf-8").read()), new)


if __name__ == "__main__":
    sys.exit(main())
