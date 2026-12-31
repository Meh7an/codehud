//! The shared-surface presenter: [`SLOT_COUNT`] slots another process opens, drawn into in
//! turn. Each system shares them its own way: IOSurfaces on macOS, Vulkan opaque fds or one
//! memfd on Linux, Direct3D 12 shared handles and fences on Windows. The surface protocol in
//! [`codehud_shared::surface`] tells the game how to open them.
//!
//! Every call that touches the slots must come from the thread that drives the [`Gpu`]: some
//! systems submit their own commands to the queue wgpu uses.

#[cfg(target_os = "linux")]
use std::os::fd::BorrowedFd;

#[cfg(windows)]
use codehud_shared::surface::Command;
use codehud_shared::surface::{ImportCaps, SLOT_COUNT, Size, SurfaceDesc, SurfaceMemory};
#[cfg(target_os = "macos")]
use codehud_shared::transport::mach::SlotPorts;

use crate::{Result, gpu::Gpu};

#[cfg(windows)]
mod dx12;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod metal;

#[cfg(windows)]
use dx12 as backend;
#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(target_os = "macos")]
use metal as backend;

pub(crate) use backend::open_for_game;

/// The slot frame `frame` goes into, as the protocol numbers them.
fn slot_of(frame: u64) -> usize {
    (frame % SLOT_COUNT as u64) as usize
}

/// Which frame may be drawn next and which finished frames the game has not heard of yet.
/// Frames count up from 1; the game reports a frame released once it finished reading it and
/// every older one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SlotRing {
    next: u64,
    released: u64,
    reported: u64,
}

impl SlotRing {
    fn new() -> Self {
        Self {
            next: 1,
            released: 0,
            reported: 0,
        }
    }

    /// The next frame, unless its slot still holds a frame the game has not released.
    fn next_frame(&self) -> Option<u64> {
        (self.next <= self.released + SLOT_COUNT as u64).then_some(self.next)
    }

    fn drawn(&mut self) {
        self.next += 1;
    }

    /// Takes a release report; frames never drawn are ignored.
    fn release(&mut self, frame: u64) {
        self.released = self.released.max(frame.min(self.next - 1));
    }

    /// The newest frame the GPU finished, once: `completed` is the newest it reports.
    fn ready(&mut self, completed: u64) -> Option<u64> {
        let done = completed.min(self.next - 1);
        (done > self.reported).then(|| {
            self.reported = done;
            done
        })
    }

    /// New slots: every slot is free and frames drawn into the old ones are never reported.
    fn renew(&mut self) {
        self.released = self.next - 1;
        self.reported = self.next - 1;
    }
}

/// Slots of one size that a game opens and composites, drawn with
/// [`crate::Renderer::draw_shared`].
pub struct SharedTarget {
    slots: backend::Slots,
    ring: SlotRing,
    size: Size,
    caps: ImportCaps,
    generation: u32,
}

impl SharedTarget {
    /// Slots of `width` by `height` physical px on `gpu` (from [`Gpu::for_game`]) that the game
    /// can open in one of the ways `caps` names.
    ///
    /// # Errors
    /// Returns [`crate::Error::NoSharedMemory`] when the game can open no slot this GPU can
    /// share, and [`crate::Error::Share`] when the system refuses to create them.
    pub fn new(gpu: &Gpu, width: u32, height: u32, caps: ImportCaps) -> Result<Self> {
        let size = Size {
            width: width.max(1),
            height: height.max(1),
        };
        Ok(Self {
            slots: backend::Slots::new(gpu, size, caps)?,
            ring: SlotRing::new(),
            size,
            caps,
            generation: 1,
        })
    }

    /// The slots' size in physical px.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.size.width, self.size.height)
    }

    /// Counts up each time the slots are made again.
    #[must_use]
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Makes the slots again at `width` by `height` when that is a new size; send the game the
    /// new surface then.
    ///
    /// # Errors
    /// Returns the errors of [`SharedTarget::new`]; the old slots stay on failure.
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<()> {
        let size = Size {
            width: width.max(1),
            height: height.max(1),
        };
        if size != self.size {
            self.slots = backend::Slots::new(gpu, size, self.caps)?;
            self.size = size;
            self.generation += 1;
            self.ring.renew();
        }
        Ok(())
    }

    /// Takes the game's report that it finished reading `frame` and every older frame.
    pub fn release(&mut self, frame: u64) {
        self.ring.release(frame);
    }

    /// The newest frame the GPU finished since the last call, for `Command::Ready`.
    pub fn poll_ready(&mut self, gpu: &Gpu) -> Option<u64> {
        let completed = self.slots.completed(gpu);
        self.ring.ready(completed)
    }

    pub(crate) fn next_frame(&mut self) -> Option<u64> {
        self.ring.release(self.slots.released());
        self.ring.next_frame()
    }

    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        self.slots.format()
    }

    pub(crate) fn view(&self, frame: u64) -> wgpu::TextureView {
        self.slots.view(slot_of(frame))
    }

    /// Takes the slot back from the game, right before the frame's commands are submitted.
    pub(crate) fn begin(&mut self, gpu: &Gpu, frame: u64) -> Result<()> {
        self.slots.begin(gpu, slot_of(frame))
    }

    /// Records what must follow the frame's drawing in the same commands.
    pub(crate) fn record(&self, encoder: &mut wgpu::CommandEncoder, frame: u64) {
        self.slots.record(encoder, slot_of(frame));
    }

    /// Hands the slot to the game, right after the frame's commands are submitted.
    pub(crate) fn finish(&mut self, gpu: &Gpu, frame: u64) -> Result<()> {
        self.ring.drawn();
        self.slots.finish(gpu, slot_of(frame), frame)
    }

    fn desc(&self, plate_pid: u32, memory: SurfaceMemory) -> SurfaceDesc {
        SurfaceDesc {
            plate_pid,
            size: self.size,
            format: self.slots.slot_format(),
            generation: self.generation,
            memory,
        }
    }

    /// The surface to send the game (`Command::Surface`) from the plate `plate_pid`, with
    /// [`SharedTarget::fds`] beside it on Linux; on macOS the game asks the plate's Mach
    /// service for the slots, which [`SharedTarget::slot_ports`] answers.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[must_use]
    pub fn surface(&self, plate_pid: u32) -> SurfaceDesc {
        self.desc(plate_pid, self.slots.memory())
    }

    /// The descriptors to send beside the surface, in the order it names them.
    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn fds(&self) -> Vec<BorrowedFd<'_>> {
        self.slots.fds()
    }

    /// One new send right per slot and the generation, for the plate's Mach service.
    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn slot_ports(&self) -> SlotPorts {
        (self.slots.ports(), self.generation)
    }

    /// The surface and fences to send the game process `game_pid`, from the plate `plate_pid`,
    /// with every handle duplicated into the game.
    ///
    /// # Errors
    /// Returns [`crate::Error::Transport`] when the game process cannot take the handles.
    #[cfg(windows)]
    pub fn surface_for(&self, plate_pid: u32, game_pid: u32) -> Result<(SurfaceDesc, Command)> {
        let (memory, fences) = self.slots.handles_for(game_pid)?;
        Ok((self.desc(plate_pid, memory), fences))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(ring: &mut SlotRing) -> Option<u64> {
        let frame = ring.next_frame()?;
        ring.drawn();
        Some(frame)
    }

    #[test]
    fn test_slot_ring_offers_one_frame_per_slot_until_the_game_releases() {
        let mut ring = SlotRing::new();

        let frames: Vec<Option<u64>> = (0..4).map(|_| drawn(&mut ring)).collect();

        assert_eq!(frames, [Some(1), Some(2), Some(3), None]);
    }

    #[test]
    fn test_slot_ring_release_frees_the_oldest_slot() {
        let mut ring = SlotRing::new();
        (0..3).for_each(|_| {
            drawn(&mut ring);
        });

        ring.release(1);

        assert_eq!(drawn(&mut ring), Some(4));
        assert_eq!(slot_of(4), slot_of(1));
        assert_eq!(ring.next_frame(), None);
    }

    #[test]
    fn test_slot_ring_ignores_releases_of_frames_never_drawn() {
        let mut ring = SlotRing::new();
        drawn(&mut ring);

        ring.release(40);

        assert_eq!(ring.released, 1);
    }

    #[test]
    fn test_slot_ring_reports_each_finished_frame_once() {
        let mut ring = SlotRing::new();
        drawn(&mut ring);
        drawn(&mut ring);

        let first = ring.ready(2);
        let again = ring.ready(2);
        let beyond = ring.ready(9);

        assert_eq!(first, Some(2));
        assert_eq!(again, None);
        assert_eq!(beyond, None);
    }

    #[test]
    fn test_slot_ring_renew_frees_every_slot_and_drops_old_frames() {
        let mut ring = SlotRing::new();
        (0..3).for_each(|_| {
            drawn(&mut ring);
        });

        ring.renew();

        assert_eq!(ring.ready(3), None);
        let frames: Vec<Option<u64>> = (0..4).map(|_| drawn(&mut ring)).collect();
        assert_eq!(frames, [Some(4), Some(5), Some(6), None]);
    }
}
