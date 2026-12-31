use crate::frame::{Curve, Frame};
use glow::HasContext;

#[repr(C)]
pub(crate) struct Settings {
    pub to_rgb: [[f32; 4]; 3],
    pub place: [f32; 4],
    pub origin: [f32; 2],
    pub shift: [f32; 2],
    pub clip: [f32; 4],
    pub chroma_clip: [f32; 4],
    pub curve: [f32; 4],
}

pub(crate) const TONE: &str = "
uniform float curve;
vec3 to_screen(vec3 rgb) {
    if (curve < 0.5) return rgb;
    vec3 e = clamp(rgb, 0.0, 1.0);
    vec3 light;
    if (curve < 1.5) {
        vec3 low = e * e / 3.0;
        vec3 high = (exp((e - 0.5599107) / 0.17883277) + 0.28466892) / 12.0;
        vec3 scene = mix(high, low, vec3(lessThanEqual(e, vec3(0.5))));
        light = scene * (1000.0 / 203.0 * pow(max(dot(scene, vec3(0.2627, 0.678, 0.0593)), 1e-6), 0.2));
    } else {
        vec3 p = pow(e, vec3(1.0 / 78.84375));
        light = 10000.0 / 203.0 * pow(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), vec3(1.0 / 0.1593017578125));
    }
    float top = max(light.r, max(light.g, light.b));
    light *= (1.0 + top * (0.203 * 0.203)) / (1.0 + top);
    vec3 near = vec3(dot(light, vec3(1.660491, -0.587641, -0.07285)), dot(light, vec3(-0.12455, 1.1329, -0.008349)),
        dot(light, vec3(-0.018151, -0.100579, 1.11873)));
    return pow(clamp(near, 0.0, 1.0), vec3(1.0 / 2.2));
}
";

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
            curve: [
                match frame.color.curve {
                    Curve::Normal => 0.0,
                    Curve::Hlg => 1.0,
                    Curve::Pq => 2.0,
                },
                0.0,
                0.0,
                0.0,
            ],
        }
    }

    #[cfg(windows)]
    pub fn scaled(mut self, k: f32) -> Self {
        self.to_rgb.iter_mut().for_each(|r| r[..3].iter_mut().for_each(|v| *v *= k));
        self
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
