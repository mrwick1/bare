#!/usr/bin/env bash
# Run a command on the Mac in a copy of this worktree. The Mac builds and tests the macOS port: there is no Apple SDK on Linux.
#
#   tools/mac.sh 'cargo test -p bare-os'
#
# BARE_MAC names the Mac (default: arjun@macbook-pro). It needs rustup and the Command Line Tools. The copy and its target directory
# are in ~/.cache/bare-mac there. Set BARE_MAC_DIR=bare-mac-NAME for a second worktree at the same time: two would overwrite each other. The Mac sleeps on battery: a timeout means asleep.
set -euo pipefail
cd "$(dirname "$0")/.."
# On archMachine, wait for a place in the build queue, which limits the jobs on the Mac.
if [[ -z ${BUILD_QUEUE_SLOT-} ]] && command -v build-queue >/dev/null; then
    exec build-queue slot tools/mac.sh "$@"
fi
mac=${BARE_MAC:-arjun@macbook-pro}
dir=${BARE_MAC_DIR:-bare-mac}
[[ $dir =~ ^[A-Za-z0-9_-]+$ ]] || { echo 'mac: BARE_MAC_DIR is a plain folder name' >&2; exit 2; }
ssh=(ssh -o BatchMode=yes -o ConnectTimeout=8 -o ServerAliveInterval=15)
"${ssh[@]}" "$mac" "mkdir -p .cache/$dir/src"
# Compare contents and give a changed file the time of now. With the times of the worktree, cargo keeps the build of a newer file
# of another worktree.
rsync -a --checksum --no-times --delete -e "${ssh[*]}" --exclude /target --exclude /dist --exclude .git ./ "$mac:.cache/$dir/src/"
# macOS starts a shell with a limit of 256 open files. The tests open more.
printf '%s\n' "$1" | "${ssh[@]}" "$mac" "dir=$dir;"'export PATH=$HOME/.cargo/bin:/opt/homebrew/bin:$PATH CARGO_TARGET_DIR=$HOME/.cache/$dir/target
    ulimit -n 10240; cd ~/.cache/$dir/src && caffeinate -i bash -euo pipefail -s'
