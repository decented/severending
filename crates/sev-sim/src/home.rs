//! On a full floor the small part that has lain longest gets up and runs home, to a body that lacks one like it, out of every samurai's
//! way and past everybody. Only what finds no place even so goes to dust. Everything here goes by names: places in the list change with every join.

use crate::cut::radius_of;
use crate::director::secs;
use crate::geom::{self, dir, yaw_of};
use crate::mind::out_of_it;
use crate::nav::{Field, Grid};
use crate::stalls::is_big;
use crate::tune::*;
use crate::types::*;
use crate::Sim;
use glam::Vec2;
use std::f32::consts::TAU;

/// What counts as small: single legs, arms and hands. Torsos and pairs of legs do not.
pub(crate) fn is_small(shape: Shape) -> bool {
    !matches!(shape, Shape::Whole | Shape::Upper | Shape::Legs)
}

/// A part on its way home.
#[derive(Clone, Debug)]
struct Runner {
    part: PieceId,
    home: PieceId,
    /// Which place on it is promised.
    place: Parts,
    /// Since when it has been making for this home.
    since: u32,
    /// It has got up and set out.
    up: bool,
    /// Where the home is now, and how wide.
    to: Vec2,
    girth: f32,
    /// The way there, unless it can see it, and what that was worked out for.
    way: Field,
    mapped: Option<Mapped>,
}

#[derive(Clone, Copy, Debug)]
struct Mapped {
    tick: u32,
    home: Vec2,
    /// All who stood, see [`Sim::standing`].
    samurai: [Vec2; MAX_PLAYERS],
    stalls: u8,
    /// How far from each of them it keeps: less from whoever it was nearer to to begin with.
    rings: [f32; MAX_PLAYERS],
    /// Not even that: there is no room.
    narrow: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Homes {
    /// In the order in which they set out.
    runners: Vec<Runner>,
    /// Fields to be used again.
    spare: Vec<Field>,
}

impl Homes {
    /// Which runner this is, if it is one.
    pub fn of(&self, id: PieceId) -> Option<usize> {
        self.runners.iter().position(|r| r.part == id)
    }

    /// Whether somebody is on their way to this one.
    pub fn awaits(&self, id: PieceId) -> bool {
        self.runners.iter().any(|r| r.home == id)
    }

    fn stop(&mut self, n: usize) {
        let r = self.runners.remove(n);
        self.spare.push(r.way);
    }
}

/// The one place on a body that a small part takes: an arm brings its hand along, but goes on at the shoulder.
fn place_of(part: Parts) -> Parts {
    use Parts as P;
    let places = [P::ARM_L, P::ARM_R, P::PALM_L, P::PALM_R, P::LEG_L, P::LEG_R];
    places.into_iter().find(|p| part.has(*p)).unwrap_or_default()
}

/// Whether this body, on its feet or not, lacks just such a part: an arm goes to whoever has a torso, a hand to whatever has that arm, a single leg to
/// the other one of its kind.
fn lacks(body: &Piece, part: &Piece) -> bool {
    use Parts as P;
    let fits = match place_of(part.parts) {
        P::ARM_L | P::ARM_R => body.parts.has(P::HEAD_TORSO),
        P::PALM_L => body.parts.has(P::ARM_L),
        P::PALM_R => body.parts.has(P::ARM_R),
        P::LEG_L | P::LEG_R => body.shape == Shape::Leg && body.kind == part.kind,
        _ => false,
    };
    fits && !body.parts.any(part.parts)
}

/// How far from each samurai the way home may lead of whoever is at `at` now.
fn rings(at: Vec2, samurai: &[Vec2; MAX_PLAYERS]) -> [f32; MAX_PLAYERS] {
    samurai.map(|s| (HOME_BERTH + NAV_CELL).min(at.distance(s) - NAV_CELL))
}

/// How near the straight way from `a` to `b` comes to `p`.
fn passes(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    let way = b - a;
    let along = ((p - a).dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
    p.distance(a + way * along)
}

impl Sim {
    /// Every part on its way home, and to whom, in the order in which they left. For tools and tests.
    pub fn homeward(&self) -> impl Iterator<Item = (PieceId, PieceId)> + '_ {
        self.homes.runners.iter().map(|r| (r.part, r.home))
    }

    /// Writes on every piece whether it is one of those.
    pub(crate) fn mark_homeward(&mut self) {
        for p in &mut self.world.pieces {
            p.homeward = self.homes.runners.iter().any(|r| r.part == p.id);
        }
    }

    /// Fields for as many as there can ever be, so that nobody allocates one in the middle of a run: whoever sets out leaves so many lying.
    pub(crate) fn lay_out_homes(&mut self) {
        const MOST: usize = CEILING - MANY[0].small;
        self.homes.runners.reserve(MOST);
        self.homes.spare.reserve(MOST);
        self.homes.spare.extend((0..MOST).map(|_| self.nav.field()));
    }

    pub(crate) fn step_homes(&mut self) {
        self.see_to_runners();
        self.send_one_home();
        self.tell_who_sets_out();
        self.crumble();
        self.map_ways_home();
    }

    fn small_ones(&self) -> usize {
        self.world.pieces.iter().filter(|p| is_small(p.shape)).count()
    }

    /// Whether nothing has been cut off it, nor it off anything, for a while.
    fn rested(&self, i: usize) -> bool {
        let since = self.extra[i].loose_at;
        since == 0 || self.world.tick - since >= secs(HOME_REST)
    }

    /// Whether `h` is a home for the part `i`: it lacks one like it, has nobody near, is neither in the water nor on its way anywhere itself nor carried nor
    /// waited for by whoever carries, and nobody else has been promised that place.
    fn is_home(&self, h: usize, i: usize) -> bool {
        let (body, part) = (&self.world.pieces[h], &self.world.pieces[i]);
        if !lacks(body, part) || self.danger(body.pos) <= REUNITE_SCARE || out_of_it(body) || self.wanted(body.id) {
            return false;
        }
        let place = place_of(part.parts);
        let other = |r: &Runner| r.part == body.id || r.part != part.id && r.home == body.id && r.place == place;
        // One of a couple goes away to the other, or gets just this from it.
        let couple = |m: &crate::mend::Mend| {
            m.part == body.id || m.body == body.id && self.at(m.part).is_some_and(|p| self.world.pieces[p].parts.any(part.parts))
        };
        let legs_aside = is_small(body.shape) && self.extra[h].aside.is_some();
        let (shunned, till) = self.extra[i].shuns;
        !(shunned == body.id && self.world.tick < till)
            && !legs_aside
            && !self.homes.runners.iter().any(other)
            && !self.mends.pairs.iter().flatten().any(couple)
    }

    /// The home furthest from the nearest samurai, if there is any: beyond 9 m if it can be, and never one with a samurai within 5 m.
    fn home_for(&self, i: usize) -> Option<PieceId> {
        let pieces = &self.world.pieces;
        let far = |h: usize| self.danger(pieces[h].pos);
        let homes = (0..pieces.len()).filter(|&h| self.is_home(h, i));
        homes.max_by(|&a, &b| far(a).total_cmp(&far(b)).then(pieces[b].id.cmp(&pieces[a].id))).map(|h| pieces[h].id)
    }

    /// Everybody on the way: struck, there, or with a home that is none any more.
    fn see_to_runners(&mut self) {
        let tick = self.world.tick;
        let mut n = 0;
        while n < self.homes.runners.len() {
            let r = &self.homes.runners[n];
            let (home, since) = (r.home, r.since);
            let Some(i) = self.at(r.part) else {
                self.homes.stop(n);
                continue;
            };
            // Pushed into the water: it swims to the edge first, and has to be chosen again.
            if out_of_it(&self.world.pieces[i]) {
                self.stay(n, i);
                continue;
            }
            // Struck: an ordinary part again, that has lain there since.
            if self.extra[i].hit_at > since {
                self.stay(n, i);
                self.extra[i].loose_at = self.extra[i].hit_at;
                continue;
            }
            let late = tick - since >= secs(HOME_PATIENCE);
            if late {
                self.extra[i].shuns = (home, tick + secs(HOME_PATIENCE));
            }
            let Some(h) = self.at(home).filter(|&h| self.is_home(h, i)) else {
                match self.home_for(i) {
                    Some(next) => {
                        let r = &mut self.homes.runners[n];
                        (r.home, r.since, r.mapped) = (next, tick, None);
                        self.look_home(n);
                        n += 1;
                    }
                    None => self.stay(n, i),
                }
                continue;
            };
            let (part, body) = (&self.world.pieces[i], &self.world.pieces[h]);
            let ready = |p: &Piece| p.mind == Mind::Roam && p.y < 0.05;
            let touch = radius_of(part.shape) + radius_of(body.shape) + MEND_REACH;
            if ready(part) && ready(body) && part.pos.distance(body.pos) < touch {
                self.homes.stop(n);
                self.join(h, i);
                continue;
            }
            self.look_home(n);
            n += 1;
        }
    }

    /// Whoever was still down when it was sent off is up by now, and sets out.
    fn tell_who_sets_out(&mut self) {
        for r in self.homes.runners.iter_mut().filter(|r| !r.up) {
            r.up = self.world.pieces.iter().any(|p| p.id == r.part && p.mind == Mind::Roam);
            if r.up {
                self.events.push(Event::Homeward { piece: r.part, home: r.home });
            }
        }
    }

    /// Where the home of the runner `n` is by now.
    fn look_home(&mut self, n: usize) {
        let r = &mut self.homes.runners[n];
        if let Some(body) = self.world.pieces.iter().find(|p| p.id == r.home) {
            (r.to, r.girth) = (body.pos, radius_of(body.shape));
        }
    }

    /// The runner `n`, which is the piece `i`, is an ordinary loose part from here on, and has lain since now: for a while it neither crumbles nor
    /// sets out again.
    pub(crate) fn stay(&mut self, n: usize, i: usize) {
        self.homes.stop(n);
        self.extra[i].fall_at = 0;
        self.extra[i].loose_at = self.world.tick;
    }

    /// With too many small parts about that are not on their way, the one that has lain longest and has a home goes: one a tick.
    fn send_one_home(&mut self) {
        if self.small_ones() <= self.many().small + self.homes.runners.len() {
            return;
        }
        let pieces = &self.world.pieces;
        let may = |i: usize| {
            let (p, extra) = (&pieces[i], &self.extra[i]);
            is_small(p.shape)
                && !matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. })
                && self.rested(i)
                // Neither in the water nor carried nor about to be, not one of a couple, nor one that is waited for.
                && !out_of_it(p)
                && !self.wanted(p.id)
                && extra.aside.is_none()
                && self.mend_of(p.id).is_none()
                && !self.homes.runners.iter().any(|r| r.part == p.id || r.home == p.id)
        };
        let mut all = [(0, 0, 0); CEILING];
        let mut many = 0;
        for (slot, i) in all.iter_mut().zip((0..pieces.len()).filter(|&i| may(i))) {
            *slot = (self.extra[i].loose_at, pieces[i].id, i);
            many += 1;
        }
        all[..many].sort_unstable();
        let next = all[..many].iter().find_map(|&(_, id, i)| self.home_for(i).map(|home| (id, i, home)));
        let Some((part, i, home)) = next else { return };
        let place = place_of(pieces[i].parts);
        let way = self.homes.spare.pop().unwrap_or_default();
        self.homes.runners.push(Runner {
            part,
            home,
            place,
            since: self.world.tick,
            up: false,
            to: Vec2::ZERO,
            girth: 0.0,
            way,
            mapped: None,
        });
        self.look_home(self.homes.runners.len() - 1);
    }

    /// With all places above the limit taken, by those on their way and those who find no home, the arm or hand that has lain longest goes to dust: none
    /// that is on its way, in the middle of an attack or only just cut, and one beside the samurai only if there is no other. Legs and heads never do, or
    /// their zombie could not get up again. With nobody to take, the floor stays over its limit until there is somebody.
    fn crumble(&mut self) {
        let many = self.many();
        while self.small_ones() > many.small + many.above {
            let pieces = &self.world.pieces;
            let may = |i: usize| {
                let p = &pieces[i];
                matches!(p.shape, Shape::Arm | Shape::Sleeve | Shape::Hand)
                    && !matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. })
                    && self.rested(i)
                    && self.homes.of(p.id).is_none()
                    // Nor one that is carried, or is to be.
                    && !out_of_it(p)
                    && !self.wanted(p.id)
            };
            let beside = |p: &Piece| self.world.players.iter().any(|s| s.pos.distance(p.pos) < CRUMBLE_CLEAR);
            let first = |&i: &usize| (beside(&pieces[i]), self.extra[i].loose_at, pieces[i].id);
            let Some(i) = (0..pieces.len()).filter(|&i| may(i)).min_by_key(first) else { return };
            self.turn_to_dust(i);
        }
    }

    fn turn_to_dust(&mut self, i: usize) {
        let p = self.world.pieces.swap_remove(i);
        self.extra.swap_remove(i);
        self.note_missing(p.origin, self.crumbled(p.origin).with(p.parts));
        self.events.push(Event::Crumbled { piece: p.id, pos: p.pos });
    }

    /// Never more pieces than there is room for: with one too many the arm or hand that has lain longest goes at once, however short a time that is. If
    /// there is another it is none that attacks, that is on its way or that somebody waits for. There always is one: torsos and legs are 96 at the most.
    pub(crate) fn keep_under_the_ceiling(&mut self) {
        while self.world.pieces.len() > CEILING {
            let pieces = &self.world.pieces;
            let busy = |p: &Piece| {
                matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. } | Mind::Held { .. } | Mind::Thrown { .. })
                    || self.homes.of(p.id).is_some()
                    || self.mend_of(p.id).is_some()
                    || self.wanted(p.id)
            };
            let arms = (0..pieces.len()).filter(|&i| matches!(pieces[i].shape, Shape::Arm | Shape::Sleeve | Shape::Hand));
            let first = |&i: &usize| (busy(&pieces[i]), self.extra[i].loose_at, pieces[i].id);
            let Some(i) = arms.min_by_key(first) else { return };
            self.turn_to_dust(i);
        }
    }

    /// What this one goes by: a leg does not get under a stall that has come down.
    fn grid_for(&self, shape: Shape) -> &Grid {
        if self.wide_for != 0 && is_big(shape) {
            &self.wide
        } else {
            &self.nav
        }
    }

    /// Where each samurai is who is here and on their feet, and somewhere far off for everybody else.
    pub(crate) fn standing(&self) -> [Vec2; MAX_PLAYERS] {
        let up = |k: usize| self.world.players.get(k).filter(|s| s.connected && !matches!(s.stance, Stance::Down { .. }));
        std::array::from_fn(|k| up(k).map_or(Vec2::splat(1e3), |s| s.pos))
    }

    /// Whether it can run straight there and keep clear of every samurai, or at least come no nearer than it is.
    fn sees_home(&self, p: &Piece, to: Vec2, samurai: &[Vec2; MAX_PLAYERS]) -> bool {
        let clear = |s: &Vec2| passes(p.pos, to, *s) >= (HOME_BERTH + 0.2).min(p.pos.distance(*s)) - 1e-3;
        samurai.iter().all(clear) && self.grid_for(p.shape).line_clear(p.pos, to)
    }

    /// Works out the way for one of those who need one, whoever has waited longest: one a tick, as they all have to be done again as the samurai moves.
    fn map_ways_home(&mut self) {
        let (tick, stalls, samurai) = (self.world.tick, self.wide_for, self.standing());
        let due = |r: &Runner| {
            let p = &self.world.pieces[self.at(r.part)?];
            let good = r.mapped.is_some_and(|m| {
                let old = tick - m.tick;
                let strayed = m.samurai.iter().zip(&samurai).any(|(then, now)| then.distance(*now) >= HOME_STRAY);
                let moved = m.home.distance(r.to) >= MEND_STRAY || strayed || m.stalls != stalls;
                // Pushed off it, or by now with room to keep further away.
                let wider = rings(p.pos, &samurai).iter().zip(&m.rings).any(|(now, then)| *now >= then + HOME_STRAY);
                let lost = !self.grid_for(p.shape).reachable(&r.way, p.pos) || wider;
                !(moved || lost && old >= NAV_REFRESH)
            });
            (p.mind == Mind::Roam && !good && !self.sees_home(p, r.to, &samurai)).then_some(r.mapped.map_or(0, |m| m.tick))
        };
        let all = self.homes.runners.iter().enumerate();
        let Some((_, n)) = all.filter_map(|(n, r)| Some((due(r)?, n))).min() else { return };
        let mut way = std::mem::take(&mut self.homes.runners[n].way);
        let r = &self.homes.runners[n];
        let Some(p) = self.world.pieces.iter().find(|p| p.id == r.part) else { return };
        let (grid, rings) = (self.grid_for(p.shape), rings(p.pos, &samurai));
        // One flood for all of them: it goes round each.
        let shut = |at: Vec2| samurai.iter().zip(&rings).any(|(s, ring)| at.distance(*s) < *ring);
        let there = grid.flood_to(r.to, p.pos, shut, &mut way);
        if !there {
            grid.flood_to(r.to, p.pos, |_| false, &mut way);
        }
        let mapped = Mapped { tick, home: r.to, samurai, stalls, rings, narrow: !there };
        let r = &mut self.homes.runners[n];
        (r.way, r.mapped) = (way, Some(mapped));
    }

    /// One tick of the way home, for the runner `n`, which is the piece `i`.
    pub(crate) fn run_home(&mut self, i: usize, n: usize) {
        let (p, r) = (&self.world.pieces[i], &self.homes.runners[n]);
        let (grid, samurai) = (self.grid_for(p.shape), self.standing());
        let beside = p.pos.distance(r.to) < radius_of(p.shape) + r.girth + 0.5 * MEND_REACH;
        let way = if beside {
            // Its home lies there, or is busy: it waits.
            Vec2::ZERO
        } else if self.sees_home(p, r.to, &samurai) {
            self.past(grid, p.pos, (r.to - p.pos).normalize_or_zero(), &samurai)
        } else {
            // Out of everybody's reach first, until it knows the way.
            let near = samurai.iter().map(|s| p.pos - *s).filter(|off| off.length() < HOME_BERTH);
            let out = near.map(|off| off.normalize_or_zero() * (HOME_BERTH - off.length())).sum::<Vec2>().normalize_or_zero();
            let on = r.mapped.and_then(|_| grid.downhill(&r.way, p.pos)).unwrap_or(out);
            if r.mapped.is_some_and(|m| m.narrow) {
                on
            } else {
                self.past(grid, p.pos, on, &samurai)
            }
        };
        let p = &mut self.world.pieces[i];
        p.vel = p.vel.lerp(way * HOME_SPEED, 1.0 - (-HOME_NIMBLE * DT).exp());
        if way != Vec2::ZERO {
            p.yaw = geom::turn_towards(p.yaw, yaw_of(way), 12.0 * DT);
            p.aim = p.yaw;
        }
    }

    /// The nearest way to `way` that keeps clear of every samurai, or gets clear. Where there is none, `way`.
    fn past(&self, grid: &Grid, at: Vec2, way: Vec2, samurai: &[Vec2; MAX_PLAYERS]) -> Vec2 {
        const STEP: f32 = 0.5;
        if way == Vec2::ZERO {
            return way;
        }
        let clear = |w: Vec2, s: Vec2| (at + w * STEP).distance(s) >= HOME_BERTH.min(at.distance(s) + 0.5 * STEP);
        let fine = |w: &Vec2| samurai.iter().all(|s| clear(*w, *s));
        if fine(&way) {
            return way;
        }
        // A little to one side, to the other, further to the one, and so on.
        let turned =
            (1..HOME_TURNS).map(|k| dir(yaw_of(way) + ((k + 1) / 2 * if k % 2 == 0 { 1 } else { -1 }) as f32 * TAU / HOME_TURNS as f32));
        let mut open = turned.filter(|w| grid.walkable(at + *w * STEP));
        open.find(fine).unwrap_or(way)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    /// Whoever is whole and is given an arm has not got up: its clocks run on, and so does the wait for somebody new. A torso that is given its legs has.
    /// The bruises stay either way.
    #[test]
    fn whoever_is_whole_does_not_count_anew() {
        let arm = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
        // Neither struck a moment ago but the body, or the part after it: the later blow is the one that counts.
        for (lacks, anew, struck) in [(arm, false, 0), (Parts::LEGS, true, 0), (arm, false, 850), (Parts::LEGS, true, 850)] {
            let mut s = Sim::new(RunConfig { seed: 1, scenario: Scenario::Run, ..RunConfig::default() });
            let at = vec2(20.0, 13.0);
            s.add_piece(ZombieKind::Shuffler, Parts::ALL.without(lacks), None, at, 1.0, Mind::Roam);
            s.add_piece(ZombieKind::Shuffler, lacks, Some(1), at + vec2(0.6, 0.0), 0.0, Mind::Roam);
            (s.world.tick, s.jam.fresh) = (900, 100);
            s.world.pieces[0].vel = vec2(1.0, 0.5);
            (s.extra[0].cooldown, s.extra[0].hit_at, s.extra[0].loose_at) = (0.7, 800, 700);
            s.extra[1].hit_at = struck;
            let was = s.world.pieces[0].clone();
            s.join(0, 1);
            let now = &s.world.pieces[0];
            assert_eq!((now.parts, now.shape, s.world.pieces.len()), (Parts::ALL, Shape::Whole, 1));
            assert_eq!(s.events, [Event::Joined { piece: 1 }]);
            assert_eq!(s.jam.fresh, if anew { 900 } else { 100 });
            assert_eq!((s.extra[0].cooldown, s.extra[0].hit_at), (if anew { 0.0 } else { 0.7 }, struck.max(800)));
            let same = (now.mind, now.vel, now.pos) == (was.mind, was.vel, was.pos);
            assert_eq!((same, matches!(now.mind, Mind::Tripped { .. })), (!anew, anew));
        }
    }

    /// Whatever is carried, about to be picked up, or waited for by whoever carries, is on no way home and nobody's home, and no part of a couple; and
    /// whoever is on its way home is no part of a couple either. In runs with two huggers, after every step.
    #[test]
    fn on_its_way_or_carried_or_spoken_for_never_two_of_them() {
        let (mut wanted, mut ways, mut couples) = (0, 0, 0);
        for (seed, place) in [(1u64, Place::Fair), (2, Place::Bath), (3, Place::Fair), (4, Place::Bath)] {
            let players = 1 + (seed as usize - 1) / 2;
            let mut s = Sim::new(RunConfig { seed, players: players as u8, place, scenario: Scenario::Run, ..RunConfig::default() });
            for gate in &crate::arena::Arena::of(place).spawns[..2] {
                s.spawn_zombie(ZombieKind::Hugger, gate.pos + gate.facing, 0.0);
            }
            let mut bots: Vec<_> = (0..players).map(|k| crate::bot::Bot::new(k, seed * 2 + k as u64, 20)).collect();
            while s.world.tick < 240 * TICK_HZ {
                s.world.players.iter_mut().for_each(|p| p.balance = 3);
                let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(&s.world)).collect();
                s.step(&inputs);
                for p in &s.world.pieces {
                    let carry = s.wanted(p.id) || matches!(p.mind, Mind::Held { .. });
                    let (off, home, couple) = (s.homes.of(p.id).is_some(), s.homes.awaits(p.id), s.mend_of(p.id).is_some());
                    let two = carry && (off || home || couple) || off && (home || couple);
                    assert!(
                        !two,
                        "{place:?} seed {seed} tick {}: {} carried {carry}, off {off}, home {home}, couple {couple}",
                        s.world.tick, p.id
                    );
                    (wanted, ways, couples) = (wanted + carry as usize, ways + off as usize, couples + couple as usize);
                }
            }
        }
        println!("ticks of being carried or wanted {wanted}, of running home {ways}, in couples {couples}");
        assert!(wanted > 300 && ways > 300 && couples > 300, "{wanted} {ways} {couples}");
    }
}
