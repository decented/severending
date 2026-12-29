//! The Rammer: the run down its line and what that runs into, what flies off and pushes, and the slam of its torso.

use crate::arena::Ground;
use crate::cut::radius_of;
use crate::geom::{self, dir, left, yaw_of};
use crate::home::is_small;
use crate::mind::has_struck;
use crate::stalls::is_big;
use crate::tune::*;
use crate::types::*;
use crate::way::{share, straight_way, ChargePath};
use crate::Sim;
use glam::{vec2, Vec2};
use std::f32::consts::TAU;

/// A run, from the first moment of the wind-up until it is over.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ram {
    /// Straight on, up to the first hard thing. `path.at(gone)` is where it is.
    pub path: ChargePath,
    /// Metres of it that are behind the runner: 0 all through the wind-up.
    pub gone: f32,
    /// It touches a samurai whose middle is this near its own.
    pub half_width: f32,
    /// The line has stopped turning with the samurai: this is the way it runs.
    pub stands: bool,
}

/// A slam that is wound up: the circle on the floor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SlamRing {
    pub at: Vec2,
    pub radius: f32,
    /// Seconds until it lands.
    pub left: f32,
}

/// What makes a whole one's run, and that of a pair of legs.
struct Run {
    timing: Timing,
    speed: f32,
    girth: f32,
    /// So long it turns with the samurai.
    turns: f32,
    most: u8,
}

const WHOLE: Run = Run { timing: RAM, speed: RAM_SPEED, girth: RAM_GIRTH, turns: RAM_TURNS, most: RAM_MOST };
const LEGS: Run = Run { timing: LEG_RAM, speed: LEG_RAM_SPEED, girth: LEG_RAM_GIRTH, turns: 0.0, most: LEG_RAM_MOST };

/// How fast such a piece runs, and how far at most.
pub(crate) fn ram_run(shape: Shape) -> (f32, f32) {
    let run = run_of(shape);
    (run.speed, run.timing.travel)
}

fn run_of(shape: Shape) -> &'static Run {
    if shape == Shape::Whole {
        &WHOLE
    } else {
        &LEGS
    }
}

/// The line that a piece has before it, if it is about to run or running.
///
/// All through it `aim` is where it is heading and `timer`, `timer2` the place where the line begins.
pub fn ram_of(p: &Piece, ground: Ground) -> Option<Ram> {
    let run = run_of(p.shape);
    let (behind, stands) = match p.mind {
        Mind::WindUp { attack: AttackKind::Ram, t, .. } => (0.0, t > run.turns - 0.5 * DT),
        Mind::Strike { attack: AttackKind::Ram, t, total } => (share(t, total), true),
        _ => return None,
    };
    let path = straight_way(ground, vec2(p.timer, p.timer2), p.aim, run.timing.travel, run.girth);
    Some(Ram { path, gone: behind * path.length(), half_width: run.girth + SAMURAI_RADIUS, stands })
}

/// The circle round a torso that is about to slam.
pub fn slam_of(p: &Piece) -> Option<SlamRing> {
    let Mind::WindUp { attack: AttackKind::Slam, t, total } = p.mind else { return None };
    Some(SlamRing { at: vec2(p.timer, p.timer2), radius: SLAM_RADIUS, left: total - t })
}

/// Whether a run from here would get to somebody there: there is room for the whole width of it until it touches them.
pub fn ram_clear(p: &Piece, to: Vec2, ground: Ground) -> bool {
    let girth = run_of(p.shape).girth;
    let far = (p.pos.distance(to) - girth - SAMURAI_RADIUS).max(0.0);
    geom::is_free_on(ground, p.pos, girth) && straight_way(ground, p.pos, yaw_of(to - p.pos), far, girth).length() > far - 1e-3
}

/// The attack that a piece of a Rammer would make on somebody `dist` away. `None` for what does as a Shuffler's does.
pub(crate) fn pick(p: &Piece, dist: f32) -> Option<Option<(AttackKind, Timing)>> {
    use AttackKind as A;
    let armed = p.parts.any(Parts::ARM_L.with(Parts::ARM_R));
    let (attack, timing) = match p.shape {
        Shape::Whole if dist >= RAM_FROM => (A::Ram, RAM),
        Shape::Whole if !armed => (A::Headbutt, HEADBUTT),
        Shape::Upper if armed => (A::Slam, SLAM),
        Shape::Legs if dist > LEG_CHARGE_MIN => (A::Ram, LEG_RAM),
        _ => return None,
    };
    Some((dist <= timing.range).then_some((attack, timing)))
}

/// Its torso without an arm gets along slower than with one.
pub(crate) fn drags(p: &Piece) -> f32 {
    let bare = p.kind == ZombieKind::Rammer && p.shape == Shape::Upper && !p.parts.any(Parts::ARM_L.with(Parts::ARM_R));
    if bare {
        RAMMER_DRAG.1 / RAMMER_DRAG.0
    } else {
        1.0
    }
}

/// How far somebody stumbles from here on for every metre a second, `t` seconds after the blow.
fn glide(t: f32) -> f32 {
    (1..=((STUMBLE_TIME - t) / DT) as i32).map(|k| (-6.0 * DT * k as f32).exp() * DT).sum()
}

/// Where a samurai will be when they have stopped stumbling, or where they are.
pub(crate) fn comes_to_rest(s: &Samurai) -> Vec2 {
    match s.stance {
        Stance::Stumble { t } => s.pos + s.vel * glide(t),
        _ => s.pos,
    }
}

/// Which way somebody at `at` is thrown by a run along `aim` that touches them from `from`, and how fast: off its line, to the side they are on, or to
/// the other if there is no room. Not to where one of `others` is or will be: then rather to the other side, or past them.
pub(crate) fn aside(ground: Ground, at: Vec2, from: Vec2, aim: f32, half_width: f32, others: &[Vec2]) -> Vec2 {
    let off = (at - from).dot(left(aim));
    let near = if off >= 0.0 { 1.0 } else { -1.0 };
    let past = 2.0 * SAMURAI_RADIUS + 0.05;
    let sides = [(near, half_width - off.abs() + RAM_ASIDE), (-near, half_width + off.abs() + RAM_ASIDE)];
    let ways = [0.0, past, 2.0 * past, 3.0 * past].into_iter().flat_map(|more| sides.map(|(side, far)| (left(aim) * side, far + more)));
    let room = |w: &(Vec2, f32)| straight_way(ground, at, yaw_of(w.0), w.1, SAMURAI_RADIUS).length() > w.1 - 1e-3;
    let free = |w: &(Vec2, f32)| others.iter().all(|o| o.distance(at + w.0 * w.1) >= 2.0 * SAMURAI_RADIUS);
    let (way, far) =
        ways.clone().find(|w| free(w) && room(w)).or_else(|| ways.clone().find(room)).unwrap_or((left(aim) * near, sides[0].1));
    way * (far / glide(0.0))
}

/// What a run came to a stop at.
fn hard_at(ground: Ground, end: Vec2, girth: f32) -> Against {
    let near = girth + 0.02;
    let post = |at: Vec2, r: f32| end.distance(at) < near + r;
    if ground.fallen_stalls().any(|s| geom::rect_distance(end, s.min, s.max) < near) {
        Against::Stall
    } else if ground.arena.posts.iter().any(|o| post(o.pos, o.radius)) || ground.arena.stalls.iter().any(|s| post(s.post, s.radius)) {
        Against::Post
    } else {
        Against::Wall
    }
}

/// What a samurai has yet to be pushed, and how soon they may be pushed again.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Shoved {
    left: Vec2,
    rest: f32,
}

impl Sim {
    /// How many whole Rammers there are.
    pub(crate) fn rammers_up(&self) -> usize {
        self.world.pieces.iter().filter(|p| p.kind == ZombieKind::Rammer && p.shape == Shape::Whole).count()
    }

    /// `t` seconds into the wind-up: for the first part of it the line turns with the samurai. If they go down or leave meanwhile, it turns to the nearest
    /// other it could run at from there; with none the wind-up breaks off. If they LEAVE it needs a place at that other one, like everybody who begins an
    /// attack: those who were at the first may all turn round in the same tick.
    pub(crate) fn point_ram(&mut self, i: usize, t: f32, tokens: &mut [u32; MAX_PLAYERS], max_tokens: u32) {
        let (ground, standing) = (self.ground(), self.standing());
        let p = &self.world.pieces[i];
        let run = run_of(p.shape);
        if t < run.turns + 0.5 * DT && standing.get(p.target as usize).is_none_or(|s| s.distance(p.pos) > 500.0) {
            let had = p.target as usize;
            let left = self.world.players.get(had).is_some_and(|s| !s.connected);
            if left {
                tokens[had] = tokens[had].saturating_sub(1);
            }
            let far = |k: &usize| standing[*k].distance(p.pos);
            let reached = (0..standing.len()).filter(|k| far(k) <= run.timing.range && ram_clear(p, standing[*k], ground));
            let free = reached.filter(|k| !left || self.has_turn(p.shape, *k, tokens, max_tokens));
            if let Some(k) = free.min_by(|a, b| far(a).total_cmp(&far(b))) {
                self.world.pieces[i].target = k as u8;
                tokens[k] += left as u32;
            }
        }
        let p = &mut self.world.pieces[i];
        let to = self.world.players[(p.target as usize).min(self.world.players.len() - 1)].pos - p.pos;
        if t < run_of(p.shape).turns + 0.5 * DT && to.length_squared() > 1e-6 {
            p.aim = yaw_of(to);
        }
    }

    /// One tick of a run, `t` seconds in: along the line that the floor shows, and nowhere else. It is over in the tick after it has got to the end, so
    /// that it touches whoever stands there as well.
    pub(crate) fn run_ram(&mut self, i: usize, t: f32, total: f32) {
        let ground = self.ground();
        let p = &mut self.world.pieces[i];
        let Some(ram) = ram_of(p, ground) else { return };
        let run = run_of(p.shape);
        if !has_struck(AttackKind::Ram, t, total) {
            p.pos = ram.path.at(ram.path.length() * share(t, total)).0;
            p.yaw = p.aim;
            p.vel = dir(p.aim) * (ram.path.length() / total);
            p.mind = Mind::Strike { attack: AttackKind::Ram, t, total };
            self.run_into_things(i, run);
        } else {
            let hard = ram.path.length() < run.timing.travel - 1e-3;
            let total = if hard && p.shape == Shape::Whole { RAM_STUNNED } else { run.timing.recover };
            self.extra[i].against = if hard { hard_at(ground, p.pos, run.girth) } else { Against::Nothing };
            p.vel = Vec2::ZERO;
            p.mind = Mind::Recover { t: 0.0, total };
        }
    }

    /// Whatever has its middle as near the runner's as a samurai's would have to be, in front of it or beside it, flies off to the side it is on: once in
    /// a run, those nearest to the line first, and no more than so many in all. Pairs of legs move only what is small.
    fn run_into_things(&mut self, i: usize, run: &Run) {
        let p = &self.world.pieces[i];
        let (at, aim, id, whole) = (p.pos, p.aim, p.id, p.shape == Shape::Whole);
        let this_run = (id, self.extra[i].ran_at);
        let side = |q: &Piece| (q.pos - at).dot(left(aim));
        while self.extra[i].flung < run.most {
            let met = self.world.pieces.iter().enumerate().filter(|&(j, q)| {
                let d = q.pos - at;
                j != i
                    && d.length() < run.girth + SAMURAI_RADIUS
                    && d.dot(dir(aim)) > -HIT_PAD
                    && (whole || is_small(q.shape))
                    && !matches!(q.mind, Mind::Arrive { .. })
                    && !crate::mind::out_of_it(q)
                    && q.y < RAM_HEIGHT
                    && self.extra[j].flung_by != this_run
            });
            let next = met.min_by(|a, b| side(a.1).abs().total_cmp(&side(b.1).abs()).then(a.1.id.cmp(&b.1.id)));
            let Some((j, q)) = next else { break };
            let way = left(aim) * if side(q) >= 0.0 { 1.0 } else { -1.0 };
            let far = if q.shape == Shape::Whole { RAM_KNOCKS } else { RAM_FLINGS };
            self.extra[i].flung += 1;
            self.extra[j].flung_by = this_run;
            self.fling(j, way, far, id);
        }
    }

    /// The fists come down: small parts in the circle fly outwards. Whom it hurts is found out with all other blows.
    pub(crate) fn land_slam(&mut self, i: usize) {
        let p = &self.world.pieces[i];
        let (at, id) = (p.pos, p.id);
        self.events.push(Event::Slammed { piece: id, pos: at });
        for j in 0..self.world.pieces.len() {
            let q = &self.world.pieces[j];
            let inside = is_small(q.shape) && q.pos.distance(at) <= SLAM_RADIUS && q.y < RAM_HEIGHT && !crate::mind::out_of_it(q);
            if j != i && inside {
                let way = (q.pos - at).try_normalize().unwrap_or(dir(q.phase * TAU));
                self.fling(j, way, SLAM_FLINGS, id);
            }
        }
    }

    /// Sends a piece off `way`, so many metres in all; where something hard is nearer than that, the nearest way that has room, or the longest. Whoever is
    /// whole falls over. It counts as a blow.
    pub(crate) fn fling(&mut self, j: usize, way: Vec2, far: f32, by: PieceId) {
        let ground = self.ground();
        let q = &self.world.pieces[j];
        // What is small goes under a stall that has come down, as ever. Whoever is partly under one flies from where the shortest way out ends.
        let ground = if is_big(q.shape) { ground } else { Ground { fallen: 0, ..ground } };
        let start = q.pos + geom::way_out(ground, q.pos, radius_of(q.shape)).unwrap_or_default();
        let room = |k: i32| {
            // Straight there, then a little to one side, to the other, further to the one, and so on, but never back across the line.
            let turn = (k + 1) / 2 * if k % 2 == 0 { 1 } else { -1 };
            let yaw = yaw_of(way) + turn as f32 * TAU / KNOCK_WAYS as f32;
            (dir(yaw), straight_way(ground, start, yaw, far, radius_of(q.shape)).length())
        };
        let mut ways = (0..KNOCK_WAYS / 2 - 1).map(room);
        let clear = ways.clone().find(|w| w.1 > far - 1e-3);
        let first = ways.next().unwrap_or((way, 0.0));
        let (way, far) = clear.unwrap_or_else(|| ways.fold(first, |best, w| if w.1 > best.1 { w } else { best }));
        let whole = q.shape == Shape::Whole;
        let q = &mut self.world.pieces[j];
        // As it slows down it gets exactly so far.
        q.vel = way * far * ((throw_decay(ground.place) * DT).exp_m1() / DT);
        if whole {
            (q.vy, q.mind) = (STALL_POP, Mind::Tripped { t: 0.0, total: TRIP_TIME });
        } else {
            (q.vy, q.aim) = (CUT_POP_LOOSE, yaw_of(way));
            q.mind = Mind::Tumble { t: 0.0, total: FLUNG_TUMBLE };
        }
        let (id, tick) = (q.id, self.world.tick);
        let extra = &mut self.extra[j];
        (extra.drive, extra.hit_at, extra.flung_at) = (0.0, tick, tick);
        if let Some(n) = self.homes.of(id) {
            self.stay(n, j);
        }
        // Nor is it on its way to another half any more: after a blow they part at once.
        if let Some(n) = self.mend_of(id) {
            self.mends.pairs[n] = None;
        }
        // And whoever is bowled over lets go of what it carries.
        self.let_go(id);
        self.events.push(Event::Flung { by, piece: id, dir: way });
    }

    /// Tells of every run that is over, however that came about.
    pub(crate) fn tell_whose_run_is_over(&mut self) {
        let running = |p: &Piece| matches!(p.mind, Mind::Strike { attack: AttackKind::Ram, .. });
        let pieces = &self.world.pieces;
        for n in (0..self.rams.len()).rev() {
            let at = pieces.iter().position(|p| p.id == self.rams[n]);
            if at.is_some_and(|i| running(&pieces[i])) {
                continue;
            }
            let piece = self.rams.swap_remove(n);
            let by_itself = at.filter(|&i| matches!(pieces[i].mind, Mind::Recover { .. }));
            self.events.push(Event::RamOver { piece, against: by_itself.map_or(Against::Blow, |i| self.extra[i].against) });
        }
        for p in pieces.iter().filter(|p| running(p)) {
            if !self.rams.contains(&p.id) {
                self.rams.push(p.id);
            }
        }
    }

    /// Moves on whoever is being pushed: a little every tick, on top of their own steps, and no further than up to something hard.
    pub(crate) fn step_shoves(&mut self) {
        let ground = self.ground();
        for (s, shove) in self.world.players.iter_mut().zip(&mut self.shoved) {
            shove.rest = (shove.rest - DT).max(0.0);
            if shove.left == Vec2::ZERO {
                continue;
            }
            let step = shove.left.clamp_length_max(SHOVE_SPEED * DT);
            let solid = s.y <= BARRIER_CLEAR_Y;
            let got = geom::collide_on(ground, s.pos + step, SAMURAI_RADIUS, solid, solid);
            let stopped = !s.connected || matches!(s.stance, Stance::Down { .. }) || got.distance(s.pos + step) > 1e-4;
            if stopped {
                shove.left = Vec2::ZERO;
            } else {
                s.pos = got;
                shove.left = if shove.left.distance(step) < 1e-4 { Vec2::ZERO } else { shove.left - step };
            }
        }
    }

    /// Whoever is touched by what a run or a slam has thrown will be pushed the way it flies.
    pub(crate) fn feel_what_flies(&mut self) {
        for (k, s) in self.world.players.iter().enumerate() {
            if self.shoved[k].rest > 0.0 || !s.connected || matches!(s.stance, Stance::Down { .. }) {
                continue;
            }
            let touches = |(p, extra): &(&Piece, &crate::Extra)| {
                let to = s.pos - p.pos;
                // Not what a blade has gone at since.
                let flies = extra.flung_at != 0 && extra.flung_at == extra.hit_at && matches!(p.mind, Mind::Tumble { .. });
                flies
                    && p.vel.length() > FLYING
                    && p.vel.dot(to) > 0.0
                    && to.length() < radius_of(p.shape) + SAMURAI_RADIUS
                    && s.y < p.y + 0.5
            };
            let near = |p: &Piece| p.pos.distance_squared(s.pos);
            let all = self.world.pieces.iter().zip(&self.extra).filter(touches).map(|(p, _)| p);
            let Some(p) = all.min_by(|a, b| near(a).total_cmp(&near(b)).then(a.id.cmp(&b.id))) else { continue };
            let way = p.vel.normalize_or_zero();
            self.shoved[k] = Shoved { left: way * SHOVE, rest: SHOVE_REST };
            self.events.push(Event::Shoved { player: k as u8, piece: p.id, dir: way });
        }
    }
}
