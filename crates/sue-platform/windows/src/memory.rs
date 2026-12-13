//! How much memory this computer and its graphics adapters have, for the
//! GPU canvas's page budget.
//!
//! - [`system_memory`]: the physical memory, through
//!   `GlobalMemoryStatusEx`.
//! - [`adapter_memory`]: an adapter's own memory, the system memory it
//!   may share and what Windows lets a program use of its local memory
//!   now, through DXGI.
//!
//! These are plain Win32 and DXGI calls with no safe route in the
//! `windows` crate; each block below says why it is sound.

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
    IDXGIAdapter3, IDXGIFactory1,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::Interface;

/// What DXGI says about a graphics adapter's memory, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdapterMemory {
    /// Memory of its own (a discrete card's; a little or none on an
    /// integrated GPU).
    pub dedicated: u64,
    /// System memory it may use besides.
    pub shared: u64,
    /// What Windows lets this program use of its local memory now
    /// (`QueryVideoMemoryInfo`), where it says.
    pub budget: Option<u64>,
}

/// The physical memory of this computer in bytes; `None` if Windows
/// does not say.
#[must_use]
#[allow(
    unsafe_code,
    reason = "the physical memory is a Win32 call with no safe route (standing approval, rule 13)"
)]
pub fn system_memory() -> Option<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a valid MEMORYSTATUSEX on this stack with its
    // length set, as the call asks; it only writes into it.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }.ok()?;
    (status.ullTotalPhys > 0).then_some(status.ullTotalPhys)
}

/// The memory of the adapter with PCI `vendor` and `device` ids (as
/// wgpu's `AdapterInfo` gives them), the first DXGI lists; `None` when no
/// adapter has them or DXGI does not answer.
#[must_use]
#[allow(
    unsafe_code,
    reason = "DXGI is COM, with no safe route in the windows crate (standing approval, rule 13)"
)]
pub fn adapter_memory(vendor: u32, device: u32) -> Option<AdapterMemory> {
    // SAFETY: CreateDXGIFactory1 takes no pointer of ours and answers a
    // counted COM interface, released when it drops.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    for index in 0..64 {
        // SAFETY: a valid factory; an index past the last adapter answers
        // an error (DXGI_ERROR_NOT_FOUND), which ends the search.
        let adapter = unsafe { factory.EnumAdapters1(index) }.ok()?;
        // SAFETY: a valid adapter; GetDesc1 fills a description it owns
        // and hands back by value.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if desc.VendorId != vendor || desc.DeviceId != device {
            continue;
        }
        let budget = adapter.cast::<IDXGIAdapter3>().ok().and_then(|adapter| {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: a valid adapter, node 0 (every adapter has it) and
            // `info`, a valid out structure on this stack.
            unsafe {
                adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &raw mut info)
            }
            .ok()
            .map(|()| info.Budget)
        });
        return Some(AdapterMemory {
            dedicated: desc.DedicatedVideoMemory as u64,
            shared: desc.SharedSystemMemory as u64,
            budget: budget.filter(|budget| *budget > 0),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_has_memory() {
        let total = system_memory().expect("Windows says how much memory there is");
        assert!(total >= 1 << 30, "{total}");
    }

    #[test]
    fn an_adapter_that_is_not_there_has_no_memory() {
        assert_eq!(adapter_memory(0xffff_fff0, 0xffff_fff0), None);
    }
}
