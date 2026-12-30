#!/usr/bin/env bash
# Ship the branch of this worktree in one command. There is no CI: this script is the merge gate.
#
#   tools/ship.sh             # merge origin/main, check, push, open the PR if there is none, merge it
#   tools/ship.sh --release   # the same, then tag the next version (tools/release.sh)
#
# Checks: `cargo check --all-targets` of the changed crates and `t` (the tests of the changed files). On archMachine, `cargo` is
# a queue that runs them on the Mac. A change to a crate with OS or CPU code is checked here, because the Mac does not compile the Linux
# and x86-64 parts. The release script builds Linux and Windows again before it publishes.
set -euo pipefail

release=false
case "${1-}:$#" in
    :0) ;;
    --release:1) release=true ;;
    *) echo 'Usage: tools/ship.sh [--release]' >&2; exit 2 ;;
esac

cd "$(git rev-parse --show-toplevel)"
branch=$(git branch --show-current)
[[ -n $branch && $branch != main ]] || { echo 'ship: run it on a branch, not on main' >&2; exit 1; }
[[ -z $(git status --porcelain) ]] || { echo 'ship: commit or stash the changes first' >&2; exit 1; }

git fetch -q origin
git merge -q --no-edit origin/main
changed=$(git diff --name-only origin/main...HEAD)
[[ -n $changed ]] || { echo 'ship: no change against origin/main' >&2; exit 1; }

packages=() dirs=()
for dir in $(grep -o '^crates/[^/]*' <<<"$changed" | sort -u); do
    [[ -f $dir/Cargo.toml ]] && dirs+=("$dir") && packages+=(-p "$(sed -n 's/^name = "\(.*\)"/\1/p' "$dir/Cargo.toml" | head -1)")
done
# Read by the queue: `off` runs cargo here, `retry` runs it here again after a failure on the Mac.
export BUILD_MAC=retry
if ((${#packages[@]})); then
    if grep -rqE 'target_(os|arch|env|feature)|std::os::linux' --include='*.rs' --include=Cargo.toml "${dirs[@]}"; then
        BUILD_MAC=off
    fi
    cargo check -q --locked --all-targets "${packages[@]}"
fi
t

# Pin the personal account for this run. Other sessions switch the global gh account at any time.
GH_TOKEN=$(gh auth token --user mrwick1) || { echo "ship: no gh login for mrwick1" >&2; exit 1; }
export GH_TOKEN
git push -q -u origin "$branch"
gh pr view "$branch" --json number >/dev/null 2>&1 || gh pr create --fill --base main --head "$branch"
gh pr merge "$branch" --merge
echo "ship: $branch merged"

if $release; then
    tools/release.sh
fi
