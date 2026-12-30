use std::{
    env, fmt,
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const FOLDER: &str = "Library/Logs/CodeHUD";
const FILE: &str = "codehud.log";

/// The app's log: every line goes to standard output and, where it can be opened, to
/// `~/Library/Logs/CodeHUD/codehud.log`, since an app started by Finder or `open` has no
/// terminal.
#[derive(Debug)]
pub(crate) struct Log {
    started: Instant,
    file: Option<File>,
    path: Option<PathBuf>,
}

impl Log {
    /// Opens the log file for appending and writes a line with the start time.
    pub(crate) fn open() -> Self {
        let path = env::home_dir().map(|home| home.join(FOLDER).join(FILE));
        let file = path.as_ref().and_then(|path| {
            fs::create_dir_all(path.parent()?).ok()?;
            OpenOptions::new().create(true).append(true).open(path).ok()
        });
        let log = Self {
            started: Instant::now(),
            path: file.is_some().then_some(path).flatten(),
            file,
        };
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        log.line(format_args!(
            "CodeHUD {} started (Unix time {unix}, pid {})",
            env!("CARGO_PKG_VERSION"),
            std::process::id()
        ));
        log
    }

    /// Where the log file is, if it could be opened.
    pub(crate) fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    /// Writes one line, stamped with the seconds since the start.
    pub(crate) fn line(&self, message: impl fmt::Display) {
        let line = format!("[{:>9.3}s] {message}", self.started.elapsed().as_secs_f64());
        println!("{line}");
        if let Some(mut file) = self.file.as_ref() {
            let _ = writeln!(file, "{line}");
        }
    }
}
