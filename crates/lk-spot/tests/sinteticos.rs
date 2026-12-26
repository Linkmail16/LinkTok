use lk_spot::{Budget, Face, Finder, Picture, Spot, Style, draw};
use std::sync::Arc;

const W: usize = 360;
const H: usize = 640;

fn face(bytes: &'static [u8]) -> Face {
    Face { data: Arc::new(bytes), index: 0 }
}

fn bold() -> Vec<Face> {
    vec![face(include_bytes!("../../../assets/fonts/TikTokSans16pt-Bold.ttf"))]
}

fn styles() -> Vec<Style> {
    vec![vec![face(include_bytes!("../../../assets/fonts/TikTokSans16pt-SemiBold.ttf"))]]
}

fn noise(x: f32, y: f32, cell: f32, seed: u32) -> f32 {
    let (x, y) = (x / cell, y / cell);
    let (i, j) = (x.floor(), y.floor());
    let at = |a: f32, b: f32| {
        let mut h =
            (a as i32 as u32).wrapping_mul(0x9E37_79B1) ^ (b as i32 as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        ((h ^ (h >> 15)) & 0xffff) as f32 / 65535.0
    };
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (smooth(x - i), smooth(y - j));
    let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
    mix(mix(at(i, j), at(i + 1.0, j), u), mix(at(i, j + 1.0), at(i + 1.0, j + 1.0), u), v)
}

fn scene(shift: f32, strong: f32) -> Picture {
    let mut rgb = Vec::with_capacity(W * H * 3);
    for y in 0..H {
        for x in 0..W {
            let (x, y) = (x as f32 + shift, y as f32 + shift * 0.6);
            for c in 0..3 {
                let v = 0.6 * noise(x, y, 40.0, c) + 0.4 * noise(x, y, 7.0, 10 + c);
                rgb.push((110.0 + (v - 0.5) * strong) as u8);
            }
        }
    }
    Picture { width: W, height: H, rgb }
}

fn fill(p: &mut Picture, x0: usize, y0: usize, x1: usize, y1: usize, color: [u8; 3]) {
    for y in y0..y1 {
        for x in x0..x1 {
            p.rgb[(y * p.width + x) * 3..][..3].copy_from_slice(&color);
        }
    }
}

fn write(p: &mut Picture, lines: &[&str], px: f32, top: f32, color: [u8; 3], border: Option<[u8; 3]>) -> [f32; 4] {
    let mut widest = 0.0f32;
    for (i, l) in lines.iter().enumerate() {
        let mut dry = Picture { width: W, height: 4, rgb: vec![0; W * 12] };
        let width = draw(&mut dry, &bold(), l, px, (0.0, -100.0), [0; 3], None);
        draw(p, &bold(), l, px, ((W as f32 - width) / 2.0, top + px * (0.95 + 1.25 * i as f32)), color, border);
        widest = widest.max(width);
    }
    let left = (W as f32 - widest) / 2.0;
    let down = top + px * (1.23 + 1.25 * (lines.len() - 1) as f32);
    [left / W as f32, top / H as f32, (left + widest) / W as f32, down / H as f32]
}

fn near(s: Option<Spot>, want: [f32; 4]) -> bool {
    s.is_some_and(|s| s.area.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.035))
}

fn finder(texts: &[&str]) -> Finder {
    Finder::new(&texts.iter().map(|t| t.to_string()).collect::<Vec<_>>(), styles())
}

fn watch(f: &mut Finder, n: usize, frame: impl Fn(usize) -> Picture) {
    for i in 0..n {
        f.push(&frame(i), Budget::Turns(40));
    }
}

#[test]
fn sobre_un_fondo_que_se_mueve() {
    let text = "Cuando llegas tarde a la fiesta de tu mejor amiga";
    let lines = ["Cuando llegas tarde a la", "fiesta de tu mejor", "amiga"];
    let draw = |i: usize| {
        let mut p = scene(i as f32 * 9.0, 190.0);
        let area = write(&mut p, &lines, 24.0, 90.0, [255; 3], Some([0; 3]));
        (p, area)
    };
    let mut f = finder(&[text]);
    watch(&mut f, 4, |i| draw(i).0);
    assert!(near(f.spot(0), draw(0).1), "{:?} {:?}", f.spot(0), draw(0).1);
    assert_eq!(f.spot(0).map(|s| s.lines), Some(3));
}

#[test]
fn rojo_sobre_un_verde_igual_de_claro_y_sin_borde() {
    let (red, green) = ([200, 60, 60], [40, 131, 40]);
    let gray = |c: [i32; 3]| (299 * c[0] + 587 * c[1] + 114 * c[2]) / 1000;
    assert!((gray([200, 60, 60]) - gray([40, 131, 40])).abs() <= 8);
    let mut p = Picture { width: W, height: H, rgb: green.repeat(W * H) };
    let area = write(&mut p, &["Solo por hoy", "todo a mitad"], 30.0, 300.0, red, None);
    let mut f = finder(&["Solo por hoy\ntodo a mitad"]);
    watch(&mut f, 2, |_| p.clone());
    assert!(near(f.spot(0), area), "{:?} {area:?}", f.spot(0));
}

#[test]
fn con_caja_y_letra_negra() {
    let frame = |i: usize| {
        let mut p = scene(i as f32 * 13.0, 220.0);
        fill(&mut p, 60, 400, 300, 440, [255; 3]);
        let area = write(&mut p, &["Receta de la abuela"], 22.0, 406.0, [20; 3], None);
        (p, area)
    };
    let mut f = finder(&["Receta de la abuela 🍲"]);
    watch(&mut f, 3, |i| frame(i).0);
    let (got, want) = (f.spot(0), frame(0).1);
    assert!(got.is_some_and(|s| (s.area[0] - want[0]).abs() < 0.03 && (s.area[1] - want[1]).abs() < 0.02), "{got:?} {want:?}");
}

#[test]
fn camara_fija() {
    let mut p = scene(5.0, 200.0);
    let area = write(&mut p, &["Mi hermano haciéndome", "vivir esta canción"], 25.0, 200.0, [255, 230, 90], None);
    let mut f = finder(&["Mi hermano haciéndome vivir esta canción"]);
    watch(&mut f, 3, |_| p.clone());
    assert!(near(f.spot(0), area), "{:?} {area:?}", f.spot(0));
}

#[test]
fn un_letrero_de_la_escena_no_es_el_texto() {
    let frame = |i: usize| {
        let mut p = scene(i as f32 * 4.0, 120.0);
        fill(&mut p, 30, 120, 330, 180, [250, 240, 60]);
        write(&mut p, &["TEATRO CENTRAL"], 32.0, 126.0, [20; 3], None);
        p
    };
    let mut f = finder(&["Mi primera función de magia"]);
    watch(&mut f, 5, frame);
    assert_eq!(f.spot(0), None);

    let both = |i: usize| {
        let mut p = frame(i);
        let area = write(&mut p, &["Mi primera", "función de magia"], 24.0, 480.0, [255; 3], Some([0; 3]));
        (p, area)
    };
    let mut f = finder(&["Mi primera función de magia"]);
    watch(&mut f, 4, |i| both(i).0);
    assert!(near(f.spot(0), both(0).1), "{:?}", f.spot(0));
}

#[test]
fn dos_textos_que_empiezan_igual() {
    let mut p = scene(0.0, 60.0);
    let area = write(&mut p, &["Lo que quería mi mujer"], 26.0, 300.0, [255; 3], Some([0; 3]));
    let mut f = finder(&["Lo que quería mi mujer", "Lo que tiene"]);
    watch(&mut f, 5, |_| p.clone());
    assert!(near(f.spot(0), area), "{:?}", f.spot(0));
    assert_eq!(f.spot(1), None);
}

#[test]
fn aparece_se_va_y_cambia_de_sitio() {
    let frame = |i: usize, top: Option<f32>| {
        let mut p = scene(i as f32 * 6.0, 150.0);
        let area = top.map(|y| write(&mut p, &["Primer día de clases"], 26.0, y, [255; 3], Some([0; 3])));
        (p, area)
    };
    let mut f = finder(&["Primer día de clases"]);
    watch(&mut f, 3, |i| frame(i, None).0);
    assert_eq!(f.spot(0), None);
    watch(&mut f, 4, |i| frame(i, Some(120.0)).0);
    assert!(near(f.spot(0), frame(0, Some(120.0)).1.unwrap()), "{:?}", f.spot(0));
    assert!(f.settled());
    watch(&mut f, 1, |i| frame(i, None).0);
    assert_eq!(f.spot(0), None);
    watch(&mut f, 8, |i| frame(i, Some(420.0)).0);
    assert!(near(f.spot(0), frame(0, Some(420.0)).1.unwrap()), "{:?}", f.spot(0));
}

#[test]
fn sin_letras_no_hay_nada_que_buscar() {
    let mut f = finder(&["🎄🎄🎄", "!!", ""]);
    watch(&mut f, 2, |_| scene(0.0, 100.0));
    assert!(f.settled() && (0..3).all(|i| f.spot(i).is_none()));
    let mut f = finder(&["Hola a todos"]);
    f.push(&Picture::default(), Budget::Turns(9));
    f.push(&Picture { width: 9, height: 5, rgb: vec![0; 135] }, Budget::Turns(9));
    assert_eq!(f.spot(0), None);
}
