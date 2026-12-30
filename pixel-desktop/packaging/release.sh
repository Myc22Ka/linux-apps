#!/bin/sh
# Builds dist/*.pkg.tar.zst from the committed tree, without build-machine details (.BUILDINFO).
set -eu
root=$(git rev-parse --show-toplevel); out="$root/dist"; tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
mkdir -p "$out" "$tmp/pkg"
git -C "$root" archive HEAD | tar -x -C "$tmp"
mkdir -p "$out/target" && ln -s "$out/target" "$tmp/pixel-desktop/target" # reuse compiled dependencies
unset CARGO_TARGET_DIR
(cd "$tmp/pixel-desktop/packaging" && PKGDEST="$tmp" makepkg -f --noconfirm)
f=$(basename "$tmp"/pixel-desktop-[0-9]*.pkg.tar.zst)
cd "$tmp/pkg" && bsdtar -xpf "$tmp/$f" && rm -f .BUILDINFO .MTREE
export LANG=C
find . -mindepth 1 -printf '%P\0' | sort -z | bsdtar -cnf - --format=mtree \
  --options='!all,use-set,type,uid,gid,mode,time,size,sha256,link' --uid 0 --gid 0 --null -T - | gzip -c -n > .MTREE
find . -mindepth 1 -printf '%P\0' | sort -z | bsdtar --uid 0 --gid 0 --uname root --gname root -cnf - --null -T - | zstd -q -19 -f -o "$out/$f"
cd "$out" && sha256sum "$f" | tee "$f.sha256"
