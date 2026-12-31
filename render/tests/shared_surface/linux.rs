//! Linux: the game serves a Unix socket, and the surface travels on it with the slots' fds
//! beside it. With opaque fds the game imports each slot into its own Vulkan device, taking it
//! from `VK_QUEUE_FAMILY_EXTERNAL`; with the memfd it reads the slot's bytes.

use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    os::{
        fd::{AsRawFd, IntoRawFd, OwnedFd},
        unix::{
            fs::FileExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process, thread,
    time::Instant,
};

use ash::vk;
use codehud_shared::{
    surface::{
        Command, FRAME_LEN, GpuId, GraphicsApi, ImportCaps, Report, SLOT_COUNT, Size,
        SurfaceMemory, VULKAN_SLOT_FORMAT, VULKAN_SLOT_USAGE,
    },
    transport::unix::{receive_with_fds, send_with_fds},
};

use crate::{
    Case, DEADLINE, Game, GameDevice, Outcome, POLL, PlateSide, context, expect_eq, expect_hello,
    hello, read_pixels,
};

pub(crate) const CASES: &[Case] = &[
    ("opaque_fd_slots_read_by_another_process", opaque_fd_case),
    ("memfd_slots_read_by_another_process", memfd_case),
];

/// Makes the game offer only the CPU copy.
const MEMFD_ONLY: &str = "--memfd-only";
/// How long the game waits for its own ownership transfer.
const FENCE_TIMEOUT_NS: u64 = 5_000_000_000;

fn opaque_fd_case() -> Outcome {
    run(false)
}

fn memfd_case() -> Outcome {
    run(true)
}

/// A folder of its own for the game's socket, removed afterwards.
struct SocketDir(PathBuf);

impl SocketDir {
    fn new(name: &str) -> Result<Self, String> {
        let path = env::temp_dir().join(format!("codehud-surface-{}-{name}", process::id()));
        fs::create_dir(&path).map_err(context("creating the socket folder"))?;
        Ok(Self(path))
    }

    fn socket(&self) -> PathBuf {
        self.0.join("game.sock")
    }
}

impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.socket());
        let _ = fs::remove_dir(&self.0);
    }
}

fn connect(path: &Path) -> Result<UnixStream, String> {
    let started = Instant::now();
    loop {
        match UnixStream::connect(path) {
            Ok(stream) => return Ok(stream),
            Err(_) if started.elapsed() < DEADLINE => thread::sleep(POLL),
            Err(error) => return Err(format!("connecting to the game: {error}")),
        }
    }
}

fn run(memfd_only: bool) -> Outcome {
    let dir = SocketDir::new(if memfd_only { "memfd" } else { "fd" })?;
    let socket = dir.socket();
    let path = socket.to_str().ok_or("the socket path is not UTF-8")?;
    let mut args = vec![path];
    if memfd_only {
        args.push(MEMFD_ONLY);
    }
    let mut game = Game::spawn(&args)?;
    let mut stdout = game.stdout()?;
    let mut stream = connect(&socket)?;
    let hello = expect_hello(&mut stream)?;
    let mut plate = PlateSide::new(&hello)?;
    let readies = plate.draw_scenes()?;
    let desc = plate.target.surface(process::id());
    let kind = match desc.memory {
        SurfaceMemory::OpaqueFd { .. } => "opaque fd",
        SurfaceMemory::MemFd { .. } => "memfd",
        _ => "other",
    };
    expect_eq(
        "memory",
        kind,
        if memfd_only { "memfd" } else { "opaque fd" },
    )?;
    send_with_fds(
        &stream,
        &Command::Surface(desc).encode(),
        &plate.target.fds(),
    )
    .map_err(context("sending the surface"))?;
    for ready in readies {
        ready
            .write_to(&mut stream)
            .map_err(context("sending Ready"))?;
    }
    let read = read_pixels(&mut stdout)?;
    let released = match Report::read_from(&mut stream).map_err(context("reading a report"))? {
        Some(Report::Released { frame }) => frame,
        other => return Err(format!("expected Released, got {other:?}")),
    };
    plate.check(&read, Some(released))?;
    game.finish()
}

/// The adapter's Vulkan `deviceUUID`.
fn device_uuid(adapter: &wgpu::Adapter) -> Result<[u8; 16], String> {
    // SAFETY: only reads the physical device's properties.
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }.ok_or("not Vulkan")?;
    let instance = hal.shared_instance().raw_instance();
    let mut id = vk::PhysicalDeviceIDProperties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
    // SAFETY: the physical device belongs to this instance and the chain lives for the call.
    unsafe { instance.get_physical_device_properties2(hal.raw_physical_device(), &mut properties) };
    Ok(id.device_uuid)
}

fn vk(call: &'static str) -> impl FnOnce(vk::Result) -> String {
    move |result| format!("{call}: {result}")
}

/// Takes `image` from `VK_QUEUE_FAMILY_EXTERNAL` into the game's queue family, ready to copy
/// from, and waits for it.
fn acquire(device: &ash::Device, queue: vk::Queue, family: u32, image: vk::Image) -> Outcome {
    let pool_info = vk::CommandPoolCreateInfo::default().queue_family_index(family);
    // SAFETY: plain object creation and one submission on a live device; every object is
    // destroyed before returning, after the fence signaled.
    unsafe {
        let pool = device
            .create_command_pool(&pool_info, None)
            .map_err(vk("vkCreateCommandPool"))?;
        let buffers = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .command_buffer_count(1);
        let command = device
            .allocate_command_buffers(&buffers)
            .map_err(vk("vkAllocateCommandBuffers"))?[0];
        let barrier = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::GENERAL)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
            .dst_queue_family_index(family)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
            .image(image)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1),
            );
        device
            .begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())
            .map_err(vk("vkBeginCommandBuffer"))?;
        device.cmd_pipeline_barrier(
            command,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[barrier],
        );
        device
            .end_command_buffer(command)
            .map_err(vk("vkEndCommandBuffer"))?;
        let fence = device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .map_err(vk("vkCreateFence"))?;
        let commands = [command];
        let submitted = device
            .queue_submit(
                queue,
                &[vk::SubmitInfo::default().command_buffers(&commands)],
                fence,
            )
            .and_then(|()| device.wait_for_fences(&[fence], true, FENCE_TIMEOUT_NS));
        device.destroy_fence(fence, None);
        device.destroy_command_pool(pool, None);
        submitted.map_err(vk("vkQueueSubmit"))
    }
}

/// Imports one slot's opaque fd as the plate made it and wraps it as a wgpu texture.
fn import(
    game: &GameDevice,
    fd: OwnedFd,
    size: Size,
    slot_bytes: u64,
) -> Result<wgpu::Texture, String> {
    // SAFETY: the raw device imports one image, which wgpu then owns.
    let hal = unsafe { game.device.as_hal::<wgpu::hal::api::Vulkan>() }.ok_or("not Vulkan")?;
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
    let image = unsafe { raw.create_image(&info, None) }.map_err(vk("vkCreateImage"))?;
    // SAFETY: the image was just created on this device.
    let requirements = unsafe { raw.get_image_memory_requirements(image) };
    let type_index = (0..memory_types.memory_type_count)
        .find(|&index| {
            requirements.memory_type_bits & (1 << index) != 0
                && memory_types.memory_types[index as usize]
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .ok_or("no device-local memory for the slot")?;
    let mut import = vk::ImportMemoryFdInfoKHR::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD)
        .fd(fd.as_raw_fd());
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
    let allocate = vk::MemoryAllocateInfo::default()
        .allocation_size(slot_bytes)
        .memory_type_index(type_index)
        .push_next(&mut import)
        .push_next(&mut dedicated);
    // SAFETY: imports the plate's memory into a matching image; on success Vulkan owns the fd.
    let memory = unsafe { raw.allocate_memory(&allocate, None) }.map_err(vk("vkAllocateMemory"))?;
    let _ = fd.into_raw_fd();
    // SAFETY: the memory was imported for this image.
    unsafe { raw.bind_image_memory(image, memory, 0) }.map_err(vk("vkBindImageMemory"))?;
    acquire(raw, hal.raw_queue(), hal.queue_family_index(), image)?;
    let hal_descriptor = wgpu::hal::TextureDescriptor {
        label: Some("imported slot"),
        size: wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUses::COPY_SRC,
        memory_flags: wgpu::hal::MemoryFlags::empty(),
        view_formats: Vec::new(),
    };
    // SAFETY: the image follows the descriptor; wgpu takes the image and its memory.
    let hal_texture = unsafe {
        hal.texture_from_raw(
            image,
            &hal_descriptor,
            None,
            wgpu::hal::vulkan::TextureMemory::Dedicated(memory),
        )
    };
    drop(hal);
    let descriptor = wgpu::TextureDescriptor {
        label: Some("imported slot"),
        size: hal_descriptor.size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    };
    // SAFETY: the texture belongs to this device, holds the plate's frame and is in
    // TRANSFER_SRC_OPTIMAL after the acquire.
    Ok(unsafe {
        game.device
            .create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal_texture,
                &descriptor,
                wgpu::TextureUses::COPY_SRC,
            )
    })
}

/// The game: serves its socket, says hello, takes the surface and its fds, then writes each
/// ready frame's pixels to stdout and reports frame 2 released.
pub(crate) fn game(args: &[String]) -> Outcome {
    let path = args.first().ok_or("no socket path")?;
    let memfd_only = args.iter().any(|arg| arg == MEMFD_ONLY);
    let listener = UnixListener::bind(path).map_err(context("serving the socket"))?;
    let (stream, _) = listener.accept().map_err(context("accepting the plate"))?;
    let game = GameDevice::new(
        wgpu::Backends::VULKAN,
        wgpu::Features::VULKAN_EXTERNAL_MEMORY_FD,
    )?;
    let caps = if memfd_only {
        ImportCaps::MEMFD
    } else {
        ImportCaps::OPAQUE_FD | ImportCaps::MEMFD
    };
    hello(
        GraphicsApi::Vulkan,
        GpuId::Uuid(device_uuid(&game.adapter)?),
        caps,
    )
    .write_to(&mut &stream)
    .map_err(context("sending the hello"))?;
    let mut frame = [0; FRAME_LEN];
    let fds = receive_with_fds(&stream, &mut frame)
        .map_err(context("receiving the surface"))?
        .ok_or("the plate closed the socket")?;
    let desc = match Command::decode(&frame).map_err(context("decoding the surface"))? {
        Command::Surface(desc) => desc,
        other => return Err(format!("expected the surface, got {other:?}")),
    };
    let mut fds: Vec<Option<OwnedFd>> = fds.into_iter().map(Some).collect();
    let mut stdout = io::stdout().lock();
    for _ in 0..2 {
        let frame = match Command::read_from(&mut &stream).map_err(context("reading a command"))? {
            Some(Command::Ready { frame, .. }) => frame,
            other => return Err(format!("expected Ready, got {other:?}")),
        };
        let slot = (frame % SLOT_COUNT as u64) as usize;
        let pixels = match desc.memory {
            SurfaceMemory::OpaqueFd { slot_bytes } => {
                expect_eq("fds", fds.len(), SLOT_COUNT)?;
                let fd = fds[slot].take().ok_or("a slot was read twice")?;
                game.read(&import(&game, fd, desc.slot_size(), slot_bytes)?)?
            }
            SurfaceMemory::MemFd { slot_bytes } => {
                expect_eq("fds", fds.len(), 1)?;
                let file = File::from(
                    fds[0]
                        .as_ref()
                        .ok_or("no memfd")?
                        .try_clone()
                        .map_err(context("duplicating the memfd"))?,
                );
                let mut pixels = vec![0; slot_bytes as usize];
                file.read_exact_at(&mut pixels, slot as u64 * slot_bytes)
                    .map_err(context("reading the memfd"))?;
                pixels
            }
            other => return Err(format!("unexpected memory {other:?}")),
        };
        stdout
            .write_all(&pixels)
            .map_err(context("writing the pixels"))?;
    }
    stdout.flush().map_err(context("flushing"))?;
    Report::Released { frame: 2 }
        .write_to(&mut &stream)
        .map_err(context("sending Released"))
}
