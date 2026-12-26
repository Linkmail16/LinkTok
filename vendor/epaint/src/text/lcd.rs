//! LinkTok: letras con los tres colores de cada píxel (ClearType), que triplican la nitidez a lo ancho.
//!
//! La app dice si lo quiere ([`want`]) antes de abrir la ventana, y el pintor lo enciende ([`enable`]) si la gráfica sabe
//! mezclar cada color por su cuenta. En el atlas, un texel de estas letras lleva en R, G y B lo que cubre cada subpíxel y
//! alfa 0: así se distingue de todo lo demás, que lleva su alfa.
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

use ecolor::Color32;

/// En qué orden van los subpíxeles de la pantalla
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Order {
    Rgb = 1,
    Bgr = 2,
}

static WANTED: AtomicU8 = AtomicU8::new(0);
static ACTIVE: AtomicU8 = AtomicU8::new(0);

fn order(v: u8) -> Option<Order> {
    match v {
        1 => Some(Order::Rgb),
        2 => Some(Order::Bgr),
        _ => None,
    }
}
pub fn want(order: Option<Order>) {
    WANTED.store(order.map_or(0, |o| o as u8), Relaxed);
}
pub fn wanted() -> Option<Order> {
    order(WANTED.load(Relaxed))
}
/// Lo llama el pintor, antes de que se dibuje la primera letra
pub fn enable(on: bool) {
    ACTIVE.store(if on { WANTED.load(Relaxed) } else { 0 }, Relaxed);
}
pub fn active() -> Option<Order> {
    order(ACTIVE.load(Relaxed))
}

/// Muestras por píxel
pub(crate) const SAMPLES: usize = 3;
/// Reparte cada muestra entre sus vecinas, para que los bordes no se vean de colores (el de DirectWrite); suma 1
const FILTER: [f32; 5] = [1.0 / 9.0, 2.0 / 9.0, 3.0 / 9.0, 2.0 / 9.0, 1.0 / 9.0];

/// De una fila de muestras (tres por píxel, con un píxel vacío a cada lado) a sus texeles
pub(crate) fn filter_row(samples: &[u8], order: Order) -> impl Iterator<Item = Color32> + '_ {
    let at = |i: isize| usize::try_from(i).ok().and_then(|i| samples.get(i)).map_or(0.0, |v| f32::from(*v));
    let subpixel = move |i: usize| {
        let sum: f32 = FILTER.iter().enumerate().map(|(k, w)| w * at(i as isize + k as isize - 2)).sum();
        (sum + 0.5) as u8
    };
    (0..samples.len() / SAMPLES).map(move |x| {
        let [a, b, c] = [0, 1, 2].map(|k| subpixel(x * SAMPLES + k));
        let (r, g, b) = if order == Order::Rgb { (a, b, c) } else { (c, b, a) };
        Color32::from_rgba_premultiplied(r, g, b, 0)
    })
}

/// ¿Es un texel de estas letras?
pub(crate) fn is_lcd(c: Color32) -> bool {
    c.a() == 0 && c != Color32::TRANSPARENT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reparte_sin_perder_nada() {
        // una raya vertical de un subpíxel, y un bloque lleno
        let mut row = [0u8; 9];
        row[4] = 255;
        let sum = |row: &[u8], o| filter_row(row, o).map(|c| [c.r(), c.g(), c.b()].map(u32::from).iter().sum::<u32>()).sum::<u32>();
        assert!(sum(&row, Order::Rgb).abs_diff(255) <= 2 && sum(&row, Order::Bgr).abs_diff(255) <= 2);
        let mid: Vec<_> = filter_row(&row, Order::Rgb).collect();
        assert!(mid[1].g() > mid[1].r() && mid[1].r() == mid[1].b() && mid.iter().all(|c| c.a() == 0));
        let full: Vec<_> = filter_row(&[255; 15], Order::Rgb).collect();
        assert_eq!((full[2].r(), full[2].g(), full[2].b()), (255, 255, 255));
        assert!(is_lcd(full[2]) && !is_lcd(Color32::TRANSPARENT) && !is_lcd(Color32::WHITE));
    }

    #[test]
    fn el_orden_de_la_pantalla() {
        let mut row = [0u8; 9];
        row[3] = 255;
        let (rgb, bgr): (Vec<_>, Vec<_>) = (filter_row(&row, Order::Rgb).collect(), filter_row(&row, Order::Bgr).collect());
        assert!(rgb[1].r() > rgb[1].b());
        assert_eq!((rgb[1].r(), rgb[1].b()), (bgr[1].b(), bgr[1].r()));
    }
}
