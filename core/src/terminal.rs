//! Bringing a chat's terminal forward: the app its Claude Code runs in and, in Terminal and
//! iTerm2, the chat's own window and tab. macOS only for now; Windows and Linux follow with their
//! platform milestones.

#[cfg(not(target_os = "macos"))]
use crate::Error;
use crate::Result;

/// How far a chat's terminal came forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Forwarded {
    /// The terminal came forward with the chat's own window and tab selected.
    Tab,
    /// The app the chat runs in came forward; its front window may be another one.
    App,
}

/// Brings forward the app that runs the process `pid`, a chat's Claude Code, with the chat's tab
/// selected where the terminal allows it.
///
/// # Errors
/// Returns [`crate::Error::TerminalNotFound`] when no app runs the process, such as a chat over
/// SSH or inside tmux, or the app would not come forward.
#[cfg(target_os = "macos")]
pub async fn bring_forward(pid: u32) -> Result<Forwarded> {
    macos::bring_forward(pid).await
}

/// Brings forward the app that runs the process `pid`.
///
/// # Errors
/// Returns [`Error::TerminalUnavailable`]: this system cannot do it yet.
#[cfg(not(target_os = "macos"))]
pub async fn bring_forward(pid: u32) -> Result<Forwarded> {
    let _ = pid;
    Err(Error::TerminalUnavailable)
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        ffi::OsString,
        fs, mem,
        os::unix::{ffi::OsStringExt, fs::MetadataExt},
        path::{Path, PathBuf},
        process::Stdio,
        time::Duration,
    };

    use tokio::{process::Command, time};

    use super::Forwarded;
    use crate::{Error, Result};

    /// More ancestors than any terminal puts between itself and a chat.
    const MAX_ANCESTORS: usize = 64;
    /// Long enough for the Automation question macOS asks the first time.
    const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);
    const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
    const FOUND: &str = "found";
    /// The device number of a process without a controlling terminal (`NODEV`).
    const NO_TTY: u32 = u32::MAX;

    const TERMINAL_SCRIPT: &[&str] = &[
        "on run argv",
        "set wanted to item 1 of argv",
        "tell application id \"com.apple.Terminal\"",
        "repeat with w in windows",
        "repeat with t in tabs of w",
        "if tty of t is wanted then",
        "set selected of t to true",
        "set index of w to 1",
        "activate",
        "return \"found\"",
        "end if",
        "end repeat",
        "end repeat",
        "end tell",
        "return \"missing\"",
        "end run",
    ];

    const ITERM_SCRIPT: &[&str] = &[
        "on run argv",
        "set wanted to item 1 of argv",
        "tell application id \"com.googlecode.iterm2\"",
        "repeat with w in windows",
        "repeat with t in tabs of w",
        "repeat with s in sessions of t",
        "if tty of s is wanted then",
        "select w",
        "tell t to select",
        "tell s to select",
        "activate",
        "return \"found\"",
        "end if",
        "end repeat",
        "end repeat",
        "end repeat",
        "end tell",
        "return \"missing\"",
        "end run",
    ];

    /// The app a process runs in, and the process's terminal device.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Host {
        pub(super) bundle: PathBuf,
        pub(super) tty: Option<PathBuf>,
    }

    pub(super) async fn bring_forward(pid: u32) -> Result<Forwarded> {
        let host = find_host(pid).ok_or(Error::TerminalNotFound)?;
        if let (Some(script), Some(tty)) = (tab_script(&host.bundle), &host.tty)
            && select_tab(script, tty).await
        {
            return Ok(Forwarded::Tab);
        }
        if open_app(&host.bundle).await {
            Ok(Forwarded::App)
        } else {
            Err(Error::TerminalNotFound)
        }
    }

    /// The first ancestor of `pid`, itself included, whose executable sits inside an app bundle,
    /// with the terminal device of the outermost process below it that has one and can be read:
    /// the shell in the terminal's tab, since a relayed chat runs on the relay's own pty.
    pub(super) fn find_host(pid: u32) -> Option<Host> {
        let mut device = None;
        let mut current = pid;
        for _ in 0..MAX_ANCESTORS {
            if let Some(bundle) = process_path(current).and_then(|path| app_bundle(&path)) {
                let tty = device.and_then(tty_path);
                return Some(Host { bundle, tty });
            }
            if let Some(info) = pid_info::<libc::proc_bsdinfo>(current, libc::PROC_PIDTBSDINFO)
                && info.e_tdev != NO_TTY
            {
                device = Some(info.e_tdev);
            }
            let parent = parent_pid(current)?;
            if parent <= 1 || parent == current {
                return None;
            }
            current = parent;
        }
        None
    }

    /// The outermost `.app` folder in an executable's path, so a helper app inside another app
    /// (Visual Studio Code's terminal host) counts as the app around it.
    pub(super) fn app_bundle(executable: &Path) -> Option<PathBuf> {
        let mut bundle = PathBuf::new();
        for part in executable.components() {
            bundle.push(part);
            let is_app = part
                .as_os_str()
                .to_str()
                .is_some_and(|name| name.ends_with(".app"));
            if is_app {
                return Some(bundle);
            }
        }
        None
    }

    /// The script that selects a chat's tab in this app, for the terminals that have one.
    pub(super) fn tab_script(bundle: &Path) -> Option<&'static [&'static str]> {
        match bundle.file_name()?.to_str()? {
            "Terminal.app" => Some(TERMINAL_SCRIPT),
            "iTerm.app" => Some(ITERM_SCRIPT),
            _ => None,
        }
    }

    fn process_path(pid: u32) -> Option<PathBuf> {
        let pid = libc::c_int::try_from(pid).ok()?;
        let len = usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?;
        let mut buf = vec![0_u8; len];
        let capacity = u32::try_from(len).ok()?;
        // SAFETY: `buf` is writable for `capacity` bytes, and proc_pidpath writes at most that.
        let written = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), capacity) };
        let written = usize::try_from(written).ok().filter(|count| *count > 0)?;
        buf.truncate(written);
        Some(PathBuf::from(OsString::from_vec(buf)))
    }

    /// One `proc_pidinfo` flavor's record for a process. The full BSD record is given only for
    /// the user's own processes; the short one for any, such as the root-owned `login` between
    /// iTerm2 or Terminal and the shell.
    fn pid_info<T>(pid: u32, flavor: libc::c_int) -> Option<T> {
        let pid = libc::c_int::try_from(pid).ok()?;
        let size = libc::c_int::try_from(mem::size_of::<T>()).ok()?;
        // SAFETY: callers pass the libc record of `flavor`, plain data for which all zero bytes
        // are a valid value.
        let mut info: T = unsafe { mem::zeroed() };
        // SAFETY: `info` is writable for `size` bytes, the size this flavor fills.
        let written = unsafe { libc::proc_pidinfo(pid, flavor, 0, (&raw mut info).cast(), size) };
        (written == size).then_some(info)
    }

    fn parent_pid(pid: u32) -> Option<u32> {
        pid_info::<libc::proc_bsdshortinfo>(pid, libc::PROC_PIDT_SHORTBSDINFO)
            .map(|info| info.pbsi_ppid)
    }

    /// The `/dev/ttys*` device with this device number.
    fn tty_path(device: u32) -> Option<PathBuf> {
        fs::read_dir("/dev")
            .ok()?
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("ttys"))
            .find(|entry| {
                entry
                    .metadata()
                    .is_ok_and(|metadata| u32::try_from(metadata.rdev()).ok() == Some(device))
            })
            .map(|entry| entry.path())
    }

    async fn select_tab(script: &[&str], tty: &Path) -> bool {
        let mut command = Command::new("osascript");
        for line in script {
            command.arg("-e").arg(line);
        }
        command
            .arg(tty)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let Ok(child) = command.spawn() else {
            return false;
        };
        match time::timeout(SCRIPT_TIMEOUT, child.wait_with_output()).await {
            Ok(Ok(output)) => {
                output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == FOUND
            }
            _ => false,
        }
    }

    async fn open_app(bundle: &Path) -> bool {
        let child = Command::new("open")
            .arg("-a")
            .arg(bundle)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn();
        let Ok(mut child) = child else {
            return false;
        };
        matches!(
            time::timeout(OPEN_TIMEOUT, child.wait()).await,
            Ok(Ok(status)) if status.success()
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn test_app_bundle_is_the_outermost_app_folder() {
            let terminal =
                Path::new("/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal");
            let helper = Path::new(
                "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin)",
            );

            assert_eq!(
                app_bundle(terminal),
                Some(PathBuf::from("/System/Applications/Utilities/Terminal.app"))
            );
            assert_eq!(
                app_bundle(helper),
                Some(PathBuf::from("/Applications/Visual Studio Code.app"))
            );
            assert_eq!(app_bundle(Path::new("/bin/zsh")), None);
        }

        #[test]
        fn test_tab_script_only_for_terminal_and_iterm() {
            assert_eq!(
                tab_script(Path::new("/System/Applications/Utilities/Terminal.app")),
                Some(TERMINAL_SCRIPT)
            );
            assert_eq!(
                tab_script(Path::new("/Applications/iTerm.app")),
                Some(ITERM_SCRIPT)
            );
            assert_eq!(tab_script(Path::new("/Applications/Ghostty.app")), None);
        }

        #[test]
        fn test_parent_pid_reads_this_process_parent() {
            let parent = parent_pid(std::process::id()).expect("reads this process");

            // SAFETY: getppid takes no arguments and cannot fail.
            let expected = unsafe { libc::getppid() };
            assert_eq!(i64::from(parent), i64::from(expected));
            assert!(process_path(std::process::id()).is_some());
        }

        #[test]
        fn test_parent_pid_and_path_read_a_root_process() {
            let full = pid_info::<libc::proc_bsdinfo>(1, libc::PROC_PIDTBSDINFO);

            assert!(
                full.is_none(),
                "the full record is refused for root's processes"
            );
            assert_eq!(parent_pid(1), Some(0), "launchd is root's, like login");
            assert_eq!(process_path(1), Some(PathBuf::from("/sbin/launchd")));
        }
    }
}
