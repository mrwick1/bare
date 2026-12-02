#!/usr/bin/env python3
"""Freeze the site split of the real-page cases: about 30% of the sites are held out, picked by a seeded hash of the site name.

    python3 tools/bench/ranking/real_split.py tools/bench/ranking/real-sites.tsv tools/bench/ranking/real-split.json

Run it before any page is frozen or scored. It reads only the site names, never a page or a result.
"""

import hashlib
import json
from pathlib import Path
import sys

SALT = "find-real-1"
sites = sorted(line.split("\t")[0] for line in Path(sys.argv[1]).read_text().splitlines() if line.strip() and not line.startswith("#"))
ranked = sorted(sites, key=lambda s: hashlib.sha256(f"{SALT}:{s}".encode()).hexdigest())
cut = round(len(ranked) * 0.3)
Path(sys.argv[2]).write_text(json.dumps({"salt": SALT, "held_out": sorted(ranked[:cut]), "dev": sorted(ranked[cut:])}, indent=1) + "\n")
print(f"{len(ranked) - cut} dev, {cut} held out")
