//! Fork only (EternalMonitor4CSP): a copy built from a repository that has
//! `fork/scripts/update.ps1` updates by running that script, which brings in
//! upstream, checks and rebuilds the fork, and starts it again. Setup would
//! replace only the installed upstream copy, so the download page it opens
//! otherwise does nothing for this copy. Not intended for upstream.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

const SCRIPT: &str = "fork/scripts/update.ps1";

/// What Update now does for a copy with the script.
pub const HINT: &str =
    "Update now quits EternalMonitor, brings the update into the fork and rebuilds it, then opens it again.";

/// The update script of the repository `exe` was built in. A release build
/// sits in `<repo>/target/release/`, or one more folder down for a target
/// triple. Debug builds and tests (`target/debug/deps`) keep upstream's
/// behaviour, which upstream's GUI tests check.
pub fn script_for(exe: &Path) -> Option<PathBuf> {
    let release = exe
        .parent()
        .filter(|dir| dir.file_name().is_some_and(|name| name == "release"))?;
    release
        .ancestors()
        .skip(1)
        .take(3)
        .map(|dir| dir.join(SCRIPT))
        .find(|path| path.is_file())
}

/// [`script_for`] this exe, looked up once: the banner asks every frame.
pub fn script() -> Option<&'static Path> {
    static SCRIPT_PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    SCRIPT_PATH
        .get_or_init(|| script_for(&std::env::current_exe().ok()?))
        .as_deref()
}

/// Windows PowerShell 7's arguments: wait for this copy to quit, bring in
/// upstream's tag for `version` (a release is tagged before upstream's main
/// has it), and start the fork again. With `-AfterHostExits` the script
/// waits for Enter before its window closes, so a step that stops says why.
pub fn arguments(script: &Path, version: Option<&str>) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]
        .map(OsString::from)
        .to_vec();
    arguments.push(script.as_os_str().to_owned());
    arguments.extend(["-AfterHostExits", "-RestartHost"].map(OsString::from));
    // Only a plain version names a tag: the manifest comes from the network.
    if let Some(version) =
        version.filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
    {
        arguments.push("-Ref".into());
        arguments.push(format!("v{version}").into());
    }
    arguments
}

/// Starts the script for Update now, if this copy has one. True if it runs
/// and waits for this copy to quit.
pub fn try_start(version: Option<&str>) -> bool {
    let Some(script) = script() else {
        return false;
    };
    match start(script, version) {
        Ok(()) => {
            tracing::info!(
                ?version,
                "Update now clicked; the fork's update script runs once this copy quits"
            );
            true
        }
        Err(error) => {
            tracing::warn!(%error, "Could not start the fork's update script; opening the download page");
            false
        }
    }
}

/// Starts the script in its own console window, which outlives this copy.
#[cfg(windows)]
fn start(script: &Path, version: Option<&str>) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let mut command = std::process::Command::new("pwsh");
    command
        .args(arguments(script, version))
        .creation_flags(CREATE_NEW_CONSOLE);
    if let Some(repo) = script.ancestors().nth(3) {
        command.current_dir(repo);
    }
    command.spawn().map(drop)
}

#[cfg(not(windows))]
fn start(_: &Path, _: Option<&str>) -> std::io::Result<()> {
    Err(std::io::Error::other("the fork updates only on Windows"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cargo_build_finds_its_repository_s_script_and_others_do_not() {
        let repo = std::env::temp_dir().join(format!("fork-update-{}", std::process::id()));
        let scripts = repo.join("fork/scripts");
        std::fs::create_dir_all(&scripts).unwrap();
        std::fs::write(scripts.join("update.ps1"), "").unwrap();
        let release = repo.join("target/release/eternal-host.exe");
        let triple = repo.join("target/x86_64-pc-windows-msvc/release/eternal-host.exe");
        assert_eq!(script_for(&release), Some(scripts.join("update.ps1")));
        assert_eq!(script_for(&triple), Some(scripts.join("update.ps1")));
        let installed = Path::new(r"C:\Program Files\EternalMonitor\EternalMonitor-host.exe");
        assert_eq!(script_for(installed), None);
        let test = repo.join("target/debug/deps/eternal_host-0123.exe");
        assert_eq!(script_for(&test), None);
        std::fs::remove_dir_all(&repo).unwrap();
    }

    #[test]
    fn the_script_brings_in_the_offered_release_tag_and_restarts_the_host() {
        let script = Path::new(r"D:\repo\fork\scripts\update.ps1");
        let words = |version| {
            arguments(script, version)
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect::<Vec<_>>()
        };
        let offered = words(Some("0.3.8"));
        assert!(offered.ends_with(&[
            r"D:\repo\fork\scripts\update.ps1".into(),
            "-AfterHostExits".into(),
            "-RestartHost".into(),
            "-Ref".into(),
            "v0.3.8".into(),
        ]));
        // Anything but a plain version leaves the script on upstream's main.
        for odd in [None, Some(""), Some("0.3.8; rm"), Some("v0.3.8")] {
            assert!(!words(odd).contains(&"-Ref".to_string()), "{odd:?}");
        }
    }
}
