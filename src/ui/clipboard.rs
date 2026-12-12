use anyhow::{Result, ensure};
use eframe::egui;
use std::{
    env,
    io::{Read, Write},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};
use wl_clipboard_rs::copy::{self, MimeType, Options, Source};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{Event, xproto::*},
    wrapper::ConnectionExt as _,
};

/// Serve a copy independently of the window that made it. The parent can
/// close once the helper has acquired the selection. EOF without a ready
/// byte leaves the focused window responsible for the native copy.
pub fn serve_clipboard() -> Result<()> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    if text.is_empty() {
        return Ok(());
    }

    if env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut options = Options::new();
        options.foreground(true);
        // wl-clipboard-rs adds the lowercase spelling and plain text aliases.
        match options.prepare_copy(
            Source::Bytes(text.as_bytes().into()),
            MimeType::Specific("text/plain;charset=UTF-8".into()),
        ) {
            Ok(copy) => {
                signal_ready()?;
                copy.serve()?;
                return Ok(());
            }
            // Mutter has no data-control protocol. A Wayland-only sandbox
            // must rely on the already focused window's wl_data_device.
            Err(copy::Error::MissingProtocol { .. }) if env::var_os("DISPLAY").is_none() => {
                return Ok(());
            }
            Err(error) if env::var_os("DISPLAY").is_none() => return Err(error.into()),
            Err(_) => {}
        }
    }
    serve_x11(text.as_bytes())
}

fn signal_ready() -> Result<()> {
    std::io::stdout().write_all(b"1")?;
    std::io::stdout().flush()?;
    Ok(())
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        UTF8_STRING,
        PLAIN: b"text/plain",
        UTF8_LOWER: b"text/plain;charset=utf-8",
        UTF8_UPPER: b"text/plain;charset=UTF-8",
    }
}

/// arboard 3.6.1 advertises both charset aliases on X11 but only answers
/// UTF8_STRING. Mutter forwards the offered MIME types to Wayland clients,
/// so a client can request an advertised type and receive an empty paste.
/// Use the same list for advertising and serving every text target.
fn serve_x11(text: &[u8]) -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let owner = conn.generate_id()?;
    conn.create_window(
        0,
        owner,
        conn.setup().roots[screen].root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::default(),
    )?
    .check()?;
    conn.set_selection_owner(owner, atoms.CLIPBOARD, CURRENT_TIME)?
        .check()?;
    ensure!(
        conn.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner == owner,
        "could not acquire the X11 clipboard"
    );
    signal_ready()?;

    let targets = [
        atoms.TARGETS,
        atoms.UTF8_STRING,
        atoms.PLAIN,
        atoms.UTF8_LOWER,
        atoms.UTF8_UPPER,
    ];
    loop {
        let request = match conn.wait_for_event()? {
            Event::SelectionClear(_) => return Ok(()),
            Event::SelectionRequest(request) if request.selection == atoms.CLIPBOARD => request,
            _ => continue,
        };
        let mut property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        if request.target == atoms.TARGETS {
            conn.change_property32(
                PropMode::REPLACE,
                request.requestor,
                property,
                AtomEnum::ATOM,
                &targets,
            )?;
        } else if targets.contains(&request.target) {
            conn.change_property8(
                PropMode::REPLACE,
                request.requestor,
                property,
                request.target,
                text,
            )?;
        } else {
            property = NONE;
        }
        conn.send_event(
            false,
            request.requestor,
            EventMask::NO_EVENT,
            SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: request.time,
                requestor: request.requestor,
                selection: request.selection,
                target: request.target,
                property,
            },
        )?;
        conn.flush()?;
    }
}

pub(super) fn spawn_clipboard_helper(value: String, delay: Duration) -> mpsc::Receiver<()> {
    let (ready, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        if let Err(error) = run_helper(value, ready) {
            eprintln!("PixelKit: clipboard helper failed: {error:#}");
        }
    });
    receiver
}

fn run_helper(value: String, ready: mpsc::Sender<()>) -> Result<()> {
    let mut child = Command::new(env::current_exe()?)
        .arg("__serve-clipboard")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // Closing stdin completes the message. Reap the child even if it
    // terminates early or another application takes ownership immediately.
    let write = child.stdin.take().unwrap().write_all(value.as_bytes());
    let mut byte = [0];
    let read = child.stdout.take().unwrap().read(&mut byte);
    if matches!(read, Ok(1)) && byte == *b"1" {
        let _ = ready.send(());
    }
    drop(ready);
    let status = child.wait()?;
    write?;
    read?;
    ensure!(status.success(), "clipboard helper exited with {status}");
    Ok(())
}

pub(super) fn copy_text(ctx: &egui::Context, value: String) {
    ctx.copy_text(value.clone());
    // Give egui the current frame to send its native copy first.
    spawn_clipboard_helper(value, Duration::from_millis(30));
}
