#!/usr/bin/env python3
"""Compare the CSS of bare with headless Chrome. Needs google-chrome and Pillow (python3-pil).

usage: compare.py probes  [--drive PATH] [--out DIR]          score the probes of probes.py
       compare.py support [--drive PATH] [--out DIR]          count the Baseline properties that CSS.supports accepts
       compare.py pages   [--drive PATH] [--out DIR] URL...   put screenshots of public pages side by side
       compare.py update                                      fetch baseline.tsv again

--drive: the bare-drive to test (default: target/release/bare-drive of this repo). --out: default ~/.cache/bare-css-compare.

probes: each probe has two cells, without and with the CSS. The verdict:
- ok       the second cell of bare is close to Chrome.
- WRONG    bare reacts to the CSS, but the result is not close to Chrome.
- MISSING  bare draws the same picture with and without the CSS.
- NOFRAME  bare draws no page (it prints the reason).
- SKIP     Chrome does not react here, so the probe shows nothing.
The text of the two browsers is never the same, so the first cells give the noise that the verdict takes off.

baseline.tsv: the CSS properties that are "widely available" in Baseline (the npm package web-features), with the percent of
page loads that use them (chromestatus.com). The most used come first.
"""
import argparse
import collections
import concurrent.futures
import functools
import http.server
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
TSV = os.path.join(HERE, "baseline.tsv")
W, H, COLS = 180, 110, 4
CSS = f"""*{{box-sizing:border-box}}body{{margin:0;font:14px "Noto Sans"}}
.c{{position:absolute;top:0;overflow:hidden;width:{W}px;height:{H}px;padding:12px;background:#fff}}
.c i{{background:#fc8;font-style:normal;padding:2px 6px}}@keyframes k{{from{{background:red}}to{{background:lime}}}}
.cnt::after{{content:counter(c)}}@container (min-width:10px){{.cq{{color:red}}}}"""


def chrome(url, png, w, h, *more):
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        subprocess.run(["google-chrome", "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1",
                        f"--window-size={w},{h}", f"--user-data-dir={profile}", f"--screenshot={png}", *more, url],
                       check=True, capture_output=True, timeout=60)


def bare(drive, steps, out, w, h):
    with tempfile.NamedTemporaryFile("w", suffix=".steps") as f:
        f.write(steps)
        f.flush()
        r = subprocess.run([drive, "--profile-mode", "memory", "--out", out, "--size", f"{w}x{h}", f.name], capture_output=True, text=True, timeout=60)
    return r.stdout + r.stderr


def serve(root):
    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a):
            pass
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=root))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_address[1]}"


def baseline():
    rows = [line.rstrip("\n").split("\t") for line in open(TSV) if not line.startswith("#")]
    return {name: float(use) for name, use in rows}


def update():
    get = lambda url: json.load(urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "bare"}), timeout=60))
    use = {x["property_name"]: x["day_percentage"] * 100 for x in get("https://chromestatus.com/data/csspopularity")}
    version = get("https://unpkg.com/web-features/package.json")["version"]
    names = set()
    for f in get(f"https://unpkg.com/web-features@{version}/data.json")["features"].values():
        for key, status in ((f.get("status") or {}).get("by_compat_key") or {}).items():
            m = re.fullmatch(r"css\.properties\.([a-z-]+)", key)
            if m and status["baseline"] == "high" and m[1] != "custom-property":
                names.add(m[1])
    with open(TSV, "w") as f:
        f.write(f"# web-features {version}, chromestatus.com. Made by `compare.py update`.\n")
        for n in sorted(names, key=lambda n: (-use.get(n, 0), n)):
            f.write(f"{n}\t{use.get(n, 0):.2f}\n")
    print(f"{len(names)} properties, web-features {version}")


def support(drive, out):
    use = baseline()
    with tempfile.TemporaryDirectory() as root:
        with open(f"{root}/index.html", "w") as f:
            f.write(f"<!doctype html><script>console.log('NO '+{json.dumps(list(use))}.filter(p=>!CSS.supports(p,'inherit')).join(',')+' END')</script>")
        text = bare(drive, f"open {serve(root)}/index.html\nshot support\n", out, 200, 200)
    m = re.search(r"NO ([a-z,-]*) END", text)
    if not m:
        sys.exit(f"bare gave no answer: {text[-500:]}")
    no = [n for n in m[1].split(",") if n]
    for n in no:
        print(f"{use[n]:5.1f}%  {n}")
    print(f"accepted: {len(use) - len(no)} of {len(use)} Baseline properties")


def probes(drive, out):
    from PIL import Image, ImageChops
    from probes import PROBES, SPECIAL
    css = CSS + "".join(SPECIAL.values())
    n, rows = len(PROBES), (len(PROBES) + COLS - 1) // COLS
    with tempfile.TemporaryDirectory() as root:
        base = serve(root)
        for k, (name, _, html, both, tested) in enumerate(PROBES):
            cells = ""
            for v in (0, 1):
                cells += f"<style>#p{v}{{{both}{tested if v else ''}}}</style>"
                cells += f'<div class="c{" S" if v and name in SPECIAL else ""}" style="left:{v * W}px">' + html.replace('class="t', f'id="p{v}" class="t', 1) + "</div>"
            with open(f"{root}/{k}.html", "w") as f:
                f.write(f"<!doctype html><meta charset=utf-8><style>{css}</style>{cells}")
        with open(f"{root}/all.html", "w") as f:
            f.write("<!doctype html><style>body{margin:0}iframe{position:absolute;border:0}</style>" + "".join(
                f'<iframe src="{k}.html" width={2 * W} height={H} style="left:{k % COLS * 2 * W}px;top:{k // COLS * H}px"></iframe>' for k in range(n)))

        def one(k):
            png = f"{root}/b{k}.png"
            text = bare(drive, f"timeout 10000\nopen {base}/{k}.html\nshot b{k}\n", root, 2 * W, H)
            why = re.search(r'render: (.*?)"\}', text)
            return (Image.open(png).convert("RGB") if os.path.exists(png) else None), (why[1] if why else "")

        with concurrent.futures.ThreadPoolExecutor(min(6, os.cpu_count())) as pool:
            sheet = pool.submit(chrome, f"{base}/all.html", f"{out}/probes-chrome.png", COLS * 2 * W, rows * H)
            shots = list(pool.map(one, range(n)))
            sheet.result()
    ch = Image.open(f"{out}/probes-chrome.png").convert("RGB")
    all_bare = Image.new("RGB", ch.size, "white")

    def differ(a, b, limit):
        r, g, b = ImageChops.difference(a, b).split()
        return ImageChops.lighter(ImageChops.lighter(r, g), b).point(lambda v: 255 * (v > limit)).histogram()[255]

    use, result = baseline(), []
    for k, (name, prop, *_) in enumerate(PROBES):
        x, y = k % COLS * 2 * W, k // COLS * H
        shot, why = shots[k]
        if shot:
            all_bare.paste(shot, (x, y))
        c0, c1 = (ch.crop((x + v * W, y, x + v * W + W, y + H)) for v in (0, 1))
        effect = differ(c0, c1, 24)
        if effect == 0:
            verdict = "SKIP"
        elif why or not shot:
            verdict = "NOFRAME"
        else:
            b0, b1 = (shot.crop((v * W, 0, v * W + W, H)) for v in (0, 1))
            off = differ(c1, b1, 48)
            if off == 0:
                verdict = "ok"
            elif differ(b0, b1, 24) == 0:
                verdict = "MISSING"
            else:
                verdict = "ok" if off - differ(c0, b0, 48) <= effect / 2 else "WRONG"
        result.append((verdict, name, use.get(prop), why))
    all_bare.save(f"{out}/probes-bare.png")
    result.sort(key=lambda r: (r[0], -(r[2] or 0), r[1]))
    with open(f"{out}/probes.json", "w") as f:
        json.dump(result, f, indent=1)
    for verdict, name, percent, why in result:
        usage = "     -" if percent is None else f"{percent:5.1f}%"
        print(f"{verdict:8}{usage}  {name}  {why}".rstrip())
    counts = collections.Counter(r[0] for r in result)
    print(f"score: {counts['ok']} of {n - counts['SKIP']} ok; " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items()) if k != "ok"))
    print(f"pictures: {out}/probes-chrome.png {out}/probes-bare.png")


def pages(drive, out, urls):
    from PIL import Image

    def one(url):
        name = re.sub(r"[^A-Za-z0-9]+", "-", url.split("://")[-1]).strip("-")[:60]
        with tempfile.TemporaryDirectory() as work:
            # The wait gives scripts 2.5 s. A page that is idle before that ends the wait, and bare-drive takes a `fail-L3.png` then.
            steps = f'timeout 20000\nopen {url}\nwait js "(window.__t0 = window.__t0 || Date.now()) && Date.now() - window.__t0 > 2500"\nshot bare\n'
            text = bare(drive, steps, work, 1280, 900)
            chrome(url, f"{work}/chrome.png", 1280, 900, "--virtual-time-budget=8000")
            png = next((p for p in (f"{work}/bare.png", f"{work}/fail-L3.png") if os.path.exists(p)), None)
            if not png:
                return f"{url}: bare took no screenshot: {text[-300:]}"
            pair = Image.new("RGB", (2570, 900), "red")
            pair.paste(Image.open(f"{work}/chrome.png"), (0, 0))
            pair.paste(Image.open(png), (1290, 0))
            pair.save(f"{out}/{name}.png")
        return f"{url}: {out}/{name}.png (Chrome left, bare right)"

    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        for line in pool.map(one, urls):
            print(line)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=["probes", "support", "pages", "update"])
    ap.add_argument("urls", nargs="*")
    ap.add_argument("--drive", default=os.path.join(HERE, "../../target/release/bare-drive"))
    ap.add_argument("--out", default=os.path.expanduser("~/.cache/bare-css-compare"))
    a = ap.parse_args()
    if a.what == "update":
        return update()
    if not os.path.exists(a.drive):
        sys.exit(f"no bare-drive at {a.drive}: build it or give --drive")
    os.makedirs(a.out, exist_ok=True)
    if a.what == "pages":
        return pages(a.drive, a.out, a.urls) if a.urls else sys.exit("pages needs a URL")
    {"probes": probes, "support": support}[a.what](a.drive, a.out)


if __name__ == "__main__":
    main()
