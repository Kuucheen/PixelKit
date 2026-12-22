# Contributing

Report bugs and suggest features in the
[issue tracker](https://github.com/Kuucheen/PixelKit/issues). For bugs, include
your distribution, desktop, session type (X11 or Wayland), and the output of
`pixelkit --version`.

## Build and run

You need Rust 1.95 or newer, GCC, `make`, and the X11, Wayland, and OpenGL
runtime libraries. GTK and Qt development headers are not required.

```bash
cargo run
```

The `--image` option runs a tool on a PNG instead of your screen, with the same
UI and algorithms and no permission dialog:

```bash
cargo run -- color-picker --image test-screen.png
cargo run -- magnifier --image test-screen.png
cargo run -- zoom-draw --image test-screen.png
cargo run -- code-scanner --image test-screen.png
cargo run -- screen-ruler --image test-screen.png
```

To install your build for the current user, run `./scripts/install-user.sh`. For
a system-wide install:

```bash
cargo build --release --locked
sudo make install
```

## Before you open a pull request

CI runs these checks, among others:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

If you change capture, overlays, or shortcuts, try them on both X11 and Wayland,
ideally with several monitors and mixed scale factors.

## Where things are

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains the modules and design.
- [docs/PACKAGING.md](docs/PACKAGING.md) covers package formats and releases.
- [AGENTS.md](AGENTS.md) records platform quirks and invariants worth knowing
  before you change capture, portal, or overlay code.
