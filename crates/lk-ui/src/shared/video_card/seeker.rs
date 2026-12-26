use crate::clients::Wake;
use crate::player::{Look, Player};
use crossbeam_channel::{Sender, bounded};
use lk_spot::{Budget, Finder, Picture, Spot};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SHORT: usize = 540;
const BUDGET: Duration = Duration::from_millis(13);
const HUNTING: Duration = Duration::from_millis(400);
const SETTLED: Duration = Duration::from_millis(500);
const CALM: Duration = Duration::from_millis(1000);
const STEADY: u32 = 16;
const TIRED: u32 = 75;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Sight {
    pub spot: Option<Spot>,
    pub ever: bool,
}

struct State {
    seen: Vec<Sight>,
    busy: bool,
    pace: Duration,
    looks: u32,
    spent: Duration,
    reading: Duration,
}

pub(super) struct Seeker {
    looks: Sender<Look>,
    state: Arc<Mutex<State>>,
    next: Instant,
}

impl Seeker {
    pub fn new(texts: Vec<String>, wake: Wake) -> Self {
        let (looks, inbox) = bounded::<Look>(1);
        let seen = vec![Sight::default(); texts.len()];
        let state =
            Arc::new(Mutex::new(State { seen, busy: false, pace: HUNTING, looks: 0, spent: Duration::ZERO, reading: Duration::ZERO }));
        let shared = state.clone();
        let run = move || {
            let mut finder = Finder::new(&texts, crate::text::print(&texts));
            let mut same = 0;
            for look in inbox {
                let start = Instant::now();
                let picture = look(SHORT);
                let reading = start.elapsed();
                if let Some((width, height, rgb)) = picture {
                    finder.push(&Picture { width, height, rgb }, Budget::Time(BUDGET));
                }
                let seen: Vec<Sight> = (0..texts.len()).map(|i| Sight { spot: finder.spot(i), ever: finder.ever(i) }).collect();
                let mut st = shared.lock();
                let news = seen != st.seen;
                same = if news { 0 } else { same + 1 };
                st.pace = match finder.settled() {
                    true if same >= STEADY => CALM,
                    true => SETTLED,
                    false if same >= TIRED => CALM,
                    false => HUNTING,
                };
                (st.seen, st.busy) = (seen, false);
                (st.looks, st.spent, st.reading) = (st.looks + 1, st.spent + start.elapsed(), st.reading + reading);
                drop(st);
                if news {
                    wake();
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("textos".into()).spawn(run) {
            log::error!("no se pueden buscar los textos: {e}");
        }
        Self { looks, state, next: Instant::now() }
    }

    pub fn tick(&mut self, player: &Player) {
        let now = Instant::now();
        if now < self.next {
            return;
        }
        let mut st = self.state.lock();
        if !st.busy {
            st.busy = true;
            self.next = now + st.pace;
            drop(st);
            player.look(self.looks.clone());
        }
    }

    pub fn seen(&self) -> Vec<Sight> {
        self.state.lock().seen.clone()
    }

    pub fn report(&self) -> String {
        let st = self.state.lock();
        let mean = |d: Duration| d.as_secs_f32() * 1000.0 / st.looks.max(1) as f32;
        format!("{} cuadros, {:.1} ms ({:.1} de traerlo)", st.looks, mean(st.spent), mean(st.reading))
    }
}
