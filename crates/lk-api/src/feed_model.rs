use lk_model::Item;

#[derive(Clone, Debug)]
pub struct FeedModel {
    pub videos: Vec<Item>,
    pub next_cursor: String,
    pub loading: bool,
    pub has_more: bool,
}

impl Default for FeedModel {
    fn default() -> Self {
        Self { videos: Vec::new(), next_cursor: String::new(), loading: false, has_more: true }
    }
}

impl FeedModel {
    pub fn append_videos(&mut self, videos: Vec<Item>, next_cursor: &str, has_more: bool) {
        self.videos.extend(videos);
        self.next_cursor = next_cursor.into();
        self.has_more = has_more;
        self.loading = false;
    }

    pub fn prepend_videos(&mut self, videos: Vec<Item>) {
        self.videos.splice(0..0, videos);
    }

    pub fn clear(&mut self) {
        self.videos.clear();
        self.next_cursor.clear();
    }

    fn find(&mut self, id: &str) -> Option<&mut Item> {
        self.videos.iter_mut().find(|v| v.id == id)
    }

    pub fn set_liked(&mut self, id: &str, liked: bool) {
        if let Some(v) = self.find(id) {
            v.liked = liked;
        }
    }

    pub fn set_saved(&mut self, id: &str, saved: bool) {
        if let Some(v) = self.find(id) {
            v.saved = saved;
        }
    }

    pub fn set_reposted(&mut self, id: &str, me: &str, reposted: bool) {
        if let Some(v) = self.find(id) {
            v.reposters.retain(|u| u != me);
            if reposted {
                v.reposters.insert(0, me.into());
            }
        }
    }

    pub fn update_video(&mut self, id: &str, item: Item) {
        if let Some(v) = self.find(id) {
            *v = item;
        }
    }

    pub fn remove_lives(&mut self) {
        self.videos.retain(|v| v.video.kind != lk_model::VideoKind::Live);
    }

    pub fn remove_video(&mut self, id: &str) {
        if let Some(i) = self.videos.iter().position(|v| v.id == id) {
            self.videos.remove(i);
        }
    }
}
