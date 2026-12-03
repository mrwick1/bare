#!/usr/bin/env python3
"""Export the learned find ranker for `crates/drive/src/findrank.rs`.

    python3 tools/bench/ranking/export_ranker.py TABLE_DIR MODEL_DIR OUT_DIR

TABLE_DIR holds the model2vec table (`model.safetensors`, `tokenizer.json`). MODEL_DIR holds `projection.f32` and `linear.json`.
OUT_DIR gets `table.f16` (one row per token id, IEEE half, little-endian: the potion row already projected, `E @ W.T`), `vocab.txt`
(one token per line, line number = id) and `linear.json`. The projection is linear, so the mean of projected rows is the projection of the
mean, and Rust needs no projection at run time. It needs numpy, imported on use.
"""
import json
import shutil
import struct
import sys
from pathlib import Path


def main():
    import numpy as np
    table, model, out = map(Path, sys.argv[1:4])
    out.mkdir(parents=True, exist_ok=True)
    raw = (table / "model.safetensors").read_bytes()
    (n,) = struct.unpack("<Q", raw[:8])
    meta = json.loads(raw[8:8 + n])["embeddings"]
    assert meta["dtype"] == "F32", meta
    rows, dim = meta["shape"]
    start, end = meta["data_offsets"]
    emb = np.frombuffer(raw[8 + n + start:8 + n + end], dtype="<f4").reshape(rows, dim)
    w = np.fromfile(model / "projection.f32", dtype="<f4").reshape(dim, dim)
    emb = emb @ w.T
    assert np.abs(emb).max() < 65000
    emb.astype("<f2").tofile(out / "table.f16")
    vocab = json.loads((table / "tokenizer.json").read_text())["model"]["vocab"]
    assert sorted(vocab.values()) == list(range(rows)), "token ids are not 0..rows"
    by_id = sorted(vocab, key=vocab.get)
    assert not any("\n" in t for t in by_id)
    (out / "vocab.txt").write_text("".join(t + "\n" for t in by_id), encoding="utf-8")
    shutil.copyfile(model / "linear.json", out / "linear.json")


if __name__ == "__main__":
    main()
