//! The Lobber: it goes for arms and hands that lie about, holds one, and throws it in a high arc at the spot where somebody stands as it winds up. The
//! circle on the floor says where that is, from the first tick of the wind-up until the part is down. Any blow makes it let go.

use crate::cut::radius_of;
use crate::director::secs;
use crate::geom::{self, dir, yaw_of};
use crate::hug::settled;
use crate::mind::{out_of_it, ticks_left, walk_speed};
use crate::nav::Field;
use crate::tune::*;
use crate::types::*;
use crate::way::ticks;
use crate::Sim;
use glam::Vec2;

/// Where something thrown will come down, in which tick, and at whom it was meant.
#[derive(Clone, Copy, Debug)]
struct Spot {
    at: Vec2,
    lands: u32,
    target: u8,
}

/// One Lobber's business with one arm or hand, whether it has it yet or is still on the way.
#[derive(Clone, Copy, Debug)]
struct Lob {
    lobber: PieceId,
    piece: PieceId,
    /// Since when it has been about this.
    since: u32,
    held: bool,
    /// Seconds of picking up still to do.
    lift: f32,
    /// Seconds before it has had enough of going after it.
    patience: f32,
    /// For how long it has stepped back from somebody near it.
    back: f32,
    /// Where it is going, and whether the way there has been worked out: not while that is in plain view.
    to: Vec2,
    mapped: bool,
    /// The circle, while it winds up.
    spot: Option<Spot>,
}

/// A part in the air.
#[derive(Clone, Copy, Debug)]
struct Flight {
    piece: PieceId,
    from: Vec2,
    spot: Spot,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Lobs {
    slots: [Option<Lob>; LOBBERS_MOST],
    /// The way to where each is going.
    pub fields: [Field; LOBBERS_MOST],
    air: [Option<Flight>; LOBBERS_MOST],
}

/// Where a part that is thrown from `from` to `spot` is once it has this share of its time in the air behind it, and how high: evenly on over the ground,
/// and up and down as if it fell. It hangs on nothing else, so a guest knows it as well.
pub fn arc(from: Vec2, spot: Vec2, share: f32) -> (Vec2, f32) {
    let share = share.clamp(0.0, 1.0);
    // Out of the hand and up to `THROW_TOP`: this much above the straight way down from the hand.
    let rise = THROW_TOP - 0.5 * HOLD_HEIGHT;
    (from.lerp(spot, share), HOLD_HEIGHT * (1.0 - share) + 4.0 * rise * share * (1.0 - share))
}

/// Ticks in the air.
pub fn air_ticks() -> u32 {
    ticks(THROW_AIR)
}

/// What a Lobber picks up.
fn is_load(p: &Piece) -> bool {
    matches!(p.shape, Shape::Arm | Shape::Sleeve | Shape::Hand)
}

/// Up and about, and with an arm to pick something up with.
fn is_able(p: &Piece) -> bool {
    let armed = p.parts.has(Parts::HEAD_TORSO) && p.parts.any(Parts::ARM_L.with(Parts::ARM_R));
    let up = matches!(p.mind, Mind::Roam | Mind::Recover { .. } | Mind::WindUp { attack: AttackKind::Throw, .. });
    p.kind == ZombieKind::Lobber && armed && up
}

impl Lobs {
    /// Which errand this Lobber is on.
    pub fn of(&self, lobber: PieceId) -> Option<usize> {
        self.slots.iter().position(|l| l.is_some_and(|l| l.lobber == lobber))
    }

    /// Whether one has this piece, or is coming for it.
    pub fn wants(&self, piece: PieceId) -> bool {
        self.slots.iter().flatten().any(|l| l.piece == piece)
    }

    /// Where this Lobber's throw is meant to come down, while it winds up.
    pub fn meant(&self, lobber: PieceId) -> Option<Vec2> {
        self.slots.iter().flatten().find(|l| l.lobber == lobber)?.spot.map(|s| s.at)
    }

    fn spots(&self) -> impl Iterator<Item = (PieceId, Spot)> + '_ {
        let winding = self.slots.iter().flatten().filter_map(|l| Some((l.piece, l.spot?)));
        winding.chain(self.air.iter().flatten().map(|f| (f.piece, f.spot)))
    }

    /// The circle of this part, which somebody is about to throw or has thrown, and the tick in which it comes down.
    pub fn circle(&self, piece: PieceId) -> Option<(Vec2, u32)> {
        self.spots().find(|s| s.0 == piece).map(|s| (s.1.at, s.1.lands))
    }

    /// This Lobber goes on winding up for so many ticks longer: what it throws comes down as much later.
    pub fn put_off(&mut self, lobber: PieceId, by: u32) {
        if let Some(spot) = self.slots.iter_mut().flatten().find(|l| l.lobber == lobber).and_then(|l| l.spot.as_mut()) {
            spot.lands += by;
        }
    }

    /// The middles of all of them.
    pub fn circles(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.spots().map(|s| s.1.at)
    }
}

impl Sim {
    /// Every Lobber that is after something or has it, and what that is.
    pub fn loads(&self) -> impl Iterator<Item = (PieceId, PieceId)> + '_ {
        self.lobs.slots.iter().flatten().map(|l| (l.lobber, l.piece))
    }

    /// How many Lobbers are on their feet, and how many there may be there, may have a load, and circles, for as many samurai as are here.
    pub(crate) fn lobbers_up(&self) -> usize {
        self.world.pieces.iter().filter(|p| p.kind == ZombieKind::Lobber && p.shape == Shape::Whole).count()
    }

    pub(crate) fn lobbers_most(&self) -> usize {
        LOBBERS[self.world.players.iter().filter(|s| s.connected).count().clamp(1, MAX_PLAYERS) - 1]
    }

    /// Whether somebody is fetching or carrying something.
    pub(crate) fn has_errand(&self, id: PieceId) -> bool {
        self.errand(id).is_some() || self.lobs.of(id).is_some()
    }

    pub(crate) fn step_lobs(&mut self) {
        for n in 0..LOBBERS_MOST {
            let Some(lob) = self.lobs.slots[n].take() else { continue };
            let Some(mut lob) = self.step_lob(lob) else { continue };
            let due = !lob.held && (!lob.mapped || self.world.tick % NAV_REFRESH == 2 + 6 * n as u32);
            if due {
                let grid = if self.wide_for != 0 { &self.wide } else { &self.nav };
                let sees = self.at(lob.lobber).is_some_and(|h| grid.line_clear(self.world.pieces[h].pos, lob.to));
                if !sees {
                    grid.flood(lob.to, &mut self.lobs.fields[n]);
                    lob.mapped = true;
                }
            }
            self.lobs.slots[n] = Some(lob);
        }
        // Whoever winds up with nothing in its hand any more, for what it had has gone to dust, leaves it at that.
        for p in &mut self.world.pieces {
            if matches!(p.mind, Mind::WindUp { attack: AttackKind::Throw, .. }) && self.lobs.of(p.id).is_none() {
                p.mind = Mind::Roam;
            }
        }
        if self.world.tick % NAV_REFRESH == 9 {
            self.look_for_loads();
        }
    }

    /// One tick of an errand. `None` once it is over.
    fn step_lob(&mut self, mut lob: Lob) -> Option<Lob> {
        let i = self.at(lob.piece)?;
        let held = matches!(self.world.pieces[i].mind, Mind::Held { by } if by == lob.lobber);
        // Struck, bowled over, or off to its other half: it lets go.
        let fit = |&h: &usize| {
            let p = &self.world.pieces[h];
            is_able(p) && self.extra[h].hit_at <= lob.since && self.mend_of(p.id).is_none()
        };
        let Some(h) = self.at(lob.lobber).filter(fit) else {
            if held {
                self.drop_load(i);
            }
            return None;
        };
        let lobber = &self.world.pieces[h];
        let (from, yaw, ready) = (lobber.pos, lobber.yaw, lobber.mind == Mind::Roam);
        if !lob.held {
            let p = &self.world.pieces[i];
            // Somebody else has it, or it is no arm or hand any more.
            if !is_load(p) || !self.loose(p) || self.hugged(p.id) {
                return None;
            }
            lob.patience -= DT;
            if lob.patience <= 0.0 {
                self.give_up(i, h);
                return None;
            }
            lob.to = p.pos;
            let calm = settled(self.arena, p) && !matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. });
            if ready && calm && p.pos.distance(from) < RADIUS_BODY + radius_of(p.shape) + 0.3 {
                let p = &mut self.world.pieces[i];
                (p.mind, p.vel, p.vy) = (Mind::Held { by: lob.lobber }, Vec2::ZERO, 0.0);
                // What once flew off a Rammer does so no more.
                self.extra[i].flung_at = 0;
                (lob.held, lob.lift) = (true, LOB_PICK);
                self.events.push(Event::Picked { by: lob.lobber, piece: lob.piece });
            }
            return Some(lob);
        }
        if !held {
            return None;
        }
        lob.lift = (lob.lift - DT).max(0.0);
        // Too near for a throw, and not far enough off for good.
        let near = self.danger(from);
        if ready && near < THROW_FROM {
            lob.back += DT;
        } else if near > THROW_FROM + 0.5 {
            lob.back = 0.0;
        }
        if ready && lob.back > LOB_BACK {
            self.drop_load(i);
            self.extra[h].tired_till = self.world.tick + secs(LOB_SWATS);
            return None;
        }
        // Up off the floor and along in front, or as near to that as there is room, as with a hugger.
        let (ground, most) = (self.ground(), CARRY_SPEED * DT);
        let p = &mut self.world.pieces[i];
        let free = |at: Vec2| geom::collide_on(ground, at, radius_of(p.shape), false, false);
        let up = 1.0 - lob.lift / LOB_PICK;
        let next = free(p.pos + ((free(from + dir(yaw) * CARRY_AHEAD) - p.pos) * up).clamp_length_max(most));
        if next.distance(p.pos) < 2.0 * most {
            p.pos = next;
        }
        (p.y, p.yaw) = ((p.y + HOLD_HEIGHT * DT / LOB_PICK).min(HOLD_HEIGHT * up), yaw);
        // Stuck behind something, it slips out of its hand.
        if p.pos.distance(from) > CARRY_REACH {
            self.drop_load(i);
            return None;
        }
        Some(lob)
    }

    /// It falls where it is, and has lain there since now.
    fn drop_load(&mut self, i: usize) {
        self.drop_piece(i);
        self.extra[i].loose_at = self.world.tick;
    }

    /// Whatever this Lobber was about is over, and what it holds falls. For a blow that comes after the errands of the tick.
    pub(crate) fn let_go_of_load(&mut self, lobber: PieceId) {
        let Some(lob) = self.lobs.of(lobber).and_then(|n| self.lobs.slots[n].take()) else { return };
        let held = |p: &Piece| p.id == lob.piece && matches!(p.mind, Mind::Held { by } if by == lobber);
        if let Some(i) = self.world.pieces.iter().position(held) {
            self.drop_load(i);
        }
    }

    /// The circle of whoever winds up no more is gone in the same tick, however that came about; and so is that of a part that there is no more.
    pub(crate) fn rub_out_circles(&mut self) {
        let pieces = &self.world.pieces;
        let winds = |p: &Piece| matches!(p.mind, Mind::WindUp { attack: AttackKind::Throw, .. });
        for lob in self.lobs.slots.iter_mut().flatten().filter(|l| l.spot.is_some()) {
            if !pieces.iter().any(|p| p.id == lob.lobber && winds(p)) {
                lob.spot = None;
            }
        }
        for flight in &mut self.lobs.air {
            flight.take_if(|f| !pieces.iter().any(|p| p.id == f.piece && matches!(p.mind, Mind::Thrown { .. })));
        }
    }

    /// Sends the nearest that may go for the nearest arm or hand, as long as no more are at it than may have a load.
    fn look_for_loads(&mut self) {
        while self.lobs.slots.iter().flatten().count() < self.lobbers_most() {
            let mut best: Option<(f32, PieceId, usize)> = None;
            for (h, p) in self.world.pieces.iter().enumerate() {
                let free = is_able(p) && p.mind == Mind::Roam && !self.tired(h) && !self.extra[h].off;
                if !free || self.lobs.of(p.id).is_some() || self.mend_of(p.id).is_some() {
                    continue;
                }
                let far = if p.shape == Shape::Whole { LOB_FETCH.0 } else { LOB_FETCH.1 };
                for (i, q) in self.world.pieces.iter().enumerate() {
                    let d = q.pos.distance(p.pos);
                    let nearer = d <= far && best.is_none_or(|b| d < b.0);
                    if nearer && is_load(q) && settled(self.arena, q) && self.loose(q) && !self.wanted(q.id) && !self.tired(i) {
                        best = Some((d, p.id, i));
                    }
                }
            }
            let Some((_, lobber, i)) = best else { return };
            let q = &self.world.pieces[i];
            let lob = Lob {
                lobber,
                piece: q.id,
                since: self.world.tick,
                held: false,
                lift: 0.0,
                patience: LOB_PATIENCE,
                back: 0.0,
                to: q.pos,
                mapped: false,
                spot: None,
            };
            let Some(slot) = self.lobs.slots.iter_mut().find(|s| s.is_none()) else { return };
            *slot = Some(lob);
        }
    }

    /// One tick on its feet of whoever is after something to throw, or has it.
    pub(crate) fn go_lobbing(&mut self, i: usize, n: usize, tokens: &mut [u32; MAX_PLAYERS], max_tokens: u32) {
        let Some(lob) = self.lobs.slots[n] else { return };
        self.extra[i].cooldown = (self.extra[i].cooldown - DT).max(0.0);
        let target = self.choose_target(i);
        let (at, shape, kind) = (self.world.pieces[i].pos, self.world.pieces[i].shape, self.world.pieces[i].kind);
        if let Some(k) = target {
            self.world.pieces[i].target = k as u8;
        }
        let grid = if self.wide_for != 0 { &self.wide } else { &self.nav };
        let pace = walk_speed(shape, kind);
        let (way, faces) = if !lob.held {
            // Past everybody, samurai too.
            let way = lob.to - at;
            let go = if grid.line_clear(at, lob.to) {
                way.normalize_or_zero()
            } else {
                grid.downhill(&self.lobs.fields[n], at).unwrap_or_default()
            };
            (if way.length() < RADIUS_BODY + 0.3 { Vec2::ZERO } else { go }, way)
        } else if let Some(k) = target {
            let off = self.world.players[k].pos - at;
            let near = self.standing().into_iter().min_by(|a, b| a.distance(at).total_cmp(&b.distance(at))).unwrap_or(at) - at;
            if near.length() < THROW_FROM {
                (-near.normalize_or_zero(), near)
            } else {
                if lob.lift <= 0.0 {
                    if let Some(k) = self.throws_at(i, tokens, max_tokens) {
                        return self.wind_up_throw(i, n, k, tokens);
                    }
                }
                let field = if self.wide_for != 0 { &self.wide_fields[k] } else { &self.fields[k] };
                let sees = grid.line_clear(at, self.world.players[k].pos);
                let on = if sees { off.normalize_or_zero() } else { grid.downhill(field, at).unwrap_or_default() };
                (if off.length() > LOB_NEAR { on } else { Vec2::ZERO }, off)
            }
        } else {
            (Vec2::ZERO, Vec2::ZERO)
        };
        let way = if lob.lift > 0.0 { Vec2::ZERO } else { way };
        let p = &mut self.world.pieces[i];
        p.vel = p.vel.lerp(way * pace, 1.0 - (-10.0 * DT).exp());
        if faces != Vec2::ZERO {
            p.yaw = geom::turn_towards(p.yaw, yaw_of(faces), 4.0 * DT);
        }
    }

    /// Whom it can throw at now: the one it is after, or else the nearest other.
    fn throws_at(&self, i: usize, tokens: &[u32; MAX_PLAYERS], max_tokens: u32) -> Option<usize> {
        let (p, threw_at) = (&self.world.pieces[i], self.extra[i].threw_at);
        let rested = threw_at == 0 || self.world.tick - threw_at >= secs(THROW_REST);
        if !rested || p.y > 0.05 || self.lobs.spots().count() >= self.lobbers_most() {
            return None;
        }
        let standing = self.standing();
        // Nobody who could hold them up is close by: walking on is always enough.
        let in_the_way = |q: &Piece| q.id != p.id && matches!(q.shape, Shape::Whole | Shape::Upper | Shape::Legs) && !out_of_it(q);
        let fair = |k: &usize| {
            let at = standing[*k];
            (THROW_FROM..=THROW.range).contains(&at.distance(p.pos))
                && !self.lobs.spots().any(|s| s.1.target as usize == *k)
                && !self.world.pieces.iter().any(|q| in_the_way(q) && q.pos.distance(at) < THROW_CLEAR)
                && self.has_turn(p.shape, *k, tokens, max_tokens)
        };
        let far = |k: usize| (k != p.target as usize, standing[k].distance(p.pos));
        let first = |a: &usize, b: &usize| far(*a).0.cmp(&far(*b).0).then(far(*a).1.total_cmp(&far(*b).1));
        (0..self.world.players.len()).filter(fair).min_by(first)
    }

    /// The first tick of a throw at samurai `k`: here and now is settled where it comes down, and when.
    fn wind_up_throw(&mut self, i: usize, n: usize, k: usize, tokens: &mut [u32; MAX_PLAYERS]) {
        tokens[k] += 1;
        let at = self.world.players[k].pos;
        let p = &mut self.world.pieces[i];
        (p.target, p.aim, p.vel) = (k as u8, yaw_of(at - p.pos), Vec2::ZERO);
        p.mind = Mind::WindUp { attack: AttackKind::Throw, t: 0.0, total: THROW.wind };
        let id = p.id;
        let extra = &mut self.extra[i];
        (extra.active, extra.recover, extra.travel) = (THROW.active, THROW.recover, THROW.travel);
        self.events.push(Event::WindUp { piece: id, attack: AttackKind::Throw });
        let mut spot = Spot { at, lands: 0, target: k as u8 };
        if let Some(lob) = &mut self.lobs.slots[n] {
            lob.spot = Some(spot);
        }
        let total = THROW.wind + self.winds_up_longer(i, THROW.wind) as f32 * DT;
        let mind = Mind::WindUp { attack: AttackKind::Throw, t: 0.0, total };
        self.world.pieces[i].mind = mind;
        spot.lands = self.world.tick + ticks_left(&mind).unwrap_or(1) + air_ticks();
        if let Some(lob) = &mut self.lobs.slots[n] {
            lob.spot = Some(spot);
        }
    }

    /// The arm comes over, and lets go.
    pub(crate) fn let_fly(&mut self, i: usize) {
        let (by, tick) = (self.world.pieces[i].id, self.world.tick);
        self.extra[i].threw_at = tick;
        let Some(lob) = self.lobs.of(by).and_then(|n| self.lobs.slots[n].take()) else { return };
        let Some(j) = self.at(lob.piece) else { return };
        let slot = self.lobs.air.iter_mut().find(|f| f.is_none());
        let (Some(spot), Some(slot)) = (lob.spot, slot) else {
            return self.drop_load(j);
        };
        let p = &mut self.world.pieces[j];
        *slot = Some(Flight { piece: p.id, from: p.pos, spot });
        p.target = spot.target;
        p.mind = Mind::Thrown { t: 0.0, total: air_ticks() as f32 * DT };
        self.events.push(Event::Thrown { by, piece: lob.piece });
        self.fly(j);
    }

    /// One tick in the air.
    pub(crate) fn fly(&mut self, i: usize) {
        let (id, tick) = (self.world.pieces[i].id, self.world.tick);
        let Some(f) = self.lobs.air.iter().flatten().find(|f| f.piece == id).copied() else {
            return self.drop_load(i);
        };
        let all = air_ticks();
        let gone = all - f.spot.lands.saturating_sub(tick).min(all);
        let (pos, y) = arc(f.from, f.spot.at, gone as f32 / all as f32);
        let (_, next) = arc(f.from, f.spot.at, (gone + 1) as f32 / all as f32);
        let p = &mut self.world.pieces[i];
        (p.pos, p.y) = (pos, y);
        (p.vel, p.vy) = ((f.spot.at - f.from) / (all as f32 * DT), (next - y) / DT);
        p.mind = Mind::Thrown { t: gone as f32 * DT, total: all as f32 * DT };
    }

    /// Whatever comes down in this tick hurts everybody in its circle, and nobody else. Then it tumbles, and is a part like any other.
    pub(crate) fn come_down(&mut self, hurt: &mut [bool; MAX_PLAYERS]) {
        for n in 0..LOBBERS_MOST {
            let tick = self.world.tick;
            let Some(f) = self.lobs.air[n].take_if(|f| f.spot.lands <= tick) else { continue };
            let Some(i) = self.at(f.piece) else { continue };
            let (at, shape) = (f.spot.at, self.world.pieces[i].shape);
            for (k, hurt) in hurt.iter_mut().enumerate().take(self.world.players.len()) {
                let s = &self.world.players[k];
                if !s.connected || matches!(s.stance, Stance::Down { .. }) || s.pos.distance(at) > THROW_RADIUS {
                    continue;
                }
                if s.shield > 0.0 {
                    self.events.push(Event::Dodge { player: k as u8, piece: f.piece });
                    continue;
                }
                let away = (s.pos - at).try_normalize().unwrap_or((at - f.from).normalize_or(Vec2::Y));
                self.strike_samurai(k, f.piece, (ZombieKind::Lobber, shape, AttackKind::Throw), away * KNOCKBACK);
                *hurt = true;
            }
            let ground = self.ground();
            let p = &mut self.world.pieces[i];
            p.pos = geom::collide_on(ground, at, radius_of(p.shape), false, false);
            (p.y, p.vel, p.vy) = (0.0, Vec2::ZERO, STALL_POP);
            p.mind = Mind::Tumble { t: 0.0, total: THROW_LIES };
            self.extra[i].drive = 0.0;
            self.extra[i].loose_at = tick;
            self.events.push(Event::CameDown { piece: f.piece, pos: at });
        }
    }
}
