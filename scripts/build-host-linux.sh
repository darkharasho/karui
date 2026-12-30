#!/usr/bin/env bash
# Builds the KarUI host for release on Linux, into a host dir for packages/packager:
#   target/host-linux/karui         the host, needing glibc 2.35 or older
#   target/host-linux/karui-rescue  what starts it, linked to nothing: it must run where the host
#                                   can't
#   target/host-linux/THIRD-PARTY-LICENSES.txt
#                                   the licences of what is in the two (scripts/licences.mjs)
#   target/host-linux/lib/          the libraries the host needs that a desktop may not have, and
#                                   their licences
# Usage: scripts/build-host-linux.sh [--direct]
#
# It builds in a podman ubuntu:22.04 container, which has glibc 2.35. The cargo, rustup and target
# folders are kept in the karui-m4-cache volume. With --direct it builds on this machine instead,
# which only makes sense on ubuntu 22.04 with PACKAGES and rustup installed (CI's build-host-linux
# job). The licences are made on this machine either way: that needs cargo, Node and `npm ci`.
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
  bison ninja-build
  musl-tools
)

# karui-rescue is linked to musl, statically.
MUSL=x86_64-unknown-linux-musl

# libxkbcommon is built here and bundled with libxkbcommon-x11 and libxcb-xkb, because some desktops
# lack the last two. libxkbcommon-x11 writes structs that libxkbcommon reads, so the two must be of
# one build: beside another version's, either one crashes. The packager refuses part of the set.
XKB=(libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1)
# Every keyboard layout goes through it, so it is upstream's current release and not 22.04's 1.4.
XKBCOMMON_VERSION=1.13.3
XKBCOMMON_SHA256=b50339154ec5351fe985cfa874cd3367e1e656b2688a1f23f3ed856fbb94d6f2
# It needs meson 1.4 (22.04 has 0.61). This is PyPI's wheel, with PyPI's checksum.
MESON_URL=https://files.pythonhosted.org/packages/03/61/c3c6dffe016ccdbb39811912124207cbc184720c37db79fc16536c738038/meson-1.13.1-py3-none-any.whl
MESON_SHA256=a00d772ab99f1388b360f9641563927261b27856f61d0f34e3efee791967acf7

# The libraries every desktop has; the system's own are used. zlib is one of them because the
# system's GPU drivers use it too: an older copy of ours, loaded first, would break them.
# libvulkan is another, though some desktops lack it (docs/notes/known-gaps.md): without a driver,
# which they lack too, a loader of ours would draw nothing.
BASE='^(ld-linux.*|lib(c|m|dl|rt|pthread|resolv|util)|libstdc\+\+|libgcc_s|libz|libX11.*|libXau|libXdmcp|libxcb.*|libwayland-.*|libfontconfig|libfreetype|libvulkan)\.so(\..*)?$'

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
      nice -n 19 scripts/build-host-linux.sh --programs'
}

# First, as it takes seconds, and fails if something has no accepted licence. The file goes beside the
# programs once they are made: `programs` removes the old one with the old programs.
make_licences() {
  licences="$(mktemp)"
  trap 'rm -f "$licences"' EXIT
  node "$repo/scripts/licences.mjs" --platform linux --out "$licences"
}
place_licences() { install -m 644 "$licences" "$out/THIRD-PARTY-LICENSES.txt"; }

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

# Downloads $1 to $3 unless it is there, and checks its sha256 is $2.
fetch() {
  [ -f "$3" ] || curl --proto =https --tlsv1.2 --retry 3 -sSfL "$1" -o "$3"
  if ! echo "$2  $3" | sha256sum --check --quiet; then
    rm -f "$3"
    echo "build-host-linux: $1 does not have the pinned sha256" >&2
    exit 1
  fi
}

# Puts the XKB libraries and their licences into lib/.
bundle_xkb() {
  local work="$1/xkbcommon" name
  local archive="$1/xkbcommon-$XKBCOMMON_VERSION.tar.gz" wheel="$1/${MESON_URL##*/}"
  fetch "https://github.com/xkbcommon/libxkbcommon/archive/refs/tags/xkbcommon-$XKBCOMMON_VERSION.tar.gz" \
    "$XKBCOMMON_SHA256" "$archive"
  fetch "$MESON_URL" "$MESON_SHA256" "$wheel"
  rm -rf "$work"
  mkdir -p "$work/src" "$work/meson"
  tar --extract --file "$archive" --directory "$work/src" --strip-components 1
  python3 -I -m zipfile -e "$wheel" "$work/meson"
  meson() { PYTHONPATH="$work/meson" python3 -m mesonbuild.mesonmain "$@"; }
  # Layouts and Compose files are the system's. The two .d folders are xkeyboard-config 2.45's
  # places for added layouts.
  meson setup "$work/build" "$work/src" --buildtype release --prefix /usr --libdir lib --sysconfdir /etc \
    -Dxkb-config-root=/usr/share/X11/xkb -Dxkb-config-extra-path=/etc/xkb -Dx-locale-root=/usr/share/X11/locale \
    -Dxkb-config-versioned-extensions-path=/usr/share/xkeyboard-config-2.d \
    -Dxkb-config-unversioned-extensions-path=/usr/share/xkeyboard-config.d \
    -Denable-x11=true -Denable-tools=false -Denable-wayland=false -Denable-xkbregistry=false \
    -Denable-bash-completion=false -Denable-docs=false
  meson compile -C "$work/build"
  meson install -C "$work/build" --destdir "$work/root" --strip

  for name in libxkbcommon.so.0 libxkbcommon-x11.so.0; do
    cp --dereference "$work/root/usr/lib/$name" "$out/lib/$name"
  done
  cp --dereference "$(ldd "$out/lib/libxkbcommon-x11.so.0" | awk '$1 == "libxcb-xkb.so.1" { print $3 }')" "$out/lib/"
  cp "$work/src/LICENSE" "$out/lib/LICENSE.libxkbcommon.txt"
  cp /usr/share/doc/libxcb-xkb1/copyright "$out/lib/LICENSE.libxcb-xkb.txt"
}

# Everything but the licences, on this machine. Without them the packager refuses the folder.
programs() {
  local name path
  cd "$repo"
  # DT_RPATH, not the default DT_RUNPATH: it also covers what the libraries in lib/ need.
  cargo rustc --release --locked -p karui-host --bin karui -- \
    -C 'link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib'
  rustup target add "$MUSL"
  cargo build --profile rescue --locked -p karui-rescue --target "$MUSL"
  mkdir -p "$out"
  rm -rf "$out/karui" "$out/karui-rescue" "$out/lib" "$out/THIRD-PARTY-LICENSES.txt"
  mkdir "$out/lib"
  cp "${CARGO_TARGET_DIR:-target}/release/karui" "$out/karui"
  cp "${CARGO_TARGET_DIR:-target}/$MUSL/rescue/karui-rescue" "$out/karui-rescue"
  if readelf --program-headers --dynamic "$out/karui-rescue" | grep -E 'INTERP|NEEDED'; then
    echo 'build-host-linux: karui-rescue is not a static program' >&2
    exit 1
  fi
  # Function names stay, for readable backtraces.
  strip --strip-debug "$out/karui"
  bundle_xkb "$(realpath "${CARGO_TARGET_DIR:-target}")"
  collect "$out/karui"
  for name in "${XKB[@]}"; do
    path="$(ldd "$out/karui" | awk -v name="$name" '$1 == name { print $3 }')"
    if [ ! "$path" -ef "$out/lib/$name" ]; then
      echo "build-host-linux: the host loads $name from '$path', not from lib/" >&2
      exit 1
    fi
  done
  echo "build-host-linux: $(du -h "$out/karui" | cut -f1) karui, $(du -h "$out/karui-rescue" | cut -f1) karui-rescue, bundled: $(ls "$out/lib" | tr '\n' ' ')"
}

case "${1:-}" in
  --packages) echo "${PACKAGES[@]}" ;;
  --direct) make_licences; programs; place_licences ;;
  # For the container, which has no Node.
  --programs) programs ;;
  '') make_licences; in_container; place_licences ;;
  *)
    echo 'usage: scripts/build-host-linux.sh [--direct | --packages]' >&2
    exit 2
    ;;
esac
