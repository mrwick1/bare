#!/usr/bin/env bash
# Build the release assets of a tag on this machine and publish them with gh. There is no GitHub Actions.
#
#   tools/release-local.sh v0.1.18            # build, run the offstage gate, publish
#   tools/release-local.sh --dry-run v0.1.18  # build and run the gate, do not publish
#   tools/release-local.sh --skip-macos TAG   # no Mac builds, for a Mac that is asleep; Macs then keep their version
#   tools/release-local.sh --offstage DIR TAG # use this offstage checkout for the gate (default: origin/main)
#
# HEAD must be the tag's commit and the tree must be clean. Assets go to dist/:
#   bare-mcp and bare-drive for linux-amd64, linux-arm64, darwin-arm64 and windows-amd64 (.exe), and SHA256SUMS.
# Linux builds run in an Ubuntu 24.04 container (tools/release/Dockerfile), so they need glibc 2.39 or older.
# Windows builds use cargo-xwin on the host. Mac builds run on the Mac of tools/mac.sh. A tag with `-` is a prerelease.
set -euo pipefail

dry=false
macos=true
offstage=
tag=
while (($#)); do
    case $1 in
        --dry-run) dry=true ;;
        --skip-macos) macos=false ;;
        --offstage) shift; offstage=${1:?--offstage needs a directory} ;;
        -*) echo 'Usage: tools/release-local.sh [--dry-run] [--skip-macos] [--offstage DIR] TAG' >&2; exit 2 ;;
        *) [[ -z $tag ]] || { echo 'release-local: one tag only' >&2; exit 2; }; tag=$1 ;;
    esac
    shift
done
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "release-local: bad or missing tag '$tag'" >&2; exit 2; }

cd "$(git rev-parse --show-toplevel)"
[[ -z $(git status --porcelain) ]] || { echo 'release-local: the tree is not clean' >&2; exit 1; }
[[ $(git rev-parse HEAD) == "$(git rev-parse -q --verify "refs/tags/$tag^{commit}" || true)" ]] \
    || { echo "release-local: HEAD is not the commit of $tag" >&2; exit 1; }

# Build with the rustc version of the code order files, so the order matches the compiler.
read -r rust < tools/code-order/bare-drive.order
[[ $rust =~ ^#\ rustc\ ([0-9]+\.[0-9]+\.[0-9]+) ]] || { echo 'release-local: cannot read the rustc version of bare-drive.order' >&2; exit 1; }
rust=${BASH_REMATCH[1]}

dist=$PWD/dist
rm -rf "$dist"
mkdir "$dist"
stage() { printf '== %s (%ds)\n' "$1" "$SECONDS"; }

mac=${BARE_MAC:-arjun@macbook-pro}
if $macos; then
    stage "Mac build on $mac (rustc $rust)"
    tools/mac.sh "RUSTUP_TOOLCHAIN=$rust cargo build --release --locked -p bare-mcp -p bare-drive"
    for b in bare-mcp bare-drive; do
        scp -q "$mac:.cache/bare-mac/target/release/$b" "$dist/$b-darwin-arm64"
    done
fi

stage "Linux build in container (rustc $rust)"
image=bare-release-builder:$rust
docker build -q --build-arg "RUST_VERSION=$rust" -t "$image" tools/release >/dev/null
docker run --rm -v "$PWD":/src:ro -v bare-release-cargo:/opt/cargo/registry -v bare-release-target:/cache \
    -v "$dist":/out -e CARGO_TARGET_DIR=/cache -e "HOST_UID=$(id -u)" -e "HOST_GID=$(id -g)" -w /src "$image" bash -euo pipefail -c '
        cargo build --release --locked --target x86_64-unknown-linux-gnu -p bare-mcp
        tools/code-order/build.sh bare-drive
        cargo build --release --locked --target aarch64-unknown-linux-gnu -p bare-mcp -p bare-drive
        for pair in x86_64-unknown-linux-gnu:amd64:objdump aarch64-unknown-linux-gnu:arm64:aarch64-linux-gnu-objdump; do
            IFS=: read -r target suffix objdump <<<"$pair"
            for b in bare-mcp bare-drive; do
                cp "/cache/$target/release/$b" "/out/$b-linux-$suffix"
                max=$("$objdump" -T "/out/$b-linux-$suffix" | grep -o "GLIBC_[0-9.]*" | sort -V | tail -1)
                echo "$b-linux-$suffix needs $max"
                [[ $(printf "%s\n" "${max#GLIBC_}" 2.39 | sort -V | tail -1) == 2.39 ]] || { echo "glibc is newer than 2.39" >&2; exit 1; }
            done
        done
        chown -R "$HOST_UID:$HOST_GID" /out
    '

stage "Windows build with cargo-xwin (rustc $rust)"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/bare-release/target}
RUSTUP_TOOLCHAIN=$rust cargo xwin build --release --locked --target x86_64-pc-windows-msvc -p bare-mcp -p bare-drive
for b in bare-mcp bare-drive; do
    cp "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/$b.exe" "$dist/$b-windows-amd64.exe"
done
(cd "$dist" && sha256sum -- * > SHA256SUMS)

# offstage installs the newest release, so a release reaches every agent at once. Run its real-Bare test first.
stage 'offstage gate'
gate=$(mktemp -d)
cleanup() {
    [[ -z ${worktree-} ]] || git -C "${repo-}" worktree remove --force "$worktree" 2>/dev/null || true
    rm -rf "$gate"
}
trap cleanup EXIT
if [[ -z $offstage ]]; then
    repo=${OFFSTAGE_REPO:-$HOME/coding/personal/projects/hyprcage}
    git -C "$repo" fetch -q origin main
    worktree=$gate/offstage
    git -C "$repo" worktree add -q --detach "$worktree" origin/main
    offstage=$worktree
fi
mkdir "$gate/bin"
cp "$dist/bare-mcp-linux-amd64" "$gate/bin/bare-mcp"
cp "$dist/bare-drive-linux-amd64" "$gate/bin/bare-drive"
# The test skips when it finds no Bare. A skip must fail the gate.
out=$(cd "$offstage" && PATH="$gate/bin:$PATH" go test ./internal/mcpserver -run '^TestBareBrowser$' -count=1 -v 2>&1) || { echo "$out"; exit 1; }
echo "$out"
grep -q -- '--- PASS: TestBareBrowser' <<<"$out" || { echo 'release-local: TestBareBrowser did not run against Bare' >&2; exit 1; }
if $macos; then
    (cd "$offstage" && CGO_ENABLED=0 GOOS=darwin GOARCH=arm64 go test -c -o "$gate/gate.test" ./internal/mcpserver)
    scp -q "$gate/gate.test" "$mac:.cache/bare-mac/gate.test"
    out=$(ssh "$mac" 'cd ~/.cache/bare-mac && PATH="$PWD/target/release:$PATH" ./gate.test -test.run "^TestBareBrowser$" -test.v 2>&1') || { echo "$out"; exit 1; }
    grep -q -- '--- PASS: TestBareBrowser' <<<"$out" || { echo 'release-local: TestBareBrowser did not run against Bare on the Mac' >&2; exit 1; }
fi

if $dry; then
    stage "dry run done, nothing published: $dist"
    exit 0
fi

stage "publish $tag"
# Pin the personal account for this run. Other sessions switch the global gh account at any time.
GH_TOKEN=$(gh auth token --user mrwick1) || { echo 'release-local: no gh login for mrwick1' >&2; exit 1; }
export GH_TOKEN
flags=(--verify-tag --generate-notes)
[[ $tag != *-* ]] || flags+=(--prerelease)
gh release create "$tag" "$dist"/* "${flags[@]}"
stage "published $tag"
