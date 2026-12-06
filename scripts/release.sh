#!/usr/bin/env bash
# Cut a release: bump the version, commit, tag and push. The Release workflow
# (.github/workflows/release.yml) takes it from there: CI, binaries, GitHub
# release and the Homebrew formula.
#
#   scripts/release.sh patch|minor|major   bump from the version in Cargo.toml
#   scripts/release.sh 1.2.3               release exactly this version
#                                          (may equal the current one, e.g.
#                                          for the very first release)
set -euo pipefail

die() { echo "release: $*" >&2; exit 1; }

[ $# -eq 1 ] || die "usage: just release patch|minor|major|X.Y.Z"
cd "$(git rev-parse --show-toplevel)"

current=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[[ $current =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] || die "can't parse version '$current' in Cargo.toml"
major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]}

case $1 in
  patch) next="$major.$minor.$((patch + 1))" ;;
  minor) next="$major.$((minor + 1)).0" ;;
  major) next="$((major + 1)).0.0" ;;
  [0-9]*.[0-9]*.[0-9]*)
    [[ $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "not a version: $1"
    next=$1 ;;
  *) die "usage: just release patch|minor|major|X.Y.Z" ;;
esac
tag="v$next"

# Preconditions: on an up-to-date, clean main, and the tag is new.
[ "$(git branch --show-current)" = main ] || die "not on main"
[ -z "$(git status --porcelain)" ] || die "working tree is not clean"
git fetch --quiet --tags origin
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || die "main is not in sync with origin/main"
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || die "tag $tag already exists"

read -r -p "Release $tag (currently $current)? [y/N] " answer
[[ $answer =~ ^[yY]$ ]] || die "aborted"

if [ "$next" != "$current" ]; then
  # Undo the bump if anything below fails before the commit.
  trap 'git checkout --quiet -- Cargo.toml Cargo.lock; echo "release: failed, version bump reverted" >&2' ERR
  sed -i.bak "s/^version = \"$current\"/version = \"$next\"/" Cargo.toml && rm Cargo.toml.bak
  cargo update --workspace --quiet # refresh Cargo.lock's own entry only
fi

# Same gate as CI, so a broken release never gets tagged.
just check

if [ -n "$(git status --porcelain)" ]; then
  git commit --quiet -m "Release $tag" Cargo.toml Cargo.lock
fi
trap - ERR
git tag -a "$tag" -m "$tag"
git push --atomic origin main "$tag"

repo=$(gh repo view --json nameWithOwner -q .nameWithOwner 2>/dev/null || echo bendiksolheim/copilot-pace)
echo "Pushed $tag. Follow the release at https://github.com/$repo/actions/workflows/release.yml"
