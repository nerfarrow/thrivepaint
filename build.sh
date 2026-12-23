#!/bin/bash
# Builds or tests thrivePaint inside Debian 13 (the rig's Dockerfile says with what).
#   ./build.sh cargo test -p thrivepaint-core
set -e
here=$(cd "$(dirname "$0")" && pwd)
out=${THRIVEPAINT_OUT:-$here/build}
mkdir -p "$out"
# At most 8 of the processor's cores, and no more than it has.
cpus=$(nproc); [ "$cpus" -gt 8 ] && cpus=8
exec docker run --rm --cpus "$cpus" -u "$(id -u):$(id -g)" -e HOME=/tmp -v "$here":/src -v "$out":/build -w /src thrivepaint-rig:test "$@"
