use crate::core::Bus;
use crate::event::Event;
use lk_net::Progress;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

pub fn url_key(url: &str) -> &str {
    url.split('?').next().unwrap_or_default()
}

#[derive(Clone)]
pub struct Transfers(Arc<(Mutex<HashMap<String, i32>>, Bus)>);

impl Transfers {
    pub(crate) fn new(bus: Bus) -> Self {
        Self(Arc::new((Mutex::default(), bus)))
    }

    pub fn value(&self, key: &str) -> i32 {
        self.0.0.lock().get(key).copied().unwrap_or(-1)
    }

    pub(crate) fn reporter(&self, key: &str) -> Option<Progress> {
        if key.is_empty() {
            return None;
        }
        let (me, key) = (self.clone(), key.to_owned());
        Some(Arc::new(move |done, total| {
            if let Some(percent) = (done * 100).checked_div(total) {
                me.set(&key, (percent as i32).min(99));
            }
        }))
    }

    pub(crate) fn finish(&self, key: &str) {
        if !key.is_empty() {
            self.set(key, -1);
        }
    }

    fn set(&self, key: &str, percent: i32) {
        {
            let mut m = self.0.0.lock();
            if m.get(key).copied().unwrap_or(-1) == percent {
                return;
            }
            if percent < 0 {
                m.remove(key);
            } else {
                m.insert(key.to_owned(), percent);
            }
        }
        self.0.1.emit(Event::Progress { key: key.to_owned(), percent });
    }
}
