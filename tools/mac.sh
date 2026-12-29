#!/usr/bin/env bash
# Run a command on the Mac in a copy of this worktree. The Mac builds and tests the macOS port: there is no Apple SDK on Linux.
#
#   tools/mac.sh 'cargo test -p bare-os'
#
# BARE_MAC names the Mac (default: arjun@macbook-pro). It needs rustup and the Command Line Tools. The copy and its target directory
# are in ~/.cache/bare-mac there. The Mac sleeps on battery: a timeout means asleep.
set -euo pipefail
cd "$(dirname "$0")/.."
mac=${BARE_MAC:-arjun@macbook-pro}
ssh=(ssh -o BatchMode=yes -o ConnectTimeout=8 -o ServerAliveInterval=15)
rsync -a --delete -e "${ssh[*]}" --exclude /target --exclude /dist --exclude .git ./ "$mac:.cache/bare-mac/src/"
# macOS starts a shell with a limit of 256 open files. The tests open more.
printf '%s\n' "$1" | "${ssh[@]}" "$mac" 'export PATH=$HOME/.cargo/bin:/opt/homebrew/bin:$PATH CARGO_TARGET_DIR=$HOME/.cache/bare-mac/target
    ulimit -n 10240; cd ~/.cache/bare-mac/src && caffeinate -i bash -euo pipefail -s'
