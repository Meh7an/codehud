#![allow(dead_code)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use serde_json::{Value, json};

/// The longest any step of a test may take.
pub const DEADLINE: Duration = Duration::from_secs(20);

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A folder of the test's own under the system's temporary folder, made with `create_dir`, so no
/// test touches the real socket folder. Dropping it removes what the test wrote there, then the
/// folder.
pub struct TempRoot {
    root: PathBuf,
}

impl TempRoot {
    pub fn new() -> Self {
        let name = format!(
            "codehud-hook-test-{}-{}",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = env::temp_dir().join(name);
        fs::create_dir(&root).expect("the temporary folder's name is free");
        Self { root }
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// The socket folder, made private (0700) on Unix.
    pub fn private_dir(&self) -> PathBuf {
        let dir = self.root.join("codehud");
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            if !dir.exists() {
                fs::DirBuilder::new()
                    .mode(0o700)
                    .create(&dir)
                    .expect("creates the socket folder");
            }
        }
        dir
    }

    pub fn socket(&self) -> PathBuf {
        self.private_dir().join("app.sock")
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        remove_own_files(&self.root);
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

/// One recorded Claude Code 2.1.345 file, as JSON.
pub fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/claude-code/2.1.345")
        .join(name);
    let text = fs::read_to_string(path).expect("fixture is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// A recorded hook input moved to `session`, as the bytes Claude Code writes to the hook.
pub fn hook_stdin(name: &str, session: &str) -> Vec<u8> {
    let mut value = fixture(name);
    value["session_id"] = json!(session);
    serde_json::to_vec(&value).expect("serializes")
}
