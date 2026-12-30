//! The hook installer: works out the exact change to Claude Code's user settings that connects
//! CodeHUD (one handler on each hook event it listens to) or disconnects it, shows it as a line
//! diff, and makes it with a copy saved first. Undo gives back the file byte for byte when
//! nothing else changed it since; otherwise it takes out only CodeHUD's handlers.

mod diff;
mod edit;
mod json;
mod policy;
mod store;

use std::{
    env, fmt, fs, io,
    path::{MAIN_SEPARATOR, Path, PathBuf},
};

use directories::BaseDirs;
use serde_json::{Map, Value};

pub use self::diff::{DiffLine, Hunk, LineKind};
use self::{
    edit::{Connection, Settings},
    store::Store,
};
use crate::{Error, Result, config::config_dir};

/// The hook events CodeHUD registers, in the order it writes them.
pub const HOOK_EVENTS: [&str; 9] = [
    "SessionStart",
    "SessionEnd",
    "UserPromptSubmit",
    "Notification",
    "Stop",
    "Interrupt",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
];

/// Seconds Claude Code waits for CodeHUD's answer to a PermissionRequest; `codehud-hook` gives
/// up 10 s before.
pub const PERMISSION_TIMEOUT_SECS: u32 = 600;

/// Seconds Claude Code gives the hook for every other event; it waits at most 2 s for the app.
pub const EVENT_TIMEOUT_SECS: u32 = 10;

const SETTINGS_FILE: &str = "settings.json";
const CLAUDE_DIR: &str = ".claude";
/// The variable that moves Claude Code's home-folder files, the user settings among them.
pub(crate) const CONFIG_DIR_VAR: &str = "CLAUDE_CONFIG_DIR";
const MANAGED_FILE: &str = "managed-settings.json";
const MANAGED_DROP_IN: &str = "managed-settings.d";
/// The preferences domain that carries Claude Code's managed settings on macOS.
const POLICY_DOMAIN: &str = "com.anthropic.claudecode";
const MANAGED_HOOKS_ONLY: &str = "allowManagedHooksOnly";
const DISABLE_ALL_HOOKS: &str = "disableAllHooks";
/// How Claude Code combines its admin sources: `first-wins` by default, or `merge`.
const SOURCES_BEHAVIOR: &str = "managedSourcesBehavior";
const BACKUP_DIR: &str = "claude-settings";
const HOOK_BINARY: &str = "codehud-hook";

/// Where managed settings live, from Claude Code's managed settings documentation.
#[cfg(target_os = "macos")]
const MANAGED_DIR: &str = "/Library/Application Support/ClaudeCode";
#[cfg(windows)]
const MANAGED_DIR: &str = r"C:\Program Files\ClaudeCode";
#[cfg(all(unix, not(target_os = "macos")))]
const MANAGED_DIR: &str = "/etc/claude-code";

fn timeout_for(event: &str) -> u32 {
    if event == "PermissionRequest" {
        PERMISSION_TIMEOUT_SECS
    } else {
        EVENT_TIMEOUT_SECS
    }
}

/// Why CodeHUD cannot change the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Malformed {
    /// The file is not valid JSON; the place serde_json stopped, counted from 1.
    InvalidJson {
        /// The line.
        line: usize,
        /// The column.
        column: usize,
    },
    /// A part CodeHUD would change is not laid out as Claude Code reads it.
    UnexpectedShape {
        /// Its JSON path, such as `hooks.Stop[0]`; empty for the whole file.
        key: String,
    },
}

impl fmt::Display for Malformed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson { line, column } => {
                write!(
                    formatter,
                    "it is not valid JSON at line {line}, column {column}"
                )
            }
            Self::UnexpectedShape { key } if key.is_empty() => {
                formatter.write_str("its top level is not a JSON object")
            }
            Self::UnexpectedShape { key } => {
                write!(
                    formatter,
                    "`{key}` is not laid out the way Claude Code reads it"
                )
            }
        }
    }
}

/// Where a setting that blocks the hooks comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PolicySource {
    /// A settings file: the user's, or a managed settings file.
    File(PathBuf),
    /// The system's own policy: on macOS, the `com.anthropic.claudecode` managed preferences a
    /// configuration profile delivers.
    System,
}

impl fmt::Display for PolicySource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(formatter, "{}", path.display()),
            Self::System => write!(formatter, "the {POLICY_DOMAIN} policy"),
        }
    }
}

/// Why Claude Code would not run CodeHUD's hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Block {
    /// A managed setting sets `allowManagedHooksOnly`.
    ManagedHooksOnly {
        /// Where it comes from.
        source: PolicySource,
    },
    /// `disableAllHooks` is on.
    HooksTurnedOff {
        /// Where it comes from.
        source: PolicySource,
        /// Whether it is a managed setting, which only an admin can change.
        managed: bool,
    },
}

impl fmt::Display for Block {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ManagedHooksOnly { source } => {
                write!(formatter, "{source} lets only managed hooks run")
            }
            Self::HooksTurnedOff { source, .. } => {
                write!(formatter, "{source} turns hooks off with disableAllHooks")
            }
        }
    }
}

/// How Claude Code's settings stand with CodeHUD.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum State {
    /// No CodeHUD handler in the settings, or no settings file.
    NotConnected,
    /// Exactly the handlers this CodeHUD writes.
    Connected,
    /// CodeHUD handlers that differ from this CodeHUD's: an older version, or a moved app.
    Outdated,
    /// Claude Code would not run CodeHUD's hooks.
    Blocked(Block),
    /// The settings file cannot be read as Claude Code's settings.
    Malformed(Malformed),
}

/// What a change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChangeKind {
    /// Adds CodeHUD's handlers.
    Connect,
    /// Replaces CodeHUD handlers that differ from this CodeHUD's.
    Update,
    /// Takes CodeHUD's handlers out.
    Disconnect,
}

/// A change to the settings file, worked out but not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    kind: ChangeKind,
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
    hunks: Vec<Hunk>,
}

impl Change {
    fn new(
        kind: ChangeKind,
        path: PathBuf,
        before: Option<Vec<u8>>,
        after: Option<Vec<u8>>,
    ) -> Self {
        let text = |bytes: &Option<Vec<u8>>| {
            bytes
                .as_deref()
                .map(String::from_utf8_lossy)
                .unwrap_or_default()
                .into_owned()
        };
        let hunks = diff::hunks(&text(&before), &text(&after));
        Self {
            kind,
            path,
            before,
            after,
            hunks,
        }
    }

    /// What the change does.
    pub fn kind(&self) -> ChangeKind {
        self.kind
    }

    /// The settings file it changes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The exact change as a line diff, for Setup and Settings to show.
    pub fn hunks(&self) -> &[Hunk] {
        &self.hunks
    }

    /// Whether the settings file does not exist yet and the change creates it.
    pub fn creates_file(&self) -> bool {
        self.before.is_none()
    }

    /// The file's bytes after the change; `None` when the change takes the file away, as undo
    /// does for a file CodeHUD created.
    pub fn after(&self) -> Option<&[u8]> {
        self.after.as_deref()
    }
}

/// What connecting or disconnecting would do.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Plan {
    /// The settings are already as asked.
    NothingToChange,
    /// The change to show and make.
    Change(Change),
}

/// The files the installer reads and writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPaths {
    /// Claude Code's user settings file.
    pub settings: PathBuf,
    /// The system folder for managed settings: `managed-settings.json` and the
    /// `managed-settings.d` folder.
    pub managed_dir: PathBuf,
    /// CodeHUD's folder for copies of the settings file.
    pub backups: PathBuf,
}

impl InstallPaths {
    /// The standard places on this system: the user settings in `claude_config_dir`, else in
    /// `$CLAUDE_CONFIG_DIR`, else in `~/.claude` (`%USERPROFILE%\.claude` on Windows); the
    /// system's managed settings folder; copies in `claude-settings` in CodeHUD's config folder.
    /// A GUI app may lack the shell's `CLAUDE_CONFIG_DIR`, so the caller can pass the value
    /// [`crate::Finder::claude_config_dir`] reads from the login shell.
    ///
    /// # Errors
    /// Returns [`Error::NoHomeDir`] when the system gives no home folder.
    pub fn standard(claude_config_dir: Option<PathBuf>) -> Result<Self> {
        let from_env = env::var_os(CONFIG_DIR_VAR)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let claude_dir = match claude_config_dir.or(from_env) {
            Some(dir) => dir,
            None => home_dir()?.join(CLAUDE_DIR),
        };
        Ok(Self {
            settings: claude_dir.join(SETTINGS_FILE),
            managed_dir: PathBuf::from(MANAGED_DIR),
            backups: config_dir()?.join(BACKUP_DIR),
        })
    }
}

/// Reads the policy keys the system delivers outside the files, or `None` when it delivers none.
type SystemPolicy = fn() -> Option<Map<String, Value>>;

/// Works out and makes the change that connects CodeHUD's hook binary at one path.
#[derive(Debug, Clone)]
pub struct Installer {
    paths: InstallPaths,
    hook: PathBuf,
    system_policy: SystemPolicy,
}

impl Installer {
    /// An installer for the hook binary at `hook`, an absolute path the settings will run.
    pub fn new(paths: InstallPaths, hook: impl Into<PathBuf>) -> Self {
        Self {
            paths,
            hook: hook.into(),
            system_policy: policy::system_policy,
        }
    }

    /// The files it reads and writes.
    pub fn paths(&self) -> &InstallPaths {
        &self.paths
    }

    /// How the settings stand with CodeHUD now.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when the settings file exists but cannot be read, and
    /// [`Error::HookPath`] when the hook path cannot go into the settings.
    pub fn state(&self) -> Result<State> {
        if let Some(block) = self.managed_block() {
            return Ok(State::Blocked(block));
        }
        let hook = self.hook()?;
        let Some(bytes) = read_optional(&self.paths.settings)? else {
            return Ok(State::NotConnected);
        };
        let settings = match decode(&bytes).and_then(|text| {
            if text.trim().is_empty() {
                Ok(None)
            } else {
                Settings::read(text).map(Some)
            }
        }) {
            Ok(Some(settings)) => settings,
            Ok(None) => return Ok(State::NotConnected),
            Err(problem) => return Ok(State::Malformed(problem)),
        };
        if settings.disables_all_hooks() {
            return Ok(State::Blocked(self.user_block()));
        }
        Ok(match settings.connection(hook) {
            Connection::Absent => State::NotConnected,
            Connection::Current => State::Connected,
            Connection::Outdated => State::Outdated,
        })
    }

    /// The change that connects CodeHUD: its handler first on each event it registers, any
    /// other CodeHUD handler taken out, nothing else touched. A missing or empty settings file
    /// gets one holding only CodeHUD's handlers.
    ///
    /// # Errors
    /// Returns [`Error::HooksBlocked`] when Claude Code would not run the hooks,
    /// [`Error::SettingsMalformed`] when the file cannot be read as settings, [`Error::Io`] when
    /// it cannot be read, and [`Error::HookPath`] when the hook path cannot go into it.
    pub fn plan_connect(&self) -> Result<Plan> {
        if let Some(block) = self.managed_block() {
            return Err(Error::HooksBlocked { block });
        }
        let hook = self.hook()?;
        let before = read_optional(&self.paths.settings)?;
        let text = before
            .as_deref()
            .map(decode)
            .transpose()
            .map_err(|problem| self.malformed(problem))?;
        let (kind, after) = match text.filter(|text| !text.trim().is_empty()) {
            None => (ChangeKind::Connect, edit::fresh(hook)?),
            Some(text) => {
                let settings = Settings::read(text).map_err(|problem| self.malformed(problem))?;
                if settings.disables_all_hooks() {
                    return Err(Error::HooksBlocked {
                        block: self.user_block(),
                    });
                }
                let kind = match settings.connection(hook) {
                    Connection::Current => return Ok(Plan::NothingToChange),
                    Connection::Absent => ChangeKind::Connect,
                    Connection::Outdated => ChangeKind::Update,
                };
                let after = match settings.without_codehud() {
                    None => settings.with_codehud(hook)?,
                    Some(cleaned) => Settings::read(&cleaned)
                        .map_err(|problem| self.malformed(problem))?
                        .with_codehud(hook)?,
                };
                (kind, after)
            }
        };
        Ok(Plan::Change(Change::new(
            kind,
            self.paths.settings.clone(),
            before,
            Some(after.into_bytes()),
        )))
    }

    /// The change that disconnects CodeHUD. When the file is exactly as CodeHUD's last changes
    /// left it, it goes back to the copy saved before them, byte for byte (or away, if CodeHUD
    /// created it); otherwise only CodeHUD's handlers come out.
    ///
    /// # Errors
    /// Returns [`Error::SettingsMalformed`] when the file cannot be read as settings, and
    /// [`Error::Io`] when it or a saved copy cannot be read.
    pub fn plan_disconnect(&self) -> Result<Plan> {
        let Some(before) = read_optional(&self.paths.settings)? else {
            return Ok(Plan::NothingToChange);
        };
        let text = decode(&before).map_err(|problem| self.malformed(problem))?;
        if text.trim().is_empty() {
            return Ok(Plan::NothingToChange);
        }
        let settings = Settings::read(text).map_err(|problem| self.malformed(problem))?;
        let Some(removed) = settings.without_codehud() else {
            return Ok(Plan::NothingToChange);
        };
        let after = match self.restorable(&before)? {
            Some(restored) => restored,
            None => Some(removed.into_bytes()),
        };
        Ok(Plan::Change(Change::new(
            ChangeKind::Disconnect,
            self.paths.settings.clone(),
            Some(before),
            after,
        )))
    }

    /// Makes `change`: checks the file is still as it was when the change was worked out,
    /// saves copies of both sides, then writes through a temporary file renamed over the
    /// original. Copies of all but the newest five changes are removed afterwards.
    ///
    /// # Errors
    /// Returns [`Error::SettingsChanged`] when the file changed since, and nothing is written;
    /// [`Error::BackupMismatch`] when the copy reads back differently; and [`Error::Io`] when a
    /// read or write fails.
    pub fn apply(&self, change: &Change) -> Result<()> {
        let current = read_optional(&change.path)?;
        if current != change.before {
            return Err(Error::SettingsChanged {
                path: change.path.clone(),
            });
        }
        let store = Store::new(&self.paths.backups);
        let stamp = store.save(change.before.as_deref(), change.after.as_deref())?;
        match &change.after {
            Some(bytes) => store::write_atomic(&change.path, bytes)?,
            None => store.take(&stamp, &change.path)?,
        }
        store.prune()?;
        Ok(())
    }

    fn hook(&self) -> Result<&str> {
        let reason = if !self.hook.is_absolute() {
            "is not absolute"
        } else if let Some(hook) = self.hook.to_str() {
            return Ok(hook);
        } else {
            "is not valid UTF-8"
        };
        Err(Error::HookPath {
            path: self.hook.clone(),
            reason,
        })
    }

    fn malformed(&self, problem: Malformed) -> Error {
        Error::SettingsMalformed {
            path: self.paths.settings.clone(),
            problem,
        }
    }

    fn user_block(&self) -> Block {
        Block::HooksTurnedOff {
            source: PolicySource::File(self.paths.settings.clone()),
            managed: false,
        }
    }

    /// What the admin's sources say about hooks, ranked as Claude Code ranks them: the system's
    /// policy above the managed settings files. By default the highest source that sets any of
    /// the keys read decides alone; with `managedSourcesBehavior` set to `merge` in any source,
    /// a block in any source counts. Server-managed settings, ranked above both, are not
    /// readable here.
    fn managed_block(&self) -> Option<Block> {
        let system = (self.system_policy)()
            .filter(|policy| !policy.is_empty())
            .map(|policy| policy::hooks(&policy, &PolicySource::System));
        let files = self.file_policy();
        let merge = [system.as_ref(), Some(&files)]
            .into_iter()
            .flatten()
            .any(|policy| policy.merge);
        match system {
            Some(system) if merge => system.block().or_else(|| files.block()),
            Some(system) => system.block(),
            None => files.block(),
        }
    }

    /// What the managed settings files say about hooks: `managed-settings.json`, then each
    /// `managed-settings.d/*.json` in name order, later files winning. A file that cannot be
    /// read or is not a JSON object is skipped.
    fn file_policy(&self) -> policy::Hooks {
        let mut sources = vec![self.paths.managed_dir.join(MANAGED_FILE)];
        if let Ok(entries) = fs::read_dir(self.paths.managed_dir.join(MANAGED_DROP_IN)) {
            let mut drop_ins: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "json")
                        && path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| !name.starts_with('.'))
                })
                .collect();
            drop_ins.sort();
            sources.extend(drop_ins);
        }
        let mut hooks = policy::Hooks::default();
        for path in sources {
            let Ok(Value::Object(settings)) = fs::read(&path)
                .map_err(serde_json::Error::io)
                .and_then(|bytes| serde_json::from_slice(&bytes))
            else {
                continue;
            };
            hooks.overlay(&settings, &PolicySource::File(path));
        }
        hooks
    }

    /// The bytes to put back for an undo: walks the saved changes from the newest while each
    /// one's result is the file as it stands, to the first copy with no CodeHUD handler in it.
    /// `Some(None)` means the file did not exist before; `None` means there is no such chain.
    fn restorable(&self, current: &[u8]) -> Result<Option<Option<Vec<u8>>>> {
        let mut target = current.to_vec();
        for saved in Store::new(&self.paths.backups).saved()? {
            if saved.after.as_deref() != Some(target.as_slice()) {
                return Ok(None);
            }
            match saved.before {
                None => return Ok(Some(None)),
                Some(before) if !has_codehud(&before) => return Ok(Some(Some(before))),
                Some(before) => target = before,
            }
        }
        Ok(None)
    }
}

/// The hook binary beside this program's own executable, as the packaged app ships it.
///
/// # Errors
/// Returns [`Error::Io`] when the executable's path is unknown.
pub fn default_hook_path() -> Result<PathBuf> {
    let executable = env::current_exe()?;
    let dir = executable
        .parent()
        .ok_or_else(|| io::Error::other("the executable has no folder"))?;
    Ok(dir.join(format!("{HOOK_BINARY}{}", env::consts::EXE_SUFFIX)))
}

/// `path` with the home folder written as `~`, as the change preview box labels the file.
pub fn display_path(path: &Path) -> String {
    let home = BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    shorten(path, home.as_deref())
}

fn shorten(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if !rest.as_os_str().is_empty() => {
            format!("~{MAIN_SEPARATOR}{}", rest.display())
        }
        _ => path.display().to_string(),
    }
}

fn home_dir() -> Result<PathBuf> {
    BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .ok_or(Error::NoHomeDir)
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The file as text; a byte sequence that is not UTF-8 is not valid JSON either.
fn decode(bytes: &[u8]) -> std::result::Result<&str, Malformed> {
    std::str::from_utf8(bytes).map_err(|error| {
        let valid = &bytes[..error.valid_up_to()];
        let line_start = valid
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |index| index + 1);
        Malformed::InvalidJson {
            line: valid.iter().filter(|byte| **byte == b'\n').count() + 1,
            column: valid.len() - line_start + 1,
        }
    })
}

fn has_codehud(bytes: &[u8]) -> bool {
    decode(bytes)
        .ok()
        .and_then(|text| Settings::read(text).ok())
        .is_some_and(|settings| settings.without_codehud().is_some())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::TempDir;

    #[cfg(windows)]
    const HOOK: &str = r"C:\Program Files\CodeHUD\codehud-hook.exe";
    #[cfg(not(windows))]
    const HOOK: &str = "/Applications/CodeHUD.app/Contents/MacOS/codehud-hook";
    #[cfg(windows)]
    const MOVED_HOOK: &str = r"D:\Apps\CodeHUD\codehud-hook.exe";
    #[cfg(not(windows))]
    const MOVED_HOOK: &str = "/Users/dev/Applications/CodeHUD.app/Contents/MacOS/codehud-hook";

    fn fixture(name: &str) -> String {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../fixtures/claude-settings")
            .join(name);
        fs::read_to_string(path).expect("fixture is readable")
    }

    fn paths(dir: &TempDir) -> InstallPaths {
        InstallPaths {
            settings: dir.path().join(".claude").join(SETTINGS_FILE),
            managed_dir: dir.path().join("managed"),
            backups: dir.path().join("copies"),
        }
    }

    fn installer(dir: &TempDir, hook: &str, settings: Option<&str>) -> Installer {
        let paths = paths(dir);
        if let Some(text) = settings {
            fs::create_dir(dir.path().join(".claude")).expect("makes the folder");
            fs::write(&paths.settings, text).expect("writes the settings");
        }
        new_installer(paths, hook)
    }

    /// An installer that sees no system policy, whatever this computer's profiles say.
    fn new_installer(paths: InstallPaths, hook: &str) -> Installer {
        let mut installer = Installer::new(paths, hook);
        installer.system_policy = || None;
        installer
    }

    fn change(plan: Plan) -> Change {
        match plan {
            Plan::Change(change) => change,
            Plan::NothingToChange => panic!("expected a change"),
        }
    }

    fn settings_text(installer: &Installer) -> Option<String> {
        fs::read_to_string(&installer.paths().settings).ok()
    }

    fn settings_value(installer: &Installer) -> Value {
        serde_json::from_str(&settings_text(installer).expect("the file exists")).expect("JSON")
    }

    fn copies(installer: &Installer, suffix: &str) -> usize {
        fs::read_dir(&installer.paths().backups)
            .expect("the copies exist")
            .filter(|entry| {
                entry
                    .as_ref()
                    .is_ok_and(|entry| entry.file_name().to_string_lossy().ends_with(suffix))
            })
            .count()
    }

    fn group(hook: &str, timeout: u32) -> Value {
        json!({ "hooks": [{ "type": "command", "command": hook, "args": [], "timeout": timeout }] })
    }

    /// Every settings file CodeHUD must connect to and leave as it found it.
    fn variants() -> Vec<(&'static str, Option<String>)> {
        let existing = fixture("existing-hooks.json");
        vec![
            ("missing", None),
            ("blank", Some("\n".to_owned())),
            ("empty", Some(fixture("empty.json"))),
            ("no hooks", Some(fixture("no-hooks.json"))),
            ("existing hooks", Some(existing.clone())),
            ("compact", Some(fixture("compact.json"))),
            ("crlf", Some(existing.replace('\n', "\r\n"))),
            ("tabs", Some(existing.replace("  ", "\t"))),
        ]
    }

    #[test]
    fn test_connect_then_disconnect_gives_back_the_file_byte_for_byte() {
        for (name, original) in variants() {
            let dir = TempDir::new();
            let installer = installer(&dir, HOOK, original.as_deref());

            let connect = change(installer.plan_connect().expect(name));
            installer.apply(&connect).expect(name);
            let connected = installer.state().expect(name);
            let again = installer.plan_connect().expect(name);
            let disconnect = change(installer.plan_disconnect().expect(name));
            installer.apply(&disconnect).expect(name);

            assert_eq!(connected, State::Connected, "{name}");
            assert_eq!(again, Plan::NothingToChange, "{name}");
            assert_eq!(settings_text(&installer), original, "{name}");
            assert_eq!(
                installer.state().expect(name),
                State::NotConnected,
                "{name}"
            );
        }
    }

    #[test]
    fn test_disconnect_without_copies_takes_out_only_codehud() {
        let with_content = variants()
            .into_iter()
            .filter(|(_, text)| text.as_deref().is_some_and(|text| !text.trim().is_empty()));
        for (name, original) in with_content {
            let dir = TempDir::new();
            let installer = installer(&dir, HOOK, original.as_deref());
            installer
                .apply(&change(installer.plan_connect().expect(name)))
                .expect(name);
            let without_copies = new_installer(
                InstallPaths {
                    backups: dir.path().join("other-copies"),
                    ..paths(&dir)
                },
                HOOK,
            );

            let disconnect = change(without_copies.plan_disconnect().expect(name));
            without_copies.apply(&disconnect).expect(name);

            assert_eq!(settings_text(&installer), original, "{name}");
        }
    }

    #[test]
    fn test_connect_into_existing_hooks_only_adds_lines_and_keeps_every_other_entry() {
        let dir = TempDir::new();
        let original = fixture("existing-hooks.json");
        let installer = installer(&dir, HOOK, Some(&original));

        let connect = change(installer.plan_connect().expect("plans"));
        installer.apply(&connect).expect("applies");

        assert_eq!(connect.kind(), ChangeKind::Connect);
        assert!(!connect.creates_file());
        assert!(
            connect
                .hunks()
                .iter()
                .flat_map(|hunk| &hunk.lines)
                .all(|line| line.kind != LineKind::Removed)
        );
        let before: Value = serde_json::from_str(&original).expect("JSON");
        let after = settings_value(&installer);
        assert_eq!(after["hooks"]["PreToolUse"], before["hooks"]["PreToolUse"]);
        assert_eq!(
            after["hooks"]["SessionStart"][1],
            before["hooks"]["SessionStart"][0]
        );
        assert_eq!(after["permissions"], before["permissions"]);
        assert_eq!(after["model"], "opus");
        for name in HOOK_EVENTS {
            assert_eq!(
                after["hooks"][name][0],
                group(HOOK, timeout_for(name)),
                "{name}"
            );
        }
    }

    #[test]
    fn test_connect_without_a_file_creates_one_with_only_codehud() {
        let dir = TempDir::new();
        let installer = installer(&dir, HOOK, None);
        let hook = serde_json::to_string(HOOK).expect("JSON");

        let connect = change(installer.plan_connect().expect("plans"));
        let text = String::from_utf8(connect.after().expect("writes").to_vec()).expect("UTF-8");

        assert!(connect.creates_file());
        let start = format!(
            "{{\n  \"hooks\": {{\n    \"SessionStart\": [\n      {{\n        \"hooks\": [\n          \
             {{\n            \"type\": \"command\",\n            \"command\": {hook},\n            \
             \"args\": [],\n            \"timeout\": 10\n          }}\n        ]\n      }}\n    ],\n"
        );
        assert!(text.starts_with(&start), "{text}");
        assert!(text.ends_with("\n  }\n}\n"), "{text}");
        assert_eq!(text.matches(&hook).count(), HOOK_EVENTS.len());
        assert_eq!(text.matches("\"timeout\": 600").count(), 1);
    }

    #[test]
    fn test_older_and_repeated_codehud_entries_are_replaced_and_others_kept() {
        let dir = TempDir::new();
        let installer = installer(&dir, HOOK, Some(&fixture("conflicting.json")));

        let state = installer.state().expect("reads");
        let update = change(installer.plan_connect().expect("plans"));
        installer.apply(&update).expect("applies");

        assert_eq!(state, State::Outdated);
        assert_eq!(update.kind(), ChangeKind::Update);
        assert_eq!(installer.state().expect("reads"), State::Connected);
        let after = settings_value(&installer);
        let lint_guard = json!({ "type": "command", "command": "lint-guard check" });
        let notes_hook = json!({ "type": "command", "command": "/usr/local/bin/notes-hook" });
        assert_eq!(
            after["hooks"]["PreToolUse"],
            json!([{ "matcher": "Bash", "hooks": [lint_guard] }])
        );
        assert_eq!(after["hooks"]["SessionStart"], json!([group(HOOK, 10)]));
        assert_eq!(after["hooks"]["Notification"], json!([group(HOOK, 10)]));
        assert_eq!(
            after["hooks"]["PermissionRequest"],
            json!([group(HOOK, 600), { "matcher": "*", "hooks": [notes_hook] }])
        );
    }

    #[test]
    fn test_update_for_a_moved_app_changes_only_the_command_lines() {
        for original in [Some(fixture("existing-hooks.json")), None] {
            let dir = TempDir::new();
            let first = installer(&dir, HOOK, original.as_deref());
            first
                .apply(&change(first.plan_connect().expect("plans")))
                .expect("applies");
            let moved = new_installer(paths(&dir), MOVED_HOOK);
            let (old, new) = (
                serde_json::to_string(HOOK).expect("JSON"),
                serde_json::to_string(MOVED_HOOK).expect("JSON"),
            );

            let state = moved.state().expect("reads");
            let update = change(moved.plan_connect().expect("plans"));

            assert_eq!(state, State::Outdated);
            let changed: Vec<&DiffLine> = update
                .hunks()
                .iter()
                .flat_map(|hunk| &hunk.lines)
                .filter(|line| line.kind != LineKind::Context)
                .collect();
            assert_eq!(changed.len(), 2 * HOOK_EVENTS.len());
            assert!(changed.iter().all(|line| match line.kind {
                LineKind::Removed => line.text.contains(&old),
                LineKind::Added => line.text.contains(&new),
                LineKind::Context => false,
            }));
        }
    }

    #[test]
    fn test_malformed_files_are_refused_and_left_alone() {
        let cases = [
            (
                fixture("malformed.json").into_bytes(),
                Malformed::InvalidJson { line: 3, column: 1 },
            ),
            (
                fixture("odd-shape.json").into_bytes(),
                Malformed::UnexpectedShape {
                    key: "hooks.Stop".to_owned(),
                },
            ),
            (
                b"[1, 2]\n".to_vec(),
                Malformed::UnexpectedShape { key: String::new() },
            ),
            (
                b"{\n\"a\": \"\xff\"}\n".to_vec(),
                Malformed::InvalidJson { line: 2, column: 7 },
            ),
        ];
        for (bytes, expected) in cases {
            let dir = TempDir::new();
            let installer = installer(&dir, HOOK, Some(""));
            fs::write(&installer.paths().settings, &bytes).expect("writes");

            let state = installer.state().expect("reads");
            let connect = installer.plan_connect();
            let disconnect = installer.plan_disconnect();

            assert_eq!(state, State::Malformed(expected.clone()));
            let refused = matches!(
                &connect,
                Err(Error::SettingsMalformed { problem, .. }) if *problem == expected
            );
            assert!(refused, "{connect:?}");
            assert!(matches!(disconnect, Err(Error::SettingsMalformed { .. })));
            assert_eq!(fs::read(&installer.paths().settings).expect("reads"), bytes);
        }
    }

    #[test]
    fn test_managed_settings_and_disable_all_hooks_block_connecting() {
        let dir = TempDir::new();
        let installer = installer(&dir, HOOK, Some(&fixture("no-hooks.json")));
        let managed = installer.paths().managed_dir.clone();
        let drop_in = managed.join(MANAGED_DROP_IN);
        fs::create_dir_all(&drop_in).expect("makes the folders");
        fs::write(
            drop_in.join("10-hooks.json"),
            r#"{"disableAllHooks": true}"#,
        )
        .expect("writes");
        let turned_off = installer.state().expect("reads");
        fs::write(
            drop_in.join("20-hooks.json"),
            r#"{"disableAllHooks": false}"#,
        )
        .expect("writes");
        fs::write(
            drop_in.join(".30-hidden.json"),
            r#"{"disableAllHooks": true}"#,
        )
        .expect("writes");
        let later_file_wins = installer.state().expect("reads");
        fs::write(
            managed.join(MANAGED_FILE),
            r#"{"allowManagedHooksOnly": true}"#,
        )
        .expect("writes");
        let only_managed = Block::ManagedHooksOnly {
            source: PolicySource::File(managed.join(MANAGED_FILE)),
        };

        assert_eq!(
            turned_off,
            State::Blocked(Block::HooksTurnedOff {
                source: PolicySource::File(drop_in.join("10-hooks.json")),
                managed: true
            })
        );
        assert_eq!(later_file_wins, State::NotConnected);
        assert_eq!(
            installer.state().expect("reads"),
            State::Blocked(only_managed.clone())
        );
        assert!(matches!(
            installer.plan_connect(),
            Err(Error::HooksBlocked { block }) if block == only_managed
        ));
        assert_eq!(settings_text(&installer), Some(fixture("no-hooks.json")));
    }

    #[test]
    fn test_system_policy_ranks_above_the_managed_files() {
        let dir = TempDir::new();
        let mut installer = installer(&dir, HOOK, Some(&fixture("no-hooks.json")));
        let managed = installer.paths().managed_dir.clone();
        fs::create_dir_all(&managed).expect("makes the folder");
        fs::write(managed.join(MANAGED_FILE), r#"{"disableAllHooks": true}"#).expect("writes");
        let file_block = State::Blocked(Block::HooksTurnedOff {
            source: PolicySource::File(managed.join(MANAGED_FILE)),
            managed: true,
        });
        let from_files = installer.state().expect("reads");
        installer.system_policy = || {
            serde_json::json!({"allowManagedHooksOnly": true})
                .as_object()
                .cloned()
        };
        let system_block = installer.state().expect("reads");
        let message = installer
            .plan_connect()
            .err()
            .map(|error| error.to_string());
        installer.system_policy = || {
            serde_json::json!({"allowManagedHooksOnly": false})
                .as_object()
                .cloned()
        };
        let first_wins = installer.state().expect("reads");
        installer.system_policy = || {
            serde_json::json!({"allowManagedHooksOnly": false, "managedSourcesBehavior": "merge"})
                .as_object()
                .cloned()
        };
        let merged = installer.state().expect("reads");
        installer.system_policy = || Some(Map::new());
        let nothing_delivered = installer.state().expect("reads");

        assert_eq!(from_files, file_block);
        assert_eq!(
            system_block,
            State::Blocked(Block::ManagedHooksOnly {
                source: PolicySource::System
            })
        );
        assert!(
            message
                .as_deref()
                .is_some_and(|message| message.contains(POLICY_DOMAIN)),
            "{message:?}"
        );
        assert_eq!(first_wins, State::NotConnected);
        assert_eq!(merged, file_block);
        assert_eq!(nothing_delivered, file_block);
    }

    #[test]
    fn test_disable_all_hooks_in_the_user_file_blocks_connecting() {
        let dir = TempDir::new();
        let installer = installer(&dir, HOOK, Some(&fixture("disabled.json")));
        let block = Block::HooksTurnedOff {
            source: PolicySource::File(installer.paths().settings.clone()),
            managed: false,
        };

        assert_eq!(
            installer.state().expect("reads"),
            State::Blocked(block.clone())
        );
        assert!(matches!(
            installer.plan_connect(),
            Err(Error::HooksBlocked { block: found }) if found == block
        ));
    }

    #[test]
    fn test_apply_refuses_a_file_changed_after_the_plan() {
        let dir = TempDir::new();
        let installer = installer(&dir, HOOK, Some(&fixture("no-hooks.json")));
        let edited = "{\n  \"theme\": \"light\"\n}\n";

        let connect = change(installer.plan_connect().expect("plans"));
        fs::write(&installer.paths().settings, edited).expect("writes");
        let applied = installer.apply(&connect);

        assert!(matches!(applied, Err(Error::SettingsChanged { .. })));
        assert_eq!(settings_text(&installer).as_deref(), Some(edited));
        assert!(!installer.paths().backups.exists());
    }

    #[test]
    fn test_each_change_saves_copies_and_only_five_are_kept() {
        let dir = TempDir::new();
        let installer = installer(&dir, HOOK, Some(&fixture("no-hooks.json")));

        for _ in 0..4 {
            installer
                .apply(&change(installer.plan_connect().expect("plans")))
                .expect("applies");
            installer
                .apply(&change(installer.plan_disconnect().expect("plans")))
                .expect("applies");
        }

        assert_eq!(copies(&installer, ".before.json"), 5);
        assert_eq!(settings_text(&installer), Some(fixture("no-hooks.json")));
    }

    #[test]
    fn test_disconnect_moves_a_file_codehud_created_into_the_copies() {
        let dir = TempDir::new();
        let installer = installer(&dir, HOOK, None);
        installer
            .apply(&change(installer.plan_connect().expect("plans")))
            .expect("applies");

        let disconnect = change(installer.plan_disconnect().expect("plans"));
        installer.apply(&disconnect).expect("applies");

        assert_eq!(disconnect.after(), None);
        assert!(!installer.paths().settings.exists());
        assert_eq!(copies(&installer, ".removed.json"), 1);
        assert_eq!(
            installer.plan_disconnect().expect("plans"),
            Plan::NothingToChange
        );
    }

    #[test]
    fn test_a_relative_hook_path_is_refused() {
        let dir = TempDir::new();
        let installer = installer(&dir, "codehud-hook", None);

        assert!(matches!(
            installer.plan_connect(),
            Err(Error::HookPath {
                reason: "is not absolute",
                ..
            })
        ));
    }

    #[test]
    fn test_standard_paths_use_the_given_claude_folder() {
        let claude = std::env::temp_dir().join("claude-home");

        let paths = InstallPaths::standard(Some(claude.clone())).expect("has a home folder");

        assert_eq!(paths.settings, claude.join(SETTINGS_FILE));
        assert_eq!(paths.managed_dir, PathBuf::from(MANAGED_DIR));
        assert!(paths.backups.ends_with(BACKUP_DIR));
    }

    #[test]
    fn test_shorten_writes_the_home_folder_as_a_tilde() {
        let home = Path::new("/Users/dev");

        assert_eq!(
            shorten(&home.join(CLAUDE_DIR).join(SETTINGS_FILE), Some(home)),
            format!("~{MAIN_SEPARATOR}{CLAUDE_DIR}{MAIN_SEPARATOR}{SETTINGS_FILE}")
        );
        assert_eq!(
            shorten(Path::new("/etc/claude-code"), Some(home)),
            "/etc/claude-code"
        );
        assert_eq!(shorten(home, None), home.display().to_string());
    }
}
