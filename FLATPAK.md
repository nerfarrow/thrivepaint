# thrivePaint on any Linux: the Flatpak

The `.deb` is for Debian 13 only. On every other distribution (Ubuntu, Fedora, Linux Mint, Arch,
openSUSE, Pop!_OS, Manjaro, ...) thrivePaint runs as a **Flatpak**: one build that carries everything
it needs and runs the same everywhere. It is made and tested on 64-bit PCs (x86_64); on 64-bit ARM (a
Raspberry Pi, for instance) it should build the same way, but nobody has tried that yet.

It isn't on Flathub. Each release has a ready-made Flatpak file to download and install (step 2). You
can also build it yourself from this repository (step 3): a handful of commands and some patience, as
the first build takes about 45 minutes on a computer with 8 cores (longer with fewer) and about 8 GB of
disk, most of it the tools it is built with, which can go afterwards.

## 1. Get Flatpak and Flathub

Flathub is where Flatpak gets the base thrivePaint runs on (GNOME's runtime) and the tool that builds it.

| Distribution | What to do |
|---|---|
| **Fedora** (Workstation, Silverblue, Kinoite) | Nothing: Flatpak is there. If Flathub isn't switched on, run the `remote-add` line below. |
| **Linux Mint** 18.3 and later | Nothing: Flatpak and Flathub are there. |
| **Ubuntu** 18.10 and later | `sudo apt install flatpak`, then the `remote-add` line below. |
| **Debian** (other than 13) | `sudo apt install flatpak`, then the `remote-add` line below. |
| **Arch** | `sudo pacman -S flatpak` (Flathub comes with it). |
| **openSUSE** Leap and Tumbleweed | `sudo zypper install flatpak`, then the `remote-add` line below. |
| anything else | Flathub's own guide for your distribution: <https://flathub.org/setup> |

The `remote-add` line:

```bash
flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
```

If Flatpak was new on your computer, **restart** once before going on, so your desktop finds the
programs it installs.

## 2. Install the ready-made file

From the [Releases page](https://github.com/nerfarrow/thrivepaint/releases), download
`thrivepaint-VERSION-x86_64.flatpak` (about 33 MB). Then, in the folder you saved it to, with the
version you downloaded:

```bash
flatpak install --user thrivepaint-0.16.4-x86_64.flatpak
```

If you haven't got GNOME's runtime yet, Flatpak fetches it from Flathub along with it: about 2.5 GB on
disk, shared with every other program that uses it. thrivePaint is then in your desktop's menu, or:

```bash
flatpak run com.nerfarrow.thrivePaint
flatpak run com.nerfarrow.thrivePaint picture.pdn    # with a file
```

A file installed this way doesn't update itself: `flatpak update` keeps GNOME's runtime up to date, but
not thrivePaint. For a new version, download its file and install it over the old one:

```bash
flatpak install --user --reinstall thrivepaint-0.16.5-x86_64.flatpak
```

Double-clicking the file may open it in your software center (GNOME Software, KDE Discover) to install
from there; that hasn't been tried.

## 3. Or build it yourself

You need `git` (almost every distribution has it; else install it as you did Flatpak). Then:

```bash
# the tool that builds Flatpaks, itself as a Flatpak
flatpak install --user flathub org.flatpak.Builder

# thrivePaint's source
git clone https://github.com/nerfarrow/thrivepaint.git
cd thrivepaint

# build it and install it for you
flatpak run org.flatpak.Builder --user --install-deps-from=flathub --install --force-clean \
    build-dir flatpak/com.nerfarrow.thrivePaint.yml
```

The builder fetches GNOME's runtime and the Rust compiler from Flathub, then builds the libraries
thrivePaint uses that the runtime hasn't got (HEIC, JPEG XR, Assimp for 3D models, Open CASCADE for
STEP, Manifold), then thrivePaint. Open CASCADE is most of the time. Nothing is installed outside your
own home folder.

thrivePaint is then in your desktop's menu, or:

```bash
flatpak run com.nerfarrow.thrivePaint
flatpak run com.nerfarrow.thrivePaint picture.pdn    # with a file
```

## 4. Updating and removing it

To update a build of your own, from the `thrivepaint` folder:

```bash
git pull
flatpak run org.flatpak.Builder --user --install-deps-from=flathub --install --force-clean \
    build-dir flatpak/com.nerfarrow.thrivePaint.yml
```

Only what changed is built again: the libraries are kept from the first time (in `.flatpak-builder`
there), so an update takes minutes.

To remove it, however it was installed: `flatpak uninstall --user com.nerfarrow.thrivePaint`. Its settings stay in
`~/.var/app/com.nerfarrow.thrivePaint` until you add `--delete-data`. The `thrivepaint` folder (with
`build-dir` and `.flatpak-builder` in it) can then be deleted too.

### Getting the disk space back

Once it is installed, thrivePaint needs only GNOME's runtime. What built it can go:

```bash
# in the thrivepaint folder: the build and its saved libraries
rm -rf build-dir .flatpak-builder
# the compilers and the builder, and whatever only they needed
flatpak uninstall --user org.flatpak.Builder org.gnome.Sdk org.freedesktop.Sdk.Extension.rust-stable
flatpak uninstall --user --unused
```

An update then starts from the beginning again, as the first build did.

The build also installs `com.nerfarrow.thrivePaint.Debug` (about 160 MB), which is only of use for
reading what happened in a crash. `flatpak uninstall --user com.nerfarrow.thrivePaint.Debug` removes it.

## 5. What is different in the Flatpak

- **Which folders it sees**: your home folder, `/media`, `/run/media` and `/mnt` (where USB drives and
  other disks usually appear). Anything else it doesn't see. To let it open files somewhere else, e.g.
  `/srv/pictures`:

  ```bash
  flatpak override --user --filesystem=/srv/pictures com.nerfarrow.thrivePaint
  ```

- **Scanning**: File > Acquire > From Scanner is greyed out. It runs your system's own `scanimage`,
  which a Flatpak can't reach. Scan with your system's scanning program and open the picture.
- **Its settings** are kept in `~/.var/app/com.nerfarrow.thrivePaint/` rather than `~/.config`.
- **The graphics card**: the 3D view and the slowest effects run on it through Vulkan. With an NVIDIA
  card Flatpak needs its own copy of the driver's graphics part; `flatpak update` fetches the one that
  matches your driver. Without Vulkan everything still works, worked out by the processor instead.
  The About window (the **?** at the top right), page System, says which card it found.
- **The About window's System page** names your distribution, followed by "in a Flatpak". Copy that
  page into anything you report.

## If something goes wrong

**The build stops** with `Command 'thrivepaint' not found`, or with an error about FUSE or
`rofiles-fuse`: the builder couldn't use FUSE, as can happen inside a container (it did in Docker).
Add `--disable-rofiles-fuse` to the build line and run it again; what was already built is kept.

**The program misbehaves**: start it from a terminal to see what it says:

```bash
flatpak run com.nerfarrow.thrivePaint
```

and report it at <https://github.com/nerfarrow/thrivepaint/issues> with what it said and the About
window's System page.
