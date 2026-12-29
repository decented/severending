//! The way of a crooked charge: straight on from where it starts, off everything hard as light goes off a mirror, until its length is used up.
//! The rules move along it and the floor shows it: one function for both.

use crate::arena::Ground;
use crate::cut::radius_of;
use crate::geom::{dir, yaw_of};
use crate::ram::{ram_of, ram_run};
use crate::tune::*;
use crate::types::*;
use crate::{Sim, Wound};
use glam::{vec2, Vec2};

/// The most points a way has. One that would bounce more often than that ends there, and so does the run.
pub const WAY_POINTS: usize = 5;
/// Whoever is this little inside something hard only touches it.
const TOUCH: f32 = 0.02;
/// A way that passes a rounded corner of the fence this close lies against it: rounding alone says on which side.
const AGAINST: f32 = 1e-4;
/// Whoever lies against it is taken to be inside by this, as the square of metres under the root: well above what rounding makes of a place.
const WITHIN: f32 = 1e-5;

/// Where a crooked charge or hop goes. Never empty: it has a start and an end at least.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChargePath {
    points: [Vec2; WAY_POINTS],
    len: usize,
}

impl ChargePath {
    /// Where it starts, where it bounces and where it ends: straight lines in between. All of them are where the middle of the body is.
    pub fn points(&self) -> &[Vec2] {
        &self.points[..self.len]
    }

    /// Metres from the start to the end.
    pub fn length(&self) -> f32 {
        self.points().windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// How near the way comes to this place.
    pub(crate) fn distance(&self, to: Vec2) -> f32 {
        let near = |w: &[Vec2]| {
            let way = w[1] - w[0];
            let share = ((to - w[0]).dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
            (w[0] + way * share).distance(to)
        };
        self.points().windows(2).map(near).fold(f32::MAX, f32::min)
    }

    /// The place `along` metres from the start, and the yaw of whoever is running there. Beyond the end it is the end.
    pub fn at(&self, along: f32) -> (Vec2, f32) {
        let mut left = along.max(0.0);
        let mut last = (self.points[0], 0.0);
        for w in self.points().windows(2) {
            let (way, long) = (w[1] - w[0], w[0].distance(w[1]));
            if long < 1e-6 {
                continue;
            }
            last = (w[1], yaw_of(way));
            if left < long {
                return (w[0] + way * (left / long), last.1);
            }
            left -= long;
        }
        last
    }
}

/// The way of a body of this radius from `from` along the yaw `aim`, off everything hard, until `length` metres are used up. Hard are the
/// fair's bounds, its buildings and stands, posts, the pond's edge and stalls lying across their gaps, but not what is only knee-high.
pub fn charge_path(ground: Ground, from: Vec2, aim: f32, length: f32, radius: f32) -> ChargePath {
    let mut path = ChargePath { points: [from; WAY_POINTS], len: 1 };
    let (mut at, mut way, mut left) = (from, dir(aim), length.max(0.0));
    // In the narrowest corners it may turn on the spot, which adds no point.
    for _ in 0..4 * WAY_POINTS {
        let hit = first_hit(ground, at, way, radius).filter(|h| h.0 < left);
        let step = hit.map_or(left, |h| h.0);
        at += way * step;
        left -= step;
        if step > 1e-5 || hit.is_none() {
            path.points[path.len] = at;
            path.len += 1;
        }
        let Some((_, n)) = hit else { break };
        way = (way - n * (2.0 * way.dot(n))).normalize();
        if path.len == WAY_POINTS {
            break;
        }
    }
    if path.len == 1 {
        path.len = 2;
    }
    path
}

/// The same without a bounce: straight on, up to the first hard thing.
pub(crate) fn straight_way(ground: Ground, from: Vec2, aim: f32, length: f32, radius: f32) -> ChargePath {
    let way = dir(aim);
    let far = first_hit(ground, from, way, radius).map_or(length, |h| h.0.min(length));
    let mut path = ChargePath { points: [from; WAY_POINTS], len: 2 };
    path.points[1] = from + way * far;
    path
}

/// How far a circle at `p` gets along `d` before it touches something hard, and which way that faces.
fn first_hit(ground: Ground, p: Vec2, d: Vec2, r: f32) -> Option<(f32, Vec2)> {
    let arena = ground.arena;
    let mut first: Option<(f32, Vec2)> = None;
    let mut see = |hit: Option<(f32, Vec2)>| {
        if let Some(h) = hit {
            if first.is_none_or(|f| h.0 < f.0) {
                first = Some(h);
            }
        }
    };
    for b in &arena.blocks {
        off_rect(p, d, r, b.min, b.max, &mut see);
    }
    for s in ground.fallen_stalls() {
        off_rect(p, d, r, s.min, s.max, &mut see);
    }
    for o in &arena.posts {
        see(off_circle(p, d, o.pos, o.radius + r));
    }
    for s in &arena.stalls {
        see(off_circle(p, d, s.post, s.radius + r));
    }
    off_bounds(ground, p, d, r, &mut see);
    first
}

/// From outside against a circle.
fn off_circle(p: Vec2, d: Vec2, centre: Vec2, radius: f32) -> Option<(f32, Vec2)> {
    let m = p - centre;
    let (b, c) = (m.dot(d), m.length_squared() - radius * radius);
    if b >= 0.0 {
        return None;
    }
    let root = b * b - c;
    if c > 0.0 && root < 0.0 {
        return None;
    }
    let t = if c > 0.0 { (-b - root.sqrt()).max(0.0) } else { 0.0 };
    Some((t, (m + d * t).try_normalize().unwrap_or(-d)))
}

/// From outside against a rectangle: its four sides, `r` further out, and its rounded corners.
fn off_rect(p: Vec2, d: Vec2, r: f32, min: Vec2, max: Vec2, see: &mut impl FnMut(Option<(f32, Vec2)>)) {
    let sides = [
        (min.x - r - p.x, d.x, Vec2::NEG_X),
        (p.x - max.x - r, -d.x, Vec2::X),
        (min.y - r - p.y, d.y, Vec2::NEG_Y),
        (p.y - max.y - r, -d.y, Vec2::Y),
    ];
    for (gap, speed, n) in sides {
        if speed <= 0.0 || gap < -TOUCH {
            continue;
        }
        let t = (gap / speed).max(0.0);
        let q = p + d * t;
        // Only the coordinate along this side matters.
        let on = if n.x != 0.0 { (min.y..=max.y).contains(&q.y) } else { (min.x..=max.x).contains(&q.x) };
        if on {
            see(Some((t, n)));
        }
    }
    for corner in [min, max, vec2(min.x, max.y), vec2(max.x, min.y)] {
        see(off_circle(p, d, corner, r));
    }
}

/// From inside against the bounds and their rounded corners.
fn off_bounds(ground: Ground, p: Vec2, d: Vec2, r: f32, see: &mut impl FnMut(Option<(f32, Vec2)>)) {
    let b = &ground.arena.bounds;
    let inner = (b.min + Vec2::splat(b.corner_radius), b.max - Vec2::splat(b.corner_radius));
    let sides = [
        (p.x - b.min.x - r, -d.x, Vec2::X),
        (b.max.x - r - p.x, d.x, Vec2::NEG_X),
        (p.y - b.min.y - r, -d.y, Vec2::Y),
        (b.max.y - r - p.y, d.y, Vec2::NEG_Y),
    ];
    let mut met = false;
    for (gap, speed, n) in sides {
        if speed <= 0.0 {
            continue;
        }
        let t = (gap / speed).max(0.0);
        let q = p + d * t;
        let on = if n.x != 0.0 { (inner.0.y..=inner.1.y).contains(&q.y) } else { (inner.0.x..=inner.1.x).contains(&q.x) };
        if on {
            met = true;
            see(Some((t, n)));
        }
    }
    let radius = b.corner_radius - r;
    let corners = [inner.0, inner.1, vec2(inner.0.x, inner.1.y), vec2(inner.1.x, inner.0.y)];
    // Where this corner is met: by so much it may lie beyond where the corner ends and the straight side begins.
    let meet = |corner: Vec2, slack: f32| {
        let m = p - corner;
        let (k, c) = (m.dot(d), m.length_squared() - radius * radius);
        let root = k * k - c;
        // The part of the circle that is the corner, and only on the way out.
        let away = corner - (b.min + b.max) * 0.5;
        let on = |root: f32| {
            let t = (root.sqrt() - k).max(0.0);
            let q = p + d * t - corner;
            let mine = q.x * away.x.signum() >= -slack && q.y * away.y.signum() >= -slack;
            (mine && q.dot(d) > 0.0).then(|| (t, -q.normalize_or_zero()))
        };
        let hit = if root >= 0.0 { on(root) } else { None };
        // Against the fence to a hair, the root is what is left of rounding: it may be below nought, or too small to say which way is out, and the
        // way would go on through the fence.
        hit.or_else(|| if root.abs() < 2.0 * radius * AGAINST { on(WITHIN) } else { None })
    };
    for corner in corners {
        let hit = meet(corner, 0.0);
        met |= hit.is_some();
        see(hit);
    }
    // Nothing met at all: rounding has let it through between a corner and the side beside it.
    if !met {
        for corner in corners {
            see(meet(corner, AGAINST));
        }
    }
}

/// A crooked charge or hop: a loose Sprinter's legs or leg, from the first moment of the wind-up until it has run its way.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Charge {
    pub path: ChargePath,
    /// Metres of it that are behind the runner: 0 all through the wind-up. `path.at(gone)` is where it is and where it is heading.
    pub gone: f32,
}

/// The crooked way that a piece has before it, if it has one. `None` for whatever runs straight.
///
/// All through it `aim` is the heading it set off on and `timer`, `timer2` the place, whatever it has bounced off since; `yaw` turns with it.
pub fn charge_of(p: &Piece, ground: Ground) -> Option<Charge> {
    let (run, behind) = match p.mind {
        Mind::WindUp { attack, .. } => (crooked(attack)?, 0.0),
        Mind::Strike { attack, t, total } => (crooked(attack)?, share(t, total)),
        _ => return None,
    };
    let path = charge_path(ground, vec2(p.timer, p.timer2), p.aim, run.travel, radius_of(p.shape));
    Some(Charge { path, gone: behind * path.length() })
}

/// Seconds in whole ticks.
pub(crate) fn ticks(seconds: f32) -> u32 {
    (seconds * TICK_HZ as f32).round().max(0.0) as u32
}

/// How much of a run is behind whoever is `t` seconds into it, of `total`: as many equal steps as it has ticks.
pub(crate) fn share(t: f32, total: f32) -> f32 {
    (ticks(t) as f32 / ticks(total).max(1) as f32).min(1.0)
}

/// A run down a line, of whatever kind.
pub(crate) struct Line {
    pub path: ChargePath,
    /// Half the width of what is shown on the floor.
    pub half: f32,
    /// In how many ticks it is run.
    pub ticks: u32,
    /// It ends before it is used up: at something hard, or because it has bounced often enough.
    pub short: bool,
}

/// The line that a piece has before it, from the first tick of its wind-up until the run is over. It begins at `timer`, `timer2`.
pub(crate) fn line_of(p: &Piece, ground: Ground) -> Option<Line> {
    let (Mind::WindUp { attack, .. } | Mind::Strike { attack, .. }) = p.mind else { return None };
    let (path, half, speed, travel) = if let Some(ram) = ram_of(p, ground) {
        let (speed, travel) = ram_run(p.shape);
        (ram.path, ram.half_width, speed, travel)
    } else if let Some(charge) = charge_of(p, ground) {
        let (run, half) = if attack == AttackKind::Hop { (HOP, HOP_HALF_WIDTH) } else { (CROOKED_CHARGE, CHARGE_HALF_WIDTH) };
        (charge.path, half, run.travel / run.active, run.travel)
    } else if attack == AttackKind::Dash {
        let path = straight_way(ground, vec2(p.timer, p.timer2), p.aim, DASH.travel, radius_of(p.shape));
        (path, DASH_RADIUS, DASH_SPEED, DASH.travel)
    } else {
        return None;
    };
    let long = path.length();
    Some(Line { path, half, ticks: ticks(long / speed).max(1), short: long < travel - 1e-3 })
}

impl Sim {
    /// Writes on the floor what is about to be run and where fists are about to come down, and remembers where whoever has been moved announced their
    /// blow: in the order of the pieces.
    pub(crate) fn announce(&mut self) {
        let (ground, now) = (self.world.ground(), self.world.tick);
        let world = &mut self.world;
        world.ways.clear();
        world.circles.clear();
        world.places.clear();
        for (p, extra) in world.pieces.iter().zip(&self.extra) {
            if let Some((at, lands)) = self.lobs.circle(p.id) {
                world.circles.push(Circle { piece: p.id, at, radius: THROW_RADIUS, lands });
                continue;
            }
            let strikes = match p.mind {
                Mind::WindUp { t, total, .. } => now + ticks(total - t),
                Mind::Strike { t, .. } => now - ticks(t),
                _ => continue,
            };
            if let Some(line) = line_of(p, ground) {
                let mut points = [Vec2::ZERO; WAY_POINTS];
                let count = line.path.points().len();
                points[..count].copy_from_slice(line.path.points());
                let way = Way { piece: p.id, points, count: count as u8, half: line.half, from: strikes, ticks: line.ticks as u16 };
                world.ways.push(way);
            } else if matches!(p.mind, Mind::WindUp { attack: AttackKind::Slam, .. } | Mind::Strike { attack: AttackKind::Slam, .. }) {
                world.circles.push(Circle { piece: p.id, at: vec2(p.timer, p.timer2), radius: SLAM_RADIUS, lands: strikes });
            } else if let (Mind::WindUp { .. }, Some(place)) = (p.mind, extra.place) {
                world.places.push((p.id, place));
            }
        }
    }

    /// How many ticks longer than usual an attack that has just begun winds up, for the latest of those it can reach.
    pub(crate) fn winds_up_longer(&mut self, i: usize, wind: f32) -> u32 {
        let p = &self.world.pieces[i];
        let Mind::WindUp { attack, .. } = p.mind else { return 0 };
        let short = attack == AttackKind::AnkleGrab || attack == AttackKind::Trip && p.shape == Shape::Sleeve;
        let mut wound = Wound { at: self.world.tick, wind: ticks(wind), short, ..Wound::default() };
        self.extra[i].wound = wound;
        if self.late.iter().chain(&self.all_late).all(|&late| late == 0) && self.sight.iter().all(Option::is_none) {
            return 0;
        }
        let reached = self.reached(i);
        let who = (0..MAX_PLAYERS).filter(|k| reached >> k & 1 == 1);
        let more = match self.pace {
            Pace::FlatShort(most) if short => who.map(|k| (self.all_late[k] as u32).min(most)).max(),
            Pace::Flat | Pace::FlatShort(_) => who.map(|k| self.late[k] as u32).max(),
            Pace::Needed(waits) => {
                let seen = who.filter_map(|k| Some((k, self.sight[k]?)));
                seen.map(|(k, sight)| {
                    wound.unseen |= 1 << k;
                    wound.missing(sight.late as u32 + (sight.uneven as u32 * waits.spare).div_ceil(10), &waits)
                })
                .max()
            }
        };
        wound.more = more.unwrap_or(0);
        self.extra[i].wound = wound;
        wound.more
    }

    /// How long this wind-up is in all, if somebody may still have to see it: they have to see it [`NEED`] ticks before it strikes. It only ever grows, and
    /// by no more than [`Patience`] allows. Whoever is out of the fight, or out of touch, is not waited for.
    pub(crate) fn waits_for_sight(&mut self, i: usize) -> Option<f32> {
        let Pace::Needed(waits) = self.pace else { return None };
        let mut wound = self.extra[i].wound;
        if !waits.until_seen || wound.missing(u32::MAX - NEED, &waits) == 0 || self.sight.iter().all(Option::is_none) {
            return None;
        }
        let gone = self.world.tick - wound.at;
        let near = if waits.comers { self.reached(i) } else { wound.unseen };
        let mut more = wound.more;
        for (k, s) in self.world.players.iter().enumerate() {
            let Some(sight) = self.sight[k].filter(|_| s.connected && !matches!(s.stance, Stance::Down { .. })) else { continue };
            if sight.seen >= wound.at && wound.saw[k] == 0 {
                wound.saw[k] = gone;
            }
            if near >> k & 1 == 1 {
                // In the next tick at the soonest.
                let late = if wound.saw[k] == 0 { gone + 1 } else { wound.saw[k] };
                more = more.max(wound.missing(late, &waits));
            }
        }
        self.lobs.put_off(self.world.pieces[i].id, more - wound.more);
        wound.more = more;
        self.extra[i].wound = wound;
        Some((wound.wind + more) as f32 * DT)
    }

    /// A bit per player whom an attack that has just begun can reach: whom it is meant for, and everybody who is no more than a step from where it will
    /// hurt.
    fn reached(&self, i: usize) -> u8 {
        let p = &self.world.pieces[i];
        let Mind::WindUp { attack, .. } = p.mind else { return 0 };
        let ground = self.world.ground();
        let line = line_of(p, ground);
        let turns = ram_of(p, ground).is_some_and(|r| !r.stands);
        // What is thrown hurts where it comes down.
        let from = self.lobs.meant(p.id).unwrap_or(p.pos);
        let far = |at: Vec2| match (&line, crate::attack_shape(attack, p.kind).1) {
            // Where it will point is not known yet.
            (Some(line), _) if turns => p.pos.distance(at) - RAM.travel - line.half,
            (Some(line), _) => line.path.distance(at) - line.half,
            (None, Footprint::Lane { length: reach, .. } | Footprint::Arc { radius: reach, .. } | Footprint::Circle { radius: reach }) => {
                from.distance(at) - reach
            }
        };
        let players = self.world.players.iter().enumerate();
        let in_reach = players.filter(|(k, s)| {
            let stands = s.connected && !matches!(s.stance, Stance::Down { .. });
            stands && (*k == p.target as usize || far(s.pos) <= LATE_REACH)
        });
        in_reach.fold(0, |all, (k, _)| all | 1 << k)
    }
}

impl Wound {
    /// What it is short of [`NEED`], in ticks, for somebody who sees it `late` ticks late.
    fn missing(&self, late: u32, patience: &Patience) -> u32 {
        let most = if self.short { patience.most_short } else { patience.most };
        (late.min(patience.latest).saturating_add(NEED)).saturating_sub(self.wind).min(most)
    }
}

/// The timing of the attacks that run crooked.
pub(crate) fn crooked(attack: AttackKind) -> Option<Timing> {
    match attack {
        AttackKind::LegCharge => Some(CROOKED_CHARGE),
        AttackKind::Hop => Some(HOP),
        _ => None,
    }
}
