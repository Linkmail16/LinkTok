use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Memory::{GetProcessHeaps, HEAP_INFORMATION_CLASS, HeapSetInformation};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

pub fn trim(cold: bool) {
    let info = [1u32, 0];
    let mut heaps = [HANDLE::default(); 64];
    unsafe {
        let count = (GetProcessHeaps(&mut heaps) as usize).min(heaps.len());
        for heap in &heaps[..count] {
            let _ = HeapSetInformation(Some(*heap), HEAP_INFORMATION_CLASS(3), Some(info.as_ptr().cast()), size_of_val(&info));
        }
        if cold {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}
