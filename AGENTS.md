# PixelKit agent guide

This file applies to the entire PixelKit repository. Read it before changing
code, packaging, desktop metadata, CI, or release configuration. The adjacent
`../PowerToys` tree is an MIT-licensed behavioral reference; its `AGENTS.md`
applies only inside that tree.

## Project intent and invariants

PixelKit is a lightweight, native Linux implementation of the PowerToys Color
Picker and Screen Ruler workflows. Preserve these properties:

- One Rust binary with short-lived picker/magnifier/scanner/ruler/editor
  processes and a small event-blocked shortcut daemon.
- No privileged helper, `/dev/input`, uinput, key logger, telemetry, or runtime
  network service.
- Direct X11 integration where the protocol permits it; compositor-controlled
  `xdg-desktop-portal` APIs on Wayland and in Flatpak.
- Full-resolution pixel sampling and rendering. Never trade correctness for a
  downscaled preview.
- Local, version-tolerant JSON settings/history in XDG directories.
- The stable publication/application ID is
  `io.github.Kuucheen.PixelKit`. Do not rename it after publication.

The code uses Rust edition 2024, MSRV 1.95, and eframe/egui 0.38 with the Glow
renderer. The upstream repository is `git@github.com:Kuucheen/PixelKit.git`.

## Source map

- `src/capture.rs`: PNG loading, direct X11 root capture, Wayland Screenshot
  portal capture, RGBA normalization, and DPI.
- `src/screenshot_access.rs`: the portal's stored screenshot permission; lookup
  and user-requested access.
- `src/cursor_guard.rs`: layer-shell surfaces that, by default, hide the pointer
  during silent Wayland captures.
- `src/code_detection.rs`: full-resolution luminance conversion, multi-format
  QR/barcode detection, de-duplication, and source-image result geometry.
- `src/color.rs`: color conversions, names, PowerToys-compatible format tokens.
- `src/measurement.rs`: inclusive measurement rectangles, physical units, and
  same-color edge scans.
- `src/config.rs`: XDG paths, defaults, atomic saves, and color history.
- `src/daemon.rs`: X11 hotkeys and Wayland GlobalShortcuts portal sessions.
- `src/process.rs`: launching tools as separate processes and reaping them.
- `src/ui/mod.rs`: shared egui style, wheel normalization, and lossless tiled
  capture textures.
- `src/ui/loupe.rs`: shared picker/magnifier grid, tooltip, and coordinate logic.
- `src/ui/picker.rs`: full-screen picker and offset color loupe.
- `src/ui/magnifier.rs`: standalone configurable magnifier overlay.
- `src/ui/zoom_draw.rs`: frozen zoom overlay with drawing tools; input and
  toolbar.
- `src/ui/zoom_camera.rs`: visible source rectangle, zoom animation, and
  source/screen mapping for Zoom & Draw.
- `src/ui/annotations.rs`: Zoom & Draw shapes in source pixels, their painting,
  and undo.
- `src/ui/scanner.rs`: async multi-code scanner, clickable result overlay,
  decoded-content details, safe link opening, and async recapture.
- `src/ui/ruler.rs`: full-screen ruler, measurements, and async recapture.
- `src/ui/editor.rs`: saved-color editor/history/export UI.
- `src/ui/hub.rs`: settings and launcher window.
- `README.md`: short landing page (what PixelKit is, install, first steps).
  Keep feature details, troubleshooting, and release steps out of it.
- `docs/USAGE.md`: user guide with controls, formats, commands, and settings.
- `docs/WAYLAND.md`: X11/Wayland differences, permissions, and shortcut help.
- `CONTRIBUTING.md`: building, running, and testing.
- `docs/ARCHITECTURE.md`: high-level design.
- `docs/PACKAGING.md`: release and repository submission guidance.

## Non-obvious implementation findings

### Capture and GPU rendering

- `CaptureFrame` always retains the original RGBA pixels. Sampling and
  measurements operate on this full-resolution buffer.
- Some systems report an egui/OpenGL maximum texture side of 2048 even when the
  desktop capture is larger (the Fedora/KDE reference system produced
  2240x1400 captures). Uploading one oversized texture panics.
- `TiledCaptureTexture` in `src/ui/mod.rs` splits captures into lossless GPU-safe
  regions and maps each tile back into the full image rectangle. Do not replace
  this with proportional downscaling: that visibly loses screen pixels and was
  a previously reported regression.
- Keep nearest-neighbor texture sampling. Pixel/source coordinate mapping must
  continue using the original capture dimensions.
- Direct X11 capture must honor the advertised visual channel masks and scanline
  padding; do not assume one fixed BGRX byte layout.

### Wayland portals and recapture

- Wayland deliberately forbids silent global capture and key grabs. Do not add
  compositor-specific bypasses. Screenshot permission/selection dialogs are
  expected behavior.
- Keep ashpd on its `async-io` feature, which selects zbus's own runtime.
  With zbus 5.18, `ashpd/tokio` made Cargo unify both runtime features; zbus
  then selected Tokio from AccessKit's non-Tokio worker and the release process
  aborted. ashpd 0.14 uses zbus 6 while AccessKit still uses zbus 5, so the two
  do not unify today, but they will again once AccessKit moves to zbus 6.
- Each screenshot request creates its own `ashpd::zbus::Connection::session()`
  and best-effort registers `APP_ID`. Do not use ashpd's process-global cached
  connection from a short-lived Tokio runtime: a later recapture can inherit a
  connection owned by a dead runtime and stop making progress.
- Never call `capture_screen()` synchronously from an egui `ui()` method.
  The old synchronous ruler refresh blocked the Wayland event loop and KDE
  terminated the app as unresponsive.
- Ruler **Recapture** uses a worker thread, waits briefly for one transparent
  overlay frame, polls through a channel, and has a 90-second recovery timeout.
  Preserve the transparent frame so PixelKit does not photograph itself.
- GNOME answers a non-interactive Screenshot request with a bare
  `ResponseError::Other` when the permission store has no grant (or a stored
  denial), and GNOME Shell also refuses the access dialog when PixelKit is
  not the focused app (every shortcut launch). `capture_portal` retries such
  refusals once with the interactive dialog. A user cancellation is never
  retried; xdg-desktop-portal-gnome reports Escape in the interactive dialog
  as `Other`, so a failed interactive request becomes `CaptureCancelled` and
  exits without an error window. The XWayland fallback runs only when the
  portal is unreachable, not when it answered. Rootless XWayland rejects
  root-window `GetImage` with `BadMatch`, so the portal error stays the primary
  message when the XWayland fallback also fails.
- The settings button **Allow screenshot access…** deletes PixelKit's own stored
  denial and then makes a silent request so the desktop shows its dialog. Do
  this only on an explicit click, never automatically, and never write a grant
  to the permission store. GNOME shows the dialog only for the focused app, so
  the request must come from the settings window. Both calls block and run on a
  worker thread.
- xdg-desktop-portal-gnome 50.0 crashes when the requesting process is killed
  while the interactive chooser is open. The next silent request then skips the
  permission check and shows a "Share this screenshot" dialog. Dismiss the
  chooser in automated tests instead of killing the tool.
- The Screenshot portal has no cursor option, and xdg-desktop-portal-kde
  hard-codes the pointer into silent captures. The cursor guard, on by default, covers
  every output with an invisible layer-shell surface that sets an empty cursor.
  It must never take keyboard focus, never run for interactive requests, and
  stay time-limited: it swallows clicks, and a silent request can still open a
  permission dialog.
- Wayland ruler content is a snapshot. Manual Recapture / `R` is intentional;
  continuous capture is limited to X11.
- Scanner detection runs off the egui thread. Scanner Recapture follows the
  ruler's transparent-frame and timeout pattern, then automatically scans the
  fresh full-resolution frame.

### Input and UI behavior

- eframe skips `App::ui` while a window is hidden or minimized and calls only
  `App::logic`. Work that must continue then (the editor's replacement check,
  settings autosave) belongs in `logic`, which must not paint.
- eframe's `clipboard` feature is optional since 0.37 and PixelKit disables
  default features. Keep it listed in `Cargo.toml`; without it native copies
  are silently dropped.
- Read modifiers for shortcuts from the key or button event
  (`key_press_modifiers`, `button_release_modifiers`), never from
  `input.modifiers`. The latter is the state after the frame's last event, so a
  quick `Ctrl+2` tap within one frame looked like a plain `2` about half the
  time with egui 0.38.
- Use the shared raw-event `wheel_steps()` helper for discrete behavior. Egui's
  smoothed scroll delta can turn one notched mouse-wheel event into many zoom or
  tolerance changes. Raw Line/Page or large Point events are one step; small
  touchpad Point events accumulate gradually.
- The picker loupe has no fixed minimum content width. Its box width is derived
  from the 13x13 grid, formatted value, and optional color name. The color
  swatch width is exactly the magnified grid width. Tooltip and pointer-centered
  picker styles must both use the shared loupe renderer.
- The picker and standalone magnifier must use the shared loupe renderer. The
  magnifier can keep its grid centered on the live pointer or use tooltip
  placement. Magnifier modes intentionally omit picker color details.
- Per-monitor overlay windows are used only when a full-desktop capture spans
  more than one monitor; one monitor uses the plain fullscreen window on any
  backend. Recapture never switches a running single-window (possibly native
  Wayland) tool to per-monitor windows (`OverlayPlan::recaptured`). Window
  placement targets are computed with each window's own `pixels_per_point`
  because egui reports and applies geometry in that window's scale.
- Monitor overlay windows start at half size, centered in their target
  monitor, and only then go fullscreen. Mutter keeps a non-fullscreen window
  inside a monitor's work area, so a monitor-sized window aimed at a monitor
  with a top bar was moved onto another monitor and never went fullscreen,
  leaving the first monitor uncovered and clicks there ignored. Do not mark
  these windows non-resizable: on X11 that pins min/max size hints and Mutter
  then refuses fullscreen.
- GNOME/Mutter keeps text clipboard contents after the owning process exits
  (verified on GNOME Shell 50.1), so pick-and-close copies survive there.
- The picker acts on a mouse button's release after a press inside the
  picker, not on egui's `button_clicked`, which ignores presses held longer
  than 0.8 s or moved more than 6 points. On GNOME 50.1 the old picker
  silently ignored a 1.5 s held click.
- Ruler and scanner recapture workers report a dismissed screenshot dialog as
  `Err(None)` (`capture::recapture_failure`), keeping the previous frame and
  results without a warning.
- Picker Escape/Backspace closes without picking. Escape also closes the color
  editor opened after a pick.
- Ruler mode icons are painter-drawn vectors. Do not replace them with Unicode
  glyphs; font coverage was unreliable.
- Egui's selected `Button` state defaults to a zero corner radius. Ruler mode
  buttons explicitly set their corner radius so selected controls stay rounded.
- The ruler tolerance toolbar order is `Tolerance`, numeric input, minus, plus.
  The numeric input must remain visible and directly typeable from 0 to 255.
- Zoom & Draw uses whole zoom factors only. Nearest-neighbor sampling at 1.5×
  gives neighboring source pixels different sizes and makes text look uneven.
- Zoom & Draw reads pointer events in order instead of using egui's per-frame
  state. The latter keeps one position per frame, which makes fast pen strokes
  angular and loses a tap that is pressed and released within one frame.
- A monitor overlay window keeps the last pointer position from its staging
  size until the mouse moves, because X11 sends no motion for a resize. On KWin
  the Zoom & Draw opening zoom landed on the wrong monitor that way. It now waits
  until every window covers its monitor and asks X11 for the desktop position.
- winit 0.30 reports a simulated X11 wheel click (`xdotool click 4`) twice, once
  for the press and once for the release. Real wheels arrive as axis motion and
  count once.
- The daemon registers the Zoom & Draw shortcut separately on X11 and only warns
  when that fails. It was added later than the other tools, so its default may
  be taken on an existing setup, and that must not disable the other shortcuts.
- GNOME 50.1 shows its shortcut dialog again when a portal bind request contains
  a new shortcut, and answers `Other` for the whole request when it is
  dismissed. The daemon then exited and systemd restarted it into the same
  dialog, which also took away the approved shortcuts. The daemon now binds the
  earlier shortcuts alone in a second session; GNOME grants those silently. Treat
  every tool added later the same way.
- With mixed monitor scales on GNOME the XWayland layout does not match the
  portal capture, so all tools show every monitor in one letterboxed window.
  Zoom & Draw skips its opening zoom there, because the pointer is no longer over
  the content it was pointing at.
- Measurement rectangles are inclusive. Edge scans compare every candidate to
  the starting pixel, not the previous pixel, so gradients cannot drift.
- Scanner results keep decoder coordinates in the original capture space.
  Clicking a numbered highlight shows the decoded value; only explicit
  HTTP(S) link actions use the desktop OpenURI portal.
- Scanner highlight color and opacity come from the version-tolerant scanner
  settings. Hover and selection use thickness/fill changes without replacing
  the configured color.

### Shortcut daemon

- The daemon must remain capture-free and GUI-free while idle. It only owns the
  shortcut registration/session and launches separate tool processes.
- Launch tools through `process::launch`. The daemon and settings window outlive
  their tools, and a plain `spawn()` left one zombie process per use.
- On Wayland, the portal/compositor owns the final key assignment. If actions
  are registered but unassigned, use `pixelkit configure-shortcuts`.
- The application ID changed once, before publication, from the placeholder
  namespace to `io.github.Kuucheen.PixelKit`. Users upgrading an older local RPM
  may need to restart `pixelkit.service` and configure portal shortcuts again.

## Required checks

Run checks proportionally to the change. Before a release or broad handoff, run
all of these from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo check --all-targets --locked
cargo build --release --locked
appstreamcli validate --no-net packaging/linux/io.github.Kuucheen.PixelKit.metainfo.xml
desktop-file-validate \
  packaging/linux/io.github.Kuucheen.PixelKit.desktop \
  packaging/linux/pixelkit-autostart.desktop
```

Add focused tests for pure coordinate, tiling, wheel, color, code-detection, or
measurement logic when changing those areas.

On Fedora, `cargo-fmt` and `cargo-clippy` may be separately packaged. In this
workspace, temporary extracted tools have existed under
`/tmp/pixelkit-rustfmt/usr/bin` and `/tmp/pixelkit-clippy/usr/bin`; prefer the
normal toolchain and treat those paths only as a local fallback.

For deterministic UI smoke tests, use the `--image` mode so no portal prompt is
needed:

```bash
cargo run -- color-picker --image /path/to/test.png
cargo run -- magnifier --image /path/to/test.png
cargo run -- zoom-draw --image /path/to/test.png
cargo run -- code-scanner --image /path/to/test.png
cargo run -- screen-ruler --image /path/to/test.png
```

When testing under Xvfb from a Wayland desktop, force winit onto X11; otherwise
the process may open on the real Wayland session despite `DISPLAY` being set:

```bash
env -u WAYLAND_DISPLAY DISPLAY=:96 XDG_SESSION_TYPE=x11 \
  WINIT_UNIX_BACKEND=x11 target/debug/pixelkit color-picker --image /path/to/test.png
```

Exercise at least one source wider than 2048 pixels when touching capture or
rendering, and visually check for tile seams, pixel softness, and source/screen
coordinate mismatch.

## Packaging conventions

- `./scripts/build-packages.sh` is the canonical local package entry point. It
  refreshes Flatpak Cargo hashes, validates version consistency, builds all
  locally available formats, and verifies `dist/SHA256SUMS`. Use explicit
  format arguments when one artifact is required.
- `make packages` is a shorthand; pass script arguments with `PACKAGE_ARGS`.
- `make dist` remains the low-level command that creates the deterministic
  `dist/pixelkit-VERSION-vendor.tar.xz` with all locked Cargo sources.
  RPM/SRPM builds use this archive offline.
- Keep the vendored archive's `.cargo/config.toml` explicit and nonempty.
  `cargo vendor --quiet` suppresses its suggested config output, which once
  produced an archive that passed locally from Cargo's warm cache but failed
  in clean COPR chroots at the first dependency. `make-dist.sh` deliberately
  verifies the archive inputs with an empty `CARGO_HOME` in offline mode.
- Relevant definitions are:
  - Fedora/RHEL: `packaging/rpm/pixelkit.spec`
  - openSUSE: `packaging/opensuse/pixelkit.spec`
  - Debian/Ubuntu: `debian/`
  - Arch/AUR: `packaging/arch/PKGBUILD`
  - Flatpak: `packaging/flatpak/io.github.Kuucheen.PixelKit.yml`
  - Snap: `snap/snapcraft.yaml`
  - Nix: `flake.nix`
  - AppImage: `packaging/appimage/build-appimage.sh`
- `./scripts/build-packages.sh --clean deb-source` creates the three standard
  Debian source artifacts (`.dsc`, `.orig.tar.xz`, and `.debian.tar.xz`) used
  by OBS. The current OBS project is `home:kuchen:PixelKit`; its Debian 13
  target must inherit `Debian:13/backports`, while Ubuntu 24.04 and 26.04 use the
  versioned `cargo-1.97` and `rustc-1.97` commands. Upload a built source
  bundle with `./scripts/publish-obs.sh --watch`; it replaces only the standard
  Debian source artifacts in the OBS package.
- For iterative changes within one upstream version, run
  `./scripts/build-packages.sh --bump "Short changelog summary"`. The helper
  increments the Fedora `Release`, prepends a Debian changelog revision, and
  increments Arch `pkgrel` together. Do not edit only one of them manually.
- For a new stable upstream version, run
  `./scripts/build-packages.sh --clean --set-version X.Y.Z`. This updates every
  embedded version, preserves release history, and resets Fedora, Debian, and
  Arch to package revision 1. It deliberately does not commit, tag, push, or
  publish. Never rename artifact files to simulate another version.
- Fedora runtime dependency names matter. Require `libwayland-client`, not the
  nonexistent generic `wayland` capability that caused the first RPM install
  failure.
- Prefer a conventional extracted-source `rpmbuild` for a final release.
  `rpmbuild --build-in-place` can leave an empty `debugsourcefiles.list`; if it
  is used for quick local iteration, disable the optional debug package or do
  not treat it as the canonical release build.
- The package script regenerates and verifies `dist/SHA256SUMS` for artifacts
  from that run. `dist/`, RPMs, and DEBs are intentionally ignored by Git.
- Installed desktop, icon, and AppStream filenames must match
  `io.github.Kuucheen.PixelKit`.
- The AppStream component ID uses the published capitalization, while its
  developer ID is lowercase `io.github.kuucheen` to satisfy validation.
- Do not add unregistered names such as `COSMIC` to `OnlyShowIn`; the autostart
  entry is intentionally desktop-neutral.

## GitHub and release state

- `main` tracks `origin/main` at `git@github.com:Kuucheen/PixelKit.git`.
- Tags `v0.1.0` and `v0.1.1` and their GitHub releases already exist. Do not
  move or overwrite a published tag casually.
- CI validates formatting, Clippy, tests, release build, AppStream, desktop
  files, generated Flatpak sources, and the staged install tree.
- The release workflow builds a portable archive, DEB, RPM, SRPM, debug RPMs,
  vendored source, and checksums. Build jobs only upload temporary workflow
  artifacts; one final job combines them, writes the complete checksum
  manifest, and publishes the GitHub release. Do not publish independently
  from each build job: that previously created duplicate names, stale Debian
  revisions, and an incomplete `SHA256SUMS`.
- As of 2026-07-13, `main` CI and the original `v0.1.1` release workflow were
  green.
- The GitHub repository is public. Distro and store submissions are possible,
  but still require the maintainer's own service accounts, credentials, and
  any ecosystem-specific review.

## Common traps to avoid

- Do not block an egui frame on portal I/O.
- Do not run QR/barcode detection synchronously in an egui frame.
- Do not downscale the captured backdrop to fit one GPU texture.
- Do not reuse a portal connection tied to a destroyed runtime.
- Do not use smoothed scroll deltas for discrete zoom/tolerance steps.
- Do not use font glyphs for required ruler icons.
- Do not change the published application ID or package URLs independently.
- Do not commit `target/`, `dist/`, vendored crates, RPM-generated `debug*.list`
  files, or `elfbins.list`.
- Preserve unrelated user changes in a dirty worktree and keep generated
  package output out of source commits.
