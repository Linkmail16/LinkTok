use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seat {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub muted: bool,
    pub talk: bool,
    pub host: bool,
    pub room: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GuestInfo {
    Seats { layout: String, seats: Vec<Seat> },
    Talk(HashMap<String, i32>),
    End,
}

fn yes(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| v.as_f64().is_some_and(|n| n != 0.0))
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

pub fn guest_info(data: &[u8]) -> Option<GuestInfo> {
    let end = data.iter().rposition(|b| *b == b'}')? + 1;
    let o: Value = serde_json::from_slice(&data[..end]).ok()?;
    if let Some(infos) = o.get("infos") {
        let talking = infos.as_array().into_iter().flatten().filter(|i| i["talk"].as_i64() == Some(1));
        return Some(GuestInfo::Talk(talking.map(|i| (text(&i["uid"]), i["volume"].as_i64().unwrap_or(0) as i32)).collect()));
    }
    if yes(&o["ttls_live_scene"]) {
        return Some(GuestInfo::End);
    }
    let app = o.get("app_data")?;
    let app = match app.as_str() {
        Some(s) => serde_json::from_str(s).unwrap_or_default(),
        None => app.clone(),
    };
    let (channel, host) = (text(&app["channel_id"]), text(&app["anchor_link_mic_id"]));
    let seat = |g: &Value| {
        let (id, room) = (text(&g["uid_str"]), text(&g["cid"]));
        let n = |k: &str| g[k].as_f64().unwrap_or(0.0) as f32;
        Seat {
            x: n("x"),
            y: n("y"),
            w: n("w"),
            h: n("h"),
            muted: yes(&g["mute_a"]),
            talk: yes(&g["talk"]),
            host: id == host,
            room: if room.is_empty() { channel.clone() } else { room },
            id,
        }
    };
    let seats = app["grids"].as_array().into_iter().flatten().map(seat).filter(|s| !s.id.is_empty()).collect();
    Some(GuestInfo::Seats { layout: text(&app["DSLData"]["layoutId"]), seats })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sitios_y_voces() {
        let app = json!({
            "channel_id": "77", "anchor_link_mic_id": "1_0", "DSLData": { "layoutId": "3001" },
            "grids": [
                { "uid_str": "1_0", "x": 0.0, "y": 0.25, "w": 0.5, "h": 0.5, "mute_a": 1, "talk": true },
                { "uid_str": "2_9", "x": 0.5, "y": 0.25, "w": 0.5, "h": 0.5, "mute_a": false, "talk": 0, "cid": "88" },
                { "uid_str": "", "w": 1.0 },
            ],
        });
        for (app, tail) in [(app.clone(), "\0\0"), (json!(app.to_string()), "")] {
            let Some(GuestInfo::Seats { layout, seats }) = guest_info(format!("{}{tail}", json!({ "app_data": app })).as_bytes()) else {
                panic!()
            };
            assert_eq!((layout.as_str(), seats.len()), ("3001", 2));
            assert_eq!(
                seats[0],
                Seat { id: "1_0".into(), x: 0.0, y: 0.25, w: 0.5, h: 0.5, muted: true, talk: true, host: true, room: "77".into() }
            );
            assert_eq!((seats[1].host, seats[1].muted, seats[1].talk, seats[1].room.as_str()), (false, false, false, "88"));
        }
        let talk = json!({ "infos": [{ "uid": "1_0", "talk": 1, "volume": 60 }, { "uid": "2_9", "talk": 0, "volume": 3 }] });
        assert_eq!(guest_info(talk.to_string().as_bytes()), Some(GuestInfo::Talk([("1_0".to_owned(), 60)].into())));
        assert_eq!(guest_info(br#"{"ttls_live_scene":1}"#), Some(GuestInfo::End));
        assert_eq!(guest_info(br#"{"ts":123}"#), None);
        assert_eq!(guest_info(b"nada"), None);
    }
}
