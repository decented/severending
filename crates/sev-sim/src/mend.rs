//! What was cut apart finds another half and gets up once it is left alone, in every mode alike: legs of its own kind, arms and hands of any. A
//! stranger's part changes owners with the one of the same sort, so that the parts of each zombie, with what has crumbled of it, still make one whole.

use crate::cut::{radius_of, shape_of};
use crate::director::secs;
use crate::geom;
use crate::nav::Field;
use crate::stalls::is_big;
use crate::tune::*;
use crate::types::*;
use crate::{Extra, Sim};
use glam::Vec2;

/// Two pieces on their way to each other. The part does most of the walking.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mend {
    pub body: PieceId,
    pub part: PieceId,
    pub body_at: Vec2,
    pub part_at: Vec2,
    since: u32,
    /// Where the body was, and which stalls were down, when the way to it was worked out.
    mapped: Option<(Vec2, u8)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Mends {
    pub pairs: [Option<Mend>; MENDS],
    /// The way to each body.
    pub fields: [Field; MENDS],
}

/// What goes on to what, and how big a join that is.
const SEAMS: [(Parts, Parts, u8); 6] = {
    use Parts as P;
    [
        (P::HEAD_TORSO, P::LEGS, 0),
        (P::HEAD_TORSO, P::ARM_L, 1),
        (P::HEAD_TORSO, P::ARM_R, 1),
        (P::ARM_L, P::PALM_L, 2),
        (P::ARM_R, P::PALM_R, 2),
        (P::LEG_L, P::LEG_R, 0),
    ]
};

/// Everything that would go straight on to a body with these parts.
fn wanted(body: Parts) -> u16 {
    SEAMS.iter().filter(|s| body.has(s.0)).fold(0, |all, s| all | s.1 .0) & !body.0
}

/// Whether `part` is of a sort that goes straight on to `body`: legs and arms to a torso, a hand to its arm, one leg to the other. Gives how big a
/// join that is, 0 the biggest. Arms and hands of every kind of zombie will do, but legs only of its own.
fn seam(body: &Piece, part: &Piece) -> Option<u8> {
    let alike = body.kind == part.kind || !part.parts.singly().any(Parts::LEGS.singly());
    // One that is on its feet has better things to do. And an arm with its hand on fits itself: it takes two.
    let possible = alike && body.id != part.id && body.shape != Shape::Whole && body.parts.0 & part.parts.0 == 0;
    SEAMS.iter().filter(|_| possible).find(|s| body.parts.has(s.0) && part.parts.has(s.1)).map(|s| s.2)
}

/// A piece's own other half comes before a stranger's that is as near.
fn stranger(body: &Piece, part: &Piece) -> f32 {
    if body.origin == part.origin {
        0.0
    } else {
        0.05
    }
}

impl Mend {
    fn new(body: &Piece, part: &Piece, since: u32) -> Mend {
        Mend { body: body.id, part: part.id, body_at: body.pos, part_at: part.pos, since, mapped: None }
    }
}

impl Sim {
    /// Which couple a piece belongs to, if any.
    pub(crate) fn mend_of(&self, id: PieceId) -> Option<usize> {
        self.mends.pairs.iter().position(|m| m.is_some_and(|m| m.body == id || m.part == id))
    }

    /// Whether these two can be put together, and how big a join it is. There is always something to give a stranger in exchange: whatever the body lacks
    /// lies about somewhere, or has crumbled.
    pub(crate) fn fits(&self, body: &Piece, part: &Piece) -> Option<u8> {
        seam(body, part)
    }

    /// How many huggers are on their feet.
    pub(crate) fn huggers_up(&self) -> usize {
        self.world.pieces.iter().filter(|p| p.kind == ZombieKind::Hugger && p.shape == Shape::Whole).count()
    }

    /// Whether these two would make one more hugger on its feet than there may be.
    pub(crate) fn one_hugger_too_many(&self, a: &Piece, b: &Piece) -> bool {
        a.kind == ZombieKind::Hugger && shape_of(a.parts.with(b.parts)) == Shape::Whole && self.huggers_up() >= HUGGERS
    }

    /// The same for Rammers.
    pub(crate) fn one_rammer_too_many(&self, a: &Piece, b: &Piece) -> bool {
        a.kind == ZombieKind::Rammer && shape_of(a.parts.with(b.parts)) == Shape::Whole && self.rammers_up() >= self.many().rammers
    }

    /// The same for Lobbers.
    pub(crate) fn one_lobber_too_many(&self, a: &Piece, b: &Piece) -> bool {
        a.kind == ZombieKind::Lobber && shape_of(a.parts.with(b.parts)) == Shape::Whole && self.lobbers_up() >= self.lobbers_most()
    }

    /// How near the nearest samurai on their feet is.
    pub(crate) fn danger(&self, at: Vec2) -> f32 {
        let standing = self.world.players.iter().filter(|s| s.connected && !matches!(s.stance, Stance::Down { .. }));
        standing.map(|s| s.pos.distance(at)).fold(f32::MAX, f32::min)
    }

    /// The tick a blow last landed on a piece, 0 if none has.
    fn hit_at(&self, i: usize) -> u32 {
        self.extra[i].hit_at
    }

    pub(crate) fn step_mends(&mut self) {
        // The stress scene keeps its load.
        if self.config.scenario == Scenario::Stress {
            return;
        }
        let tick = self.world.tick;
        for n in 0..MENDS {
            let Some(mut m) = self.mends.pairs[n].take() else { continue };
            let (Some(b), Some(p)) = (self.at(m.body), self.at(m.part)) else { continue };
            let (body, part) = (&self.world.pieces[b], &self.world.pieces[p]);
            if self.fits(body, part).is_none() || tick - m.since > secs(MEND_PATIENCE) {
                self.give_up(b, p);
                continue;
            }
            let scared = self.danger(body.pos) < REUNITE_SCARE || self.danger(part.pos) < REUNITE_SCARE;
            let struck = self.hit_at(b) > m.since || self.hit_at(p) > m.since;
            // Nor do they stand about holding a place while there is no room to get up.
            if scared || struck || !self.room_to_stand(b, p, self.on_their_feet()) {
                continue;
            }
            let touch = radius_of(body.shape) + radius_of(part.shape) + MEND_REACH;
            let calm = |p: &Piece| p.mind == Mind::Roam && p.y < 0.05;
            if calm(body) && calm(part) && body.pos.distance(part.pos) < touch && self.unhit(b) && self.unhit(p) {
                self.join(b, p);
                continue;
            }
            (m.body_at, m.part_at) = (body.pos, part.pos);
            // Who can see the other needs no map, and one that has been made will do for as long as the body and the stalls stay where they are.
            let grid = if self.wide_for != 0 && is_big(part.shape) { &self.wide } else { &self.nav };
            let good = m.mapped.is_some_and(|(at, stalls)| at.distance(m.body_at) < MEND_STRAY && stalls == self.wide_for);
            if (tick + n as u32).is_multiple_of(3) && !good && !grid.line_clear(m.part_at, m.body_at) {
                grid.flood(m.body_at, &mut self.mends.fields[n]);
                m.mapped = Some((m.body_at, self.wide_for));
            }
            self.mends.pairs[n] = Some(m);
        }
        if tick % MEND_LOOK == MEND_LOOK / 2 && self.mends.pairs.iter().any(Option::is_none) {
            // With nobody on their feet halves need not be as far from everybody: else nobody might get up.
            let bare = || (self.on_their_feet() == 0).then(|| self.best_left_alone(BARE_FROM)).flatten();
            let found = self.best_left_alone(ALONE_FROM).or_else(bare);
            if let Some(free) = self.mends.pairs.iter_mut().find(|m| m.is_none()) {
                *free = found;
            }
        }
    }

    /// Whether there is a place for one more on its feet, if that is what these two would make: that alone decides who gets up.
    pub(crate) fn room_to_stand(&self, b: usize, p: usize, up: usize) -> bool {
        let (body, part) = (&self.world.pieces[b], &self.world.pieces[p]);
        let too_many =
            || self.one_hugger_too_many(body, part) || self.one_rammer_too_many(body, part) || self.one_lobber_too_many(body, part);
        shape_of(body.parts.with(part.parts)) != Shape::Whole || up < self.many().wholes && !too_many()
    }

    /// Free to go looking for another half.
    pub(crate) fn at_leisure(&self, i: usize) -> bool {
        let p = &self.world.pieces[i];
        matches!(p.mind, Mind::Roam | Mind::Tumble { .. } | Mind::Recover { .. })
            && !self.tired(i)
            && self.mend_of(p.id).is_none()
            && self.homes.of(p.id).is_none()
            && !self.wanted(p.id)
    }

    /// Whether it has just given up on something.
    pub(crate) fn tired(&self, i: usize) -> bool {
        self.world.tick < self.extra[i].tired_till
    }

    /// Two who could not get together fight on for a while and then try others first: else they would set off again at once, for ever, and
    /// hold a place that others could use.
    pub(crate) fn give_up(&mut self, a: usize, b: usize) {
        let till = self.world.tick + secs(MEND_REST);
        (self.extra[a].tired_till, self.extra[a].gave_up_on) = (till, self.world.pieces[b].id);
        (self.extra[b].tired_till, self.extra[b].gave_up_on) = (till, self.world.pieces[a].id);
    }

    /// Whether these two have not long ago given up on each other.
    pub(crate) fn fell_out(&self, a: usize, b: usize) -> bool {
        let with = |a: usize, b: usize| {
            let e = &self.extra[a];
            e.gave_up_on == self.world.pieces[b].id && self.world.tick < e.tired_till + secs(MEND_GRUDGE)
        };
        with(a, b) || with(b, a)
    }

    /// Whether nobody has struck it for a while.
    fn unhit(&self, i: usize) -> bool {
        self.hit_at(i) == 0 || self.world.tick - self.hit_at(i) >= secs(UNHIT_FOR)
    }

    /// The next two to get together of those who have nobody within `from` metres: the biggest join first, then the nearest, a piece's own before a
    /// stranger's that is no nearer. Nearer than `ALONE_FROM` only two who make one that stands.
    fn best_left_alone(&self, from: f32) -> Option<Mend> {
        let now = self.world.tick;
        // They set off as soon as nobody is near, and wait for each other's bruises to pass once they have met.
        let alone = |(i, p): &(usize, &Piece)| p.shape != Shape::Whole && self.at_leisure(*i) && self.danger(p.pos) >= from;
        let mut left = [None; CEILING];
        for (slot, found) in left.iter_mut().zip(self.world.pieces.iter().enumerate().filter(alone)) {
            *slot = Some(found);
        }
        let up = self.on_their_feet();
        // The cheapest questions first: this is asked of every two there are, ten times a second.
        let mut best: Option<((u8, f32), Mend)> = None;
        for (b, body) in left.iter().map_while(|p| *p) {
            let wanted = wanted(body.parts);
            if wanted == 0 {
                continue;
            }
            for (p, part) in left.iter().map_while(|p| *p) {
                let no_use = part.parts.0 & wanted == 0;
                let no_use = no_use || from < ALONE_FROM && shape_of(body.parts.with(part.parts)) != Shape::Whole;
                if no_use || body.pos.distance_squared(part.pos) > REUNITE_SEEK * REUNITE_SEEK {
                    continue;
                }
                let Some(rank) = seam(body, part) else { continue };
                let key = (rank, body.pos.distance(part.pos) + stranger(body, part));
                let better = best.is_none_or(|b| key.0 < b.0 .0 || key.0 == b.0 .0 && key.1 < b.0 .1);
                if better && self.room_to_stand(b, p, up) && !self.fell_out(b, p) {
                    best = Some((key, Mend::new(body, part, now)));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// On paper: the part becomes the body's own, and its old zombie gets for it whatever the body's has of the same sort lying about, in one piece
    /// or in two, or the note that it has crumbled. If one of them is an arm with its hand and the other without, the hands change over as well.
    pub(crate) fn exchange(&mut self, body: usize, part: usize) {
        let pieces = &mut self.world.pieces;
        let (ours, theirs) = (pieces[body].origin, pieces[part].origin);
        let mut sort = pieces[part].parts.singly();
        loop {
            let of_both = pieces.iter().enumerate().filter(|(i, q)| *i != body && (q.origin == ours || q.origin == theirs));
            let more = of_both.map(|(_, q)| q.parts.singly()).filter(|q| q.any(sort)).fold(sort, Parts::with);
            if more == sort {
                break;
            }
            sort = more;
        }
        debug_assert!(!pieces[body].parts.singly().any(sort));
        for (i, q) in pieces.iter_mut().enumerate() {
            if i != body && q.parts.singly().any(sort) {
                q.origin = match q.origin {
                    o if o == ours => theirs,
                    o if o == theirs => ours,
                    o => o,
                };
            }
        }
        let (a, b) = (self.crumbled(ours), self.crumbled(theirs));
        let swapped = |own: Parts, other: Parts| own.without(sort).with(Parts(other.0 & sort.0));
        if a.with(b).any(sort) {
            self.note_missing(ours, swapped(a, b));
            self.note_missing(theirs, swapped(b, a));
        }
    }

    /// What has crumbled of the zombie of this name. With its pieces it always makes one whole. For tools and tests.
    pub fn crumbled(&self, origin: PieceId) -> Parts {
        self.missing.iter().find(|m| m.0 == origin).map_or(Parts::default(), |m| m.1)
    }

    pub(crate) fn note_missing(&mut self, origin: PieceId, parts: Parts) {
        match self.missing.iter_mut().find(|m| m.0 == origin) {
            Some(m) => m.1 = parts,
            None => self.missing.push((origin, parts)),
        }
    }

    pub(crate) fn join(&mut self, b: usize, p: usize) {
        let (part, theirs) = (self.world.pieces[p].parts, self.world.pieces[p].origin);
        let their_legs = self.world.pieces[p].legs;
        let ours = self.world.pieces[b].origin;
        if ours != theirs {
            self.exchange(b, p);
        }
        // Whoever carries a part, and a part that comes home, ask nobody about bruises. They stay, or what has just been put together would go on by
        // itself too soon after a blow.
        let bruise = if self.unhit(b) && self.unhit(p) { 0 } else { self.hit_at(b).max(self.hit_at(p)) };
        let ground = self.ground();
        let body = &mut self.world.pieces[b];
        body.parts = body.parts.with(part).tidy();
        if part.any(Parts::LEGS.with(Parts::LEG_L).with(Parts::LEG_R)) {
            body.legs = their_legs;
        }
        body.settle();
        // Whoever is on its feet already only gets its arm or hand, as it walks, with the bruise that has: nobody has got up.
        if body.shape == Shape::Whole {
            self.extra[b].hit_at = self.extra[b].hit_at.max(bruise);
            self.events.push(Event::Joined { piece: body.id });
            self.world.pieces.swap_remove(p);
            self.extra.swap_remove(p);
            return;
        }
        body.shape = shape_of(body.parts);
        body.vel = Vec2::ZERO;
        body.pos = geom::collide_on(ground, body.pos, radius_of(body.shape), false, is_big(body.shape));
        body.mind = if body.shape == Shape::Whole {
            // Lying there already: only the getting up is left.
            Mind::Tripped { t: MEND_LYING, total: TRIP_TIME }
        } else {
            Mind::Tumble { t: 0.0, total: MEND_TUMBLE }
        };
        // When it last threw is not forgotten over that.
        let Extra { loose_at, threw_at, .. } = self.extra[b];
        self.extra[b] = Extra { hit_at: bruise, loose_at, threw_at, ..Extra::default() };
        let (id, up) = (body.id, body.shape == Shape::Whole);
        if up {
            self.jam.fresh = self.world.tick;
        }
        self.events.push(Event::Joined { piece: id });
        self.world.pieces.swap_remove(p);
        self.extra.swap_remove(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::Bot;
    use glam::vec2;

    /// How near anybody standing was to these two as it was decided. After that they may still have been put aside to where there is room, in the same
    /// tick, so it is asked of where they stood before that.
    fn as_it_was_decided(m: &Mend, standing: impl Iterator<Item = Vec2>) -> f32 {
        standing.map(|at| at.distance(m.body_at).min(at.distance(m.part_at))).fold(f32::MAX, f32::min)
    }

    /// Where somebody has been put aside to counts neither for them nor against them.
    #[test]
    fn who_was_put_aside_is_no_nearer_than_they_were() {
        let (body_at, part_at) = (vec2(0.0, 0.0), vec2(-1.0, 0.0));
        let m = Mend { body: 1, part: 2, body_at, part_at, since: 0, mapped: None };
        let near = |all: &[Vec2]| as_it_was_decided(&m, all.iter().copied());
        // Too near before is too near, though they end far enough off.
        let (before, after) = (vec2(4.9, 0.0), vec2(5.2, 0.0));
        assert!(near(&[before]) < REUNITE_SCARE && near(&[after]) >= REUNITE_SCARE);
        // Far enough before is far enough, though they end too near.
        let (before, after) = (vec2(5.0, 0.0), vec2(4.9, 0.0));
        assert!(near(&[before]) >= REUNITE_SCARE && near(&[after]) < REUNITE_SCARE);
        assert!(near(&[vec2(9.0, 0.0), vec2(4.9, 0.0)]) < REUNITE_SCARE);
    }

    /// Whole nights with everything going on at once: nobody is ever promised twice, and nobody waits for ever. No two set off with anybody
    /// standing within 9 m of either, 6 m with nobody up, nor go on with one within 5 m or after a blow.
    #[test]
    fn nobody_is_in_two_couples_or_in_one_and_a_huggers_arms() {
        let mut most = 0;
        let nights =
            [Place::Bath, Place::Fair].into_iter().flat_map(|place| (1..=4u8).map(move |players| (place, players, players as u64)));
        for (place, players, seed) in nights {
            let mut s = Sim::new(RunConfig { seed, players, scenario: Scenario::Night, place, ..RunConfig::default() });
            let mut bots: Vec<Bot> = (0..players as usize).map(|k| Bot::new(k, seed * 2 + k as u64, 20)).collect();
            while s.world.over.is_none() {
                let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
                let bare = s.on_their_feet() == 0;
                let up: Vec<bool> = s.world.players.iter().map(|s| s.connected && !matches!(s.stance, Stance::Down { .. })).collect();
                s.step(&inputs);
                for m in s.mends.pairs.iter().flatten() {
                    // Where the two were as it was decided, and who was standing then.
                    let standing = s.before_room.iter().zip(&up).filter(|p| *p.1).map(|p| *p.0);
                    let near = as_it_was_decided(m, standing);
                    let from = if bare || s.on_their_feet() == 0 { BARE_FROM } else { ALONE_FROM };
                    let least = if m.since == s.world.tick { from } else { REUNITE_SCARE };
                    assert!(near >= least, "{place:?} {players}, tick {}: {near} m from {m:?}", s.world.tick);
                    let struck = |id| s.extra[s.world.pieces.iter().position(|p| p.id == id).unwrap()].hit_at;
                    assert!(struck(m.body).max(struck(m.part)) <= m.since, "struck and still on their way: {m:?}");
                }
                let mut seen: Vec<PieceId> = Vec::new();
                for m in s.mends.pairs.iter().flatten() {
                    for id in [m.body, m.part] {
                        assert!(!seen.contains(&id), "{id} is promised twice");
                        seen.push(id);
                        assert!(!s.wanted(id), "{id} is a hugger's business");
                        let p = s.world.pieces.iter().find(|p| p.id == id).expect("a couple of nobody");
                        assert!(p.shape != Shape::Whole && !matches!(p.mind, Mind::Held { .. }), "{p:?}");
                    }
                    assert!(s.world.tick - m.since <= secs(MEND_PATIENCE));
                }
                most = most.max(seen.len() / 2);
            }
        }
        assert!(most > 3, "never more than {most} couples");
    }

    /// Two who have met and find no place to get up go back to the fight instead of standing about.
    #[test]
    fn without_a_place_to_stand_a_couple_breaks_up() {
        for (players, most) in [(1, 12), (2, 16), (3, 20), (4, 20)] {
            let mut s = Sim::new(RunConfig { seed: 1, players, scenario: Scenario::Night, ..RunConfig::default() });
            let frozen = Mind::Recover { t: 0.0, total: 1e9 };
            for i in 0..most {
                s.add_piece(ZombieKind::Boxer, Parts::ALL, None, vec2(16.0, -6.0 + i as f32 * 0.7), 0.0, frozen);
            }
            let at = vec2(-6.0, 2.0);
            let body = s.add_piece(ZombieKind::Boxer, Parts::ALL.without(Parts::LEGS), None, at, 0.0, Mind::Roam);
            s.add_piece(ZombieKind::Boxer, Parts::LEGS, Some(body), at + vec2(2.0, 0.0), 0.0, Mind::Roam);
            let n = s.world.pieces.len();
            s.mends.pairs[0] = Some(Mend::new(&s.world.pieces[n - 2], &s.world.pieces[n - 1], 0));
            for _ in 0..4 * TICK_HZ {
                for p in &mut s.world.players {
                    // Near enough that they do not set off again, and not so near that this is what parts them.
                    (p.pos, p.shield) = (vec2(-6.0, 9.0), 1.0);
                }
                s.step(&[]);
            }
            assert!(s.mends.pairs.iter().all(Option::is_none), "they are still standing there");
            assert!(s.world.pieces.iter().any(|p| p.id == body && p.shape == Shape::Upper));
        }
    }

    /// A hugger does not ask about bruises. They stay on what it has put together.
    #[test]
    fn what_a_hugger_puts_together_keeps_its_bruises() {
        for scenario in [Scenario::Night, Scenario::Run] {
            let mut s = Sim::new(RunConfig { seed: 1, players: 2, scenario, ..RunConfig::default() });
            let frozen = Mind::Recover { t: 0.0, total: 1e9 };
            for i in 0..88 {
                let at = vec2(-9.0 + (i % 12) as f32 * 1.5, -4.0 + (i / 12) as f32);
                s.add_piece(ZombieKind::Boxer, Parts::LEGS, None, at, 0.0, frozen);
            }
            let body = s.add_piece(ZombieKind::Boxer, Parts::ALL.without(Parts::LEGS), None, vec2(16.0, 2.0), 0.0, frozen);
            s.add_piece(ZombieKind::Boxer, Parts::LEGS, Some(body), vec2(16.5, 2.0), 0.0, frozen);
            (0..3 * TICK_HZ).for_each(|_| s.step(&[]));
            let at = |s: &Sim, id| s.world.pieces.iter().position(|p| p.id == id).unwrap();
            let (b, p) = (at(&s, body), s.world.pieces.iter().position(|p| p.origin == body && p.id != body).unwrap());
            assert!(s.unhit(b) && s.unhit(p));
            s.extra[b].hit_at = s.world.tick;
            s.join(b, p);
            let b = at(&s, body);
            assert!(!s.unhit(b), "{scenario:?}: joined, and as good as new");
        }
    }

    /// While nobody at all is on their feet, a body and legs set off for each other from 6 m from the samurai. With somebody standing it is 9 m, and nearer
    /// than 6 m they never do. An arm waits for the 9 m in any case.
    #[test]
    fn with_nobody_standing_halves_set_off_from_six_metres() {
        let halves = (Parts::ALL.without(Parts::LEGS), Parts::LEGS);
        let whole_arm = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
        let arm = (Parts::ALL.without(whole_arm).without(Parts::LEGS), whole_arm);
        for (off, stands, two, go) in [
            (7.0, false, halves, true),
            (7.0, true, halves, false),
            (5.6, false, halves, false),
            (9.8, true, halves, true),
            (7.0, false, arm, false),
            (9.8, false, arm, true),
        ] {
            let mut s = Sim::new(RunConfig { scenario: Scenario::Run, ..RunConfig::default() });
            let me = vec2(0.0, 3.0);
            s.world.players[0].pos = me;
            let still = Mind::Recover { t: 0.0, total: 1e9 };
            for (k, parts) in [two.0, two.1].into_iter().enumerate() {
                let at = me + vec2(k as f32 * 0.9 - 0.45, off);
                s.add_piece(ZombieKind::Shuffler, parts, (k == 1).then_some(s.world.pieces.first().map_or(0, |p| p.id)), at, 0.0, still);
            }
            if stands {
                s.add_piece(ZombieKind::Shuffler, Parts::ALL, None, vec2(-15.0, -13.0), 0.0, still);
            }
            for _ in 0..2 * MEND_LOOK {
                s.world.players[0].pos = me;
                s.step(&[]);
            }
            let gone = s.mends.pairs.iter().any(Option::is_some);
            assert_eq!(gone, go, "{off} m away, somebody stands: {stands}, {:?} and {:?}", two.0, two.1);
        }
    }
}
