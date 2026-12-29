use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
};

use codehud_shared::HookInput;
use serde_json::Value;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// One recorded Claude Code 2.1.345 hook input, as JSON.
pub(crate) fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/claude-code/2.1.345")
        .join(name);
    let text = fs::read_to_string(path).expect("fixture is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// A recorded hook input moved to `session`, so events recorded in different chats can play as
/// one chat.
pub(crate) fn hook_input(name: &str, session: &str) -> HookInput {
    let mut value = fixture(name);
    value["session_id"] = Value::String(session.to_owned());
    serde_json::from_value(value).expect("fixture is a hook input")
}

/// A folder of the test's own under the system's temporary folder, made with `create_dir`, so no
/// test touches the real config folder. Dropping it removes what the test wrote there, then the
/// folder.
pub(crate) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub(crate) fn new() -> Self {
        let name = format!(
            "codehud-core-test-{}-{}",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = env::temp_dir().join(name);
        fs::create_dir(&path).expect("the temporary folder's name is free");
        Self { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_own_files(&self.path);
    }
}

fn remove_own_files(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_own_files(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
    }
    let _ = fs::remove_dir(dir);
}
