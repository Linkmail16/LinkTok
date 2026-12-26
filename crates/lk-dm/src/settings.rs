use serde_json::Value;

pub(crate) struct Settings(lk_data::Settings);

impl Settings {
    pub fn new(shared: bool) -> Self {
        Self(if shared { lk_data::settings().clone() } else { lk_data::Settings::memory(Default::default()) })
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        match self.0.get(key) {
            Some(Value::Array(l)) => l.iter().filter_map(|v| Some(v.as_str()?.to_owned())).collect(),
            _ => Vec::new(),
        }
    }

    pub fn get(&self, key: &str) -> String {
        self.0.get(key).and_then(|v| Some(v.as_str()?.to_owned())).unwrap_or_default()
    }

    pub fn set(&self, key: &str, value: &str) {
        self.0.set(key, value);
    }

    pub fn set_list(&self, key: &str, list: &[String]) {
        self.0.set(key, list.to_vec());
    }
}
