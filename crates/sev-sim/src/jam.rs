//! A jam: there is room for one more on its feet, and yet nobody has come or got up for a while, as all that lies about is near somebody and nothing
//! can join there. So loose halves and legs that nobody needs turn their backs, two that fit at a time, and go just out of reach to mend. What is near a samurai still attacks,
//! and only what is out of reach mends: by the rules there are, in `mend.rs`.

use crate::director::secs;
use crate::nav::Field;
use crate::tune::*;
use crate::types::*;
use crate::Sim;

#[derive(Clone, Debug, Default)]
pub(crate) struct Jam {
    on: bool,
    /// When somebody last got up or came in.
    pub fresh: u32,
    /// The shortest way out of reach of everybody standing, and not past any of them.
    pub way: Field,
}

impl Sim {
    /// Every piece that has turned its back, and whether it is out of reach by now. For tools and tests.
    pub fn backing_off(&self) -> impl Iterator<Item = (PieceId, bool)> + '_ {
        let all = self.world.pieces.iter().zip(&self.extra).filter(|p| p.1.aside.is_some());
        all.map(|(p, _)| (p.id, self.danger(p.pos) >= ALONE_FROM))
    }

    pub(crate) fn step_jam(&mut self) {
        if matches!(self.config.scenario, Scenario::Stress | Scenario::Quiet) {
            return;
        }
        let (tick, pieces) = (self.world.tick, self.world.pieces.len());
        let quiet = self.on_their_feet() < self.many().wholes && tick - self.jam.fresh > secs(BACK_OFF_QUIET);
        let began = !self.jam.on && quiet;
        self.jam.on = quiet;
        // Struck, picked up, with its other half or with a samurai near: that is the end of it.
        for i in 0..pieces {
            if self.extra[i].aside.is_some() && !self.not_needed(i) {
                self.extra[i].aside = None;
            }
        }
        self.lose_patience();
        if !self.jam.on && self.extra.iter().all(|e| e.aside.is_none()) {
            return;
        }
        // Between the ticks on which other ways are worked out.
        if began || tick % NAV_REFRESH == 5 {
            self.map_way_out();
        }
        if tick.is_multiple_of(TURN_LOOK) {
            self.turn_aside();
        }
    }

    /// Who cannot get out fights on for a while, and so does the other: as with those who cannot get together. So does whoever has got out and
    /// waits there in vain, with too many standing for one more to get up: else the two would hold their places for ever.
    fn lose_patience(&mut self) {
        let tick = self.world.tick;
        for i in 0..self.world.pieces.len() {
            let Some(other) = self.extra[i].aside else { continue };
            let at = self.world.pieces[i].pos;
            let (spot, since, was_out) = self.extra[i].aside_at;
            let out = self.danger(at) >= ALONE_FROM;
            let patience = if out { BACK_OFF_WAIT } else { BACK_OFF_PATIENCE };
            if out != was_out || !out && spot.distance(at) > MEND_STRAY {
                self.extra[i].aside_at = (at, tick, out);
            } else if tick - since > secs(patience) {
                let j = self.world.pieces.iter().position(|p| p.id == other).unwrap_or(i);
                self.give_up(i, j);
                (self.extra[i].aside, self.extra[j].aside) = (None, None);
            }
        }
    }

    fn map_way_out(&mut self) {
        let mut way = std::mem::take(&mut self.jam.way);
        let grid = if self.wide_for != 0 { &self.wide } else { &self.nav };
        grid.flood_out(|at| self.danger(at) >= BACK_OFF_TO, |at| self.danger(at) < REUNITE_SCARE, &mut way);
        self.jam.way = way;
    }

    /// Loose, nobody's business, not attacking, and nobody standing near it.
    fn not_needed(&self, i: usize) -> bool {
        let p = &self.world.pieces[i];
        // A clumsy leg that has fallen over on its way gets up and goes on.
        let fallen = self.extra[i].aside.is_some() && matches!(p.mind, Mind::Tripped { .. });
        let free = p.shape != Shape::Whole && p.mind == Mind::Roam && self.at_leisure(i) && self.lobs.of(p.id).is_none();
        (free || fallen) && self.danger(p.pos) > REUNITE_SCARE
    }

    /// The next to go, furthest first and always two that fit and whose ways out end near each other. Whoever has lost the other finds a new
    /// one, or goes back to the fight.
    fn turn_aside(&mut self) {
        let pieces = &self.world.pieces[..self.world.pieces.len().min(CEILING)];
        let grid = if self.wide_for != 0 { &self.wide } else { &self.nav };
        // Where the way out ends for each that may go, and how far they are from everybody.
        let mut free = [None; CEILING];
        for (i, free) in free.iter_mut().enumerate().take(pieces.len()) {
            if self.not_needed(i) {
                *free = grid.end_of(&self.jam.way, pieces[i].pos).map(|end| (end, self.danger(pieces[i].pos)));
            }
        }
        let up = self.on_their_feet();
        let suits = |i: usize, j: usize, setting_off: bool| {
            let (Some((a, _)), Some((b, _))) = (free[i], free[j]) else { return None };
            let (p, q) = (&pieces[i], &pieces[j]);
            let apart = a.distance(b);
            let (body, part) = if self.fits(p, q).is_some() {
                (i, j)
            } else if self.fits(q, p).is_some() {
                (j, i)
            } else {
                return None;
            };
            // Only what comes to a zombie on its feet: an arm more or less changes nothing.
            let matters = self.fits(&pieces[body], &pieces[part]) == Some(0);
            let fine = matters && apart <= REUNITE_SEEK && !self.fell_out(i, j) && (!setting_off || self.room_to_stand(body, part, up));
            fine.then_some(apart)
        };
        let mut with = [None; CEILING];
        let at = |id: PieceId| pieces.iter().position(|p| p.id == id);
        for i in 0..pieces.len() {
            let Some(j) = self.extra[i].aside.and_then(at) else { continue };
            if self.extra[j].aside == Some(pieces[i].id) && suits(i, j, false).is_some() {
                with[i] = Some(j);
            }
        }
        let mut left = if self.jam.on { BACK_OFF.saturating_sub(self.extra.iter().filter(|e| e.aside.is_some()).count()) } else { 0 };
        let mut asked = [false; CEILING];
        loop {
            // Those on their way already come first.
            let going = |i: usize| self.extra[i].aside.is_some();
            let next = (0..pieces.len()).filter(|&i| free[i].is_some() && with[i].is_none() && !asked[i]);
            let far = |i: usize| free[i].map_or(0.0, |f| f.1);
            let Some(i) = next.max_by(|&a, &b| going(a).cmp(&going(b)).then(far(a).total_cmp(&far(b)))) else { break };
            asked[i] = true;
            if left == 0 && !going(i) {
                break;
            }
            let cost = |j: usize| !going(i) as usize + !going(j) as usize;
            let others = (0..pieces.len()).filter(|&j| j != i && with[j].is_none() && cost(j) <= left);
            let best = others.filter_map(|j| suits(i, j, true).map(|d| (j, d))).min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((j, _)) = best {
                left -= cost(j);
                (with[i], with[j]) = (Some(j), Some(i));
            }
        }
        for (i, j) in with.iter().enumerate().take(pieces.len()) {
            if self.extra[i].aside.is_none() {
                self.extra[i].aside_at = (self.world.pieces[i].pos, self.world.tick, false);
            }
            self.extra[i].aside = j.map(|j| self.world.pieces[j].id);
        }
    }
}
