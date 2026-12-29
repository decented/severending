//! A player made of a few rules, for tests and for diagnostic builds that play whole nights by themselves. The game itself never uses it.

use crate::arena::Arena;
use crate::mind::attack_shape;
use crate::nav::{Field, Grid};
use crate::passage::end_point;
use crate::ram::{ram_of, slam_of};
use crate::rng::Rng;
use crate::tune::{DASH_SPEED, HOP_SPEED, RAM, RAM_TURNS, RUN_SPEED, THROW, THROW_AIR};
use crate::types::*;
use crate::way::{charge_of, Charge};
use glam::{vec2, Vec2};
use std::sync::OnceLock;

/// A competent player, not a perfect one: keeps moving, reads telegraphs (missing one in `misses`), cuts what comes near, brings stalls down
/// behind itself and goes back for a friend.
pub struct Bot {
    me: usize,
    rng: Rng,
    misses: usize,
    num: u32,
    at: usize,
    /// Wind-ups it has made up its mind about: the piece, and whether it noticed.
    seen: Vec<(PieceId, bool)>,
    heading: Vec2,
}

const ROUND: [Vec2; 12] = [
    vec2(-3.0, 3.0),
    vec2(-12.0, 0.4),
    vec2(-21.5, 0.0),
    vec2(-21.0, -13.0),
    vec2(-12.5, -14.5),
    vec2(0.0, -14.0),
    vec2(0.0, -9.0),
    vec2(3.0, 2.0),
    vec2(9.5, 0.0),
    vec2(21.0, 0.0),
    vec2(20.5, 13.0),
    vec2(4.0, 13.5),
];

/// Over the west bridge, out by the west lane, along the towels, back over the east bridge and home by the south side.
const ROUND_BATH: [Vec2; 18] = [
    vec2(-4.0, 6.7),
    vec2(-4.0, -6.8),
    vec2(-10.8, -6.8),
    vec2(-20.0, -7.0),
    vec2(-19.5, -13.8),
    vec2(-7.0, -13.8),
    vec2(7.0, -13.8),
    vec2(19.5, -13.8),
    vec2(20.3, -8.0),
    vec2(10.8, -6.8),
    vec2(4.0, -6.8),
    vec2(4.0, 6.7),
    vec2(10.8, 7.2),
    vec2(20.0, 7.5),
    vec2(19.5, 13.8),
    vec2(6.5, 13.8),
    vec2(-6.5, 13.8),
    vec2(-8.5, 8.0),
];

/// The way round a place: by hand where its rules are finished, elsewhere the passages' ends and a step in from each gate.
fn round(place: Place) -> &'static [Vec2] {
    static OTHERS: [OnceLock<Vec<Vec2>>; 4] = [const { OnceLock::new() }; 4];
    match place {
        Place::Fair => return &ROUND,
        Place::Bath => return &ROUND_BATH,
        _ => {}
    }
    OTHERS[place.index()].get_or_init(|| {
        let arena = Arena::of(place);
        let ends = arena.passages.iter().flat_map(|p| [end_point(p, false), end_point(p, true)]);
        ends.chain(arena.spawns.iter().map(|g| g.pos + g.facing * 2.0)).collect()
    })
}

impl Bot {
    pub fn new(me: usize, seed: u64, misses: usize) -> Bot {
        Bot { me, rng: Rng::new(seed), misses, num: 0, at: (me * 6 + me / 2 * 3) % ROUND.len(), seen: Vec::new(), heading: Vec2::Y }
    }

    pub fn input(&mut self, w: &World) -> PlayerInput {
        let me = &w.players[self.me];
        let (mut mv, mut action) = (Vec2::ZERO, None);
        if matches!(me.stance, Stance::Down { .. }) {
            return PlayerInput { mv, action, action_num: self.num };
        }
        let friend = w.players.iter().enumerate().find(|(k, s)| *k != self.me && matches!(s.stance, Stance::Down { .. })).map(|f| f.1.pos);
        let route = round(w.place);
        self.at %= route.len();
        if me.pos.distance(route[self.at]) < 2.0 {
            self.at = (self.at + 1) % route.len();
        }
        let goal = friend.unwrap_or(route[self.at]);

        // Threats about to land here.
        self.seen.retain(|s| {
            w.pieces.iter().any(|p| p.id == s.0 && matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. }))
                || w.circles.iter().any(|c| c.piece == s.0)
        });
        let mut aside = Vec2::ZERO;
        let mut lanes: Vec<(Vec2, f32)> = Vec::new();
        // Crooked lines as the floor shows them, bends and all.
        let mut lines: Vec<Charge> = Vec::new();
        // A Rammer's lines and circles.
        let mut rams: Vec<(Charge, f32, PieceId)> = Vec::new();
        let mut rings: Vec<Vec2> = Vec::new();
        for p in &w.pieces {
            let (attack, left, origin) = match p.mind {
                // Where that comes down says its circle, see below.
                Mind::WindUp { attack: AttackKind::Throw, .. } | Mind::Strike { attack: AttackKind::Throw, .. } => continue,
                Mind::WindUp { attack, t, total } => (attack, total - t, p.pos),
                // What a runner has already passed is safe again.
                Mind::Strike { attack, .. } if crate::mind::is_charge(attack) => (attack, 0.0, p.pos),
                Mind::Strike { attack, .. } => (attack, 0.0, crate::mind::struck_from(p, vec2(p.timer, p.timer2))),
                _ => continue,
            };
            let noticed = match self.seen.iter().find(|s| s.0 == p.id) {
                Some(s) => s.1,
                None => {
                    let noticed = self.rng.below(self.misses) != 0;
                    self.seen.push((p.id, noticed));
                    noticed
                }
            };
            if let Some(line) = charge_of(p, w.ground()) {
                if noticed {
                    let (near, along) = still_to_come(&line, me.pos);
                    // No time left to get off it: over it, then.
                    let speed = if attack == AttackKind::Hop { HOP_SPEED } else { DASH_SPEED };
                    let here = left + (along - line.gone - TOO_NEAR).max(0.0) / speed;
                    if near.distance(me.pos) < TOO_NEAR && here < 0.2 {
                        action = Some(Action::Jump);
                    }
                    lines.push(line);
                }
                continue;
            }
            // A Rammer's line is worth stepping off only once it stands, and its circle is there from the first. Either takes a moment to see.
            let shown = match p.mind {
                Mind::WindUp { t, .. } => t,
                _ => f32::MAX,
            };
            if let Some(ram) = ram_of(p, w.ground()) {
                let turns = if p.shape == Shape::Whole { RAM_TURNS } else { 0.0 };
                if noticed && shown >= turns + SEES_AFTER {
                    rams.push((Charge { path: ram.path, gone: ram.gone }, ram.half_width + 0.2, p.id));
                }
                continue;
            }
            if let Some(ring) = slam_of(p) {
                if noticed && shown >= SEES_AFTER && ring.at.distance(me.pos) < ring.radius + 0.3 {
                    rings.push(ring.at);
                    // Too late to get out: up, then.
                    if ring.left < 0.2 && ring.at.distance(me.pos) < ring.radius {
                        action = Some(Action::Jump);
                    }
                }
                continue;
            }
            let (band, shape) = attack_shape(attack, p.kind);
            if noticed && band == Band::All {
                lanes.push((origin, p.aim));
            }
            if !noticed || !crate::mind::footprint_hits(shape, origin, p.aim, me.pos + me.vel * left.min(0.2), f32::MAX) {
                continue;
            }
            match band {
                Band::Low if left < 0.2 => action = Some(Action::Jump),
                Band::High if left < 0.2 => action = Some(Action::Roll),
                _ => {}
            }
        }

        // What a Lobber throws or is about to throw: out of the circle, there is nothing else to do. It takes a moment to see as well.
        let thrown = |id: PieceId| w.pieces.iter().any(|p| p.id == id && matches!(p.mind, Mind::Held { .. } | Mind::Thrown { .. }));
        for c in w.circles.iter().filter(|c| thrown(c.piece)) {
            let noticed = match self.seen.iter().find(|s| s.0 == c.piece) {
                Some(s) => s.1,
                None => {
                    let noticed = self.rng.below(self.misses) != 0;
                    self.seen.push((c.piece, noticed));
                    noticed
                }
            };
            let left = c.lands.saturating_sub(w.tick) as f32 * DT;
            if noticed && left <= THROW.wind + THROW_AIR - SEES_AFTER && c.at.distance(me.pos) < c.radius + 0.3 {
                rings.push(c.at);
            }
        }

        // Well clear of a dash, not just past its edge.
        let in_lane = |at: Vec2, &(origin, aim): &(Vec2, f32)| {
            let off = at - origin;
            let along = off.dot(crate::geom::dir(aim));
            (-1.0..13.0).contains(&along) && off.dot(crate::geom::left(aim)).abs() < 1.6
        };
        for lane in lanes.iter().filter(|l| in_lane(me.pos, l)) {
            let across = crate::geom::left(lane.1);
            aside += across * if (me.pos - lane.0).dot(across) >= 0.0 { 1.0 } else { -1.0 };
        }

        for at in &rings {
            aside += (me.pos - *at).try_normalize().unwrap_or(self.heading);
        }
        for (line, clear, _) in &rams {
            let (near, along) = still_to_come(line, me.pos);
            if near.distance(me.pos) < *clear {
                // Square off it, to the side they are on; in the middle of it, to the one they are heading for.
                let across = crate::geom::left(line.path.at(along).1);
                let side = (me.pos - near).dot(across);
                let side = if side.abs() > 0.05 { side } else { self.heading.dot(across) };
                aside += across * if side >= 0.0 { 1.0 } else { -1.0 };
            }
        }
        for line in &lines {
            let off = me.pos - still_to_come(line, me.pos).0;
            if off.length() < WELL_CLEAR {
                aside += off.try_normalize().unwrap_or(crate::geom::left(self.heading.x.atan2(self.heading.y)));
            }
        }

        // The best of sixteen ways to go: towards the goal, away from bodies, not into walls, no needless turning.
        let ground = w.ground();
        let arena = ground.arena;
        let close = friend.is_some_and(|f| f.distance(me.pos) < 2.0);
        let toward = if close { Vec2::ZERO } else { self.way(w.place, me.pos, goal) };
        // A Rammer stands bent over where its line ends: worth going out of one's way for, if there is time to be there and cut it. One that is on its
        // way there is seen no earlier than its line.
        let bent = w.pieces.iter().filter(|p| p.kind == ZombieKind::Rammer && p.shape == Shape::Whole).find_map(|p| {
            let (at, left) = match p.mind {
                Mind::Recover { t, total } => (p.pos, total - t),
                Mind::WindUp { t, total, .. } => (rams.iter().find(|r| r.2 == p.id)?.0.path.points()[1], total - t + RAM.recover),
                Mind::Strike { .. } => (rams.iter().find(|r| r.2 == p.id)?.0.path.points()[1], RAM.recover),
                _ => return None,
            };
            let soon = at.distance(me.pos) / RUN_SPEED + SEES_AFTER < left;
            (soon && nothing_between(ground, me.pos, at)).then_some((at, p.id))
        });
        let toward = bent.map_or(toward, |b| (b.0 - me.pos).normalize_or_zero());
        let bent = bent.map(|b| b.1);
        let mut best = f32::MIN;
        for k in 0..16 {
            let d = crate::geom::dir(k as f32 * std::f32::consts::TAU / 16.0);
            let mut good = d.dot(toward) * 1.6 + d.dot(self.heading) * 0.3 + d.dot(aside) * 4.0;
            for ahead in [0.7, 1.6] {
                if !crate::geom::is_free(arena, me.pos + d * ahead, 0.4) {
                    good -= 2.0;
                }
            }
            good -= 3.0 * lanes.iter().filter(|l| in_lane(me.pos + d * 1.2, l)).count() as f32;
            good -=
                3.0 * lines.iter().filter(|l| still_to_come(l, me.pos + d * 1.2).0.distance(me.pos + d * 1.2) < WELL_CLEAR).count() as f32;
            good -= 3.0 * rams.iter().filter(|l| still_to_come(&l.0, me.pos + d * 1.2).0.distance(me.pos + d * 1.2) < l.1).count() as f32;
            for p in &w.pieces {
                let off = p.pos + p.vel * 0.3 - me.pos;
                let far = off.length();
                if far < 4.5 && off.dot(d) > 0.0 && !matches!(p.mind, Mind::Arrive { .. }) && bent != Some(p.id) {
                    let body = if p.shape == Shape::Whole { 1.3 } else { 0.7 };
                    good -= body * off.dot(d) / far.max(0.3) * (1.6 / far.max(0.5)).min(2.0);
                }
            }
            if good > best {
                (best, mv) = (good, d);
            }
        }
        self.heading = mv;

        if action.is_none() {
            // Hop whatever low thing is in the way.
            let ahead = me.pos + mv * 0.9;
            let over = |min: Vec2, max: Vec2| ahead.cmpge(min - 0.3).all() && ahead.cmple(max + 0.3).all();
            if arena.barriers.iter().any(|b| over(b.min, b.max)) || ground.fallen_stalls().any(|s| over(s.min, s.max)) {
                action = Some(Action::Jump);
            }
        }
        if action.is_none() {
            // Cut what is in front and near, and a post with somebody coming after.
            let front = |at: Vec2, reach: f32| (at - me.pos).length() < reach && (at - me.pos).normalize_or_zero().dot(mv) > 0.35;
            let prey =
                w.pieces.iter().any(|p| !matches!(p.mind, Mind::Arrive { .. } | Mind::Tumble { .. }) && front(p.pos, 2.6) && worth(p));
            let chased = w.pieces.iter().filter(|p| p.shape == Shape::Whole && p.pos.distance(me.pos) < 8.0).count() >= 2;
            let post = arena.stalls.iter().zip(&w.stalls).any(|(s, now)| *now == Stall::default() && front(s.post, 2.8));
            let ring = w.pieces.iter().filter(|p| p.pos.distance(me.pos) < 2.4).count();
            if ring >= 4 {
                action = Some(Action::Spin { clockwise: true });
            } else if prey || chased && post {
                action = Some(Action::Slash([Swing::Left, Swing::Right, Swing::DownLeft, Swing::DownRight][self.rng.below(4)]));
            }
        }
        if action.is_some() && me.stance == Stance::Free {
            self.num += 1;
        } else {
            action = None;
        }
        PlayerInput { mv, action, action_num: self.num }
    }

    /// Straight there if nothing is in the way, else along the walls.
    fn way(&mut self, place: Place, from: Vec2, to: Vec2) -> Vec2 {
        static MAPS: [OnceLock<(Grid, Vec<Field>)>; 4] = [const { OnceLock::new() }; 4];
        let route = round(place);
        let (grid, fields) = MAPS[place.index()].get_or_init(|| {
            let grid = Grid::new(Arena::of(place));
            let fields = route.iter().map(|&p| {
                let mut f = Field::default();
                grid.flood(p, &mut f);
                f
            });
            let fields = fields.collect();
            (grid, fields)
        });
        if grid.line_clear(from, to) {
            return (to - from).normalize_or_zero();
        }
        // The nearest waypoint will do for a friend round the corner.
        let i = (0..route.len()).min_by(|&a, &b| route[a].distance(to).total_cmp(&route[b].distance(to))).unwrap();
        grid.downhill(&fields[i], from).unwrap_or((to - from).normalize_or_zero())
    }
}

/// How long it takes to see a Rammer's line or circle for what it is.
const SEES_AFTER: f32 = 0.35;

/// Whether there is nothing hard between two places.
fn nothing_between(ground: crate::Ground, from: Vec2, to: Vec2) -> bool {
    (1..=12).all(|k| crate::geom::is_free(ground.arena, from.lerp(to, k as f32 / 12.0), 0.35))
}

/// Two bodies this near each other touch, and this far apart they well and truly do not.
const TOO_NEAR: f32 = 0.75;
const WELL_CLEAR: f32 = 1.2;

/// The nearest point to `at` of what somebody has yet to run of a crooked line, and how far along the line that is.
fn still_to_come(line: &Charge, at: Vec2) -> (Vec2, f32) {
    let mut best = (line.path.at(line.gone).0, line.gone);
    let mut start = 0.0;
    for w in line.path.points().windows(2) {
        let (way, long) = (w[1] - w[0], w[0].distance(w[1]));
        let end = start + long;
        if end > line.gone && long > 1e-6 {
            let along = (start + (at - w[0]).dot(way) / long).clamp(start.max(line.gone), end);
            let point = w[0] + way * ((along - start) / long);
            if point.distance_squared(at) < best.0.distance_squared(at) {
                best = (point, along);
            }
        }
        start = end;
    }
    best
}

/// Hands and smaller are hopped over, not hunted.
fn worth(p: &Piece) -> bool {
    matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs | Shape::Arm)
}
