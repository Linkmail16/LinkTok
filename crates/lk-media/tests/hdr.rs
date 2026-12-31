use lk_media::{Input, Media, prueba};

const CLIP: &str = "tests/datos/clip_hdr.mp4";

#[test]
fn hdr_de_10_bits() {
    let mut frames = 0;
    let done = prueba::video(CLIP, true, |_, w, h, img| {
        assert_eq!((w, h, img.len()), (320, 568, 320 * 568 * 3 / 2));
        frames += 1;
    });
    if let Err(e) = done {
        assert!(cfg!(windows) && frames == 0 && e.contains("H.265"), "{e}");
        eprintln!("aquí no se puede probar: {e}");
        return;
    }
    assert_eq!(frames, 30);
    let (tx, _rx) = crossbeam_channel::unbounded();
    let still = Media::new(tx, std::sync::Arc::new(|| {})).first_frame(&Input::File(CLIP.into()), 0).unwrap();
    assert_eq!((still.width, still.height), (320, 568));
    let at = |x: usize| &still.rgba[(48 * 320 + x) * 4..][..3];
    assert!(at(48).iter().all(|v| *v >= 253), "blanco: {:?}", at(48));
    assert!(at(144).iter().all(|v| (185..=195).contains(v)), "gris: {:?}", at(144));
}
