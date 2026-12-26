use super::{Library, functions, va};
use crate::place::blank;
use glow::HasContext;
use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

type Ptr = *mut c_void;
type CreateImage = unsafe extern "C" fn(Ptr, Ptr, u32, Ptr, *const i32) -> Ptr;
type DestroyImage = unsafe extern "C" fn(Ptr, Ptr) -> u32;
type ImageTarget = unsafe extern "C" fn(u32, Ptr);

functions! {
    struct Egl {
        eglGetCurrentDisplay: fn() -> Ptr,
        eglGetCurrentContext: fn() -> Ptr,
        eglQueryString: fn(Ptr, i32) -> *const c_char,
        eglGetProcAddress: fn(*const c_char) -> Ptr,
    }
}

fn egl() -> Option<&'static Egl> {
    static EGL: OnceLock<Option<Egl>> = OnceLock::new();
    EGL.get_or_init(|| Egl::load(Library::open(c"libEGL.so.1")?)).as_ref()
}

functions! {
    struct Glx {
        glXGetCurrentContext: fn() -> Ptr,
    }
}

pub(super) fn current_context() -> usize {
    static GLX: OnceLock<Option<Glx>> = OnceLock::new();
    let first = egl().map_or(0, |e| unsafe { (e.eglGetCurrentContext)() } as usize);
    if first != 0 {
        return first;
    }
    let glx = GLX.get_or_init(|| Library::open(c"libGLX.so.0").or_else(|| Library::open(c"libGL.so.1")).and_then(Glx::load));
    glx.as_ref().map_or(0, |g| unsafe { (g.glXGetCurrentContext)() } as usize)
}

pub(super) struct Bridge {
    display: Ptr,
    modifiers: bool,
    create: CreateImage,
    destroy: DestroyImage,
    target: ImageTarget,
}

pub(super) struct Shared<'a> {
    bridge: &'a Bridge,
    images: Vec<Ptr>,
    pub textures: Vec<glow::Texture>,
}

impl Bridge {
    pub fn new(gl: &glow::Context) -> Option<Self> {
        if std::env::var_os("LK_DEV_NODX").is_some() || !gl.supported_extensions().contains("GL_OES_EGL_image") {
            return None;
        }
        let egl = egl()?;
        unsafe {
            let display = (egl.eglGetCurrentDisplay)();
            if display.is_null() {
                return None;
            }

            const EXTENSIONS: i32 = 0x3055;
            let list = (egl.eglQueryString)(display, EXTENSIONS);
            let list = if list.is_null() { "" } else { CStr::from_ptr(list).to_str().unwrap_or("") };
            let has = |name: &str| list.split(' ').any(|e| e == name);
            if !has("EGL_EXT_image_dma_buf_import") {
                return None;
            }
            let find = |name: &CStr| Some((egl.eglGetProcAddress)(name.as_ptr())).filter(|p| !p.is_null());
            Some(Self {
                display,
                modifiers: has("EGL_EXT_image_dma_buf_import_modifiers"),
                create: std::mem::transmute::<Ptr, CreateImage>(find(c"eglCreateImageKHR")?),
                destroy: std::mem::transmute::<Ptr, DestroyImage>(find(c"eglDestroyImageKHR")?),
                target: std::mem::transmute::<Ptr, ImageTarget>(find(c"glEGLImageTargetTexture2DOES")?),
            })
        }
    }

    pub fn open(&self, gl: &glow::Context, surface: u32) -> Option<(Shared<'_>, u32, u32)> {
        let d = va::card()?.export(surface)?;
        let mut me = Shared { bridge: self, images: Vec::new(), textures: Vec::new() };
        for (i, layer) in d.layers.iter().take(d.num_layers as usize).enumerate() {
            let object = d.objects[layer.object_index[0] as usize & 3];
            let k = if i == 0 { 1 } else { 2 };
            const LINUX_DMA_BUF: u32 = 0x3270;
            #[rustfmt::skip]
            let mut attributes = vec![
                0x3057, (d.width / k) as i32, 0x3056, (d.height / k) as i32, 0x3271, layer.drm_format as i32,
                0x3272, object.fd, 0x3273, layer.offset[0] as i32, 0x3274, layer.pitch[0] as i32,
            ];
            if self.modifiers {
                let m = object.drm_format_modifier;
                attributes.extend([0x3443, m as u32 as i32, 0x3444, (m >> 32) as i32]);
            }
            attributes.push(0x3038);
            let image =
                unsafe { (self.create)(self.display, std::ptr::null_mut(), LINUX_DMA_BUF, std::ptr::null_mut(), attributes.as_ptr()) };
            if image.is_null() {
                break;
            }
            me.images.push(image);
            let Ok(texture) = blank(gl) else { break };
            me.textures.push(texture);
            unsafe { (self.target)(glow::TEXTURE_2D, image) };
        }
        for o in d.objects.iter().take(d.num_objects as usize) {
            unsafe { libc::close(o.fd) };
        }
        if me.textures.len() == 2 && unsafe { gl.get_error() } == glow::NO_ERROR {
            return Some((me, d.width, d.height));
        }
        me.close(gl);
        None
    }
}

impl Shared<'_> {
    pub fn close(self, gl: &glow::Context) {
        unsafe {
            for t in self.textures {
                gl.delete_texture(t);
            }
            for i in self.images {
                (self.bridge.destroy)(self.bridge.display, i);
            }
        }
    }
}
