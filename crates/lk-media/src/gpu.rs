use crate::frame::Nv12;
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock, Weak};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice3;
use windows::core::Interface;

pub(crate) struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub video: ID3D11VideoDevice,
    pub video_context: ID3D11VideoContext,
    lock: ID3D10Multithread,
}

pub(crate) struct Guard<'a>(&'a ID3D10Multithread);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        unsafe { self.0.Leave() };
    }
}

static CURRENT: Mutex<Weak<Gpu>> = Mutex::new(Weak::new());

impl Gpu {
    pub fn get() -> Option<Arc<Gpu>> {
        let mut current = CURRENT.lock();
        if let Some(gpu) = current.upgrade().filter(|g| unsafe { g.device.GetDeviceRemovedReason() }.is_ok()) {
            return Some(gpu);
        }
        let gpu = Arc::new(Self::create()?);
        *current = Arc::downgrade(&gpu);
        Some(gpu)
    }

    fn create() -> Option<Gpu> {
        let (mut device, mut context) = (None, None);
        let made = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if let Err(e) = made {
            log::warn!("sin Direct3D 11: {e}");
            return None;
        }
        let (device, context) = (device?, context?);
        let lock: ID3D10Multithread = context.cast().ok()?;
        unsafe {
            let _ = lock.SetMultithreadProtected(true);
        }
        Some(Gpu { video: device.cast().ok()?, video_context: context.cast().ok()?, device, context, lock })
    }

    pub fn lock(&self) -> Guard<'_> {
        unsafe { self.lock.Enter() };
        Guard(&self.lock)
    }

    pub fn trim(&self) {
        let _guard = self.lock();
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(d) = self.device.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }

    pub fn hevc_main10(&self) -> bool {
        self.decodes(&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, DXGI_FORMAT_P010)
    }

    fn decodes(&self, profile: &windows::core::GUID, format: DXGI_FORMAT) -> bool {
        unsafe {
            (0..self.video.GetVideoDecoderProfileCount()).any(|i| self.video.GetVideoDecoderProfile(i).is_ok_and(|p| p == *profile))
                && self.video.CheckVideoDecoderFormat(profile, format).is_ok_and(|ok| ok.as_bool())
        }
    }

    pub fn read_back(&self, texture: &ID3D11Texture2D, slice: u32, reuse: &mut Option<ID3D11Texture2D>) -> windows::core::Result<Nv12> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            let same = reuse.as_ref().is_some_and(|t| {
                let mut d = D3D11_TEXTURE2D_DESC::default();
                t.GetDesc(&mut d);
                (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format)
            });
            if !same {
                let want = D3D11_TEXTURE2D_DESC {
                    ArraySize: 1,
                    MipLevels: 1,
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                    ..desc
                };
                *reuse = None;
                self.device.CreateTexture2D(&want, None, Some(reuse))?;
            }
            let Some(staging) = reuse.as_ref() else { return Err(windows::core::Error::from_thread()) };
            {
                let _guard = self.lock();
                self.context.CopySubresourceRegion(staging, 0, 0, 0, 0, texture, slice, None);
                self.context.Flush();
            }
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            loop {
                match self.context.Map(staging, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut map)) {
                    Ok(()) => break,
                    Err(e) if e.code() == windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING => {
                        std::thread::sleep(std::time::Duration::from_micros(500));
                    }
                    Err(e) => return Err(e),
                }
            }
            let stride = map.RowPitch as usize;
            let size = stride * desc.Height as usize * 3 / 2;
            let data = std::slice::from_raw_parts(map.pData as *const u8, size);
            let deep = desc.Format == DXGI_FORMAT_P010;
            let (data, stride) =
                if deep { (data.as_chunks::<2>().0.iter().map(|b| b[1]).collect(), stride / 2) } else { (data.to_vec(), stride) };
            self.context.Unmap(staging, 0);
            Ok(Nv12 { data, stride, height: desc.Height as usize })
        }
    }
}

pub(crate) fn hardware_hevc() -> bool {
    static YES: OnceLock<bool> = OnceLock::new();
    *YES.get_or_init(|| {
        std::env::var_os("LK_DEV_NOHEVC").is_none()
            && Gpu::get().is_some_and(|g| g.decodes(&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12))
    })
}
