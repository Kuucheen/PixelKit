//! The desktop's remembered decision about silent Wayland screenshots.
//!
//! xdg-desktop-portal stores one answer per application. After a denial it
//! refuses every silent capture without asking again, and without an answer
//! GNOME only asks while PixelKit is the focused application. Both make the
//! tools fall back to the screenshot chooser on every launch.
//!
//! PixelKit may forget its own denial when the user asks for that, but it
//! never writes a grant: only the desktop's permission dialog can do so.

use crate::{
    APP_ID,
    capture::{file_uri_to_path, request_portal_screenshot},
};
use anyhow::{Context, Result, bail};
use ashpd::zbus::{Connection, OwnedVariant, fdo};
use std::collections::HashMap;

const STORE_NAME: &str = "org.freedesktop.impl.portal.PermissionStore";
const STORE_PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";
/// The portal uses the same name for the table and the entry inside it.
const SCREENSHOT: &str = "screenshot";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenshotAccess {
    Allowed,
    Denied,
    /// The desktop has not recorded an answer, or is set to ask every time.
    Undecided,
    /// The permission store is unavailable, for example inside a sandbox.
    Unknown,
}

/// Reads the stored decision. This blocks on D-Bus, so never call it from an
/// egui frame.
pub fn query() -> ScreenshotAccess {
    runtime()
        .and_then(|runtime| runtime.block_on(async { lookup(&Connection::session().await?).await }))
        .unwrap_or(ScreenshotAccess::Unknown)
}

/// Asks the desktop for silent screenshot access, forgetting PixelKit's own
/// earlier denial first. Only call this for an explicit user request, while a
/// PixelKit window has focus. It blocks until the dialog is answered.
pub fn request() -> Result<ScreenshotAccess> {
    runtime()?.block_on(async {
        let connection = Connection::session().await?;
        if matches!(lookup(&connection).await, Ok(ScreenshotAccess::Denied)) {
            connection
                .call_method(
                    Some(STORE_NAME),
                    STORE_PATH,
                    Some(STORE_NAME),
                    "DeletePermission",
                    &(SCREENSHOT, SCREENSHOT, APP_ID),
                )
                .await
                .context("could not clear the earlier denial")?;
        }
        // The portal has no separate permission request. A silent capture is
        // what makes it show the dialog.
        match request_portal_screenshot(false).await {
            Ok(uri) => {
                // Nobody asked for this picture, so do not leave it behind.
                if let Ok(path) = file_uri_to_path(&uri) {
                    let _ = std::fs::remove_file(path);
                }
                // Some desktops confirm a single capture without saving a
                // decision, so report what was stored when that is readable.
                Ok(lookup(&connection)
                    .await
                    .unwrap_or(ScreenshotAccess::Allowed))
            }
            Err(ashpd::Error::Response(_)) => match lookup(&connection).await {
                Ok(ScreenshotAccess::Denied) => Ok(ScreenshotAccess::Denied),
                _ => bail!("the desktop refused without saving a decision"),
            },
            Err(error) => Err(error.into()),
        }
    })
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

async fn lookup(connection: &Connection) -> Result<ScreenshotAccess> {
    let reply = connection
        .call_method(
            Some(STORE_NAME),
            STORE_PATH,
            Some(STORE_NAME),
            "Lookup",
            &(SCREENSHOT, SCREENSHOT),
        )
        .await;
    let reply = match reply {
        Ok(reply) => reply,
        // No application has a stored screenshot decision yet.
        Err(ashpd::zbus::Error::MethodError(name, _, _))
            if name.as_str() == "org.freedesktop.portal.Error.NotFound" =>
        {
            return Ok(ScreenshotAccess::Undecided);
        }
        Err(error) => return Err(fdo::Error::from(error).into()),
    };
    let (permissions, _data): (HashMap<String, Vec<String>>, OwnedVariant) =
        reply.body().deserialize()?;
    Ok(decision(permissions.get(APP_ID)))
}

fn decision(permissions: Option<&Vec<String>>) -> ScreenshotAccess {
    match permissions.map(Vec::as_slice) {
        Some([value]) if value == "yes" => ScreenshotAccess::Allowed,
        Some([value]) if value == "no" => ScreenshotAccess::Denied,
        _ => ScreenshotAccess::Undecided,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_portal_permissions_map_to_decisions() {
        let stored = |value: &str| decision(Some(&vec![value.to_owned()]));
        assert_eq!(stored("yes"), ScreenshotAccess::Allowed);
        assert_eq!(stored("no"), ScreenshotAccess::Denied);
        assert_eq!(stored("ask"), ScreenshotAccess::Undecided);
        assert_eq!(decision(Some(&Vec::new())), ScreenshotAccess::Undecided);
        assert_eq!(decision(None), ScreenshotAccess::Undecided);
    }
}
