use crate::frame::{Frame, Nv12, Pixels};
use crate::gpu::Gpu;
use crate::place::{Settings, TONE, blank, plane};
use crate::player::Texture;
use glow::HasContext;
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::Arc;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_SRV_DIMENSION_TEXTURE2D};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::OpenGL::{HGLRC, wglGetCurrentContext, wglGetProcAddress};
use windows::core::{BOOL, Interface, s};

type OpenDevice = unsafe extern "system" fn(*mut c_void) -> HANDLE;
type CloseDevice = unsafe extern "system" fn(HANDLE) -> BOOL;
type Register = unsafe extern "system" fn(HANDLE, *mut c_void, u32, u32, u32) -> HANDLE;
type Unregister = unsafe extern "system" fn(HANDLE, HANDLE) -> BOOL;
type Lock = unsafe extern "system" fn(HANDLE, i32, *mut HANDLE) -> BOOL;

#[derive(Clone, Copy)]
struct Wgl {
    open: OpenDevice,
    close: CloseDevice,
    register: Register,
    unregister: Unregister,
    lock: Lock,
    unlock: Lock,
}

impl Wgl {
    #[allow(clippy::missing_transmute_annotations)]
    fn load() -> Option<Self> {
        unsafe {
            Some(Self {
                open: std::mem::transmute::<_, OpenDevice>(wglGetProcAddress(s!("wglDXOpenDeviceNV"))?),
                close: std::mem::transmute::<_, CloseDevice>(wglGetProcAddress(s!("wglDXCloseDeviceNV"))?),
                register: std::mem::transmute::<_, Register>(wglGetProcAddress(s!("wglDXRegisterObjectNV"))?),
                unregister: std::mem::transmute::<_, Unregister>(wglGetProcAddress(s!("wglDXUnregisterObjectNV"))?),
                lock: std::mem::transmute::<_, Lock>(wglGetProcAddress(s!("wglDXLockObjectsNV"))?),
                unlock: std::mem::transmute::<_, Lock>(wglGetProcAddress(s!("wglDXUnlockObjectsNV"))?),
            })
        }
    }
}

struct Bridge {
    wgl: Wgl,
    gpu: Arc<Gpu>,
    device: HANDLE,
    tools: RefCell<Tools>,
}

struct Tools {
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    pixel_hdr: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    settings: ID3D11Buffer,
    copy: Option<Copied>,
    shared: Vec<Shared>,
    room: (u32, u32),
    turn: u64,
}

struct Copied {
    texture: ID3D11Texture2D,
    planes: [Option<ID3D11ShaderResourceView>; 2],
    size: (u32, u32),
    format: DXGI_FORMAT,
}

struct Shared {
    texture: glow::Texture,
    object: HANDLE,
    target: ID3D11RenderTargetView,
    locked: bool,
    frame: u64,
    used: u64,
}

const SHARED: usize = 3;
const SIDE: u32 = 1920;

type Failed = windows::core::Error;
fn missing() -> Failed {
    Failed::from_hresult(windows::Win32::Foundation::E_FAIL)
}

fn made<T>(f: impl FnOnce(Option<*mut Option<T>>) -> windows::core::Result<()>) -> windows::core::Result<T> {
    let mut out = None;
    f(Some(&mut out))?;
    out.ok_or_else(missing)
}

fn texture_desc((width, height): (u32, u32), format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    }
}

impl Tools {
    fn new(gpu: &Gpu) -> windows::core::Result<Self> {
        let sampler = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            ..Default::default()
        };
        let settings = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<Settings>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let device = &gpu.device;
        unsafe {
            Ok(Self {
                vertex: made(|o| device.CreateVertexShader(include_bytes!("shaders/vertex.cso"), None, o))?,
                pixel: made(|o| device.CreatePixelShader(include_bytes!("shaders/pixel.cso"), None, o))?,
                pixel_hdr: made(|o| device.CreatePixelShader(include_bytes!("shaders/pixel_hdr.cso"), None, o))?,
                sampler: made(|o| device.CreateSamplerState(&sampler, o))?,
                settings: made(|o| device.CreateBuffer(&settings, None, o))?,
                copy: None,
                shared: Vec::new(),
                room: (SIDE, SIDE),
                turn: 0,
            })
        }
    }
}

impl Copied {
    fn new(device: &ID3D11Device, size: (u32, u32), format: DXGI_FORMAT) -> windows::core::Result<Self> {
        unsafe {
            let texture: ID3D11Texture2D =
                made(|o| device.CreateTexture2D(&texture_desc(size, format, D3D11_BIND_SHADER_RESOURCE), None, o))?;
            let plane = |format| {
                let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } },
                };
                made(|o| device.CreateShaderResourceView(&texture, Some(&desc), o)).map(Some)
            };
            let (luma, chroma) = if format == DXGI_FORMAT_P010 {
                (DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM)
            } else {
                (DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM)
            };
            Ok(Self { planes: [plane(luma)?, plane(chroma)?], texture, size, format })
        }
    }
}

type Current = Option<(ManuallyDrop<Rc<Bridge>>, HGLRC)>;
thread_local! {
    static BRIDGE: RefCell<Current> = const { RefCell::new(None) };
}

impl Bridge {
    fn get(gl: &Arc<glow::Context>, gpu: &Arc<Gpu>) -> Option<Rc<Bridge>> {
        if std::env::var_os("LK_DEV_NODX").is_some() {
            return None;
        }
        BRIDGE.with_borrow_mut(|current| {
            let context = unsafe { wglGetCurrentContext() };
            if let Some((b, _)) = current.as_ref().filter(|(b, c)| Arc::ptr_eq(&b.gpu, gpu) && *c == context) {
                return Some(Rc::clone(b));
            }
            if let Some((old, before)) = current.take()
                && before == context
            {
                old.close_all(gl);
                drop(ManuallyDrop::into_inner(old));
            }
            let v = gl.version();
            if (v.major, v.minor) < (4, 3) && !gl.supported_extensions().contains("GL_ARB_copy_image") {
                return None;
            }
            let wgl = Wgl::load()?;
            let tools = RefCell::new(Tools::new(gpu).ok()?);
            let device = unsafe { (wgl.open)(gpu.device.as_raw()) };
            if device.is_invalid() {
                return None;
            }
            let made = Rc::new(Bridge { wgl, gpu: gpu.clone(), device, tools });
            *current = Some((ManuallyDrop::new(made.clone()), context));
            Some(made)
        })
    }

    fn show(&self, gl: &glow::Context, frame: &Frame, then: Option<&Frame>, to: glow::Texture) -> windows::core::Result<()> {
        let mut tools = self.tools.borrow_mut();
        let tools = &mut *tools;
        let (w, h) = frame.size();
        let i = match tools.shared.iter().position(|s| s.frame == frame.id) {
            Some(i) => i,
            None => self.draw(gl, tools, frame)?,
        };
        let s = &mut tools.shared[i];
        if !s.locked {
            unsafe { (self.wgl.lock)(self.device, 1, &mut s.object).ok()? };
            s.locked = true;
        }
        unsafe {
            let kind = glow::TEXTURE_2D;
            gl.copy_image_sub_data(s.texture, kind, 0, 0, 0, 0, to, kind, 0, 0, 0, 0, w as i32, h as i32, 1);
        }
        if let Some(then) = then.filter(|t| tools.shared.iter().all(|s| s.frame != t.id)) {
            self.draw(gl, tools, then)?;
        }
        Ok(())
    }

    fn draw(&self, gl: &glow::Context, tools: &mut Tools, frame: &Frame) -> windows::core::Result<usize> {
        let Pixels::Gpu { texture, slice, .. } = &frame.pixels else { return Err(missing()) };
        let (w, h) = frame.size();
        if w > tools.room.0 || h > tools.room.1 {
            tools.shared.drain(..).for_each(|s| self.close(gl, s));
            tools.room = (tools.room.0.max(w), tools.room.1.max(h));
        }
        let used = tools.shared.len();
        let next = if used < SHARED {
            tools.shared.push(self.share(gl, tools.room)?);
            used
        } else {
            tools.shared.iter().enumerate().min_by_key(|(_, s)| s.used).map_or(0, |(i, _)| i)
        };
        let s = &mut tools.shared[next];
        if s.locked {
            unsafe { (self.wgl.unlock)(self.device, 1, &mut s.object).ok()? };
            s.locked = false;
        }
        tools.turn += 1;
        (s.used, s.frame) = (tools.turn, 0);

        let area = ((frame.x + frame.width).next_multiple_of(2), (frame.y + frame.height).next_multiple_of(2));
        let mut from = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut from) };
        let size = tools.copy.as_ref().filter(|c| c.format == from.Format).map_or((0, 0), |c| c.size);
        if area.0 > size.0 || area.1 > size.1 {
            tools.copy = None;
            tools.copy = Some(Copied::new(&self.gpu.device, (area.0.max(size.0), area.1.max(size.1)), from.Format)?);
        }
        let Some(copy) = &tools.copy else { return Err(missing()) };
        let level = if from.Format == DXGI_FORMAT_P010 { 65535.0 / (255.0 * 256.0) } else { 1.0 };
        let settings = Settings::new(frame, copy.size.0, copy.size.1).scaled(level);
        let pixel = if settings.curve[0] > 0.0 { &tools.pixel_hdr } else { &tools.pixel };
        unsafe {
            let _guard = self.gpu.lock();
            let ctx = &self.gpu.context;
            let area = D3D11_BOX { left: 0, top: 0, front: 0, right: area.0, bottom: area.1, back: 1 };
            ctx.CopySubresourceRegion(&copy.texture, 0, 0, 0, 0, texture, *slice, Some(&area));
            ctx.UpdateSubresource(&tools.settings, 0, None, (&raw const settings).cast(), 0, 0);
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&tools.vertex, None);
            ctx.PSSetShader(pixel, None);
            ctx.GSSetShader(None, None);
            let settings = [Some(tools.settings.clone())];
            ctx.VSSetConstantBuffers(0, Some(&settings));
            ctx.PSSetConstantBuffers(0, Some(&settings));
            ctx.PSSetSamplers(0, Some(&[Some(tools.sampler.clone())]));
            ctx.PSSetShaderResources(0, Some(&copy.planes));
            let view = D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() };
            ctx.RSSetViewports(Some(&[view]));
            ctx.RSSetState(None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.OMSetDepthStencilState(None, 0);
            ctx.OMSetRenderTargets(Some(&[Some(s.target.clone())]), None);
            ctx.Draw(3, 0);
            ctx.OMSetRenderTargets(None, None);
            ctx.PSSetShaderResources(0, Some(&[None, None]));
            ctx.Flush();
        }
        s.frame = frame.id;
        Ok(next)
    }

    fn share(&self, gl: &glow::Context, size: (u32, u32)) -> windows::core::Result<Shared> {
        let device = &self.gpu.device;
        let bind = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
        unsafe {
            let dx: ID3D11Texture2D = made(|o| device.CreateTexture2D(&texture_desc(size, DXGI_FORMAT_R8G8B8A8_UNORM, bind), None, o))?;
            let target = made(|o| device.CreateRenderTargetView(&dx, None, o))?;
            let texture = blank(gl).map_err(|_| missing())?;
            let object = (self.wgl.register)(self.device, dx.as_raw(), texture.0.get(), glow::TEXTURE_2D, 0);
            if object.is_invalid() {
                gl.delete_texture(texture);
                return Err(missing());
            }
            Ok(Shared { texture, object, target, locked: false, frame: 0, used: 0 })
        }
    }

    fn close(&self, gl: &glow::Context, mut s: Shared) {
        unsafe {
            if s.locked {
                let _ = (self.wgl.unlock)(self.device, 1, &mut s.object);
            }
            let _ = (self.wgl.unregister)(self.device, s.object);
            gl.delete_texture(s.texture);
        }
    }

    fn close_all(&self, gl: &glow::Context) {
        let mut tools = self.tools.borrow_mut();
        tools.copy = None;
        tools.shared.drain(..).for_each(|s| self.close(gl, s));
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.wgl.close)(self.device);
        }
    }
}

struct Upload {
    program: glow::Program,
    array: glow::VertexArray,
    planes: [glow::Texture; 2],
    target: glow::Framebuffer,
    stride: usize,
    rows: usize,
}

const VERTEX: &str = "
out vec2 at;
uniform mat3x2 place;
void main() {
    vec2 p = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0;
    at = place * vec3(p, 1.0);
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}";
const FRAGMENT: &str = "
in vec2 at;
out vec4 color;
uniform sampler2D luma;
uniform sampler2D chroma;
uniform vec4 to_rgb[3];
uniform vec4 clip;
uniform vec4 chroma_clip;
uniform vec2 shift;
void main() {
    vec2 p = clamp(at, clip.xy, clip.zw);
    vec4 yuv = vec4(texture(luma, p).r, texture(chroma, clamp(p + shift, chroma_clip.xy, chroma_clip.zw)).rg, 1.0);
    color = vec4(to_screen(vec3(dot(to_rgb[0], yuv), dot(to_rgb[1], yuv), dot(to_rgb[2], yuv))), 1.0);
}";

impl Upload {
    fn new(gl: &glow::Context, nv12: &Nv12) -> windows::core::Result<Self> {
        unsafe {
            let program = gl.create_program().map_err(|_| missing())?;
            for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, &format!("{TONE}{FRAGMENT}"))] {
                let shader = gl.create_shader(kind).map_err(|_| missing())?;
                gl.shader_source(shader, &format!("#version 330 core{text}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    log::warn!("shader de video: {}", gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            let array = gl.create_vertex_array().map_err(|_| missing())?;
            let (stride, rows) = (nv12.stride, nv12.height);
            let planes = [
                plane(gl, glow::R8, glow::RED, stride, rows).map_err(|_| missing())?,
                plane(gl, glow::RG8, glow::RG, stride / 2, rows / 2).map_err(|_| missing())?,
            ];
            let target = gl.create_framebuffer().map_err(|_| missing())?;
            Ok(Self { program, array, planes, target, stride, rows })
        }
    }

    fn draw(&self, gl: &glow::Context, frame: &Frame, nv12: &Nv12, to: glow::Texture) {
        let (width, height) = frame.size();
        let set = Settings::new(frame, self.stride as u32, self.rows as u32);
        let [a, b, c, d] = set.place;
        let place = [a, b, c, d, set.origin[0], set.origin[1]];
        unsafe {
            let old_target = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut view = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut view);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            let split = self.stride * self.rows;
            for (i, (texture, layout, w, h, data)) in [
                (self.planes[0], glow::RED, self.stride, self.rows, &nv12.data[..split]),
                (self.planes[1], glow::RG, self.stride / 2, self.rows / 2, &nv12.data[split..]),
            ]
            .into_iter()
            .enumerate()
            {
                gl.active_texture(glow::TEXTURE0 + i as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                let pixels = glow::PixelUnpackData::Slice(Some(data));
                gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w as i32, h as i32, layout, glow::UNSIGNED_BYTE, pixels);
            }
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.target));
            gl.framebuffer_texture_2d(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(to), 0);
            gl.viewport(0, 0, width as i32, height as i32);
            for off in [glow::BLEND, glow::SCISSOR_TEST, glow::DEPTH_TEST, glow::CULL_FACE, glow::FRAMEBUFFER_SRGB] {
                gl.disable(off);
            }
            gl.use_program(Some(self.program));
            let at = |name: &str| gl.get_uniform_location(self.program, name);
            gl.uniform_1_i32(at("luma").as_ref(), 0);
            gl.uniform_1_i32(at("chroma").as_ref(), 1);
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
            gl.active_texture(glow::TEXTURE0);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old_target);
            gl.viewport(view[0], view[1], view[2], view[3]);
        }
    }

    fn close(&self, gl: &glow::Context) {
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.array);
            gl.delete_framebuffer(self.target);
            for t in self.planes {
                gl.delete_texture(t);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct View {
    gl: Option<(Arc<glow::Context>, HGLRC)>,
    bridge: Option<Rc<Bridge>>,
    upload: Option<Upload>,
    now: Option<Texture>,
    filled: bool,
    failed: bool,
}

impl View {
    pub fn update(&mut self, gl: &Arc<glow::Context>, frame: Option<&Frame>, then: Option<&Frame>) -> Option<Texture> {
        let Some(frame) = frame else { return self.now.filter(|_| self.filled) };
        if self.gl.is_none() {
            self.gl = Some((gl.clone(), unsafe { wglGetCurrentContext() }));
        }
        match self.place(gl, frame.size()).and_then(|to| self.convert(gl, frame, then, to)) {
            Ok(()) => self.filled = true,
            Err(e) => log::warn!("no se pudo mostrar un cuadro: {e}"),
        }
        self.now.filter(|_| self.filled)
    }

    fn place(&mut self, gl: &glow::Context, (width, height): (u32, u32)) -> windows::core::Result<glow::Texture> {
        if let Some(t) = self.now.filter(|t| (t.width, t.height) == (width, height)) {
            return Ok(t.texture);
        }
        if let Some(old) = self.now.take() {
            unsafe { gl.delete_texture(old.texture) };
        }
        self.filled = false;
        let texture = plane(gl, glow::RGBA8, glow::RGBA, width as usize, height as usize).map_err(|_| missing())?;
        self.now = Some(Texture { texture, width, height });
        Ok(texture)
    }

    fn convert(&mut self, gl: &Arc<glow::Context>, frame: &Frame, then: Option<&Frame>, to: glow::Texture) -> windows::core::Result<()> {
        if let Pixels::Gpu { gpu, .. } = &frame.pixels
            && !self.failed
        {
            if self.bridge.as_ref().is_none_or(|b| !Arc::ptr_eq(&b.gpu, gpu)) {
                self.bridge = Bridge::get(gl, gpu);
            }
            match self.bridge.as_ref().map(|b| b.show(gl, frame, then, to)) {
                Some(Ok(())) => return Ok(()),
                Some(Err(e)) => log::warn!("video por la CPU: {e}"),
                None => log::info!("video por la CPU: OpenGL no comparte con Direct3D"),
            }
            self.bridge = None;
            self.failed = true;
        }
        let copy = frame.to_cpu().map_err(|_| missing())?;
        let nv12 = frame.plain(&copy).ok_or_else(missing)?;
        if nv12.data.len() < nv12.stride * nv12.height * 3 / 2 {
            return Err(missing());
        }
        if let Some(old) = self.upload.take_if(|u| (u.stride, u.rows) != (nv12.stride, nv12.height)) {
            old.close(gl);
        }
        if self.upload.is_none() {
            self.upload = Some(Upload::new(gl, nv12)?);
        }
        if let Some(u) = &self.upload {
            u.draw(gl, frame, nv12, to);
        }
        Ok(())
    }
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some((gl, context)) = self.gl.take()
            && unsafe { wglGetCurrentContext() } == context
        {
            if let Some(u) = self.upload.take() {
                u.close(&gl);
            }
            if let Some(t) = self.now.take() {
                unsafe { gl.delete_texture(t.texture) };
            }
        }
    }
}
