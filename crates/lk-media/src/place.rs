use crate::frame::Frame;
use glow::HasContext;

#[repr(C)]
pub(crate) struct Settings {
    pub to_rgb: [[f32; 4]; 3],
    pub place: [f32; 4],
    pub origin: [f32; 2],
    pub shift: [f32; 2],
    pub clip: [f32; 4],
    pub chroma_clip: [f32; 4],
}

impl Settings {
    pub fn new(frame: &Frame, width: u32, height: u32) -> Self {
        let (sw, sh) = (width as f32, height as f32);
        let (x, y) = (frame.x as f32 / sw, frame.y as f32 / sh);
        let (w, h) = (frame.width as f32 / sw, frame.height as f32 / sh);
        let (place, origin) = match frame.rotation {
            90 => ([0.0, -h, w, 0.0], [x, y + h]),
            180 => ([-w, 0.0, 0.0, -h], [x + w, y + h]),
            270 => ([0.0, h, -w, 0.0], [x + w, y]),
            _ => ([w, 0.0, 0.0, h], [x, y]),
        };
        Self {
            to_rgb: frame.color.to_rgb(),
            place,
            origin,
            shift: [0.5 / sw, 0.0],
            clip: [x + 0.5 / sw, y + 0.5 / sh, x + w - 0.5 / sw, y + h - 0.5 / sh],
            chroma_clip: [x + 1.0 / sw, y + 1.0 / sh, x + w - 1.0 / sw, y + h - 1.0 / sh],
        }
    }
}

pub(crate) fn blank(gl: &glow::Context) -> Result<glow::Texture, String> {
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        for (name, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
        }
        Ok(texture)
    }
}

pub(crate) fn plane(gl: &glow::Context, format: u32, layout: u32, w: usize, h: usize) -> Result<glow::Texture, String> {
    let t = blank(gl)?;
    let none = glow::PixelUnpackData::Slice(None);
    unsafe {
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, 0);
        gl.tex_image_2d(glow::TEXTURE_2D, 0, format as i32, w as i32, h as i32, 0, layout, glow::UNSIGNED_BYTE, none);
    }
    Ok(t)
}
