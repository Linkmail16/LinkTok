use std::time::Instant;

const ENOUGH: u64 = 400 * 1024;

pub(crate) struct Meter {
    pub kbps: f64,
    loading: u32,
    window_bytes: u64,
    ramp: bool,
    window: Instant,
    pub measured: bool,
}

impl Meter {
    pub fn new(kbps: f64) -> Self {
        Self { kbps: kbps.clamp(300.0, 500_000.0), loading: 0, window_bytes: 0, ramp: false, window: Instant::now(), measured: false }
    }

    pub fn start(&mut self, now: Instant) {
        if self.loading == 0 {
            self.window_bytes = 0;
            self.window = now;
            self.ramp = true;
        }
        self.loading += 1;
    }

    pub fn stop(&mut self, now: Instant) {
        if self.loading == 0 {
            return;
        }
        if self.loading == 1 && self.window_bytes >= ENOUGH {
            self.sample(now);
        }
        self.loading -= 1;
    }

    pub fn add(&mut self, bytes: usize, now: Instant) {
        self.window_bytes += bytes as u64;
        if self.elapsed(now) >= 1000 {
            self.sample(now);
        }
    }

    fn elapsed(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.window).as_millis() as u64
    }

    fn sample(&mut self, now: Instant) {
        let ms = self.elapsed(now);
        if ms >= 1000 || (ms >= 60 && self.window_bytes >= ENOUGH) {
            self.measured = true;
            let speed = (self.window_bytes as f64 * 8.0 / ms as f64).clamp(50.0, 500_000.0);
            if !self.ramp || speed > self.kbps {
                self.kbps = if speed < self.kbps { self.kbps * 0.4 + speed * 0.6 } else { self.kbps * 0.6 + speed * 0.4 };
            }
            log::debug!("red {speed:.0} kbps, media {:.0}", self.kbps);
        }
        self.ramp = false;
        self.window_bytes = 0;
        self.window = now;
    }

    pub fn note_slow(&mut self) {
        self.kbps = (self.kbps * 0.5).max(200.0);
        self.measured = true;
    }
}

const KEY: &str = "playback/speedKbps";

pub(crate) fn load_speed() -> f64 {
    lk_data::settings().get(KEY).and_then(|v| v.as_f64()).unwrap_or(8000.0)
}

pub(crate) fn save_speed(kbps: f64) {
    if std::env::var_os("LK_DEV_NOSAVE").is_none() {
        lk_data::settings().set(KEY, kbps.round() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn velocidad() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut m = Meter::new(8000.0);
        m.start(at(0));
        m.add(500_000, at(1000));
        assert_eq!(m.kbps, 8000.0);
        m.add(500_000, at(2000));
        assert_eq!(m.kbps, 8000.0 * 0.4 + 4000.0 * 0.6);
        m.add(2_000_000, at(3000));
        assert_eq!(m.kbps, 5600.0 * 0.6 + 16000.0 * 0.4);
        let before = m.kbps;
        m.add(1000, at(3100));
        m.stop(at(3200));
        assert_eq!(m.kbps, before);
        m.start(at(5000));
        m.add(1_000_000, at(5100));
        m.stop(at(5100));
        assert_eq!(m.kbps, before * 0.6 + 80000.0 * 0.4);
        m.kbps = 300.0;
        m.note_slow();
        assert_eq!(m.kbps, 200.0);
        assert_eq!(Meter::new(1.0).kbps, 300.0);
    }
}
