#!/usr/bin/env bash
# auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
#
# SPDX-License-Identifier: MIT
# Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>
#
# Install the program and the part it loads at run time: the (auga-lens config)
# settings language, the documents and the logo.  A distribution recipe stages
# the same tree with --destdir, and a cross build names the binary it compiled
# with --binary.
set -euo pipefail
unset CDPATH

cd "$(dirname "${BASH_SOURCE[0]}")/.."
source_root=$PWD

usage() {
  cat <<'EOF'
Usage: scripts/install.sh [--prefix DIR] [--destdir DIR] [--binary PATH]
                          [--no-build]

  --prefix DIR   install prefix (default: /usr/local)
  --destdir DIR  staging root, as used by package recipes (or $DESTDIR)
  --binary PATH  install this binary instead of building one
  --no-build     install the target/release/auga-lens already built
EOF
}

prefix=/usr/local
destdir=${DESTDIR:-}
binary=
build=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --prefix)
      [[ $# -ge 2 ]] || { usage >&2; exit 2; }
      prefix=$2
      shift 2
      ;;
    --prefix=*)
      prefix=${1#--prefix=}
      shift
      ;;
    --destdir)
      [[ $# -ge 2 ]] || { usage >&2; exit 2; }
      destdir=$2
      shift 2
      ;;
    --destdir=*)
      destdir=${1#--destdir=}
      shift
      ;;
    --binary)
      [[ $# -ge 2 ]] || { usage >&2; exit 2; }
      binary=$2
      build=0
      shift 2
      ;;
    --binary=*)
      binary=${1#--binary=}
      build=0
      shift
      ;;
    --no-build)
      build=0
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      printf 'install: unknown option %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ -n "$binary" ]]; then
  [[ $binary = /* ]] || binary=$source_root/$binary
else
  if [[ $build -eq 1 ]]; then
    cargo build --locked --release --bin auga-lens
  fi
  binary=$source_root/target/release/auga-lens
fi

[[ -x "$binary" ]] || {
  printf 'install: %s is missing; run without --no-build first\n' "$binary" >&2
  exit 1
}

if [[ -n "$destdir" ]]; then
  root=$destdir${prefix}
else
  root=$prefix
fi

install -Dm755 "$binary" "$root/bin/auga-lens"
# The settings language is what the program evaluates on every reload, so it
# is staged beside the binary's prefix rather than left to a system default.
install -d "$root/share/guile/site/3.0"
cp -R "$source_root/scheme/auga-lens" "$root/share/guile/site/3.0/auga-lens"
install -Dm644 "$source_root/README.org" "$root/share/doc/auga-lens/README.org"
install -Dm644 "$source_root/NEWS.org" "$root/share/doc/auga-lens/NEWS.org"
install -Dm644 "$source_root/assets/auga-lens.svg" "$root/share/doc/auga-lens/assets/auga-lens.svg"
install -Dm644 "$source_root/LICENSE" "$root/share/licenses/auga-lens/LICENSE"

printf 'installed auga-lens to %s/bin/auga-lens\n' "$root"
printf 'installed (auga-lens config) to %s\n' "$root/share/guile/site/3.0/auga-lens"
printf 'start it where your session starts applications: a bare auga-lens\n'
printf 'is the resident key HUD and volume/brightness watcher\n'
