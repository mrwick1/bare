#!/usr/bin/env python3
"""Freeze public pages for the real-page find cases.

    python3 tools/bench/ranking/real_freeze.py SITES.tsv OUT_DIR MANIFEST.jsonl [--jobs 12]

SITES.tsv has `site<TAB>kind<TAB>url [url ...]` per site (URLs split by spaces). Each page is fetched once, read-only, with robots.txt honoured and at most one
request per second per host (the page, its robots.txt and its stylesheets all count). A host that blocks us (403, 429, robots) is skipped.
The frozen file is the HTML with its stylesheets inlined, with scripts and every external resource removed (so a run never leaves the
machine), and with `data-fr="N"` on every start tag (N counts start tags in document order). The oracle of a case is `[data-fr="N"]`.
The run can resume: OUT_DIR/index.jsonl records each URL done (page or skip). OUT_DIR is kept out of git; MANIFEST.jsonl (site, kind, page, url, sha256) is committed.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
from html.parser import HTMLParser
import hashlib
import json
from pathlib import Path
import re
import threading
import time
import zlib
from urllib import robotparser
from urllib.error import HTTPError, URLError
from urllib.parse import urljoin, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

UA = "BareFindCorpus/1.0 (read-only research crawler)"
MAX_HTML, MAX_CSS, MAX_SHEETS = 2_000_000, 1_000_000, 8
_clock, _last, _robots = threading.Lock(), {}, {}
_host_locks = {}


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


OPENER = build_opener(NoRedirect)


def _wait(host):
    with _clock:
        lock = _host_locks.setdefault(host, threading.Lock())
    with lock:
        gap = 1.05 - (time.monotonic() - _last.get(host, -9))
        if gap > 0:
            time.sleep(gap)
        _last[host] = time.monotonic()


def _get(url, limit):
    """One throttled GET without redirects: (status, final headers, body bytes)."""
    host = urlsplit(url).netloc
    _wait(host)
    req = Request(url, headers={"User-Agent": UA, "Accept": "text/html,text/css,*/*;q=0.5", "Accept-Encoding": "gzip"})
    try:
        with OPENER.open(req, timeout=20) as r:
            raw = r.read(limit + 1)
            if r.headers.get("Content-Encoding") == "gzip":
                body = zlib.decompressobj(31).decompress(raw, limit + 1)
            else:
                body = raw
            return r.status, r.headers, body[:limit + 1]
    except HTTPError as e:
        return e.code, e.headers, b""


def allowed(url):
    parts = urlsplit(url)
    base = f"{parts.scheme}://{parts.netloc}"
    if base not in _robots:
        rp = robotparser.RobotFileParser()
        status, _, body = _get(base + "/robots.txt", 500_000)
        if status in (401, 403):
            rp.disallow_all = True
        elif status == 200:
            rp.parse(body.decode("utf-8", "replace").splitlines())
        elif 400 <= status < 500:
            rp.allow_all = True
        else:
            rp.disallow_all = True
        _robots[base] = rp
    return _robots[base].can_fetch("BareFindCorpus", url)


def fetch(url, limit, hops=4):
    """Follow redirects by hand so that every hop passes robots.txt. Returns (final url, body) or raises RuntimeError."""
    for _ in range(hops + 1):
        if urlsplit(url).scheme not in ("http", "https"):
            raise RuntimeError(f"scheme {url}")
        if not allowed(url):
            raise RuntimeError(f"robots {url}")
        status, headers, body = _get(url, limit)
        if status in (301, 302, 303, 307, 308) and headers.get("Location"):
            url = urljoin(url, headers["Location"])
            continue
        if status != 200:
            raise RuntimeError(f"http {status} {url}")
        if len(body) > limit:
            raise RuntimeError(f"too big {url}")
        return url, body, headers
    raise RuntimeError(f"redirects {url}")


def decode(body, headers):
    match = re.search(r"charset=([\w-]+)", headers.get("Content-Type", ""))
    charset = match[1] if match else None
    if not charset:
        meta = re.search(rb"<meta[^>]+charset=[\"']?([\w-]+)", body[:4096], re.I)
        charset = meta[1].decode() if meta else "utf-8"
    try:
        return body.decode(charset, "replace")
    except LookupError:
        return body.decode("utf-8", "replace")


LINK = re.compile(r"<link\b[^>]*>", re.I)
ATTR = lambda name: re.compile(rf"""\b{name}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))""", re.I)


def attr(tag, name):
    m = ATTR(name).search(tag)
    return next((g for g in m.groups() if g is not None), None) if m else None


def inline_css(html, base):
    """Replace each stylesheet link with a `<style>` block (screen media, at most MAX_SHEETS). Drop every other link."""
    sheets = [0]

    def sub(m):
        tag = m[0]
        if "stylesheet" not in (attr(tag, "rel") or "").lower() or "print" in (attr(tag, "media") or "").lower():
            return ""
        href = attr(tag, "href")
        if not href or sheets[0] >= MAX_SHEETS:
            return ""
        sheets[0] += 1
        try:
            _, body, headers = fetch(urljoin(base, href.replace("&amp;", "&")), MAX_CSS)
        except RuntimeError:
            return ""
        return "<style>" + decode(body, headers).replace("</style", "<\\/style") + "</style>"

    return LINK.sub(sub, html)


def clean(html):
    """Remove scripts and every reference that would make a run reach the network."""
    html = re.sub(r"<script\b.*?</script\s*>", "", html, flags=re.S | re.I)
    html = re.sub(r"<script\b[^>]*/?>", "", html, flags=re.I)
    html = re.sub(r"<base\b[^>]*>", "", html, flags=re.I)
    html = re.sub(r"<meta\b[^>]*http-equiv\s*=\s*[\"']?refresh[^>]*>", "", html, flags=re.I)
    html = re.sub(r"<(iframe|embed|object|video|audio|source|track)\b[^>]*>", lambda m: re.sub(r"\s(src|data|poster|srcset)\s*=\s*(\"[^\"]*\"|'[^']*'|[^\s>]+)", "", m[0], flags=re.I), html, flags=re.I)
    html = re.sub(r"<(img|input|image)\b[^>]*>", lambda m: re.sub(r"\s(src|srcset|data-src|data-srcset)\s*=\s*(\"[^\"]*\"|'[^']*'|[^\s>]+)", "", m[0], flags=re.I), html, flags=re.I)
    html = re.sub(r"@import\s+[^;]+;", "", html, flags=re.I)
    return re.sub(r"url\(\s*(['\"]?)(?:https?:)?//[^)]*\)", "url()", html, flags=re.I)


class Starts(HTMLParser):
    def __init__(self, text):
        super().__init__(convert_charrefs=False)
        self.text, self.found = text, []
        self.lines = [0]
        for line in text.splitlines(keepends=True):
            self.lines.append(self.lines[-1] + len(line))

    def handle_starttag(self, tag, attrs):
        line, col = self.getpos()
        start = self.lines[line - 1] + col
        end = start + len(self.get_starttag_text())
        self.found.append((end - 2 if self.text[end - 2] == "/" else end - 1))

    handle_startendtag = handle_starttag


def annotate(html):
    parser = Starts(html)
    parser.feed(html)
    parser.close()
    out, last = [], 0
    for n, at in enumerate(parser.found):
        out += [html[last:at], f' data-fr="{n}"']
        last = at
    out.append(html[last:])
    return "".join(out)


def freeze_page(row, out_dir):
    site, kind, url = row
    final, body, headers = fetch(url, MAX_HTML)
    html = decode(body, headers)
    html = clean(inline_css(html, final))
    html = annotate(html)
    data = html.encode()
    digest = hashlib.sha256(data).hexdigest()
    page = f"{site}-{digest[:8]}"
    (out_dir / f"{page}.html").write_bytes(data)
    return {"site": site, "kind": kind, "page": page, "url": final, "sha256": digest, "bytes": len(data)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sites", type=Path)
    parser.add_argument("out_dir", type=Path)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--jobs", type=int, default=12)
    args = parser.parse_args()
    args.out_dir.mkdir(parents=True, exist_ok=True)
    rows = []
    for line in args.sites.read_text().splitlines():
        if line.strip() and not line.startswith("#"):
            site, kind, urls = line.split("\t")
            rows += [(site, kind, url) for url in urls.split()]
    by_site = {}
    for row in rows:
        by_site.setdefault(row[0], []).append(row)

    index = args.out_dir / "index.jsonl"
    done = {r["req"]: r for r in map(json.loads, index.read_text().splitlines())} if index.exists() else {}
    wlock = threading.Lock()

    def work(row):
        if row[2] in done:
            return done[row[2]]
        try:
            return freeze_page(row, args.out_dir)
        except (RuntimeError, URLError, OSError, UnicodeError, EOFError, zlib.error, ValueError) as e:
            return {"site": row[0], "url": row[2], "skip": str(e)[:120]}

    def logged(row):
        r = work(row)
        r["req"] = row[2]
        if row[2] not in done:
            with wlock, index.open("a") as f:
                f.write(json.dumps(r) + "\n")
        return r

    # One URL of each site per round, so that the one-request-a-second limit of a host does not hold up the others.
    rounds = max(len(v) for v in by_site.values())
    rows = [by_site[s][i] for i in range(rounds) for s in by_site if i < len(by_site[s])]
    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(logged, rows))
    kept = [r for r in results if "skip" not in r]
    args.manifest.write_text("".join(json.dumps(r) + "\n" for r in kept))
    for r in results:
        if "skip" in r:
            print("skip", r["site"], r["skip"])
    print(f"{len(kept)} pages from {len({r['site'] for r in kept})} sites, {len(results) - len(kept)} skipped")


if __name__ == "__main__":
    main()
