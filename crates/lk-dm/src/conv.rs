use crate::message::{Message, clean_name};
use crate::pb::Fields;
use lk_model::User;
use std::collections::HashMap;
use std::path::PathBuf;

pub(crate) const INBOX_PRIVATE: i32 = 0;
pub(crate) const INBOX_GROUPS: i32 = 1;
pub(crate) const INBOX_REQUESTS: i32 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Owner,
    Admin,
    #[default]
    Member,
}

impl Role {
    fn from_code(n: i32) -> Self {
        match n {
            1 => Role::Owner,
            2 => Role::Admin,
            _ => Role::Member,
        }
    }

    pub(crate) fn code(self) -> u64 {
        match self {
            Role::Owner => 1,
            Role::Admin => 2,
            Role::Member => 0,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Member => "member",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    pub id: String,
    pub is_group: bool,
    pub name: String,
    pub username: String,
    pub avatar: String,
    pub peer_uid: String,
    pub members: i32,
    pub unread: i32,
    pub muted: bool,
    pub last_time: i64,
    pub last_text: String,
    pub pinned: bool,
    pub starred: bool,
    pub streak: i32,
    pub streak_level: i32,
    pub streak_warn: bool,
    pub streak_lit_until: i64,
    pub streak_deadline: i64,
    pub request: bool,
    pub peer_read: i64,
    pub peer_seen: i64,
    pub description: String,
    pub join_approval: bool,
    pub member_limit: i32,
    pub my_role: Option<Role>,
    pub typing: bool,
    pub has_background: bool,
    pub background: Option<PathBuf>,
    pub blocked: bool,
    pub last_mine: bool,
    pub last_seen: bool,
    pub read_known: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub user: User,
    pub me: bool,
    pub group_nick: String,
    pub role: Role,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JoinRequest {
    pub id: String,
    pub user: User,
    pub invited_by: String,
    pub invited_by_name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypingUser {
    pub uid: String,
    pub name: String,
    pub avatar: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupInvite {
    pub conv_id: String,
    pub invite_id: String,
    pub name: String,
    pub avatar: String,
    pub members: i32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Profile {
    pub user: User,
    pub blocked: bool,
}

impl Profile {
    pub fn name(&self) -> &str {
        if self.user.nickname.is_empty() { &self.user.username } else { &self.user.nickname }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Conv {
    pub id: String,
    pub short_id: u64,
    pub kind: i32,
    pub inbox: i32,
    pub name: String,
    pub avatar: String,
    pub peer_uid: String,
    pub members: i32,
    pub member_uids: Vec<String>,
    pub roles: HashMap<String, i32>,
    pub nicks: HashMap<String, String>,
    pub badge: i64,
    pub read_badge: i64,
    pub last_index: i64,
    pub last_time: i64,
    pub last: Option<Message>,
    pub muted: bool,
    pub pinned: i64,
    pub starred: bool,
    pub request: bool,
    pub peer_read: i64,
    pub read_fetched: bool,
    pub bg_uri: String,
    pub bg_by: String,
    pub description: String,
    pub join_approval: bool,
    pub member_limit: i32,
    pub peer_seen: i64,
}

impl Conv {
    pub fn unread(&self) -> i32 {
        (self.badge - self.read_badge).max(0) as i32
    }

    pub fn role(&self, uid: &str) -> Role {
        Role::from_code(self.roles.get(uid).copied().unwrap_or(0))
    }

    pub fn left(&self, own: &str) -> bool {
        let n = self.member_uids.len();
        self.kind != 1 && n > 0 && n as i32 >= self.members && !self.member_uids.iter().any(|u| u == own)
    }

    pub fn apply(&mut self, cf: &Fields, inbox: i32, own: &str) {
        self.id = cf.str(1);
        self.short_id = cf.varint(2);
        self.kind = cf.varint_or(3, 1) as i32;
        self.inbox = inbox;
        self.members = cf.varint(7) as i32;
        let list = cf.sub(6);
        if self.kind != 1 && list.all(1).next().is_some() {
            self.member_uids.clear();
            self.roles.clear();
            self.nicks.clear();
            for p in list.all(1).map(Fields::parse).filter(|p| p.varint(1) != 0) {
                let uid = p.varint(1).to_string();
                self.roles.insert(uid.clone(), p.varint(3) as i32);
                let nick = clean_name(&p.str(4));
                if !nick.is_empty() {
                    self.nicks.insert(uid.clone(), nick);
                }
                self.member_uids.push(uid);
            }
        }
        self.badge = cf.int(11);
        let core = cf.sub(50);
        self.name = clean_name(&core.str(5));
        self.avatar = Some(core.str(7)).filter(|u| crate::message::is_web(u)).unwrap_or_default();
        self.description = core.str(6);
        self.join_approval = core.ext(11, "a:audit_switch") == "1";
        self.member_limit = core.ext(11, "a:s_group_member_limit").parse().unwrap_or(0);
        let bg = background_of(&core);
        self.bg_uri = bg.sub(2).str(2);
        self.bg_by = if self.bg_uri.is_empty() { String::new() } else { bg.varint(3).to_string() };
        let set = cf.sub(51);
        self.read_badge = set.int(17);
        self.muted = set.varint(6) == 1 || set.ext(9, "a:mute_notification") == "1";
        self.pinned = set.int(7);
        self.starred = is_starred(&set);
        self.request = inbox == INBOX_REQUESTS || core.varint(8) == 3 || set.varint(8) == 3;
        if self.kind == 1 {
            let parts: Vec<&str> = self.id.split(':').collect();
            if let [_, _, a, b] = parts[..] {
                self.peer_uid = if a == own { b } else { a }.to_owned();
            }
        }
    }

    pub fn apply_last(&mut self, m: &Message) {
        self.last_index = self.last_index.max(m.index);
        self.last_time = self.last_time.max(m.time);
        self.last = Some(m.clone());
    }
}

pub(crate) fn background_of<'a>(core: &Fields<'a>) -> Fields<'a> {
    core.sub(21).all(1).map(Fields::parse).find(|f| f.varint(1) == 3).map(|f| f.at(&[2, 1, 3])).unwrap_or_default()
}

pub(crate) fn is_starred(set: &Fields) -> bool {
    set.all(19).any(|t| t == b"_starred_")
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Streak {
    time: i64,
    pub days: i32,
    pub level: i32,
    pub warn: bool,
    pub lit_until: i64,
    pub deadline: i64,
}

pub(crate) fn apply_status(streaks: &mut HashMap<String, Streak>, f: &Fields) -> bool {
    let cmd = match f.varint(6) {
        100001 => f.at(&[20, 200]),
        50000 => {
            let st = f.sub(20);
            if st.varint(1) != 2000 {
                return true;
            }
            st.at(&[3, 1, 200])
        }
        _ => return false,
    };
    let sv = cmd.sub(2);
    let id = if sv.bytes(101).is_empty() { f.str(1) } else { sv.str(101) };
    let (s, time) = (streaks.entry(id).or_default(), f.int(10));
    if time >= s.time {
        let days = sv.varint(3) as i32;
        *s = Streak {
            time,
            days,
            level: if days > 0 { sv.varint(7) as i32 } else { 0 },
            warn: cmd.varint(1) == 4 && days > 0,
            lit_until: sv.int(11).wrapping_mul(1000),
            deadline: sv.int(12).wrapping_mul(1000),
        };
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ya_no_estoy_en_el_grupo() {
        let group = |uids: &[&str], members| Conv {
            kind: 2,
            members,
            member_uids: uids.iter().map(|u| u.to_string()).collect(),
            ..Default::default()
        };
        assert!(group(&["2", "3"], 2).left("1"));
        assert!(!group(&["1", "2"], 2).left("1"));
        assert!(!group(&[], 0).left("1") && !group(&["2", "3"], 40).left("1"));
        assert!(!Conv { kind: 1, ..group(&["2"], 1) }.left("1"));
    }
}
