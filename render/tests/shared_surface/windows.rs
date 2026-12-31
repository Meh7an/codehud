//! Windows: surface frames over the game's stdin and stdout, the slot and fence handles
//! duplicated into the game, which opens them on its own Direct3D 12 device and signals the
//! release fence instead of reporting a release.

use std::{
    io::{self, Write},
    os::windows::io::{FromRawHandle, OwnedHandle, RawHandle},
    process,
};

use codehud_shared::surface::{
    Command, GpuId, GraphicsApi, ImportCaps, SLOT_COUNT, Size, SurfaceMemory,
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Graphics::Direct3D12::{ID3D12Device, ID3D12Fence, ID3D12Resource},
    },
    core::Interface,
};

use crate::{
    Case, Game, GameDevice, Outcome, PlateSide, context, expect_hello, hello, read_pixels,
};

pub(crate) const CASES: &[Case] = &[("dxgi_slots_read_by_another_process", dxgi_case)];

fn dxgi_case() -> Outcome {
    let mut game = Game::spawn(&[])?;
    let mut stdin = game.child.stdin.take().ok_or("the game has no stdin")?;
    let mut stdout = game.stdout()?;
    let hello = expect_hello(&mut stdout)?;
    let mut plate = PlateSide::new(&hello)?;
    plate.draw_scenes()?;
    let (desc, fences) = plate
        .target
        .surface_for(process::id(), game.id())
        .map_err(context("handing the slots to the game"))?;
    let commands = [
        Command::Surface(desc),
        fences,
        Command::Ready { frame: 1 },
        Command::Ready { frame: 2 },
    ];
    for command in commands {
        command
            .write_to(&mut stdin)
            .map_err(context("sending a command"))?;
    }
    stdin.flush().map_err(context("flushing"))?;
    let read = read_pixels(&mut stdout)?;
    game.finish()?;
    plate.check(&read, None)
}

/// The adapter's LUID.
fn luid(adapter: &wgpu::Adapter) -> Result<GpuId, String> {
    // SAFETY: only reads the adapter's description.
    let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Dx12>() }.ok_or("not Direct3D 12")?;
    // SAFETY: a live DXGI adapter.
    let description = unsafe { hal.raw_adapter().GetDesc1() }.map_err(context("GetDesc1"))?;
    Ok(GpuId::Luid {
        low: description.AdapterLuid.LowPart,
        high: description.AdapterLuid.HighPart,
    })
}

/// Opens a shared object from a handle the plate duplicated into this process, then closes
/// the handle.
fn open<T: Interface>(device: &ID3D12Device, value: u64) -> Result<T, String> {
    let raw = value as usize as RawHandle;
    // SAFETY: the plate duplicated this handle into this process for us alone.
    let owned = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut opened: Option<T> = None;
    // SAFETY: opens a shared NT handle on a live device into a valid out pointer.
    let result = unsafe { device.OpenSharedHandle(HANDLE(raw), &mut opened) };
    drop(owned);
    result.map_err(context("OpenSharedHandle"))?;
    opened.ok_or_else(|| "OpenSharedHandle gave no object".to_owned())
}

/// Wraps an opened slot as a wgpu texture of the game's device.
fn wrap(game: &GameDevice, resource: ID3D12Resource, size: Size) -> wgpu::Texture {
    let extent = wgpu::Extent3d {
        width: size.width,
        height: size.height,
        depth_or_array_layers: 1,
    };
    // SAFETY: the resource is a 2D texture of this format and size on this device.
    let hal_texture = unsafe {
        wgpu::hal::dx12::Device::texture_from_raw(
            resource,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureDimension::D2,
            extent,
            1,
            1,
        )
    };
    let descriptor = wgpu::TextureDescriptor {
        label: Some("imported slot"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    };
    // SAFETY: the texture belongs to this device and holds the plate's frame, in the common
    // state the plate leaves it in.
    unsafe {
        game.device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
            hal_texture,
            &descriptor,
            wgpu::TextureUses::UNINITIALIZED,
        )
    }
}

/// The game: says hello, takes the surface and fences, writes each ready frame's pixels to
/// stdout, then signals the release fence with frame 2.
pub(crate) fn game(_args: &[String]) -> Outcome {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    let game = GameDevice::new(wgpu::Backends::DX12, wgpu::Features::empty())?;
    hello(
        GraphicsApi::Direct3D12,
        luid(&game.adapter)?,
        ImportCaps::DXGI_SHARED,
    )
    .write_to(&mut stdout)
    .map_err(context("sending the hello"))?;
    stdout.flush().map_err(context("flushing"))?;
    let desc = match Command::read_from(&mut stdin).map_err(context("reading a command"))? {
        Some(Command::Surface(desc)) => desc,
        other => return Err(format!("expected the surface, got {other:?}")),
    };
    let release = match Command::read_from(&mut stdin).map_err(context("reading a command"))? {
        Some(Command::Fences { release, .. }) => release,
        other => return Err(format!("expected the fences, got {other:?}")),
    };
    let SurfaceMemory::DxgiShared { textures, .. } = desc.memory else {
        return Err(format!("unexpected memory {:?}", desc.memory));
    };
    // SAFETY: reads the game device's raw device.
    let device = unsafe { game.device.as_hal::<wgpu::hal::api::Dx12>() }
        .map(|hal| hal.raw_device().clone())
        .ok_or("not Direct3D 12")?;
    let release: ID3D12Fence = open(&device, release)?;
    for _ in 0..2 {
        let frame = match Command::read_from(&mut stdin).map_err(context("reading a command"))? {
            Some(Command::Ready { frame }) => frame,
            other => return Err(format!("expected Ready, got {other:?}")),
        };
        let resource = open(&device, textures[(frame % SLOT_COUNT as u64) as usize])?;
        let pixels = game.read(&wrap(&game, resource, desc.size))?;
        stdout
            .write_all(&pixels)
            .map_err(context("writing the pixels"))?;
    }
    stdout.flush().map_err(context("flushing"))?;
    // SAFETY: signals the plate's shared fence from the CPU.
    unsafe { release.Signal(2) }.map_err(context("signaling the release fence"))
}
