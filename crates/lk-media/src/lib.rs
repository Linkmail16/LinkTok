mod bits;
mod demux;
mod frame;
mod media;
mod meter;
pub mod mp4fix;
mod place;
mod player;
mod shot;
mod source;
mod still;
mod stretch;

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod gl;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod hevc;
#[cfg(windows)]
mod mf;
#[cfg(windows)]
#[path = "win.rs"]
mod os;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod os;
#[cfg(windows)]
mod spare;

pub use media::{Fetch, Media, MediaEvent, Wake};
pub use player::{ErrorKind, Input, MediaStatus, Options, PlaybackState, Player, PlayerError, Stats, Texture};
pub use shot::Shot;
pub use still::Still;

#[doc(hidden)]
pub mod prueba;
