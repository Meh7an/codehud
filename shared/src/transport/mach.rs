//! IOSurface Mach ports from the plate to the game on macOS. The plate registers a bootstrap
//! service named by its pid ([`crate::surface::plate_service_name`]); the in-game dylib looks it
//! up and asks for the current slots, which come back as port descriptors in one complex message.
//! Only processes in the same user session can look the service up, unlike global IOSurface IDs.

use std::{
    ffi::{CString, c_char},
    io, mem, ptr,
    time::Duration,
};

use crate::{Error, Result, surface::SLOT_COUNT};

/// A Mach port name in this task.
pub type MachPort = u32;
type KernReturn = i32;

const KERN_SUCCESS: KernReturn = 0;
const MACH_RCV_TIMED_OUT: KernReturn = 0x1000_4003;
const MACH_SEND_MSG: i32 = 0x1;
const MACH_RCV_MSG: i32 = 0x2;
const MACH_SEND_TIMEOUT: i32 = 0x10;
const MACH_RCV_TIMEOUT: i32 = 0x100;
const MACH_MSGH_BITS_COMPLEX: u32 = 0x8000_0000;
const MACH_MSG_TYPE_MOVE_SEND: u32 = 17;
const MACH_MSG_TYPE_MOVE_SEND_ONCE: u32 = 18;
const MACH_MSG_TYPE_COPY_SEND: u32 = 19;
const MACH_MSG_TYPE_MAKE_SEND: u32 = 20;
const MACH_MSG_TYPE_MAKE_SEND_ONCE: u32 = 21;
const MACH_MSG_PORT_DESCRIPTOR: u32 = 0;
const MACH_PORT_RIGHT_RECEIVE: u32 = 1;

const REQUEST_ID: i32 = 0x0c0d_e001;
const REPLY_ID: i32 = 0x0c0d_e002;
/// Room for the largest message plus the biggest trailer the kernel may append.
const BUFFER_SIZE: usize = 256;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Header {
    bits: u32,
    size: u32,
    remote_port: MachPort,
    local_port: MachPort,
    voucher_port: MachPort,
    id: i32,
}

#[repr(C, packed(4))]
#[derive(Debug, Clone, Copy, Default)]
struct PortDescriptor {
    name: MachPort,
    pad: u32,
    /// `pad:16`, `disposition:8`, `type:8`, low bits first.
    kind: u32,
}

#[repr(C, packed(4))]
#[derive(Debug, Clone, Copy, Default)]
struct Request {
    header: Header,
}

#[repr(C, packed(4))]
#[derive(Debug, Clone, Copy, Default)]
struct Reply {
    header: Header,
    descriptor_count: u32,
    ports: [PortDescriptor; SLOT_COUNT],
    generation: u32,
}

#[repr(C, align(8))]
struct Buffer([u8; BUFFER_SIZE]);

unsafe extern "C" {
    static bootstrap_port: MachPort;
    static mach_task_self_: MachPort;
    fn bootstrap_check_in(bp: MachPort, name: *const c_char, sp: *mut MachPort) -> KernReturn;
    fn bootstrap_look_up(bp: MachPort, name: *const c_char, sp: *mut MachPort) -> KernReturn;
    fn bootstrap_register(bp: MachPort, name: *const c_char, sp: MachPort) -> KernReturn;
    fn mach_msg(
        msg: *mut Header,
        option: i32,
        send_size: u32,
        rcv_size: u32,
        rcv_name: MachPort,
        timeout: u32,
        notify: MachPort,
    ) -> KernReturn;
    fn mach_port_allocate(task: MachPort, right: u32, name: *mut MachPort) -> KernReturn;
    fn mach_port_insert_right(
        task: MachPort,
        name: MachPort,
        right: MachPort,
        disposition: u32,
    ) -> KernReturn;
    fn mach_port_deallocate(task: MachPort, name: MachPort) -> KernReturn;
    fn mach_port_mod_refs(task: MachPort, name: MachPort, right: u32, delta: i32) -> KernReturn;
}

fn task() -> MachPort {
    // SAFETY: a process-wide constant libSystem sets before any user code runs.
    unsafe { mach_task_self_ }
}

fn bootstrap() -> MachPort {
    // SAFETY: as above, the task's bootstrap port.
    unsafe { bootstrap_port }
}

fn check(call: &'static str, code: KernReturn) -> Result<()> {
    if code == KERN_SUCCESS {
        Ok(())
    } else {
        Err(Error::Mach { call, code })
    }
}

const fn msgh_bits(remote: u32, local: u32) -> u32 {
    remote | (local << 8)
}

fn millis(wait: Duration) -> u32 {
    u32::try_from(wait.as_millis()).unwrap_or(u32::MAX)
}

fn c_name(name: &str) -> Result<CString> {
    CString::new(name).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error).into())
}

/// Drops one send right this task holds; zero is ignored.
pub fn release_send_right(port: MachPort) {
    if port != 0 {
        // SAFETY: deallocating a right this task owns; a stale name only returns an error.
        unsafe { mach_port_deallocate(task(), port) };
    }
}

fn destroy_receive_right(port: MachPort) {
    // SAFETY: dropping the only receive right of a port this task allocated.
    unsafe { mach_port_mod_refs(task(), port, MACH_PORT_RIGHT_RECEIVE, -1) };
}

/// One new send right per slot and the generation they belong to.
pub type SlotPorts = ([MachPort; SLOT_COUNT], u32);

/// The plate's side: a receive right registered under a bootstrap name. Dropping it removes the
/// name.
#[derive(Debug)]
pub struct MachService {
    port: MachPort,
    holds_send_right: bool,
}

impl MachService {
    /// Registers `name` in the session's bootstrap namespace: by check-in when launchd knows the
    /// name, else by the older register call, which any process may use.
    ///
    /// # Errors
    /// Returns [`Error::Mach`] when neither call accepts the name.
    pub fn register(name: &str) -> Result<Self> {
        let name = c_name(name)?;
        let mut port = 0;
        // SAFETY: `name` is a valid C string and `port` a valid out pointer.
        let code = unsafe { bootstrap_check_in(bootstrap(), name.as_ptr(), &raw mut port) };
        if code == KERN_SUCCESS {
            return Ok(Self {
                port,
                holds_send_right: false,
            });
        }
        // SAFETY: allocating a fresh receive right into `port`.
        let code = unsafe { mach_port_allocate(task(), MACH_PORT_RIGHT_RECEIVE, &raw mut port) };
        check("mach_port_allocate", code)?;
        let mut service = Self {
            port,
            holds_send_right: false,
        };
        // SAFETY: adding a send right to the receive right allocated above.
        let code = unsafe { mach_port_insert_right(task(), port, port, MACH_MSG_TYPE_MAKE_SEND) };
        check("mach_port_insert_right", code)?;
        service.holds_send_right = true;
        // SAFETY: `name` is a valid C string; the send right stays this task's as well.
        let code = unsafe { bootstrap_register(bootstrap(), name.as_ptr(), port) };
        check("bootstrap_register", code)?;
        Ok(service)
    }

    /// Waits up to `wait` for one request and answers it with `slots`, whose send rights move
    /// to the requester. Returns `false` when no request came. When `slots` gives none, the
    /// request goes unanswered and the requester times out.
    ///
    /// # Errors
    /// Returns [`Error::Mach`] when receiving or replying fails; the rights `slots` gave are
    /// released then.
    pub fn serve_one(
        &self,
        wait: Duration,
        slots: impl FnOnce() -> Option<SlotPorts>,
    ) -> Result<bool> {
        let mut buffer = Buffer([0; BUFFER_SIZE]);
        let header = buffer.0.as_mut_ptr().cast::<Header>();
        // SAFETY: the buffer is aligned and large enough for any message plus its trailer.
        let code = unsafe {
            mach_msg(
                header,
                MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                0,
                BUFFER_SIZE as u32,
                self.port,
                millis(wait),
                0,
            )
        };
        if code == MACH_RCV_TIMED_OUT {
            return Ok(false);
        }
        check("mach_msg receive", code)?;
        // SAFETY: a received message starts with a header.
        let request = unsafe { ptr::read_unaligned(header) };
        let reply_port = request.remote_port;
        let answer = (request.id == REQUEST_ID && reply_port != 0)
            .then(slots)
            .flatten();
        let Some((ports, generation)) = answer else {
            release_send_right(reply_port);
            return Ok(true);
        };
        let mut reply = Reply {
            header: Header {
                bits: msgh_bits(MACH_MSG_TYPE_MOVE_SEND_ONCE, 0) | MACH_MSGH_BITS_COMPLEX,
                size: mem::size_of::<Reply>() as u32,
                remote_port: reply_port,
                local_port: 0,
                voucher_port: 0,
                id: REPLY_ID,
            },
            descriptor_count: SLOT_COUNT as u32,
            ports: [PortDescriptor::default(); SLOT_COUNT],
            generation,
        };
        for (descriptor, port) in reply.ports.iter_mut().zip(ports) {
            descriptor.name = port;
            descriptor.kind = (MACH_MSG_TYPE_MOVE_SEND << 16) | (MACH_MSG_PORT_DESCRIPTOR << 24);
        }
        // SAFETY: `reply` is a complete message of the size given; the rights it names move to
        // the receiver on success.
        let code = unsafe {
            mach_msg(
                (&raw mut reply).cast(),
                MACH_SEND_MSG | MACH_SEND_TIMEOUT,
                mem::size_of::<Reply>() as u32,
                0,
                0,
                millis(wait),
                0,
            )
        };
        if code != KERN_SUCCESS {
            ports.into_iter().for_each(release_send_right);
            release_send_right(reply_port);
        }
        check("mach_msg reply", code).map(|()| true)
    }
}

impl Drop for MachService {
    fn drop(&mut self) {
        destroy_receive_right(self.port);
        if self.holds_send_right {
            release_send_right(self.port);
        }
    }
}

/// The game's side: asks the service `name` for its slots, waiting up to `wait` for the answer.
/// The caller owns the send rights it gets and releases them with [`release_send_right`].
///
/// # Errors
/// Returns [`Error::Mach`] when the service is not found or does not answer in time, and
/// [`Error::UnexpectedMachReply`] when the answer is not a slot reply.
pub fn request_slots(name: &str, wait: Duration) -> Result<SlotPorts> {
    let name = c_name(name)?;
    let mut service = 0;
    // SAFETY: `name` is a valid C string and `service` a valid out pointer.
    let code = unsafe { bootstrap_look_up(bootstrap(), name.as_ptr(), &raw mut service) };
    check("bootstrap_look_up", code)?;
    let mut reply_port = 0;
    // SAFETY: allocating a fresh receive right for the reply.
    let code = unsafe { mach_port_allocate(task(), MACH_PORT_RIGHT_RECEIVE, &raw mut reply_port) };
    if let Err(error) = check("mach_port_allocate", code) {
        release_send_right(service);
        return Err(error);
    }
    let mut buffer = Buffer([0; BUFFER_SIZE]);
    let header = buffer.0.as_mut_ptr().cast::<Header>();
    let request = Request {
        header: Header {
            bits: msgh_bits(MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MAKE_SEND_ONCE),
            size: mem::size_of::<Request>() as u32,
            remote_port: service,
            local_port: reply_port,
            voucher_port: 0,
            id: REQUEST_ID,
        },
    };
    // SAFETY: the buffer is large enough for the request and aligned for a header.
    unsafe { ptr::write_unaligned(header.cast::<Request>(), request) };
    // SAFETY: one call sends the request and waits for the reply in the same buffer.
    let code = unsafe {
        mach_msg(
            header,
            MACH_SEND_MSG | MACH_RCV_MSG | MACH_SEND_TIMEOUT | MACH_RCV_TIMEOUT,
            mem::size_of::<Request>() as u32,
            BUFFER_SIZE as u32,
            reply_port,
            millis(wait),
            0,
        )
    };
    release_send_right(service);
    destroy_receive_right(reply_port);
    check("mach_msg request", code)?;
    // SAFETY: the kernel wrote a complete message into the buffer.
    let reply = unsafe { ptr::read_unaligned(header.cast::<Reply>()) };
    let header = reply.header;
    let complex = header.bits & MACH_MSGH_BITS_COMPLEX != 0;
    let count = reply.descriptor_count;
    let ports = reply.ports.map(|descriptor| descriptor.name);
    if header.id != REPLY_ID || !complex || count != SLOT_COUNT as u32 {
        if complex {
            ports.into_iter().for_each(release_send_right);
        }
        return Err(Error::UnexpectedMachReply { id: header.id });
    }
    Ok((ports, reply.generation))
}

#[cfg(test)]
mod tests {
    use std::{process, thread};

    use super::*;

    fn receive_right_with_send() -> MachPort {
        let mut port = 0;
        // SAFETY: allocating a receive right and adding a send right to it, as a stand-in for
        // an IOSurface port.
        unsafe {
            assert_eq!(
                mach_port_allocate(task(), MACH_PORT_RIGHT_RECEIVE, &raw mut port),
                KERN_SUCCESS
            );
            assert_eq!(
                mach_port_insert_right(task(), port, port, MACH_MSG_TYPE_MAKE_SEND),
                KERN_SUCCESS
            );
        }
        port
    }

    #[test]
    fn test_request_slots_gets_one_send_right_per_slot_and_the_generation() {
        let name = format!("dev.codehud.test.{}.slots", process::id());
        let service = MachService::register(&name).expect("registers the name");
        let stand_ins: [MachPort; SLOT_COUNT] =
            [(); SLOT_COUNT].map(|()| receive_right_with_send());
        let server = thread::spawn(move || {
            let slots = || {
                let ports = stand_ins.map(|port| {
                    // SAFETY: one more send right on a receive right this task owns, moved to
                    // the requester.
                    let code = unsafe {
                        mach_port_insert_right(task(), port, port, MACH_MSG_TYPE_MAKE_SEND)
                    };
                    assert_eq!(code, KERN_SUCCESS);
                    port
                });
                Some((ports, 7))
            };
            service.serve_one(Duration::from_secs(5), slots)
        });

        let (ports, generation) =
            request_slots(&name, Duration::from_secs(5)).expect("the service answers");

        assert!(server.join().expect("server thread").expect("serves"));
        assert_eq!(generation, 7);
        assert!(ports.iter().all(|&port| port != 0));
    }

    #[test]
    fn test_request_slots_from_a_missing_service_fails() {
        let name = format!("dev.codehud.test.{}.missing", process::id());

        let result = request_slots(&name, Duration::from_millis(100));

        assert!(matches!(
            result,
            Err(Error::Mach {
                call: "bootstrap_look_up",
                ..
            })
        ));
    }

    #[test]
    fn test_serve_one_without_a_request_times_out() {
        let name = format!("dev.codehud.test.{}.quiet", process::id());
        let service = MachService::register(&name).expect("registers the name");

        let served = service.serve_one(Duration::from_millis(50), || None);

        assert!(matches!(served, Ok(false)));
    }
}
