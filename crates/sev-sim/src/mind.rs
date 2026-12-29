//! How pieces think, move and attack.

use crate::bodies::keeps_off;
use crate::cut::radius_of;
use crate::director::secs;
use crate::geom::{self, dir, left, wrap, yaw_of};
use crate::place::steam_at;
use crate::ram::{self, ram_clear, ram_of};
use crate::stalls::is_big;
use crate::tune::*;
use crate::types::*;
use crate::way::{crooked, line_of, share};
use crate::{Ground, Sim};
use glam::Vec2;
use std::f32::consts::{PI, TAU};

/// The band and floor shape of an attack. `kind` only changes the boxer's swats and arm.
pub fn attack_shape(attack: AttackKind, kind: ZombieKind) -> (Band, Footprint) {
    use AttackKind as A;
    use Band::{All, High, Low};
    let boxer = kind == ZombieKind::Boxer;
    let arc = |(radius, half_angle): (f32, f32)| Footprint::Arc { radius, half_angle };
    let lane = |(length, half_width): (f32, f32)| Footprint::Lane { length, half_width };
    match attack {
        A::Swat => (High, arc(if boxer { BOXER_SWAT_ARC } else { SWAT_ARC })),
        A::Dash => (All, lane((DASH_SPEED * DASH_TIME, DASH_RADIUS))),
        A::Jab => (High, lane(JAB_LANE)),
        A::Headbutt => (Low, lane(HEADBUTT_LANE)),
        A::Kick => (Low, arc(KICK_ARC)),
        A::LegCharge => (Low, lane((CROOKED_CHARGE.travel, CHARGE_HALF_WIDTH))),
        A::ArmSwing => (Low, if boxer { lane(BOXER_ARM_LANE) } else { arc(ARM_ARC) }),
        A::GlovePunch => (Low, lane(GLOVE_LANE)),
        A::Trip => (Low, arc(TRIP_ARC)),
        A::AnkleGrab => (Low, arc(GRAB_ARC)),
        A::Mousetrap => (Low, Footprint::Circle { radius: MOUSETRAP_RADIUS }),
        A::Spring => (Low, lane(SPRING_LANE)),
        A::Hug => (High, lane(HUG_LANE)),
        A::Thump => (Low, Footprint::Circle { radius: THUMP_RADIUS }),
        A::Hop => (Low, lane((HOP_LENGTH, HOP_HALF_WIDTH))),
        // At its longest and widest: where it really goes, and a pair of legs', says `ram_of`.
        A::Ram => (All, lane((RAM.travel, RAM_GIRTH + SAMURAI_RADIUS))),
        A::Slam => (Low, Footprint::Circle { radius: SLAM_RADIUS }),
        // It comes from above. Round where it comes down, not round whoever throws.
        A::Throw => (All, Footprint::Circle { radius: THROW_RADIUS }),
    }
}

/// Whether `point` is inside a footprint anchored at `origin` along `aim`. `reached` limits how far down a lane the blow has got.
pub fn footprint_hits(shape: Footprint, origin: Vec2, aim: f32, point: Vec2, reached: f32) -> bool {
    let d = point - origin;
    match shape {
        Footprint::Circle { radius } => d.length() <= radius + HIT_PAD,
        Footprint::Arc { radius, half_angle } => {
            let dist = d.length();
            dist <= radius + HIT_PAD && (dist < POINT_BLANK || wrap(yaw_of(d) - aim).abs() <= half_angle + HIT_PAD / dist)
        }
        Footprint::Lane { length, half_width } => {
            let along = d.dot(dir(aim));
            let side = d.dot(left(aim));
            along >= -HIT_PAD && along <= (length + HIT_PAD).min(reached) && side.abs() <= half_width + HIT_PAD
        }
    }
}

/// Where the blow of this piece is struck from in this tick, if it began at `began`. An arm goes with its body: whoever is shouldered or pushed aside as they strike takes the blow
/// along, and nothing stays behind that could hurt. What its own lunge has taken it is not counted. What lies on the floor stays there, whoever is moved:
/// the line of a run and the circle of a slam.
pub fn struck_from(p: &Piece, began: Vec2) -> Vec2 {
    let Mind::Strike { attack, t, .. } = p.mind else { return p.pos };
    if is_charge(attack) || attack == AttackKind::Slam {
        return began;
    }
    let way = dir(p.aim);
    let went = (p.vel.dot(way) * t).max(0.0);
    p.pos - way * (p.pos - began).dot(way).clamp(0.0, went)
}

/// Attacks that are the body itself running down its line. The line on the floor only says where: it hurts whom the body touches.
pub fn is_charge(attack: AttackKind) -> bool {
    matches!(attack, AttackKind::Dash | AttackKind::LegCharge | AttackKind::Spring | AttackKind::Hop | AttackKind::Ram)
}

/// Whether whoever has wound up for `t` seconds strikes now: in the tick that is nearest to its end.
fn has_wound_up(t: f32, total: f32) -> bool {
    t > total - 0.5 * DT
}

/// Whether a strike is over, `t` seconds into it.
pub(crate) fn has_struck(attack: AttackKind, t: f32, total: f32) -> bool {
    match attack {
        // It stands for a tick where its line ends.
        AttackKind::Ram => t >= total + 0.5 * DT,
        // So many steps down a line.
        AttackKind::Dash | AttackKind::LegCharge | AttackKind::Hop => share(t, total) >= 1.0,
        _ => t >= total - 1e-4,
    }
}

/// In how many ticks from now the rules go on from this wind-up or strike to what comes after it, unless something comes between. For whoever has to know
/// the tick beforehand: it is counted here as it is counted below, and nowhere else.
pub fn ticks_left(mind: &Mind) -> Option<u32> {
    let (mut t, winds, attack, total) = match *mind {
        Mind::WindUp { attack, t, total } => (t, true, attack, total),
        Mind::Strike { attack, t, total } => (t, false, attack, total),
        _ => return None,
    };
    // Nothing takes anywhere near this long.
    (1..=600).find(|_| {
        t += DT;
        if winds {
            has_wound_up(t, total)
        } else {
            has_struck(attack, t, total)
        }
    })
}

/// Whether somebody running along `aim` at `pos` bumps into `point`: with its front or its side, not with what it has left behind.
fn runs_into(pos: Vec2, aim: f32, r: f32, point: Vec2) -> bool {
    let d = point - pos;
    d.length() < r + SAMURAI_RADIUS && d.dot(dir(aim)) > -HIT_PAD
}

pub(crate) fn walk_speed(shape: Shape, kind: ZombieKind) -> f32 {
    use ZombieKind as K;
    if kind == K::Rammer && !matches!(shape, Shape::Whole | Shape::Upper) {
        return walk_speed(shape, K::Shuffler) * RAMMER_LOOSE;
    }
    match shape {
        Shape::Whole => match kind {
            K::Shuffler | K::Drummer | K::Stitcher | K::Lobber => SHUFFLER_SPEED,
            K::Hugger => HUGGER_SPEED,
            K::Sprinter => SPRINTER_SPEED,
            K::Boxer => BOXER_SPEED,
            K::Rammer => RAMMER_SPEED,
        },
        Shape::Upper => match kind {
            K::Sprinter => SPRINTER_DRAG_SPEED,
            K::Rammer => RAMMER_DRAG.0,
            _ => DRAG_SPEED,
        },
        Shape::Legs => {
            if kind == K::Boxer {
                BOXER_LEGS_SPEED
            } else {
                LEGS_SPEED
            }
        }
        Shape::Arm => ARM_HOP_SPEED,
        Shape::Sleeve => SLEEVE_SPEED,
        Shape::Hand => {
            if kind == K::Boxer {
                GLOVE_HOP_SPEED
            } else {
                HAND_BURST_SPEED
            }
        }
        Shape::Palm => PALM_HOP_SPEED,
        Shape::Fingers => FINGERS_SPEED,
        Shape::Leg => {
            if kind == K::Sprinter {
                SPRINTER_LEG_SPEED
            } else {
                LEG_SPEED
            }
        }
    }
}

/// Carried, in the air or in the water: nothing touches it.
pub(crate) fn out_of_it(p: &Piece) -> bool {
    matches!(p.mind, Mind::Held { .. } | Mind::Away { .. } | Mind::Thrown { .. })
}

/// Speed now, with hops, bursts and pauses. `clock` is seconds plus the piece's own phase.
fn gait(shape: Shape, kind: ZombieKind, clock: f32) -> f32 {
    let top = walk_speed(shape, kind);
    let hop = |period: f32| (clock / period * TAU).sin().max(0.0) * PI;
    match shape {
        Shape::Arm => top * hop(ARM_HOP_PERIOD),
        Shape::Sleeve => top * hop(SLEEVE_HOP_PERIOD),
        Shape::Leg => top * hop(LEG_HOP_PERIOD),
        Shape::Hand if kind == ZombieKind::Boxer => top * hop(GLOVE_HOP_PERIOD),
        Shape::Hand => {
            if clock % HAND_PERIOD < HAND_BURST {
                top
            } else {
                0.0
            }
        }
        Shape::Palm => {
            if clock % PALM_PERIOD < PALM_BURST {
                top
            } else {
                0.0
            }
        }
        _ => top,
    }
}

/// The attack a piece would make on a target `dist` away, if in range.
fn pick_attack(p: &Piece, dist: f32) -> Option<(AttackKind, Timing)> {
    use AttackKind as A;
    if let Some(own) = Some(p).filter(|p| p.kind == ZombieKind::Rammer).and_then(|p| ram::pick(p, dist)) {
        return own;
    }
    let (boxer, bare) = (p.kind == ZombieKind::Boxer, !p.parts.any(Parts::ARM_L.with(Parts::ARM_R)));
    let (attack, timing) = match p.shape {
        // Without arms it has only its head to hit with.
        Shape::Whole if matches!(p.kind, ZombieKind::Shuffler | ZombieKind::Lobber) && bare => (A::Headbutt, HEADBUTT),
        Shape::Whole => match p.kind {
            ZombieKind::Shuffler | ZombieKind::Drummer | ZombieKind::Rammer | ZombieKind::Stitcher | ZombieKind::Lobber => (A::Swat, SWAT),
            ZombieKind::Hugger => (A::Hug, HUG),
            ZombieKind::Sprinter => (A::Dash, DASH),
            ZombieKind::Boxer => (A::Jab, JAB),
        },
        Shape::Upper if bare => (A::Headbutt, HEADBUTT),
        Shape::Upper => (A::Swat, if boxer { BOXER_UPPER_SWAT } else { UPPER_SWAT }),
        Shape::Legs if p.kind == ZombieKind::Sprinter && dist > LEG_CHARGE_MIN => (A::LegCharge, CROOKED_CHARGE),
        Shape::Legs => (A::Kick, KICK),
        Shape::Arm => (A::ArmSwing, if boxer { BOXER_ARM_PUNCH } else { ARM_SWING }),
        Shape::Sleeve => (A::Trip, TRIP),
        Shape::Hand if boxer => (A::GlovePunch, GLOVE_PUNCH),
        Shape::Hand => (A::AnkleGrab, ANKLE_GRAB),
        Shape::Palm => (A::Mousetrap, MOUSETRAP),
        Shape::Fingers => (A::Spring, SPRING),
        Shape::Leg if p.kind == ZombieKind::Sprinter => (A::Hop, HOP),
        Shape::Leg => (A::Trip, LEG_TRIP),
    };
    (dist <= timing.range).then_some((attack, timing))
}

impl Sim {
    /// Nearest standing player, with hysteresis. `None` when nobody can be chased.
    pub(crate) fn choose_target(&self, i: usize) -> Option<usize> {
        let p = &self.world.pieces[i];
        let standing = |s: &Samurai| s.connected && !matches!(s.stance, Stance::Down { .. });
        let mut best: Option<(usize, f32)> = None;
        for (k, s) in self.world.players.iter().enumerate() {
            let d = s.pos.distance(p.pos);
            if standing(s) && best.is_none_or(|b| d < b.1) {
                best = Some((k, d));
            }
        }
        let (k, d) = best?;
        let cur = p.target as usize;
        if let Some(s) = self.world.players.get(cur) {
            let dc = s.pos.distance(p.pos);
            if standing(s) && !(d < dc * 0.75 && dc - d > 1.0) {
                return Some(cur);
            }
        }
        Some(k)
    }

    pub(crate) fn think(&mut self) {
        self.map_big_ways();
        if self.world.tick % NAV_REFRESH == 1 {
            for (k, s) in self.world.players.iter().enumerate() {
                if k % 2 == 0 {
                    self.nav.flood(s.pos, &mut self.fields[k]);
                }
            }
        } else if self.world.tick % NAV_REFRESH == 7 {
            for (k, s) in self.world.players.iter().enumerate() {
                if k % 2 == 1 {
                    self.nav.flood(s.pos, &mut self.fields[k]);
                }
            }
        }
        let most = if self.config.scenario == Scenario::Night && self.alone() { ALONE_ATTACKERS[self.act() as usize] } else { TOKENS_MAX };
        let max_tokens = (TOKENS_BASE + self.world.score.seconds() / TOKEN_PERIOD).min(most);
        let mut tokens = [0u32; MAX_PLAYERS];
        for p in &self.world.pieces {
            // What is thrown keeps the place of whoever threw it until it is down.
            let let_go = matches!(p.mind, Mind::Strike { attack: AttackKind::Throw, .. });
            if matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. } | Mind::Thrown { .. }) && !let_go {
                tokens[(p.target as usize).min(MAX_PLAYERS - 1)] += 1;
            }
        }
        let runs = |p: &&Piece| matches!(p.mind, Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } if crooked(attack).is_some());
        self.crooked = self.world.pieces.iter().filter(runs).count();
        // For each samurai by themselves: whoever is whole and close by them has a turn kept, unless one of its like is at them.
        for (k, s) in self.world.players.iter().enumerate() {
            let whole = || self.world.pieces.iter().filter(|p| p.shape == Shape::Whole && p.target as usize == k);
            let at_it = whole().any(|p| matches!(p.mind, Mind::WindUp { .. } | Mind::Strike { .. }));
            // Whoever fetches or holds something to throw does not wait for one.
            let waits = whole().any(|p| p.mind == Mind::Roam && s.pos.distance(p.pos) < TURN_KEPT && self.lobs.of(p.id).is_none());
            self.turn_kept[k] = !at_it && waits;
        }
        for i in 0..self.world.pieces.len() {
            self.think_one(i, &mut tokens, max_tokens);
        }
        self.tell_whose_run_is_over();
    }

    /// A stall has come down across a crooked way, or has been lifted off one: the line on the floor would no longer be the true one. Whoever was
    /// about to run it, or is running it, breaks off.
    fn break_off(&mut self, was: Ground, now: Ground) {
        for (p, extra) in self.world.pieces.iter_mut().zip(&mut self.extra) {
            let (Some(a), Some(b)) = (line_of(p, was), line_of(p, now)) else { continue };
            let runs = matches!(p.mind, Mind::Strike { .. });
            let changed = if let Some(ram) = ram_of(p, was) {
                extra.against = Against::Stall;
                // As long as a Rammer's line turns, it turns with the ground as well.
                ram.stands && a.path != b.path || !runs && !geom::is_free_on(now, p.pos, ram.half_width - SAMURAI_RADIUS)
            } else {
                a.path != b.path
            };
            if changed {
                p.vel = Vec2::ZERO;
                p.aim = p.yaw;
                p.mind = if runs { Mind::Recover { t: 0.0, total: extra.recover } } else { Mind::Roam };
                extra.cooldown = 1.0;
            }
        }
    }

    /// One tick of a charge or hop: along the way that the floor shows, and nowhere else.
    fn run_down(&mut self, i: usize, attack: AttackKind, t: f32, total: f32) {
        let ground = self.ground();
        let Some(line) = line_of(&self.world.pieces[i], ground) else { return };
        let (p, extra) = (&mut self.world.pieces[i], &mut self.extra[i]);
        let (long, behind) = (line.path.length(), share(t, total));
        let (at, yaw) = line.path.at(long * behind);
        p.pos = at;
        if long > 1e-4 {
            p.yaw = yaw;
        }
        p.vel = dir(p.yaw) * (long / total);
        p.mind = if has_struck(attack, t, total) {
            // From here on it goes by where it is heading now.
            p.aim = p.yaw;
            // On a wet floor a dash that met nobody, and nothing hard, cannot stop.
            extra.slide = ground.place == Place::Bath && attack == AttackKind::Dash && extra.struck == 0 && !line.short;
            Mind::Recover { t: 0.0, total: extra.recover + if extra.slide { DASH_SLIDE_TIME } else { 0.0 } }
        } else {
            Mind::Strike { attack, t, total }
        };
    }

    /// Keeps the grid and fields that big pieces go by while a stall is down.
    fn map_big_ways(&mut self) {
        let ground = self.ground();
        let (before, changed) = (self.wide_for, ground.fallen != self.wide_for);
        self.wide_for = ground.fallen;
        if changed {
            self.break_off(Ground { fallen: before, ..ground }, ground);
        }
        if ground.fallen == 0 {
            return;
        }
        if changed {
            self.wide.block_stalls(&self.nav, ground);
        }
        for (k, s) in self.world.players.iter().enumerate() {
            // Between the ticks on which the other fields are done.
            if changed || self.world.tick % NAV_REFRESH == [4, 10][k % 2] {
                self.wide.flood(s.pos, &mut self.wide_fields[k]);
            }
        }
    }

    fn think_one(&mut self, i: usize, tokens: &mut [u32; MAX_PLAYERS], max_tokens: u32) {
        let (arena, ground) = (self.arena, self.ground());
        let mind = self.world.pieces[i].mind;
        match mind {
            Mind::Arrive { t } => {
                let p = &mut self.world.pieces[i];
                p.vel = dir(p.yaw) * 0.7;
                p.mind = if t + DT >= ARRIVE_TIME { Mind::Roam } else { Mind::Arrive { t: t + DT } };
            }
            Mind::Tumble { t, total } | Mind::Tripped { t, total } => {
                let tripped = matches!(mind, Mind::Tripped { .. });
                let p = &mut self.world.pieces[i];
                p.vel *= (-throw_decay(ground.place) * DT).exp();
                let t = t + DT;
                if t >= total {
                    p.mind = Mind::Roam;
                    self.extra[i].cooldown = 0.2;
                } else if tripped {
                    p.mind = Mind::Tripped { t, total };
                } else {
                    p.mind = Mind::Tumble { t, total };
                }
            }
            Mind::WindUp { attack, t, total } => {
                let t = t + DT;
                if attack == AttackKind::Ram {
                    self.point_ram(i, t, tokens, max_tokens);
                }
                let total = self.waits_for_sight(i).unwrap_or(total);
                let target = self.world.pieces[i].target as usize;
                // Never carry on at a fallen player while someone is standing.
                let off = self.world.players.get(target).is_none_or(|s| !s.connected || matches!(s.stance, Stance::Down { .. }));
                let crooked = crooked(attack).is_some();
                let p = &mut self.world.pieces[i];
                p.vel = Vec2::ZERO;
                p.yaw = geom::turn_towards(p.yaw, p.aim, 10.0 * DT);
                if off {
                    p.mind = Mind::Roam;
                } else if has_wound_up(t, total) {
                    p.yaw = p.aim;
                    let extra = &mut self.extra[i];
                    extra.slide = false;
                    (extra.ran_at, extra.flung) = (self.world.tick, 0);
                    let line = line_of(p, ground);
                    let active = line.as_ref().map_or(extra.active, |line| line.ticks as f32 * DT);
                    p.mind = Mind::Strike { attack, t: 0.0, total: active };
                    if line.is_some() {
                        // From where the line on the floor begins.
                        p.pos = Vec2::new(p.timer, p.timer2);
                    }
                    if crooked {
                        self.extra[i].hop_at = self.world.tick + secs(active + HOP_REST);
                    }
                    p.timer = p.pos.x;
                    p.timer2 = p.pos.y;
                    self.events.push(Event::Strike { piece: p.id, attack });
                    if attack == AttackKind::Slam {
                        self.land_slam(i);
                    }
                    if attack == AttackKind::Throw {
                        self.let_fly(i);
                    }
                } else {
                    p.mind = Mind::WindUp { attack, t, total };
                }
            }
            Mind::Strike { attack, t, total } => {
                let t = t + DT;
                if crooked(attack).is_some() || attack == AttackKind::Dash {
                    return self.run_down(i, attack, t, total);
                }
                if attack == AttackKind::Ram {
                    return self.run_ram(i, t, total);
                }
                let travel = self.extra[i].travel;
                let p = &mut self.world.pieces[i];
                p.vel = dir(p.aim) * (travel / total);
                if has_struck(attack, t, total) {
                    p.mind = Mind::Recover { t: 0.0, total: self.extra[i].recover };
                } else {
                    p.mind = Mind::Strike { attack, t, total };
                }
            }
            Mind::Recover { t, total } => {
                let p = &mut self.world.pieces[i];
                p.vel = if self.extra[i].slide && t < DASH_SLIDE_TIME {
                    // Slowing evenly to a stop, DASH_SLIDE further on.
                    dir(p.aim) * (2.0 * DASH_SLIDE / DASH_SLIDE_TIME) * (1.0 - (t + DT * 0.5) / DASH_SLIDE_TIME).max(0.0)
                } else {
                    Vec2::ZERO
                };
                if t + DT >= total {
                    p.mind = Mind::Roam;
                    self.extra[i].cooldown = self.rng.range(0.3, 1.0);
                } else {
                    p.mind = Mind::Recover { t: t + DT, total };
                }
            }
            Mind::Roam => self.roam(i, tokens, max_tokens),
            // Where it is, is up to whoever carries it.
            Mind::Held { .. } => {
                self.world.pieces[i].vel = Vec2::ZERO;
                return;
            }
            Mind::Thrown { .. } => return self.fly(i),
            Mind::Drum { t } => {
                let p = &mut self.world.pieces[i];
                p.vel = Vec2::ZERO;
                p.mind = Mind::Drum { t: t + DT };
            }
            Mind::Away { t, total } => {
                let p = &mut self.world.pieces[i];
                p.vel = Vec2::ZERO;
                p.mind = if t + DT >= total { Mind::Roam } else { Mind::Away { t: t + DT, total } };
                if !arena.pools.is_empty() {
                    self.float(i, t, total);
                    return;
                }
            }
        }
        // Barriers slow a climbing whole; everything is kept out of blocks and in bounds.
        let p = &mut self.world.pieces[i];
        let mut vel = p.vel;
        if p.shape == Shape::Whole && arena.barriers.iter().any(|b| geom::rect_distance(p.pos, b.min, b.max) < 0.35) {
            vel *= CLAMBER_MUL;
        }
        if let Mind::Tumble { .. } = p.mind {
            vel += dir(p.aim) * self.extra[i].drive;
        }
        let want = p.pos + vel * DT;
        // Loose pieces that are thrown can come down in the pool; everything else is kept out as by a wall.
        let wet = p.shape != Shape::Whole && (matches!(p.mind, Mind::Tumble { .. }) || geom::pool_at(arena, p.pos).is_some());
        let got = if wet {
            geom::collide_wet(ground, want, radius_of(p.shape), is_big(p.shape))
        } else {
            geom::collide_on(ground, want, radius_of(p.shape), false, is_big(p.shape))
        };
        if got.distance_squared(want) > 1e-8 {
            let n = (got - want).normalize_or_zero();
            let into = p.vel.dot(n);
            if let Mind::Tumble { .. } = p.mind {
                // Bounce off walls, posts and the pond's edge.
                if into < 0.0 {
                    p.vel -= n * into * 1.6;
                }
                let h = dir(p.aim);
                if h.dot(n) < 0.0 {
                    p.aim = yaw_of(h - n * h.dot(n) * 2.0);
                }
            }
        }
        p.pos = got;
        // Height: pieces pop, fall and bounce.
        if p.y > 0.0 || p.vy > 0.0 {
            p.vy -= GRAVITY * DT;
            p.y += p.vy * DT;
            if p.y <= 0.0 {
                p.y = 0.0;
                p.vy = if p.vy < -1.5 { -p.vy * RESTITUTION } else { 0.0 };
            }
        }
        if wet && p.y <= 0.0 {
            if geom::pool_at(arena, p.pos).is_some() {
                self.splash(i);
            } else if !matches!(p.mind, Mind::Tumble { .. }) {
                // It has come down on the edge and is done tumbling: from here on the water is a wall to it.
                p.pos = geom::collide_on(ground, p.pos, radius_of(p.shape), false, is_big(p.shape));
            }
        }
    }

    /// Into the water: the way out is by the nearest edge that there is room to climb on to.
    fn splash(&mut self, i: usize) {
        let arena = self.arena;
        let p = &mut self.world.pieces[i];
        let Some(pool) = geom::pool_at(arena, p.pos) else { return };
        let (at, out) = (p.pos, radius_of(p.shape) + 0.05);
        // Straight across, or a step further from the corners: the bridges' posts stand there.
        let inner = Vec2::ONE.min((pool.max - pool.min) * 0.5);
        let sides = [at, at.clamp(pool.min + inner, pool.max - inner)].map(|at| {
            [
                (Vec2::new(pool.min.x, at.y), Vec2::NEG_X),
                (Vec2::new(pool.max.x, at.y), Vec2::X),
                (Vec2::new(at.x, pool.min.y), Vec2::NEG_Y),
                (Vec2::new(at.x, pool.max.y), Vec2::Y),
            ]
        });
        // Room to stand, and no post in the way up.
        let r = radius_of(p.shape);
        let clear = |s: &(Vec2, Vec2)| [0.0, 0.5].iter().all(|k| geom::is_free_over_water(arena, s.0 + s.1 * out * k, r));
        let dry = |s: &&(Vec2, Vec2)| geom::is_free(arena, s.0 + s.1 * out, r) && clear(s);
        let near = |a: &&(Vec2, Vec2), b: &&(Vec2, Vec2)| a.0.distance_squared(at).total_cmp(&b.0.distance_squared(at));
        let &(edge, away) = sides.as_flattened().iter().filter(dry).min_by(near).unwrap_or(&sides[0][0]);
        let stand = edge + away * out;
        (p.timer, p.timer2) = (stand.x, stand.y);
        p.aim = yaw_of(away);
        (p.vel, p.y, p.vy) = (Vec2::ZERO, 0.0, 0.0);
        p.mind = Mind::Away { t: 0.0, total: edge.distance(at) / FLOAT_SPEED + CLIMB_TIME };
    }

    /// One tick in the water, `t` seconds in: floating to the edge, then up and out. `aim` points the way out.
    fn float(&mut self, i: usize, t: f32, total: f32) {
        let arena = self.arena;
        let p = &mut self.world.pieces[i];
        let stand = Vec2::new(p.timer, p.timer2);
        let out = radius_of(p.shape) + 0.05;
        let climbing = t + DT > total - CLIMB_TIME;
        let (to, speed) = if climbing { (stand, out / CLIMB_TIME) } else { (stand - dir(p.aim) * out, FLOAT_SPEED) };
        let step = (to - p.pos).clamp_length_max(speed * DT);
        p.vel = step / DT;
        p.yaw = geom::turn_towards(p.yaw, p.aim, 4.0 * DT);
        p.pos += step;
        if t + DT >= total {
            // Whoever was pushed aside on the way out, to make room for a samurai, stays where they are: they do not leap back.
            if p.pos.distance(stand) < radius_of(p.shape) || geom::pool_at(arena, p.pos).is_some() {
                p.pos = stand;
            }
            p.vel = Vec2::ZERO;
            self.extra[i].cooldown = 0.2;
        }
    }

    /// Whether there is a place for one more of this shape among those who are at the samurai `k`.
    pub(crate) fn has_turn(&self, shape: Shape, k: usize, tokens: &[u32; MAX_PLAYERS], max_tokens: u32) -> bool {
        // With three or four there is a most for all of them together.
        let mob = |kept: u32| self.world.players.len() < 3 || tokens.iter().sum::<u32>() + kept < MOB_ATTACKERS;
        let loose = shape != Shape::Whole;
        // Loose parts leave a turn to whoever is whole and close by: else those would stand behind a heap for good. So do they among those at them all.
        let kept = (loose && self.turn_kept[k]) as u32;
        let all_kept = if loose { self.turn_kept.iter().filter(|k| **k).count() as u32 } else { 0 };
        tokens[k] + kept < max_tokens && mob(all_kept)
    }

    fn roam(&mut self, i: usize, tokens: &mut [u32; MAX_PLAYERS], max_tokens: u32) {
        if let Some(n) = self.homes.of(self.world.pieces[i].id) {
            return self.run_home(i, n);
        }
        if let Some(n) = self.lobs.of(self.world.pieces[i].id) {
            return self.go_lobbing(i, n, tokens, max_tokens);
        }
        let Some(k) = self.choose_target(i) else {
            self.world.pieces[i].vel = Vec2::ZERO;
            return;
        };
        let (goal, goal_vel) = (self.world.players[k].pos, self.world.players[k].vel);
        self.extra[i].cooldown = (self.extra[i].cooldown - DT).max(0.0);
        let cooldown = self.extra[i].cooldown;
        let clock = self.world.tick as f32 * DT + self.world.pieces[i].phase * 7.0;
        let wide = self.wide_for != 0 && is_big(self.world.pieces[i].shape);
        let (nav, field) = if wide { (&self.wide, &self.wide_fields[k]) } else { (&self.nav, &self.fields[k]) };
        let mend = self.mend_of(self.world.pieces[i].id);
        let errand = self.errand(self.world.pieces[i].id);
        let (place, ticks, ground) = (self.config.place, self.world.score.ticks, self.ground());
        let hidden = |at: Vec2| place == Place::Bath && steam_at(ticks, at) >= STEAM_HIDES;
        let steamed = hidden(goal) || hidden(self.world.pieces[i].pos);
        let many = self.many();
        let has_token = self.has_turn(self.world.pieces[i].shape, k, tokens, max_tokens);
        let p = &mut self.world.pieces[i];
        p.target = k as u8;
        let to = goal - p.pos;
        let dist = to.length();
        let sight = dist < 10.0 && nav.line_clear(p.pos, goal);
        let mut toward = if sight { to / dist.max(1e-6) } else { nav.downhill(field, p.pos).unwrap_or(to / dist.max(1e-6)) };
        // On the way to its other half it leaves everybody alone who keeps clear of it.
        let mend = mend.filter(|_| dist > MEND_SHY);
        let sight = sight && mend.is_none();
        if let Some(n) = mend {
            let m = self.mends.pairs[n].unwrap();
            let is_body = p.id == m.body;
            let other = if is_body { m.part_at } else { m.body_at };
            toward = if nav.line_clear(p.pos, other) {
                (other - p.pos).normalize_or_zero()
            } else if is_body {
                Vec2::ZERO
            } else {
                nav.downhill(&self.mends.fields[n], p.pos).unwrap_or_default()
            };
        }

        // In a jam it backs off, no faster than it ever goes. Out of reach it waits for the other.
        let aside = self.extra[i].aside.is_some() && mend.is_none();
        let sight = sight && !aside;
        if aside {
            let grid = if self.wide_for != 0 { &self.wide } else { &self.nav };
            let Some(out) = grid.downhill(&self.jam.way, p.pos) else {
                p.vel = p.vel.lerp(Vec2::ZERO, 1.0 - (-10.0 * DT).exp());
                return;
            };
            toward = out;
        }

        // A hugger with something to fetch or carry has no time for samurai.
        if let Some((n, to)) = errand {
            let way = to - p.pos;
            toward = if nav.line_clear(p.pos, to) {
                way.normalize_or_zero()
            } else {
                nav.downhill(&self.hugs.fields[n], p.pos).unwrap_or_default()
            };
            let speed = if way.length() < 2.0 * RADIUS_BODY { 0.0 } else { walk_speed(p.shape, p.kind) };
            p.vel = p.vel.lerp(toward * speed, 1.0 - (-10.0 * DT).exp());
            p.yaw = geom::turn_towards(p.yaw, yaw_of(way), 4.0 * DT);
            return;
        }

        if self.extra[i].off {
            if let Some(gate) = self.director.round_by.filter(|_| dist > TURN_AGAIN) {
                let to = self.arena.spawns[gate as usize].pos;
                let way = if nav.line_clear(p.pos, to) {
                    (to - p.pos).normalize_or_zero()
                } else {
                    nav.downhill(&self.director.round_way, p.pos).unwrap_or_default()
                };
                let speed = if p.pos.distance(to) < 1.5 { 0.0 } else { walk_speed(p.shape, p.kind) * TURN_HASTE };
                p.vel = p.vel.lerp(way * speed, 1.0 - (-10.0 * DT).exp());
                p.yaw = geom::turn_towards(p.yaw, yaw_of(way), 4.0 * DT);
                return;
            }
            self.extra[i].off = false;
        }

        let tick = self.world.tick;
        // Clumsy: a Shuffler's single leg falls over every few seconds, whatever it is about.
        if p.shape == Shape::Leg && p.kind != ZombieKind::Sprinter {
            let fall_at = &mut self.extra[i].fall_at;
            let falls = *fall_at != 0 && tick >= *fall_at;
            if *fall_at == 0 || falls {
                *fall_at = tick + secs(self.rng.range(LEG_FALLS.0, LEG_FALLS.1));
            }
            if falls {
                p.mind = Mind::Tripped { t: 0.0, total: LEG_LIES };
                return;
            }
        }
        let attack = pick_attack(p, dist);
        // A run needs room for all its width, and goes further than others see.
        let seen = |kind: AttackKind| if kind == AttackKind::Ram { mend.is_none() && !aside && ram_clear(p, goal, ground) } else { sight };
        let attack = attack
            .filter(|(kind, _)| seen(*kind))
            // Nobody begins to run or to leap where nobody could see it coming.
            .filter(|(kind, _)| !(steamed && matches!(kind, AttackKind::Dash | AttackKind::LegCharge | AttackKind::Hop | AttackKind::Ram)));
        // Two crooked lines at once are all that anybody can read. Whoever has to wait for that, or for its next leap, goes on walking. So does
        // whoever a stall has just come down on: it has no way out yet.
        let attack = attack.filter(|(kind, a)| {
            let run = crooked(*kind).is_some();
            let rested = *kind != AttackKind::Hop || tick + secs(a.wind) >= self.extra[i].hop_at;
            let room = || geom::is_free_on(ground, p.pos, radius_of(p.shape) - 0.01);
            (!run || self.crooked < many.crooked && rested) && (!run && *kind != AttackKind::Dash || room())
        });
        if let Some((kind, a)) = attack {
            if cooldown <= 0.0 && has_token && p.y <= 0.05 {
                tokens[k] += 1;
                // Charges lead a moving target a little.
                let lead = if a.travel > 4.0 { goal + goal_vel * 0.2 } else { goal };
                p.aim = yaw_of(lead - p.pos);
                if crooked(kind).is_some() {
                    // Straight at where somebody is now, but for how crooked it runs. Rolled before anything is shown, and locked.
                    p.aim = wrap(yaw_of(to) + self.rng.range(-CROOKED_OFF, CROOKED_OFF));
                    (p.timer, p.timer2) = (p.pos.x, p.pos.y);
                    (p.y, p.vy) = (0.0, 0.0);
                    self.crooked += 1;
                }
                if matches!(kind, AttackKind::Ram | AttackKind::Slam) {
                    // Straight at them.
                    p.aim = yaw_of(to);
                }
                if matches!(kind, AttackKind::Ram | AttackKind::Slam | AttackKind::Dash) {
                    // The line or the circle begins here.
                    (p.timer, p.timer2) = (p.pos.x, p.pos.y);
                    (p.y, p.vy) = (0.0, 0.0);
                }
                p.vel = Vec2::ZERO;
                p.mind = Mind::WindUp { attack: kind, t: 0.0, total: a.wind };
                self.extra[i].active = a.active;
                self.extra[i].recover = a.recover;
                self.extra[i].travel = a.travel;
                self.events.push(Event::WindUp { piece: p.id, attack: kind });
                let more = self.winds_up_longer(i, a.wind);
                self.world.pieces[i].mind = Mind::WindUp { attack: kind, t: 0.0, total: a.wind + more as f32 * DT };
                return;
            }
        }

        let speed = gait(p.shape, p.kind, clock) * ram::drags(p);
        let mut heading = toward;
        // With no token, or waiting on a cooldown, close pieces circle and others hold back.
        let ring = if p.shape == Shape::Whole { 2.0 } else { 1.2 };
        if sight && dist < ring && !has_token {
            let side = if p.phase < 0.5 { 1.0 } else { -1.0 };
            heading = (left(yaw_of(toward)) * side - toward * (ring - dist)).normalize_or_zero();
        }
        let keep = keeps_off(p.shape);
        let speed = if dist < keep && has_token { 0.0 } else { speed };
        if p.shape == Shape::Legs {
            // Legs cannot turn on the spot: broad arcs, and the boxer's side-steps.
            // On their way to a body, or out of reach, they turn sharply enough not to circle it for ever.
            let rate = if mend.is_some() || aside { MEND_TURN } else { LEGS_TURN_RATE };
            p.aim = geom::turn_towards(p.aim, yaw_of(heading), rate * DT);
            if !nav.walkable(p.pos + dir(p.aim) * 0.8) {
                p.aim = geom::turn_towards(p.aim, yaw_of(heading), 5.0 * DT);
            }
            let mut v = dir(p.aim) * speed;
            if p.kind == ZombieKind::Boxer {
                v += left(p.aim) * (clock * 3.0).sin() * 1.2;
            }
            p.vel = v;
            p.yaw = p.aim;
        } else {
            let blend = 1.0 - (-10.0 * DT).exp();
            p.vel = p.vel.lerp(heading * speed, blend);
            p.yaw = geom::turn_towards(p.yaw, yaw_of(toward), 4.0 * DT);
        }
    }

    /// Pushes overlapping pieces apart, and gently out from under standing samurai.
    pub(crate) fn separate(&mut self) {
        let (arena, ground) = (self.arena, self.ground());
        self.hash.build(arena, self.world.pieces.iter().map(|p| p.pos));
        for i in 0..self.world.pieces.len() {
            let p = &self.world.pieces[i];
            if matches!(p.mind, Mind::Arrive { .. } | Mind::WindUp { .. } | Mind::Strike { .. }) || out_of_it(p) {
                continue;
            }
            // Nobody gets in the way of what a blow has just sent off: it goes as far as it was sent.
            if matches!(p.mind, Mind::Tumble { .. }) && p.vel.length_squared() > 1.0 {
                continue;
            }
            // Nor of whoever a Rammer has just knocked over.
            if self.extra[i].flung_at != 0 && self.world.tick - self.extra[i].flung_at < secs(BAT_TUMBLE) {
                continue;
            }
            // Nor is what is still in the air over the water.
            if geom::pool_at(arena, p.pos).is_some() {
                continue;
            }
            let (pos, shape, r) = (p.pos, p.shape, radius_of(p.shape));
            // A Rammer moves for no samurai.
            let firm = is_big(shape) && p.kind == ZombieKind::Rammer;
            let mut push = Vec2::ZERO;
            let pieces = &self.world.pieces;
            self.hash.near(arena, pos, |j| {
                if j == i || out_of_it(&pieces[j]) {
                    return;
                }
                let q = &pieces[j];
                // Whoever is whole wades through what lies about: that gives way, and all of it.
                let (stands, wades) = (shape == Shape::Whole, q.shape == Shape::Whole);
                if stands && !wades {
                    return;
                }
                let waded = wades && !stands;
                let give = if waded { 0.5 } else { 0.25 };
                let d = pos - q.pos;
                let want = r + radius_of(q.shape);
                let len2 = d.length_squared();
                if len2 < want * want {
                    let len = len2.sqrt();
                    let mut n = if len > 1e-4 { d / len } else { dir(i as f32 * 2.4) };
                    let way = q.vel.normalize_or_zero();
                    if waded && d.dot(way) > 0.0 {
                        // To the side it is on, and not along in front.
                        n = way.perp() * if d.dot(way.perp()) < 0.0 { -1.0 } else { 1.0 };
                    }
                    push += n * (want - len) * give;
                }
            });
            for s in &self.world.players {
                let d = pos - s.pos;
                let want = r + SAMURAI_RADIUS;
                let len = d.length();
                if !firm && s.connected && s.y < 0.3 && len < want && len > 1e-4 {
                    push += d / len * (want - len) * 0.3;
                }
            }
            if push != Vec2::ZERO {
                let push = push.clamp_length_max(0.12);
                self.world.pieces[i].pos = geom::collide_on(ground, pos + push, r, false, is_big(shape));
            }
        }
    }

    /// Tests every strike in progress against every samurai.
    #[allow(clippy::needless_range_loop)]
    pub(crate) fn resolve_hits(&mut self, hurt: &mut [bool; MAX_PLAYERS]) {
        for i in 0..self.world.pieces.len() {
            let p = &self.world.pieces[i];
            let Mind::Strike { attack, t, total } = p.mind else {
                self.extra[i].struck = 0;
                continue;
            };
            // The arm that follows through hurts nobody: what it has thrown does, see `come_down`.
            if attack == AttackKind::Throw {
                continue;
            }
            let (band, shape) = attack_shape(attack, p.kind);
            let origin = struck_from(p, Vec2::new(p.timer, p.timer2));
            let (mut aim, pos, id, kind, pshape) = (p.aim, p.pos, p.id, p.kind, p.shape);
            if crooked(attack).is_some() {
                // Which way it runs after a bounce.
                aim = p.yaw;
            }
            let wide = ram_of(p, self.world.ground()).map_or(0.0, |r| r.half_width);
            let reached = match shape {
                Footprint::Lane { length, .. } => length * ((t + DT * 3.0) / total).min(1.0) + HIT_PAD,
                _ => f32::MAX,
            };
            // The arm is no longer for that: where something holds the body up in its lunge, its fist stays behind by as much.
            let went = self.extra[i].travel * (t / total).min(1.0);
            let behind = Some(went - (pos - origin).dot(dir(aim))).filter(|b| *b > 1e-3 && !is_charge(attack)).unwrap_or(0.0);
            for k in 0..self.world.players.len() {
                let bit = 1u8 << k;
                let s = &self.world.players[k];
                if self.extra[i].struck & bit != 0 || !s.connected || matches!(s.stance, Stance::Down { .. }) {
                    continue;
                }
                let hit = if attack == AttackKind::Slam {
                    // In the tick in which it lands, and nobody outside the line on the floor.
                    t == 0.0 && s.pos.distance(origin) <= SLAM_RADIUS
                } else if attack == AttackKind::Ram {
                    runs_into(pos, aim, wide - SAMURAI_RADIUS, s.pos)
                } else if is_charge(attack) {
                    runs_into(pos, aim, radius_of(pshape), s.pos)
                } else {
                    // A lunge takes the body along: whoever is behind it by now is out of its way.
                    let ahead = !matches!(shape, Footprint::Lane { .. }) || (s.pos - pos).dot(dir(aim)) > -HIT_PAD;
                    // A whole one's head comes with the whole body, and hurts only whom that touches.
                    let touches = pshape != Shape::Whole || attack != AttackKind::Headbutt || runs_into(pos, aim, radius_of(pshape), s.pos);
                    // Whom it comes against it pushes along in front of it: it has got there.
                    let lunges = matches!(shape, Footprint::Lane { .. }) && runs_into(pos, aim, radius_of(pshape), s.pos);
                    ahead && touches && footprint_hits(shape, origin, aim, s.pos, if lunges { f32::MAX } else { reached - behind })
                };
                if !hit {
                    continue;
                }
                self.extra[i].struck |= bit;
                let dodged = match band {
                    Band::Low if attack == AttackKind::Slam => s.y > 0.0,
                    Band::Low => matches!(s.stance, Stance::Jump { .. }) && s.y > LOW_CLEAR_Y,
                    Band::High => {
                        let place = self.config.place;
                        matches!(s.stance, Stance::Roll { t, .. } if t < roll_time(place) + roll_slide(place))
                    }
                    Band::All => false,
                };
                if dodged || s.shield > 0.0 {
                    self.events.push(Event::Dodge { player: k as u8, piece: id });
                    continue;
                }
                let away = (s.pos - pos).try_normalize().unwrap_or(dir(aim));
                let knock = if attack == AttackKind::Ram {
                    let mut others = [Vec2::splat(1e3); MAX_PLAYERS];
                    for (n, o) in self.world.players.iter().enumerate().filter(|(n, o)| *n != k && o.connected) {
                        others[n] = ram::comes_to_rest(o);
                    }
                    ram::aside(self.ground(), s.pos, pos, aim, wide, &others)
                } else {
                    away * KNOCKBACK
                };
                self.strike_samurai(k, id, (kind, pshape, attack), knock);
                hurt[k] = true;
            }
        }
    }

    /// A blow of the piece `id` lands on the samurai `k` and throws them `knock`.
    pub(crate) fn strike_samurai(&mut self, k: usize, id: PieceId, (kind, shape, attack): (ZombieKind, Shape, AttackKind), knock: Vec2) {
        let trip = attack == AttackKind::Trip;
        let stress = self.config.scenario == Scenario::Stress;
        let s = &mut self.world.players[k];
        if !trip && !(stress && s.balance <= 1) {
            s.balance = s.balance.saturating_sub(1);
        }
        s.shield = HIT_SHIELD;
        s.stance = Stance::Stumble { t: 0.0 };
        s.buffered = None;
        s.vel = knock;
        if trip {
            self.events.push(Event::Tripped { player: k as u8, piece: id });
        } else {
            let balance = s.balance;
            self.events.push(Event::Hurt { player: k as u8, piece: id, balance });
        }
        if self.world.players[k].balance == 0 {
            let s = &mut self.world.players[k];
            s.stance = Stance::Down { t: 0.0 };
            s.rescue = 0.0;
            s.shield = 0.0;
            self.events.push(Event::Down { player: k as u8 });
            self.knockdown_tick = Some(self.world.tick);
            self.last_blow = Some(FinalBlow { player: k as u8, kind, shape, attack });
        }
    }
}
