use super::{Library, av, functions};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::fd::IntoRawFd;
use std::sync::OnceLock;

fn library() -> Option<Library> {
    static LIB: OnceLock<Option<Library>> = OnceLock::new();
    *LIB.get_or_init(|| Library::open(c"libva.so.2"))
}

macro_rules! forward {
    ($($name:ident($($a:ident)*) or $missing:expr;)*) => { $(
        #[unsafe(no_mangle)]
        #[allow(non_snake_case)]
        unsafe extern "C" fn $name($($a: usize),*) -> usize {
            static AT: OnceLock<usize> = OnceLock::new();
            let at = *AT.get_or_init(|| {
                let name = CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()).unwrap_or(c"");
                library().and_then(|l| l.find(name)).map_or(0, |p| p as usize)
            });
            if at == 0 {
                return $missing;
            }
            unsafe { std::mem::transmute::<usize, unsafe extern "C" fn($(forward!(@ $a)),*) -> usize>(at)($($a),*) }
        }
    )* };
    (@ $a:ident) => { usize };
}

const NO: usize = 0x14;
const NO_TEXT: &CStr = c"sin libva";
forward! {
    vaBeginPicture(a b c) or NO;
    vaCreateBuffer(a b c d e f g) or NO;
    vaCreateConfig(a b c d e f) or NO;
    vaCreateContext(a b c d e f g h) or NO;
    vaCreateImage(a b c d e) or NO;
    vaCreateSurfaces(a b c d e f g h) or NO;
    vaDeriveImage(a b c) or NO;
    vaDestroyBuffer(a b) or NO;
    vaDestroyConfig(a b) or NO;
    vaDestroyContext(a b) or NO;
    vaDestroyImage(a b) or NO;
    vaDestroySurfaces(a b c) or NO;
    vaEndPicture(a b) or NO;
    vaErrorStr(a) or NO_TEXT.as_ptr() as usize;
    vaGetImage(a b c d e f g) or NO;
    vaMapBuffer(a b c) or NO;
    vaMaxNumImageFormats(a) or 0;
    vaMaxNumProfiles(a) or 0;
    vaPutImage(a b c d e f g h i j k) or NO;
    vaQueryConfigProfiles(a b c) or NO;
    vaQueryImageFormats(a b c) or NO;
    vaQuerySurfaceAttributes(a b c d) or NO;
    vaQueryVendorString(a) or NO_TEXT.as_ptr() as usize;
    vaRenderPicture(a b c d) or NO;
    vaSyncSurface(a b) or NO;
    vaTerminate(a) or NO;
    vaUnmapBuffer(a b) or NO;
}

type Display = *mut c_void;
functions! {
    struct Own {
        vaInitialize: fn(Display, *mut c_int, *mut c_int) -> c_int,
        vaTerminate: fn(Display) -> c_int,
        vaMaxNumEntrypoints: fn(Display) -> c_int,
        vaQueryConfigEntrypoints: fn(Display, c_int, *mut c_int, *mut c_int) -> c_int,
        vaQueryVendorString: fn(Display) -> *const c_char,
        vaSetInfoCallback: fn(Display, *mut c_void, *mut c_void) -> *mut c_void,
        vaSetErrorCallback: fn(Display, *mut c_void, *mut c_void) -> *mut c_void,
        vaSyncSurface: fn(Display, u32) -> c_int,
        vaExportSurfaceHandle: fn(Display, u32, u32, u32, *mut c_void) -> c_int,
    }
}

pub(super) struct Card {
    own: Own,
    display: Display,
    pub device: *mut av::AVBufferRef,
    pub h264: bool,
    pub hevc: bool,
    pub name: String,
}

unsafe impl Send for Card {}
unsafe impl Sync for Card {}

pub(super) fn card() -> Option<&'static Card> {
    static CARD: OnceLock<Option<Card>> = OnceLock::new();
    CARD.get_or_init(|| {
        if std::env::var_os("LK_DEV_NOGPU").is_some() {
            return None;
        }
        let mut cards: Vec<_> = std::fs::read_dir("/dev/dri").ok()?.flatten().map(|e| e.path()).collect();
        cards.retain(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("renderD")));
        cards.sort();
        cards.iter().find_map(|p| Card::open(p)).filter(|c| c.h264 || c.hevc)
    })
    .as_ref()
}

impl Card {
    fn open(path: &std::path::Path) -> Option<Self> {
        let own = Own::load(library()?)?;
        let drm = Library::open(c"libva-drm.so.2")?.find(c"vaGetDisplayDRM")?;
        let file = std::fs::File::options().read(true).write(true).open(path).ok()?;
        unsafe {
            let get: unsafe extern "C" fn(c_int) -> Display = std::mem::transmute(drm);
            let fd = file.into_raw_fd();
            let display = get(fd);
            if display.is_null() {
                libc::close(fd);
                return None;
            }
            (own.vaSetInfoCallback)(display, std::ptr::null_mut(), std::ptr::null_mut());
            (own.vaSetErrorCallback)(display, std::ptr::null_mut(), std::ptr::null_mut());
            let (mut major, mut minor) = (0, 0);
            if (own.vaInitialize)(display, &mut major, &mut minor) != 0 {
                (own.vaTerminate)(display);
                libc::close(fd);
                return None;
            }
            let decodes = |profile: c_int| {
                const DECODE: c_int = 1;
                let mut list = vec![0; (own.vaMaxNumEntrypoints)(display).max(1) as usize];
                let mut n = 0;
                (own.vaQueryConfigEntrypoints)(display, profile, list.as_mut_ptr(), &mut n) == 0
                    && list.iter().take(n as usize).any(|e| *e == DECODE)
            };
            let (h264, hevc) = (decodes(7), decodes(17) && std::env::var_os("LK_DEV_NOHEVC").is_none());
            let vendor = (own.vaQueryVendorString)(display);
            let name = if vendor.is_null() { String::new() } else { CStr::from_ptr(vendor).to_string_lossy().into_owned() };
            let mut device = av::av_hwdevice_ctx_alloc(av::AVHWDeviceType_AV_HWDEVICE_TYPE_VAAPI);
            if device.is_null() {
                return None;
            }
            let inner = (*device).data.cast::<av::AVHWDeviceContext>();
            (*(*inner).hwctx.cast::<av::AVVAAPIDeviceContext>()).display = display;
            if av::av_hwdevice_ctx_init(device) < 0 {
                av::av_buffer_unref(&mut device);
                (own.vaTerminate)(display);
                libc::close(fd);
                return None;
            }
            log::info!("gráfica: {name}, H.264 {h264}, H.265 {hevc}");
            Some(Card { own, display, device, h264, hevc, name })
        }
    }

    pub fn export(&self, surface: u32) -> Option<av::VADRMPRIMESurfaceDescriptor> {
        unsafe {
            let mut out: av::VADRMPRIMESurfaceDescriptor = std::mem::zeroed();
            let how = av::VA_EXPORT_SURFACE_READ_ONLY | av::VA_EXPORT_SURFACE_SEPARATE_LAYERS;
            let kind = av::VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2;
            if (self.own.vaExportSurfaceHandle)(self.display, surface, kind, how, (&raw mut out).cast()) != 0 {
                return None;
            }
            (self.own.vaSyncSurface)(self.display, surface);
            Some(out)
        }
    }
}
