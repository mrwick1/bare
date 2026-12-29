#!/usr/bin/env bash
# Publish a release of origin/main in one command.
#
#   tools/release.sh           # tag the next patch version (v0.1.17 gives v0.1.18)
#   tools/release.sh v0.2.0    # tag this version; a version with `-` is a prerelease
#   tools/release.sh --skip-macos [VERSION]  # no Mac builds, for a Mac that is asleep
#
# The script pushes the tag, then builds the tag in a temporary worktree with tools/release-local.sh: Linux AMD64, Linux
# ARM64, macOS and Windows, the offstage gate, and the GitHub release. offstage installs the newest release, so this also
# deploys it to the agents. If the build fails, fix it and run `tools/release-local.sh TAG` at the tag's commit.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
skip=()
if [[ ${1-} == --skip-macos ]]; then skip=("$1"); shift; fi
git fetch -q origin main --tags
if (($#)); then
    next=$1
else
    last=$(git tag -l 'v[0-9]*' --sort=-v:refname | grep -v -e - | head -1)
    [[ $last =~ ^v([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] || { echo "release: cannot read the last tag '$last'" >&2; exit 1; }
    next="v${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.$((BASH_REMATCH[3] + 1))"
fi
[[ $next =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "release: bad version '$next'" >&2; exit 1; }
git rev-parse -q --verify "refs/tags/$next" >/dev/null && { echo "release: $next exists" >&2; exit 1; }

# Pin the personal account for this run. Other sessions switch the global gh account at any time.
GH_TOKEN=$(gh auth token --user mrwick1) || { echo "release: no gh login for mrwick1" >&2; exit 1; }
export GH_TOKEN
git tag -a "$next" -m "$next" origin/main
git push -q origin "refs/tags/$next"
echo "release: $next tagged at $(git rev-parse --short origin/main)"

tmp=$(mktemp -d)
trap 'git worktree remove --force "$tmp/tag" 2>/dev/null || true; rm -rf "$tmp"' EXIT
git worktree add -q --detach "$tmp/tag" "$next"
(cd "$tmp/tag" && tools/release-local.sh "${skip[@]}" "$next")
echo "release: https://github.com/mrwick1/bare/releases/tag/$next"
