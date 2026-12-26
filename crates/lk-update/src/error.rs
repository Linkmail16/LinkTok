use std::fmt;
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Offline(String),
    Server(u16),
    NoRelease,
    NoSpace(u64),
    BadSignature,
    Corrupt(String),
    OldRelease(String),
    NoPackage,
    TooOld(String),
    Cancelled,
    Disk(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline(e) => write!(f, "sin conexión: {e}"),
            Self::Server(c) => write!(f, "el servidor respondió {c}"),
            Self::NoRelease => f.write_str("no hay ninguna versión publicada"),
            Self::NoSpace(n) => write!(f, "faltan {} MB libres", n.div_ceil(1 << 20)),
            Self::BadSignature => f.write_str("la firma no es válida"),
            Self::Corrupt(e) => write!(f, "la descarga no es válida: {e}"),
            Self::OldRelease(v) => write!(f, "la release {v} es más vieja"),
            Self::NoPackage => f.write_str("no hay versión para este equipo"),
            Self::TooOld(v) => write!(f, "hace falta Windows {v}"),
            Self::Cancelled => f.write_str("cancelado"),
            Self::Disk(e) => write!(f, "disco: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        let full = if cfg!(windows) { matches!(e.raw_os_error(), Some(112 | 39)) } else { e.raw_os_error() == Some(28) };
        if full { Self::NoSpace(0) } else { Self::Disk(e.to_string()) }
    }
}
