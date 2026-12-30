//! Finds Claude Code as a GUI app must: such an app's PATH lacks the folders a terminal adds
//! (`/opt/homebrew/bin`, `~/.local/bin`), so on Unix it asks the user's login shell first, then
//! tries this process's PATH and the places Claude Code's installers use. Each candidate must
//! answer `claude --version`.

use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use directories::BaseDirs;
use tokio::{
    process::{Child, Command},
    time,
};

use crate::{Error, Result, agents::parse_version, installer::CONFIG_DIR_VAR};

/// How long the login shell may take to answer.
pub const SHELL_TIMEOUT: Duration = Duration::from_secs(3);

/// How long `claude --version` may take.
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(windows)]
const EXECUTABLES: [&str; 2] = ["claude.exe", "claude.cmd"];
#[cfg(not(windows))]
const EXECUTABLES: [&str; 1] = ["claude"];

/// Claude Code as found on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeCode {
    /// The executable that answered.
    pub path: PathBuf,
    /// Its version, such as `2.1.345`.
    pub version: String,
}

/// Where to look for Claude Code, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finder {
    /// The user's login shell, asked first with `-l -c`; none on Windows.
    pub shell: Option<PathBuf>,
    /// The executables tried after the shell's answer.
    pub places: Vec<PathBuf>,
    /// How long the login shell may take.
    pub shell_timeout: Duration,
    /// How long `claude --version` may take.
    pub version_timeout: Duration,
}

impl Finder {
    /// The standard search: on Unix the login shell from `$SHELL`; then each folder on this
    /// process's PATH; then the native installer's `~/.local/bin`, the older local install in
    /// `~/.claude/local`, Homebrew's and npm's folders (on Windows `%USERPROFILE%\.local\bin`
    /// and npm's folder in `%APPDATA%`).
    ///
    /// # Errors
    /// Returns [`Error::NoHomeDir`] when the system gives no home folder.
    pub fn standard() -> Result<Self> {
        let dirs = BaseDirs::new().ok_or(Error::NoHomeDir)?;
        let mut places = Vec::new();
        for place in path_places(env::var_os("PATH"))
            .into_iter()
            .chain(known_places(&dirs))
        {
            if !places.contains(&place) {
                places.push(place);
            }
        }
        Ok(Self {
            shell: login_shell(),
            places,
            shell_timeout: SHELL_TIMEOUT,
            version_timeout: VERSION_TIMEOUT,
        })
    }

    /// The first candidate that runs and names its version, or `None`.
    pub async fn find(&self) -> Option<ClaudeCode> {
        let from_shell = self.ask_shell("command -v claude").await;
        if let Some(path) = &from_shell
            && let Some(found) = self.probe(path).await
        {
            return Some(found);
        }
        for place in &self.places {
            if from_shell.as_ref() == Some(place) {
                continue;
            }
            if let Some(found) = self.probe(place).await {
                return Some(found);
            }
        }
        None
    }

    /// `CLAUDE_CONFIG_DIR` from this process, else from the login shell, which a GUI app's
    /// environment lacks; `None` when neither sets it.
    pub async fn claude_config_dir(&self) -> Option<PathBuf> {
        match env::var_os(CONFIG_DIR_VAR).filter(|value| !value.is_empty()) {
            Some(value) => Some(PathBuf::from(value)),
            None => self.config_dir_from_shell().await,
        }
    }

    async fn config_dir_from_shell(&self) -> Option<PathBuf> {
        self.ask_shell(&format!("printf '%s\\n' \"${CONFIG_DIR_VAR}\""))
            .await
    }

    /// Runs `script` in the login shell and takes the last absolute path it prints, past
    /// whatever the shell's startup files print first.
    async fn ask_shell(&self, script: &str) -> Option<PathBuf> {
        let shell = self.shell.as_deref()?;
        let output = run(shell, &["-l", "-c", script], self.shell_timeout).await?;
        String::from_utf8_lossy(&output)
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| Path::new(line).is_absolute())
            .map(PathBuf::from)
    }

    async fn probe(&self, path: &Path) -> Option<ClaudeCode> {
        if !is_executable(path) {
            return None;
        }
        let output = run(path, &["--version"], self.version_timeout).await?;
        Some(ClaudeCode {
            path: path.to_path_buf(),
            version: parse_version(&output).ok()?,
        })
    }
}

/// How many times a program the system reports busy is started before giving up.
const BUSY_ATTEMPTS: u32 = 5;

/// The wait between those attempts.
const BUSY_WAIT: Duration = Duration::from_millis(20);

/// Runs `program` with nothing on stdin and returns its stdout when it exits 0 in time.
async fn run(program: &Path, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    let child = spawn(program, args).await?;
    let output = time::timeout(timeout, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    output.status.success().then_some(output.stdout)
}

/// Starts `program`, trying again while the system says the file is busy: on Linux a program
/// written a moment ago stays busy while a child that another thread just forked still holds
/// it open for writing (ETXTBSY).
async fn spawn(program: &Path, args: &[&str]) -> Option<Child> {
    let mut attempt = 1;
    loop {
        let started = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn();
        match started {
            Ok(child) => return Some(child),
            Err(error)
                if error.kind() == io::ErrorKind::ExecutableFileBusy && attempt < BUSY_ATTEMPTS =>
            {
                attempt += 1;
                time::sleep(BUSY_WAIT).await;
            }
            Err(_) => return None,
        }
    }
}

fn path_places(path: Option<OsString>) -> Vec<PathBuf> {
    path.map(|value| {
        env::split_paths(&value)
            .filter(|dir| dir.is_absolute())
            .flat_map(|dir| EXECUTABLES.map(|name| dir.join(name)))
            .collect()
    })
    .unwrap_or_default()
}

#[cfg(windows)]
fn known_places(dirs: &BaseDirs) -> Vec<PathBuf> {
    vec![
        dirs.home_dir()
            .join(".local")
            .join("bin")
            .join("claude.exe"),
        dirs.config_dir().join("npm").join("claude.cmd"),
    ]
}

#[cfg(not(windows))]
fn known_places(dirs: &BaseDirs) -> Vec<PathBuf> {
    let home = dirs.home_dir();
    let mut places = vec![
        home.join(".local").join("bin").join("claude"),
        home.join(".claude").join("local").join("claude"),
    ];
    if cfg!(target_os = "macos") {
        places.push(PathBuf::from("/opt/homebrew/bin/claude"));
    }
    places.push(PathBuf::from("/usr/local/bin/claude"));
    if !cfg!(target_os = "macos") {
        places.push(PathBuf::from("/usr/bin/claude"));
    }
    places
}

#[cfg(windows)]
fn login_shell() -> Option<PathBuf> {
    None
}

#[cfg(not(windows))]
fn login_shell() -> Option<PathBuf> {
    env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|shell| shell.is_absolute())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        fs::{self, Permissions},
        os::unix::fs::PermissionsExt,
    };

    use super::*;
    use crate::test_support::TempDir;

    fn script(dir: &TempDir, name: &str, body: &str) -> PathBuf {
        let path = dir.path().join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}")).expect("writes the script");
        fs::set_permissions(&path, Permissions::from_mode(0o755)).expect("makes it runnable");
        path
    }

    fn fake_claude(dir: &TempDir, name: &str) -> PathBuf {
        script(
            dir,
            name,
            "[ \"$1\" = --version ] && echo '9.9.9 (Claude Code)' && exit 0\nexit 1\n",
        )
    }

    fn finder(shell: Option<PathBuf>, places: Vec<PathBuf>) -> Finder {
        Finder {
            shell,
            places,
            shell_timeout: SHELL_TIMEOUT,
            version_timeout: VERSION_TIMEOUT,
        }
    }

    #[tokio::test]
    async fn test_find_asks_the_login_shell_first_past_its_noise() {
        let dir = TempDir::new();
        let claude = fake_claude(&dir, "claude");
        let other = fake_claude(&dir, "other-claude");
        let shell = script(
            &dir,
            "shell",
            &format!(
                "case \"$3\" in\n  *command*) echo 'Welcome back'; echo '{}' ;;\n  \
                 *) exit 1 ;;\nesac\n",
                claude.display()
            ),
        );

        let found = finder(Some(shell), vec![other]).find().await;

        assert_eq!(
            found,
            Some(ClaudeCode {
                path: claude,
                version: "9.9.9".to_owned()
            })
        );
    }

    #[tokio::test]
    async fn test_run_waits_for_a_program_still_open_for_writing() {
        let dir = TempDir::new();
        let program = fake_claude(&dir, "claude");
        let writer = fs::OpenOptions::new()
            .append(true)
            .open(&program)
            .expect("opens the program for writing");
        let release = tokio::spawn(async move {
            time::sleep(BUSY_WAIT).await;
            drop(writer);
        });

        let output = run(&program, &["--version"], VERSION_TIMEOUT).await;
        release.await.expect("lets go of the program");

        assert_eq!(
            output.map(|output| String::from_utf8_lossy(&output).trim().to_owned()),
            Some("9.9.9 (Claude Code)".to_owned())
        );
    }

    #[tokio::test]
    async fn test_find_falls_back_to_places_skipping_what_cannot_answer() {
        let dir = TempDir::new();
        let shell = script(&dir, "shell", "exit 1\n");
        let not_runnable = dir.path().join("plain-claude");
        fs::write(&not_runnable, "#!/bin/sh\necho '1.0.0'\n").expect("writes");
        let silent = script(&dir, "silent-claude", "echo 'error: unknown option'\n");
        let claude = fake_claude(&dir, "claude");
        let missing = dir.path().join("missing");

        let found = finder(
            Some(shell),
            vec![missing, not_runnable, silent, claude.clone()],
        )
        .find()
        .await;

        assert_eq!(found.map(|found| found.path), Some(claude));
    }

    #[tokio::test]
    async fn test_find_without_any_claude_gives_none() {
        let dir = TempDir::new();

        assert_eq!(
            finder(None, vec![dir.path().join("claude")]).find().await,
            None
        );
    }

    #[tokio::test]
    async fn test_config_dir_comes_from_the_login_shell() {
        let dir = TempDir::new();
        let shell = script(
            &dir,
            "shell",
            "case \"$3\" in\n  *printf*) echo 'noise'; echo '/Users/dev/claude-home' ;;\n  \
             *) exit 1 ;;\nesac\n",
        );
        let unset = script(&dir, "unset-shell", "echo ''\n");

        assert_eq!(
            finder(Some(shell), Vec::new())
                .config_dir_from_shell()
                .await,
            Some(PathBuf::from("/Users/dev/claude-home"))
        );
        assert_eq!(
            finder(Some(unset), Vec::new())
                .config_dir_from_shell()
                .await,
            None
        );
    }

    #[test]
    fn test_path_places_join_each_absolute_folder() {
        let path =
            env::join_paths(["/opt/homebrew/bin", "relative/bin", "/usr/bin"]).expect("joins");

        assert_eq!(
            path_places(Some(path)),
            [
                PathBuf::from("/opt/homebrew/bin/claude"),
                PathBuf::from("/usr/bin/claude")
            ]
        );
        assert!(path_places(None).is_empty());
    }
}
