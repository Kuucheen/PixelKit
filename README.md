<p align="center">
  <img src="docs/media-thumbnail-5to1.png" alt="PixelKit's color picker, screen ruler, and code scanner">
</p>

<h1 align="center">PixelKit</h1>

<p align="center">
  A color picker, magnifier, zoom and draw overlay, code scanner, and screen ruler
  for Linux.<br>
  Inspired by Microsoft PowerToys, native on X11 and Wayland.
</p>

<p align="center">
  <a href="https://github.com/Kuucheen/PixelKit/releases/latest"><img src="https://img.shields.io/github/v/release/Kuucheen/PixelKit?style=flat&label=release" alt="Latest release"></a>
  <a href="https://github.com/Kuucheen/PixelKit/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/Kuucheen/PixelKit/ci.yml?branch=main&style=flat&label=CI" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Kuucheen/PixelKit?style=flat" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="docs/USAGE.md">User guide</a> ·
  <a href="docs/WAYLAND.md">Wayland help</a>
</p>

https://github.com/user-attachments/assets/629fe1d4-6618-4bb8-84e9-3e2bb0a523f2

## Tools

| Tool | What it does | Default shortcut |
|---|---|---|
| **Color picker** | Zoom in on any pixel and copy its color in one of 16 formats | `Super+Shift+C` |
| **Magnifier** | Enlarge the area around the pointer | `Super+Shift+Z` |
| **Zoom & Draw** | Freeze the screen, zoom in, and draw on it while you present | `Super+Shift+D` |
| **Code scanner** | Find every QR code and barcode on screen, then copy its text or open its link | `Super+Shift+Q` |
| **Screen ruler** | Measure areas and the gaps between edges in px, in, cm, or mm | `Super+Shift+M` |
| **Color editor** | Adjust picked colors, browse your history, and export it | After a pick |

Everything stays on your machine. PixelKit has no telemetry, no cloud service,
and no root helper.

## Install

Packages are built for x86_64. Pick your distribution:

<details>
<summary><strong>Fedora 44, 45, and Rawhide</strong></summary>

```bash
sudo dnf copr enable kuchen/pixelkit
sudo dnf install pixelkit
```

Built in the [kuchen/pixelkit Copr repository](https://copr.fedorainfracloud.org/coprs/kuchen/pixelkit/).

</details>

<details>
<summary><strong>Arch Linux</strong></summary>

```bash
yay -S pixelkit
```

Any AUR helper works. To build the [AUR package](https://aur.archlinux.org/packages/pixelkit)
by hand:

```bash
git clone https://aur.archlinux.org/pixelkit.git
cd pixelkit
makepkg -si
```

</details>

<details>
<summary><strong>Debian 13, Ubuntu 24.04 and 26.04</strong></summary>

Set `repo` to match your distribution, then add the signing key and APT source:

```bash
repo=xUbuntu_24.04 # Debian_13, xUbuntu_24.04, or xUbuntu_26.04
base="https://download.opensuse.org/repositories/home:/kuchen:/PixelKit/$repo"

sudo apt install curl gpg
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL "$base/Release.key" | gpg --dearmor | \
  sudo tee /etc/apt/keyrings/pixelkit-obs.gpg >/dev/null
echo "deb [signed-by=/etc/apt/keyrings/pixelkit-obs.gpg] $base/ /" | \
  sudo tee /etc/apt/sources.list.d/pixelkit-obs.list
sudo apt update
sudo apt install pixelkit
```

Built in the [home:kuchen:PixelKit OBS project](https://build.opensuse.org/project/show/home:kuchen:PixelKit).
The signing key fingerprint is
`C246 A272 BD2F B2A0 4044 ECDA C7C1 26FB 1D6D 878E`.

</details>

<details>
<summary><strong>Other distributions</strong></summary>

Each [release](https://github.com/Kuucheen/PixelKit/releases/latest) includes a
portable archive next to the RPM and DEB packages.

To build from source instead, you need Rust 1.95 or newer, GCC, and `make`. This
installs PixelKit into `~/.local`:

```bash
git clone https://github.com/Kuucheen/PixelKit.git
cd PixelKit
./scripts/install-user.sh
```

[CONTRIBUTING.md](CONTRIBUTING.md) covers system-wide installs, and the
[packaging guide](docs/PACKAGING.md) covers Flatpak, Snap, Nix, and AppImage
builds.

</details>

## Get started

1. Open PixelKit from your app menu or run `pixelkit`, then launch any tool.
2. To use the shortcuts, open **Background shortcuts** and click
   **Start automatically at login**.
3. On Wayland, your desktop asks before PixelKit can take screenshots, and it
   has the final say on shortcut keys. If something doesn't work, see
   [Wayland help](docs/WAYLAND.md).

## Documentation

- [User guide](docs/USAGE.md): controls, color formats, commands, and settings
- [X11 and Wayland](docs/WAYLAND.md): differences, permissions, and shortcut fixes
- [Contributing](CONTRIBUTING.md): build, run, and test PixelKit
- [Architecture](docs/ARCHITECTURE.md): how capture, detection, and the shortcut service work
- [Packaging](docs/PACKAGING.md): package formats and the release process

## License

PixelKit is available under the [MIT license](LICENSE). It is an independent
project, not affiliated with or endorsed by Microsoft. [NOTICE](NOTICE) lists the
PowerToys and barcode decoder attribution.
