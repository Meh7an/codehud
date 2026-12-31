//! Windows: three shared Direct3D 12 textures and two shared fences on the game's adapter
//! (M0.8). wgpu draws each frame into one stage texture; the plate's own command list copies it
//! into the frame's slot on wgpu's queue and signals the ready fence with the frame number. The
//! game signals the release fence with the newest frame it finished reading.

use std::{
    mem::{self, ManuallyDrop},
    os::windows::io::{AsHandle, FromRawHandle, OwnedHandle},
};

use codehud_shared::{
    surface::{Command, GpuId, ImportCaps, SLOT_COUNT, Size, SlotFormat, SurfaceMemory},
    transport::windows::duplicate_into,
};
use windows::{
    Win32::{
        Foundation::{GENERIC_ALL, HANDLE},
        Graphics::{
            Direct3D12::{
                D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_SHARED, D3D12_HEAP_FLAG_SHARED,
                D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_BARRIER,
                D3D12_RESOURCE_BARRIER_0, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                D3D12_RESOURCE_BARRIER_FLAG_NONE, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATES,
                D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_TEXTURE_LAYOUT_UNKNOWN,
                ID3D12CommandAllocator, ID3D12CommandQueue, ID3D12Device, ID3D12DeviceChild,
                ID3D12Fence, ID3D12GraphicsCommandList, ID3D12Resource,
            },
            Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC},
        },
    },
    core::{Interface, PCWSTR, Param},
};

use crate::{
    Error, Result,
    gpu::{Gpu, block_on},
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn d3d(call: &'static str) -> impl FnOnce(windows::core::Error) -> Error {
    move |error| Error::Share(format!("{call}: {error}"))
}

fn not_dx12() -> Error {
    Error::Share("the device is not Direct3D 12".to_owned())
}

/// The Direct3D 12 adapter with the game's LUID; the default one when the game sent none.
pub(crate) fn open_for_game(game: GpuId) -> Result<Gpu> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::DX12;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = match game {
        GpuId::Luid { low, high } => block_on(instance.enumerate_adapters(wgpu::Backends::DX12))
            .into_iter()
            .find(|adapter| luid(adapter) == Some((low, high)))
            .ok_or(Error::NoGameAdapter)?,
        _ => Gpu::request_adapter(&instance, None)?,
    };
    Gpu::with_adapter(instance, adapter, wgpu::Features::empty())
}

/// The adapter's LUID.
fn luid(adapter: &wgpu::Adapter) -> Option<(u32, i32)> {
    // SAFETY: only reads the adapter's description.
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Dx12>() }?;
    // SAFETY: a live DXGI adapter.
    let description = unsafe { hal.raw_adapter().GetDesc1() }.ok()?;
    Some((
        description.AdapterLuid.LowPart,
        description.AdapterLuid.HighPart,
    ))
}

fn transition(
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: borrows the interface pointer without a reference count, which the
                // ManuallyDrop never releases; `resource` outlives the barrier's use.
                pResource: unsafe { mem::transmute_copy(resource) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

fn shared_handle(
    device: &ID3D12Device,
    object: impl Param<ID3D12DeviceChild>,
) -> Result<OwnedHandle> {
    // SAFETY: makes an NT handle for a shared object of this device.
    let handle = unsafe { device.CreateSharedHandle(object, None, GENERIC_ALL.0, PCWSTR::null()) }
        .map_err(d3d("CreateSharedHandle"))?;
    // SAFETY: a new handle this process owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// One shared texture with the command list that copies a frame into it.
struct Slot {
    resource: ID3D12Resource,
    handle: OwnedHandle,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    /// The last frame copied in, whose ready value frees the allocator.
    frame: u64,
}

impl Slot {
    fn new(device: &ID3D12Device, description: &D3D12_RESOURCE_DESC) -> Result<Self> {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: valid heap and resource descriptions and an out pointer.
        unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_SHARED,
                description,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )
        }
        .map_err(d3d("CreateCommittedResource"))?;
        let resource = resource.ok_or_else(|| Error::Share("no shared texture".to_owned()))?;
        let handle = shared_handle(device, &resource)?;
        // SAFETY: plain creation calls on a live device.
        let allocator: ID3D12CommandAllocator =
            unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) }
                .map_err(d3d("CreateCommandAllocator"))?;
        // SAFETY: as above; the list starts open and is closed at once.
        let list: ID3D12GraphicsCommandList = unsafe {
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
        }
        .map_err(d3d("CreateCommandList"))?;
        // SAFETY: closes the new, empty list.
        unsafe { list.Close() }.map_err(d3d("Close"))?;
        Ok(Self {
            resource,
            handle,
            allocator,
            list,
            frame: 0,
        })
    }
}

/// The shared slots and fences, the stage texture and wgpu's queue.
pub(crate) struct Slots {
    slots: Vec<Slot>,
    ready: ID3D12Fence,
    ready_handle: OwnedHandle,
    release: ID3D12Fence,
    release_handle: OwnedHandle,
    queue: ID3D12CommandQueue,
    stage_raw: ID3D12Resource,
    stage: wgpu::Texture,
    slot_bytes: u64,
    last: u64,
}

impl Slots {
    pub(crate) fn new(gpu: &Gpu, size: Size, caps: ImportCaps) -> Result<Self> {
        if !caps.contains(ImportCaps::DXGI_SHARED) {
            return Err(Error::NoSharedMemory);
        }
        // SAFETY: the raw device and queue make and run the plate's own objects, on the thread
        // that drives wgpu.
        let device = unsafe { gpu.device.as_hal::<wgpu::hal::api::Dx12>() }
            .map(|hal| hal.raw_device().clone())
            .ok_or_else(not_dx12)?;
        // SAFETY: as above.
        let queue = unsafe { gpu.queue.as_hal::<wgpu::hal::api::Dx12>() }
            .map(|hal| hal.as_raw().clone())
            .ok_or_else(not_dx12)?;
        let description = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: u64::from(size.width),
            Height: size.height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        };
        // SAFETY: a valid description.
        let slot_bytes = unsafe { device.GetResourceAllocationInfo(0, &[description]) }.SizeInBytes;
        let slots = (0..SLOT_COUNT)
            .map(|_| Slot::new(&device, &description))
            .collect::<Result<Vec<_>>>()?;
        // SAFETY: plain creation calls on a live device.
        let ready: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_SHARED) }
            .map_err(d3d("CreateFence"))?;
        // SAFETY: as above.
        let release: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_SHARED) }
            .map_err(d3d("CreateFence"))?;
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
        // SAFETY: the stage's resource is only copied from, in the state wgpu leaves it.
        let stage_raw = unsafe { stage.as_hal::<wgpu::hal::api::Dx12>() }
            .map(|hal| unsafe { hal.raw_resource().clone() })
            .ok_or_else(not_dx12)?;
        Ok(Self {
            ready_handle: shared_handle(&device, &ready)?,
            release_handle: shared_handle(&device, &release)?,
            slots,
            ready,
            release,
            queue,
            stage_raw,
            stage,
            slot_bytes,
            last: 0,
        })
    }

    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        FORMAT
    }

    pub(crate) fn slot_format(&self) -> SlotFormat {
        SlotFormat::Rgba8Unorm
    }

    pub(crate) fn view(&self, _slot: usize) -> wgpu::TextureView {
        self.stage
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub(crate) fn begin(&mut self, _gpu: &Gpu, _slot: usize) -> Result<()> {
        Ok(())
    }

    /// Leaves the stage in the copy-source state the plate's copy expects.
    pub(crate) fn record(&self, encoder: &mut wgpu::CommandEncoder, _slot: usize) {
        encoder.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::wgt::TextureTransition {
                texture: &self.stage,
                selector: None,
                state: wgpu::wgt::TextureUses::COPY_SRC,
            }),
        );
    }

    pub(crate) fn finish(&mut self, _gpu: &Gpu, slot: usize, frame: u64) -> Result<()> {
        let slot = &mut self.slots[slot];
        if slot.frame > 0 {
            // SAFETY: a null event makes the call return once the fence reaches the value.
            unsafe {
                self.ready
                    .SetEventOnCompletion(slot.frame, HANDLE::default())
            }
            .map_err(d3d("SetEventOnCompletion"))?;
        }
        let list = slot.list.cast().map_err(d3d("QueryInterface"))?;
        // SAFETY: the allocator's last list finished (waited above); the barriers and the copy
        // name live resources of this device in the states given; wgpu's queue is only used
        // from this thread.
        unsafe {
            slot.allocator.Reset().map_err(d3d("Reset"))?;
            slot.list
                .Reset(&slot.allocator, None)
                .map_err(d3d("Reset"))?;
            slot.list.ResourceBarrier(&[transition(
                &slot.resource,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
            slot.list.CopyResource(&slot.resource, &self.stage_raw);
            slot.list.ResourceBarrier(&[transition(
                &slot.resource,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_COMMON,
            )]);
            slot.list.Close().map_err(d3d("Close"))?;
            self.queue.ExecuteCommandLists(&[Some(list)]);
            self.queue
                .Signal(&self.ready, frame)
                .map_err(d3d("Signal"))?;
        }
        slot.frame = frame;
        self.last = frame;
        Ok(())
    }

    pub(crate) fn completed(&mut self, _gpu: &Gpu) -> u64 {
        // SAFETY: reads a live fence.
        unsafe { self.ready.GetCompletedValue() }
    }

    pub(crate) fn released(&self) -> u64 {
        // SAFETY: reads a live fence.
        unsafe { self.release.GetCompletedValue() }
    }

    /// The slots' memory and fences with every handle duplicated into the game process.
    pub(crate) fn handles_for(&self, game_pid: u32) -> Result<(SurfaceMemory, Command)> {
        let mut handles: Vec<_> = self
            .slots
            .iter()
            .map(|slot| slot.handle.as_handle())
            .collect();
        handles.push(self.ready_handle.as_handle());
        handles.push(self.release_handle.as_handle());
        let values = duplicate_into(game_pid, &handles)?;
        let memory = SurfaceMemory::DxgiShared {
            textures: std::array::from_fn(|slot| values[slot]),
            slot_bytes: self.slot_bytes,
        };
        let fences = Command::Fences {
            ready: values[SLOT_COUNT],
            release: values[SLOT_COUNT + 1],
        };
        Ok((memory, fences))
    }
}

impl Drop for Slots {
    fn drop(&mut self) {
        if self.last > 0 {
            // SAFETY: a null event makes the call return once every copy finished, before the
            // raw objects are released (M0.8: releasing them first crashed in D3D12Core).
            let _ = unsafe {
                self.ready
                    .SetEventOnCompletion(self.last, HANDLE::default())
            };
        }
    }
}
