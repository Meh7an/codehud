//! The Unix domain socket transport, on macOS and Linux.
//!
//! Sockets live in a folder private to the user: on macOS `codehud/` in the per-user temporary
//! folder the system gives (the usual `$TMPDIR`), on Linux `$XDG_RUNTIME_DIR/codehud/`, else
//! `codehud-<uid>/` in the temporary folder. The folder must be owned by the user with mode 0700,
//! and each socket gets mode 0600.

#[cfg(not(target_os = "macos"))]
use std::env;
use std::{
    ffi::{c_int, c_uint, c_void},
    fs::{self, DirBuilder, Permissions},
    io, mem,
    os::{
        fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
        unix::{
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    ptr,
    time::Duration,
};

use super::{Connection, Listener, Transport};
use crate::{Error, Result, surface::SLOT_COUNT};

const DIR_NAME: &str = "codehud";
const APP_SOCKET: &str = "app.sock";
const DIR_MODE: u32 = 0o700;
const SOCKET_MODE: u32 = 0o600;
#[cfg(target_os = "macos")]
const PATH_BUF_LEN: usize = 1024;
#[cfg(target_os = "linux")]
const SEND_FLAGS: c_int = libc::MSG_NOSIGNAL;
#[cfg(not(target_os = "linux"))]
const SEND_FLAGS: c_int = 0;
#[cfg(target_os = "linux")]
const RECEIVE_FLAGS: c_int = libc::MSG_CMSG_CLOEXEC;
#[cfg(not(target_os = "linux"))]
const RECEIVE_FLAGS: c_int = 0;

#[cfg(target_os = "linux")]
type ControlLen = libc::size_t;
#[cfg(not(target_os = "linux"))]
type ControlLen = libc::socklen_t;

/// The most file descriptors one frame carries: one per slot.
pub const MAX_FDS: usize = SLOT_COUNT;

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

/// Room for one `SCM_RIGHTS` message, aligned as the kernel's control headers need.
struct ControlBuffer(Vec<u64>);

impl ControlBuffer {
    fn new(fds: usize) -> Self {
        let space = control_space(fds);
        Self(vec![0; space.div_ceil(mem::size_of::<u64>())])
    }

    fn as_mut_ptr(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

fn fd_bytes(fds: usize) -> c_uint {
    c_uint::try_from(fds * mem::size_of::<c_int>()).unwrap_or(c_uint::MAX)
}

fn control_space(fds: usize) -> usize {
    // SAFETY: CMSG_SPACE only computes a length.
    unsafe { libc::CMSG_SPACE(fd_bytes(fds)) as usize }
}

fn empty_header() -> libc::msghdr {
    // SAFETY: an all-zero msghdr is a valid header with no name, data or control.
    unsafe { mem::zeroed() }
}

/// Sends `bytes` on `stream` with `fds` beside them as `SCM_RIGHTS`; the peer reads both with
/// [`receive_with_fds`]. The descriptors stay open in this process.
///
/// # Errors
/// Returns [`Error::Io`] when `bytes` is empty while `fds` is not (descriptors need at least one
/// byte to travel with), when there are more than [`MAX_FDS`], or when the system refuses the
/// message.
pub fn send_with_fds(stream: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) -> Result<()> {
    if fds.len() > MAX_FDS || (bytes.is_empty() && !fds.is_empty()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file descriptors need one to three of them and at least one byte",
        )
        .into());
    }
    let mut control = ControlBuffer::new(fds.len());
    let mut sent = 0;
    while sent < bytes.len() {
        let rest = &bytes[sent..];
        let mut iov = libc::iovec {
            iov_base: rest.as_ptr().cast_mut().cast(),
            iov_len: rest.len(),
        };
        let mut header = empty_header();
        header.msg_iov = &raw mut iov;
        header.msg_iovlen = 1;
        if sent == 0 && !fds.is_empty() {
            header.msg_control = control.as_mut_ptr();
            header.msg_controllen = control_space(fds.len()) as ControlLen;
            // SAFETY: the header's control area is `control`, large enough for one header and
            // `fds.len()` descriptors, so the first header and its data stay inside it.
            unsafe {
                let cmsg = libc::CMSG_FIRSTHDR(&raw const header);
                (*cmsg).cmsg_level = libc::SOL_SOCKET;
                (*cmsg).cmsg_type = libc::SCM_RIGHTS;
                (*cmsg).cmsg_len = libc::CMSG_LEN(fd_bytes(fds.len())) as ControlLen;
                let data = libc::CMSG_DATA(cmsg).cast::<c_int>();
                for (index, fd) in fds.iter().enumerate() {
                    ptr::write_unaligned(data.add(index), fd.as_raw_fd());
                }
            }
        }
        // SAFETY: the header points at `iov` and `control`, both alive for the call.
        let written = unsafe { libc::sendmsg(stream.as_raw_fd(), &raw const header, SEND_FLAGS) };
        match usize::try_from(written) {
            Ok(written) => sent += written,
            Err(_) => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error.into());
                }
            }
        }
    }
    Ok(())
}

/// Takes every descriptor of the `SCM_RIGHTS` messages in `header`'s control area.
///
/// # Safety
/// `header` must be the header of a `recvmsg` call that just returned, with its control area
/// still alive.
unsafe fn take_fds(header: &libc::msghdr, fds: &mut Vec<OwnedFd>) {
    // SAFETY: the caller passes a header the kernel just filled; each control header it reaches
    // lies inside the control area, and SCM_RIGHTS data holds `c_int` descriptors this process
    // now owns.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(header);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let data_len = (*cmsg).cmsg_len as libc::size_t - libc::CMSG_LEN(0) as libc::size_t;
                let data = libc::CMSG_DATA(cmsg).cast::<c_int>();
                for index in 0..data_len / mem::size_of::<c_int>() {
                    let fd = OwnedFd::from_raw_fd(ptr::read_unaligned(data.add(index)));
                    #[cfg(not(target_os = "linux"))]
                    libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
                    fds.push(fd);
                }
            }
            cmsg = libc::CMSG_NXTHDR(header, cmsg);
        }
    }
}

/// Fills `buf` from `stream` and takes the descriptors sent beside those bytes. Returns `None`
/// when the peer closed the socket before the first byte.
///
/// # Errors
/// Returns [`Error::Io`] when reading fails, when the peer closes the socket inside `buf`, or
/// when more than [`MAX_FDS`] descriptors arrive (those received are closed).
pub fn receive_with_fds(stream: &UnixStream, buf: &mut [u8]) -> Result<Option<Vec<OwnedFd>>> {
    let mut control = ControlBuffer::new(MAX_FDS);
    let mut fds = Vec::new();
    let mut filled = 0;
    while filled < buf.len() {
        let rest = &mut buf[filled..];
        let mut iov = libc::iovec {
            iov_base: rest.as_mut_ptr().cast(),
            iov_len: rest.len(),
        };
        let mut header = empty_header();
        header.msg_iov = &raw mut iov;
        header.msg_iovlen = 1;
        header.msg_control = control.as_mut_ptr();
        header.msg_controllen = control_space(MAX_FDS) as ControlLen;
        // SAFETY: the header points at `iov` and `control`, both alive for the call.
        let read = unsafe { libc::recvmsg(stream.as_raw_fd(), &raw mut header, RECEIVE_FLAGS) };
        let Ok(read) = usize::try_from(read) else {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error.into());
        };
        // SAFETY: `header` belongs to the recvmsg call that just returned.
        unsafe { take_fds(&header, &mut fds) };
        if header.msg_flags & libc::MSG_CTRUNC != 0 {
            return Err(
                io::Error::other("more file descriptors arrived than a frame carries").into(),
            );
        }
        if read == 0 {
            if filled == 0 && fds.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        filled += read;
    }
    Ok(Some(fds))
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        os::fd::AsFd,
        process,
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

    fn file_with(temp: &TempRoot, name: &str, text: &str) -> fs::File {
        let path = temp.root.join(name);
        fs::write(&path, text).expect("writes the file");
        let file = fs::File::open(&path).expect("opens the file");
        fs::remove_file(&path).expect("unlinks the file");
        file
    }

    fn read_all(fd: OwnedFd) -> String {
        let mut text = String::new();
        io::Read::read_to_string(&mut fs::File::from(fd), &mut text).expect("reads");
        text
    }

    #[test]
    fn test_send_with_fds_delivers_the_bytes_and_open_descriptors() {
        let temp = TempRoot::new();
        let (sender, receiver) = UnixStream::pair().expect("a socket pair");
        let first = file_with(&temp, "first", "slot one");
        let second = file_with(&temp, "second", "slot two");
        let frame = [7_u8; 64];

        send_with_fds(&sender, &frame, &[first.as_fd(), second.as_fd()]).expect("sends");
        let mut received = [0_u8; 64];
        let fds = receive_with_fds(&receiver, &mut received)
            .expect("receives")
            .expect("a frame");

        assert_eq!(received, frame);
        let texts: Vec<String> = fds.into_iter().map(read_all).collect();
        assert_eq!(texts, ["slot one", "slot two"]);
    }

    #[test]
    fn test_receive_with_fds_reads_frames_sent_without_descriptors() {
        let (sender, receiver) = UnixStream::pair().expect("a socket pair");

        send_with_fds(&sender, &[1, 2, 3, 4], &[]).expect("sends");
        let mut received = [0_u8; 4];
        let fds = receive_with_fds(&receiver, &mut received).expect("receives");

        assert_eq!(received, [1, 2, 3, 4]);
        assert!(fds.is_some_and(|fds| fds.is_empty()));
    }

    #[test]
    fn test_receive_with_fds_after_the_peer_closes_returns_none() {
        let (sender, receiver) = UnixStream::pair().expect("a socket pair");
        drop(sender);

        let mut received = [0_u8; 64];

        assert!(matches!(
            receive_with_fds(&receiver, &mut received),
            Ok(None)
        ));
    }

    #[test]
    fn test_send_with_fds_refuses_descriptors_without_bytes() {
        let temp = TempRoot::new();
        let (sender, _receiver) = UnixStream::pair().expect("a socket pair");
        let file = file_with(&temp, "lonely", "x");

        let result = send_with_fds(&sender, &[], &[file.as_fd()]);

        assert!(matches!(result, Err(Error::Io(_))));
    }
}
