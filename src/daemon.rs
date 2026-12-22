use crate::{APP_ID, capture::is_wayland_session, config::Settings};
use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use std::{
    env, fs,
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    process::{Command, Stdio},
};

const PICKER_ID: &str = "color-picker";
const MAGNIFIER_ID: &str = "magnifier";
const ZOOM_DRAW_ID: &str = "zoom-draw";
const RULER_ID: &str = "screen-ruler";
const SCANNER_ID: &str = "code-scanner";

type PortalShortcut = (String, String, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShortcutBackend {
    Wayland,
    X11,
}

pub fn run() -> Result<()> {
    let _lock = DaemonLock::acquire()?;
    let settings = Settings::load_or_default();
    match shortcut_backend(is_wayland_session(), env::var_os("DISPLAY").is_some()) {
        Some(ShortcutBackend::Wayland) => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            runtime.block_on(run_portal(settings))
        }
        Some(ShortcutBackend::X11) => run_x11(settings),
        None => Err(anyhow!(
            "graphical session environment is not available yet; retry after login"
        )),
    }
}

fn shortcut_backend(wayland_session: bool, x11_display: bool) -> Option<ShortcutBackend> {
    if wayland_session {
        Some(ShortcutBackend::Wayland)
    } else if x11_display {
        Some(ShortcutBackend::X11)
    } else {
        None
    }
}

pub fn configure_shortcuts() -> Result<()> {
    if !is_wayland_session() {
        return Err(anyhow!(
            "desktop-managed shortcut configuration is only needed on Wayland"
        ));
    }
    let settings = Settings::load_or_default();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(configure_portal_shortcuts(settings))
}

fn run_x11(settings: Settings) -> Result<()> {
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
    let picker: HotKey = settings
        .picker
        .shortcut
        .parse()
        .context("invalid Color Picker shortcut")?;
    let ruler: HotKey = settings
        .ruler
        .shortcut
        .parse()
        .context("invalid Screen Ruler shortcut")?;
    let magnifier: HotKey = settings
        .magnifier
        .shortcut
        .parse()
        .context("invalid Magnifier shortcut")?;
    let scanner: HotKey = settings
        .scanner
        .shortcut
        .parse()
        .context("invalid QR & Barcode Scanner shortcut")?;
    if !shortcut_ids_are_unique(&[picker.id(), magnifier.id(), ruler.id(), scanner.id()]) {
        return Err(anyhow!(
            "Color Picker, Magnifier, QR & Barcode Scanner, and Screen Ruler shortcuts must all differ"
        ));
    }
    let manager =
        GlobalHotKeyManager::new().context("failed to initialize X11 global shortcuts")?;
    manager
        .register_all(&[picker, magnifier, scanner, ruler])
        .context("failed to register an X11 shortcut; another application may already own it")?;
    eprintln!(
        "PixelKit daemon: X11 shortcuts registered ({}, {}, {}, and {})",
        settings.picker.shortcut,
        settings.magnifier.shortcut,
        settings.scanner.shortcut,
        settings.ruler.shortcut
    );
    // Zoom & Draw came later than the other tools. Its default shortcut may be
    // taken on an existing setup, which must not disable the other shortcuts.
    let mut zoom_draw_id = None;
    let problem = match settings.zoom_draw.shortcut.parse::<HotKey>() {
        Ok(hotkey)
            if [picker.id(), magnifier.id(), ruler.id(), scanner.id()].contains(&hotkey.id()) =>
        {
            Some("it already opens another PixelKit tool".to_owned())
        }
        Ok(hotkey) => match manager.register(hotkey) {
            Ok(()) => {
                zoom_draw_id = Some(hotkey.id());
                None
            }
            Err(error) => Some(error.to_string()),
        },
        Err(error) => Some(error.to_string()),
    };
    if let Some(problem) = problem {
        eprintln!(
            "PixelKit daemon: Zoom & Draw has no shortcut, cannot use \"{}\": {problem}",
            settings.zoom_draw.shortcut
        );
    }
    while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
        if event.state == HotKeyState::Pressed {
            if event.id == picker.id() {
                spawn_action(PICKER_ID);
            } else if event.id == magnifier.id() {
                spawn_action(MAGNIFIER_ID);
            } else if Some(event.id) == zoom_draw_id {
                spawn_action(ZOOM_DRAW_ID);
            } else if event.id == scanner.id() {
                spawn_action(SCANNER_ID);
            } else if event.id == ruler.id() {
                spawn_action(RULER_ID);
            }
        }
    }
    Ok(())
}

async fn run_portal(settings: Settings) -> Result<()> {
    let (portal, _session, shortcuts) = bind_portal_shortcuts(&settings).await?;
    eprintln!("PixelKit daemon: portal shortcut actions registered");
    log_portal_shortcuts(&shortcuts);
    if shortcuts.iter().any(|(_, _, trigger)| trigger.is_empty()) {
        eprintln!(
            "PixelKit daemon: one or more shortcuts are unassigned; run `pixelkit configure-shortcuts`"
        );
    }
    let mut activated = portal.receive_activated().await?;
    while let Some(event) = activated.next().await {
        match event.shortcut_id() {
            PICKER_ID => spawn_action(PICKER_ID),
            MAGNIFIER_ID => spawn_action(MAGNIFIER_ID),
            ZOOM_DRAW_ID => spawn_action(ZOOM_DRAW_ID),
            SCANNER_ID => spawn_action(SCANNER_ID),
            RULER_ID => spawn_action(RULER_ID),
            _ => {}
        }
    }
    Ok(())
}

async fn configure_portal_shortcuts(settings: Settings) -> Result<()> {
    use ashpd::desktop::global_shortcuts::ConfigureShortcutsOptions;

    let (portal, session, shortcuts) = bind_portal_shortcuts(&settings).await?;
    if shortcuts.iter().all(|(_, _, trigger)| !trigger.is_empty()) {
        eprintln!("PixelKit: all portal shortcuts are already assigned");
        log_portal_shortcuts(&shortcuts);
        return Ok(());
    }
    if portal.version() < 2 {
        return Err(anyhow!(
            "this desktop portal cannot open its shortcut configuration; assign PixelKit shortcuts in the desktop's keyboard settings"
        ));
    }
    portal
        .configure_shortcuts(&session, None, ConfigureShortcutsOptions::default())
        .await
        .context("failed to open the desktop shortcut configuration")?;
    eprintln!("PixelKit: opened the desktop shortcut configuration");
    Ok(())
}

type BoundPortalShortcuts = (
    ashpd::desktop::global_shortcuts::GlobalShortcuts,
    ashpd::desktop::Session<ashpd::desktop::global_shortcuts::GlobalShortcuts>,
    Vec<PortalShortcut>,
);

async fn bind_portal_shortcuts(settings: &Settings) -> Result<BoundPortalShortcuts> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};

    let app_id = APP_ID
        .parse()
        .context("PixelKit has an invalid application ID")?;
    ashpd::register_host_app(app_id)
        .await
        .context("failed to register PixelKit's native portal application ID")?;
    let portal = GlobalShortcuts::new()
        .await
        .context("the desktop does not provide the GlobalShortcuts portal")?;
    let picker_trigger = portal_trigger(&settings.picker.shortcut)?;
    let magnifier_trigger = portal_trigger(&settings.magnifier.shortcut)?;
    // As on X11, a bad value here must not disable the other shortcuts.
    let zoom_draw_trigger = portal_trigger(&settings.zoom_draw.shortcut)
        .inspect_err(|error| eprintln!("PixelKit: Zoom & Draw has no suggested shortcut: {error}"))
        .ok();
    let scanner_trigger = portal_trigger(&settings.scanner.shortcut)?;
    let ruler_trigger = portal_trigger(&settings.ruler.shortcut)?;
    let mut shortcuts = vec![
        NewShortcut::new(PICKER_ID, "Open PixelKit Color Picker")
            .preferred_trigger(Some(picker_trigger.as_str())),
        NewShortcut::new(MAGNIFIER_ID, "Open PixelKit Magnifier")
            .preferred_trigger(Some(magnifier_trigger.as_str())),
        NewShortcut::new(SCANNER_ID, "Open PixelKit QR & Barcode Scanner")
            .preferred_trigger(Some(scanner_trigger.as_str())),
        NewShortcut::new(RULER_ID, "Open PixelKit Screen Ruler")
            .preferred_trigger(Some(ruler_trigger.as_str())),
    ];
    let established = shortcuts.clone();
    shortcuts.push(
        NewShortcut::new(ZOOM_DRAW_ID, "Open PixelKit Zoom & Draw")
            .preferred_trigger(zoom_draw_trigger.as_deref()),
    );

    let (session, shortcuts) = match request_portal_shortcuts(&portal, &shortcuts).await {
        // Zoom & Draw was added later, so desktops ask again after the update.
        // Dismissing that must not take away the shortcuts approved before.
        Err(error) if is_portal_refusal(&error) => {
            eprintln!(
                "PixelKit: Zoom & Draw has no shortcut because the desktop's request was dismissed"
            );
            request_portal_shortcuts(&portal, &established).await?
        }
        result => result?,
    };
    Ok((portal, session, shortcuts))
}

async fn request_portal_shortcuts(
    portal: &ashpd::desktop::global_shortcuts::GlobalShortcuts,
    shortcuts: &[ashpd::desktop::global_shortcuts::NewShortcut],
) -> Result<(
    ashpd::desktop::Session<ashpd::desktop::global_shortcuts::GlobalShortcuts>,
    Vec<PortalShortcut>,
)> {
    use ashpd::desktop::{CreateSessionOptions, global_shortcuts::BindShortcutsOptions};

    // A session accepts only one bind request.
    let session = portal
        .create_session(CreateSessionOptions::default())
        .await?;
    let response = portal
        .bind_shortcuts(&session, shortcuts, None, BindShortcutsOptions::default())
        .await?
        .response()?;
    if response.shortcuts().is_empty() {
        return Err(anyhow!(
            "the desktop did not grant any PixelKit global shortcut"
        ));
    }
    let shortcuts = response
        .shortcuts()
        .iter()
        .map(|shortcut| {
            (
                shortcut.id().to_owned(),
                shortcut.description().to_owned(),
                shortcut.trigger_description().to_owned(),
            )
        })
        .collect();
    Ok((session, shortcuts))
}

/// Whether the portal answered that the user or the desktop said no. GNOME
/// reports a dismissed shortcut dialog as `Other`.
fn is_portal_refusal(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<ashpd::Error>(),
        Some(ashpd::Error::Response(_))
    )
}

fn shortcut_ids_are_unique(ids: &[u32]) -> bool {
    ids.iter()
        .enumerate()
        .all(|(index, id)| !ids[index + 1..].contains(id))
}

fn log_portal_shortcuts(shortcuts: &[PortalShortcut]) {
    for (_, description, trigger) in shortcuts {
        let trigger = if trigger.is_empty() {
            "unassigned"
        } else {
            trigger
        };
        eprintln!("  {description}: {trigger}");
    }
}

/// Converts user-friendly/global-hotkey notation to the freedesktop Shortcuts
/// specification (`CTRL+SHIFT+c`, `LOGO+SHIFT+m`, ...).
fn portal_trigger(shortcut: &str) -> Result<String> {
    let tokens: Vec<&str> = shortcut
        .split('+')
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return Err(anyhow!("shortcut is empty"));
    }
    let mut output = Vec::with_capacity(tokens.len());
    for (index, token) in tokens.iter().enumerate() {
        let upper = token.to_ascii_uppercase();
        let value = if index + 1 == tokens.len() {
            match upper.as_str() {
                "ENTER" => "Return".to_owned(),
                "SPACE" => "space".to_owned(),
                "ESC" | "ESCAPE" => "Escape".to_owned(),
                value if value.len() == 1 => value.to_ascii_lowercase(),
                value if value.starts_with("KEY") && value.len() == 4 => {
                    value[3..].to_ascii_lowercase()
                }
                value if value.starts_with("DIGIT") && value.len() == 6 => value[5..].to_owned(),
                _ => (*token).to_owned(),
            }
        } else {
            match upper.as_str() {
                "CTRL" | "CONTROL" => "CTRL".to_owned(),
                "ALT" | "OPTION" => "ALT".to_owned(),
                "SHIFT" => "SHIFT".to_owned(),
                "SUPER" | "META" | "LOGO" | "WIN" => "LOGO".to_owned(),
                _ => return Err(anyhow!("unsupported shortcut modifier: {token}")),
            }
        };
        output.push(value);
    }
    Ok(output.join("+"))
}

fn spawn_action(action: &str) {
    let executable = match env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("PixelKit daemon: cannot locate executable: {error}");
            return;
        }
    };
    if let Err(error) = Command::new(executable)
        .arg(action)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
    {
        eprintln!("PixelKit daemon: failed to launch {action}: {error}");
    }
}

struct DaemonLock {
    path: PathBuf,
    _listener: UnixListener,
}

impl DaemonLock {
    fn acquire() -> Result<Self> {
        let runtime = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                env::temp_dir().join(format!("pixelkit-{}", unsafe { libc_getuid() }))
            });
        fs::create_dir_all(&runtime)?;
        let path = runtime.join("pixelkit-daemon.sock");
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                if UnixStream::connect(&path).is_ok() {
                    return Err(anyhow!("PixelKit daemon is already running"));
                }
                fs::remove_file(&path).context("failed to remove stale daemon socket")?;
                UnixListener::bind(&path)?
            }
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            path,
            _listener: listener,
        })
    }
}

// Avoid an additional libc crate for one fallback-only numeric identifier.
unsafe extern "C" {
    fn getuid() -> u32;
}
unsafe fn libc_getuid() -> u32 {
    unsafe { getuid() }
}

impl Drop for DaemonLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_follow_xdg_trigger_syntax() {
        assert_eq!(portal_trigger("Super+Shift+C").unwrap(), "LOGO+SHIFT+c");
        assert_eq!(
            portal_trigger("Ctrl + Alt + Enter").unwrap(),
            "CTRL+ALT+Return"
        );
        assert!(portal_trigger("Hyper+C").is_err());
    }

    #[test]
    fn every_tool_requires_a_distinct_shortcut() {
        assert!(shortcut_ids_are_unique(&[1, 2, 3, 4]));
        assert!(!shortcut_ids_are_unique(&[1, 2, 1, 4]));
    }

    #[test]
    fn only_a_portal_answer_counts_as_a_refusal() {
        use ashpd::desktop::ResponseError;

        for answer in [ResponseError::Cancelled, ResponseError::Other] {
            let error = anyhow::Error::from(ashpd::Error::Response(answer));
            assert!(is_portal_refusal(&error));
        }
        assert!(!is_portal_refusal(&anyhow!("the portal is unreachable")));
    }

    #[test]
    fn portal_application_id_is_valid() {
        assert!(APP_ID.parse::<ashpd::AppID>().is_ok());
    }

    #[test]
    fn daemon_waits_for_a_graphical_session_environment() {
        assert_eq!(shortcut_backend(false, false), None);
        assert_eq!(shortcut_backend(false, true), Some(ShortcutBackend::X11));
        assert_eq!(shortcut_backend(true, true), Some(ShortcutBackend::Wayland));
    }

    #[test]
    fn packaged_daemon_starts_with_the_graphical_session() {
        let unit = include_str!("../packaging/linux/pixelkit.service");
        assert!(
            unit.lines()
                .any(|line| line == "WantedBy=graphical-session.target")
        );
        assert!(!unit.lines().any(|line| line == "WantedBy=default.target"));
        assert!(unit.lines().any(|line| line == "Restart=on-failure"));
    }
}
