#!/usr/bin/env bash
# Builds the KarUI host for release on Linux, into a host dir for packages/packager:
#   target/host-linux/karui  the host, needing glibc 2.35 or older
#   target/host-linux/lib/   the libraries it needs that a desktop may not have (none today)
# Usage: scripts/build-host-linux.sh [--direct]
#
# It builds in a podman ubuntu:22.04 container, which has glibc 2.35. The cargo, rustup and target
# folders are kept in the karui-m4-cache volume. With --direct it builds on this machine instead,
# which only makes sense on ubuntu 22.04 with PACKAGES and rustup installed (CI's build-host-linux
# job).
#
# The host finds lib/ through its own rpath ($ORIGIN/lib), so nothing has to set LD_LIBRARY_PATH,
# which the programs the app starts would inherit.
set -euo pipefail

# What the build needs from apt; CI installs the same list (--packages prints it).
PACKAGES=(
  build-essential ca-certificates curl git clang libclang-dev llvm-dev make python3 pkg-config cmake
  libssl-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
  libxcb-randr0-dev libxcb-xkb-dev libxcb1-dev libx11-xcb-dev libxcb-shape0-dev libxcb-xfixes0-dev
  libvulkan-dev libfontconfig-dev libfreetype-dev libasound2-dev
)

# The libraries every desktop has; the system's own are used. zlib is one of them because the
# system's GPU drivers use it too: an older copy of ours, loaded first, would break them.
# libxkbcommon-x11 is another, though some desktops lack it (docs/notes/known-gaps.md): it writes
# structs that libxkbcommon reads, so ours beside the system's libxkbcommon crashes.
BASE='^(ld-linux.*|lib(c|m|dl|rt|pthread|resolv|util)|libstdc\+\+|libgcc_s|libz|libX11.*|libXau|libXdmcp|libxcb.*|libwayland-.*|libxkbcommon.*|libfontconfig|libfreetype|libvulkan)\.so(\..*)?$'

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$repo/target/host-linux"

in_container() {
  podman build --tag karui-m4-build - <<CONTAINERFILE
FROM docker.io/library/ubuntu:22.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends ${PACKAGES[*]}
CONTAINERFILE
  mkdir -p "$out"
  # The sources are read-only, and label=disable leaves their SELinux labels alone.
  podman run --rm --name karui-m4-build-host --security-opt label=disable \
    --volume "$repo:/src:ro" --volume "$out:/src/target/host-linux" --volume karui-m4-cache:/cache \
    --env CARGO_HOME=/cache/cargo --env RUSTUP_HOME=/cache/rustup --env CARGO_TARGET_DIR=/cache/target \
    --workdir /src karui-m4-build bash -euc '
      export PATH="$CARGO_HOME/bin:$PATH"
      command -v rustup >/dev/null ||
        curl --proto =https --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --default-toolchain none
      rustup show active-toolchain >/dev/null 2>&1 || rustup toolchain install
      nice -n 19 scripts/build-host-linux.sh --direct'
}

# The names of the libraries $1 asks for.
needed() { readelf --dynamic "$1" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'; }

# Copies into lib/ what $1 needs outside BASE, and what those need. A base library's own needs come
# with it, so they are not followed.
collect() {
  local name path
  for name in $(needed "$1"); do
    if [[ "$name" =~ $BASE || -e "$out/lib/$name" ]]; then continue; fi
    path="$(ldd "$1" | awk -v name="$name" '$1 == name { print $3 }')"
    if [ ! -f "$path" ]; then
      echo "build-host-linux: $name, which $1 needs, is not installed" >&2
      exit 1
    fi
    cp --dereference "$path" "$out/lib/$name"
    collect "$path"
  done
}

direct() {
  cd "$repo"
  # DT_RPATH, not the default DT_RUNPATH: it also covers what the libraries in lib/ need.
  cargo rustc --release --locked -p karui-host --bin karui -- \
    -C 'link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib'
  mkdir -p "$out"
  rm -rf "$out/karui" "$out/lib"
  mkdir "$out/lib"
  cp "${CARGO_TARGET_DIR:-target}/release/karui" "$out/karui"
  # Function names stay, for readable backtraces.
  strip --strip-debug "$out/karui"
  collect "$out/karui"
  echo "build-host-linux: $(du -h "$out/karui" | cut -f1) karui, bundled: $(ls "$out/lib" | tr '\n' ' ')"
}

case "${1:-}" in
  --packages) echo "${PACKAGES[@]}" ;;
  --direct) direct ;;
  '') in_container ;;
  *)
    echo 'usage: scripts/build-host-linux.sh [--direct | --packages]' >&2
    exit 2
    ;;
esac
