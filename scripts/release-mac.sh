#!/usr/bin/env bash
# Build the Mac download on this Mac. With a tag, add it to the draft release that the
# Release workflow made for that tag, and publish the release. Without one, build and
# check what is committed, and upload nothing.
set -euo pipefail

cd "$(dirname "$0")/.."
tag="${1:-}"
work="$PWD/target/release-mac"
rm -rf "$work/src" "$work/bintmp" "$work/dist"
mkdir -p "$work/src" "$work/bintmp" "$work/dist"

if [ -n "$tag" ]; then
  if [ "$(gh release view "$tag" --json isDraft --jq .isDraft)" != "true" ]; then
    echo "$tag is published already." >&2
    exit 1
  fi
  if [ "$(git ls-remote origin "refs/tags/$tag" | cut -f1)" != "$(git rev-parse "refs/tags/$tag")" ]; then
    echo "$tag is not the same here as on GitHub." >&2
    exit 1
  fi
  gh release download "$tag" --dir "$work/dist" --pattern "bintmp-[lw]*"
  # The licences are the same for every system, and the workflow has listed them.
  tar -xzf "$work/dist/bintmp-linux.tar.gz" -C "$work" bintmp/THIRD-PARTY-LICENSES.html
fi
git archive "${tag:-HEAD}" | tar -x -C "$work/src"

cd "$work/src"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
if [ -n "$tag" ] && [ "$tag" != "v$version" ]; then
  echo "The tag is $tag and Cargo.toml says $version." >&2
  exit 1
fi

export CARGO_TARGET_DIR="$work/build"
cargo test --quiet --workspace --locked
# Keeps this Mac's folder names out of the program.
export RUSTFLAGS="--remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$HOME/.rustup=/rustup --remap-path-prefix=$work/src=/bintmp"
targets=(aarch64-apple-darwin x86_64-apple-darwin)
rustup target add "${targets[@]}"
programs=()
for target in "${targets[@]}"; do
  cargo build --quiet --release --locked --bin bintmp --target "$target"
  programs+=("$CARGO_TARGET_DIR/$target/release/bintmp")
done

cd "$work"
lipo -create "${programs[@]}" -output bintmp/bintmp
if [ "$(lipo -archs bintmp/bintmp | xargs -n1 | sort | xargs)" != "arm64 x86_64" ]; then
  echo "It is not built for both kinds of Mac." >&2
  exit 1
fi
if strings -a bintmp/bintmp | grep -F "$HOME"; then
  echo "The program names folders on this Mac." >&2
  exit 1
fi
if otool -L bintmp/bintmp | awk '/^\t/ { print $1 }' | grep -vE '^(/System/Library/|/usr/lib/)'; then
  echo "It needs a library that people may not have." >&2
  exit 1
fi
hello='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"release","version":"0"}}}'
for arch in arm64 x86_64; do
  if ! arch "-$arch" bintmp/bintmp --version | grep -qx "bintmp $version" ||
    ! echo "$hello" | arch "-$arch" bintmp/bintmp --simulate | grep -q '"name":"bintmp"'; then
    echo "It does not start on $arch. An Apple silicon Mac needs Rosetta for x86_64." >&2
    exit 1
  fi
done

cp src/LICENSE src/NOTICE bintmp/
zip -qrX dist/bintmp-macos.zip bintmp

if [ -z "$tag" ]; then
  echo "Built and checked $work/dist/bintmp-macos.zip, without the licences of the libraries. Nothing was uploaded."
  exit 0
fi
cd dist
shasum -a 256 bintmp-* > checksums.txt
gh release upload "$tag" bintmp-macos.zip checksums.txt --clobber
gh release edit "$tag" --draft=false
