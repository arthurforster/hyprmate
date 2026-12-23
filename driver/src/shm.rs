//! Anonymous shared memory for `wl_shm`.

use std::ffi::c_void;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

pub struct Memory {
    fd: OwnedFd,
    ptr: *mut c_void,
    len: usize,
}

// SAFETY: plain memory owned by this value.
unsafe impl Send for Memory {}

impl Memory {
    pub fn new(len: usize) -> io::Result<Self> {
        // SAFETY: plain system calls, results are checked, the mapping is owned by `Memory`.
        unsafe {
            let fd = libc::memfd_create(c"hyprmate".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let fd = OwnedFd::from_raw_fd(fd);
            if libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) < 0 {
                return Err(io::Error::last_os_error());
            }
            // The compositor may rely on the size: nobody can shrink it any more.
            libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL);
            let ptr = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_POPULATE, fd.as_raw_fd(), 0);
            if ptr == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            Ok(Memory { fd, ptr, len })
        }
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping lives as long as self and has `len` bytes.
        unsafe { std::slice::from_raw_parts(self.ptr.cast(), self.len) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and borrowed mutably.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.cast(), self.len) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: mapped in `new`, not used after this.
        unsafe { libc::munmap(self.ptr, self.len) };
    }
}

/// Waits until one of `fds` is readable, for ever without a timeout. False on timeout.
pub fn poll_readable(fds: &[BorrowedFd], timeout: Option<std::time::Duration>) -> io::Result<bool> {
    let mut list: Vec<libc::pollfd> = fds.iter().map(|f| libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
    let ms = timeout.map_or(-1, |t| t.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32);
    // SAFETY: `list` is valid for its length.
    let n = unsafe { libc::poll(list.as_mut_ptr(), list.len() as libc::nfds_t, ms) };
    match n {
        0 => Ok(false),
        n if n > 0 => Ok(true),
        _ => match io::Error::last_os_error() {
            e if e.kind() == io::ErrorKind::Interrupted => Ok(false),
            e => Err(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    #[test]
    fn memory_and_polling() {
        let mut m = Memory::new(10_000).unwrap();
        assert!(m.bytes().iter().all(|b| *b == 0));
        m.bytes_mut()[9_999] = 7;
        assert_eq!(m.bytes()[9_999], 7);
        let (a, mut b) = UnixStream::pair().unwrap();
        assert!(!poll_readable(&[a.as_fd()], Some(Duration::from_millis(1))).unwrap());
        b.write_all(b"x").unwrap();
        assert!(poll_readable(&[a.as_fd()], None).unwrap());
    }
}
