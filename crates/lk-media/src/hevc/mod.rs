mod dxva;
mod parse;

use crate::bits::nals;
use crate::frame::{Color, Frame, Pixels, Slot, VideoDecoder};
use crate::gpu::Gpu;
pub(crate) use dxva::Hardware;
use parse::{Pps, SliceHead, Sps, is_idr, is_irap};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ref {
    None,
    Short,
    Long,
}

struct Pic {
    slot: Arc<Slot>,
    poc: i32,
    reference: Ref,
    waiting: bool,
    pts: i64,
}

#[derive(Default)]
struct RefSet {
    before: Vec<usize>,
    after: Vec<usize>,
    long: Vec<usize>,
}

pub(crate) struct Decoder {
    gpu: Arc<Gpu>,
    len_size: usize,
    sps: [Option<Arc<Sps>>; 16],
    pps: [Option<Arc<Pps>>; 64],
    active: Option<Arc<Sps>>,
    hw: Option<Hardware>,
    dpb: Vec<Pic>,
    prev_tid0: i32,
    fresh: bool,
    skip_rasl: bool,
    rotation: u16,
}

impl Decoder {
    pub fn new(config: &[u8], rotation: u16) -> Result<Self, String> {
        let gpu = Gpu::get().filter(|_| crate::gpu::hardware_hevc()).ok_or("La gráfica no decodifica H.265")?;
        let mut me = Decoder {
            gpu,
            len_size: 4,
            sps: Default::default(),
            pps: [const { None }; 64],
            active: None,
            hw: None,
            dpb: Vec::new(),
            prev_tid0: 0,
            fresh: true,
            skip_rasl: false,
            rotation,
        };
        me.set_config(config)?;
        Ok(me)
    }

    fn recycle(&mut self) {
        self.dpb.clear();
        if let Some(hw) = self.hw.take() {
            crate::spare::keep_hevc(hw);
        }
    }

    fn parameter_set(&mut self, nal: &[u8]) {
        match nal[0] >> 1 & 63 {
            33 => {
                if let Some(s) = Sps::parse(nal) {
                    let i = s.id as usize;
                    if self.sps[i].as_deref() != Some(&s) {
                        self.sps[i] = Some(Arc::new(s));
                    }
                }
            }
            34 => {
                if let Some(p) = Pps::parse(nal) {
                    let i = p.id as usize;
                    self.pps[i] = Some(Arc::new(p));
                }
            }
            _ => {}
        }
    }

    fn activate(&mut self, sps: &Arc<Sps>, out: &mut Vec<Frame>) -> Result<(), String> {
        if self.active.as_ref().is_some_and(|a| Arc::ptr_eq(a, sps) || **a == **sps) && self.hw.is_some() {
            return Ok(());
        }
        let depth = sps.depth_luma == sps.depth_chroma && (sps.depth_luma == 8 || sps.deep() && self.gpu.hevc_main10());
        if sps.chroma != 1 || !depth {
            return Err("Este video usa un formato de H.265 que no se puede reproducir aquí".into());
        }
        self.output_all(out);
        self.dpb.clear();
        let same = self
            .active
            .as_ref()
            .is_some_and(|a| (a.width, a.height, a.deep()) == (sps.width, sps.height, sps.deep()) && a.max_dec >= sps.max_dec);
        self.active = Some(sps.clone());
        if !same || self.hw.is_none() {
            self.recycle();
            self.hw = Some(Hardware::open(&self.gpu, sps).map_err(|e| format!("No se pudo decodificar el video: {e}"))?);
        }
        Ok(())
    }

    fn output(&mut self, i: usize, out: &mut Vec<Frame>) {
        self.dpb[i].waiting = false;
        let (Some(sps), Some(hw)) = (&self.active, &self.hw) else { return };
        let pic = &self.dpb[i];
        let (width, height) = sps.visible();
        out.push(Frame {
            id: Frame::new_id(),
            pts: pic.pts,
            pixels: Pixels::Gpu {
                gpu: self.gpu.clone(),
                texture: hw.texture().clone(),
                slice: pic.slot.index as u32,
                _hold: Box::new(pic.slot.clone()),
            },
            x: sps.crop[0],
            y: sps.crop[2],
            width,
            height,
            color: Color::new(sps.matrix, sps.full_range, height).with_curve(sps.transfer),
            rotation: self.rotation,
            notes: Vec::new(),
            hardware: true,
        });
    }

    fn bump(&mut self, keep: usize, out: &mut Vec<Frame>) {
        while self.dpb.iter().filter(|p| p.waiting).count() > keep {
            let next = self.dpb.iter().enumerate().filter(|(_, p)| p.waiting).min_by_key(|(_, p)| p.poc).map(|(i, _)| i);
            if let Some(i) = next {
                self.output(i, out);
            }
        }
    }

    fn output_all(&mut self, out: &mut Vec<Frame>) {
        self.bump(0, out);
    }

    fn take_slot(&self) -> Result<Arc<Slot>, String> {
        for _ in 0..200 {
            if let Some(slot) = self.hw.as_ref().and_then(|h| h.slots.take()) {
                return Ok(slot);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Err("No quedan texturas para decodificar".into())
    }

    fn references(&mut self, sps: &Sps, head: &SliceHead, poc: i32) -> Result<RefSet, String> {
        let max_lsb = 1i32 << sps.poc_bits;
        let mut keep = vec![Ref::None; self.dpb.len()];
        let mut set = RefSet::default();
        let mut missing: Vec<(i32, Ref, u8)> = Vec::new();
        for l in &head.long {
            let (want, full) = match l.msb_cycle {
                Some(c) => (poc - (c as i32).wrapping_mul(max_lsb) - (poc & (max_lsb - 1)) + l.lsb as i32, true),
                None => (l.lsb as i32, false),
            };
            let hit = |p: &Pic| p.reference != Ref::None && if full { p.poc == want } else { p.poc & (max_lsb - 1) == want };
            match self.dpb.iter().position(hit) {
                Some(i) => {
                    keep[i] = Ref::Long;
                    if l.used {
                        set.long.push(i);
                    }
                }
                None if l.used => missing.push((want, Ref::Long, 2)),
                None => {}
            }
        }
        for (list, which) in [(&head.rps.before, 0u8), (&head.rps.after, 1)] {
            for &(delta, used) in list {
                let want = poc + delta;
                let hit = self.dpb.iter().enumerate().position(|(i, p)| p.reference == Ref::Short && keep[i] == Ref::None && p.poc == want);
                match hit {
                    Some(i) => {
                        keep[i] = Ref::Short;
                        if used {
                            if which == 0 { set.before.push(i) } else { set.after.push(i) }
                        }
                    }
                    None if used => missing.push((want, Ref::Short, which)),
                    None => {}
                }
            }
        }
        for (p, k) in self.dpb.iter_mut().zip(keep) {
            p.reference = k;
        }
        for (want, reference, which) in missing {
            let slot = self.take_slot()?;
            self.dpb.push(Pic { slot, poc: want, reference, waiting: false, pts: 0 });
            let i = self.dpb.len() - 1;
            [&mut set.before, &mut set.after, &mut set.long][which as usize].push(i);
        }
        Ok(set)
    }

    fn picture(&mut self, slices: &[&[u8]], pts: i64, out: &mut Vec<Frame>) -> Result<(), String> {
        let first = slices[0];
        let Some(head) = SliceHead::parse(first, &self.sps, &self.pps).filter(|h| h.first) else {
            log::debug!("cuadro de H.265 sin cabecera válida");
            return Ok(());
        };
        let (kind, tid) = (first[0] >> 1 & 63, (first[1] & 7).saturating_sub(1));
        let Some(pps) = self.pps[head.pps as usize].clone() else { return Ok(()) };
        let Some(sps) = self.sps[pps.sps as usize].clone() else { return Ok(()) };

        let irap = is_irap(kind);
        if self.fresh && !irap {
            return Ok(());
        }
        let restart = irap && (is_idr(kind) || (16..=18).contains(&kind) || self.fresh);
        if irap {
            self.skip_rasl = restart;
        }
        if restart {
            self.output_all(out);
            self.activate(&sps, out)?;
        }
        if matches!(kind, 8 | 9) && self.skip_rasl {
            return Ok(());
        }
        self.fresh = false;

        let max_lsb = 1i32 << sps.poc_bits;
        let lsb = head.poc_lsb as i32;
        let msb = if restart {
            0
        } else {
            let (prev_lsb, prev_msb) = (self.prev_tid0 & (max_lsb - 1), self.prev_tid0 & !(max_lsb - 1));
            if lsb < prev_lsb && prev_lsb - lsb >= max_lsb / 2 {
                prev_msb + max_lsb
            } else if lsb > prev_lsb && lsb - prev_lsb > max_lsb / 2 {
                prev_msb - max_lsb
            } else {
                prev_msb
            }
        };
        let poc = msb + lsb;
        if tid == 0 && !(6..=9).contains(&kind) && !(kind <= 14 && kind % 2 == 0) {
            self.prev_tid0 = poc;
        }

        if restart {
            self.dpb.iter_mut().for_each(|p| p.reference = Ref::None);
        }
        self.dpb.retain(|p| p.reference != Ref::None || p.waiting);
        let refs = self.references(&sps, &head, poc)?;
        let slot = self.take_slot()?;
        let Some(hw) = &mut self.hw else { return Ok(()) };
        hw.decode(&dxva::Job {
            sps: &sps,
            pps: &pps,
            head: &head,
            irap,
            idr: is_idr(kind),
            poc,
            slot: slot.index,
            dpb: self.dpb.iter().filter(|p| p.reference != Ref::None).map(|p| (p.slot.index, p.poc, p.reference == Ref::Long)).collect(),
            before: refs.before.iter().map(|i| self.dpb[*i].slot.index).collect(),
            after: refs.after.iter().map(|i| self.dpb[*i].slot.index).collect(),
            long: refs.long.iter().map(|i| self.dpb[*i].slot.index).collect(),
            slices,
        })
        .map_err(|e| format!("La gráfica no pudo decodificar: {e}"))?;
        self.dpb.retain(|p| p.reference != Ref::None || p.waiting);
        self.dpb.push(Pic { slot, poc, reference: Ref::Short, waiting: head.output, pts });
        self.bump(sps.reorder as usize, out);
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.recycle();
    }
}

impl VideoDecoder for Decoder {
    fn send(&mut self, data: &[u8], pts: i64, _key: bool, out: &mut Vec<Frame>) -> Result<(), String> {
        let mut slices = Vec::new();
        let mut ended = false;
        for nal in nals(data, self.len_size) {
            if nal.len() < 3 || (nal[0] & 1) << 5 | nal[1] >> 3 != 0 {
                continue;
            }
            match nal[0] >> 1 & 63 {
                0..=9 | 16..=21 => slices.push(nal),
                33 | 34 => self.parameter_set(nal),
                36 | 37 => ended = true,
                _ => {}
            }
        }
        if !slices.is_empty() {
            self.picture(&slices, pts, out)?;
        }
        self.fresh |= ended;
        Ok(())
    }

    fn drain(&mut self, out: &mut Vec<Frame>) -> Result<(), String> {
        self.output_all(out);
        self.fresh = true;
        Ok(())
    }

    fn flush(&mut self) {
        self.dpb.clear();
        self.fresh = true;
    }

    fn set_config(&mut self, config: &[u8]) -> Result<(), String> {
        let bad = || "La cabecera del video está dañada".to_owned();
        self.len_size = (*config.get(21).ok_or_else(bad)? & 3) as usize + 1;
        let mut at = 23;
        for _ in 0..config[22] {
            let n = u16::from_be_bytes(config.get(at + 1..at + 3).ok_or_else(bad)?.try_into().map_err(|_| bad())?);
            at += 3;
            for _ in 0..n {
                let len = u16::from_be_bytes(config.get(at..at + 2).ok_or_else(bad)?.try_into().map_err(|_| bad())?) as usize;
                let nal = config.get(at + 2..at + 2 + len).ok_or_else(bad)?;
                if len > 2 {
                    self.parameter_set(nal);
                }
                at += 2 + len;
            }
        }
        Ok(())
    }
}
