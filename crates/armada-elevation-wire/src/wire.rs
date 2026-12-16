//! Bounded kernel-credentialed socket calls. The sudo plugin touches only this socket.
use std::io;
use std::mem::{size_of, zeroed};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::time::{Duration, Instant};

use crate::{QUERY_TIMEOUT_MS, SOCKET_PATH};

pub const DIRECTORY: &str = "/run/olo-armada-elevation";
const DEADLINE: Duration = Duration::from_millis(QUERY_TIMEOUT_MS as u64);

fn address() -> libc::sockaddr_un {
    let mut address: libc::sockaddr_un = unsafe { zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (slot, byte) in address.sun_path.iter_mut().zip(SOCKET_PATH.bytes()) {
        *slot = byte as libc::c_char;
    }
    address
}

fn socket() -> io::Result<OwnedFd> {
    fd(unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, 0) })
}

pub fn fd(raw: RawFd) -> io::Result<OwnedFd> {
    result(raw)?;
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

pub fn result(value: libc::c_int) -> io::Result<libc::c_int> {
    if value < 0 { Err(io::Error::last_os_error()) } else { Ok(value) }
}

pub fn management(message: &[u8], answer: &mut [u8]) -> io::Result<usize> {
    let deadline = Instant::now().checked_add(Duration::from_secs(60)).ok_or(io::ErrorKind::TimedOut)?;
    let stream = connect_root()?;
    send(&stream, message)?;
    receive_by(&stream, answer, deadline)
}

pub fn watch() -> io::Result<OwnedFd> {
    let stream = connect_root()?;
    send(&stream, b"watch")?;
    Ok(stream)
}

pub fn next_change(stream: &OwnedFd) -> io::Result<()> {
    let mut watch = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    result(unsafe { libc::poll(&mut watch, 1, -1) })?;
    let mut answer = [0; 7];
    if read(stream, &mut answer)? == 7 && &answer == b"changed" { Ok(()) } else { Err(io::ErrorKind::InvalidData.into()) }
}

fn connect_root() -> io::Result<OwnedFd> {
    let stream = socket()?;
    let target = address();
    result(unsafe { libc::connect(stream.as_raw_fd(), (&raw const target).cast(), size_of::<libc::sockaddr_un>() as _) })?;
    if peer(&stream)?.uid != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(stream)
}

pub fn listen() -> io::Result<OwnedFd> {
    let listener = socket()?;
    let target = address();
    result(unsafe { libc::bind(listener.as_raw_fd(), (&raw const target).cast(), size_of::<libc::sockaddr_un>() as _) })?;
    result(unsafe { libc::listen(listener.as_raw_fd(), 32) })?;
    Ok(listener)
}

pub fn accept(listener: &OwnedFd) -> io::Result<OwnedFd> {
    fd(unsafe { libc::accept4(listener.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC) })
}

pub fn peer(stream: &OwnedFd) -> io::Result<libc::ucred> {
    let mut peer: libc::ucred = unsafe { zeroed() };
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;
    result(unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut peer).cast(), &mut length) })?;
    if length as usize != size_of::<libc::ucred>() || peer.pid <= 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(peer)
}

pub fn read(stream: &OwnedFd, buffer: &mut [u8]) -> io::Result<usize> {
    let deadline = Instant::now().checked_add(DEADLINE).ok_or(io::ErrorKind::TimedOut)?;
    receive_by(stream, buffer, deadline)
}

fn receive_by(stream: &OwnedFd, buffer: &mut [u8], deadline: Instant) -> io::Result<usize> {
    let mut watch = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let ready = unsafe { libc::poll(&mut watch, 1, remaining.as_millis().max(1) as i32) };
        match result(ready) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
            Ok(0) => return Err(io::ErrorKind::TimedOut.into()),
            Ok(_) => break,
        }
    }
    let count = unsafe { libc::recv(stream.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), libc::MSG_TRUNC) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    if count == 0 || count as usize > buffer.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(count as usize)
}

pub fn send(stream: &OwnedFd, message: &[u8]) -> io::Result<()> {
    let count = unsafe { libc::send(stream.as_raw_fd(), message.as_ptr().cast(), message.len(), libc::MSG_NOSIGNAL) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    if count as usize != message.len() {
        return Err(io::ErrorKind::WriteZero.into());
    }
    Ok(())
}
