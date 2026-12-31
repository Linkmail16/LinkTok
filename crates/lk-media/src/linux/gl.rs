use super::decode::{Picture, Planes};
use super::egl;
use crate::frame::{Frame, Pixels};
use crate::place::{Settings, TONE, plane};
use crate::player::Texture;
use glow::HasContext;
use std::sync::Arc;

const VERTEX: &str = "
out vec2 at;
uniform mat3x2 place;
void main() {
    vec2 p = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)) * 2.0;
    at = place * vec3(p, 1.0);
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}";
const FRAGMENT: &str = "
in vec2 at;
out vec4 color;
uniform sampler2D luma;
uniform sampler2D chroma;
uniform sampler2D other;
uniform vec4 to_rgb[3];
uniform vec4 clip;
uniform vec4 chroma_clip;
uniform vec2 shift;
uniform float level;
uniform bool apart;
void main() {
    vec2 p = clamp(at, clip.xy, clip.zw);
    vec2 q = clamp(p + shift, chroma_clip.xy, chroma_clip.zw);
    vec2 uv = apart ? vec2(texture(chroma, q).r, texture(other, q).r) : texture(chroma, q).rg;
    vec4 yuv = vec4(vec3(texture(luma, p).r, uv) * level, 1.0);
    color = vec4(to_screen(vec3(dot(to_rgb[0], yuv), dot(to_rgb[1], yuv), dot(to_rgb[2], yuv))), 1.0);
}";

struct Tools {
    program: glow::Program,
    array: glow::VertexArray,
    target: glow::Framebuffer,
    planes: Vec<glow::Texture>,
    shape: Vec<(usize, usize, usize)>,
    bridge: Option<egl::Bridge>,
}

impl Tools {
    fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let version = if gl.version().is_embedded {
                "#version 300 es\nprecision highp float;\nprecision highp sampler2D;"
            } else {
                "#version 330 core"
            };
            let program = gl.create_program()?;
            for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, &format!("{TONE}{FRAGMENT}"))] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{version}{text}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(format!("shader de video: {}", gl.get_shader_info_log(shader)));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(format!("shader de video: {}", gl.get_program_info_log(program)));
            }
            let (array, target) = (gl.create_vertex_array()?, gl.create_framebuffer()?);
            Ok(Self { program, array, target, planes: Vec::new(), shape: Vec::new(), bridge: egl::Bridge::new(gl) })
        }
    }

    fn upload(&mut self, gl: &glow::Context, p: &Planes) -> Result<(), String> {
        let joined = p.list.len() == 2;
        let formats = |i: usize| match (i > 0 && joined, p.bytes) {
            (false, 1) => (glow::R8, glow::RED),
            (true, 1) => (glow::RG8, glow::RG),
            (false, _) => (glow::R16, glow::RED),
            (true, _) => (glow::RG16, glow::RG),
        };
        let kind = if p.bytes == 1 { glow::UNSIGNED_BYTE } else { glow::UNSIGNED_SHORT };
        let shape: Vec<_> = p.list.iter().map(|l| (l.width, l.height, p.bytes)).collect();
        if self.shape != shape {
            self.drop_planes(gl);
            for (i, l) in p.list.iter().enumerate() {
                let (format, layout) = formats(i);
                self.planes.push(plane(gl, format, layout, l.width, l.height)?);
            }
            self.shape = shape;
        }
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            for (i, (l, t)) in p.list.iter().zip(&self.planes).enumerate() {
                let sample = p.bytes * if i > 0 && joined { 2 } else { 1 };
                gl.bind_texture(glow::TEXTURE_2D, Some(*t));
                gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, (l.stride / sample) as i32);
                let pixels = glow::PixelUnpackData::Slice(Some(l.data));
                gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, l.width as i32, l.height as i32, formats(i).1, kind, pixels);
            }
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        }
        Ok(())
    }

    fn draw(&self, gl: &glow::Context, set: &Settings, planes: &[glow::Texture], level: f32, (w, h): (u32, u32), to: glow::Texture) {
        let [a, b, c, d] = set.place;
        let place = [a, b, c, d, set.origin[0], set.origin[1]];
        unsafe {
            let old_target = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut view = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut view);
            for (i, t) in planes.iter().enumerate() {
                gl.active_texture(glow::TEXTURE0 + i as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(*t));
            }
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.target));
            gl.framebuffer_texture_2d(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(to), 0);
            gl.viewport(0, 0, w as i32, h as i32);
            for off in [glow::BLEND, glow::SCISSOR_TEST, glow::DEPTH_TEST, glow::CULL_FACE] {
                gl.disable(off);
            }
            if !gl.version().is_embedded {
                gl.disable(glow::FRAMEBUFFER_SRGB);
            }
            gl.use_program(Some(self.program));
            let at = |name: &str| gl.get_uniform_location(self.program, name);
            for (i, name) in ["luma", "chroma", "other"].into_iter().enumerate() {
                gl.uniform_1_i32(at(name).as_ref(), if i < planes.len() { i as i32 } else { 1 });
            }
            gl.uniform_1_i32(at("apart").as_ref(), (planes.len() == 3) as i32);
            gl.uniform_1_f32(at("level").as_ref(), level);
            gl.uniform_matrix_3x2_f32_slice(at("place").as_ref(), false, &place);
            gl.uniform_4_f32_slice(at("to_rgb").as_ref(), set.to_rgb.as_flattened());
            gl.uniform_4_f32_slice(at("clip").as_ref(), &set.clip);
            gl.uniform_4_f32_slice(at("chroma_clip").as_ref(), &set.chroma_clip);
            gl.uniform_2_f32_slice(at("shift").as_ref(), &set.shift);
            gl.uniform_1_f32(at("curve").as_ref(), set.curve[0]);
            gl.bind_vertex_array(Some(self.array));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.use_program(None);
            for i in (0..planes.len()).rev() {
                gl.active_texture(glow::TEXTURE0 + i as u32);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.framebuffer_texture_2d(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, None, 0);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old_target);
            gl.viewport(view[0], view[1], view[2], view[3]);
        }
    }

    fn show(&mut self, gl: &glow::Context, frame: &Frame, picture: &Picture, to: glow::Texture) -> Result<(), String> {
        if let (Some(bridge), Some(surface)) = (&self.bridge, picture.surface()) {
            if let Some((shared, w, h)) = bridge.open(gl, surface) {
                self.draw(gl, &Settings::new(frame, w, h), &shared.textures, 1.0, frame.size(), to);
                shared.close(gl);
                return Ok(());
            }
            log::info!("video por la CPU: OpenGL no abre los cuadros de la gráfica");
            self.bridge = None;
        }
        let own = picture.surface().map(|_| picture.download()).transpose()?;
        let planes = own.as_ref().unwrap_or(picture).planes().ok_or("Formato de imagen desconocido")?;
        self.upload(gl, &planes)?;
        let set = Settings::new(frame, planes.list[0].width as u32, planes.list[0].height as u32);
        self.draw(gl, &set, &self.planes, planes.scale, frame.size(), to);
        Ok(())
    }

    fn drop_planes(&mut self, gl: &glow::Context) {
        self.shape.clear();
        self.planes.drain(..).for_each(|t| unsafe { gl.delete_texture(t) });
    }

    fn close(mut self, gl: &glow::Context) {
        self.drop_planes(gl);
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.array);
            gl.delete_framebuffer(self.target);
        }
    }
}

#[derive(Default)]
pub(crate) struct View {
    gl: Option<(Arc<glow::Context>, usize)>,
    tools: Option<Tools>,
    now: Option<Texture>,
    filled: bool,
    failed: bool,
}

impl View {
    pub fn update(&mut self, gl: &Arc<glow::Context>, frame: Option<&Frame>, _then: Option<&Frame>) -> Option<Texture> {
        if let Some(frame) = frame.filter(|_| !self.failed) {
            if self.gl.is_none() {
                self.gl = Some((gl.clone(), egl::current_context()));
            }
            match self.show(gl, frame) {
                Ok(()) => self.filled = true,
                Err(e) => {
                    log::warn!("no se pudo mostrar un cuadro: {e}");
                    self.failed = self.tools.is_none();
                }
            }
        }
        self.now.filter(|_| self.filled)
    }

    fn show(&mut self, gl: &glow::Context, frame: &Frame) -> Result<(), String> {
        let (width, height) = frame.size();
        if self.now.is_none_or(|t| (t.width, t.height) != (width, height)) {
            if let Some(old) = self.now.take() {
                unsafe { gl.delete_texture(old.texture) };
            }
            self.filled = false;
            let texture = plane(gl, glow::RGBA8, glow::RGBA, width as usize, height as usize)?;
            self.now = Some(Texture { texture, width, height });
        }
        if self.tools.is_none() {
            self.tools = Some(Tools::new(gl)?);
        }
        let (Some(tools), Some(to)) = (&mut self.tools, self.now) else { return Ok(()) };
        let Pixels::Av(picture) = &frame.pixels;
        tools.show(gl, frame, picture, to.texture)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let Some((gl, context)) = self.gl.take() else { return };
        if context == 0 || egl::current_context() != context {
            return;
        }
        if let Some(t) = self.tools.take() {
            t.close(&gl);
        }
        if let Some(t) = self.now.take() {
            unsafe { gl.delete_texture(t.texture) };
        }
    }
}
