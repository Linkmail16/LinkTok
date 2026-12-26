use std::time::Instant;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::CreateEventW;
use windows::core::Result;

const BUFFER_MS: i64 = 50;

pub(crate) struct Output {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    pub event: HANDLE,
    pub rate: u32,
    size: u32,
    freq: f64,
    qpc: f64,
    pub written: u64,
    pub started: bool,
    device: String,
    checked: Instant,
    gain: f32,
}

fn device() -> Result<(IMMDevice, String)> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        if let Ok(name) = std::env::var("LK_DEV_AUDIO") {
            let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let d = list.Item(i)?;
                if d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string().contains(&name) {
                    return Ok((d, String::new()));
                }
            }
            return Err(windows::core::Error::from_hresult(AUDCLNT_E_DEVICE_INVALIDATED));
        }
        let d = all.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let id = d.GetId()?;
        let text = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0.cast()));
        Ok((d, text))
    }
}

impl Output {
    pub fn open(rate: u32, _tick: &std::sync::Arc<crate::os::Tick>) -> Result<Self> {
        unsafe {
            let (device, id) = device()?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEXTENSIBLE {
                Format: WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                    nChannels: 2,
                    nSamplesPerSec: rate,
                    nAvgBytesPerSec: rate * 8,
                    nBlockAlign: 8,
                    wBitsPerSample: 32,
                    cbSize: 22,
                },
                Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 32 },
                dwChannelMask: 3,
                SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            };
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | AUDCLNT_STREAMFLAGS_NOPERSIST;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_MS * 10_000, 0, (&raw const format).cast(), None)?;
            let event = CreateEventW(None, false, false, None)?;
            let set = || -> Result<_> {
                client.SetEventHandle(event)?;
                let clock: IAudioClock = client.GetService()?;
                Ok((client.GetService::<IAudioRenderClient>()?, clock.GetFrequency()? as f64, clock, client.GetBufferSize()?))
            };
            let (render, freq, clock, size) = set().inspect_err(|_| {
                let _ = CloseHandle(event);
            })?;
            let mut qpc = 0;
            let _ = QueryPerformanceFrequency(&mut qpc);
            Ok(Self {
                client,
                render,
                clock,
                event,
                rate,
                size,
                freq,
                qpc: qpc.max(1) as f64,
                written: 0,
                started: false,
                device: id,
                checked: Instant::now(),
                gain: 0.0,
            })
        }
    }

    pub fn moved(&mut self) -> bool {
        if self.device.is_empty() || self.checked.elapsed().as_millis() < 1000 {
            return false;
        }
        self.checked = Instant::now();
        device().is_ok_and(|(_, id)| id != self.device)
    }

    pub fn ran_dry(&self, room: usize) -> bool {
        room == self.size as usize
    }

    pub fn room(&self) -> Result<usize> {
        Ok((self.size - unsafe { self.client.GetCurrentPadding()? }.min(self.size)) as usize)
    }

    pub fn write(&mut self, data: &[[f32; 2]], volume: f32) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        unsafe {
            let to = self.render.GetBuffer(data.len() as u32)?.cast::<[f32; 2]>();
            let to = std::slice::from_raw_parts_mut(to, data.len());
            let step = (volume - self.gain) / data.len() as f32;
            for (i, (o, s)) in to.iter_mut().zip(data).enumerate() {
                let g = self.gain + step * (i + 1) as f32;
                *o = [s[0] * g, s[1] * g];
            }
            self.gain = volume;
            self.render.ReleaseBuffer(data.len() as u32, 0)?;
        }
        self.written += data.len() as u64;
        Ok(())
    }

    pub fn played(&self) -> Result<f64> {
        unsafe {
            let (mut at, mut when) = (0, 0);
            self.clock.GetPosition(&mut at, Some(&mut when))?;
            let mut frames = at as f64 / self.freq * self.rate as f64;
            if self.started && at > 0 {
                let mut now = 0;
                QueryPerformanceCounter(&mut now)?;
                let since = now as f64 / self.qpc - when as f64 / 1e7;
                frames += since.clamp(0.0, 0.1) * self.rate as f64;
            }
            Ok(frames.min(self.written as f64))
        }
    }

    pub fn start(&mut self) -> Result<()> {
        if !self.started {
            unsafe { self.client.Start()? };
            self.started = true;
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.started {
            let _ = unsafe { self.client.Stop() };
            self.started = false;
        }
    }

    pub fn reset(&mut self) -> Result<()> {
        self.stop();
        unsafe { self.client.Reset()? };
        self.written = 0;
        self.gain = 0.0;
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop();
        let _ = unsafe { CloseHandle(self.event) };
    }
}
