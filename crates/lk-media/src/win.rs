use crate::demux::{VideoCodec, VideoInfo};
use crate::frame::VideoDecoder;
use crate::gpu::Gpu;
use crate::{hevc, mf};
use std::fs::File;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

pub(crate) use crate::audio::Output;
pub(crate) use crate::frame::Sound;
pub(crate) use crate::gl::View;
pub(crate) use crate::gpu::hardware_hevc;
pub(crate) use crate::mf::{AudioDecoder, init_thread};
pub(crate) use crate::spare::Alive;
pub(crate) type Result<T> = windows::core::Result<T>;

pub(crate) fn video_decoder(info: &VideoInfo) -> std::result::Result<Box<dyn VideoDecoder>, String> {
    Ok(match info.codec {
        VideoCodec::H264 => Box::new(mf::Reused::new(&info.config, info.rotation)?),
        VideoCodec::Hevc => Box::new(hevc::Decoder::new(&info.config, info.rotation)?),
    })
}

pub(crate) fn warm_up() -> Option<Arc<Gpu>> {
    let ready = Gpu::get();
    hardware_hevc();
    ready
}

pub(crate) fn gpu_name() -> String {
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::core::Interface;
    let name = Gpu::get().and_then(|g| unsafe {
        let d = g.device.cast::<IDXGIDevice>().ok()?.GetAdapter().ok()?.GetDesc().ok()?;
        Some(String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_owned())
    });
    name.unwrap_or_else(|| "ninguna".into())
}

pub(crate) struct Tick(HANDLE);
unsafe impl Send for Tick {}
unsafe impl Sync for Tick {}
impl Tick {
    pub fn new() -> Self {
        Self(unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default())
    }

    pub fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Tick {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) struct Timer(HANDLE);
impl Timer {
    pub fn new() -> Self {
        let access = TIMER_ALL_ACCESS.0;
        Self(unsafe {
            CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, access)
                .or_else(|_| CreateWaitableTimerExW(None, None, 0, access))
                .unwrap_or_default()
        })
    }

    pub fn wait(&self, tick: &Tick, out: Option<&Output>, us: Option<i64>) {
        unsafe {
            let mut handles = [tick.0; 3];
            let mut n = 1;
            if let Some(o) = out {
                handles[n] = o.event;
                n += 1;
            }
            if let Some(us) = us {
                let due = -(us.clamp(500, 1_000_000) * 10);
                if SetWaitableTimer(self.0, &due, 0, None, None, false).is_ok() {
                    handles[n] = self.0;
                    n += 1;
                }
            }
            WaitForMultipleObjects(&handles[..n], false, if n == 1 { INFINITE } else { 1000 });
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn urgent_thread() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}

pub(crate) fn read_at(file: &File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    file.seek_read(buf, at)
}

pub(crate) fn write_at(file: &File, data: &[u8], at: u64) -> std::io::Result<usize> {
    file.seek_write(data, at)
}

pub(crate) fn part_file(path: &Path, total: u64) -> std::io::Result<File> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
    let file = File::options().read(true).write(true).create_new(true).share_mode(7).open(path)?;
    let mut got = 0;
    unsafe {
        let _ = DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_SET_SPARSE, None, 0, None, 0, Some(&mut got), None);
    }
    let _ = file.set_len(total);
    Ok(file)
}

pub(crate) fn temp_dir() -> PathBuf {
    std::env::temp_dir()
}

pub(crate) fn downloads() -> PathBuf {
    let known = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
            let path = p.to_string().ok().map(PathBuf::from);
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
            path
        })
    };
    known.unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Downloads"))
}

pub(crate) fn open_folder(dir: &Path) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_os_str()), None, None, SW_SHOWNORMAL) };
}
