//! A night: five minutes in three acts, then the bell.

use crate::director::{secs, Parade};
use crate::geom::dir;
use crate::tune::*;
use crate::types::*;
use crate::{act_at, Sim};

/// The processions that have their moment: the second and the third act open with one, and so does the last stretch before the bell. A few places are kept
/// for each.
const MOMENTS: [f32; 3] = [ACTS[1] + PARADE_FIRST, ACTS[2] + PARADE_FIRST, NIGHT_LENGTH - NIGHT_RUSH];

impl Sim {
    pub(crate) fn tune(&self) -> NightTune {
        night(self.config.place)
    }

    pub(crate) fn script_night(&mut self) {
        self.director.next_arrival = secs(NIGHT_FIRST);
        self.director.next_parade = secs(ACTS[1] + PARADE_FIRST);
    }

    /// The gate for the very first to come: the nearest to anybody, but rather one ahead of them than one at their backs. `None` once somebody has come.
    pub(crate) fn first_gate(&self) -> Option<u8> {
        if self.config.scenario != Scenario::Night || self.next_id != 1 {
            return None;
        }
        let far = |g: usize| {
            let at = self.arena.spawns[g].pos;
            let from = |s: &Samurai| at.distance(s.pos) + if dir(s.yaw).dot(at - s.pos) < 0.0 { FIRST_BEHIND } else { 0.0 };
            self.here().map(from).fold(f32::MAX, f32::min)
        };
        let open = (0..self.arena.spawns.len()).filter(|&g| self.gate_open(g));
        open.min_by(|&a, &b| far(a).total_cmp(&far(b))).map(|g| g as u8)
    }

    pub(crate) fn act(&self) -> u8 {
        act_at(self.world.score.ticks)
    }

    /// How many samurai are here.
    fn present(&self) -> usize {
        self.world.players.iter().filter(|s| s.connected).count()
    }

    /// How many there may be of everything, for as many as are here.
    pub(crate) fn many(&self) -> Many {
        many(self.present())
    }

    /// One samurai on their own, whether they came that way or their friend has gone.
    pub(crate) fn alone(&self) -> bool {
        self.present() < 2
    }

    /// Starts the acts and rings the bell. True once the night is over.
    pub(crate) fn keep_time(&mut self) -> bool {
        let now = self.world.score.ticks;
        if now >= secs(NIGHT_LENGTH) {
            // Had nobody been standing, the run would have ended before this.
            self.world.over = Some(End::Bell);
            self.events.push(Event::RunOver);
            return true;
        }
        let act = self.act();
        if act != act_at(now - 1) {
            self.events.push(Event::Act { act });
            for s in &mut self.world.players {
                if !matches!(s.stance, Stance::Down { .. } | Stance::Away { .. }) {
                    s.balance = (s.balance + 1).min(BALANCE);
                }
            }
        }
        false
    }

    /// How many more may come in as a procession, new or again.
    fn room(&self, opens: bool) -> usize {
        let new = self.newcomers_stop(opens).saturating_sub(self.heads()).min(self.many().wholes.saturating_sub(self.on_their_feet()));
        new + self.stragglers().count()
    }

    /// Places kept free for a procession that is coming in or will be before long, and all through the last stretch.
    pub(crate) fn expected(&self) -> usize {
        let night = self.config.scenario == Scenario::Night;
        let soon = night && self.world.score.ticks.saturating_add(secs(PARADE_SOON)) >= self.director.next_parade;
        if soon || self.director.parade.is_some() || night && self.rush() {
            self.tune().parade_size.0 as usize
        } else {
            0
        }
    }

    /// No room on their feet for another procession.
    pub(crate) fn packed(&self) -> bool {
        self.on_their_feet() + self.tune().parade_size.0 as usize > self.many().wholes
    }

    /// Zombies in the place, standing or in pieces. Nobody ever loses their head, so this is exact.
    pub(crate) fn heads(&self) -> usize {
        self.world.pieces.iter().filter(|p| p.parts.has(Parts::HEAD_TORSO)).count()
    }

    /// How many zombies there may be before nobody comes in, counted by heads: arms and legs have no say in it. In a night a few places are kept for the
    /// processions that have their moment, until the last of them has come in, and for a place with nobody standing. `opens`: it is one of those.
    pub(crate) fn newcomers_stop(&self, opens: bool) -> usize {
        // Each of those still to come has places of its own.
        let come = if opens { self.moments() } else { self.director.opened };
        let kept = self.config.scenario == Scenario::Night && !self.bare();
        self.many().zombies - if kept { ACT_PLACES * (MOMENTS.len() - come as usize) } else { 0 }
    }

    /// How many processions that have their moment have been due by now: each also just before its time, as no other is due then.
    fn moments(&self) -> u8 {
        MOMENTS.iter().filter(|m| self.world.score.ticks + secs(PARADE_JITTER) >= secs(**m)).count() as u8
    }

    /// Whether a procession that sets off now is one of those: it opens an act, or the last stretch.
    fn has_its_moment(&self) -> bool {
        self.director.opened < self.moments()
    }

    /// Nobody has come for as long as it may ever take.
    fn overdue(&self) -> bool {
        self.world.score.ticks - self.director.last_arrival >= secs(NIGHT_QUIET * self.stretch())
    }

    /// Nobody has stood for as long as that may ever last.
    fn bare(&self) -> bool {
        let most = if self.config.scenario == Scenario::Night { NIGHT_BARE } else { ENDLESS_BARE };
        self.world.score.ticks.saturating_sub(self.director.last_whole) >= secs(most)
    }

    /// The next one has to come: at any time in endless, and in a night from the second act on.
    pub(crate) fn must_come(&self) -> bool {
        (self.config.scenario != Scenario::Night || self.act() > 0) && (self.overdue() || self.bare())
    }

    pub(crate) fn on_their_feet(&self) -> usize {
        self.world.pieces.iter().filter(|p| p.shape == Shape::Whole).count()
    }

    /// The last stretch before the bell.
    fn rush(&self) -> bool {
        self.world.score.ticks >= secs(NIGHT_LENGTH - NIGHT_RUSH)
    }

    fn plenty_of_room(&self) -> bool {
        self.heads() + PARADE_SPARE <= self.many().zombies
    }

    /// The director's answers bring no kind of zombie before its act, and two at once only later on and while there is room for extras.
    pub(crate) fn act_allows(&self, response: Response) -> bool {
        if self.config.scenario == Scenario::Night && response == Response::WalkersBothWays && !self.plenty_of_room() {
            return false;
        }
        let from = match response {
            Response::SprinterAhead | Response::LaneSprinter | Response::WalkersBothWays => 1,
            Response::Mercy => 0,
            // Boxers come in no mode.
            Response::BoxerAtEdge => return false,
        };
        self.config.scenario != Scenario::Night || self.act() >= from
    }

    fn stretch(&self) -> f32 {
        match self.present() {
            0 | 1 => ALONE_GAP,
            2 => 1.0,
            3 => self.tune().crowd_gap[0],
            _ => self.tune().crowd_gap[1],
        }
    }

    /// The next single is counted from the last to come, whoever that was, so that two never come at once and nobody waits long.
    pub(crate) fn somebody_came(&mut self) {
        let now = self.world.score.ticks;
        let gap = self.tune().gaps[if self.rush() { 3 } else { self.act() as usize }];
        self.director.next_arrival = now + secs(gap * self.stretch() * self.rng.range(1.0 - NIGHT_JITTER, 1.0 + NIGHT_JITTER));
        self.director.last_arrival = now;
    }

    /// Starts processions and sends in whoever is next. One row or one single at a time, never nobody for long.
    pub(crate) fn step_night(&mut self) {
        let now = self.world.score.ticks;
        let wholes = self.on_their_feet();
        if now.is_multiple_of(TURN_LOOK) {
            self.turn_back();
        }
        // Whoever leaves them all standing gets no more of them than has to be: the fair holds only so many.
        let busy = wholes >= NIGHT_BUSY;

        // If those places are gone, as so many came in while nobody stood, there is nothing left to keep: the rest come one by one.
        if self.has_its_moment() && self.director.parade.is_none() && self.heads() + PARADE_LEAST as usize > self.newcomers_stop(true) {
            self.director.opened = self.moments();
        }
        // Where the rest of one finds no place by the time the one is due that opens the act, it stays out: that one has places of its own.
        let due = now >= self.director.next_parade && self.has_its_moment();
        if due && self.director.parade.is_some_and(|p| !p.opens) && self.room(false) == 0 {
            self.director.parade = None;
        }
        if let Some(mut parade) = self.director.parade {
            if now >= parade.next {
                // Somebody standing in the gate does not stop them: the rest come in by another, still in a row.
                if !self.gate_open(parade.gate as usize) {
                    if let Some(gate) = (0..self.arena.spawns.len()).find(|&g| self.gate_open(g)) {
                        parade.gate = gate as u8;
                    }
                }
                let kind = parade.who[parade.left as usize - 1];
                if self.gate_open(parade.gate as usize) && self.try_arrive(kind, Some(parade.gate), parade.opens) {
                    parade.left -= 1;
                    parade.next = now + secs(PARADE_STEP);
                }
                self.director.parade = (parade.left > 0).then_some(parade);
                if parade.left == 0 && parade.opens {
                    self.director.opened = self.moments();
                }
            }
            return;
        }
        let due = self.director.next_parade;
        if now >= due {
            let (least, most) = self.tune().parade_size;
            let opens = self.has_its_moment();
            let room = self.room(opens).min(most as usize) as u8;
            let gates = self.arena.spawns.len();
            let start = self.rng.below(gates);
            // Any gate nobody is about to reach, else the furthest. With a samurai at every gate it waits.
            let from = |k: usize| (start + k) % gates;
            let gate = (0..gates).map(from).find(|&g| self.clear_of(g) >= 2.0 * ARRIVE_MIN_DIST);
            let furthest = || (0..gates).max_by(|&a, &b| self.clear_of(a).total_cmp(&self.clear_of(b)));
            let gate = gate.or_else(furthest).filter(|&g| self.gate_open(g));
            if let Some(gate) = gate.filter(|_| room >= PARADE_LEAST) {
                let size = if busy || !self.plenty_of_room() { least } else { least + self.rng.below((most - least + 1) as usize) as u8 };
                let left = size.min(room);
                let mut who = [ZombieKind::Shuffler; PARADE_MOST];
                let others = self.tune().parade_with[self.present().clamp(1, MAX_PLAYERS) - 1][self.act() as usize];
                for (n, &other) in others.iter().enumerate().take(left as usize) {
                    // In the place of any walker who is still one.
                    let k = self.rng.below(left as usize - n);
                    let mut walkers = who.iter_mut().filter(|w| **w == ZombieKind::Shuffler);
                    *walkers.nth(k).unwrap() = other;
                }
                self.director.parade = Some(Parade { gate: gate as u8, left, next: now, opens, who });
                self.director.next_parade = self.parade_after(now);
                return self.step_night();
            }
        }
        let (before, after) = PARADE_HOLD;
        let held = now + secs(before) >= due && now < due + secs(after);
        let must = self.must_come();
        // With nobody but those out of sight to come in again, the next may not wait until they have caught up. But never so soon after the
        // last that they look like a procession.
        let gap = self.tune().gaps[if self.rush() { 3 } else { self.act() as usize }] * self.stretch();
        let soonest = secs((gap * NIGHT_CHANCE).max(PARADE_STEP * 1.1));
        let chance = wholes >= self.many().wholes && self.act() > 0 && now - self.director.last_arrival >= soonest;
        let must = must || chance && !held && self.stragglers().next().is_some();
        self.director.waiting = (must || now >= self.director.next_arrival && !held && (!busy || self.act() == 0 || self.rush())) as u8;
    }

    /// With hardly a place left on their feet, the last of those trailing after somebody turn their backs on it all and make for the gate that is furthest
    /// from everybody. Once out of sight they come in again: so there is always room for somebody new, and a row.
    fn turn_back(&mut self) {
        if !self.packed() {
            self.director.round_by = None;
            self.extra.iter_mut().for_each(|e| e.off = false);
            return;
        }
        let far = |sim: &Sim, i: usize| sim.here().map(|s| s.pos.distance(sim.world.pieces[i].pos)).fold(f32::MAX, f32::min);
        for _ in self.extra.iter().filter(|e| e.off).count()..TURN_BACK {
            let free = |i: &usize| {
                let p = &self.world.pieces[*i];
                p.shape == Shape::Whole && p.mind == Mind::Roam && !self.extra[*i].off && !self.has_errand(p.id)
            };
            let last = (0..self.world.pieces.len()).filter(free).map(|i| (i, far(self, i))).max_by(|a, b| a.1.total_cmp(&b.1));
            let Some((i, _)) = last.filter(|l| l.1 > TURN_FROM) else { break };
            self.extra[i].off = true;
        }
        // They keep to a gate until it is in sight of somebody and another is a good deal further off.
        let old = (self.director.round_by, self.director.round_for);
        let gates = 0..self.arena.spawns.len() as u8;
        let best = gates.max_by(|&a, &b| self.clear_of(a as usize).total_cmp(&self.clear_of(b as usize)));
        let clear = |g: Option<u8>| g.map_or(0.0, |g| self.clear_of(g as usize));
        if clear(old.0) < STRAGGLER && clear(best) > clear(old.0) + TURN_BETTER {
            self.director.round_by = best;
        }
        self.director.round_for = self.wide_for;
        if let Some(g) = self.director.round_by.filter(|_| old != (self.director.round_by, self.wide_for)) {
            let grid = if self.wide_for != 0 { &self.wide } else { &self.nav };
            grid.flood(self.arena.spawns[g as usize].pos, &mut self.director.round_way);
        }
    }

    /// When the procession after this one sets off: evenly spaced up to the next that has its moment.
    fn parade_after(&mut self, now: u32) -> u32 {
        let marks = MOMENTS.map(secs);
        let Some(&mark) = marks.iter().find(|&&m| m > now + secs(PARADE_JITTER)) else { return u32::MAX };
        let left = (mark - now) as f32 * DT;
        let rows = (left / self.tune().parade_gap).round().max(1.0);
        if rows == 1.0 {
            return mark;
        }
        now + secs(left / rows + self.rng.range(-PARADE_JITTER, PARADE_JITTER))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{vec2, Vec2};

    /// The places kept for the processions that open the second and the third act, and the last stretch, are still free when those come: until then no single takes one, though the
    /// act has begun and the next one is overdue. Nor does the rest of an ordinary procession that finds no place stand in its way.
    #[test]
    fn the_places_of_an_opening_procession_are_kept_until_it_comes() {
        for (players, moment, rest) in (1..=4u8).flat_map(|n| [1u8, 2, 3].map(|m| (n, m))).flat_map(|(n, m)| [(n, m, 0), (n, m, 2)]) {
            let who = format!("{players} samurai, at {} s, {rest} left of the one before", MOMENTS[moment as usize - 1]);
            let mut s = Sim::new(RunConfig { seed: 3, players, scenario: Scenario::Night, ..RunConfig::default() });
            let begins = secs(MOMENTS[moment as usize - 1] - PARADE_FIRST);
            (s.world.tick, s.world.score.ticks) = (begins - TICK_HZ, begins - TICK_HZ);
            (s.director.opened, s.director.next_parade, s.director.last_arrival) = (moment - 1, begins + secs(PARADE_FIRST), 0);
            // Somebody has stood all the while: else the first Rammer, long due, may take one of those places in the first tick.
            s.director.last_whole = begins - TICK_HZ;
            let before = Parade { gate: 0, left: rest, next: 0, opens: false, who: [ZombieKind::Shuffler; PARADE_MOST] };
            s.director.parade = (rest > 0).then_some(before);
            // Everybody is in who may be, but for the four and those kept for later ones. One of them stands.
            let frozen = Mind::Recover { t: 0.0, total: 1e9 };
            for i in 0..s.many().zombies - 4 * (4 - moment as usize) {
                let parts = if i == 0 { Parts::ALL } else { Parts::ALL.without(Parts::LEGS) };
                s.add_piece(ZombieKind::Boxer, parts, None, vec2(16.0, -6.0 + i as f32 * 0.4), 0.0, frozen);
            }
            let mut came = Vec::new();
            for _ in 0..13 * TICK_HZ {
                for p in &mut s.world.players {
                    // Near enough that nobody goes round to come in again.
                    (p.pos, p.vel, p.shield) = (vec2(8.0, 0.0), Vec2::ZERO, 1.0);
                }
                let there: Vec<PieceId> = s.world.pieces.iter().map(|p| p.id).collect();
                s.step(&[]);
                let now = (s.world.score.ticks as f32 - begins as f32) * DT;
                // Not those who go round and come in again.
                came.extend(s.events.iter().filter(|e| matches!(e, Event::Arrive { piece, .. } if !there.contains(piece))).map(|_| now));
            }
            assert!(came.len() == 4 && came[0] >= PARADE_FIRST - 0.05 && came[0] < PARADE_FIRST + 1.0, "{who}: they came at {came:.2?}");
        }
    }

    /// A procession that sets off a moment before the one is due that has its moment is that one, as no other is due then: the places kept for it are free for
    /// anybody afterwards. Else nobody would come until the next.
    #[test]
    fn a_procession_a_moment_early_is_the_one_that_was_due() {
        for (players, early) in (1..=4u8).flat_map(|n| [0.2, 0.6].map(|e| (n, e))) {
            let who = format!("{players} samurai, {early} s early");
            let mut s = Sim::new(RunConfig { seed: 3, players, scenario: Scenario::Night, ..RunConfig::default() });
            let now = secs(MOMENTS[2] - early);
            (s.world.tick, s.world.score.ticks) = (now, now);
            (s.director.opened, s.director.next_parade, s.director.last_arrival) = (2, now, now);
            // Room for the shortest procession, beside the four places.
            let frozen = Mind::Recover { t: 0.0, total: 1e9 };
            for i in 0..s.many().zombies - 7 {
                let parts = if i == 0 { Parts::ALL } else { Parts::ALL.without(Parts::LEGS) };
                s.add_piece(ZombieKind::Boxer, parts, None, vec2(16.0, -6.0 + i as f32 * 0.4), 0.0, frozen);
            }
            let (mut last, mut longest) = (now, 0);
            while s.heads() < s.many().zombies && s.world.score.ticks < now + 24 * TICK_HZ {
                for p in &mut s.world.players {
                    (p.pos, p.vel, p.shield) = (vec2(8.0, 0.0), Vec2::ZERO, 1.0);
                }
                s.step(&[]);
                if s.events.iter().any(|e| matches!(e, Event::Arrive { .. })) {
                    last = s.world.score.ticks;
                }
                longest = longest.max(s.world.score.ticks - last);
            }
            assert!(
                longest as f32 * DT <= NIGHT_QUIET * ALONE_GAP + 0.1,
                "{who}: nobody for {:.1} s with room for more",
                longest as f32 * DT
            );
        }
    }

    /// With too few places left for the last procession, as so many came in while nobody stood, whoever still has one comes by themselves.
    #[test]
    fn places_that_are_gone_are_kept_from_nobody() {
        for players in 1..=4u8 {
            let mut s = Sim::new(RunConfig { seed: 3, players, scenario: Scenario::Night, ..RunConfig::default() });
            let now = secs(MOMENTS[2]);
            (s.world.tick, s.world.score.ticks) = (now, now);
            (s.director.opened, s.director.next_parade, s.director.last_arrival) = (2, now, now);
            for i in 0..s.many().zombies - 2 {
                let parts = if i == 0 { Parts::ALL } else { Parts::ALL.without(Parts::LEGS) };
                s.add_piece(ZombieKind::Boxer, parts, None, vec2(16.0, -6.0 + i as f32 * 0.4), 0.0, Mind::Recover { t: 0.0, total: 1e9 });
            }
            for _ in 0..23 * TICK_HZ {
                for p in &mut s.world.players {
                    (p.pos, p.vel, p.shield) = (vec2(8.0, 0.0), Vec2::ZERO, 1.0);
                }
                s.step(&[]);
            }
            assert_eq!(s.heads(), s.many().zombies, "{players} samurai");
        }
    }
}
