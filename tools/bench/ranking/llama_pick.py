#!/usr/bin/env python3
"""Pick a control with a local Qwen3 GGUF via llama-completion."""

import json
from pathlib import Path
import subprocess
import sys

model = Path(sys.argv[1]).resolve(strict=True)
fixture = json.load(sys.stdin)
if not fixture["candidates"]:
    print("null")
    sys.exit(0)
prompt = (
    "<|im_start|>system\nChoose the zero-based index of the control that matches the "
    "request. If no control matches, output X. Output only the index or X.<|im_end|>\n"
    "<|im_start|>user\n" + json.dumps(fixture)
    + "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
)
result = subprocess.run(
    ["llama-completion", "-m", str(model), "-ngl", "0", "-t", "4", "-c", "512",
     "-n", "1", "--temp", "0", "--no-display-prompt", "--no-warmup", "-no-cnv",
     "--grammar", 'root ::= [0-9X]', "-p", prompt],
    check=True, capture_output=True, text=True, timeout=28,
)
pick = result.stdout.strip()
print("null" if pick == "X" else int(pick))
