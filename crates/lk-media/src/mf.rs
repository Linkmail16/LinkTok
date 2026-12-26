use crate::bits::{AvcSps, nals};
use crate::demux::{AudioCodec, parse_asc};
use crate::frame::{Color, Frame, Nv12, Pixels, Sound, VideoDecoder, stereo};
use crate::gpu::Gpu;
use std::mem::ManuallyDrop;
use std::sync::{Arc, OnceLock};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, HRESULT, IUnknown, Interface, Result as WinResult, s, w};

type Create<T> = unsafe extern "system" fn(*mut Option<T>) -> HRESULT;
struct Api {
    media_type: Create<IMFMediaType>,
    sample: Create<IMFSample>,
    memory: unsafe extern "system" fn(u32, *mut Option<IMFMediaBuffer>) -> HRESULT,
    manager: unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT,
}

#[allow(clippy::missing_transmute_annotations)]
fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let start: unsafe extern "system" fn(u32, u32) -> HRESULT = std::mem::transmute(GetProcAddress(lib, s!("MFStartup"))?);
        start(MF_VERSION, MFSTARTUP_LITE).ok().ok()?;
        Some(Api {
            media_type: std::mem::transmute::<_, Create<IMFMediaType>>(GetProcAddress(lib, s!("MFCreateMediaType"))?),
            sample: std::mem::transmute::<_, Create<IMFSample>>(GetProcAddress(lib, s!("MFCreateSample"))?),
            memory: std::mem::transmute(GetProcAddress(lib, s!("MFCreateMemoryBuffer"))?),
            manager: std::mem::transmute(GetProcAddress(lib, s!("MFCreateDXGIDeviceManager"))?),
        })
    })
    .as_ref()
    .ok_or_else(|| "Faltan los componentes multimedia de Windows".into())
}

fn made<T>(f: impl FnOnce(*mut Option<T>) -> HRESULT) -> WinResult<T> {
    let mut out = None;
    f(&mut out).ok()?;
    out.ok_or_else(windows::core::Error::from_thread)
}

pub(crate) fn init_thread() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

const SHIFT: i64 = 3_600_000_000;

fn sample_of(data: &[u8], pts: i64) -> WinResult<IMFSample> {
    let api = api().map_err(|_| windows::core::Error::from_thread())?;
    unsafe {
        let buffer = made(|o| (api.memory)(data.len() as u32, o))?;
        let mut to = std::ptr::null_mut();
        buffer.Lock(&mut to, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(data.len() as u32)?;
        let sample = made(|o| (api.sample)(o))?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime((pts + SHIFT) * 10)?;
        Ok(sample)
    }
}

enum Pulled {
    Sample(IMFSample),
    Changed,
    Empty,
}

struct Transform {
    mft: IMFTransform,
    provides: bool,
    size: u32,
}

unsafe impl Send for Transform {}

impl Transform {
    fn new(class: &GUID) -> WinResult<Self> {
        init_thread();
        let mft = unsafe { CoCreateInstance(class, None::<&IUnknown>, CLSCTX_INPROC_SERVER)? };
        Ok(Self { mft, provides: false, size: 0 })
    }

    fn pick_output(&mut self, subtype: &GUID) -> WinResult<IMFMediaType> {
        unsafe {
            let mut i = 0;
            let kind = loop {
                let kind = self.mft.GetOutputAvailableType(0, i)?;
                if kind.GetGUID(&MF_MT_SUBTYPE)? == *subtype {
                    break kind;
                }
                i += 1;
            };
            self.mft.SetOutputType(0, &kind, 0)?;
            let info = self.mft.GetOutputStreamInfo(0)?;
            let own = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
            self.provides = info.dwFlags & own != 0;
            self.size = info.cbSize;
            Ok(kind)
        }
    }

    fn start(&self) -> WinResult<()> {
        unsafe {
            self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
        }
    }

    fn pull(&self) -> WinResult<Pulled> {
        unsafe {
            let sample = if self.provides {
                None
            } else {
                let api = api().map_err(|_| windows::core::Error::from_thread())?;
                let sample = made(|o| (api.sample)(o))?;
                sample.AddBuffer(&made(|o| (api.memory)(self.size.max(1), o))?)?;
                Some(sample)
            };
            let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(sample), ..Default::default() }];
            let mut status = 0;
            let result = self.mft.ProcessOutput(0, &mut out, &mut status);
            let [out] = out;
            let sample = ManuallyDrop::into_inner(out.pSample);
            drop(ManuallyDrop::into_inner(out.pEvents));
            match result {
                Ok(()) => Ok(sample.map_or(Pulled::Empty, Pulled::Sample)),
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(Pulled::Empty),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => Ok(Pulled::Changed),
                Err(e) => Err(e),
            }
        }
    }

    fn flush(&self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

pub(crate) struct H264 {
    t: Transform,
    gpu: Option<Arc<Gpu>>,
    _manager: Option<IMFDXGIDeviceManager>,
    len_size: usize,
    params: Vec<u8>,
    sps: Option<AvcSps>,
    data: Vec<u8>,
    stride: usize,
    rows: usize,
    area: (u32, u32, u32, u32),
    color: Color,
    rotation: u16,
    waiting: bool,
    broken: bool,
}

unsafe impl Send for H264 {}

struct Hold(#[allow(dead_code)] IMFSample);
unsafe impl Send for Hold {}
unsafe impl Sync for Hold {}

fn whole(e: windows::core::Error) -> String {
    format!("No se pudo decodificar el video: {e}")
}

impl H264 {
    pub fn new(config: &[u8], rotation: u16) -> Result<Self, String> {
        let gpu = if std::env::var_os("LK_DEV_NOGPU").is_some() { None } else { Gpu::get() };
        let sps = first_sps(config);
        let fits = |d: &H264| {
            let here = d.gpu.as_ref().zip(gpu.as_ref()).is_some_and(|(a, b)| Arc::ptr_eq(a, b));
            match sps.zip(d.sps).filter(|_| here) {
                Some((a, b)) if (a.size, a.crop) == (b.size, b.crop) => 2,
                Some((a, b)) if a.size != b.size => 1,
                _ => 0,
            }
        };
        if let Some(mut old) = crate::spare::take_h264(fits) {
            old.rotation = rotation;
            old.set_config(config)?;
            return Ok(old);
        }
        match Self::build(config, rotation, gpu.clone()) {
            Err(e) if gpu.is_some() => {
                log::warn!("H.264 sin la gráfica: {e}");
                Self::build(config, rotation, None)
            }
            other => other,
        }
    }

    fn build(config: &[u8], rotation: u16, gpu: Option<Arc<Gpu>>) -> Result<Self, String> {
        let api = api()?;
        let t = Transform::new(&CLSID_MSH264DecoderMFT).map_err(whole)?;
        let mut manager = None;
        let mut start = || -> WinResult<()> {
            unsafe {
                if let Some(gpu) = &gpu {
                    let mut token = 0;
                    let m = made(|o| (api.manager)(&mut token, o))?;
                    m.ResetDevice(&gpu.device, token)?;
                    t.mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, m.as_raw() as usize)?;
                    manager = Some(m);
                    t.mft.GetAttributes()?.SetUINT32(&MF_LOW_LATENCY, 1)?;
                    if let Ok(a) = t.mft.GetOutputStreamAttributes(0) {
                        let _ = a.SetUINT32(&MF_SA_MINIMUM_OUTPUT_SAMPLE_COUNT, 6);
                    }
                } else if let Ok(a) = t.mft.GetAttributes() {
                    let _ = a.SetUINT32(&CODECAPI_AVDecNumWorkerThreads, 4);
                }
                let kind = made(|o| (api.media_type)(o))?;
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                t.mft.SetInputType(0, &kind, 0)?;
                Ok(())
            }
        };
        start().map_err(whole)?;
        let mut me = H264 {
            t,
            gpu,
            _manager: manager,
            len_size: 4,
            params: Vec::new(),
            sps: None,
            data: Vec::new(),
            stride: 0,
            rows: 0,
            area: (0, 0, 0, 0),
            color: Color::new(1, false, 1080),
            rotation,
            waiting: true,
            broken: false,
        };
        me.set_config(config)?;
        me.output_type().map_err(whole)?;
        me.t.start().map_err(whole)?;
        Ok(me)
    }

    fn output_type(&mut self) -> WinResult<()> {
        let kind = self.t.pick_output(&MFVideoFormat_NV12)?;
        unsafe {
            let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((size >> 32) as u32, size as u32);
            self.stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(w as usize, |s| (s as i32).unsigned_abs() as usize);
            self.rows = h as usize;
            let mut area = MFVideoArea::default();
            let raw = std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
            self.area = match kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, raw, None) {
                Ok(()) => (area.OffsetX.value as u32, area.OffsetY.value as u32, area.Area.cx as u32, area.Area.cy as u32),
                Err(_) => (0, 0, w, h),
            };
            let code = match kind.GetUINT32(&MF_MT_YUV_MATRIX) {
                Ok(1) => 1,
                Ok(2) => 6,
                Ok(4 | 5) => 9,
                _ => 2,
            };
            let full = kind.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).is_ok_and(|r| r as i32 == MFNominalRange_0_255.0);
            self.color = Color::new(code, full, self.area.3);
        }
        self.own_color();
        Ok(())
    }

    fn own_color(&mut self) {
        if let Some(s) = self.sps.filter(|_| self.area.3 > 0) {
            self.color = Color::new(s.matrix, s.full_range, self.area.3);
        }
    }

    fn receive(&mut self, out: &mut Vec<Frame>) -> Result<(), String> {
        loop {
            match self.t.pull().map_err(whole)? {
                Pulled::Empty => return Ok(()),
                Pulled::Changed => self.output_type().map_err(whole)?,
                Pulled::Sample(sample) => {
                    let frame = self.frame(sample).map_err(whole)?;
                    out.push(frame);
                }
            }
        }
    }

    fn frame(&self, sample: IMFSample) -> WinResult<Frame> {
        unsafe {
            let pts = sample.GetSampleTime()? / 10 - SHIFT;
            let buffer = sample.GetBufferByIndex(0)?;
            let pixels = if let (Some(gpu), Ok(dx)) = (&self.gpu, buffer.cast::<IMFDXGIBuffer>()) {
                let mut texture: Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D> = None;
                dx.GetResource(&windows::Win32::Graphics::Direct3D11::ID3D11Texture2D::IID, &mut texture as *mut _ as *mut _)?;
                let texture = texture.ok_or_else(windows::core::Error::from_thread)?;
                Pixels::Gpu { gpu: gpu.clone(), texture, slice: dx.GetSubresourceIndex()?, _hold: Box::new(Hold(sample)) }
            } else {
                let (mut data, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut len))?;
                let data = std::slice::from_raw_parts(data, len as usize).to_vec();
                buffer.Unlock()?;
                Pixels::Cpu(Nv12 { data, stride: self.stride, height: self.rows })
            };
            let (x, y, width, height) = self.area;
            let hardware = matches!(pixels, Pixels::Gpu { .. });
            Ok(Frame {
                id: Frame::new_id(),
                hardware,
                pts,
                pixels,
                x,
                y,
                width,
                height,
                color: self.color,
                rotation: self.rotation,
                notes: Vec::new(),
            })
        }
    }
}

impl VideoDecoder for H264 {
    fn send(&mut self, data: &[u8], pts: i64, key: bool, out: &mut Vec<Frame>) -> Result<(), String> {
        if self.waiting && !key {
            return Ok(());
        }
        let mut annex = std::mem::take(&mut self.data);
        annex.clear();
        if key && !nals(data, self.len_size).any(|n| n.first().is_some_and(|b| b & 31 == 7)) {
            annex.extend_from_slice(&self.params);
        }
        for nal in nals(data, self.len_size).filter(|n| !n.is_empty()) {
            annex.extend_from_slice(&[0, 0, 0, 1]);
            annex.extend_from_slice(nal);
        }
        let sample = sample_of(&annex, pts);
        self.data = annex;
        let sample = sample.map_err(whole)?;
        self.waiting = false;
        for _ in 0..100 {
            match unsafe { self.t.mft.ProcessInput(0, &sample, 0) } {
                Ok(()) => return self.receive(out),
                Err(e) if e.code() == MF_E_NOTACCEPTING => self.receive(out)?,
                Err(e) => return Err(whole(e)),
            }
        }
        Err("El decodificador de video no responde".into())
    }

    fn drain(&mut self, out: &mut Vec<Frame>) -> Result<(), String> {
        unsafe {
            let _ = self.t.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            self.t.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).map_err(whole)?;
            self.receive(out)?;
            let _ = self.t.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
        }
        self.waiting = true;
        Ok(())
    }

    fn flush(&mut self) {
        self.t.flush();
        self.waiting = true;
    }

    fn set_config(&mut self, config: &[u8]) -> Result<(), String> {
        let bad = || "La cabecera del video está dañada".to_owned();
        self.sps = first_sps(config);
        self.len_size = (*config.get(4).ok_or_else(bad)? & 3) as usize + 1;
        self.params.clear();
        let mut at = 5;
        for mask in [31, 255] {
            let n = *config.get(at).ok_or_else(bad)? & mask;
            at += 1;
            for _ in 0..n {
                let len = u16::from_be_bytes(config.get(at..at + 2).ok_or_else(bad)?.try_into().map_err(|_| bad())?) as usize;
                self.params.extend_from_slice(&[0, 0, 0, 1]);
                self.params.extend_from_slice(config.get(at + 2..at + 2 + len).ok_or_else(bad)?);
                at += 2 + len;
            }
        }
        self.own_color();
        Ok(())
    }
}

fn first_sps(config: &[u8]) -> Option<AvcSps> {
    let len = u16::from_be_bytes(config.get(6..8)?.try_into().ok()?) as usize;
    AvcSps::parse(config.get(8..8 + len)?)
}

pub(crate) struct Reused(Option<H264>);
impl Reused {
    pub fn new(config: &[u8], rotation: u16) -> Result<Self, String> {
        H264::new(config, rotation).map(|d| Self(Some(d)))
    }
}

impl Drop for Reused {
    fn drop(&mut self) {
        if let Some(mut d) = self.0.take().filter(|d| d.gpu.is_some() && !d.broken) {
            d.flush();
            crate::spare::keep_h264(d);
        }
    }
}

impl VideoDecoder for Reused {
    fn send(&mut self, data: &[u8], pts: i64, key: bool, out: &mut Vec<Frame>) -> Result<(), String> {
        let Some(d) = &mut self.0 else { return Ok(()) };
        d.send(data, pts, key, out).inspect_err(|_| d.broken = true)
    }

    fn drain(&mut self, out: &mut Vec<Frame>) -> Result<(), String> {
        self.0.as_mut().map_or(Ok(()), |d| d.drain(out))
    }

    fn flush(&mut self) {
        if let Some(d) = &mut self.0 {
            d.flush();
        }
    }

    fn set_config(&mut self, config: &[u8]) -> Result<(), String> {
        self.0.as_mut().map_or(Ok(()), |d| d.set_config(config))
    }
}

pub(crate) struct AudioDecoder {
    t: Transform,
    float: bool,
    rate: u32,
    channels: usize,
}

fn mute(e: windows::core::Error) -> String {
    format!("No se pudo decodificar el sonido: {e}")
}

impl AudioDecoder {
    pub fn new(codec: &AudioCodec) -> Result<Self, String> {
        let api = api()?;
        let (class, format, rate, channels, extra) = match codec {
            AudioCodec::Aac(asc) => {
                let (rate, channels) = parse_asc(asc).ok_or("El sonido usa un formato desconocido")?;
                let mut extra = vec![0u8, 0, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                extra.extend_from_slice(asc);
                (CLSID_MSAACDecMFT, MFAudioFormat_AAC, rate, channels, extra)
            }
            AudioCodec::Mp3 { rate, channels } => {
                (CLSID_MP3, MFAudioFormat_MP3, *rate, *channels, vec![1, 0, 2, 0, 0, 0, 0xa1, 1, 1, 0, 0, 0])
            }
        };
        let mut t = Transform::new(&class).map_err(mute)?;
        unsafe {
            let kind = made(|o| (api.media_type)(o)).map_err(mute)?;
            let set = || -> WinResult<()> {
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                kind.SetGUID(&MF_MT_SUBTYPE, &format)?;
                kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
                kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels as u32)?;
                if format == MFAudioFormat_AAC {
                    kind.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
                    kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                } else {
                    kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16000)?;
                    kind.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 1)?;
                }
                kind.SetBlob(&MF_MT_USER_DATA, &extra)?;
                t.mft.SetInputType(0, &kind, 0)
            };
            set().map_err(mute)?;
        }
        t.size = 0;
        let mut me = Self { t, float: true, rate, channels: channels as usize };
        me.output_type().map_err(mute)?;
        me.t.start().map_err(mute)?;
        Ok(me)
    }

    fn output_type(&mut self) -> WinResult<()> {
        self.float = true;
        let kind = self.t.pick_output(&MFAudioFormat_Float).or_else(|_| {
            self.float = false;
            self.t.pick_output(&MFAudioFormat_PCM)
        })?;
        unsafe {
            self.rate = kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            self.channels = kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1) as usize;
        }
        Ok(())
    }

    pub fn send(&mut self, data: &[u8], pts: i64, out: &mut Vec<Sound>) -> Result<(), String> {
        let sample = sample_of(data, pts).map_err(mute)?;
        for _ in 0..100 {
            match unsafe { self.t.mft.ProcessInput(0, &sample, 0) } {
                Ok(()) => return self.receive(out),
                Err(e) if e.code() == MF_E_NOTACCEPTING => self.receive(out)?,
                Err(e) => {
                    log::debug!("paquete de sonido: {e}");
                    return Ok(());
                }
            }
        }
        Err("El decodificador de sonido no responde".into())
    }

    pub fn flush(&mut self) {
        self.t.flush();
    }

    fn receive(&mut self, out: &mut Vec<Sound>) -> Result<(), String> {
        loop {
            match self.t.pull() {
                Ok(Pulled::Empty) => return Ok(()),
                Ok(Pulled::Changed) => self.output_type().map_err(mute)?,
                Ok(Pulled::Sample(s)) => out.push(self.sound(s).map_err(mute)?),
                Err(e) => {
                    log::debug!("sonido: {e}");
                    return Ok(());
                }
            }
        }
    }

    fn sound(&self, sample: IMFSample) -> WinResult<Sound> {
        unsafe {
            let pts = sample.GetSampleTime()? / 10 - SHIFT;
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut len))?;
            let raw = std::slice::from_raw_parts(data, len as usize);
            let values: Vec<f32> = if self.float {
                raw.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
            } else {
                raw.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect()
            };
            buffer.Unlock()?;
            Ok(Sound { pts, rate: self.rate, data: stereo(values, self.channels) })
        }
    }
}

const CLSID_MP3: GUID = GUID::from_u128(0xbbeea841_0a63_4f52_a7ab_a9b3a84ed38a);
