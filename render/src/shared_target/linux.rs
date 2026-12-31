//! Linux: three Vulkan images exported as opaque fds when the plate draws on the game's GPU,
//! else one memfd the slots are copied into.

mod memfd;
mod vulkan;

use std::os::fd::BorrowedFd;

use ash::vk;
use codehud_shared::surface::{GpuId, ImportCaps, Size, SlotFormat, SurfaceMemory};

use crate::{
    Error, Result,
    gpu::{Gpu, block_on},
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The Vulkan adapter whose device UUID is the game's, with external memory when it has it;
/// else any adapter, which shares by the CPU copy.
pub(crate) fn open_for_game(game: GpuId) -> Result<Gpu> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(descriptor);
    let matching = match game {
        GpuId::Uuid(uuid) => block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN))
            .into_iter()
            .find(|adapter| device_uuid(adapter) == Some(uuid)),
        _ => None,
    };
    if let Some(adapter) = matching {
        let features = adapter.features() & wgpu::Features::VULKAN_EXTERNAL_MEMORY_FD;
        return Gpu::with_adapter(instance, adapter, features);
    }
    let adapter = Gpu::request_adapter(&instance, None)?;
    Gpu::with_adapter(instance, adapter, wgpu::Features::empty())
}

/// The adapter's Vulkan `deviceUUID`.
fn device_uuid(adapter: &wgpu::Adapter) -> Option<[u8; 16]> {
    // SAFETY: only reads the physical device's properties.
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }?;
    let instance = hal.shared_instance().raw_instance();
    let mut id = vk::PhysicalDeviceIDProperties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
    // SAFETY: the physical device belongs to this instance and the chain lives for the call.
    unsafe { instance.get_physical_device_properties2(hal.raw_physical_device(), &mut properties) };
    Some(id.device_uuid)
}

/// The slots in whichever memory the GPU and the game share.
pub(crate) enum Slots {
    Fd(Box<vulkan::FdSlots>),
    Mem(memfd::MemSlots),
}

impl Slots {
    pub(crate) fn new(gpu: &Gpu, size: Size, caps: ImportCaps) -> Result<Self> {
        let exportable = gpu
            .device
            .features()
            .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_FD);
        if exportable && caps.contains(ImportCaps::OPAQUE_FD) {
            Ok(Self::Fd(Box::new(vulkan::FdSlots::new(gpu, size)?)))
        } else if caps.contains(ImportCaps::MEMFD) {
            Ok(Self::Mem(memfd::MemSlots::new(gpu, size)?))
        } else {
            Err(Error::NoSharedMemory)
        }
    }

    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        FORMAT
    }

    pub(crate) fn slot_format(&self) -> SlotFormat {
        SlotFormat::Rgba8Unorm
    }

    pub(crate) fn memory(&self) -> SurfaceMemory {
        match self {
            Self::Fd(slots) => SurfaceMemory::OpaqueFd {
                slot_bytes: slots.slot_bytes(),
            },
            Self::Mem(slots) => SurfaceMemory::MemFd {
                slot_bytes: slots.slot_bytes(),
            },
        }
    }

    pub(crate) fn fds(&self) -> Vec<BorrowedFd<'_>> {
        match self {
            Self::Fd(slots) => slots.fds(),
            Self::Mem(slots) => slots.fds(),
        }
    }

    pub(crate) fn view(&self, slot: usize) -> wgpu::TextureView {
        match self {
            Self::Fd(slots) => slots.view(slot),
            Self::Mem(slots) => slots.view(),
        }
    }

    pub(crate) fn begin(&mut self, _gpu: &Gpu, slot: usize) -> Result<()> {
        match self {
            Self::Fd(slots) => slots.begin(slot),
            Self::Mem(_) => Ok(()),
        }
    }

    pub(crate) fn record(&self, encoder: &mut wgpu::CommandEncoder, _slot: usize) {
        match self {
            Self::Fd(_) => {}
            Self::Mem(slots) => slots.record(encoder),
        }
    }

    pub(crate) fn finish(&mut self, gpu: &Gpu, slot: usize, frame: u64) -> Result<()> {
        match self {
            Self::Fd(slots) => slots.finish(slot, frame),
            Self::Mem(slots) => slots.finish(gpu, slot, frame),
        }
    }

    pub(crate) fn completed(&mut self, _gpu: &Gpu) -> u64 {
        match self {
            Self::Fd(slots) => slots.completed(),
            Self::Mem(slots) => slots.completed(),
        }
    }

    pub(crate) fn released(&self) -> u64 {
        0
    }
}
