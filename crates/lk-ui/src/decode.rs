use bytes::Bytes;
use egui::ColorImage;
use image::{AnimationDecoder, DynamicImage, Frames, ImageDecoder, ImageFormat, RgbaImage};
use std::io::Cursor;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    Cover(u16, u16),
    Width(u16),
    Full,
}

pub struct Picture {
    pub image: ColorImage,
    pub natural: [u32; 2],
    pub anim: Option<Anim>,
}

pub struct Anim {
    seen: usize,
    bytes: Bytes,
    fit: Fit,
    frames: Decoder,
    pub delay: Duration,
}

struct Decoder(Frames<'static>);
unsafe impl Send for Decoder {}
fn movable<D: AnimationDecoder<'static> + Send>(d: D) -> Decoder {
    Decoder(d.into_frames())
}

const MAX_SIDE: u32 = 2048;
const MAX_PIXELS: u64 = 100_000_000;

fn sane((w, h): (u32, u32)) -> bool {
    w > 0 && h > 0 && w as u64 * h as u64 <= MAX_PIXELS
}

fn target(w: u32, h: u32, fit: Fit) -> (u32, u32) {
    let limit = (MAX_SIDE as f32 / w.max(h) as f32).min(1.0);
    let k = match fit {
        Fit::Cover(tw, th) => (tw as f32 / w as f32).max(th as f32 / h as f32),
        Fit::Width(tw) => tw as f32 / w as f32,
        Fit::Full => 1.0,
    }
    .min(limit);
    (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))
}

fn finish(img: RgbaImage, fit: Fit) -> ColorImage {
    let (w, h) = target(img.width(), img.height(), fit);
    let img = if (w, h) == img.dimensions() {
        img
    } else if img.width() > w * 3 {
        let half = image::imageops::thumbnail(&img, w * 2, h * 2);
        image::imageops::resize(&half, w, h, image::imageops::Triangle)
    } else {
        image::imageops::resize(&img, w, h, image::imageops::Triangle)
    };
    ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img)
}

pub(crate) fn is_heif(b: &[u8]) -> bool {
    b.len() >= 12
        && &b[4..8] == b"ftyp"
        && matches!(&b[8..12], b"avif" | b"avis" | b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" | b"mif1" | b"msf1")
}

fn frames(bytes: &Bytes) -> Option<Decoder> {
    let r = Cursor::new(bytes.clone());
    match image::guess_format(bytes).ok()? {
        ImageFormat::WebP => {
            let d = image::codecs::webp::WebPDecoder::new(r).ok()?;
            (d.has_animation() && sane(d.dimensions())).then(|| movable(d))
        }
        ImageFormat::Gif => {
            let mut d = image::codecs::gif::GifDecoder::new(r).ok()?;
            d.set_limits(image::Limits::default()).ok()?;
            sane(d.dimensions()).then(|| movable(d))
        }
        _ => None,
    }
}

fn delay_of(f: &image::Frame) -> Duration {
    let d: Duration = f.delay().into();
    if d.as_millis() > 10 { d } else { Duration::from_millis(100) }
}

pub fn decode(bytes: &Bytes, fit: Fit) -> Result<Picture, String> {
    if is_heif(bytes) {
        let img = wic::read(bytes)?;
        let natural = [img.width(), img.height()];
        return Ok(Picture { image: finish(img, fit), natural, anim: None });
    }
    let size = image::ImageReader::new(Cursor::new(&bytes[..])).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
    if size.is_some_and(|s| !sane(s)) {
        return Err("imagen demasiado grande".into());
    }
    if let Some(mut frames) = frames(bytes)
        && let Some(Ok(first)) = frames.0.next()
    {
        let delay = delay_of(&first);
        let img = first.into_buffer();
        let natural = [img.width(), img.height()];
        return Ok(Picture { image: finish(img, fit), natural, anim: Some(Anim { seen: 1, bytes: bytes.clone(), fit, frames, delay }) });
    }
    let plain = || -> image::ImageResult<DynamicImage> {
        let reader = image::ImageReader::new(Cursor::new(&bytes[..])).with_guessed_format()?;
        let mut d = reader.into_decoder()?;
        if !sane(d.dimensions()) {
            let why = image::error::LimitErrorKind::DimensionError;
            return Err(image::ImageError::Limits(image::error::LimitError::from_kind(why)));
        }
        let turn = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut img = DynamicImage::from_decoder(d)?;
        img.apply_orientation(turn);
        Ok(img)
    };
    let img = match plain() {
        Ok(img) => img.into_rgba8(),
        Err(e) => wic::read(bytes).map_err(|_| e.to_string())?,
    };
    let natural = [img.width(), img.height()];
    Ok(Picture { image: finish(img, fit), natural, anim: None })
}

impl Anim {
    pub fn next_frame(&mut self) -> Option<ColorImage> {
        let frame = match self.frames.0.next() {
            Some(Ok(f)) => f,
            _ if self.seen < 2 => return None,
            _ => {
                self.seen = 0;
                self.frames = frames(&self.bytes)?;
                self.frames.0.next()?.ok()?
            }
        };
        self.seen += 1;
        self.delay = delay_of(&frame);
        Some(finish(frame.into_buffer(), self.fit))
    }
}

#[cfg(windows)]
mod wic {
    use image::RgbaImage;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;

    pub fn read(bytes: &[u8]) -> Result<RgbaImage, String> {
        unsafe {
            let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let out = decode(bytes);
            if started {
                CoUninitialize();
            }
            out.map_err(|e| e.to_string())
        }
    }

    unsafe fn decode(bytes: &[u8]) -> windows::core::Result<RgbaImage> {
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &decoder.GetFrame(0)?)?;
            let (mut w, mut h) = (0, 0);
            source.GetSize(&mut w, &mut h)?;
            if !super::sane((w, h)) {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
            let mut img = RgbaImage::new(w, h);
            source.CopyPixels(std::ptr::null(), w * 4, &mut img)?;
            Ok(img)
        }
    }
}

#[cfg(not(windows))]
mod wic {
    pub fn read(_: &[u8]) -> Result<image::RgbaImage, String> {
        Err("formato de imagen no admitido".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(format: ImageFormat, w: u32, h: u32) -> Bytes {
        let img = RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 200, 255]));
        let mut out = Cursor::new(Vec::new());
        DynamicImage::from(img).into_rgb8().write_to(&mut out, format).unwrap();
        out.into_inner().into()
    }

    #[test]
    fn reduce_sin_agrandar() {
        let b = sample(ImageFormat::Jpeg, 720, 1280);
        let p = decode(&b, Fit::Cover(100, 100)).unwrap();
        assert_eq!((p.image.size, p.natural), ([100, 178], [720, 1280]));
        assert_eq!(decode(&b, Fit::Width(360)).unwrap().image.size, [360, 640]);
        let b = sample(ImageFormat::Png, 30, 20);
        assert_eq!(decode(&b, Fit::Width(360)).unwrap().image.size, [30, 20]);
        assert_eq!(decode(&sample(ImageFormat::WebP, 64, 64), Fit::Full).unwrap().image.size, [64, 64]);
    }

    #[test]
    fn lo_que_no_es_imagen_da_error() {
        assert!(decode(&Bytes::from_static(b"<html>403</html>"), Fit::Full).is_err());
        assert!(decode(&Bytes::from_static(b"\0\0\0\x20ftypavif basura"), Fit::Full).is_err());
    }

    #[test]
    fn las_gigantes_no_se_abren() {
        let side = 60_000u16.to_le_bytes();
        let gif = |screen: [u8; 2], frame: [u8; 2]| -> Bytes {
            let parts = [&b"GIF89a"[..], &screen, &screen, &[0, 0, 0, 0x2c, 0, 0, 0, 0], &frame, &frame, &[0, 2, 2, 0x4c, 1, 0, 0x3b]];
            parts.concat().into()
        };
        assert!(decode(&gif(side, [1, 0]), Fit::Cover(100, 100)).is_err_and(|e| e.contains("grande")));
        assert!(decode(&gif([1, 0], side), Fit::Cover(100, 100)).is_err());
        let mut bmp = sample(ImageFormat::Bmp, 4, 4).to_vec();
        bmp[18..22].copy_from_slice(&60_000u32.to_le_bytes());
        bmp[22..26].copy_from_slice(&60_000u32.to_le_bytes());
        assert!(decode(&bmp.into(), Fit::Full).is_err());
        assert!(sane((10_000, 10_000)) && !sane((10_001, 10_000)) && !sane((0, 5)));
    }

    fn animated(size: u32, colors: &[u8]) -> Bytes {
        let chunk = |name: &[u8], data: &[u8]| {
            let mut c = [name, &(data.len() as u32).to_le_bytes(), data].concat();
            c.resize(c.len().next_multiple_of(2), 0);
            c
        };
        let side = &(size - 1).to_le_bytes()[..3];
        let mut body = [&b"WEBP"[..], &chunk(b"VP8X", &[&[0x12, 0, 0, 0][..], side, side].concat()), &chunk(b"ANIM", &[0; 6])].concat();
        for c in colors {
            let mut one = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(size, size, image::Rgba([*c, 0, 0, 255])).write_to(&mut one, ImageFormat::WebP).unwrap();
            body.extend(chunk(b"ANMF", &[&[0; 6][..], side, side, &[40, 0, 0, 0], &one.into_inner()[12..]].concat()));
        }
        chunk(b"RIFF", &body).into()
    }

    #[test]
    fn webp_animado_da_vueltas() {
        let b = animated(128, &[10, 120, 240]);
        let mut a = decode(&b, Fit::Cover(96, 96)).unwrap().anim.expect("animado");
        assert_eq!(frames(&b).unwrap().0.count(), 3);
        for _ in 0..5 {
            assert_eq!(a.next_frame().unwrap().size, [96, 96]);
        }
    }

    #[test]
    fn una_animada_de_un_solo_cuadro_se_queda_quieta() {
        let mut gif = Vec::new();
        let one = image::Frame::new(RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255])));
        image::codecs::gif::GifEncoder::new(&mut gif).encode_frame(one).unwrap();
        for b in [Bytes::from(gif), animated(16, &[10])] {
            assert!(decode(&b, Fit::Full).unwrap().anim.expect("animado").next_frame().is_none());
        }
    }

    #[test]
    fn medidas_disparatadas() {
        let crc = |d: &[u8]| {
            !d.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }))
        };
        let chunk = |name: &[u8], data: &[u8]| {
            let body = [name, data].concat();
            [&(data.len() as u32).to_be_bytes()[..], &body, &crc(&body).to_be_bytes()].concat()
        };
        let side = 60_000u32.to_be_bytes();
        let png = [
            &b"\x89PNG\r\n\x1a\n"[..],
            &chunk(b"IHDR", &[&side[..], &side, &[8, 6, 0, 0, 0]].concat()),
            &chunk(b"IDAT", &[0x78, 0x9c, 3, 0, 0, 0, 0, 1]),
            &chunk(b"IEND", &[]),
        ]
        .concat();
        let mut gif = b"GIF89a\xff\xff\xff\xff\0\0\0".to_vec();
        gif.extend(b",\0\0\0\0\x01\0\x01\0\x80\0\0\0\xff\xff\xff\x02\x02\x44\x01\0;");
        let empty = b"GIF89a\0\0\0\0\0\0\0;".to_vec();
        let mut frame = b"GIF89a\x08\0\x08\0\0\0\0".to_vec();
        frame.extend(b",\0\0\0\0\xff\xff\xff\xff\x80\0\0\0\xff\xff\xff\x02\x02\x44\x01\0;");
        for b in [png, gif, empty, frame] {
            assert!(decode(&b.into(), Fit::Full).is_err());
        }
    }

    #[test]
    fn imagenes_danadas() {
        let mut seed = 3u64;
        let mut roll = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut gif = Vec::new();
        let frames =
            [10u8, 90, 200].map(|c| image::Frame::new(RgbaImage::from_fn(40, 30, |x, y| image::Rgba([c, x as u8 * 5, y as u8 * 7, 255]))));
        image::codecs::gif::GifEncoder::new(&mut gif).encode_frames(frames).unwrap();
        let mut whole: Vec<Bytes> =
            [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP, ImageFormat::Bmp].map(|f| sample(f, 70, 50)).into();
        whole.extend([Bytes::from(gif), animated(24, &[10, 120, 240])]);
        for i in 0..600 {
            let mut d = whole[i % whole.len()].to_vec();
            for _ in 0..1 + roll(5) {
                let at = if roll(2) == 0 { roll(d.len().min(64)) } else { roll(d.len()) };
                d[at] = roll(256) as u8;
            }
            if roll(4) == 0 {
                d.truncate(roll(d.len()) + 1);
            }
            let fit = [Fit::Cover(24, 24), Fit::Width(16), Fit::Full][roll(3)];
            if let Ok(Picture { anim: Some(mut a), .. }) = decode(&d.into(), fit) {
                (0..6).for_each(|_| drop(a.next_frame()));
            }
        }
        for (w, h) in [(5000, 1), (1, 5000), (3000, 2)] {
            for fit in [Fit::Cover(24, 24), Fit::Width(16), Fit::Full] {
                decode(&sample(ImageFormat::Png, w, h), fit).unwrap();
            }
        }
    }
}
