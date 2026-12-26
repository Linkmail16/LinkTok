use image::imageops::{FilterType, resize};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{CreateIcon, HICON};

macro_rules! drawings {
    ($($size:literal),*) => { &[$(($size, include_bytes!(concat!("../../../assets/app/marca_", $size, ".png")))),*] };
}

const DRAWINGS: &[(u32, &[u8])] = drawings!(16, 24, 32, 48, 64, 128, 256);

pub fn app_icon(size: u32) -> Vec<u8> {
    let (_, png) = DRAWINGS.iter().find(|d| d.0 >= size).unwrap_or(&DRAWINGS[DRAWINGS.len() - 1]);
    let image = image::load_from_memory(png).map(|i| i.into_rgba8()).unwrap_or_default();
    if image.width() == size { image.into_raw() } else { resize(&image, size, size, FilterType::Triangle).into_raw() }
}

#[cfg(windows)]
pub fn app_hicon(size: u32) -> windows::core::Result<HICON> {
    let mut pixels = app_icon(size);
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    let mask = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
    unsafe { CreateIcon(None, size as i32, size as i32, 1, 32, mask.as_ptr(), pixels.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_for_every_size() {
        for size in [16, 20, 24, 32, 40, 48, 64, 128, 256, 300] {
            let px = app_icon(size);
            assert_eq!(px.len(), (size * size * 4) as usize);
            let at = |x: f32, y: f32| {
                let i = (((y * size as f32) as u32 * size + (x * size as f32) as u32) * 4) as usize;
                [px[i], px[i + 1], px[i + 2], px[i + 3]]
            };
            assert!(at(0.0, 0.0)[3] < 16, "{size}");
            let (left, right) = (at(0.32, 0.5), at(0.72, 0.5));
            assert!(left[1] > 150 && left[0] < 90, "{size}: {left:?}");
            assert!(right[0] > 180 && right[1] < 110, "{size}: {right:?}");
        }

        #[cfg(windows)]
        assert!(app_hicon(32).is_ok());
    }
}
