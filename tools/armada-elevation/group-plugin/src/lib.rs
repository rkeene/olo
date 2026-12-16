//! Inside setuid sudo, a single bounded yes/no query. The group provider has
//! no allocator, Rust runtime, environment lookup or account-writable inputs.
#![cfg_attr(not(test), no_std)]

use core::ffi::{CStr, c_char, c_int};
use core::mem::{size_of, zeroed};
#[cfg(not(test))]
use core::panic::PanicInfo;

use olo_armada_host_identity::{
    DEFAULT_HOST_USER as ACCOUNT, ELEVATION_GROUP as GROUP, ELEVATION_QUERY_TIMEOUT_MS as QUERY_TIMEOUT_MS, ELEVATION_SOCKET_PATH as SOCKET_PATH,
};

type SudoPrint = unsafe extern "C" fn(c_int, *const c_char, ...) -> c_int;

#[repr(C)]
struct GroupPlugin {
    version: libc::c_uint,
    init: unsafe extern "C" fn(c_int, Option<SudoPrint>, *const *mut c_char) -> c_int,
    cleanup: extern "C" fn(),
    query: unsafe extern "C" fn(*const c_char, *const c_char, *const libc::passwd) -> c_int,
}

#[unsafe(no_mangle)]
static group_plugin: GroupPlugin = GroupPlugin { version: 1 << 16, init, cleanup, query };

unsafe extern "C" fn init(_: c_int, _: Option<SudoPrint>, _: *const *mut c_char) -> c_int {
    1
}

extern "C" fn cleanup() {}

unsafe extern "C" fn query(user: *const c_char, group: *const c_char, _: *const libc::passwd) -> c_int {
    if user.is_null() || group.is_null() {
        return 0;
    }
    // Sudoers supplies two NUL-terminated strings for the lifetime of the call.
    if unsafe { CStr::from_ptr(user) }.to_bytes() != ACCOUNT.as_bytes() || unsafe { CStr::from_ptr(group) }.to_bytes() != GROUP.as_bytes() {
        return 0;
    }
    i32::from(approved())
}

fn approved() -> bool {
    let socket = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, 0) };
    if socket < 0 {
        return false;
    }
    let granted = exchange(socket);
    unsafe { libc::close(socket) };
    granted
}

fn exchange(socket: c_int) -> bool {
    let mut address: libc::sockaddr_un = unsafe { zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (slot, byte) in address.sun_path.iter_mut().zip(SOCKET_PATH.bytes()) {
        *slot = byte as c_char;
    }
    if unsafe { libc::connect(socket, (&raw const address).cast(), size_of::<libc::sockaddr_un>() as _) } != 0 {
        return false;
    }
    let mut root: libc::ucred = unsafe { zeroed() };
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;
    if unsafe { libc::getsockopt(socket, libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut root).cast(), &mut length) } != 0
        || length as usize != size_of::<libc::ucred>()
        || root.uid != 0
        || root.pid <= 0
    {
        return false;
    }
    let message = b"check";
    if unsafe { libc::send(socket, message.as_ptr().cast(), message.len(), libc::MSG_NOSIGNAL) } != message.len() as isize {
        return false;
    }
    let mut watch = libc::pollfd { fd: socket, events: libc::POLLIN, revents: 0 };
    if unsafe { libc::poll(&mut watch, 1, QUERY_TIMEOUT_MS) } != 1 || watch.revents & libc::POLLIN == 0 {
        return false;
    }
    let mut answer = 0u8;
    unsafe { libc::recv(socket, (&raw mut answer).cast(), 1, libc::MSG_TRUNC) == 1 && answer == b'1' }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &PanicInfo<'_>) -> ! {
    unsafe { libc::abort() }
}
