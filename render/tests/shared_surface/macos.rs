//! macOS: surface frames over the game's stdin and stdout, the IOSurfaces' ports through the
//! plate's Mach service; the game reads a slot by locking its IOSurface.

use std::{
    io::{self, Write},
    process, ptr, thread,
};

use codehud_shared::{
    surface::{
        Command, GpuId, GraphicsApi, ImportCaps, Report, SLOT_COUNT, Size, plate_service_name,
    },
    transport::mach::{MachService, release_send_right, request_slots},
};
use objc2_core_foundation::CFRetained;
use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef};

use crate::{
    Case, DEADLINE, Game, Outcome, PlateSide, context, expect_eq, expect_hello, hello, read_pixels,
};

pub(crate) const CASES: &[Case] = &[("iosurface_slots_read_by_another_process", iosurface_case)];

fn iosurface_case() -> Outcome {
    let mut game = Game::spawn(&[])?;
    let mut stdin = game.child.stdin.take().ok_or("the game has no stdin")?;
    let mut stdout = game.stdout()?;
    let hello = expect_hello(&mut stdout)?;
    let mut plate = PlateSide::new(&hello)?;
    plate.draw_scenes()?;
    let service = MachService::register(&plate_service_name(process::id()))
        .map_err(context("registering the plate's service"))?;
    let ports = plate.target.slot_ports();
    let server = thread::spawn(move || service.serve_one(DEADLINE, || Some(ports)));
    let commands = [
        Command::Surface(plate.target.surface(process::id())),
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
    let served = server
        .join()
        .map_err(|_| "the service thread panicked".to_owned())?
        .map_err(context("serving the slots"))?;
    expect_eq("the game asked for the slots", served, true)?;
    let released = match Report::read_from(&mut stdout).map_err(context("reading a report"))? {
        Some(Report::Released { frame }) => frame,
        other => return Err(format!("expected Released, got {other:?}")),
    };
    plate.check(&read, Some(released))?;
    game.finish()
}

/// The slot's pixels as rows of premultiplied RGBA; the IOSurface holds BGRA.
fn read_surface(surface: &IOSurfaceRef, size: Size) -> Result<Vec<u8>, String> {
    // SAFETY: a null seed is allowed.
    let code = unsafe { surface.lock(IOSurfaceLockOptions::ReadOnly, ptr::null_mut()) };
    expect_eq("IOSurfaceLock", code, 0)?;
    let row_bytes = surface.bytes_per_row();
    let base = surface.base_address().as_ptr().cast::<u8>().cast_const();
    let width = size.width as usize * 4;
    let mut pixels = Vec::with_capacity(width * size.height as usize);
    for row in 0..size.height as usize {
        // SAFETY: the locked surface holds `height` rows of `row_bytes` bytes each, at least
        // `width` of them pixels.
        let line = unsafe { std::slice::from_raw_parts(base.add(row * row_bytes), width) };
        for bgra in line.as_chunks::<4>().0 {
            pixels.extend_from_slice(&[bgra[2], bgra[1], bgra[0], bgra[3]]);
        }
    }
    // SAFETY: unlocks the lock taken above.
    unsafe { surface.unlock(IOSurfaceLockOptions::ReadOnly, ptr::null_mut()) };
    Ok(pixels)
}

/// The game: says hello, takes the surface, asks the plate's service for the slots, then writes
/// each ready frame's pixels to stdout and reports frame 2 released.
pub(crate) fn game(_args: &[String]) -> Outcome {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    hello(GraphicsApi::Metal, GpuId::Unknown, ImportCaps::IOSURFACE)
        .write_to(&mut stdout)
        .map_err(context("sending the hello"))?;
    stdout.flush().map_err(context("flushing"))?;
    let desc = match Command::read_from(&mut stdin).map_err(context("reading a command"))? {
        Some(Command::Surface(desc)) => desc,
        other => return Err(format!("expected the surface, got {other:?}")),
    };
    let (ports, generation) = request_slots(&plate_service_name(desc.plate_pid), DEADLINE)
        .map_err(context("asking the plate for the slots"))?;
    let surfaces: Option<Vec<CFRetained<IOSurfaceRef>>> = ports
        .iter()
        .map(|&port| IOSurfaceRef::lookup_from_mach_port(port))
        .collect();
    ports.into_iter().for_each(release_send_right);
    let surfaces = surfaces.ok_or("an IOSurface port did not resolve")?;
    expect_eq("generation", generation, desc.generation)?;
    for _ in 0..2 {
        let frame = match Command::read_from(&mut stdin).map_err(context("reading a command"))? {
            Some(Command::Ready { frame }) => frame,
            other => return Err(format!("expected Ready, got {other:?}")),
        };
        let pixels = read_surface(&surfaces[(frame % SLOT_COUNT as u64) as usize], desc.size)?;
        stdout
            .write_all(&pixels)
            .map_err(context("writing the pixels"))?;
    }
    Report::Released { frame: 2 }
        .write_to(&mut stdout)
        .map_err(context("sending Released"))?;
    stdout.flush().map_err(context("flushing"))
}
