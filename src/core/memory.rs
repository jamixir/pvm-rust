use crate::core::consts::{MEMORY_SIZE, MIN_ADDR, PAGES_PER_ACCESS_WORD, PAGE_SIZE};
use memmap::{MmapMut, MmapOptions};

#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Permission {
    None = 0b00,
    Read = 0b01,
    ReadWrite = 0b11,
}

impl From<u8> for Permission {
    fn from(value: u8) -> Self {
        match value {
            0b00 => Permission::None,
            0b01 => Permission::Read,
            0b11 => Permission::ReadWrite,
            _ => Permission::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemoryError {
    Fault { page_addr: usize },
    Panic,
}

#[derive(Debug)]
pub struct Memory {
    mmap: MmapMut,
    access: Vec<u64>,
}

impl Default for Memory {
    fn default() -> Self {
        Self::builder().build()
    }
}

pub struct MemoryBuilder {
    memory: Memory,
}

impl Memory {
    #[inline]
    pub fn builder() -> MemoryBuilder {
        let mmap = MmapOptions::new().len(MEMORY_SIZE).map_anon().unwrap();
        let total_pages = MEMORY_SIZE / PAGE_SIZE;
        let access_entries = total_pages.div_ceil(PAGES_PER_ACCESS_WORD);
        let memory = Memory {
            mmap,
            access: vec![0; access_entries],
        };
        MemoryBuilder { memory }
    }

    pub fn test_memory(num_pages: usize) -> Memory {
        let mmap = MmapOptions::new()
            .len(num_pages * PAGE_SIZE)
            .map_anon()
            .unwrap();
        let access_entries = num_pages.div_ceil(PAGES_PER_ACCESS_WORD);
        Memory {
            mmap,
            access: vec![u64::MAX; access_entries], // read and write are allowed
        }
    }

    #[inline(always)]
    pub fn read(&self, addr: usize, len: usize) -> Result<&[u8], MemoryError> {
        match self.first_inaccessible_page(addr, len, Permission::Read) {
            None => Ok(&self.mmap[addr..addr + len]),
            Some(page) => Err(Self::access_error(page)),
        }
    }

    #[inline(always)]
    pub fn write(&mut self, addr: usize, data: &[u8]) -> Result<(), MemoryError> {
        match self.first_inaccessible_page(addr, data.len(), Permission::ReadWrite) {
            None => Ok(self.mmap[addr..addr + data.len()].copy_from_slice(data)),
            Some(page) => Err(Self::access_error(page)),
        }
    }

    #[inline(always)]
    pub fn check_access(&self, addr: usize, len: usize, required_permission: Permission) -> bool {
        self.first_inaccessible_page(addr, len, required_permission).is_none()
    }

    // Formula (A.9) v0.8.0: panic below 2^16, otherwise fault on the lowest inaccessible page.
    // A page past the end of ram wraps to page 0, so an access wrapping past 2^32 panics.
    fn access_error(page: usize) -> MemoryError {
        let page_addr = (page * PAGE_SIZE) % MEMORY_SIZE;
        if page_addr < MIN_ADDR {
            MemoryError::Panic
        } else {
            MemoryError::Fault { page_addr }
        }
    }

    // Pages below 2^16 are never accessible, whatever their access bits say
    #[inline(always)]
    fn first_inaccessible_page(&self, addr: usize, len: usize, required_permission: Permission) -> Option<usize> {
        if len == 0 {
            return None;
        }
        let first_page = addr / PAGE_SIZE;
        let Some(last_byte) = addr.checked_add(len - 1) else {
            return Some(first_page);
        };
        let required_bits = required_permission as u64;
        (first_page..=last_byte / PAGE_SIZE).find(|&page| {
            let entry = self.access.get(page / PAGES_PER_ACCESS_WORD).copied().unwrap_or(0);
            let page_permission = (entry >> ((page % PAGES_PER_ACCESS_WORD) * 2)) & 0b11;
            page < MIN_ADDR / PAGE_SIZE
                || page * PAGE_SIZE >= self.mmap.len()
                || page_permission & required_bits != required_bits
        })
    }

    #[inline]
    pub fn set_access(&mut self, addr: usize, len: usize, permission: Permission) {
        let start_page = addr >> 12;
        let end_page = (addr + len).div_ceil(PAGE_SIZE);
        let permission_bits = permission as u64;

        unsafe {
            for page in start_page..end_page {
                let entry_idx = page >> 5; // (page / 32)
                let bit_offset = (page & 31) << 1; // (page % 32) * 2
                let mask = 0b11u64 << bit_offset;
                let entry = self.access.get_unchecked_mut(entry_idx);
                // Clear the 2 bits for this page
                *entry &= !mask;
                // Set the new permissions
                *entry |= permission_bits << bit_offset;
            }
        }
    }
}

impl MemoryBuilder {
    #[inline(always)]
    pub fn get_mut_slice(&mut self, addr: usize, len: usize) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.memory.mmap.as_mut_ptr().add(addr), len) }
    }

    #[inline(always)]
    pub fn set_access(&mut self, addr: usize, len: usize, permission: Permission) {
        self.memory.set_access(addr, len, permission);
    }

    #[inline(always)]
    pub fn build(self) -> Memory {
        self.memory
    }
}
