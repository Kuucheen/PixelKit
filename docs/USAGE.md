# User guide

Run `pixelkit` or open PixelKit from your app menu to get the main window. It
launches every tool and holds all settings.

- [Color picker](#color-picker)
- [Magnifier](#magnifier)
- [Zoom & Draw](#zoom--draw)
- [Color editor](#color-editor)
- [Code scanner](#code-scanner)
- [Screen ruler](#screen-ruler)
- [Shortcuts](#shortcuts)
- [Commands](#commands)
- [Settings and history files](#settings-and-history-files)

## Color picker

The picker covers your screen with a full-resolution capture, so you always
sample the original pixels. With several monitors, each one shows its own part
of the capture.

| Input | Action |
|---|---|
| Mouse wheel | Zoom |
| Arrow keys | Move one pixel, or ten with `Shift` |
| Left click, `Enter`, `Space` | Copy the color and open the editor |
| Middle click | Copy the color and close |
| Right click | Close without copying |
| `Escape`, `Backspace` | Close without copying |

You can change what each mouse button does in the Color Picker settings. `Enter`
and `Space` follow the left button.

Three display styles are available:

- **Zoom window** opens a fixed, enlarged area when you scroll, so you can point
  at individual pixels. Its maximum zoom is 8×, adjustable from 2× to 16×.
- **Tooltip** (default) shows a live 13×13 pixel loupe next to the pointer.
- **Centered on pointer** keeps the same loupe on the pointer.

The tooltip and centered styles have five zoom levels. Turn off **Use standard
range** to allow up to 255.

### Color formats

Sixteen formats are built in: HEX, RGB, HSL, HSV, CMYK, HSB, HSI, HWB, NCol,
CIE XYZ, CIE LAB, Oklab, Oklch, VEC4, Decimal, and HEX Int. The settings control
which one a pick copies and which ones the editor shows.

Every format is a template you can edit. Templates use the PowerToys tokens, such
as `%ReX`, `%Gr`, `%Hu`, `%Sl`, and `%Na`, including the CIE and Oklab parameters.

## Magnifier

The magnifier enlarges the area around the pointer without picking a color.
Scroll to zoom, move with the arrow keys, and press `Escape` or `Backspace` to
close.

It has the same three display styles as the picker, with its own settings for
starting zoom, maximum zoom, grid size, cursor, and shortcut. It also starts
in the tooltip style.

## Zoom & Draw

Zoom & Draw freezes the screen and zooms in around the pointer, so you can point
things out while presenting, teaching, or sharing your screen. Nothing is saved,
and the picture stays frozen until you close the overlay.

| Input | Action |
|---|---|
| Mouse wheel, `+`, `-` | Zoom from 1× to 16× |
| `1`, `2`, `3`, `4` | Move, pen, arrow, or rectangle |
| Drag | Move the view, or draw with the selected tool |
| Middle-button drag, arrow keys | Move the view with any tool |
| `0` | Show the whole screen |
| `Ctrl+Z` | Undo |
| `Delete` | Clear all drawings |
| `H` | Hide or show the controls |
| Right click | Go back to moving the view, then close |
| `Escape` | Cancel an unfinished shape, otherwise close |

Drawings stay attached to the content when you zoom or move. The toolbar has
seven colors. You can change the starting zoom, starting color, and line width in
the Zoom & Draw settings.

## Color editor

The editor opens after a pick, or run `pixelkit color-editor`. `Escape` closes it.

- Adjust a color with RGB and HSV controls, or type a three- or six-digit HEX
  value.
- Choose from four related color variations. Color names follow the PowerToys
  naming.
- Browse previously picked colors. The history skips duplicates and keeps 20
  colors unless you change the limit.
- Export the history to your Documents folder as JSON or text, grouped by color
  or by format.

## Code scanner

The scanner finds every code in the capture and puts a numbered highlight on
each one. Click a highlight to see the format and the full text, then copy it.

For HTTP and HTTPS results, **Open link** shows the destination first and then
hands it to your desktop. PixelKit never opens a link by itself.

| Input | Action |
|---|---|
| Left click on a highlight | Show the decoded content |
| `R` or **Recapture** | Take a new capture and scan it |
| Right click, `Escape`, `Backspace` | Close the details, then the scanner |

Supported formats: QR, Micro QR, rMQR, Data Matrix, Aztec, PDF417, MaxiCode,
Code 39, Code 93, Code 128, EAN, UPC, ITF, Codabar, GS1 DataBar, and Telepen.

You can change the highlight color and opacity in the scanner settings.

## Screen ruler

| Mode | Shortcut | Measures |
|---|---|---|
| Bounds | `Ctrl+1` | The rectangle you drag |
| Spacing | `Ctrl+2` | Horizontal and vertical distance to the nearest edges |
| Horizontal spacing | `Ctrl+3` | Horizontal distance only |
| Vertical spacing | `Ctrl+4` | Vertical distance only |

| Input | Action |
|---|---|
| Drag (Bounds) | Measure and copy |
| Left click (spacing modes) | Copy the measurement and close |
| `Shift` with either | Copy, keep the measurement on screen, and continue |
| Mouse wheel | Change the edge tolerance in steps of 15 |
| `R` or **Recapture** | Take a new capture |
| Right click | Cancel the drag, then clear kept measurements, then close. Spacing modes close right away |
| `Escape` | Close |

Copying includes every measurement you kept on screen. Touch input works too.

The spacing modes look for the first pixel whose color differs from the one under
the pointer. **Tolerance** sets how much difference to ignore, from 0 to 255. It
applies to the sum of the RGB differences, or to each channel separately if you
enable that in the settings.

Measurements can be in pixels, inches, centimetres, or millimetres. X11 provides
the physical display size. On Wayland, PixelKit uses the fallback DPI from the
ruler settings.

On X11, **Continuous capture** keeps measuring live content instead of a
snapshot.

## Shortcuts

| Tool | Default |
|---|---|
| Color picker | `Super+Shift+C` |
| Magnifier | `Super+Shift+Z` |
| Zoom & Draw | `Super+Shift+D` |
| Code scanner | `Super+Shift+Q` |
| Screen ruler | `Super+Shift+M` |

Shortcuts need a small background service. To enable it, open **Background
shortcuts** and click **Start automatically at login**, or run:

```bash
systemctl --user reenable pixelkit.service
systemctl --user restart pixelkit.service
```

`reenable` also removes start links left by older packages, which could launch
the service before the graphical session was ready.

You can edit the shortcuts on the same page. Restart the service afterwards. On
Wayland, your desktop assigns the final keys; see
[Shortcuts on Wayland](WAYLAND.md#shortcuts).

The service waits for key events and nothing else. It does not capture the screen
or load the tools until you use a shortcut.

## Commands

| Command | Opens |
|---|---|
| `pixelkit` | Main window and settings |
| `pixelkit color-picker` | Color picker |
| `pixelkit magnifier` | Magnifier |
| `pixelkit zoom-draw` | Zoom & Draw |
| `pixelkit color-editor` | Color editor |
| `pixelkit code-scanner` | Code scanner |
| `pixelkit screen-ruler` | Screen ruler |
| `pixelkit configure-shortcuts` | Your desktop's shortcut page (Wayland) |

Two commands print to the terminal: `pixelkit formats '#ff0000'` shows a color in
every format, and `pixelkit paths` shows where your files are. See
`man pixelkit` for the rest.

## Settings and history files

PixelKit stores both as readable JSON:

- `${XDG_CONFIG_HOME:-~/.config}/pixelkit/settings.json`
- `${XDG_DATA_HOME:-~/.local/share}/pixelkit/history.json`

If the settings file is invalid, PixelKit prints the error to the terminal and
uses the defaults. Your color history is not affected.
