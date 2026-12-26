use lk_media::mp4fix::{self, Head};

#[test]
fn tiempos_estirados() {
    let mut head = include_bytes!("datos/60fps.moov").to_vec();
    assert_eq!(mp4fix::head_size(&head), Head::Size(head.len()));
    assert_eq!(mp4fix::head_size(&head[..5000]), Head::Partial);
    assert_eq!(mp4fix::head_size(b"\0\0\0\x08mdat"), Head::Elsewhere);
    assert!(mp4fix::fix(&mut head));
    assert!(head == include_bytes!("datos/60fps_corregido.moov"));
    assert!(!mp4fix::fix(&mut head));
}

#[test]
#[ignore]
fn tiempos_de_todos_los_videos() {
    let videos = std::path::PathBuf::from(std::env::var_os("LK_VIDEOS").expect("falta LK_VIDEOS"));
    let mut n = 0;
    for entry in std::fs::read_dir(videos.join("head")).unwrap().flatten() {
        let want = std::fs::read(entry.path()).unwrap();
        let name = entry.file_name().into_string().unwrap();
        let video = std::fs::read(videos.join(name.trim_end_matches(".head"))).unwrap();
        let Head::Size(size) = mp4fix::head_size(&video) else { panic!("{name}") };
        let mut head = video[..size].to_vec();
        mp4fix::fix(&mut head);
        assert!(head == want, "{name}");
        n += 1;
    }
    assert!(n > 20);
}
