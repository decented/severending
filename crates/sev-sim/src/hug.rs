//! Huggers: they pick up what is loose, carry it to another part of the same zombie and put the two together. Any hit makes them drop it.

use crate::arena::Arena;
use crate::cut::{radius_of, shape_of};
use crate::geom;
use crate::mind::out_of_it;
use crate::nav::Field;
use crate::stalls::is_big;
use crate::tune::*;
use crate::types::*;
use crate::Sim;
use glam::Vec2;

/// One hugger's business with one loose piece, whether it has it yet or is still on the way.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hug {
    hugger: PieceId,
    piece: PieceId,
    /// What it is taking it to, once it has it.
    other: Option<PieceId>,
    /// Seconds of picking up still to do.
    lift: f32,
    /// Seconds it has been putting its armful down on what that goes on to, 0 while it carries it.
    down: f32,
    /// Where the hugger is going.
    to: Vec2,
    /// Whether the way there has been worked out: not while it is in plain view.
    mapped: bool,
    /// Seconds before it has had enough of going after something.
    patience: f32,
}

/// On the floor and at rest: what is still flying or tumbling from a blow, or about to fall into the pool, can neither be picked up nor
/// joined on to.
pub(crate) fn settled(arena: &Arena, p: &Piece) -> bool {
    p.y < 0.05 && !matches!(p.mind, Mind::Tumble { .. }) && geom::pool_at(arena, p.pos).is_none()
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Hugs {
    slots: [Option<Hug>; HUGGERS],
    /// The way to where each is going.
    pub fields: [Field; HUGGERS],
}

impl Sim {
    /// Which errand a hugger is on, and where it leads.
    pub(crate) fn errand(&self, hugger: PieceId) -> Option<(usize, Vec2)> {
        self.hugs.slots.iter().enumerate().find_map(|(n, h)| h.filter(|h| h.hugger == hugger).map(|h| (n, h.to)))
    }

    /// Whether a hugger or a Lobber has this piece, or is coming for it.
    pub(crate) fn spoken_for(&self, piece: PieceId) -> bool {
        self.hugs.slots.iter().flatten().any(|h| h.piece == piece) || self.lobs.wants(piece)
    }

    /// Whether a hugger has this piece, is coming for it, or is taking something to it.
    pub(crate) fn hugged(&self, piece: PieceId) -> bool {
        self.hugs.slots.iter().flatten().any(|h| h.piece == piece || h.other == Some(piece))
    }

    /// The same, or a Lobber has it or is coming for it.
    pub(crate) fn wanted(&self, piece: PieceId) -> bool {
        self.hugged(piece) || self.lobs.wants(piece)
    }

    pub(crate) fn at(&self, id: PieceId) -> Option<usize> {
        self.world.pieces.iter().position(|p| p.id == id)
    }

    /// Lying about, and nobody else's business: not one of a couple, nor on its way home, nor anybody's home.
    pub(crate) fn loose(&self, p: &Piece) -> bool {
        let busy = self.mend_of(p.id).is_some() || self.homes.of(p.id).is_some() || self.homes.awaits(p.id);
        p.shape != Shape::Whole && !out_of_it(p) && !matches!(p.mind, Mind::Arrive { .. }) && !busy
    }

    /// Whether two loose pieces can be put together, either way round.
    fn pair(&self, a: &Piece, b: &Piece) -> bool {
        let apart = a.shape != Shape::Whole && b.shape != Shape::Whole;
        apart
            && (self.fits(a, b).is_some() || self.fits(b, a).is_some())
            && !self.one_hugger_too_many(a, b)
            && !self.one_lobber_too_many(a, b)
    }

    /// The nearest piece that would go on to this one: its own zombie's, unless a stranger's of the same kind is nearer.
    fn partner(&self, i: usize) -> Option<usize> {
        let a = &self.world.pieces[i];
        let far = |b: &Piece| b.pos.distance(a.pos) + if a.origin == b.origin { 0.0 } else { 0.05 };
        let others = self.world.pieces.iter().enumerate().filter(|(_, b)| self.loose(b) && !self.wanted(b.id) && self.pair(a, b));
        others.min_by(|x, y| far(x.1).total_cmp(&far(y.1))).map(|x| x.0)
    }

    pub(crate) fn step_hugs(&mut self) {
        for n in 0..HUGGERS {
            let Some(hug) = self.hugs.slots[n].take() else { continue };
            if let Some(hug) = self.step_hug(hug) {
                // The way there is worked out now and then, not with the ways to the samurai.
                let due = !hug.mapped || self.world.tick % NAV_REFRESH == 3 + 6 * n as u32;
                let grid = if self.wide_for != 0 { &self.wide } else { &self.nav };
                let sees = |h: usize| grid.line_clear(self.world.pieces[h].pos, hug.to);
                let mapped = due && !self.at(hug.hugger).is_some_and(sees);
                if mapped {
                    grid.flood(hug.to, &mut self.hugs.fields[n]);
                }
                self.hugs.slots[n] = Some(Hug { mapped: hug.mapped || mapped, ..hug });
            }
        }
        // Whatever is held with nobody to hold it falls.
        for i in 0..self.world.pieces.len() {
            let p = &self.world.pieces[i];
            if matches!(p.mind, Mind::Held { .. }) && !self.spoken_for(p.id) {
                self.drop_piece(i);
            }
        }
        if self.world.tick % NAV_REFRESH == 3 {
            self.look_for_errands();
        }
    }

    /// One tick of an errand. `None` once it is over.
    fn step_hug(&mut self, mut hug: Hug) -> Option<Hug> {
        let i = self.at(hug.piece)?;
        let held = matches!(self.world.pieces[i].mind, Mind::Held { by } if by == hug.hugger);
        let fit = |p: &Piece| {
            p.shape == Shape::Whole && !out_of_it(p) && !matches!(p.mind, Mind::Tumble { .. } | Mind::Tripped { .. } | Mind::Arrive { .. })
        };
        // Cut, batted or bowled over: it lets go.
        let Some(h) = self.at(hug.hugger).filter(|&h| fit(&self.world.pieces[h])) else {
            if held {
                self.drop_piece(i);
            }
            return None;
        };
        hug.patience -= DT;
        if hug.patience <= 0.0 {
            if held {
                self.drop_piece(i);
            }
            self.give_up(i, h);
            return None;
        }
        let hugger = &self.world.pieces[h];
        let (from, yaw, ready) = (hugger.pos, hugger.yaw, hugger.mind == Mind::Roam);
        if !held {
            let p = &self.world.pieces[i];
            if !self.loose(p) || self.partner(i).is_none() {
                return None;
            }
            hug.to = p.pos;
            if ready && settled(self.arena, p) && p.pos.distance(from) < RADIUS_BODY + radius_of(p.shape) + 0.3 {
                let p = &mut self.world.pieces[i];
                (p.mind, p.vel, p.vy) = (Mind::Held { by: hug.hugger }, Vec2::ZERO, 0.0);
                (hug.lift, hug.down, hug.patience) = (PICK_TIME, 0.0, HUG_PATIENCE);
                self.events.push(Event::Picked { by: hug.hugger, piece: hug.piece });
            }
            return Some(hug);
        }
        hug.lift = (hug.lift - DT).max(0.0);
        let Some(t) = self.partner(i) else {
            self.drop_piece(i);
            return None;
        };
        let target = &self.world.pieces[t];
        (hug.to, hug.other) = (target.pos, Some(target.id));
        let touch = RADIUS_BODY + radius_of(target.shape) + 0.4;
        let whole = shape_of(target.parts.with(self.world.pieces[i].parts)) == Shape::Whole;
        // Never one more on its feet than there may be: it waits, holding on, for as long as it takes.
        // In a night the gates come first.
        let kept = if self.config.scenario == Scenario::Night { self.expected().max(1) } else { 0 };
        let room = !whole || self.on_their_feet() < self.many().wholes - kept;
        if !room {
            hug.patience = HUG_PATIENCE;
        }
        // With everything ready it puts its armful down on the other, and they join where that is, or as near to it as a step. It goes on
        // after the other meanwhile: legs walk off as fast as it does, and would be out of its reach again.
        let there = ready && hug.lift <= 0.0 && room && settled(self.arena, target) && target.pos.distance(from) < touch;
        let armful = &self.world.pieces[i];
        let (at, apart, most) = (target.pos, armful.pos.distance(target.pos), CARRY_SPEED * DT);
        if there && apart <= CARRY_JOIN && armful.y < 0.05 {
            let (b, p) = if self.fits(target, armful).is_some() { (t, i) } else { (i, t) };
            let body = &mut self.world.pieces[b];
            (body.y, body.vy) = (0.0, 0.0);
            self.join(b, p);
            return None;
        }
        hug.down = if there { hug.down + DT } else { 0.0 };
        // Stuck behind something, it slips out of its arms.
        if armful.pos.distance(from) > CARRY_REACH || hug.down > CARRY_DOWN {
            self.drop_piece(i);
            self.give_up(i, h);
            return None;
        }
        // Up off the floor as it is picked up, and along in front, or as near to that as there is room. By a corner that place is now on one
        // side of it and now on the other: it is moved there round the corner, a little each tick, and never through a wall.
        let ground = self.ground();
        let p = &mut self.world.pieces[i];
        let up = 1.0 - hug.lift / PICK_TIME;
        let free = |at: Vec2| geom::collide_on(ground, at, radius_of(p.shape), false, is_big(p.shape));
        let way = if there { at - p.pos } else { (free(from + geom::dir(yaw) * CARRY_AHEAD) - p.pos) * up };
        let step = way.clamp_length_max(most);
        let next = free(p.pos + step);
        if next.distance(p.pos) < 2.0 * most {
            p.pos = next;
        }
        // Down evenly on the way to the other, and up again no faster than it was picked up.
        p.y = if there {
            p.y - (p.y * most / (apart - most).max(most)).min(most)
        } else {
            (p.y + HOLD_HEIGHT * DT / PICK_TIME).min(HOLD_HEIGHT * up)
        };
        p.yaw = yaw;
        Some(hug)
    }

    /// Whatever this hugger was about is over, and what it holds falls. For a blow that comes after the errands of the tick.
    pub(crate) fn let_go(&mut self, hugger: PieceId) {
        for n in 0..HUGGERS {
            let Some(hug) = self.hugs.slots[n].take_if(|h| h.hugger == hugger) else { continue };
            let held = |p: &Piece| p.id == hug.piece && matches!(p.mind, Mind::Held { by } if by == hugger);
            if let Some(i) = self.world.pieces.iter().position(held) {
                self.drop_piece(i);
            }
        }
        self.let_go_of_load(hugger);
    }

    pub(crate) fn drop_piece(&mut self, i: usize) {
        let ground = self.ground();
        let p = &mut self.world.pieces[i];
        p.pos = geom::collide_on(ground, p.pos, radius_of(p.shape), false, is_big(p.shape));
        p.vel = geom::dir(p.yaw) * 1.5;
        p.vy = 1.0;
        p.mind = Mind::Tumble { t: 0.0, total: BAT_TUMBLE };
    }

    fn look_for_errands(&mut self) {
        for n in 0..HUGGERS {
            if self.hugs.slots[n].is_some() {
                continue;
            }
            let free = |p: &&Piece| p.kind == ZombieKind::Hugger && p.shape == Shape::Whole && p.mind == Mind::Roam;
            let mut best: Option<(f32, Hug)> = None;
            let rested = |(h, p): &(usize, &Piece)| free(p) && !self.tired(*h) && self.errand(p.id).is_none();
            for (_, h) in self.world.pieces.iter().enumerate().filter(rested) {
                for (i, p) in self.world.pieces.iter().enumerate() {
                    let d = p.pos.distance(h.pos);
                    if d > HUG_FETCH || best.is_some_and(|b| d >= b.0) || !self.loose(p) || self.wanted(p.id) || self.tired(i) {
                        continue;
                    }
                    if self.partner(i).is_some() {
                        best = Some((
                            d,
                            Hug {
                                hugger: h.id,
                                piece: p.id,
                                other: None,
                                lift: 0.0,
                                down: 0.0,
                                to: p.pos,
                                mapped: false,
                                patience: HUG_PATIENCE,
                            },
                        ));
                    }
                }
            }
            let Some((_, hug)) = best else { return };
            self.hugs.slots[n] = Some(hug);
        }
    }
}
