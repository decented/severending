//! Bonus passages: offers, crossing and closing.

use crate::arena::{Axis, Passage};
use crate::director::secs;
use crate::geom;
use crate::tune::*;
use crate::types::*;
use crate::Sim;
use glam::{vec2, Vec2};

/// Position measured from the marked entrance towards the exit, the passage's length, and whether it is between the side walls.
fn measure(p: &Passage, from_max: bool, at: Vec2) -> (f32, f32, bool) {
    let (v, lo, hi, s, slo, shi) = match p.axis {
        Axis::X => (at.x, p.min.x, p.max.x, at.y, p.min.y, p.max.y),
        Axis::Z => (at.y, p.min.y, p.max.y, at.x, p.min.x, p.max.x),
    };
    let along = if from_max { hi - v } else { v - lo };
    (along, hi - lo, s >= slo && s <= shi)
}

/// Centre of the entrance or exit face.
pub(crate) fn end_point(p: &Passage, max_end: bool) -> Vec2 {
    let mid = (p.min + p.max) * 0.5;
    match p.axis {
        Axis::X => vec2(if max_end { p.max.x } else { p.min.x }, mid.y),
        Axis::Z => vec2(mid.x, if max_end { p.max.y } else { p.min.y }),
    }
}

/// Ticks played before a passage may be offered. `None`: none ever is.
pub(crate) fn offers_from(scenario: Scenario) -> Option<u32> {
    match scenario {
        Scenario::Run | Scenario::FirstMinute | Scenario::Tryout => Some(0),
        Scenario::Night => Some(secs(NIGHT_OFFERS_FROM)),
        Scenario::Stress | Scenario::Quiet => None,
    }
}

impl Score {
    /// These figures, or as much of them as there can be by the rules: a night ends with the bell, and nobody crosses more often than they are asked to.
    pub fn possible(self, scenario: Scenario) -> Score {
        let ticks = if scenario == Scenario::Night { self.ticks.min(secs(NIGHT_LENGTH)) } else { self.ticks };
        // A passage is offered at the end of a tick, so nobody is through before the next.
        let asked = |before: u32| before.saturating_sub(1) / OFFER_PERIOD_TICKS;
        let most = offers_from(scenario).map_or(0, |from| asked(ticks).saturating_sub(asked(from)));
        Score { ticks, passages: self.passages.min(most) }
    }
}

impl Sim {
    /// Opens the riskiest passage with safe enough ends, if there is one.
    pub(crate) fn open_offer(&mut self) {
        let arena = self.arena;
        let mut team = Vec2::ZERO;
        let mut n = 0.0;
        for s in self.world.players.iter().filter(|s| s.connected) {
            team += s.pos;
            n += 1.0;
        }
        if n == 0.0 {
            return;
        }
        team /= n;
        let mut best: Option<(usize, usize, bool)> = None;
        for (i, p) in arena.passages.iter().enumerate() {
            let hazards = |at: Vec2| self.world.pieces.iter().filter(|q| q.pos.distance(at) <= OFFER_HAZARD_RADIUS).count();
            let (a, b) = (end_point(p, false), end_point(p, true));
            if hazards(a) >= OFFER_MAX_HAZARDS || hazards(b) >= OFFER_MAX_HAZARDS {
                continue;
            }
            let risk = self.world.pieces.iter().filter(|q| geom::rect_distance(q.pos, p.min, p.max) <= 1.0).count();
            if best.is_none_or(|x| risk > x.1) {
                best = Some((i, risk, team.distance_squared(b) < team.distance_squared(a)));
            }
        }
        if let Some((i, _, from_max)) = best {
            self.start_offer(i as u8, from_max);
        }
    }

    pub(crate) fn start_offer(&mut self, passage: u8, from_max: bool) {
        self.world.offer = Some(PassageOffer { passage, from_max, left: OFFER_TIME, progress: [0; MAX_PLAYERS] });
        self.events.push(Event::OfferOpen { passage, from_max });
    }

    /// `before` holds each player's position at the start of the tick.
    pub(crate) fn step_offer(&mut self, before: &[Vec2; MAX_PLAYERS]) {
        let Some(mut offer) = self.world.offer.clone() else { return };
        let p = &self.arena.passages[offer.passage as usize];
        for (k, s) in self.world.players.iter().enumerate() {
            if !s.connected || offer.progress[k] == 2 {
                continue;
            }
            let (was, len, _) = measure(p, offer.from_max, before[k]);
            let (now, _, inside) = measure(p, offer.from_max, s.pos);
            if offer.progress[k] == 0 {
                if was <= 0.0 && now > 0.0 && now < len && inside {
                    offer.progress[k] = 1;
                    self.events.push(Event::OfferEnter { player: k as u8 });
                }
            } else if now <= 0.0 {
                offer.progress[k] = 0;
            } else if now >= len {
                offer.progress[k] = 2;
                self.events.push(Event::OfferCross { player: k as u8 });
            } else if !inside {
                offer.progress[k] = 0;
            }
        }
        offer.left -= DT;
        // With three or four it is those who are on their feet; a friend who is down does not hold up the rest.
        let crowd = self.world.players.len() >= 3;
        let counts = |s: &Samurai| s.connected && !(crowd && matches!(s.stance, Stance::Down { .. }));
        let mut needed = self.world.players.iter().enumerate().filter(|(_, s)| counts(s)).peekable();
        let done = needed.peek().is_some() && needed.all(|(k, _)| offer.progress[k] == 2);
        // The stress scene holds its passage open.
        if self.config.scenario == Scenario::Stress {
            offer.left = offer.left.max(5.0);
        }
        if done {
            self.world.score.passages += 1;
            self.events.push(Event::OfferDone { passage: offer.passage });
            self.world.offer = None;
        } else if offer.left <= 0.0 {
            self.events.push(Event::OfferClose { passage: offer.passage });
            self.world.offer = None;
        } else {
            self.world.offer = Some(offer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everybody is kept on their feet and nothing lies in the way, so every offer is made that can be: as many as `possible` says, and in every tick.
    #[test]
    fn there_are_as_many_offers_as_there_can_be() {
        for (scenario, seconds, all) in [(Scenario::Night, 400, 12), (Scenario::Run, 400, 20), (Scenario::Quiet, 100, 0)] {
            let mut s = Sim::new(RunConfig { players: 2, scenario, ..RunConfig::default() });
            let mut made = 0;
            for _ in 0..seconds * TICK_HZ {
                s.world.pieces.clear();
                for p in &mut s.world.players {
                    (p.balance, p.shield) = (3, 5.0);
                }
                let before = made;
                s.step(&[]);
                made += s.events.iter().filter(|e| matches!(e, Event::OfferOpen { .. })).count() as u32;
                let ticks = s.world.score.ticks;
                let most = Score { ticks, passages: u32::MAX }.possible(scenario);
                assert_eq!(most, Score { ticks, passages: before }, "{scenario:?}");
                if s.world.over.is_some() {
                    break;
                }
            }
            assert_eq!(made, all, "{scenario:?}");
        }
        let night = Score { ticks: u32::MAX, passages: u32::MAX }.possible(Scenario::Night);
        assert_eq!((night.ticks, night.passages), (secs(NIGHT_LENGTH), 12));
    }
}
