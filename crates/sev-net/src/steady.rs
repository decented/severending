//! A wind-up that turns out longer than it was said to be, drawn so that it never goes back.
//!
//! By some rules an attack goes on waiting for whoever has not seen it (`tune::Pace`). On the host it grows by a tick at a time, and what is drawn slows
//! down. A guest hears of several ticks at once, and the same moment would suddenly be an earlier part of a longer wind-up. So here the rest is spread over
//! the time there is: what is drawn goes on from where it was, more slowly, and is done in the tick of the strike. If it hears of them only once it has
//! drawn the strike, that waits as it is. Nothing else looks at this.

use sev_sim::{AttackKind, Mind, Piece, PieceId, DT};
use std::collections::BTreeMap;

/// Going back by more than this, in seconds, it is another attack.
const ANOTHER: f32 = 0.1;
/// A strike that was drawn no more than this too soon, in seconds, waits. With more to come it is better to see that it still winds up.
const TOO_SOON: f32 = 0.1;

struct Drawn {
    attack: AttackKind,
    t: f32,
    total: f32,
    /// How long it is taken to be in all, so that what has been drawn of it stays drawn.
    stretched: f32,
    /// The strike as it was drawn last.
    strike: Option<Mind>,
}

#[derive(Default)]
pub struct Steady {
    drawn: BTreeMap<PieceId, Drawn>,
}

impl Steady {
    /// To be called once a picture, with everybody as they would be drawn. What is left until the strike stays as it is.
    pub fn show(&mut self, pieces: &mut [Piece]) {
        let mut before = std::mem::take(&mut self.drawn);
        for p in pieces {
            if let Mind::Strike { attack, .. } = p.mind {
                let was = before.remove(&p.id).filter(|w| w.attack == attack);
                if let Some(mut was) = was {
                    was.strike = Some(p.mind);
                    self.drawn.insert(p.id, was);
                }
                continue;
            }
            let Mind::WindUp { attack, t, total } = &mut p.mind else {
                continue;
            };
            let mut now = Drawn {
                attack: *attack,
                t: *t,
                total: *total,
                stretched: *total,
                strike: None,
            };
            let was = before.remove(&p.id);
            let was = was.filter(|w| w.attack == now.attack && w.t < now.t + ANOTHER);
            if let Some(was) = was {
                if let Some(strike) = was.strike.filter(|_| was.waits(&now)) {
                    p.mind = strike;
                    self.drawn.insert(p.id, was);
                    continue;
                }
                now.stretched = was.follow(&now);
            }
            if now.stretched > now.total {
                *t = now.stretched - (now.total - now.t);
                *total = now.stretched;
            }
            self.drawn.insert(p.id, now);
        }
    }
}

impl Drawn {
    /// Whether its strike was drawn too soon, but only by a little, because it was not known yet to be longer.
    fn waits(&self, next: &Drawn) -> bool {
        next.total - self.total > 0.5 * DT && next.total - next.t < TOO_SOON
    }

    /// How long the next picture of it is to be in all.
    fn follow(&self, next: &Drawn) -> f32 {
        let grown = next.total - self.total;
        let left = self.total - self.t;
        if grown < -0.5 * DT {
            // It was not that long after all. It is shown as it is.
            return next.total;
        }
        if grown < 0.5 * DT {
            return self.stretched.max(next.total);
        }
        let share = 1.0 - left / self.stretched.max(DT);
        if self.stretched <= self.total + 1e-4 && next.t / next.total >= share {
            return next.total;
        }
        let stretched = self.stretched * (left + grown) / left.max(0.25 * DT);
        stretched.max(next.total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;
    use sev_sim::{RunConfig, Sim, ZombieKind};

    fn wound(t: f32, total: f32) -> Piece {
        let mut sim = Sim::new(RunConfig::default());
        let id = sim.spawn_zombie(ZombieKind::Shuffler, Vec2::ZERO, 0.0);
        let all = &sim.world().pieces;
        let mut p = all.iter().find(|p| p.id == id).unwrap().clone();
        let attack = AttackKind::Swat;
        p.mind = Mind::WindUp { attack, t, total };
        p
    }

    /// `totals(tick)`: how long it is said to be. What is drawn of it, tick by tick, and what is left by that.
    fn drawn(steady: &mut Steady, totals: impl Fn(u32) -> f32) -> Vec<(f32, f32)> {
        let mut all = Vec::new();
        for tick in 0.. {
            let (t, total) = (tick as f32 * DT, totals(tick) * DT);
            if t >= total {
                break;
            }
            let mut p = [wound(t, total)];
            steady.show(&mut p);
            let Mind::WindUp { t, total, .. } = p[0].mind else {
                unreachable!()
            };
            all.push((t / total, (total - t) / DT));
        }
        all
    }

    /// Whatever stays as long as it was said to be is not touched, to the last bit.
    #[test]
    fn nothing_else_changes() {
        let (mut steady, total) = (Steady::default(), 42.0 * DT);
        for tick in 0..42 {
            let was = wound(tick as f32 * DT, total);
            let mut p = [was.clone()];
            steady.show(&mut p);
            assert_eq!(p[0].mind, was.mind);
        }
    }

    /// Longer by eleven ticks at once, and later by six: it never goes back, never stands still, and strikes when it does.
    #[test]
    fn it_never_goes_back() {
        let said = |tick: u32| match tick {
            0..=7 => 27.0,
            8..=15 => 38.0,
            _ => 44.0,
        };
        let all = drawn(&mut Steady::default(), said);
        assert_eq!(all.len(), 44);
        for (tick, w) in all.windows(2).enumerate() {
            assert!(w[1].0 > w[0].0 + 0.005, "{tick}: {w:?}");
        }
        for (tick, (_, left)) in all.iter().enumerate() {
            let is = said(tick as u32) - tick as f32;
            assert!((left - is).abs() < 0.01, "{tick}: {left}, {is}");
        }
    }

    /// Drawn as struck, and then three ticks longer after all: the strike waits as it was drawn, and goes on when it is time. With half a second to come, or
    /// if it is no longer than was known, what is said is drawn.
    #[test]
    fn a_strike_that_is_drawn_too_soon_waits() {
        let struck = |t: f32| {
            let mut p = wound(0.0, 1.0);
            let (attack, total) = (AttackKind::Swat, 0.2);
            p.mind = Mind::Strike { attack, t, total };
            p
        };
        let after = |said: &[Piece]| {
            let mut steady = Steady::default();
            drawn(&mut steady, |_| 48.0);
            let show = |p: &Piece| {
                let mut p = [p.clone()];
                steady.show(&mut p);
                p[0].mind
            };
            said.iter().map(show).collect::<Vec<_>>()
        };
        let winds = |t: f32, total: f32| wound(t * DT, total * DT);
        let (first, on) = (struck(0.004), struck(0.01));
        let all = [
            first.clone(),
            winds(49.0, 51.0),
            winds(50.0, 51.0),
            on.clone(),
        ];
        assert_eq!(after(&all), [first.mind, first.mind, first.mind, on.mind]);
        for other in [winds(48.0, 78.0), winds(48.0, 48.0)] {
            let left = |m: Mind| match m {
                Mind::WindUp { t, total, .. } => total - t,
                _ => panic!("{m:?}"),
            };
            let shown = after(&[first.clone(), other.clone()])[1];
            assert!((left(shown) - left(other.mind)).abs() < 1e-4);
        }
    }

    /// The next attack of the same one begins from the beginning, even if there was no picture in between.
    #[test]
    fn the_next_one_is_another() {
        let mut steady = Steady::default();
        drawn(&mut steady, |tick| if tick < 9 { 27.0 } else { 40.0 });
        let next = drawn(&mut steady, |_| 27.0);
        assert_eq!(next[0], (0.0, 27.0));
    }
}
