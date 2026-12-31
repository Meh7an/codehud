//! macOS: three BGRA IOSurfaces wrapped as Metal textures. The game gets their Mach ports from
//! the plate's service and reads a slot once `Command::Ready` names its frame.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use codehud_shared::{
    surface::{GpuId, ImportCaps, SLOT_COUNT, Size, SlotFormat, SurfaceMemory},
    transport::mach::MachPort,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString};
use objc2_io_surface::{
    IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceBytesPerRow, kIOSurfaceHeight,
    kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};

use crate::{Error, Result, gpu::Gpu};

/// `'BGRA'`.
const PIXEL_FORMAT_BGRA: i32 = 0x4247_5241;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// The default Metal device: games on macOS send no GPU id.
pub(crate) fn open_for_game(_game: GpuId) -> Result<Gpu> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::METAL;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = Gpu::request_adapter(&instance, None)?;
    Gpu::with_adapter(instance, adapter, wgpu::Features::empty())
}

fn create_surface(size: Size) -> Result<CFRetained<IOSurfaceRef>> {
    // SAFETY: the keys are IOSurface framework constants.
    let keys: [&CFString; 5] = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfaceBytesPerRow,
            kIOSurfacePixelFormat,
        ]
    };
    let row = IOSurfaceRef::align_property(keys[3], size.width as usize * 4);
    let values = [
        CFNumber::new_i32(size.width as i32),
        CFNumber::new_i32(size.height as i32),
        CFNumber::new_i32(4),
        CFNumber::new_i64(row as i64),
        CFNumber::new_i32(PIXEL_FORMAT_BGRA),
    ];
    let values: Vec<&CFNumber> = values.iter().map(|value| &**value).collect();
    let properties = CFDictionary::from_slices(&keys, &values);
    // SAFETY: a dictionary of the documented IOSurface property types.
    unsafe { IOSurfaceRef::new(properties.as_opaque()) }
        .ok_or_else(|| Error::Share("IOSurfaceCreate refused the slot".to_owned()))
}

fn wrap_surface(gpu: &Gpu, surface: &IOSurfaceRef, size: Size) -> Result<wgpu::Texture> {
    // SAFETY: the raw device only creates one texture, before wgpu sees it.
    let hal = unsafe { gpu.device.as_hal::<wgpu::hal::api::Metal>() }
        .ok_or_else(|| Error::Share("the device is not Metal".to_owned()))?;
    // SAFETY: a plain 2D descriptor matching the IOSurface.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::BGRA8Unorm,
            size.width as usize,
            size.height as usize,
            false,
        )
    };
    descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
    let raw = hal
        .raw_device()
        .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
        .ok_or_else(|| Error::Share("Metal refused the IOSurface texture".to_owned()))?;
    drop(hal);
    let extent = wgpu::hal::CopyExtent {
        width: size.width,
        height: size.height,
        depth: 1,
    };
    // SAFETY: `raw` was made on this device with this format, type and size.
    let hal_texture = unsafe {
        wgpu::hal::metal::Device::texture_from_raw(
            raw,
            FORMAT,
            MTLTextureType::Type2D,
            1,
            1,
            extent,
            None,
        )
    };
    let descriptor = wgpu::TextureDescriptor {
        label: Some("shared slot"),
        size: wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    };
    // SAFETY: the texture follows `descriptor` and belongs to this device; every frame clears
    // it before drawing.
    Ok(unsafe {
        gpu.device.create_texture_from_hal::<wgpu::hal::api::Metal>(
            hal_texture,
            &descriptor,
            wgpu::TextureUses::UNINITIALIZED,
        )
    })
}

/// The IOSurfaces and the newest frame the GPU finished.
pub(crate) struct Slots {
    surfaces: Vec<CFRetained<IOSurfaceRef>>,
    textures: Vec<wgpu::Texture>,
    completed: Arc<AtomicU64>,
}

impl Slots {
    pub(crate) fn new(gpu: &Gpu, size: Size, caps: ImportCaps) -> Result<Self> {
        if !caps.contains(ImportCaps::IOSURFACE) {
            return Err(Error::NoSharedMemory);
        }
        let surfaces = (0..SLOT_COUNT)
            .map(|_| create_surface(size))
            .collect::<Result<Vec<_>>>()?;
        let textures = surfaces
            .iter()
            .map(|surface| wrap_surface(gpu, surface, size))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            surfaces,
            textures,
            completed: Arc::new(AtomicU64::new(0)),
        })
    }

    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        FORMAT
    }

    pub(crate) fn slot_format(&self) -> SlotFormat {
        SlotFormat::Bgra8Unorm
    }

    pub(crate) fn memory(&self) -> SurfaceMemory {
        SurfaceMemory::IoSurface
    }

    pub(crate) fn view(&self, slot: usize) -> wgpu::TextureView {
        self.textures[slot].create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub(crate) fn begin(&mut self, _gpu: &Gpu, _slot: usize) -> Result<()> {
        Ok(())
    }

    pub(crate) fn record(&self, _encoder: &mut wgpu::CommandEncoder, _slot: usize) {}

    pub(crate) fn finish(&mut self, gpu: &Gpu, _slot: usize, frame: u64) -> Result<()> {
        let completed = Arc::clone(&self.completed);
        gpu.queue.on_submitted_work_done(move || {
            completed.fetch_max(frame, Ordering::Release);
        });
        Ok(())
    }

    pub(crate) fn completed(&mut self, gpu: &Gpu) -> u64 {
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        self.completed.load(Ordering::Acquire)
    }

    pub(crate) fn released(&self) -> u64 {
        0
    }

    /// One new send right per slot, which the plate's Mach service moves to the game.
    pub(crate) fn ports(&self) -> [MachPort; SLOT_COUNT] {
        std::array::from_fn(|slot| self.surfaces[slot].create_mach_port())
    }
}
