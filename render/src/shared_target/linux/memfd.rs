//! The CPU copy: each frame is drawn into one texture, read back and written into its slot of a
//! memfd holding the three slots back to back, tightly packed, which the game uploads.

use std::{
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
    ptr::{self, NonNull},
};

use codehud_shared::surface::{SLOT_COUNT, Size};

use super::FORMAT;
use crate::{Error, Result, gpu::Gpu, target::Readback};

fn os_error(call: &str) -> Error {
    Error::Share(format!("{call}: {}", io::Error::last_os_error()))
}

/// The memfd mapped into this process.
struct Mapping {
    fd: OwnedFd,
    address: NonNull<u8>,
    len: usize,
}

impl Mapping {
    fn new(len: usize) -> Result<Self> {
        // SAFETY: a static C name and plain flags.
        let raw = unsafe { libc::memfd_create(c"codehud-slots".as_ptr(), libc::MFD_CLOEXEC) };
        if raw < 0 {
            return Err(os_error("memfd_create"));
        }
        // SAFETY: memfd_create returned a new descriptor this process owns.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let size =
            libc::off_t::try_from(len).map_err(|_| Error::Share("slots too large".into()))?;
        // SAFETY: sizes the memfd this process owns.
        if unsafe { libc::ftruncate(fd.as_raw_fd(), size) } != 0 {
            return Err(os_error("ftruncate"));
        }
        // SAFETY: maps the whole memfd shared, readable and writable; the mapping lives until
        // drop.
        let address = unsafe {
            libc::mmap(
                ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(os_error("mmap"));
        }
        let address = NonNull::new(address.cast()).ok_or_else(|| os_error("mmap"))?;
        Ok(Self { fd, address, len })
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the mapping is `len` bytes, writable, and only this value hands it out.
        unsafe { std::slice::from_raw_parts_mut(self.address.as_ptr(), self.len) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: unmaps exactly what `new` mapped.
        unsafe { libc::munmap(self.address.as_ptr().cast(), self.len) };
    }
}

/// The texture frames are drawn into, its readback and the shared memfd.
pub(crate) struct MemSlots {
    stage: wgpu::Texture,
    readback: Readback,
    mapping: Mapping,
    slot_bytes: usize,
    completed: u64,
}

impl MemSlots {
    pub(crate) fn new(gpu: &Gpu, size: Size) -> Result<Self> {
        let stage = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shared stage"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let slot_bytes = size.width as usize * size.height as usize * 4;
        Ok(Self {
            stage,
            readback: Readback::new(gpu, size.width, size.height),
            mapping: Mapping::new(slot_bytes * SLOT_COUNT)?,
            slot_bytes,
            completed: 0,
        })
    }

    pub(crate) fn slot_bytes(&self) -> u64 {
        self.slot_bytes as u64
    }

    pub(crate) fn fds(&self) -> Vec<BorrowedFd<'_>> {
        vec![self.mapping.fd.as_fd()]
    }

    pub(crate) fn view(&self) -> wgpu::TextureView {
        self.stage
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub(crate) fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        self.readback.record(encoder, &self.stage);
    }

    /// Waits for the frame and writes it into its slot.
    pub(crate) fn finish(&mut self, gpu: &Gpu, slot: usize, frame: u64) -> Result<()> {
        let row_bytes = self.stage.width() as usize * 4;
        let start = slot * self.slot_bytes;
        let target = &mut self.mapping.bytes()[start..start + self.slot_bytes];
        self.readback.read_rows(gpu, |index, row| {
            target[index * row_bytes..(index + 1) * row_bytes].copy_from_slice(row);
        })?;
        self.completed = frame;
        Ok(())
    }

    pub(crate) fn completed(&self) -> u64 {
        self.completed
    }
}
