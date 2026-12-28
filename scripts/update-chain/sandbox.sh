#!/bin/sh
# Runs a command where nothing of the user's can be reached: a network with only a loopback, its own
# processes, and none of the real home folder, /run, /tmp or /var/tmp. Needs no root.
#
#   unshare --user --map-root-user --net --mount --pid --fork --kill-child --mount-proc \
#     sh sandbox.sh <folder for /tmp> <home folder to hide> <keep>:<keep>... <uid> <gid> <command>...
#
# <keep> are folders the command still gets, read-only. Everything ends with this script, which is the
# first process of its PID namespace, and with it every mount.
set -e
tmp=$1 home=$2 keep=$3 uid=$4 gid=$5
shift 5

ip link set lo up
mount -t tmpfs -o mode=755 tmpfs /run
mkdir -p /run/user /run/keep

n=0
IFS=:
for folder in $keep; do
  n=$((n + 1))
  mkdir "/run/keep/$n"
  mount --bind "$folder" "/run/keep/$n"
  mount -o remount,bind,ro "/run/keep/$n"
done
mount --bind "$tmp" /tmp
mount -t tmpfs tmpfs /var/tmp
mount -t tmpfs tmpfs /dev/shm
mount -t tmpfs tmpfs "$home"
n=0
for folder in $keep; do
  n=$((n + 1))
  mkdir -p "$folder"
  mount --bind "/run/keep/$n" "$folder"
done
unset IFS

# A disk that is easily full, for the cases that need one.
mkdir -p /tmp/small-disk
mount -t tmpfs -o size=400m,mode=777 tmpfs /tmp/small-disk

# AppImages mount themselves with fusermount, which is setuid root. There is no such root here, so it
# gets the one right it needs, which counts in the namespace below only. `/usr/bin/fusermount` is
# where the AppImage runtime looks first.
fusermount=$(command -v fusermount3 || command -v fusermount)
for name in fusermount fusermount3; do
  [ -e "/usr/bin/$name" ] || continue
  cp "$fusermount" "/run/$name"
  chmod 755 "/run/$name"
  setcap cap_sys_admin+ep "/run/$name"
  mount --bind "/run/$name" "$(readlink -f "/usr/bin/$name")"
done

cd /tmp
# As the user again, not as root: Electron refuses to run as root, and root can write to any folder.
# Not `exec`: the first process has to take in orphans.
unshare --user --map-user="$uid" --map-group="$gid" --mount -- "$@"
