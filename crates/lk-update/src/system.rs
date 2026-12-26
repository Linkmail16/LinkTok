use crate::Error;
use crate::manifest::{Manifest, Package};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86,
    X64,
    Arm64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct System {
    pub windows: Option<(u32, u32, u32)>,
    pub arch: Arch,
    pub v3: bool,
}

impl System {
    pub fn here() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let v3 = {
            use std::arch::is_x86_feature_detected as has;
            has!("avx2") && has!("bmi1") && has!("bmi2") && has!("f16c") && has!("fma") && has!("lzcnt") && has!("movbe")
        };
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let v3 = false;
        let arch = os::arch();
        Self { windows: os::version(), arch, v3: v3 && arch == Arch::X64 }
    }

    fn wanted(&self) -> Vec<&'static str> {
        let Some((major, minor, build)) = self.windows else {
            return match self.arch {
                Arch::X64 => vec!["linux-x64"],
                Arch::Arm64 => vec!["linux-arm64"],
                Arch::X86 => vec![],
            };
        };
        match self.arch {
            Arch::X64 if self.v3 => vec!["windows-x64-v3", "windows-x64", "windows-x86"],
            Arch::X64 => vec!["windows-x64", "windows-x86"],
            Arch::X86 => vec!["windows-x86"],
            Arch::Arm64 if (major, minor, build) >= (10, 0, 22000) => vec!["windows-arm64", "windows-x64", "windows-x86"],
            Arch::Arm64 => vec!["windows-arm64", "windows-x86"],
        }
    }

    pub fn pick<'a>(&self, m: &'a Manifest) -> Result<&'a Package, Error> {
        let mut old: Option<&str> = None;
        for p in self.wanted().iter().filter_map(|id| m.package(id)) {
            let here = self.windows.unwrap_or((u32::MAX, 0, 0));
            if triple(&p.min_windows) <= here {
                return Ok(p);
            }
            old = old.filter(|o| triple(o) <= triple(&p.min_windows)).or(Some(&p.min_windows));
        }
        Err(old.map_or(Error::NoPackage, |v| Error::TooOld(v.into())))
    }
}

fn triple(s: &str) -> (u32, u32, u32) {
    let mut n = s.split('.').map(|p| p.parse().unwrap_or(0));
    let mut next = || n.next().unwrap_or(0);
    (next(), next(), next())
}

#[cfg(not(windows))]
mod os {
    use super::Arch;
    pub fn version() -> Option<(u32, u32, u32)> {
        None
    }

    pub fn arch() -> Arch {
        if cfg!(target_arch = "x86_64") {
            Arch::X64
        } else if cfg!(target_arch = "aarch64") {
            Arch::Arm64
        } else {
            Arch::X86
        }
    }
}

#[cfg(windows)]
mod os {
    use super::Arch;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::SystemInformation::*;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    fn find(dll: &[u8], name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
        debug_assert!(dll.ends_with(b"\0") && name.ends_with(b"\0"));
        unsafe { GetProcAddress(GetModuleHandleA(dll.as_ptr()), name.as_ptr()) }
    }

    pub fn version() -> Option<(u32, u32, u32)> {
        type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
        let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        let f: RtlGetVersion = unsafe { std::mem::transmute(find(b"ntdll.dll\0", b"RtlGetVersion\0")?) };
        unsafe { f(&mut v) };
        Some((v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber))
    }

    pub fn arch() -> Arch {
        type IsWow64Process2 = unsafe extern "system" fn(isize, *mut u16, *mut u16) -> i32;
        if let Some(f) = find(b"kernel32.dll\0", b"IsWow64Process2\0") {
            let f: IsWow64Process2 = unsafe { std::mem::transmute(f) };
            let (mut process, mut native) = (0, 0);
            if unsafe { f(GetCurrentProcess() as isize, &mut process, &mut native) } != 0 {
                return match native {
                    IMAGE_FILE_MACHINE_ARM64 => Arch::Arm64,
                    IMAGE_FILE_MACHINE_AMD64 => Arch::X64,
                    _ => Arch::X86,
                };
            }
        }
        let mut i = SYSTEM_INFO::default();
        unsafe { GetNativeSystemInfo(&mut i) };
        match unsafe { i.Anonymous.Anonymous.wProcessorArchitecture } {
            PROCESSOR_ARCHITECTURE_ARM64 => Arch::Arm64,
            PROCESSOR_ARCHITECTURE_AMD64 => Arch::X64,
            _ => Arch::X86,
        }
    }
}

#[cfg(windows)]
pub mod registry {
    use windows_sys::Win32::System::Registry::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn get(key: &str, name: &str, kind: u32) -> Option<Vec<u8>> {
        let (key, name) = (wide(key), wide(name));
        let mut size = 0;
        unsafe {
            let ask = |out: *mut u8, size: &mut u32| {
                RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, std::ptr::null_mut(), out.cast(), size)
            };
            if ask(std::ptr::null_mut(), &mut size) != 0 {
                return None;
            }
            let mut b = vec![0u8; size as usize];
            (ask(b.as_mut_ptr(), &mut size) == 0).then(|| {
                b.truncate(size as usize);
                b
            })
        }
    }

    pub fn text(key: &str, name: &str) -> Option<String> {
        let b = get(key, name, RRF_RT_REG_SZ)?;
        let w: Vec<u16> = b.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
        Some(String::from_utf16_lossy(&w))
    }

    pub fn dword(key: &str, name: &str) -> Option<u32> {
        get(key, name, RRF_RT_REG_DWORD)?.try_into().ok().map(u32::from_le_bytes)
    }

    fn set(key: &str, name: &str, kind: u32, data: &[u8]) -> bool {
        let (key, name) = (wide(key), wide(name));
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, data.as_ptr().cast(), data.len() as u32) == 0 }
    }

    pub fn set_text(key: &str, name: &str, value: &str) -> bool {
        let b: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
        set(key, name, REG_SZ, &b)
    }

    pub fn set_dword(key: &str, name: &str, value: u32) -> bool {
        set(key, name, REG_DWORD, &value.to_le_bytes())
    }

    pub fn remove(key: &str) -> bool {
        assert!(key.trim_matches('\\').contains('\\'), "eso borraría demasiado: {key}");
        let k = wide(key);
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) == 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(ids: &[(&str, &str)]) -> Manifest {
        let packages = ids.iter().map(|(id, min)| Package { id: (*id).into(), min_windows: (*min).into(), ..Default::default() }).collect();
        Manifest { packages, ..Default::default() }
    }

    const W: &str = "10.0.17763";

    #[test]
    fn each_machine_gets_its_own() {
        let m = manifest(&[("windows-x64", W), ("windows-x64-v3", W), ("windows-x86", W), ("windows-arm64", W), ("linux-x64", "")]);
        let pick = |windows, arch, v3| System { windows, arch, v3 }.pick(&m).map(|p| p.id.clone());
        let (w10, w11) = (Some((10, 0, 19045)), Some((10, 0, 26100)));
        assert_eq!(pick(w10, Arch::X64, false).unwrap(), "windows-x64");
        assert_eq!(pick(w11, Arch::X64, true).unwrap(), "windows-x64-v3");
        assert_eq!(pick(w10, Arch::X86, true).unwrap(), "windows-x86");
        assert_eq!(pick(w10, Arch::Arm64, false).unwrap(), "windows-arm64");
        assert_eq!(pick(None, Arch::X64, true).unwrap(), "linux-x64");
        assert_eq!(pick(None, Arch::Arm64, false), Err(Error::NoPackage));
        assert_eq!(pick(Some((6, 1, 7601)), Arch::X64, true), Err(Error::TooOld(W.into())));
        assert_eq!(pick(Some((10, 0, 10240)), Arch::X86, false), Err(Error::TooOld(W.into())));
    }

    #[test]
    fn next_best_when_missing() {
        let m = manifest(&[("windows-x64", W)]);
        let pick = |build, arch, v3| System { windows: Some((10, 0, build)), arch, v3 }.pick(&m).map(|p| p.id.clone());
        assert_eq!(pick(19045, Arch::X64, true).unwrap(), "windows-x64");
        assert_eq!(pick(26100, Arch::Arm64, false).unwrap(), "windows-x64");
        assert_eq!(pick(19045, Arch::Arm64, false), Err(Error::NoPackage));
        assert_eq!(pick(19045, Arch::X86, false), Err(Error::NoPackage));
        let m = manifest(&[("windows-x64", W), ("windows-x86", "6.1.7601")]);
        assert_eq!(System { windows: Some((6, 1, 7601)), arch: Arch::X64, v3: false }.pick(&m).unwrap().id, "windows-x86");
    }

    #[test]
    fn this_machine_makes_sense() {
        let s = System::here();
        assert_eq!(s.windows.is_some(), cfg!(windows));
        assert!(s.windows.is_none_or(|v| v.0 >= 6));
        println!("{s:?}");
    }
}
