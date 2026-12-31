use super::{av, va};
use crate::demux::{AudioCodec, VideoCodec, VideoInfo};
use crate::frame::{Color, Frame, Nv12, Pixels, Sound, VideoDecoder, stereo};
use std::ffi::{CStr, c_char, c_int};

const AGAIN: c_int = -libc::EAGAIN;
const EOF: c_int = -0x2046_4f45;
const VAAPI: av::AVPixelFormat = av::AVPixelFormat_AV_PIX_FMT_VAAPI;

fn text(code: c_int) -> String {
    let mut buf = [0 as c_char; 128];
    unsafe {
        av::av_strerror(code, buf.as_mut_ptr(), buf.len());
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    }
}

pub(crate) struct Picture(*mut av::AVFrame);
unsafe impl Send for Picture {}
unsafe impl Sync for Picture {}
impl Drop for Picture {
    fn drop(&mut self) {
        unsafe { av::av_frame_free(&mut self.0) };
    }
}

pub(super) struct Plane<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

pub(super) struct Planes<'a> {
    pub list: Vec<Plane<'a>>,
    pub bytes: usize,
    pub scale: f32,
}

impl Picture {
    fn new() -> Self {
        Self(unsafe { av::av_frame_alloc() })
    }

    pub fn surface(&self) -> Option<u32> {
        let f = unsafe { &*self.0 };
        (f.format == VAAPI).then(|| f.data[3] as usize as u32)
    }

    pub fn download(&self) -> Result<Picture, String> {
        let to = Picture::new();
        let e = unsafe { av::av_hwframe_transfer_data(to.0, self.0, 0) };
        if e < 0 { Err(format!("no se pudo traer el cuadro de la gráfica: {}", text(e))) } else { Ok(to) }
    }

    pub(super) fn planes(&self) -> Option<Planes<'_>> {
        unsafe {
            let f = &*self.0;
            let d = av::av_pix_fmt_desc_get(f.format).as_ref()?;
            let hardware = d.flags & 8 != 0;
            if hardware || !(2..=3).contains(&d.nb_components) || d.flags & 1 != 0 {
                return None;
            }
            let (depth, step) = (d.comp[0].depth, if d.comp[0].depth > 8 { 2 } else { 1 });
            let count = d.comp[2].plane as usize + 1;
            let mut list = Vec::with_capacity(count);
            for i in 0..count {
                let down = |v: c_int, by: u8| (v + (1 << by) - 1) >> by;
                let (w, h) = if i == 0 { (f.width, f.height) } else { (down(f.width, d.log2_chroma_w), down(f.height, d.log2_chroma_h)) };
                let stride = f.linesize[i];
                if f.data[i].is_null() || stride <= 0 {
                    return None;
                }
                let wide = (if i > 0 && count == 2 { 2 } else { 1 }) * step * w as usize;
                let data = std::slice::from_raw_parts(f.data[i], stride as usize * (h as usize - 1) + wide);
                list.push(Plane { data, stride: stride as usize, width: w as usize, height: h as usize });
            }
            let top = ((1u32 << depth) - 1) << d.comp[0].shift;
            let scale = if step == 1 { 1.0 } else { 65535.0 / top as f32 };
            Some(Planes { list, bytes: step, scale })
        }
    }

    pub fn nv12(&self) -> Result<Nv12, String> {
        let own = self.surface().map(|_| self.download()).transpose()?;
        let p = own.as_ref().unwrap_or(self).planes().ok_or("Formato de imagen desconocido")?;
        let (w, h) = (p.list[0].width.next_multiple_of(2), p.list[0].height.next_multiple_of(2));
        let mut data = vec![0u8; w * h * 3 / 2];
        let sample = |plane: &Plane, row: usize, i: usize| {
            let at = row.min(plane.height - 1) * plane.stride;
            let line = &plane.data[at..];
            if p.bytes == 1 {
                line[i]
            } else {
                ((u16::from_le_bytes([line[2 * i], line[2 * i + 1]]) as f32 * p.scale) / 257.0).round().min(255.0) as u8
            }
        };
        let luma = &p.list[0];
        for (y, row) in data[..w * h].chunks_exact_mut(w).enumerate() {
            if p.bytes == 1 && y < luma.height {
                row[..luma.width].copy_from_slice(&luma.data[y * luma.stride..][..luma.width]);
            } else {
                row.iter_mut().enumerate().for_each(|(x, o)| *o = sample(luma, y, x.min(luma.width - 1)));
            }
        }
        let (kx, ky) = (p.list[1].width.div_ceil(w / 2).max(1), p.list[1].height.div_ceil(h / 2).max(1));
        for (y, row) in data[w * h..].chunks_exact_mut(w).enumerate() {
            for (x, o) in row.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let x = (x * kx).min(p.list[1].width - 1);
                *o = match p.list.get(2) {
                    Some(v) => [sample(&p.list[1], y * ky, x), sample(v, y * ky, x)],
                    None => [sample(&p.list[1], y * ky, 2 * x), sample(&p.list[1], y * ky, 2 * x + 1)],
                };
            }
        }
        Ok(Nv12 { data, stride: w, height: h })
    }
}

struct Codec {
    ctx: *mut av::AVCodecContext,
    packet: *mut av::AVPacket,
}

unsafe impl Send for Codec {}
impl Drop for Codec {
    fn drop(&mut self) {
        unsafe {
            av::av_packet_free(&mut self.packet);
            av::avcodec_free_context(&mut self.ctx);
        }
    }
}

impl Codec {
    fn open(id: av::AVCodecID, extra: &[u8], set: impl FnOnce(&mut av::AVCodecContext)) -> Result<Self, String> {
        unsafe {
            av::av_log_set_level(av::AV_LOG_FATAL as c_int);
            let codec = av::avcodec_find_decoder(id);
            let me = Codec { ctx: av::avcodec_alloc_context3(codec), packet: av::av_packet_alloc() };
            if codec.is_null() || me.ctx.is_null() || me.packet.is_null() {
                return Err("No se pudo abrir el decodificador".into());
            }
            let ctx = &mut *me.ctx;
            ctx.pkt_timebase = av::AVRational { num: 1, den: 1_000_000 };
            if !extra.is_empty() {
                ctx.extradata = av::av_mallocz(extra.len() + av::AV_INPUT_BUFFER_PADDING_SIZE as usize).cast();
                if ctx.extradata.is_null() {
                    return Err("Falta memoria".into());
                }
                std::ptr::copy_nonoverlapping(extra.as_ptr(), ctx.extradata, extra.len());
                ctx.extradata_size = extra.len() as c_int;
            }
            set(ctx);
            let e = av::avcodec_open2(me.ctx, codec, std::ptr::null_mut());
            if e < 0 {
                return Err(format!("No se pudo abrir el decodificador: {}", text(e)));
            }
            Ok(me)
        }
    }

    fn send(&mut self, data: Option<(&[u8], i64)>, config: Option<&[u8]>) -> c_int {
        unsafe {
            let Some((data, pts)) = data else { return av::avcodec_send_packet(self.ctx, std::ptr::null()) };
            let e = av::av_new_packet(self.packet, data.len() as c_int);
            if e < 0 {
                return e;
            }
            let p = &mut *self.packet;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p.data, data.len());
            (p.pts, p.dts) = (pts, pts);
            if let Some(c) = config {
                let kind = av::AVPacketSideDataType_AV_PKT_DATA_NEW_EXTRADATA;
                let to = av::av_packet_new_side_data(self.packet, kind, c.len());
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(c.as_ptr(), to, c.len());
                }
            }
            let e = av::avcodec_send_packet(self.ctx, self.packet);
            av::av_packet_unref(self.packet);
            e
        }
    }

    fn receive(&mut self) -> Result<Option<Picture>, c_int> {
        let p = Picture::new();
        match unsafe { av::avcodec_receive_frame(self.ctx, p.0) } {
            AGAIN | EOF => Ok(None),
            e if e < 0 => Err(e),
            _ => Ok(Some(p)),
        }
    }

    fn flush(&mut self) {
        unsafe { av::avcodec_flush_buffers(self.ctx) };
    }
}

unsafe extern "C" fn choose(_: *mut av::AVCodecContext, list: *const av::AVPixelFormat) -> av::AVPixelFormat {
    unsafe {
        let mut at = list;
        while *at != av::AVPixelFormat_AV_PIX_FMT_NONE {
            if *at == VAAPI {
                return VAAPI;
            }
            at = at.add(1);
        }
        let mut at = list;
        while *at != av::AVPixelFormat_AV_PIX_FMT_NONE {
            if av::av_pix_fmt_desc_get(*at).as_ref().is_some_and(|d| d.flags & 8 == 0) {
                return *at;
            }
            at = at.add(1);
        }
    }
    av::AVPixelFormat_AV_PIX_FMT_NONE
}

pub(crate) struct Decoder {
    codec: Codec,
    info: VideoInfo,
    config: Option<Vec<u8>>,
    hardware: bool,
    given: u64,
}

impl Decoder {
    pub fn new(info: &VideoInfo) -> Result<Self, String> {
        let card = va::card().filter(|c| if info.codec == VideoCodec::Hevc { c.hevc } else { c.h264 });
        if card.is_some()
            && let Ok(codec) = Self::open(info, true)
        {
            return Ok(Self { codec, info: info.clone(), config: None, hardware: true, given: 0 });
        }
        Ok(Self { codec: Self::open(info, false)?, info: info.clone(), config: None, hardware: false, given: 0 })
    }

    fn open(info: &VideoInfo, hardware: bool) -> Result<Codec, String> {
        let id = match info.codec {
            VideoCodec::H264 => av::AVCodecID_AV_CODEC_ID_H264,
            VideoCodec::Hevc => av::AVCodecID_AV_CODEC_ID_HEVC,
        };
        Codec::open(id, &info.config, |ctx| {
            if let Some(card) = va::card().filter(|_| hardware) {
                ctx.hw_device_ctx = unsafe { av::av_buffer_ref(card.device) };
                ctx.get_format = Some(choose);
                ctx.extra_hw_frames = 8;
                ctx.thread_count = 1;
            } else {
                ctx.thread_count = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4) as c_int;
                ctx.thread_type = (av::FF_THREAD_FRAME | av::FF_THREAD_SLICE) as c_int;
            }
        })
    }

    fn collect(&mut self, out: &mut Vec<Frame>) -> Result<(), String> {
        loop {
            match self.codec.receive() {
                Ok(None) => return Ok(()),
                Ok(Some(p)) => {
                    self.given += 1;
                    out.push(self.frame(p));
                }
                Err(e) if e == -libc::EINVAL || e == -libc::ENOMEM => return Err(format!("No se pudo decodificar el video: {}", text(e))),
                Err(e) => log::debug!("cuadro de video: {}", text(e)),
            }
        }
    }

    fn frame(&self, p: Picture) -> Frame {
        let f = unsafe { &*p.0 };
        let (w, h) = (f.width as u32, f.height as u32);
        let (x, y) = if f.format == VAAPI { (f.crop_left as u32, f.crop_top as u32) } else { (0, 0) };
        let full = f.color_range == av::AVColorRange_AVCOL_RANGE_JPEG;
        Frame {
            id: Frame::new_id(),
            pts: f.pts,
            x,
            y,
            width: w,
            height: h,
            color: Color::new(f.colorspace as u8, full, h).with_curve(f.color_trc as u8),
            rotation: self.info.rotation,
            notes: Vec::new(),
            hardware: f.format == VAAPI,
            pixels: Pixels::Av(p),
        }
    }
}

impl VideoDecoder for Decoder {
    fn send(&mut self, data: &[u8], pts: i64, key: bool, out: &mut Vec<Frame>) -> Result<(), String> {
        let config = self.config.take();
        for _ in 0..100 {
            match self.codec.send(Some((data, pts)), config.as_deref()) {
                0.. => return self.collect(out),
                AGAIN => self.collect(out)?,
                e => {
                    if self.hardware && self.given == 0 && key {
                        log::warn!("la gráfica no pudo con el video: {}", text(e));
                        self.hardware = false;
                        self.codec = Self::open(&self.info, false)?;
                        continue;
                    }
                    log::debug!("paquete de video: {}", text(e));
                    return self.collect(out);
                }
            }
        }
        Err("El decodificador de video no responde".into())
    }

    fn drain(&mut self, out: &mut Vec<Frame>) -> Result<(), String> {
        self.codec.send(None, None);
        self.collect(out)?;
        self.codec.flush();
        Ok(())
    }

    fn flush(&mut self) {
        self.codec.flush();
    }

    fn set_config(&mut self, config: &[u8]) -> Result<(), String> {
        self.info.config = config.into();
        self.config = Some(config.to_vec());
        Ok(())
    }
}

pub(crate) struct AudioDecoder(Codec);

impl AudioDecoder {
    pub fn new(codec: &AudioCodec) -> Result<Self, String> {
        let open = |id, extra: &[u8], rate: u32, channels: u16| {
            Codec::open(id, extra, |ctx| {
                ctx.sample_rate = rate as c_int;
                ctx.ch_layout.nb_channels = channels as c_int;
                ctx.thread_count = 1;
            })
        };
        Ok(Self(match codec {
            AudioCodec::Aac(asc) => {
                let (rate, channels) = crate::demux::parse_asc(asc).ok_or("El sonido usa un formato desconocido")?;
                open(av::AVCodecID_AV_CODEC_ID_AAC, asc, rate, channels)?
            }
            AudioCodec::Mp3 { rate, channels } => open(av::AVCodecID_AV_CODEC_ID_MP3, &[], *rate, *channels)?,
        }))
    }

    pub fn send(&mut self, data: &[u8], pts: i64, out: &mut Vec<Sound>) -> Result<(), String> {
        for _ in 0..100 {
            match self.0.send(Some((data, pts)), None) {
                0.. => return self.collect(out),
                AGAIN => self.collect(out)?,
                e => {
                    log::debug!("paquete de sonido: {}", text(e));
                    return Ok(());
                }
            }
        }
        Err("El decodificador de sonido no responde".into())
    }

    pub fn flush(&mut self) {
        self.0.flush();
    }

    fn collect(&mut self, out: &mut Vec<Sound>) -> Result<(), String> {
        loop {
            match self.0.receive() {
                Ok(None) => return Ok(()),
                Ok(Some(p)) => out.extend(sound(&p)),
                Err(e) => {
                    log::debug!("sonido: {}", text(e));
                    return Ok(());
                }
            }
        }
    }
}

fn sound(p: &Picture) -> Option<Sound> {
    unsafe {
        let f = &*p.0;
        let (n, channels) = (f.nb_samples as usize, f.ch_layout.nb_channels as usize);
        let apart = matches!(f.format, av::AVSampleFormat_AV_SAMPLE_FMT_FLTP | av::AVSampleFormat_AV_SAMPLE_FMT_S16P);
        let float = matches!(f.format, av::AVSampleFormat_AV_SAMPLE_FMT_FLTP | av::AVSampleFormat_AV_SAMPLE_FMT_FLT);
        if n == 0 || channels == 0 || !(float || apart || f.format == av::AVSampleFormat_AV_SAMPLE_FMT_S16) {
            return None;
        }
        let value = |c: usize, i: usize| {
            let (plane, at) = if apart { (*f.extended_data.add(c), i) } else { (*f.extended_data, i * channels + c) };
            if float { *plane.cast::<f32>().add(at) } else { *plane.cast::<i16>().add(at) as f32 / 32768.0 }
        };
        let mut data = Vec::with_capacity(n * channels);
        for i in 0..n {
            data.extend((0..channels).map(|c| value(c, i)));
        }
        Some(Sound { pts: f.pts, rate: f.sample_rate as u32, data: stereo(data, channels) })
    }
}
