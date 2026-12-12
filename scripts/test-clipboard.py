"""Check the clipboard helper on an isolated X11 or GNOME Wayland display.

Run with xvfb-run -a python3 scripts/test-clipboard.py target/release/pixelkit
or inside a disposable GNOME session with xclip and wl-paste installed.
This replaces the current selection on the test display.
"""

import os
import select
import subprocess
import sys


def main():
    value = "rgb(35, 120, 171) • #2378ab".encode()
    helper = subprocess.Popen(
        [sys.argv[1], "__serve-clipboard"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    try:
        helper.stdin.write(value)
        helper.stdin.close()
        if not select.select([helper.stdout], [], [], 5)[0] or helper.stdout.read(1) != b"1":
            raise RuntimeError("Clipboard helper failed to take ownership")
        readers = [["xclip", "-selection", "clipboard", "-out", "-target"]]
        if os.environ.get("WAYLAND_DISPLAY"):
            readers.append(["wl-paste", "--no-newline", "--type"])
        targets = (
            "UTF8_STRING",
            "text/plain",
            "text/plain;charset=utf-8",
            "text/plain;charset=UTF-8",
        )
        for reader in readers:
            for target in targets:
                actual = subprocess.check_output([*reader, target], timeout=5)
                if actual != value:
                    raise RuntimeError(f"{reader[0]} returned {actual!r} for {target}")
        subprocess.run(
            ["xclip", "-selection", "clipboard", "-in"],
            input=b"replacement",
            check=True,
            timeout=5,
            stderr=subprocess.DEVNULL,
        )
        if helper.wait(timeout=5) != 0:
            raise RuntimeError("Clipboard helper did not release ownership cleanly")
    finally:
        if helper.poll() is None:
            helper.kill()
            helper.wait()


if __name__ == "__main__":
    main()
