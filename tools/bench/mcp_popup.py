#!/usr/bin/env python3
"""Probe popup callback delivery and isolation with real loopback MCP."""

import argparse
import json
from pathlib import Path

from loopback_mcp import pages, session


OPENER = """
<p id="status">callback pending</p>
<script>
addEventListener('message', function(e) {
    if (e.origin === location.origin && e.data === 'signed-in') {
        document.querySelector('#status').textContent = 'callback received';
    } else {
        document.querySelector('#status').textContent = 'unexpected callback';
    }
});
</script>
"""
POPUP = """
<p id="status">popup ready</p>
<script>
document.querySelector('#status').textContent = window.opener ? 'opener present' : 'opener unavailable';
</script>
<button onclick="if (window.opener) window.opener.postMessage('signed-in', location.origin)">Send callback</button>
<button onclick="if (window.opener) window.opener.postMessage('wrong target', 'https://wrong.invalid')">Wrong target</button>
<button onclick="try {
    if (window.opener) void window.opener.document.body;
    document.querySelector('#status').textContent = window.opener ? 'opener document exposed' : 'no opener';
} catch (e) {
    document.querySelector('#status').textContent = 'opener document error: ' + e.name;
}">Check document access</button>
<button onclick="document.querySelector('#status').textContent =
    !window.opener || window.opener.closed ? 'opener gone' : 'opener still active'">Check opener</button>
"""


def probe(binary):
    with pages({"/popup": POPUP}) as cross:
        buttons = f"""
<button onclick="window.open('/popup')">Same origin</button>
<button onclick="window.open('{cross}/popup')">Cross origin</button>
<button onclick="window.open('/popup', '_blank', 'noopener')">No opener</button>
"""
        with pages({"/": buttons + OPENER, "/popup": POPUP}) as base, session(binary) as call:
            def click(name, session="main"):
                return call("act", session=session, op="click", loc=f'role=button name="{name}"', snapshot=False)

            def read(session="main"):
                return call("read", session=session)

            call("open", url=base)
            assert f"opened tab: main~2 {base}/popup" in click("Same origin")
            same = read("main~2")
            click("Check document access", "main~2")
            document_blocked = "opener document error: SecurityError" in read("main~2")
            assert document_blocked or "opener unavailable" in same, same
            click("Wrong target", "main~2")
            assert "callback pending" in read(), "wrong targetOrigin delivered a message"
            click("Send callback", "main~2")
            callback = "callback received" in read()
            assert f"opened tab: main~3 {cross}/popup" in click("Cross origin")
            click("Check document access", "main~3")
            cross_state = read("main~3")
            assert "no opener" in cross_state, cross_state
            before = read()
            click("Send callback", "main~3")
            assert read() == before, "cross-origin request delivered despite targetOrigin mismatch"
            assert f"opened tab: main~4 {base}/popup" in click("No opener")
            assert "opener unavailable" in read("main~4"), "explicit noopener exposed an opener"
            call("close", session="main")
            call("open", url=base)
            click("Check opener", "main~2")
            assert "opener gone" in read("main~2")
            click("Send callback", "main~2")
            assert "callback pending" in read(), "old popup reached a new session with the same name"
            print(json.dumps({"callback_received": callback, "same_origin_opener_present": "opener present" in same,
                              "opener_document_blocked": document_blocked, "cross_origin_opener_absent": True}))
            return callback and document_blocked


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    raise SystemExit(not probe(parser.parse_args().binary))
