//! How many ticks of warning a partner loses to the way there and back. The rules wind up that much longer for whoever it is aimed at.
//!
//! It is the tick in which an input is used, less the newest snapshot that the phone had confirmed when it made that input: whatever begins in the
//! host's world is answered that much later than on the host. The phone is not asked. All that comes from it is which packets it has confirmed, and
//! by holding those back it gains what anybody on a poor link has: [`LATE_MOST`] and no more.

#[cfg(test)]
use sev_sim::tune::LATE_MOST;

/// Ticks over which it is evened out.
const SMOOTH: f32 = 60.0;
/// It changes only when it is off by more than this, so that it does not flicker between two numbers.
const STEADY: f32 = 0.75;
/// Nobody is taken to be later than this, or it would take long to get over a stall.
const MOST: u32 = 30;

#[derive(Default)]
pub struct Late {
    mean: Option<f32>,
    given: u8,
}

impl Late {
    #[cfg(test)]
    pub fn next(&mut self, seen: Option<u32>, tick: u32) -> u8 {
        self.all(seen, tick).min(LATE_MOST)
    }

    /// The input used for `tick` was made when its phone had the snapshot `seen`. To be called once a tick. The limit is up to the rules.
    pub fn all(&mut self, seen: Option<u32>, tick: u32) -> u8 {
        let Some(seen) = seen.filter(|s| *s <= tick) else {
            *self = Late::default();
            return 0;
        };
        let now = (tick - seen).min(MOST) as f32;
        let mean = self.mean.map_or(now, |m| m + (now - m) / SMOOTH);
        self.mean = Some(mean);
        if (mean - self.given as f32).abs() > STEADY {
            self.given = mean.round() as u8;
        }
        self.given
    }

    #[cfg(test)]
    pub fn given(&self) -> u8 {
        self.given.min(LATE_MOST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::net::Dice;

    /// Snapshots every third tick, and seven to ten ticks there and back: nine and a quarter on average. One number, and it stays.
    #[test]
    fn it_does_not_flicker() {
        let (mut late, mut dice, mut seen) = (Late::default(), Dice(8), 0);
        let mut given = Vec::new();
        for tick in 20..3000u32 {
            let newest = (tick - 7 - dice.below(4) as u32) / 3 * 3;
            seen = newest.max(seen);
            given.push(late.next(Some(seen), tick));
        }
        given.drain(..120);
        let changes = given.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes <= 1, "{changes} changes");
        assert!((9..=10).contains(&given[0]), "{}", given[0]);
    }

    /// Whatever a phone does or does not confirm, it is given no more than there is, and nothing before it has confirmed anything.
    #[test]
    fn nobody_gets_more_than_the_most() {
        let mut late = Late::default();
        assert_eq!(late.next(None, 9), 0);
        for tick in 10..2000 {
            assert!(late.next(Some(5), tick) <= LATE_MOST);
        }
        assert_eq!(late.given(), LATE_MOST);
        // A second and a half after it is back in touch that is over.
        for tick in 2000..2150 {
            late.next(Some(tick - 4), tick);
        }
        assert!(late.given() <= 6, "{}", late.given());
        assert_eq!(late.next(Some(4_000_000), 2151), 0);
        assert_eq!(late.next(None, 2152), 0);
    }
}
