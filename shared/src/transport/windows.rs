//! Handles from the plate to the game on Windows: the plate duplicates its shared texture and
//! fence handles into the game process and sends their values there in the surface frames.

use std::{
    ffi::c_void,
    io,
    os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr,
};

use crate::Result;

const PROCESS_DUP_HANDLE: u32 = 0x0040;
const DUPLICATE_CLOSE_SOURCE: u32 = 0x1;
const DUPLICATE_SAME_ACCESS: u32 = 0x2;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> RawHandle;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
    fn DuplicateHandle(
        source_process: RawHandle,
        source: RawHandle,
        target_process: RawHandle,
        target: *mut RawHandle,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
}

fn close_in(process: &OwnedHandle, handle: RawHandle) {
    // SAFETY: closes a handle this process put into `process`; the target pointer may be null
    // with DUPLICATE_CLOSE_SOURCE.
    unsafe {
        DuplicateHandle(
            process.as_raw_handle(),
            handle,
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            0,
            DUPLICATE_CLOSE_SOURCE,
        );
    }
}

/// Duplicates `handles` into the process `pid` with the same access and returns their values
/// in that process, in order. On failure none of them stays open there.
///
/// # Errors
/// Returns [`crate::Error::Io`] when the process cannot be opened for duplicating handles or a
/// handle cannot be duplicated.
pub fn duplicate_into(pid: u32, handles: &[BorrowedHandle<'_>]) -> Result<Vec<u64>> {
    // SAFETY: OpenProcess takes plain values and returns null on failure.
    let raw = unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: a non-null handle OpenProcess just returned, owned by nobody else.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut values: Vec<RawHandle> = Vec::with_capacity(handles.len());
    for handle in handles {
        let mut target: RawHandle = ptr::null_mut::<c_void>();
        // SAFETY: both process handles are valid, `handle` is borrowed for the call and
        // `target` is a valid out pointer.
        let done = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                handle.as_raw_handle(),
                process.as_raw_handle(),
                &raw mut target,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if done == 0 {
            let error = io::Error::last_os_error();
            values
                .into_iter()
                .for_each(|value| close_in(&process, value));
            return Err(error.into());
        }
        values.push(target);
    }
    Ok(values.into_iter().map(|value| value as u64).collect())
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{File, OpenOptions},
        io::{Read, Seek, Write},
        os::windows::io::AsHandle,
        process,
    };

    use super::*;

    #[test]
    fn test_duplicate_into_this_process_gives_a_working_handle() {
        let path = std::env::temp_dir().join(format!("codehud-dup-{}", process::id()));
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .expect("creates a file");
        file.write_all(b"slot").expect("writes");

        let values = duplicate_into(process::id(), &[file.as_handle()]).expect("duplicates");
        // SAFETY: a handle this process just received from DuplicateHandle, owned here alone.
        let mut copy = File::from(unsafe { OwnedHandle::from_raw_handle(values[0] as RawHandle) });
        copy.rewind().expect("rewinds");
        let mut text = String::new();
        copy.read_to_string(&mut text).expect("reads");
        drop((file, copy));
        let _ = std::fs::remove_file(&path);

        assert_eq!(text, "slot");
    }

    #[test]
    fn test_duplicate_into_a_missing_process_fails() {
        let file = File::open(std::env::current_exe().expect("test binary")).expect("opens");

        let result = duplicate_into(0, &[file.as_handle()]);

        assert!(result.is_err());
    }
}
