//! Launches PixelKit's tools as separate processes.

use std::{
    env, io,
    process::{Command, Stdio},
    thread,
};

/// Starts another PixelKit process without blocking the caller.
pub(crate) fn launch(args: &[&str]) -> io::Result<()> {
    let mut command = Command::new(env::current_exe()?);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    spawn_reaped(&mut command).map(drop)
}

/// Spawns a child and collects its exit status in the background. The daemon
/// and the settings window outlive the tools they start, so an uncollected
/// child would stay behind as a zombie process.
fn spawn_reaped(command: &mut Command) -> io::Result<u32> {
    let mut child = command.spawn()?;
    let id = child.id();
    // The tool is already running, so a failure here must not be reported as a
    // failed launch.
    if let Err(error) = thread::Builder::new()
        .name("pixelkit-reap-child".into())
        .spawn(move || child.wait())
    {
        eprintln!("PixelKit: cannot wait for a launched tool: {error}");
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::Path,
        time::{Duration, Instant},
    };

    #[test]
    fn finished_children_do_not_stay_behind_as_zombies() {
        let id = spawn_reaped(&mut Command::new("true")).unwrap();
        let entry = format!("/proc/{id}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while Path::new(&entry).exists() {
            assert!(Instant::now() < deadline, "child {id} was never reaped");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
