use lk_media::{Input, Media, Options};
use std::time::Duration;

#[test]
#[ignore = "necesita una salida de sonido"]
fn aparece_estando_en_pausa() {
    unsafe {
        std::env::set_var("LK_DEV_NOSAVE", "1");
        std::env::set_var("LK_DEV_AUDIO", "nada");
    }
    let (tx, _) = crossbeam_channel::unbounded();
    let media = Media::new(tx, std::sync::Arc::new(|| {}));
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos/clip.mp4");
    let p = media.player(Input::File(file), Options { loops: true, volume: 0.0, ..Default::default() });
    let sleep = |ms| std::thread::sleep(Duration::from_millis(ms));
    sleep(2800);
    assert!(p.position() > 2000 && p.stats().shown == 0, "{}", p.position());
    p.pause();
    sleep(3200);
    unsafe { std::env::remove_var("LK_DEV_AUDIO") };
    let before = p.position();
    p.play();
    sleep(700);
    let went = p.position() - before;
    assert!((300..1000).contains(&went), "avanzó {went} ms");
}
