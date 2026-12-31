#!/bin/sh
# Make the sparse WPT checkout at the pinned commit in ~/.cache/wpt/src (or $1).
set -e
dir=${1:-$HOME/.cache/wpt/src}
pin=$(cut -d' ' -f1 "$(dirname "$0")/PIN")
[ -d "$dir/.git" ] || { mkdir -p "$dir"; git -C "$dir" init -q; git -C "$dir" remote add origin https://github.com/web-platform-tests/wpt; }
git -C "$dir" sparse-checkout set --no-cone /resources /common /dom /html/semantics/forms /html/resources /html/support /css/selectors /css/css-cascade /css/css-shadow /css/support /shadow-dom /fetch/api /fetch/resources /fonts /images /interfaces /web-animations
git -C "$dir" fetch -q --depth 1 --filter=blob:none origin "$pin"
git -C "$dir" checkout -q "$pin"
echo "wpt at $(git -C "$dir" rev-parse HEAD) in $dir"
