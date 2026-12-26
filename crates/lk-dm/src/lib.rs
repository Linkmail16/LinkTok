mod clipboard;
mod conv;
mod core;
#[doc(hidden)]
pub mod crypto;
mod event;
mod groups;
mod history;
mod json;
mod media;
mod message;
#[doc(hidden)]
pub mod pb;
mod send;
mod settings;
mod socket;
mod stickers;
#[doc(hidden)]
pub mod store;
mod transfers;
mod upload;
mod util;
mod wire;

pub use clipboard::Attachment;
pub use conv::{Conversation, GroupInvite, JoinRequest, Member, Role, TypingUser};
pub use core::Dm;
pub use event::Event;
pub use message::{Call, Extra, Kind, Media, Mention, Message, Quote, Reaction, Whisper, parse as parse_message};
pub use send::{MentionTarget, SendOptions};
pub use stickers::{BubbleStyle, Sticker, StickerItem, StickerSet, bubble_styles, sticker_from_card};
pub use transfers::{Transfers, url_key};
pub use util::Dirs;

#[doc(hidden)]
pub trait Net: Send + Sync {
    fn send(&self, r: lk_net::Request) -> lk_net::BoxFuture<'static, lk_net::Result<lk_net::Response>>;
    fn read(&self, r: lk_net::Request) -> lk_net::BoxFuture<'static, lk_net::Result<lk_net::Response>> {
        self.send(r)
    }

    #[allow(clippy::type_complexity)]
    fn ws(
        &self,
        url: String,
        headers: Vec<(String, String)>,
        cookie: String,
    ) -> lk_net::BoxFuture<'static, lk_net::Result<(lk_net::WsSender, lk_net::WsReceiver)>>;
}

pub(crate) struct RealNet;
impl Net for RealNet {
    fn send(&self, r: lk_net::Request) -> lk_net::BoxFuture<'static, lk_net::Result<lk_net::Response>> {
        Box::pin(lk_net::send(r))
    }

    fn read(&self, r: lk_net::Request) -> lk_net::BoxFuture<'static, lk_net::Result<lk_net::Response>> {
        Box::pin(lk_net::send_read(r))
    }

    fn ws(
        &self,
        url: String,
        headers: Vec<(String, String)>,
        cookie: String,
    ) -> lk_net::BoxFuture<'static, lk_net::Result<(lk_net::WsSender, lk_net::WsReceiver)>> {
        Box::pin(async move { lk_net::ws_connect(&url, &headers, &cookie).await })
    }
}
