//! The Unix domain socket transport, on macOS and Linux.
//!
//! Sockets live in a folder private to the user: on macOS `codehud/` in the per-user temporary
//! folder the system gives (the usual `$TMPDIR`), on Linux `$XDG_RUNTIME_DIR/codehud/`, else
//! `codehud-<uid>/` in the temporary folder. The folder must be owned by the user with mode 0700,
//! and each socket gets mode 0600.

#[cfg(not(target_os = "macos"))]
use std::env;
use std::{
    fs::{self, DirBuilder, Permissions},
    io,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    time::Duration,
};

use super::{Connection, Listener, Transport};
use crate::{Error, Result};

const DIR_NAME: &str = "codehud";
const APP_SOCKET: &str = "app.sock";
const DIR_MODE: u32 = 0o700;
const SOCKET_MODE: u32 = 0o600;
#[cfg(target_os = "macos")]
const PATH_BUF_LEN: usize = 1024;

/// This process's effective user id, which every socket peer must share.
pub fn current_uid() -> u32 {
    // SAFETY: geteuid takes no arguments, touches no memory and cannot fail.
    unsafe { libc::geteuid() }
}

/// CodeHUD's private socket folder, in the per-user temporary folder read from the system, so a
/// process started without `TMPDIR` finds the same folder.
///
/// # Errors
/// Returns [`Error::Io`] when the system gives no per-user temporary folder.
#[cfg(target_os = "macos")]
pub fn runtime_dir() -> Result<PathBuf> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let mut buf = vec![0_u8; PATH_BUF_LEN];
    // SAFETY: `buf` is writable for `buf.len()` bytes, and confstr writes at most that many.
    let len = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if len == 0 || len > buf.len() {
        return Err(io::Error::other("the system gives no per-user temporary folder").into());
    }
    buf.truncate(len - 1);
    Ok(PathBuf::from(OsString::from_vec(buf)).join(DIR_NAME))
}

/// CodeHUD's private socket folder.
///
/// # Errors
/// Never fails on Linux.
#[cfg(not(target_os = "macos"))]
pub fn runtime_dir() -> Result<PathBuf> {
    match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => Ok(dir.join(DIR_NAME)),
        _ => Ok(env::temp_dir().join(format!("{DIR_NAME}-{}", current_uid()))),
    }
}

fn check_private_dir(dir: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(dir)?;
    let private =
        metadata.is_dir() && metadata.uid() == current_uid() && metadata.mode() & 0o777 == DIR_MODE;
    if private {
        Ok(())
    } else {
        Err(Error::UnsafeSocketDir {
            path: dir.to_owned(),
        })
    }
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    match DirBuilder::new().mode(DIR_MODE).create(dir) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    check_private_dir(dir)
}

fn clear_stale_socket(path: &Path) -> Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if !metadata.file_type().is_socket() {
        return Err(Error::NotASocket {
            path: path.to_owned(),
        });
    }
    match UnixStream::connect(path) {
        Ok(_) => Err(Error::EndpointInUse {
            path: path.to_owned(),
        }),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            fs::remove_file(path)?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn parent_dir(path: &Path) -> Result<&Path> {
    path.parent().ok_or_else(|| Error::UnsafeSocketDir {
        path: path.to_owned(),
    })
}

/// A Unix domain socket endpoint at one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixTransport {
    path: PathBuf,
}

impl UnixTransport {
    /// The endpoint at `path`, whose folder must be private to the user.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The app socket in CodeHUD's private folder.
    ///
    /// # Errors
    /// Returns the errors of [`runtime_dir`].
    pub fn app() -> Result<Self> {
        Ok(Self::new(runtime_dir()?.join(APP_SOCKET)))
    }

    /// One game's surface endpoint in CodeHUD's private folder, named by the game's process.
    ///
    /// # Errors
    /// Returns the errors of [`runtime_dir`].
    pub fn game(pid: u32) -> Result<Self> {
        Ok(Self::new(runtime_dir()?.join(format!("game-{pid}.sock"))))
    }

    /// The socket's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Transport for UnixTransport {
    type Connection = UnixStream;
    type Listener = UnixEndpoint;

    fn connect(&self) -> Result<UnixStream> {
        check_private_dir(parent_dir(&self.path)?)?;
        Ok(UnixStream::connect(&self.path)?)
    }

    /// Creates the private folder when it is missing, replaces a stale socket nobody serves,
    /// then binds the socket with mode 0600.
    fn listen(&self) -> Result<UnixEndpoint> {
        ensure_private_dir(parent_dir(&self.path)?)?;
        clear_stale_socket(&self.path)?;
        let listener = UnixListener::bind(&self.path)?;
        let endpoint = UnixEndpoint {
            listener,
            path: self.path.clone(),
        };
        fs::set_permissions(&self.path, Permissions::from_mode(SOCKET_MODE))?;
        Ok(endpoint)
    }
}

/// A served Unix socket; dropping it removes the socket file.
#[derive(Debug)]
pub struct UnixEndpoint {
    listener: UnixListener,
    path: PathBuf,
}

impl UnixEndpoint {
    /// The bound listener, for an async runtime to accept on a duplicate of it
    /// (`UnixListener::try_clone`). Keep the endpoint while serving: dropping it removes the
    /// socket file.
    pub fn listener(&self) -> &UnixListener {
        &self.listener
    }
}

impl Listener for UnixEndpoint {
    type Connection = UnixStream;

    fn accept(&self) -> Result<UnixStream> {
        Ok(self.listener.accept()?.0)
    }
}

impl Drop for UnixEndpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Connection for UnixStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> Result<()> {
        Ok(UnixStream::set_read_timeout(self, timeout)?)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, process,
        sync::atomic::{AtomicU32, Ordering},
        thread,
    };

    use super::*;
    use crate::protocol::Message;

    struct TempRoot {
        root: PathBuf,
    }

    impl TempRoot {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "codehud-unit-{}-{}",
                process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let root = env::temp_dir().join(name);
            fs::create_dir(&root).expect("the temporary folder's name is free");
            Self { root }
        }

        fn dir(&self) -> PathBuf {
            self.root.join(DIR_NAME)
        }

        fn socket(&self) -> PathBuf {
            self.dir().join(APP_SOCKET)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.socket());
            let _ = fs::remove_dir(self.dir());
            let _ = fs::remove_dir(&self.root);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).expect("path exists").mode() & 0o777
    }

    #[test]
    fn test_listen_creates_private_folder_and_socket_then_carries_messages() {
        let temp = TempRoot::new();
        let transport = UnixTransport::new(temp.socket());

        let endpoint = transport.listen().expect("listens");
        let client = thread::spawn(move || {
            let mut connection = transport.connect().expect("connects");
            connection.send(&Message::RelayInterrupt).expect("sends");
            connection.receive().expect("receives")
        });
        let mut server = endpoint.accept().expect("accepts");
        let received = server.receive().expect("receives");
        server
            .send(&Message::RelaySend {
                text: "hi".to_owned(),
            })
            .expect("replies");

        assert_eq!(received, Some(Message::RelayInterrupt));
        assert_eq!(
            client.join().expect("client thread"),
            Some(Message::RelaySend {
                text: "hi".to_owned()
            })
        );
        assert_eq!(mode(&temp.dir()), DIR_MODE);
        assert_eq!(mode(&temp.socket()), SOCKET_MODE);
    }

    #[test]
    fn test_listen_and_connect_refuse_a_folder_others_can_read() {
        let temp = TempRoot::new();
        DirBuilder::new()
            .mode(0o755)
            .create(temp.dir())
            .expect("creates the folder");
        fs::set_permissions(temp.dir(), Permissions::from_mode(0o755)).expect("sets mode");
        let transport = UnixTransport::new(temp.socket());

        assert!(matches!(
            transport.listen(),
            Err(Error::UnsafeSocketDir { .. })
        ));
        assert!(matches!(
            transport.connect(),
            Err(Error::UnsafeSocketDir { .. })
        ));
    }

    #[test]
    fn test_listen_replaces_a_stale_socket() {
        let temp = TempRoot::new();
        ensure_private_dir(&temp.dir()).expect("creates the folder");
        drop(UnixListener::bind(temp.socket()).expect("binds a socket left behind"));
        assert!(temp.socket().exists());

        let endpoint = UnixTransport::new(temp.socket()).listen();

        assert!(endpoint.is_ok());
    }

    #[test]
    fn test_listen_refuses_a_socket_someone_serves() {
        let temp = TempRoot::new();
        let transport = UnixTransport::new(temp.socket());
        let _endpoint = transport.listen().expect("first listen");

        assert!(matches!(
            transport.listen(),
            Err(Error::EndpointInUse { .. })
        ));
    }

    #[test]
    fn test_listen_refuses_a_file_that_is_not_a_socket() {
        let temp = TempRoot::new();
        ensure_private_dir(&temp.dir()).expect("creates the folder");
        fs::write(temp.socket(), b"not a socket").expect("writes a file");

        let result = UnixTransport::new(temp.socket()).listen();

        assert!(matches!(result, Err(Error::NotASocket { .. })));
        assert!(temp.socket().is_file());
    }

    #[test]
    fn test_dropping_the_endpoint_removes_its_socket() {
        let temp = TempRoot::new();
        let endpoint = UnixTransport::new(temp.socket()).listen().expect("listens");
        assert!(temp.socket().exists());

        drop(endpoint);

        assert!(!temp.socket().exists());
    }

    #[test]
    fn test_connect_without_a_server_fails() {
        let temp = TempRoot::new();
        ensure_private_dir(&temp.dir()).expect("creates the folder");

        assert!(matches!(
            UnixTransport::new(temp.socket()).connect(),
            Err(Error::Io(_))
        ));
    }

    #[test]
    fn test_default_endpoints_live_in_the_runtime_folder() {
        let dir = runtime_dir().expect("runtime folder");

        let app = UnixTransport::app().expect("app endpoint");
        let game = UnixTransport::game(4321).expect("game endpoint");

        assert_eq!(app.path(), dir.join("app.sock"));
        assert_eq!(game.path(), dir.join("game-4321.sock"));
        assert!(dir.is_absolute());
    }

    #[test]
    fn test_current_uid_owns_the_folders_it_creates() {
        let temp = TempRoot::new();

        let owner = fs::metadata(&temp.root).expect("folder exists").uid();

        assert_eq!(owner, current_uid());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn test_runtime_folder_sits_in_the_users_own_temporary_folder() {
        let dir = runtime_dir().expect("runtime folder");

        let parent = fs::metadata(dir.parent().expect("has a parent")).expect("parent exists");

        assert!(parent.is_dir());
        assert_eq!(parent.uid(), current_uid());
        assert_eq!(dir.file_name(), Some(DIR_NAME.as_ref()));
    }
}
