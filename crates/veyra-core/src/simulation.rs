//! Deterministic simulator. No interface, socket or system configuration is touched.
use std::collections::VecDeque;

pub const WINDOW: usize = 60;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    Connecting(u8),
    Online,
    Retrying(u8),
    Failed,
}

#[derive(Default, Debug)]
pub struct Demo {
    pub state: State,
    pub seconds: u64,
    pub retries: u32,
    pub history: VecDeque<[f32; 2]>,
    pub megabytes: [f64; 2],
    pub fail_next: bool,
}

impl Demo {
    pub fn power(&mut self) {
        use State::*;
        self.state = match self.state {
            Off | Failed => Connecting(2),
            Connecting(_) | Online | Retrying(_) => Off,
        };
    }

    pub fn interrupt(&mut self, auto_retry: bool) {
        if self.state == State::Online {
            self.state = if auto_retry {
                State::Retrying(5)
            } else {
                State::Failed
            };
        }
    }

    pub fn speed(&self) -> [f32; 2] {
        if self.state == State::Online {
            self.history.back().copied().unwrap_or_default()
        } else {
            [0.; 2]
        }
    }

    /// Advance exactly one simulated second. A retry preserves the session.
    pub fn tick(&mut self) {
        use State::*;
        match self.state {
            Connecting(n) if n > 1 => self.state = Connecting(n - 1),
            Retrying(n) if n > 1 => self.state = Retrying(n - 1),
            Connecting(_) | Retrying(_) if std::mem::take(&mut self.fail_next) => {
                self.state = Failed
            }
            Connecting(_) => {
                *self = Self {
                    state: Online,
                    ..Self::default()
                }
            }
            Retrying(_) => {
                self.retries += 1;
                self.state = Online;
            }
            Online => {
                self.seconds += 1;
                let t = self.seconds as f32;
                let sample = [
                    26. + 9. * (t * 0.39).sin() + 6. * (t * 1.73).sin(),
                    5. + 2. * (t * 0.63).cos() + 1.5 * (t * 2.1).sin(),
                ];
                for (total, rate) in self.megabytes.iter_mut().zip(sample) {
                    *total += f64::from(rate) / 8.;
                }
                if self.history.len() == WINDOW {
                    self.history.pop_front();
                }
                self.history.push_back(sample);
            }
            Off | Failed => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn advance(d: &mut Demo, n: usize) {
        for _ in 0..n {
            d.tick()
        }
    }
    fn connected() -> Demo {
        let mut d = Demo::default();
        d.power();
        advance(&mut d, 2);
        assert_eq!(d.state, State::Online);
        d
    }
    #[test]
    fn cancelled_connection_stays_off() {
        let mut d = Demo::default();
        d.power();
        d.tick();
        d.power();
        advance(&mut d, 10);
        assert_eq!(d.state, State::Off);
    }
    #[test]
    fn error_is_one_shot() {
        let mut d = Demo {
            fail_next: true,
            ..Default::default()
        };
        d.power();
        advance(&mut d, 2);
        assert_eq!(d.state, State::Failed);
        d.power();
        advance(&mut d, 2);
        assert_eq!(d.state, State::Online);
    }
    #[test]
    fn manual_stop_cancels_retry() {
        let mut d = connected();
        d.interrupt(true);
        d.tick();
        d.power();
        advance(&mut d, 10);
        assert_eq!(d.state, State::Off);
        assert_eq!(d.retries, 0);
    }
    #[test]
    fn retry_keeps_totals_and_manual_restart_resets_them() {
        let mut d = connected();
        advance(&mut d, 80);
        let totals = d.megabytes;
        assert_eq!(d.history.len(), WINDOW);
        d.interrupt(true);
        assert_eq!(d.speed(), [0.; 2]);
        advance(&mut d, 5);
        assert_eq!((d.retries, d.megabytes), (1, totals));
        d.power();
        d.power();
        advance(&mut d, 2);
        assert_eq!(d.megabytes, [0.; 2]);
        assert!(d.history.is_empty());
    }
    #[test]
    fn no_retry_when_disabled() {
        let mut d = connected();
        d.interrupt(false);
        advance(&mut d, 10);
        assert_eq!(d.state, State::Failed);
    }
    #[test]
    fn megabits_to_megabytes() {
        let mut d = connected();
        d.tick();
        assert_eq!(d.megabytes, d.speed().map(|x| f64::from(x) / 8.));
    }
}
