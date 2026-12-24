# X11 and Wayland

PixelKit runs natively on both. On X11 it captures the screen and registers
shortcuts directly. Wayland does not let applications do either silently, so
PixelKit goes through your desktop's portals, and your desktop may ask you first.

- [Screenshot chooser keeps opening](#screenshot-chooser-keeps-opening)
- [Choosing what to capture](#choosing-what-to-capture)
- [Hiding the cursor](#hiding-the-cursor)
- [Shortcuts](#shortcuts)
- [Differences](#differences)

## Screenshot chooser keeps opening

Your desktop has not allowed PixelKit to take screenshots, or it remembers that
you denied them earlier.

1. Open PixelKit and go to any tool's settings.
2. Make sure **Always ask which screen or area to capture on Wayland** is off.
3. Click **Allow screenshot access…** below it and confirm your desktop's dialog.

Do this even if you only start tools by shortcut. GNOME never shows the dialog
for those.

If PixelKit runs in a sandbox such as Flatpak, it cannot clear an earlier denial
itself. Run this in a terminal, then click the button again:

```bash
flatpak permission-remove screenshot screenshot io.github.Kuucheen.PixelKit
```

## Choosing what to capture

By default, PixelKit asks for the full desktop. If the desktop refuses, PixelKit
retries once with the desktop's screenshot chooser. Cancelling the chooser closes
the tool.

To get the chooser every time, enable **Always ask which screen or area to
capture on Wayland** in a tool's settings. Confirm the capture there first. The
PixelKit tool then opens on top of it.

## Hiding the cursor

Some desktops, such as KDE Plasma, draw the mouse cursor into the screenshot.
PixelKit keeps it out by hiding the cursor for a moment while capturing. To
include the cursor, turn off **Hide the cursor in screenshots (all tools)** in
any tool's settings.

This needs a desktop with the layer-shell protocol, such as KDE Plasma. GNOME
does not have it, but leaves the cursor out by itself. The cursor can still
appear while a menu is open. With the screenshot chooser, use the chooser's own
cursor option instead. X11 captures never contain the cursor.

## Shortcuts

Your desktop decides which keys are used. If the shortcuts are registered but
have no keys, open your desktop's shortcut page for PixelKit:

```bash
pixelkit configure-shortcuts
```

When an update adds a tool, your desktop may ask about the shortcuts again. If
you dismiss that, the shortcuts you had keep working and the new one stays off.
Restart the service to be asked again:

```bash
systemctl --user restart pixelkit.service
```

If your desktop does not support the GlobalShortcuts portal, assign these
commands in its keyboard settings:

```text
pixelkit color-picker
pixelkit magnifier
pixelkit zoom-draw
pixelkit code-scanner
pixelkit screen-ruler
```

## Differences

| | X11 | Wayland and Flatpak |
|---|---|---|
| Screen capture | Direct and immediate | Screenshot portal, which may ask for permission or a target |
| Multiple monitors | Each monitor shows its own part of the capture | The same if the XWayland monitor layout matches the capture, otherwise one fullscreen window |
| Shortcuts | Registered by PixelKit | GlobalShortcuts portal, your desktop picks the keys |
| Ruler background | Can update continuously | A snapshot. Press `R` to capture again |
| Clipboard | Native X11 selection | Wayland clipboard, kept available after closing where the desktop supports it |
