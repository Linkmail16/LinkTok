use lk_net::{Account, FileAccount, rt};
use std::sync::Arc;

fn video() -> String {
    std::env::var("LK_VIDEO").expect("LK_VIDEO=<id de un video público>")
}

fn account() -> Arc<dyn Account> {
    FileAccount::of_this_pc().expect("no hay sesión: entra en la app o usa LK_SESION=<archivo>")
}

#[test]
#[ignore = "usa la red y la cuenta"]
fn lecturas_firmadas() {
    let (account, id) = (account(), video());
    assert!(account.has_session() && !account.me().uid.is_empty());
    rt().block_on(async {
        let extra = [("coverFormat", "2".into()), ("itemId", id.clone()), ("video_encoding", "mp4".into())];
        let o = account.signed_json("GET", "/api/item/detail/", &extra, "https://www.tiktok.com/").await.unwrap();
        println!("detail: statusCode={}", o["statusCode"]);
        assert_eq!(o["itemInfo"]["itemStruct"]["id"], id.as_str());
        let states = account.check_items(std::slice::from_ref(&id)).await.unwrap();
        println!("availability: {states:?}");
        assert!(states.contains_key(&id));

        let video = &o["itemInfo"]["itemStruct"]["video"];
        let urls = video["bitrateInfo"][0]["PlayAddr"]["UrlList"].as_array().unwrap().iter();
        let play = urls.filter_map(|u| u.as_str()).find(|u| u.contains("//www.tiktok.com/")).unwrap();
        for (url, range, status) in [(video["cover"].as_str().unwrap(), "", 200), (play, "bytes=0-65535", 206)] {
            let headers = [("Range".to_string(), range.to_string())];
            let headers = if range.is_empty() { &[][..] } else { &headers[..] };
            let mut d = lk_net::download(url, headers, &account.cookie_header()).await.unwrap();
            let mut total = 0;
            while let Some(part) = d.chunks.recv().await {
                total += part.unwrap().len();
            }
            println!("descarga: HTTP {} {total} bytes", d.status);
            assert_eq!(d.status, status);
            assert!(range.is_empty() && total > 1000 || total == 65536);
        }
    });
}
