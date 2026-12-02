// Spike tool, not part of the application. GPL-3.0-or-later.
//! The memory under test: one anonymous mapping, released on drop.

use std::{io, ptr, slice};

/// A private anonymous mapping of whole 64-bit words.
pub struct Region {
    start: ptr::NonNull<u64>,
    words: usize,
}

impl Region {
    /// Maps `bytes` of zero-filled memory. Nothing is resident until it is written.
    ///
    /// # Errors
    ///
    /// Returns the OS error when the mapping is refused.
    pub fn new(bytes: usize) -> io::Result<Self> {
        let words = bytes / size_of::<u64>();
        // SAFETY: a fresh anonymous mapping at an address chosen by the kernel touches no
        // existing memory; the arguments are valid for mmap.
        let address = unsafe {
            libc::mmap(
                ptr::null_mut(),
                words * size_of::<u64>(),
                libc::PROT_READ | libc::PROT_WRITE,
                // NORESERVE: with the default overcommit heuristic a mapping close to the size
                // of the free memory is refused otherwise.
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let start = ptr::NonNull::new(address.cast::<u64>())
            .ok_or_else(|| io::Error::other("mmap returned a null mapping"))?;
        Ok(Self { start, words })
    }

    pub fn start(&self) -> usize {
        self.start.as_ptr() as usize
    }

    pub fn bytes(&self) -> usize {
        self.words * size_of::<u64>()
    }

    /// Asks for transparent huge pages. Only a hint: the result shows in `AnonHugePages`.
    pub fn advise_huge_pages(&self) {
        // SAFETY: the range is exactly the mapping owned by self.
        unsafe {
            libc::madvise(
                self.start.as_ptr().cast(),
                self.bytes(),
                libc::MADV_HUGEPAGE,
            )
        };
    }

    /// Pins the mapping in RAM so it cannot be swapped.
    ///
    /// # Errors
    ///
    /// Fails with `ENOMEM` above `RLIMIT_MEMLOCK`, which for unprivileged processes is 8 MiB on
    /// some systems and an eighth of the RAM on others.
    pub fn lock(&self) -> io::Result<()> {
        // SAFETY: the range is exactly the mapping owned by self.
        let result = unsafe { libc::mlock(self.start.as_ptr().cast(), self.bytes()) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn as_mut_slice(&mut self) -> &mut [u64] {
        // SAFETY: the mapping is page-aligned, readable, writable, zero-initialised, `words`
        // long and exclusively owned by self; the borrow of self keeps it alive and unaliased.
        unsafe { slice::from_raw_parts_mut(self.start.as_ptr(), self.words) }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: the range is exactly the mapping created in `new`, and no slice outlives self.
        unsafe { libc::munmap(self.start.as_ptr().cast(), self.bytes()) };
    }
}
