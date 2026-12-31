use super::parse::{Pps, ScalingLists, SliceHead, Sps};
use crate::frame::Slots;
use crate::gpu::Gpu;
use std::ffi::c_void;
use std::sync::Arc;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_SAMPLE_DESC};
use windows::core::{Error, HRESULT, Result};

const E_PENDING: HRESULT = HRESULT(0x8000_000a_u32 as i32);

const EXTRA: u32 = 6;
const NONE: u8 = 0xff;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct PicParams {
    width_cbs: u16,
    height_cbs: u16,
    format_flags: u16,
    current: u8,
    max_dec_minus1: u8,
    log2_min_cb_minus3: u8,
    log2_diff_cb: u8,
    log2_min_tb_minus2: u8,
    log2_diff_tb: u8,
    depth_inter: u8,
    depth_intra: u8,
    num_short_sets: u8,
    num_long_sps: u8,
    l0_minus1: u8,
    l1_minus1: u8,
    init_qp: i8,
    delta_pocs_of_ref: u8,
    short_set_bits: u16,
    reserved2: u16,
    tool_flags: u32,
    picture_flags: u32,
    cb_qp: i8,
    cr_qp: i8,
    tile_cols_minus1: u8,
    tile_rows_minus1: u8,
    col_widths: [u16; 19],
    row_heights: [u16; 21],
    cu_qp_depth: u8,
    beta: i8,
    tc: i8,
    merge_level_minus2: u8,
    poc: i32,
    refs: [u8; 15],
    reserved5: u8,
    ref_pocs: [i32; 15],
    before: [u8; 8],
    after: [u8; 8],
    long: [u8; 8],
    reserved6: u16,
    reserved7: u16,
    feedback: u32,
}

const _: () = assert!(size_of::<PicParams>() == 232);

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct SliceShort {
    at: u32,
    size: u32,
    chopping: u16,
}

#[repr(C)]
struct QMatrix {
    s0: [[u8; 16]; 6],
    s1: [[u8; 64]; 6],
    s2: [[u8; 64]; 6],
    s3: [[u8; 64]; 2],
    dc2: [u8; 6],
    dc3: [u8; 2],
}

struct Flags(u32, u32);
impl Flags {
    fn new() -> Self {
        Flags(0, 0)
    }

    fn put(mut self, v: impl Into<u32>, bits: u32) -> Self {
        self.0 |= (v.into() & ((1 << bits) - 1)) << self.1;
        self.1 += bits;
        self
    }
}

pub(super) struct Job<'a> {
    pub sps: &'a Sps,
    pub pps: &'a Pps,
    pub head: &'a SliceHead,
    pub irap: bool,
    pub idr: bool,
    pub poc: i32,
    pub slot: u8,
    pub dpb: Vec<(u8, i32, bool)>,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    pub long: Vec<u8>,
    pub slices: &'a [&'a [u8]],
}

impl Job<'_> {
    fn params(&self, feedback: u32) -> PicParams {
        let (s, p) = (self.sps, self.pps);
        let pcm = s.pcm.clone().unwrap_or_default();
        let format = Flags::new()
            .put(s.chroma, 2)
            .put(s.separate_planes, 1)
            .put(s.depth_luma - 8, 3)
            .put(s.depth_chroma - 8, 3)
            .put(s.poc_bits - 4, 4);
        let tools = Flags::new()
            .put(s.scaling.is_some(), 1)
            .put(s.amp, 1)
            .put(s.sao, 1)
            .put(s.pcm.is_some(), 1)
            .put(pcm.luma.saturating_sub(1), 4)
            .put(pcm.chroma.saturating_sub(1), 4)
            .put(pcm.min_cb.saturating_sub(3), 2)
            .put(pcm.diff_cb, 2)
            .put(pcm.no_filter, 1)
            .put(s.long_term, 1)
            .put(s.temporal_mvp, 1)
            .put(s.strong_intra, 1)
            .put(p.dependent_slices, 1)
            .put(p.output_flag, 1)
            .put(p.extra_bits, 3)
            .put(p.sign_hiding, 1)
            .put(p.cabac_init, 1);
        let picture = Flags::new()
            .put(p.constrained_intra, 1)
            .put(p.transform_skip, 1)
            .put(p.cu_qp_delta, 1)
            .put(p.slice_chroma_qp, 1)
            .put(p.weighted, 1)
            .put(p.weighted_bi, 1)
            .put(p.transquant_bypass, 1)
            .put(p.tiles.is_some(), 1)
            .put(p.wavefront, 1)
            .put(p.tiles.as_ref().is_none_or(|t| t.uniform), 1)
            .put(p.tiles.as_ref().is_some_and(|t| t.filter_across), 1)
            .put(p.filter_across_slices, 1)
            .put(p.deblock_override, 1)
            .put(p.deblock_off, 1)
            .put(p.lists_modification, 1)
            .put(p.header_extension, 1)
            .put(self.irap, 1)
            .put(self.idr, 1)
            .put(self.irap, 1);

        let (mut col_widths, mut row_heights) = ([0u16; 19], [0u16; 21]);
        if let Some(t) = &p.tiles {
            t.widths.iter().zip(&mut col_widths).for_each(|(v, o)| *o = *v as u16);
            t.heights.iter().zip(&mut row_heights).for_each(|(v, o)| *o = *v as u16);
        }
        let (mut refs, mut ref_pocs) = ([NONE; 15], [0i32; 15]);
        for (i, (index, poc, long)) in self.dpb.iter().take(15).enumerate() {
            refs[i] = index | (*long as u8) << 7;
            ref_pocs[i] = *poc;
        }
        let list = |from: &[u8]| {
            let mut out = [NONE; 8];
            for (o, index) in out.iter_mut().zip(from) {
                *o = self.dpb.iter().take(15).position(|d| d.0 == *index).map_or(NONE, |i| i as u8);
            }
            out
        };
        PicParams {
            width_cbs: (s.width >> s.min_cb) as u16,
            height_cbs: (s.height >> s.min_cb) as u16,
            format_flags: format.0 as u16,
            current: self.slot,
            max_dec_minus1: (s.max_dec - 1) as u8,
            log2_min_cb_minus3: (s.min_cb - 3) as u8,
            log2_diff_cb: s.diff_cb as u8,
            log2_min_tb_minus2: (s.min_tb - 2) as u8,
            log2_diff_tb: s.diff_tb as u8,
            depth_inter: s.depth_inter as u8,
            depth_intra: s.depth_intra as u8,
            num_short_sets: s.rps.len() as u8,
            num_long_sps: s.lt_sps.len() as u8,
            l0_minus1: p.l0 as u8,
            l1_minus1: p.l1 as u8,
            init_qp: p.init_qp as i8,
            delta_pocs_of_ref: if self.head.rps_bits > 0 { self.head.rps.ref_count } else { 0 },
            short_set_bits: self.head.rps_bits as u16,
            reserved2: 0,
            tool_flags: tools.0,
            picture_flags: picture.0,
            cb_qp: p.cb_qp as i8,
            cr_qp: p.cr_qp as i8,
            tile_cols_minus1: p.tiles.as_ref().map_or(0, |t| t.cols - 1) as u8,
            tile_rows_minus1: p.tiles.as_ref().map_or(0, |t| t.rows - 1) as u8,
            col_widths,
            row_heights,
            cu_qp_depth: p.cu_qp_depth as u8,
            beta: p.beta as i8,
            tc: p.tc as i8,
            merge_level_minus2: p.merge_level as u8,
            poc: self.poc,
            refs,
            reserved5: 0,
            ref_pocs,
            before: list(&self.before),
            after: list(&self.after),
            long: list(&self.long),
            reserved6: 0,
            reserved7: 0,
            feedback,
        }
    }
}

fn matrix(l: &ScalingLists) -> QMatrix {
    QMatrix { s0: l.s0, s1: l.s1, s2: l.s2, s3: l.s3, dc2: l.dc2, dc3: l.dc3 }
}

const _: () = assert!(size_of::<QMatrix>() == 1000);

fn bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((v as *const T).cast(), size_of::<T>()) }
}

pub(crate) struct Hardware {
    gpu: Arc<Gpu>,
    size: (u32, u32),
    deep: bool,
    room: u32,
    decoder: ID3D11VideoDecoder,
    texture: ID3D11Texture2D,
    views: Vec<ID3D11VideoDecoderOutputView>,
    pub(super) slots: Arc<Slots>,
    feedback: u32,
}

unsafe impl Send for Hardware {}

impl Hardware {
    pub(super) fn open(gpu: &Arc<Gpu>, sps: &Sps) -> Result<Self> {
        let fits =
            |h: &Hardware| Arc::ptr_eq(&h.gpu, gpu) && (h.size, h.deep) == ((sps.width, sps.height), sps.deep()) && h.room >= sps.max_dec;
        crate::spare::take_hevc(fits).map_or_else(|| Self::new(gpu.clone(), sps), Ok)
    }

    fn new(gpu: Arc<Gpu>, sps: &Sps) -> Result<Self> {
        let count = sps.max_dec + EXTRA;
        let deep = sps.deep();
        let (guid, format) = if deep {
            (D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, DXGI_FORMAT_P010)
        } else {
            (D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12)
        };
        let desc = D3D11_VIDEO_DECODER_DESC { Guid: guid, SampleWidth: sps.width, SampleHeight: sps.height, OutputFormat: format };
        unsafe {
            let mut config = None;
            for i in 0..gpu.video.GetVideoDecoderConfigCount(&desc)? {
                let mut c = D3D11_VIDEO_DECODER_CONFIG::default();
                gpu.video.GetVideoDecoderConfig(&desc, i, &mut c)?;
                if c.ConfigBitstreamRaw == 1 {
                    config = Some(c);
                    break;
                }
            }
            let config = config.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let decoder = gpu.video.CreateVideoDecoder(&desc, &config)?;
            let texture_desc = D3D11_TEXTURE2D_DESC {
                Width: sps.width.next_multiple_of(128),
                Height: sps.height.next_multiple_of(128),
                MipLevels: 1,
                ArraySize: count,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_DECODER.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut texture = None;
            gpu.device.CreateTexture2D(&texture_desc, None, Some(&mut texture))?;
            let texture = texture.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let mut views = Vec::new();
            for slice in 0..count {
                let desc = D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC {
                    DecodeProfile: guid,
                    ViewDimension: D3D11_VDOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VDOV { ArraySlice: slice } },
                };
                let mut view = None;
                gpu.video.CreateVideoDecoderOutputView(&texture, &desc, Some(&mut view))?;
                views.push(view.ok_or_else(|| Error::from_hresult(E_FAIL))?);
            }
            Ok(Self {
                gpu,
                size: (sps.width, sps.height),
                deep,
                room: sps.max_dec,
                decoder,
                texture,
                views,
                slots: Slots::new(count as u8),
                feedback: 0,
            })
        }
    }

    pub(super) fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    pub(super) fn decode(&mut self, job: &Job) -> Result<()> {
        self.feedback = self.feedback.wrapping_add(1).max(1);
        let params = job.params(self.feedback);
        let gpu = &self.gpu;
        let ctx = &gpu.video_context;
        let _guard = gpu.lock();
        unsafe {
            let mut tries = 0;
            while let Err(e) = ctx.DecoderBeginFrame(&self.decoder, &self.views[job.slot as usize], 0, None) {
                tries += 1;
                if e.code() != E_PENDING || tries > 50 {
                    return Err(e);
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let sent = self.fill(ctx, job, &params);
            let ended = ctx.DecoderEndFrame(&self.decoder);
            sent.and(ended)
        }
    }

    unsafe fn fill(&self, ctx: &ID3D11VideoContext, job: &Job, params: &PicParams) -> Result<()> {
        let mut buffers = Vec::with_capacity(4);
        let mut add = |kind, size: usize| {
            buffers.push(D3D11_VIDEO_DECODER_BUFFER_DESC { BufferType: kind, DataSize: size as u32, ..Default::default() });
        };
        unsafe {
            self.copy(ctx, D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS, bytes(params))?;
            add(D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS, size_of::<PicParams>());
            if let Some(lists) = job.sps.scaling.as_ref().map(|s| job.pps.scaling.as_ref().unwrap_or(s)) {
                let m = matrix(lists);
                self.copy(ctx, D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX, bytes(&m))?;
                add(D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX, size_of::<QMatrix>());
            }

            let (room, data) = self.buffer(ctx, D3D11_VIDEO_DECODER_BUFFER_BITSTREAM)?;
            let mut slices = Vec::with_capacity(job.slices.len());
            let mut at = 0usize;
            let mut whole = true;
            for nal in job.slices {
                if at + nal.len() + 3 > room {
                    whole = false;
                    break;
                }
                std::ptr::copy_nonoverlapping([0u8, 0, 1].as_ptr(), data.add(at), 3);
                std::ptr::copy_nonoverlapping(nal.as_ptr(), data.add(at + 3), nal.len());
                slices.push(SliceShort { at: at as u32, size: nal.len() as u32 + 3, chopping: 0 });
                at += nal.len() + 3;
            }
            let pad = (at.next_multiple_of(128) - at).min(room - at);
            std::ptr::write_bytes(data.add(at), 0, pad);
            at += pad;
            if let Some(last) = slices.last_mut() {
                last.size += pad as u32;
            }
            ctx.ReleaseDecoderBuffer(&self.decoder, D3D11_VIDEO_DECODER_BUFFER_BITSTREAM)?;
            if !whole {
                log::warn!("un cuadro de H.265 no cabe en el búfer de la gráfica ({room} bytes)");
            }
            if slices.is_empty() {
                return Err(Error::from_hresult(E_FAIL));
            }
            add(D3D11_VIDEO_DECODER_BUFFER_BITSTREAM, at);
            let table = std::slice::from_raw_parts(slices.as_ptr().cast::<u8>(), size_of_val(&slices[..]));
            self.copy(ctx, D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL, table)?;
            add(D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL, table.len());
            ctx.SubmitDecoderBuffers(&self.decoder, &buffers)
        }
    }

    unsafe fn buffer(&self, ctx: &ID3D11VideoContext, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> Result<(usize, *mut u8)> {
        let mut size = 0;
        let mut data: *mut c_void = std::ptr::null_mut();
        unsafe { ctx.GetDecoderBuffer(&self.decoder, kind, &mut size, &mut data)? };
        if data.is_null() { Err(Error::from_hresult(E_FAIL)) } else { Ok((size as usize, data.cast())) }
    }

    unsafe fn copy(&self, ctx: &ID3D11VideoContext, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE, from: &[u8]) -> Result<()> {
        unsafe {
            let (room, data) = self.buffer(ctx, kind)?;
            let fits = from.len() <= room;
            if fits {
                std::ptr::copy_nonoverlapping(from.as_ptr(), data, from.len());
            }
            ctx.ReleaseDecoderBuffer(&self.decoder, kind)?;
            if fits { Ok(()) } else { Err(Error::from_hresult(E_FAIL)) }
        }
    }
}
