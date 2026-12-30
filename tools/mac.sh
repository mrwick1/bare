#!/usr/bin/env bash
# Run a command on the Mac in a copy of this worktree. The Mac builds and tests the macOS port: there is no Apple SDK on Linux.
#
#   tools/mac.sh 'cargo test -p bare-os'
#   tools/mac.sh --or-here 'cargo test -p bare-vex --lib gc::'   # on the Mac if it is free, else on this machine
#   tools/mac.sh --or-here COMMAND HERE_COMMAND                  # another command for this machine
#
# --or-here uses this machine if the Mac is asleep, on battery or busy with another --or-here, or if the command fails there.
# Do not use it for OS or CPU code: the Mac does not compile the Linux and x86-64 parts.
#
# BARE_MAC names the Mac (default: arjun@macbook-pro). It needs rustup and the Command Line Tools. The copy and its target directory
# are in ~/.cache/bare-mac there. Set BARE_MAC_DIR=bare-mac-NAME for a second worktree at the same time: two would overwrite each other. The Mac sleeps on battery: a timeout means asleep.
set -euo pipefail
cd "$(dirname "$0")/.."
mac=${BARE_MAC:-arjun@macbook-pro}
if [[ ${1-} == --or-here ]]; then
    shift
    # One run at a time: two worktrees share this copy, so that a build is seldom cold.
    export BARE_MAC_DIR="bare-mac-auto-$(uname -n | tr -cd 'A-Za-z0-9_-')"
    exec 9>"${XDG_RUNTIME_DIR:-/tmp}/$BARE_MAC_DIR.lock"
    if ! flock -n 9; then why='is busy'
    elif ! ssh -o BatchMode=yes -o ConnectTimeout=4 "$mac" 'pmset -g batt | grep -q "AC Power"' 2>/dev/null; then why='is asleep or on battery'
    elif echo "mac: runs on $mac" >&2; tools/mac.sh "$1"; then exit 0
    else why='run failed'
    fi
    exec 9>&-
    echo "mac: the Mac $why, runs here" >&2
    exec bash -euo pipefail -c "${2-$1}"
fi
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
