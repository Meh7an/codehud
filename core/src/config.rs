//! CodeHUD's TOML files in the config folder: each starts with a schema version; an older file
//! is migrated step by step, a file that is not valid is moved aside so the defaults load, and a
//! file from a newer CodeHUD is read but never saved over.

use std::{
    fs, io,
    marker::PhantomData,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use directories::ProjectDirs;
use serde::{Serialize, de::DeserializeOwned};
use toml::{Table, Value};

use crate::{Error, Result};

/// [`ProjectDirs::from`]'s qualifier, organization and application for CodeHUD.
const PROJECT: (&str, &str, &str) = ("dev", "codehud", "CodeHUD");

/// The top-level key holding a file's schema version.
const SCHEMA_KEY: &str = "schema";

const SECONDS_PER_DAY: u64 = 86_400;

/// A step that moves a file's table from one schema to the next, or says why it cannot.
pub type Migration = fn(&mut Table) -> std::result::Result<(), String>;

/// A TOML document CodeHUD keeps in the config folder.
pub trait Document: Default + Serialize + DeserializeOwned {
    /// The file's name in the config folder.
    const FILE_NAME: &'static str;
    /// The schema this build reads and writes.
    const SCHEMA: u32;
    /// One step for every older schema, oldest first: the first moves schema 1 to 2.
    const MIGRATIONS: &'static [Migration] = &[];

    /// Checks what serde does not, such as two entries with one key.
    ///
    /// # Errors
    /// Returns what is wrong, for the notice.
    fn validate(&self) -> std::result::Result<(), String> {
        Ok(())
    }
}

/// Why a file did not load as it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadNotice {
    /// The file was not valid: it was moved aside and the defaults are in use.
    MovedAside {
        /// Where the file is now.
        moved_to: PathBuf,
        /// What was wrong with it.
        problem: String,
    },
    /// The file comes from a newer CodeHUD: what this build knows was loaded, or the defaults
    /// where that failed, and the file is never saved over.
    Newer {
        /// The file's schema.
        schema: u32,
    },
    /// The file had an older schema; the next save writes the current one.
    Migrated {
        /// The file's schema.
        from: u32,
    },
}

/// A document as loaded, and what happened on the way.
#[derive(Debug)]
pub struct Loaded<T> {
    /// The document.
    pub value: T,
    /// Set when the file did not load as written.
    pub notice: Option<LoadNotice>,
}

/// One document's file in a folder.
#[derive(Debug)]
pub struct ConfigFile<T> {
    path: PathBuf,
    newer_schema: Option<u32>,
    document: PhantomData<fn() -> T>,
}

/// CodeHUD's config folder: `~/Library/Application Support/dev.codehud.CodeHUD` on macOS,
/// `%APPDATA%\codehud\CodeHUD\config` on Windows, and `$XDG_CONFIG_HOME/codehud` or
/// `~/.config/codehud` on Linux. Nothing is created.
///
/// # Errors
/// Returns [`Error::NoHomeDir`] when the system gives no home folder.
pub fn config_dir() -> Result<PathBuf> {
    let (qualifier, organization, application) = PROJECT;
    ProjectDirs::from(qualifier, organization, application)
        .map(|dirs| dirs.config_dir().to_path_buf())
        .ok_or(Error::NoHomeDir)
}

impl<T: Document> ConfigFile<T> {
    /// The document's file in `dir`. Nothing is read until [`ConfigFile::load`].
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join(T::FILE_NAME),
            newer_schema: None,
            document: PhantomData,
        }
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether [`ConfigFile::save`] may write: false once a file from a newer CodeHUD loaded.
    pub fn is_writable(&self) -> bool {
        self.newer_schema.is_none()
    }

    /// Reads the file. A missing file gives the defaults with no notice; a file that is not
    /// valid TOML, has no schema, holds a value or key this build does not accept, or fails
    /// [`Document::validate`] is moved aside to `<name>.broken-<UTC date>-<time>` and gives the
    /// defaults with a notice.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when the file exists but cannot be read or moved aside, and
    /// [`Error::MissingMigration`] when this build lacks a step from the file's schema.
    pub fn load(&mut self) -> Result<Loaded<T>> {
        self.newer_schema = None;
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Loaded {
                    value: T::default(),
                    notice: None,
                });
            }
            Err(error) => return Err(error.into()),
        };
        match read::<T>(&text) {
            Ok(Read::Current(value)) => Ok(Loaded {
                value,
                notice: None,
            }),
            Ok(Read::Migrated { value, from }) => Ok(Loaded {
                value,
                notice: Some(LoadNotice::Migrated { from }),
            }),
            Ok(Read::Newer { value, schema }) => {
                self.newer_schema = Some(schema);
                Ok(Loaded {
                    value,
                    notice: Some(LoadNotice::Newer { schema }),
                })
            }
            Err(Problem::Invalid(problem)) => Ok(Loaded {
                value: T::default(),
                notice: Some(LoadNotice::MovedAside {
                    moved_to: self.move_aside()?,
                    problem,
                }),
            }),
            Err(Problem::MissingMigration(from)) => Err(Error::MissingMigration {
                file: T::FILE_NAME,
                from,
            }),
        }
    }

    /// Writes `value` in the current schema, through a temporary file renamed over the old one,
    /// making the folder first when it does not exist.
    ///
    /// # Errors
    /// Returns [`Error::ReadOnly`] once a file from a newer CodeHUD loaded,
    /// [`Error::Serialize`] when `value` cannot be written as TOML, and [`Error::Io`] when
    /// writing fails.
    pub fn save(&self, value: &T) -> Result<()> {
        if let Some(schema) = self.newer_schema {
            return Err(Error::ReadOnly {
                path: self.path.clone(),
                schema,
            });
        }
        let body = toml::to_string(value)?;
        let mut text = format!("{SCHEMA_KEY} = {}\n", T::SCHEMA);
        if !body.is_empty() {
            text.push('\n');
            text.push_str(&body);
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = with_suffix(&self.path, ".tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, &self.path)?;
        Ok(())
    }

    fn move_aside(&self) -> Result<PathBuf> {
        let suffix = format!(".broken-{}", utc_now_stamp());
        let mut target = with_suffix(&self.path, &suffix);
        let mut attempt = 1;
        while target.exists() {
            attempt += 1;
            target = with_suffix(&self.path, &format!("{suffix}-{attempt}"));
        }
        fs::rename(&self.path, &target)?;
        Ok(target)
    }
}

/// Whether `value` is its type's default, for `skip_serializing_if`.
pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

enum Read<T> {
    Current(T),
    Migrated { value: T, from: u32 },
    Newer { value: T, schema: u32 },
}

enum Problem {
    Invalid(String),
    MissingMigration(u32),
}

fn read<T: Document>(text: &str) -> std::result::Result<Read<T>, Problem> {
    let mut table: Table = text
        .parse()
        .map_err(|error: toml::de::Error| Problem::Invalid(error.to_string()))?;
    let schema = match table.remove(SCHEMA_KEY) {
        Some(Value::Integer(number)) => u32::try_from(number)
            .ok()
            .filter(|schema| *schema >= 1)
            .ok_or_else(|| {
                Problem::Invalid(format!("`{SCHEMA_KEY}` is {number}, not a schema version"))
            })?,
        Some(other) => {
            return Err(Problem::Invalid(format!(
                "`{SCHEMA_KEY}` is a {}, not a number",
                other.type_str()
            )));
        }
        None => return Err(Problem::Invalid(format!("has no `{SCHEMA_KEY}`"))),
    };
    if schema > T::SCHEMA {
        let value = table
            .try_into::<T>()
            .ok()
            .filter(|value| value.validate().is_ok())
            .unwrap_or_default();
        return Ok(Read::Newer { value, schema });
    }
    migrate(&mut table, schema, T::SCHEMA, T::MIGRATIONS)?;
    let value: T = table
        .clone()
        .try_into()
        .map_err(|error: toml::de::Error| Problem::Invalid(error.to_string()))?;
    let known = Table::try_from(&value).map_err(|error| Problem::Invalid(error.to_string()))?;
    let unknown = unknown_keys(&table, &known);
    if !unknown.is_empty() {
        return Err(Problem::Invalid(format!(
            "has keys this CodeHUD does not know: {}",
            unknown.join(", ")
        )));
    }
    value.validate().map_err(Problem::Invalid)?;
    if schema < T::SCHEMA {
        Ok(Read::Migrated {
            value,
            from: schema,
        })
    } else {
        Ok(Read::Current(value))
    }
}

fn migrate(
    table: &mut Table,
    from: u32,
    to: u32,
    steps: &[Migration],
) -> std::result::Result<(), Problem> {
    for schema in from..to {
        let step = usize::try_from(schema - 1)
            .ok()
            .and_then(|index| steps.get(index))
            .ok_or(Problem::MissingMigration(schema))?;
        step(table).map_err(|reason| {
            Problem::Invalid(format!("cannot move from schema {schema}: {reason}"))
        })?;
    }
    Ok(())
}

/// The key paths in `original` that `known`, the same document written back, lacks: keys
/// serde skipped because the document has no field for them.
fn unknown_keys(original: &Table, known: &Table) -> Vec<String> {
    let mut found = Vec::new();
    collect_unknown(original, Some(known), "", &mut found);
    found
}

fn collect_unknown(original: &Table, known: Option<&Table>, prefix: &str, found: &mut Vec<String>) {
    for (key, value) in original {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        let twin = known.and_then(|table| table.get(key));
        match (value, twin) {
            (Value::Table(inner), twin) => {
                collect_unknown(inner, twin.and_then(Value::as_table), &path, found);
            }
            (Value::Array(items), Some(Value::Array(twins))) => {
                for (index, item) in items.iter().enumerate() {
                    if let Value::Table(inner) = item {
                        let twin = twins.get(index).and_then(Value::as_table);
                        collect_unknown(inner, twin, &format!("{path}[{index}]"), found);
                    }
                }
            }
            (_, None) => found.push(path),
            (_, Some(_)) => {}
        }
    }
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// The current time as [`utc_stamp`] writes it.
pub(crate) fn utc_now_stamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    utc_stamp(now)
}

/// `YYYYMMDD-HHMMSS` in UTC for a time in seconds since 1970.
fn utc_stamp(seconds: u64) -> String {
    let (year, month, day) = civil_from_days(seconds / SECONDS_PER_DAY);
    let time = seconds % SECONDS_PER_DAY;
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        time / 3_600,
        time % 3_600 / 60,
        time % 60
    )
}

/// The Gregorian date of a day count since 1970-01-01, by Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::test_support::TempDir;

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    struct Sample {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
    }

    impl Document for Sample {
        const FILE_NAME: &'static str = "sample.toml";
        const SCHEMA: u32 = 1;
    }

    /// `Sample` after a schema 2 that renamed `title` to `name`.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    struct Renamed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    }

    impl Document for Renamed {
        const FILE_NAME: &'static str = "sample.toml";
        const SCHEMA: u32 = 2;
        const MIGRATIONS: &'static [Migration] = &[rename_title];
    }

    fn rename_title(table: &mut Table) -> std::result::Result<(), String> {
        match table.remove("title") {
            Some(Value::String(title)) => {
                table.insert("name".to_owned(), Value::String(title));
                Ok(())
            }
            Some(_) => Err("`title` is not text".to_owned()),
            None => Ok(()),
        }
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    struct Gapped {}

    impl Document for Gapped {
        const FILE_NAME: &'static str = "sample.toml";
        const SCHEMA: u32 = 3;
        const MIGRATIONS: &'static [Migration] = &[rename_title];
    }

    fn write(dir: &TempDir, text: &str) -> PathBuf {
        let path = dir.path().join(Sample::FILE_NAME);
        fs::write(&path, text).expect("the sample file is written");
        path
    }

    fn load<T: Document>(dir: &TempDir) -> (ConfigFile<T>, Loaded<T>) {
        let mut file = ConfigFile::<T>::in_dir(dir.path());
        let loaded = file.load().expect("the sample file loads");
        (file, loaded)
    }

    fn assert_moved_aside(text: &str, problem_part: &str) {
        let dir = TempDir::new();
        let path = write(&dir, text);

        let (file, loaded) = load::<Sample>(&dir);

        assert_eq!(loaded.value, Sample::default());
        let Some(LoadNotice::MovedAside { moved_to, problem }) = loaded.notice else {
            panic!("{text:?} was not moved aside: {:?}", loaded.notice);
        };
        assert!(problem.contains(problem_part), "{text:?}: {problem}");
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(&moved_to).expect("moved file reads"),
            text
        );
        let name = moved_to.file_name().expect("has a name").to_string_lossy();
        assert!(name.starts_with("sample.toml.broken-"), "{name}");
        assert!(file.is_writable());
    }

    #[test]
    fn test_load_missing_file_gives_defaults_without_notice() {
        let dir = TempDir::new();

        let (file, loaded) = load::<Sample>(&dir);

        assert_eq!(loaded.value, Sample::default());
        assert_eq!(loaded.notice, None);
        assert!(!file.path().exists());
    }

    #[test]
    fn test_save_then_load_round_trips_with_schema_first() {
        let dir = TempDir::new();
        let sample = Sample {
            name: Some("Hades".to_owned()),
            count: Some(3),
        };
        let file = ConfigFile::<Sample>::in_dir(dir.path());

        file.save(&sample).expect("saves");
        let (_, loaded) = load::<Sample>(&dir);

        assert_eq!(loaded.value, sample);
        assert_eq!(loaded.notice, None);
        let text = fs::read_to_string(file.path()).expect("reads");
        assert!(text.starts_with("schema = 1\n\n"), "{text}");
        assert!(!dir.path().join("sample.toml.tmp").exists());
    }

    #[test]
    fn test_save_defaults_writes_only_the_schema() {
        let dir = TempDir::new();
        let file = ConfigFile::<Sample>::in_dir(dir.path());

        file.save(&Sample::default()).expect("saves");

        assert_eq!(
            fs::read_to_string(file.path()).expect("reads"),
            "schema = 1\n"
        );
    }

    #[test]
    fn test_save_makes_a_missing_folder() {
        let dir = TempDir::new();
        let file = ConfigFile::<Sample>::in_dir(&dir.path().join("config"));

        file.save(&Sample::default()).expect("saves");

        assert!(file.path().exists());
    }

    #[test]
    fn test_load_malformed_files_move_aside() {
        assert_moved_aside("name = ", "");
        assert_moved_aside("schema = 1\ncount = \"many\"\n", "count");
        assert_moved_aside("schema = 1\ncolour = \"red\"\n", "colour");
        assert_moved_aside("name = \"Hades\"\n", "schema");
        assert_moved_aside("schema = 0\n", "schema");
        assert_moved_aside("schema = \"1\"\n", "schema");
    }

    #[test]
    fn test_load_second_malformed_file_gets_its_own_name() {
        let dir = TempDir::new();
        write(&dir, "broken =");
        let (_, first) = load::<Sample>(&dir);
        write(&dir, "broken again =");

        let (_, second) = load::<Sample>(&dir);

        let moved = |loaded: Loaded<Sample>| match loaded.notice {
            Some(LoadNotice::MovedAside { moved_to, .. }) => moved_to,
            other => panic!("not moved aside: {other:?}"),
        };
        let (first, second) = (moved(first), moved(second));
        assert_ne!(first, second);
        assert!(first.exists() && second.exists());
    }

    #[test]
    fn test_load_newer_file_reads_known_keys_and_stays_read_only() {
        let dir = TempDir::new();
        let text = "schema = 2\nname = \"Hades\"\nshine = true\n";
        let path = write(&dir, text);

        let (file, loaded) = load::<Sample>(&dir);

        assert_eq!(loaded.value.name.as_deref(), Some("Hades"));
        assert_eq!(loaded.notice, Some(LoadNotice::Newer { schema: 2 }));
        assert!(!file.is_writable());
        assert!(matches!(
            file.save(&Sample::default()),
            Err(Error::ReadOnly { schema: 2, .. })
        ));
        assert_eq!(fs::read_to_string(path).expect("reads"), text);
    }

    #[test]
    fn test_load_newer_file_with_unreadable_value_gives_defaults() {
        let dir = TempDir::new();
        write(&dir, "schema = 5\ncount = \"many\"\n");

        let (file, loaded) = load::<Sample>(&dir);

        assert_eq!(loaded.value, Sample::default());
        assert_eq!(loaded.notice, Some(LoadNotice::Newer { schema: 5 }));
        assert!(!file.is_writable());
    }

    #[test]
    fn test_load_older_file_migrates_and_saves_current_schema() {
        let dir = TempDir::new();
        write(&dir, "schema = 1\ntitle = \"Hades\"\n");

        let (file, loaded) = load::<Renamed>(&dir);

        assert_eq!(loaded.value.name.as_deref(), Some("Hades"));
        assert_eq!(loaded.notice, Some(LoadNotice::Migrated { from: 1 }));
        file.save(&loaded.value).expect("saves");
        assert_eq!(
            fs::read_to_string(file.path()).expect("reads"),
            "schema = 2\n\nname = \"Hades\"\n"
        );
    }

    #[test]
    fn test_load_older_file_a_step_refuses_moves_aside() {
        let dir = TempDir::new();
        write(&dir, "schema = 1\ntitle = 7\n");

        let (_, loaded) = load::<Renamed>(&dir);

        assert!(matches!(
            loaded.notice,
            Some(LoadNotice::MovedAside { problem, .. }) if problem.contains("schema 1")
        ));
    }

    #[test]
    fn test_load_without_a_step_for_the_schema_fails_and_keeps_file() {
        let dir = TempDir::new();
        let path = write(&dir, "schema = 1\n");
        let mut file = ConfigFile::<Gapped>::in_dir(dir.path());

        let result = file.load();

        assert!(matches!(
            result,
            Err(Error::MissingMigration { from: 2, .. })
        ));
        assert!(path.exists());
    }

    #[test]
    fn test_unknown_keys_finds_nested_and_array_keys() {
        let original: Table =
            "a = 1\nz = 2\n[t]\nb = 1\nc = 2\n[[l]]\nd = 1\n[[l]]\ne = 1\n[empty]\n"
                .parse()
                .expect("parses");
        let known: Table = "a = 1\n[t]\nb = 1\n[[l]]\nd = 1\n[[l]]\nd = 1\n"
            .parse()
            .expect("parses");

        assert_eq!(unknown_keys(&original, &known), ["l[1].e", "t.c", "z"]);
    }

    #[test]
    fn test_utc_stamp_gives_gregorian_dates() {
        assert_eq!(utc_stamp(0), "19700101-000000");
        assert_eq!(utc_stamp(951_782_400), "20000229-000000");
        assert_eq!(utc_stamp(1_709_164_800), "20240229-000000");
        assert_eq!(utc_stamp(1_767_225_599), "20251231-235959");
    }

    #[test]
    fn test_config_dir_follows_each_system() {
        let dir = config_dir().expect("the test machine has a home folder");

        let expected = if cfg!(target_os = "macos") {
            Path::new("Library")
                .join("Application Support")
                .join("dev.codehud.CodeHUD")
        } else if cfg!(windows) {
            Path::new("codehud").join("CodeHUD").join("config")
        } else {
            PathBuf::from("codehud")
        };
        assert!(dir.ends_with(&expected), "{}", dir.display());
    }
}
