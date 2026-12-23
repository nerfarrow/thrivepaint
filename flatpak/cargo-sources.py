#!/usr/bin/env python3
"""Writes cargo-sources.json: every crate in Cargo.lock as a download that flatpak-builder checks by its
checksum, put where cargo takes it from with no network. Run it again whenever Cargo.lock changes:

    python3 flatpak/cargo-sources.py > flatpak/cargo-sources.json
"""
import json
import pathlib
import sys
import tomllib

MODULE = "thrivepaint"  # the module's name in the manifest: its build directory is /run/build/<that>
here = pathlib.Path(__file__).resolve().parent
lock = tomllib.loads((here.parent / "Cargo.lock").read_text())
vendor = "cargo/vendor"
sources = []
for p in lock["package"]:
    source = p.get("source")
    if source is None:  # thrivePaint's own crates
        continue
    if source != "registry+https://github.com/rust-lang/crates.io-index":
        sys.exit(f"{p['name']} {p['version']} comes from {source}: only crates.io is handled")
    name, version, sum = p["name"], p["version"], p["checksum"]
    dest = f"{vendor}/{name}-{version}"
    sources.append({"type": "archive", "archive-type": "tar-gzip", "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
                    "sha256": sum, "dest": dest})
    # Cargo wants to be told the crate is as it came; with no list of files it checks nothing more.
    sources.append({"type": "inline", "contents": json.dumps({"package": sum, "files": {}}), "dest": dest, "dest-filename": ".cargo-checksum.json"})
config = f"""[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/run/build/{MODULE}/{vendor}"
"""
sources.append({"type": "inline", "contents": config, "dest": "cargo", "dest-filename": "config.toml"})
json.dump(sources, sys.stdout, indent=1)
print()
