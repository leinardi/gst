// Copyright 2026 Roberto Leinardi.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! The memory under test: one private anonymous mapping, released on drop.

use std::ffi::c_void;
use std::{io, ptr, slice};

use rustix::mm::{self, Advice, MapFlags, ProtFlags};

/// A private anonymous mapping of whole 64-bit words.
#[derive(Debug)]
pub struct Region {
    start: ptr::NonNull<u64>,
    words: usize,
}

impl Region {
    /// Maps `bytes` (rounded down to whole words) of zero-filled memory. Nothing is resident until
    /// it is written.
    ///
    /// # Errors
    ///
    /// Returns the OS error when the mapping is refused, and `InvalidInput` for an empty size.
    #[expect(unsafe_code, reason = "mmap: creating the mapping the region owns")]
    pub fn new(bytes: usize) -> io::Result<Self> {
        let words = bytes / size_of::<u64>();
        if words == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty region"));
        }
        // SAFETY: a fresh anonymous mapping at an address the kernel chooses (a null hint)
        // overlaps no existing memory of this process; the length is not zero.
        let address = unsafe {
            mm::mmap_anonymous(
                ptr::null_mut(),
                words * size_of::<u64>(),
                ProtFlags::READ | ProtFlags::WRITE,
                // NORESERVE: with the default overcommit heuristic a mapping close to the size of
                // the free memory is refused otherwise.
                MapFlags::PRIVATE | MapFlags::NORESERVE,
            )
        }?;
        let start = ptr::NonNull::new(address.cast::<u64>())
            .ok_or_else(|| io::Error::other("mmap returned a null mapping"))?;
        Ok(Self { start, words })
    }

    /// The address of the first byte.
    #[must_use]
    pub fn start(&self) -> usize {
        self.start.as_ptr().addr()
    }

    /// The size in bytes.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.words * size_of::<u64>()
    }

    /// Asks for transparent huge pages. Only a hint: what the kernel gave shows in
    /// `AnonHugePages`.
    ///
    /// # Errors
    ///
    /// The OS error when the kernel refuses the advice (no transparent huge pages).
    #[expect(unsafe_code, reason = "madvise on the mapping the region owns")]
    pub fn advise_huge_pages(&self) -> io::Result<()> {
        // SAFETY: the range is exactly the mapping owned by self; MADV_HUGEPAGE changes no
        // contents.
        unsafe { mm::madvise(self.as_void(), self.bytes(), Advice::LinuxHugepage) }?;
        Ok(())
    }

    /// Pins the words `start..start + words`, already resident, in RAM so they cannot be swapped.
    ///
    /// # Errors
    ///
    /// `ENOMEM` above `RLIMIT_MEMLOCK` (8 MiB for unprivileged processes on some systems, an
    /// eighth of the RAM on others); `InvalidInput` for a range outside the mapping.
    #[expect(
        unsafe_code,
        reason = "mlock on a range of the mapping the region owns"
    )]
    pub fn lock(&self, start: usize, words: usize) -> io::Result<()> {
        if start.checked_add(words).is_none_or(|end| end > self.words) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "outside the region",
            ));
        }
        // SAFETY: the range lies inside the mapping owned by self (checked above); mlock changes
        // no contents.
        unsafe {
            mm::mlock(
                self.start.as_ptr().add(start).cast(),
                words * size_of::<u64>(),
            )
        }?;
        Ok(())
    }

    /// Makes the words `start..start + words` resident and writable without writing them, with
    /// `MADV_POPULATE_WRITE` (Linux 5.14).
    ///
    /// # Errors
    ///
    /// `EINVAL` from a kernel without `MADV_POPULATE_WRITE`; `ENOMEM` when the memory cannot
    /// be had; `InvalidInput` for a range outside the mapping.
    #[expect(
        unsafe_code,
        reason = "madvise on a range of the mapping the region owns"
    )]
    pub fn populate(&self, start: usize, words: usize) -> io::Result<()> {
        if start.checked_add(words).is_none_or(|end| end > self.words) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "outside the region",
            ));
        }
        // SAFETY: the range lies inside the mapping owned by self (checked above);
        // MADV_POPULATE_WRITE faults pages in as a write would, without changing their contents.
        unsafe {
            mm::madvise(
                self.start.as_ptr().add(start).cast(),
                words * size_of::<u64>(),
                Advice::LinuxPopulateWrite,
            )
        }?;
        Ok(())
    }

    /// The words of the mapping.
    #[expect(unsafe_code, reason = "the slice view of the mapping the region owns")]
    pub fn as_mut_slice(&mut self) -> &mut [u64] {
        // SAFETY: the mapping is page-aligned (so aligned for u64), readable, writable,
        // zero-initialised, `words` long and owned by self alone; the mutable borrow of self keeps
        // it mapped and unaliased for the life of the slice.
        unsafe { slice::from_raw_parts_mut(self.start.as_ptr(), self.words) }
    }

    fn as_void(&self) -> *mut c_void {
        self.start.as_ptr().cast()
    }
}

impl Drop for Region {
    #[expect(unsafe_code, reason = "munmap of the mapping the region owns")]
    fn drop(&mut self) {
        // SAFETY: the range is exactly the mapping created in `new`, and no slice of it outlives
        // the borrow of self that made it. A failure leaves the mapping in place until exit, which
        // is harmless.
        let _unmapped = unsafe { mm::munmap(self.as_void(), self.bytes()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_is_zeroed_and_writable() {
        let mut region = Region::new(1 << 20).expect("a mebibyte maps");
        assert_eq!(region.bytes(), 1 << 20);
        assert_eq!(region.start() % 4096, 0);
        let words = region.as_mut_slice();
        assert!(words.iter().all(|&word| word == 0));
        words[12_345] = 7;
        assert_eq!(region.as_mut_slice()[12_345], 7);
    }

    #[test]
    fn a_range_outside_the_region_is_neither_locked_nor_populated() {
        let region = Region::new(1 << 20).expect("a mebibyte maps");
        let words = (1 << 20) / 8;
        assert!(region.lock(words - 512, 1024).is_err());
        assert!(region.populate(words, 1).is_err());
        assert!(region.lock(usize::MAX, 2).is_err());
    }

    #[test]
    fn an_empty_region_is_refused() {
        assert!(Region::new(7).is_err());
    }
}
