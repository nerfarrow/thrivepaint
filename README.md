# thrivePaint

A paint program for Linux, written in Rust with GTK 4. Its layout, tools and keyboard shortcuts
follow Paint.NET's, and it opens and saves Paint.NET's own files (`.pdn`), layers and all.

It was written from nothing, first for thriveOS: not a port and not a fork.
What it does comes from Paint.NET's manual and change log and from using the program, the `.pdn`
format from Microsoft's public description of the format underneath it (MS-NRBF). It has none of
Paint.NET's code, icons or logo, and no connection with Paint.NET or its makers.

## What it does

- **Pictures in layers**, with 14 blend modes, opacity and the whole Layers menu; selections
  (rectangle, lasso, ellipse, Magic Wand) that add, subtract, intersect and invert.
- **Paint.NET's tools and keys**: Paintbrush, Pencil, Eraser, Paint Bucket, Gradient, Shapes, Line /
  Curve, Text, Clone Stamp, Recolor, Color Picker, Move Pixels, Zoom, Pan; pen pressure.
- **Its adjustments and effects**, previewed as they are set. The slowest distortions run on the
  graphics card where Vulkan has one.
- **Files**: `.pdn`, PNG, JPEG, WebP, AVIF, HEIC, JPEG XL, JPEG XR, TIFF, BMP, GIF, TGA and DDS; color
  profiles; HDR pictures brought down to an ordinary screen. Printing, and scanning (SANE).
- **3D models**: opens STL, OBJ, 3MF, PLY, OFF, AMF, glTF, FBX, DAE, 3DS and Blender files, and STEP and
  IGES with Open CASCADE. Turn them in a 3D view drawn on the graphics card, paint on them, add and cut
  shapes, sculpt them, split a 3MF's colors into layers, and save them as STL, OBJ, 3MF (with the
  filament colors Bambu Studio and OrcaSlicer read), PLY or glTF.

## Installing

For **Debian 13 (trixie)** on a 64-bit PC: build the package as below, then

```bash
sudo apt install ./build/thrivepaint_VERSION_amd64.deb
```

apt brings what it needs with it.

**Every other distribution** (Ubuntu, Fedora, Mint, Arch, openSUSE, ...): the Flatpak. How to get it
running is in [FLATPAK.md](FLATPAK.md). It isn't on Flathub yet.

## Building

Everything runs in Debian 13's own compiler and GTK, in a container:

```bash
docker build -t thrivepaint-rig:test .
./build.sh cargo test --release          # the picture, the files, every tool
./build.sh env ROUNDS=12000 cargo test --release --test anything   # random use, for longer
./build.sh cargo build --release
./package.sh                             # → build/thrivepaint_VERSION_amd64.deb
./build.sh cargo run --release --example pdninfo FILE.pdn   # what is in a .pdn
./build.sh cargo run --release --example kinds -- out DIR FILE   # a picture in every kind and way
./build.sh cargo run --release --example kinds -- in FILE…       # what is read of each
./build.sh cargo run --release --example see -- OUT.png W H TURN TILT MODEL   # a 3D model, drawn
./build.sh cargo run --release --features gpu --example card -- [W H] [cpu]   # the card's effects, timed
```

Output goes to `$THRIVEPAINT_OUT` (by default `build/` here), mounted at `/build`. To try it
without a screen, `rig/desk.sh` starts the desktop and runs a script in it, where `paint FILE…` starts the program and `hand` takes lines like `move 500 400`,
`down`, `key ctrl+z`, `shot name` (see `rig/hand.py`); pictures land in `/out`.

To build without a container, on Debian 13: the packages the [Dockerfile](Dockerfile) installs, and
Manifold 4.0.0 in `/opt/manifold`, built as the Dockerfile builds it.

How it is put together, and why, is in [DESIGN.md](DESIGN.md).

## License

thrivePaint is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License as published by the Free Software Foundation, either version 3 of the License,
or (at your option) any later version. See [LICENSE](LICENSE).

The package's `join-solids` has the Manifold library in it, unchanged, under the Apache License 2.0.

Written with Claude (Anthropic).
