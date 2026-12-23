#!/bin/bash
# Builds thrivePaint and packs it as a .deb for Debian 13 and thriveOS:
#   ./package.sh            → $THRIVEPAINT_OUT/thrivepaint_VERSION_amd64.deb
set -e
cd "$(dirname "$0")"
out=${THRIVEPAINT_OUT:-$PWD/build}
./build.sh cargo build --release --locked
./build.sh bash -ec '
  v=$(sed -n "s/^version = \"\(.*\)\"/\1/p" Cargo.toml | head -1); arch=$(dpkg --print-architecture)
  d=$(mktemp -d)/thrivepaint; id=com.nerfarrow.thrivePaint
  install -D -m755 /build/target/release/thrivepaint $d/usr/bin/thrivepaint
  for r in read-scene read-cad join-solids; do install -D -m755 /build/target/release/$r $d/usr/lib/thrivepaint/$r; done
  strip $d/usr/bin/thrivepaint $d/usr/lib/thrivepaint/*
  install -D -m644 app/desktop/$id.desktop $d/usr/share/applications/$id.desktop
  install -D -m644 app/desktop/$id.svg $d/usr/share/icons/hicolor/scalable/apps/$id.svg
  install -D -m644 app/desktop/$id.xml $d/usr/share/mime/packages/$id.xml
  mkdir -p $d/DEBIAN $d/usr/share/doc/thrivepaint
  cat > $d/usr/share/doc/thrivepaint/copyright <<X
thrivePaint (https://github.com/nerfarrow/thrivepaint) is free software under the GNU General
Public License, version 3 or (at your option) any later version: on Debian that is
/usr/share/common-licenses/GPL-3.

/usr/lib/thrivepaint/join-solids has the Manifold library 4.0.0 in it
(https://github.com/elalish/manifold), unchanged, under the Apache License 2.0:
on Debian that is /usr/share/common-licenses/Apache-2.0.

$(cat /opt/manifold/AUTHORS)
X
  cat > $d/DEBIAN/control <<X
Package: thrivepaint
Version: $v
Architecture: $arch
Maintainer: nerfarrow <nerfarrow@users.noreply.github.com>
Depends: libgtk-4-1 (>= 4.18), libc6 (>= 2.41), liblcms2-2 (>= 2.16), librsvg2-common, libheif1 (>= 1.23), libheif-plugin-aomenc, libheif-plugin-x265, libjxl0.11, libwebp7, libwebpmux3, libwebpdemux2, libtiff6, libjpeg62-turbo, libjxr0t64, libassimp5, libtbb12
Recommends: libocct-data-exchange-7.8, libvulkan1, mesa-vulkan-drivers | vulkan-icd
Section: graphics
Priority: optional
Installed-Size: $(du -sk $d/usr | cut -f1)
Description: paint program for thriveOS
 Draw, and edit pictures in layers. Opens and saves Paint.NET files (.pdn),
 PNG, JPEG, WebP, AVIF, HEIC, JPEG XL, JPEG XR, TIFF, BMP, GIF, TGA and DDS.
 Opens 3D models, paints on them, changes their shape and saves them (STL, OBJ, 3MF, PLY, glTF;
 opens FBX, Blender and others too, STEP and IGES with
 libocct-data-exchange-7.8). The slowest distortions and blurs run on the
 graphics card where Vulkan has one.
X
  desktop-file-validate $d/usr/share/applications/$id.desktop
  dpkg-deb --root-owner-group --build $d /build/thrivepaint_${v}_$arch.deb'
ls -la "$out"/thrivepaint_*.deb
