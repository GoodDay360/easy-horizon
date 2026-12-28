/// At the reporter's measured ceiling of about 1.8 KB per frame, 128 MiB
/// covers about 70k plain frames, including Java's deepest reported 59k case.
#[cfg(not(target_pointer_width = "32"))]
pub const GUEST_STACK_BYTES: usize = 128 * 1024 * 1024;
/// easy-horizon: a 32-bit process has about 3 GB of address space, and every thread that may enter
/// a guest reserves this plus [`HOST_HEADROOM`]: at 136 MiB each, some 20 such threads (connections,
/// the network and save pools, job workers, region workers and writers) took all of it, and the
/// next thread the OS refused (`spawn region writer: WouldBlock`) stopped a server's save. 16 MiB
/// covers about 9k plain frames.
#[cfg(target_pointer_width = "32")]
pub const GUEST_STACK_BYTES: usize = 16 * 1024 * 1024;
/// Room for Rust host frames below the guest and synchronous host imports above it.
pub const HOST_HEADROOM: usize = 8 * 1024 * 1024;
