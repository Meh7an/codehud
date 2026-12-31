//! Three exportable Vulkan images on wgpu's own device, each wrapped as a wgpu texture and
//! exported as an opaque fd. Between frames a slot belongs to `VK_QUEUE_FAMILY_EXTERNAL` in
//! `GENERAL`; the plate takes it back before drawing and hands it over after, with commands of
//! its own on wgpu's queue.

use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};

use ash::vk;
use codehud_shared::surface::{SLOT_COUNT, Size, VULKAN_SLOT_FORMAT, VULKAN_SLOT_USAGE};

use super::FORMAT;
use crate::{Error, Result, gpu::Gpu};

/// How long the plate waits for its own hand-over commands.
const FENCE_TIMEOUT_NS: u64 = 2_000_000_000;

fn vk_error(call: &'static str) -> impl FnOnce(vk::Result) -> Error {
    move |result| Error::Share(format!("{call}: {result}"))
}

fn slot_descriptor(size: Size) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    }
}

/// One exported slot: wgpu owns the image and its memory, the fd is ours to send.
struct Slot {
    texture: wgpu::Texture,
    image: vk::Image,
    fd: OwnedFd,
}

/// Makes one exportable image on `device`, wraps it as a wgpu texture and exports its memory.
fn make_slot(gpu: &Gpu, size: Size) -> Result<(Slot, u64)> {
    // SAFETY: the raw device makes one image and its memory, which wgpu then owns.
    let hal = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
        .ok_or_else(|| Error::Share("the device is not Vulkan".to_owned()))?;
    let raw = hal.raw_device();
    let instance = hal.shared_instance().raw_instance();
    // SAFETY: the physical device belongs to this instance.
    let memory_types =
        unsafe { instance.get_physical_device_memory_properties(hal.raw_physical_device()) };
    let mut external = vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::from_raw(VULKAN_SLOT_FORMAT))
        .extent(vk::Extent3D {
            width: size.width,
            height: size.height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::from_raw(VULKAN_SLOT_USAGE))
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .push_next(&mut external);
    // SAFETY: a valid create info on a live device.
    let image = unsafe { raw.create_image(&info, None) }.map_err(vk_error("vkCreateImage"))?;
    let destroy_image = |error: Error| {
        // SAFETY: the image is ours and unused.
        unsafe { raw.destroy_image(image, None) };
        error
    };
    // SAFETY: `image` was just created on this device.
    let requirements = unsafe { raw.get_image_memory_requirements(image) };
    let type_index = (0..memory_types.memory_type_count)
        .find(|&index| {
            requirements.memory_type_bits & (1 << index) != 0
                && memory_types.memory_types[index as usize]
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .ok_or_else(|| destroy_image(Error::Share("no device-local memory for a slot".into())))?;
    let mut export = vk::ExportMemoryAllocateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
    let allocate = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(type_index)
        .push_next(&mut export)
        .push_next(&mut dedicated);
    // SAFETY: a valid allocate info for this device's image.
    let memory = unsafe { raw.allocate_memory(&allocate, None) }
        .map_err(|result| destroy_image(vk_error("vkAllocateMemory")(result)))?;
    let free = |error: Error| {
        // SAFETY: the memory and image are ours and unused.
        unsafe { raw.free_memory(memory, None) };
        destroy_image(error)
    };
    // SAFETY: the memory was allocated for this image's requirements.
    unsafe { raw.bind_image_memory(image, memory, 0) }
        .map_err(|result| free(vk_error("vkBindImageMemory")(result)))?;
    let fd_fns = ash::khr::external_memory_fd::Device::new(instance, raw);
    let get_fd = vk::MemoryGetFdInfoKHR::default()
        .memory(memory)
        .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    // SAFETY: the memory was allocated exportable as an opaque fd.
    let raw_fd = unsafe { fd_fns.get_memory_fd(&get_fd) }
        .map_err(|result| free(vk_error("vkGetMemoryFdKHR")(result)))?;
    // SAFETY: vkGetMemoryFdKHR returns a new descriptor the caller owns.
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let hal_descriptor = wgpu::hal::TextureDescriptor {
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
        usage: wgpu::TextureUses::COLOR_TARGET
            | wgpu::TextureUses::RESOURCE
            | wgpu::TextureUses::COPY_SRC,
        memory_flags: wgpu::hal::MemoryFlags::empty(),
        view_formats: Vec::new(),
    };
    // SAFETY: the image follows the descriptor; wgpu takes the image and its dedicated memory.
    let hal_texture = unsafe {
        hal.texture_from_raw(
            image,
            &hal_descriptor,
            None,
            wgpu::hal::vulkan::TextureMemory::Dedicated(memory),
        )
    };
    drop(hal);
    // SAFETY: the texture belongs to this device and follows the descriptor; every frame clears
    // it before drawing.
    let texture = unsafe {
        gpu.device
            .create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal_texture,
                &slot_descriptor(size),
                wgpu::TextureUses::UNINITIALIZED,
            )
    };
    Ok((Slot { texture, image, fd }, requirements.size))
}

/// The plate's own commands that move a slot between the game and wgpu's queue.
struct Handoff {
    device: ash::Device,
    queue: vk::Queue,
    pool: vk::CommandPool,
    /// Per slot: the command that takes it back from the game.
    acquire: Vec<vk::CommandBuffer>,
    /// Per slot: the command that hands it to the game.
    release: Vec<vk::CommandBuffer>,
    /// Per slot: signaled when its last hand-over and everything before it finished.
    fences: Vec<vk::Fence>,
}

impl Handoff {
    fn new(gpu: &Gpu) -> Result<Self> {
        // SAFETY: the raw device and queue make and run the plate's own commands, on the
        // thread that drives wgpu.
        let hal = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
            .ok_or_else(|| Error::Share("the device is not Vulkan".to_owned()))?;
        let device = hal.raw_device().clone();
        let pool_info =
            vk::CommandPoolCreateInfo::default().queue_family_index(hal.queue_family_index());
        // SAFETY: a valid pool info on a live device.
        let pool = unsafe { device.create_command_pool(&pool_info, None) }
            .map_err(vk_error("vkCreateCommandPool"))?;
        let mut handoff = Self {
            device,
            queue: hal.raw_queue(),
            pool,
            acquire: Vec::new(),
            release: Vec::new(),
            fences: Vec::new(),
        };
        let buffers = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .command_buffer_count(2 * SLOT_COUNT as u32);
        // SAFETY: the pool belongs to this device; the pool frees the buffers.
        let mut commands = unsafe { handoff.device.allocate_command_buffers(&buffers) }
            .map_err(vk_error("vkAllocateCommandBuffers"))?;
        handoff.release = commands.split_off(SLOT_COUNT);
        handoff.acquire = commands;
        for _ in 0..SLOT_COUNT {
            let info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
            // SAFETY: a valid fence info on a live device.
            let fence = unsafe { handoff.device.create_fence(&info, None) }
                .map_err(vk_error("vkCreateFence"))?;
            handoff.fences.push(fence);
        }
        Ok(handoff)
    }

    /// Records each slot's two hand-over barriers once; they run unchanged every frame.
    fn record(&self, images: &[vk::Image], family: u32) -> Result<()> {
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        for (slot, &image) in images.iter().enumerate() {
            let acquire = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .dst_queue_family_index(family)
                .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .image(image)
                .subresource_range(range);
            let release = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_queue_family_index(family)
                .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .image(image)
                .subresource_range(range);
            for (command, barrier) in [(self.acquire[slot], acquire), (self.release[slot], release)]
            {
                // SAFETY: the command buffer is new and not pending; the barrier names a live
                // image of this device.
                unsafe {
                    self.device
                        .begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())
                        .map_err(vk_error("vkBeginCommandBuffer"))?;
                    self.device.cmd_pipeline_barrier(
                        command,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &[barrier],
                    );
                    self.device
                        .end_command_buffer(command)
                        .map_err(vk_error("vkEndCommandBuffer"))?;
                }
            }
        }
        Ok(())
    }

    /// Waits until the slot's last hand-over, and so its last frame, finished on the GPU.
    fn wait(&self, slot: usize) -> Result<()> {
        // SAFETY: the fence belongs to this device.
        unsafe {
            self.device
                .wait_for_fences(&[self.fences[slot]], true, FENCE_TIMEOUT_NS)
        }
        .map_err(vk_error("vkWaitForFences"))
    }

    fn submit(&self, command: vk::CommandBuffer, fence: vk::Fence) -> Result<()> {
        let commands = [command];
        let submit = vk::SubmitInfo::default().command_buffers(&commands);
        // SAFETY: the command buffer is executable and not pending (its slot's fence was
        // waited for), and only the thread that drives wgpu submits to this queue.
        unsafe { self.device.queue_submit(self.queue, &[submit], fence) }
            .map_err(vk_error("vkQueueSubmit"))
    }

    fn acquire(&self, slot: usize) -> Result<()> {
        self.wait(slot)?;
        self.submit(self.acquire[slot], vk::Fence::null())
    }

    fn release(&self, slot: usize) -> Result<()> {
        self.wait(slot)?;
        // SAFETY: the fence is signaled and nothing waits on it.
        unsafe { self.device.reset_fences(&[self.fences[slot]]) }
            .map_err(vk_error("vkResetFences"))?;
        self.submit(self.release[slot], self.fences[slot])
    }

    fn finished(&self, slot: usize) -> bool {
        // SAFETY: the fence belongs to this device.
        unsafe { self.device.get_fence_status(self.fences[slot]) }.unwrap_or(false)
    }
}

impl Drop for Handoff {
    fn drop(&mut self) {
        for slot in 0..self.fences.len() {
            let _ = self.wait(slot);
        }
        // SAFETY: no submitted command of ours is pending any more; the pool frees its buffers.
        unsafe {
            for &fence in &self.fences {
                self.device.destroy_fence(fence, None);
            }
            self.device.destroy_command_pool(self.pool, None);
        }
    }
}

/// The exported slots, which frame each slot's fence tracks, and which slots the game has had.
pub(crate) struct FdSlots {
    handoff: Handoff,
    slots: Vec<Slot>,
    slot_bytes: u64,
    pending: [Option<u64>; SLOT_COUNT],
    handed_over: [bool; SLOT_COUNT],
    completed: u64,
}

impl FdSlots {
    pub(crate) fn new(gpu: &Gpu, size: Size) -> Result<Self> {
        let handoff = Handoff::new(gpu)?;
        let mut slots = Vec::with_capacity(SLOT_COUNT);
        let mut slot_bytes = 0;
        for _ in 0..SLOT_COUNT {
            let (slot, bytes) = make_slot(gpu, size)?;
            slots.push(slot);
            slot_bytes = bytes;
        }
        // SAFETY: reads the queue family of the device this module already uses.
        let family = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
            .map(|hal| hal.queue_family_index())
            .ok_or_else(|| Error::Share("the device is not Vulkan".to_owned()))?;
        let images: Vec<vk::Image> = slots.iter().map(|slot| slot.image).collect();
        handoff.record(&images, family)?;
        Ok(Self {
            handoff,
            slots,
            slot_bytes,
            pending: [None; SLOT_COUNT],
            handed_over: [false; SLOT_COUNT],
            completed: 0,
        })
    }

    pub(crate) fn slot_bytes(&self) -> u64 {
        self.slot_bytes
    }

    pub(crate) fn fds(&self) -> Vec<BorrowedFd<'_>> {
        self.slots.iter().map(|slot| slot.fd.as_fd()).collect()
    }

    pub(crate) fn view(&self, slot: usize) -> wgpu::TextureView {
        self.slots[slot]
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// Takes the slot back from the game; a slot never handed over starts out as wgpu's.
    pub(crate) fn begin(&mut self, slot: usize) -> Result<()> {
        if self.handed_over[slot] {
            self.handoff.acquire(slot)
        } else {
            Ok(())
        }
    }

    pub(crate) fn finish(&mut self, slot: usize, frame: u64) -> Result<()> {
        self.handoff.release(slot)?;
        self.handed_over[slot] = true;
        self.pending[slot] = Some(frame);
        Ok(())
    }

    pub(crate) fn completed(&mut self) -> u64 {
        for (slot, pending) in self.pending.iter_mut().enumerate() {
            if let Some(frame) = *pending
                && self.handoff.finished(slot)
            {
                self.completed = self.completed.max(frame);
                *pending = None;
            }
        }
        self.completed
    }
}
