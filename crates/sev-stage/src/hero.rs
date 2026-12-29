//! The samurai: heavy feet, a very long sword, and a body that has to go where the sword goes.
//!
//! A pose here is a handful of points and rotations about the spot on the floor under the hero, in world axes. States blend by
//! letting the difference die away; the limbs are bent to fit at the very end, so hands stay on the hilt and feet on the floor.

use crate::blade::{self, blade_at, is_live, Blade};
use crate::math::*;
use crate::paint::{HERO_OUTLINE, HERO_SCALE, SWORD_OUTLINE};
use crate::pose::{out, squash, step, tip_lift, LEFT, RIGHT};
use crate::rig::{HeroRig, H, HN};
use glam::{vec2, Mat4, Quat, Vec2, Vec3};
use sev_render::{Instance, Scene};
use sev_sim::tune::*;
use sev_sim::{Place, Samurai, Stance};
use std::f32::consts::{PI, TAU};

/// How long the sword arm bites when the blade goes through something, and how eagerly it makes up for it afterwards. Only the arm:
/// the legs run on and the rules know nothing of it, so for a moment the blade is this far behind them.
const HOLD: f32 = 0.05;
const CATCH_UP: f32 = 0.55;
/// A spin bites again after this long, a slash only once.
const HOLD_AGAIN: f32 = 0.24;

#[derive(Clone, Copy, Debug)]
struct Body {
    hips: Vec3,
    hip: Quat,
    chest: Quat,
    head: Quat,
    /// Ankles, and which way the feet point.
    ankle: [Vec3; 2],
    foot: [Quat; 2],
    grip: Vec3,
    blade: Quat,
    /// The left wrist when it is not on the hilt, and how much it is.
    left: Vec3,
    hold: f32,
    knees_out: f32,
}

#[derive(Clone, Copy, Default)]
struct Offset {
    points: [Vec3; 5],
    turns: [Vec3; 6],
    hold: f32,
}

impl Body {
    fn points(&self) -> [Vec3; 5] {
        [self.hips, self.ankle[0], self.ankle[1], self.grip, self.left]
    }
    fn turns(&self) -> [Quat; 6] {
        [self.hip, self.chest, self.head, self.foot[0], self.foot[1], self.blade]
    }
    fn away(&self, goal: &Body) -> Offset {
        let (p, q) = (self.points(), goal.points());
        let (a, b) = (self.turns(), goal.turns());
        Offset {
            points: std::array::from_fn(|i| p[i] - q[i]),
            turns: std::array::from_fn(|i| log(a[i] * b[i].conjugate())),
            hold: self.hold - goal.hold,
        }
    }
    fn plus(&self, o: &Offset, k: f32) -> Body {
        let p = self.points();
        let q = self.turns();
        let p: [Vec3; 5] = std::array::from_fn(|i| p[i] + o.points[i] * k);
        let q: [Quat; 6] = std::array::from_fn(|i| (exp(o.turns[i] * k) * q[i]).normalize());
        Body {
            hips: p[0],
            ankle: [p[1], p[2]],
            grip: p[3],
            left: p[4],
            hip: q[0],
            chest: q[1],
            head: q[2],
            foot: [q[3], q[4]],
            blade: q[5],
            hold: self.hold + o.hold * k,
            knees_out: self.knees_out,
        }
    }
    fn mix(&self, b: &Body, k: f32) -> Body {
        Body { knees_out: lerp(self.knees_out, b.knees_out, k), ..self.plus(&b.away(self), k) }
    }
}

/// One instant of the ribbon behind the blade.
#[derive(Clone, Copy, Debug)]
pub struct Slice {
    pub inner: Vec3,
    pub tip: Vec3,
    pub age: f32,
}

/// What the rest of the stage tells a hero.
pub struct Scenery {
    pub dt: f32,
    pub time: f32,
    /// A friend on the floor being pulled up by this one.
    pub hauling: Option<Vec3>,
    /// Who is doing the pulling, for the one on the floor.
    pub helper: Option<Vec3>,
    /// Something worth looking at.
    pub threat: Option<Vec3>,
    /// The night is won: how far up the sword is, 0 to 1.
    pub cheer: f32,
    /// Where: a roll over wet tiles lasts longer.
    pub place: Place,
}

/// How long a roll carries a samurai in a place, any slide included.
pub fn rolling(place: Place) -> f32 {
    roll_time(place) + roll_slide(place)
}

/// Feet that came down this frame, and other things to hear and see.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Beat {
    Step {
        at: Vec3,
        weight: f32,
    },
    /// The tip of the sword is scraping the paving.
    Scrape {
        at: Vec3,
    },
}

pub struct Hero {
    shown: Option<Body>,
    off: Offset,
    blend: f32,
    blend_len: f32,
    key: u8,
    stance_t: f32,
    /// Seconds since the wait for this seat ran out.
    gone: f32,
    last: Vec2,
    last_yaw: f32,
    walk: f32,
    speed: f32,
    run: f32,
    /// World heading of travel.
    way: f32,
    /// Running backwards, and how far the hips are turned out of the facing.
    back: bool,
    twist: f32,
    /// 1 on two feet, 0 in a ball or on the floor.
    upright: f32,
    /// Where each foot has been put down, and how far that is from where the stride would have it.
    print: [Option<Vec2>; 2],
    slip: [Vec2; 2],
    /// The axis each elbow folds about, as the chest sees it.
    fold: [Vec3; 2],
    /// The axis each knee folds about, as the hips see it.
    knee: [Vec3; 2],
    /// How far each hand is out of its way to keep clear of its shoulder, and where from the shoulder that has put it, as the chest sees it.
    dodge: [Vec3; 2],
    hand: [Vec3; 2],
    turning: f32,
    drift: Vec2,
    lean: Vec2,
    lean_v: Vec2,
    blade_v: Vec3,
    grip_v: Vec3,
    since_cut: f32,
    /// Seconds of bite left, how long since the last one began, and how far the blade is behind the rules.
    bite: f32,
    since_bite: f32,
    held: f32,
    /// Which way it jars the shoulders.
    jolt: f32,
    jolt_v: f32,
    pub hot: f32,
    bounce: f32,
    bounce_v: f32,
    /// How far the knees have given under a landing.
    sag: f32,
    sag_v: f32,
    /// The shoulder put into somebody: how long ago, which way they are and how hard. And how much of it is shown.
    into: Option<(f32, Vec3, f32)>,
    into_shown: f32,
    /// Seconds left of a called-for wave, and how far the arm is up.
    wave: f32,
    waving: f32,
    /// How firmly the left hand has the hilt.
    hold: f32,
    /// Hauling a friend up: how much, and where they lie.
    haul: f32,
    /// Which way a knock pushes, and which way something interesting is.
    knock: Vec3,
    glance: f32,
    friend: Vec3,
    helper: Vec3,
    /// How far up the friend above has pulled this one.
    pulled: f32,
    scarf: [Vec3; 3],
    scarf_v: [Vec3; 3],
    shift: Vec3,
    pub flash: f32,
    pub ribbon: Vec<Slice>,
    pub ribbon_life: f32,
    pub at: [Vec3; HN],
    turn: [Quat; HN],
    pos: Vec3,
    /// Height of the feet above the floor.
    air: f32,
}

/// Turning to look at something: as far as it goes, and back to the front for what is behind.
fn aside(yaw: f32, most: f32) -> f32 {
    yaw.clamp(-most, most) * (1.0 - span(1.9, 3.0, yaw.abs()))
}

/// The first tick of a stumble.
fn t0_of(s: &Stance) -> bool {
    matches!(s, Stance::Stumble { t } if *t < 0.01)
}

fn stance_key(s: &Stance) -> (u8, f32) {
    match *s {
        Stance::Free => (0, 0.0),
        Stance::Slash { t, .. } => (1, t),
        Stance::Spin { t, .. } => (2, t),
        Stance::Jump { t } => (3, t),
        Stance::Roll { t, .. } => (4, t),
        Stance::Stumble { t } => (5, t),
        Stance::Down { t } => (6, t),
        Stance::Rising { t } => (7, t),
        Stance::Away { t } => (8, t),
    }
}

impl Default for Hero {
    fn default() -> Hero {
        Hero {
            shown: None,
            off: Offset::default(),
            blend: 1.0,
            blend_len: 0.1,
            key: 0,
            stance_t: 0.0,
            gone: 0.0,
            last: Vec2::ZERO,
            last_yaw: 0.0,
            walk: 0.0,
            speed: 0.0,
            run: 0.0,
            way: 0.0,
            back: false,
            twist: 0.0,
            upright: 1.0,
            print: [None; 2],
            slip: [Vec2::ZERO; 2],
            fold: [Vec3::ZERO; 2],
            knee: [Vec3::ZERO; 2],
            dodge: [Vec3::ZERO; 2],
            hand: [Vec3::ZERO; 2],
            turning: 0.0,
            drift: Vec2::ZERO,
            lean: Vec2::ZERO,
            lean_v: Vec2::ZERO,
            blade_v: Vec3::ZERO,
            grip_v: Vec3::ZERO,
            since_cut: 9.0,
            bite: 0.0,
            since_bite: 9.0,
            held: 0.0,
            jolt: 0.0,
            jolt_v: 0.0,
            hot: 0.0,
            bounce: 0.0,
            bounce_v: 0.0,
            sag: 0.0,
            sag_v: 0.0,
            into: None,
            into_shown: 0.0,
            wave: 0.0,
            waving: 0.0,
            hold: 0.0,
            haul: 0.0,
            knock: Vec3::Z,
            glance: 0.0,
            friend: Vec3::ZERO,
            helper: Vec3::ZERO,
            pulled: 0.0,
            scarf: [v3(0.0, -1.0, -0.2).normalize(); 3],
            scarf_v: [Vec3::ZERO; 3],
            shift: Vec3::ZERO,
            flash: 0.0,
            ribbon: Vec::with_capacity(160),
            ribbon_life: 0.16,
            at: [Vec3::ZERO; HN],
            turn: [Quat::IDENTITY; HN],
            pos: Vec3::ZERO,
            air: 0.0,
        }
    }
}

struct Feet {
    ankle: [Vec3; 2],
    foot: [Quat; 2],
}

/// Pose helpers work on floor points; this puts the ankles where a tipped foot needs them.
fn feet(rig: &HeroRig, at: [Vec3; 2], pitch: [f32; 2], yaw: [f32; 2]) -> Feet {
    Feet {
        ankle: [LEFT, RIGHT].map(|i| at[i] + Vec3::Y * (rig.ankle + tip_lift(pitch[i], rig.ankle, 0.22))),
        foot: [LEFT, RIGHT].map(|i| ry(yaw[i]) * rx(pitch[i])),
    }
}

/// The bow of somebody who is not coming back, and the fading after it.
const BOW_TIME: f32 = 0.9;
const FADE_TIME: f32 = 0.6;
/// How far into the floor a helmet may go in a roll, before drawing it larger.
const CREST_DEEP: f32 = 0.06;
const STRIDE: f32 = 2.45;
const DUTY: f32 = 0.24;
/// Hip to ankle with the knee bent as far as it goes.
const FOLD: f32 = 0.27;
/// How fast a knee goes round to its other side in a stumble at the most, in radians a second.
const KNEE_TURNS: f32 = 9.0;
/// Shoulder to wrist, likewise, and how fast a hand whose way leads nearer than that goes round the shoulder, in radians a second.
const ELBOW: f32 = 0.17;
const ROUND: f32 = 36.0;

impl Hero {
    /// The blade went through something: the body jars, the ribbon goes white.
    pub fn hit(&mut self, way: f32) {
        if self.since_bite > HOLD_AGAIN {
            (self.bite, self.since_bite) = (HOLD, 0.0);
        }
        self.hot = 1.0;
        self.jolt_v -= way * 5.0;
    }
    pub fn hurt(&mut self) {
        self.flash = 1.0;
        self.bounce_v -= 2.0;
    }
    pub fn land(&mut self) {
        self.bounce_v -= 4.6;
        self.sag_v += 2.6;
    }
    /// Into somebody who is that way.
    pub fn shoulder(&mut self, way: Vec3, much: f32) {
        self.into = Some((0.0, way, much));
    }
    pub fn call(&mut self) {
        self.wave = 1.5;
    }
    /// Direction of the blade as drawn.
    #[cfg(test)]
    pub fn blade_dir(&self) -> Vec3 {
        self.turn[H::Sword as usize] * Vec3::Z
    }
    /// Every joint but the sword and the scarf, relative to a point on the floor.
    #[cfg(test)]
    pub fn body(&self, about: Vec2) -> Vec<Vec3> {
        self.at[..H::Scarf0 as usize].iter().map(|p| *p - flat(about)).collect()
    }
    /// 1 on its feet, 0 folded up.
    #[cfg(test)]
    pub fn upright(&self) -> f32 {
        self.upright
    }
    #[cfg(test)]
    pub fn ankles(&self) -> [Vec3; 2] {
        [self.at[H::FootL as usize], self.at[H::FootR as usize]]
    }
    /// The point of the sword as drawn.
    pub fn tip(&self) -> Vec3 {
        self.grown(self.at[H::Sword as usize]) + self.turn[H::Sword as usize] * (Vec3::Z * 2.5)
    }
    /// Where something of the body's is drawn: a samurai is shown a little larger than the rules have it, about the feet.
    /// The sword only moves with the hands. Its length is what the rules say it is.
    fn grown(&self, at: Vec3) -> Vec3 {
        let feet = self.pos + Vec3::Y * self.air;
        feet + (at - feet) * HERO_SCALE
    }

    pub fn update(&mut self, s: &Samurai, rig: &HeroRig, c: &Scenery, beats: &mut Vec<Beat>) {
        let dt = c.dt;
        let fresh = self.shown.is_none() || self.last.distance(s.pos) > 2.5;
        if fresh {
            let (key, t) = stance_key(&s.stance);
            *self = Hero {
                last: s.pos,
                last_yaw: s.yaw,
                way: s.yaw,
                key,
                stance_t: t,
                ribbon: std::mem::take(&mut self.ribbon),
                ..Hero::default()
            };
            self.ribbon.clear();
        }
        let out_of_run = matches!(s.stance, Stance::Away { t } if t >= AWAY_TIME - 0.01);
        self.gone = if out_of_run { self.gone + dt } else { 0.0 };
        let step_by = s.pos - self.last;
        let before = self.pos;
        self.pos = flat(s.pos);
        self.air = s.y;
        self.last = s.pos;
        self.flash = (self.flash - dt / 0.16).max(0.0);
        self.hot = (self.hot - dt / 0.16).max(0.0);
        self.wave = (self.wave - dt).max(0.0);
        self.since_cut += dt;
        let calls = match s.stance {
            Stance::Down { t } => self.wave > 0.0 || (t > 0.7 && (t * 0.36).fract() > 0.35),
            _ => false,
        };
        let ease = |v: &mut f32, goal: f32, rate: f32| *v += (goal - *v) * chase(rate, dt);
        ease(&mut self.waving, f32::from(u8::from(calls)), 11.0);
        ease(&mut self.haul, f32::from(u8::from(c.hauling.is_some())), 12.0);
        ease(&mut self.pulled, ramp(0.0, 0.9, s.rescue), 14.0);
        if let Some(at) = c.hauling {
            self.friend = at;
        }
        if let Some(at) = c.helper {
            self.helper = at;
        }
        let push = flat(s.vel).try_normalize().unwrap_or(self.knock);
        self.knock = if t0_of(&s.stance) { push } else { self.knock.lerp(push, chase(12.0, dt)) };
        let glance = c.threat.map_or(0.0, |at| {
            let d = at - self.pos;
            aside(wrap(d.x.atan2(d.z) - s.yaw), 0.9) * 0.7
        });
        ease(&mut self.glance, glance, 8.0);
        // Facing away from the direction of travel is running backwards. The hips take a moment to change their mind.
        let off = wrap(self.way - s.yaw);
        self.back = off.abs() > if self.back { 1.55 } else { 2.0 };
        let turn = if self.back { wrap(off + PI) } else { off }.clamp(-1.1, 1.1);
        ease(&mut self.twist, turn, 15.0);
        let folded = matches!(s.stance, Stance::Roll { t, .. } if t < rolling(c.place) * 0.86) || matches!(s.stance, Stance::Down { .. });
        ease(&mut self.upright, f32::from(u8::from(!folded)), 22.0);

        // The picture of the hit itself has the blade where the rules have it. Then it sticks, then it hurries after them.
        if self.bite > 0.0 {
            if self.since_bite > 0.0 {
                self.held = (self.held + dt).min(HOLD);
                self.bite = (self.bite - dt).max(0.0);
            }
        } else {
            self.held = (self.held - CATCH_UP * dt).max(0.0);
        }
        self.since_bite += dt;
        if dt > 0.0 {
            let v = step_by / dt;
            self.speed += (v.length().min(12.0) - self.speed) * chase(18.0, dt);
            if v.length() > 0.4 {
                let way = v.x.atan2(v.y);
                self.way = wrap(self.way + wrap(way - self.way) * chase(16.0, dt));
            }
            let push = (v - self.drift) / dt;
            self.drift += (v - self.drift) * chase(25.0, dt);
            let turned = wrap(s.yaw - self.last_yaw) / dt;
            self.turning += (turned.clamp(-14.0, 14.0) - self.turning) * chase(9.0, dt);
            // Leans into speeding up and slowing down.
            let goal = push.clamp_length_max(50.0) * 0.007;
            spring(&mut self.lean.x, &mut self.lean_v.x, goal.x, 11.0, 0.55, dt);
            spring(&mut self.lean.y, &mut self.lean_v.y, goal.y, 11.0, 0.55, dt);
        }
        self.last_yaw = s.yaw;
        let want = span(0.3, 2.6, self.speed);
        self.run += (want - self.run) * chase(13.0, dt);
        let walked = self.walk;
        let stride = lerp(1.2, STRIDE, span(1.0, 6.0, self.speed));
        self.walk += step_by.length() / stride;
        spring(&mut self.jolt, &mut self.jolt_v, 0.0, 26.0, 0.32, dt);
        spring(&mut self.bounce, &mut self.bounce_v, 0.0, 21.0, 0.34, dt);
        self.bounce = self.bounce.clamp(-0.30, 0.22);
        spring(&mut self.sag, &mut self.sag_v, 0.0, 15.0, 0.55, dt);

        let (key, t) = stance_key(&s.stance);
        let changed = key != self.key || t + 0.03 < self.stance_t;
        let was = self.key;
        self.key = key;
        self.stance_t = t;
        if key == 1 || key == 2 {
            self.since_cut = 0.0;
        }

        if changed {
            (self.held, self.bite) = (0.0, 0.0);
            self.since_bite = self.since_bite.max(HOLD_AGAIN + 1e-3);
        }
        let behind;
        let s = if self.held > 0.0 {
            behind = Samurai { stance: shifted(&s.stance, self.held), ..s.clone() };
            &behind
        } else {
            s
        };

        let goal = self.pose(s, rig, c, stride);
        let mut body = goal;
        if let Some(shown) = &self.shown {
            if changed {
                // Rebase: the last picture, carried along with the hero.
                self.off = shown.away(&goal);
                self.blend = 0.0;
                self.blend_len = match key {
                    1 => SLASH_STARTUP * 0.92,
                    2 => SPIN_STARTUP,
                    3 => 0.08,
                    4 => 0.10,
                    5 => 0.06,
                    6 => 0.16,
                    _ if was == 4 => 0.17,
                    _ if was == 6 => 0.22,
                    _ => 0.12,
                };
                if key != 1 && key != 2 {
                    // Coming out of a tumble takes longer than coming out of a stride.
                    let gap = self.off.turns[..3].iter().map(|t| t.length()).fold(0.0, f32::max);
                    self.blend_len = self.blend_len.max(gap / 11.0);
                }
                if key != 1 && key != 2 {
                    (self.blade_v, self.grip_v) = (Vec3::ZERO, Vec3::ZERO);
                }
            }
            self.blend += dt;
            let k = 1.0 - smooth(self.blend / self.blend_len);
            body = goal.plus(&self.off, k);
            // A long way to go for a long sword: over the top, not through the legs.
            let far = self.off.turns[5].length();
            if far > 1.5 && k > 0.0 {
                let dir = body.blade * Vec3::Z + Vec3::Y * (1.3 * arch(k) * span(1.5, 2.6, far));
                body.blade = look(dir, body.blade * Vec3::Y);
            }
            if key != 1 && key != 2 {
                // Out of a cut the sword is just heavy.
                body.blade = shown.blade;
                body.grip = shown.grip;
                let (omega, zeta) = match key {
                    0 => (13.0, 0.62),
                    4 | 3 => (26.0, 0.8),
                    _ => (16.0, 0.6),
                };
                spring_turn(&mut body.blade, &mut self.blade_v, goal.blade, omega, zeta, 3.0, dt);
                spring3(&mut body.grip, &mut self.grip_v, goal.grip, omega * 1.5, 0.8, dt);
            }
        }
        self.shown = Some(body);
        if s.y < 0.02 && !matches!(s.stance, Stance::Roll { .. } | Stance::Down { .. }) {
            // The weight comes down after the feet: knees, then back, then sword.
            let give = self.sag.clamp(-0.04, 0.16);
            body.hips.y -= give;
            body.grip.y -= give * 0.8;
            body.left.y -= give * 0.8;
            body.chest *= rx(give * 1.6);
        }
        self.lean_into(&mut body, s, dt);
        self.plant(&mut body, s, rig, dt);
        self.assemble(&body, s, rig, dt);
        self.trail(s, before, dt);
        self.beats(s, walked, beats);
    }

    /// The shoulder that is nearer to whoever was bumped into goes in, and the weight behind it. Only on the feet: a roll and a jump have a shape of
    /// their own, and a cut has the sword where the rules have it.
    fn lean_into(&mut self, body: &mut Body, s: &Samurai, dt: f32) {
        let Some((t, way, much)) = &mut self.into else { return };
        *t += dt;
        let (t, way) = (*t, *way);
        let stands = s.y < 0.02 && matches!(s.stance, Stance::Free);
        let goal = if stands { *much * ramp(0.0, 0.08, t) * (1.0 - ramp(0.13, 0.36, t)) } else { 0.0 };
        self.into_shown += (goal - self.into_shown).clamp(-14.0 * dt, 14.0 * dt);
        if t > 0.5 && self.into_shown <= 0.0 {
            self.into = None;
        }
        let k = self.into_shown;
        let across = |side: usize| {
            let d = body.chest * (Vec3::X * out(side));
            wrap(way.x.atan2(way.z) - d.x.atan2(d.z))
        };
        // Straight ahead it is the left one: the right arm has the sword.
        let side = if across(RIGHT).abs() + 0.3 < across(LEFT).abs() { RIGHT } else { LEFT };
        let turn = ry(across(side).clamp(-1.0, 1.0) * 0.5 * k);
        body.chest = exp(Vec3::Y.cross(way) * (0.22 * k)) * turn * body.chest;
        let shift = way * (0.07 * k) - Vec3::Y * (0.04 * k);
        body.hips += shift;
        body.grip += shift;
        body.left += shift;
    }

    /// A foot that is down stays where it was put, whatever the body above it does: curves, cuts, stops.
    fn plant(&mut self, body: &mut Body, s: &Samurai, rig: &HeroRig, dt: f32) {
        // Standing still, a new pose begins with a step: into the cut and out of it again.
        let settled = self.run > 0.5 || self.blend >= self.blend_len;
        let upright = matches!(s.stance, Stance::Free | Stance::Slash { .. } | Stance::Stumble { .. } | Stance::Rising { .. });
        let stands = s.y < 0.02 && settled && upright;
        for i in [LEFT, RIGHT] {
            let pitch = -(body.foot[i] * Vec3::Z).y.clamp(-1.0, 1.0).asin();
            let clear = body.ankle[i].y - rig.ankle - tip_lift(pitch, rig.ankle, 0.22);
            let at = self.pos + body.ankle[i];
            let at = vec2(at.x, at.z);
            if !(stands && clear < 0.012) {
                self.print[i] = None;
            } else if self.print[i].is_none() && self.slip[i].length() < 0.06 {
                self.print[i] = Some(at + self.slip[i]);
            }
            match self.print[i] {
                Some(print) => {
                    self.slip[i] = print - at;
                    // Too far behind: it has to come along after all.
                    if self.slip[i].length() > 0.30 {
                        self.print[i] = None;
                    }
                }
                None => self.slip[i] *= (-13.0 * dt).exp(),
            }
            body.ankle[i] += v3(self.slip[i].x, 0.0, self.slip[i].y);
        }
    }

    fn beats(&self, s: &Samurai, walked: f32, beats: &mut Vec<Beat>) {
        let grounded = s.y < 0.02;
        if grounded && self.speed > 1.0 && !matches!(s.stance, Stance::Roll { .. } | Stance::Down { .. } | Stance::Spin { .. }) {
            let half = |w: f32| (w * 2.0).floor();
            if half(walked) != half(self.walk) {
                let side = if (self.walk * 2.0).floor().rem_euclid(2.0) < 1.0 { LEFT } else { RIGHT };
                let foot = self.at[[H::FootL, H::FootR][side] as usize];
                beats.push(Beat::Step { at: v3(foot.x, 0.0, foot.z), weight: span(1.0, 6.0, self.speed) });
            }
        }
        let tip = self.tip();
        if tip.y < 0.06 && self.speed > 2.0 && self.turning.abs() > 3.0 {
            beats.push(Beat::Scrape { at: v3(tip.x, 0.03, tip.z) });
        }
    }

    fn pose(&self, s: &Samurai, rig: &HeroRig, c: &Scenery, stride: f32) -> Body {
        match s.stance {
            Stance::Free => self.free(s, rig, c, stride),
            Stance::Slash { .. } => self.slash(s, rig, stride),
            Stance::Spin { clockwise, t, start } => self.spin(s, rig, clockwise, t, start),
            Stance::Jump { t } => self.jump(s, rig, c, t),
            Stance::Roll { t, yaw } => self.roll(s, rig, c, t, yaw, stride),
            Stance::Stumble { t } => self.stumble(s, rig, c, t, stride),
            Stance::Down { t } => self.down(s, rig, t),
            Stance::Rising { t } => self.rise(s, rig, c, t),
            Stance::Away { t } => self.kneel(s, rig, t),
        }
    }

    /// Legs under a body facing `yaw`, running whichever way it travels.
    fn running_legs(&self, rig: &HeroRig, yaw: f32, stride: f32, run: f32) -> (Feet, f32) {
        let hips = yaw + self.twist * run;
        let side = v3(hips.cos(), 0.0, -hips.sin());
        let mut at = [Vec3::ZERO; 2];
        let mut pitch = [0.0; 2];
        let mut turn = [0.0; 2];
        for i in [LEFT, RIGHT] {
            let st = step(self.walk + i as f32 * 0.5, DUTY, stride, 0.34);
            // The heel kicks up behind before the knee comes through.
            let kick = if st.up > 0.0 && st.along < 0.0 { 0.12 * span(0.0, 0.2, st.up) } else { 0.0 };
            let running = side * (out(i) * 0.12) + heading(self.way) * st.along + Vec3::Y * (st.up + kick);
            // Turning on the spot lifts the feet a little.
            let fidget = 0.05 * (self.turning.abs() / 8.0).min(1.0) * (self.last_yaw * 5.0 + i as f32 * PI).sin().max(0.0);
            let standing = side * (out(i) * 0.20) + heading(hips) * (out(i) * 0.07) + Vec3::Y * fidget;
            at[i] = standing.lerp(running, run);
            pitch[i] = st.pitch * run * if self.back { -0.4 } else { 1.0 };
            turn[i] = hips + out(i) * lerp(0.32, 0.06, run);
        }
        (feet(rig, at, pitch, turn), hips)
    }

    fn free(&self, s: &Samurai, rig: &HeroRig, c: &Scenery, stride: f32) -> Body {
        let run = self.run;
        let a = self.walk * TAU;
        let f = s.yaw;
        let frame = ry(f);
        let (legs, hips) = self.running_legs(rig, f, stride, run);
        let breath = (c.time * 1.9).sin();
        // Standing about: weight from foot to foot, a look round, and now and then the sword hitched up the shoulder.
        let still = 1.0 - run;
        let weight = (c.time * 0.55).sin() * still;
        let gaze = ((c.time * 0.31).sin() * 2.2).clamp(-1.0, 1.0) * still;
        let hitch = arch(span(0.0, 0.10, (c.time * 0.23).fract())) * still;
        let bob = (2.0 * a - 1.5).cos();
        let y = rig.hip + s.y - lerp(0.055 + 0.012 * breath + 0.02 * hitch, 0.095 + 0.062 * bob, run);
        let sway = v3(0.03 * a.sin() * run + 0.045 * weight, 0.0, 0.05 * run);
        let hip = ry(hips - 0.30 * a.cos() * run) * rz(0.10 * (a - 0.75).cos() * run - 0.05 * weight) * rx(0.14 * run);
        let bank = (-0.045 * self.turning * run).clamp(-0.38, 0.38);
        let lean = self.leaning();
        let chest = lean
            * ry(f + 0.34 * a.cos() * run + 0.12 * gaze)
            * rz(bank + 0.05 * weight)
            * rx(lerp(0.05 + 0.03 * breath - 0.06 * hitch, 0.36 + 0.08 * (2.0 * a - 2.2).cos(), run));
        let look_at = f + if c.threat.is_some() { self.glance } else { 0.55 * gaze + self.glance };
        let nod = lerp(0.04, 0.02, run) - 0.10 * hitch;
        let mut head = ry(look_at) * rx(nod + 0.04 * (2.0 * a - 2.8).cos() * run);
        let hips_at = Vec3::Y * y + frame * sway;

        // Idle: over the shoulder, a hand on the hip. Running: low behind, tip just off the paving.
        // Well out to the side: the blade has to clear the widest helmet.
        let rest = chest * v3(-0.45, 0.40 + 0.07 * hitch, 0.20) + hips_at;
        let rest_blade = chest * look(v3(-0.16, 0.40, -0.90), v3(0.75, 0.55, 0.2));
        let low = hips_at + frame * v3(-0.41, -0.10 + 0.03 * (2.0 * a).sin(), -0.14 + 0.08 * a.cos());
        let tip = 0.13 + 0.05 * (2.0 * a - 0.6).cos();
        let drop = -((low.y * HERO_SCALE - tip) / 2.5).clamp(-0.6, 0.9).asin();
        let trail = f + PI + 0.42 + 0.06 * a.cos();
        let trail_blade = look(aimed(trail, drop), frame * v3(0.9, 0.45, -0.3));
        // Just after a cut it goes over the shoulder first.
        let carry = run * ramp(0.05, 0.30, self.since_cut);
        let hold_shoulder = hips_at + chest * v3(-0.20, 0.36, 0.26);
        let grip = rest.lerp(hold_shoulder, run * (1.0 - carry)).lerp(low, carry);
        let blade = rest_blade.slerp(trail_blade, carry);

        let pump = -a.cos();
        let left_run = hips_at + chest * v3(0.40, 0.10 + 0.10 * pump.max(0.0), 0.26 * pump + 0.04);
        let left_idle = hips_at + chest * v3(0.32, 0.02, 0.05);
        let mut left = left_idle.lerp(left_run, run);
        let mut chest = chest;
        let mut hips_at = hips_at;
        if self.haul > 0.01 {
            // Leans back and heaves.
            let d = self.friend - self.pos;
            let to = d.x.atan2(d.z);
            let k = (1.0 - run) * self.haul;
            let heave = (c.time * 6.5).sin();
            hips_at += heading(to) * (-0.10 - 0.05 * heave) * k - Vec3::Y * 0.10 * k;
            chest = chest.slerp(ry(f + aside(wrap(to - f), 1.0)) * rx(0.42 - 0.16 * heave), k);
            left = left.lerp(hips_at + Vec3::Y * 0.12 + heading(to) * (0.44 - 0.07 * heave), k);
            head = head.slerp(ry(f + aside(wrap(to - f), 1.4)) * rx(0.35), k);
        }
        let (mut grip, mut blade) = (grip, blade);
        if c.cheer > 0.0 {
            // Up it goes, both feet on the floor and the chest out.
            let k = c.cheer;
            chest = chest.slerp(ry(f + 0.10) * rx(-0.16 + 0.03 * breath), k);
            head = head.slerp(ry(f) * rx(-0.30), k);
            let (up, along) = crate::finale::salute(chest, c.time);
            grip = grip.lerp(hips_at + up, k);
            blade = blade.slerp(look(frame * along, frame * Vec3::X), k);
            left = left.lerp(hips_at + chest * v3(0.34, 0.06, 0.10), k);
        }
        Body {
            hips: hips_at,
            hip,
            chest,
            head,
            ankle: legs.ankle.map(|p| p + Vec3::Y * s.y),
            foot: legs.foot,
            grip,
            blade,
            left,
            hold: 0.0,
            knees_out: lerp(0.35, 0.05, run),
        }
    }

    /// The tilt that goes with speeding up or slowing down.
    fn leaning(&self) -> Quat {
        exp(Vec3::Y.cross(flat(self.lean.clamp_length_max(0.45))))
    }

    fn slash(&self, s: &Samurai, rig: &HeroRig, stride: f32) -> Body {
        let Stance::Slash { swing, t, centre } = s.stance else { unreachable!("only called while slashing") };
        let b = blade_at(&s.stance, 0.0).expect("a slash has a blade");
        let way = blade::way_of(swing);
        let rise = blade::rise_of(swing);
        let u = blade::progress(&s.stance).unwrap_or(0.0);
        let after = span(SLASH_STARTUP + SLASH_ACTIVE, SLASH_STARTUP + SLASH_ACTIVE + SLASH_RECOVERY, t);
        let k = smooth(u);
        let ease = 1.0 - ramp(0.45, 1.0, after);
        let run = self.run;
        let (legs, travel) = self.running_legs(rig, s.yaw, stride, run);
        // Shoulders go with the hands; further round on the left, where the right arm has to stretch.
        let a = wrap(b.yaw - centre);
        let twist = (if a > 0.0 { 0.86 } else { 0.62 } * a).clamp(-1.25, 1.35);
        let (lean, drop) = if rise > 0.0 {
            (lerp(0.52, -0.26, k), lerp(0.20, 0.0, k))
        } else if rise < 0.0 {
            (lerp(-0.24, 0.66, k), lerp(0.0, 0.20, k))
        } else {
            (0.20 + 0.10 * arch(u), 0.10 + 0.05 * arch(u))
        };
        // The weight goes after the blade and has to be fetched back.
        let carry = arch(span(0.0, 0.85, after));
        let lean = lean * (0.35 + 0.65 * ease) + 0.13 * carry;
        let drop = drop * (0.4 + 0.6 * ease) + 0.06 + 0.06 * carry * (1.0 - run);
        let bob = 0.03 * (2.0 * self.walk * TAU - 1.5).cos() * run;
        let chest = self.leaning() * ry(centre + twist + self.jolt) * rx(lean) * rz(-way * (0.16 * (2.0 * u - 1.0) * ease + 0.13 * carry));
        let wind = way * lerp(-0.35, 0.40, k) * ease;
        let hip = ry(travel + wrap(centre + twist - travel).clamp(-1.0, 1.0) * 0.35 + wind * 0.3) * rx(0.10 + lean * 0.2);
        // Steps into it when standing still.
        let lunge = (1.0 - run) * ease;
        let mut ankle = legs.ankle;
        let front = if way > 0.0 { RIGHT } else { LEFT };
        ankle[front] += heading(centre) * 0.30 * lunge;
        ankle[1 - front] -= heading(centre) * 0.16 * lunge;
        let hips = Vec3::Y * (rig.hip + s.y - drop - bob) + heading(centre) * (0.06 + 0.08 * lunge * k + 0.05 * carry);
        Body {
            hips,
            hip,
            chest,
            head: ry(centre + twist * 0.45) * rx(0.10 + lean * 0.35),
            ankle: ankle.map(|p| p + Vec3::Y * s.y),
            foot: legs.foot,
            grip: b.grip(),
            blade: b.turn(),
            left: hips + chest * v3(0.36, 0.12, 0.22),
            hold: ease,
            knees_out: 0.3,
        }
    }

    fn spin(&self, s: &Samurai, rig: &HeroRig, clockwise: bool, t: f32, start: f32) -> Body {
        let b = blade_at(&s.stance, 0.0).expect("a spin has a blade");
        let way = if clockwise { -1.0 } else { 1.0 };
        let coil = arch(t / SPIN_STARTUP) * f32::from(u8::from(t < SPIN_STARTUP));
        let after = span(SPIN_STARTUP + SPIN_ACTIVE, SPIN_STARTUP + SPIN_ACTIVE + SPIN_RECOVERY, t);
        let skid = arch(after.powf(0.6)) * (1.0 - after);
        let live = ramp(0.0, SPIN_STARTUP, t) * (1.0 - ramp(0.35, 1.0, after));
        // Everything goes round: shoulders just behind the blade, hips behind the shoulders.
        let chest_yaw = b.yaw - way * 0.12 + self.jolt * 0.6;
        let hip_yaw = b.yaw - way * (0.40 * live + 0.25 * coil);
        let hip_yaw = lerp(s.yaw + wrap(hip_yaw - s.yaw), hip_yaw, 1.0);
        let turned = wrap(b.yaw - start);
        let u = blade::progress(&s.stance).unwrap_or(0.0);
        let mut at = [Vec3::ZERO; 2];
        let mut pitch = [0.0; 2];
        let mut yaw = [0.0; 2];
        for i in [LEFT, RIGHT] {
            // Four quick steps to the turn, feet wide.
            let p = (u * 4.0 + i as f32 * 0.5).fract();
            let up = arch(p) * live * 0.13 * f32::from(u8::from(u > 0.0 && u < 1.0));
            let wide = lerp(0.20, 0.30, live) + 0.10 * skid;
            let side = v3(hip_yaw.cos(), 0.0, -hip_yaw.sin()) * out(i);
            at[i] = side * wide + heading(hip_yaw) * (0.10 * out(i) * way * live) + Vec3::Y * up;
            pitch[i] = up * 2.0;
            yaw[i] = hip_yaw + out(i) * 0.35;
        }
        let legs = feet(rig, at, pitch, yaw);
        let drop = 0.13 * live + 0.10 * coil + 0.13 * skid + 0.05;
        // Leans back against the pull of the blade.
        let chest = ry(chest_yaw) * rx(0.10 - 0.24 * live + 0.50 * skid + 0.25 * coil) * rz(way * 0.10 * live);
        let hips = Vec3::Y * (rig.hip - drop) - heading(b.yaw) * 0.07 * live;
        Body {
            hips,
            hip: ry(hip_yaw) * rx(0.12 * skid),
            chest,
            head: ry(chest_yaw + way * 0.35 * live) * rx(0.08 + 0.2 * skid + 0.02 * turned),
            ankle: legs.ankle,
            foot: legs.foot,
            grip: b.grip(),
            blade: b.turn(),
            left: hips + chest * v3(0.36, 0.12, 0.22),
            hold: 1.0 - ramp(0.55, 0.9, after),
            knees_out: 0.6,
        }
    }

    fn jump(&self, s: &Samurai, rig: &HeroRig, c: &Scenery, t: f32) -> Body {
        let u = (t / JUMP_AIR).min(1.0);
        let landed = span(JUMP_AIR, JUMP_AIR + JUMP_RECOVERY, t);
        let tuck = arch(u.powf(0.85)) * (1.0 - landed);
        let split = self.run * (1.0 - ramp(0.55, 0.95, u));
        let f = s.yaw;
        let frame = ry(f);
        let hips = v3(0.0, rig.hip + s.y - 0.04 - 0.12 * landed, 0.0) + heading(f) * 0.04;
        let ankle = [LEFT, RIGHT].map(|i| {
            let o = out(i);
            let z = 0.10 * tuck + o * 0.30 * split;
            let y = 0.33 * tuck + if o < 0.0 { 0.12 * split } else { 0.0 };
            // Reaches for the ground again on the way down.
            let floor = rig.ankle + s.y;
            frame * v3(o * (0.14 + 0.05 * tuck), floor + y, z)
        });
        let foot = [LEFT, RIGHT].map(|i| ry(f + out(i) * 0.1) * rx(0.55 * tuck + if i == RIGHT { 0.7 * split } else { -0.1 * split }));
        let chest = self.leaning() * ry(f - 0.20 * split) * rx(0.12 + 0.42 * tuck);
        // Sword up and back for balance, coming down with the feet.
        let high = arch(u.powf(0.7));
        let grip = hips + frame * v3(-0.30, lerp(0.10, 0.50, high), lerp(-0.05, 0.12, high));
        let dir = frame * aimed(PI + 0.35, lerp(-0.12, 0.62, high));
        Body {
            hips,
            hip: ry(f + 0.15 * split) * rx(-0.25 * tuck),
            chest,
            head: ry(f) * rx(0.12 - 0.1 * tuck + 0.02 * (c.time * 3.0).sin()),
            ankle,
            foot,
            grip,
            blade: look(dir, frame * v3(0.8, 0.6, 0.0)),
            left: hips + chest * v3(0.52, 0.42 * high, 0.10),
            hold: 0.0,
            knees_out: 0.35,
        }
    }

    /// Head over heels in a ball, the sword held straight out along the axle.
    fn roll(&self, s: &Samurai, rig: &HeroRig, c: &Scenery, t: f32, yaw: f32, stride: f32) -> Body {
        let whole = rolling(c.place);
        let u = (t / whole).min(1.0);
        let a = TAU * lerp(u, smooth(u), 0.45);
        let frame = ry(yaw);
        let r = frame * rx(a);
        let hip = r * rx(-0.55);
        let chest = r * rx(0.62);
        let head = r * rx(1.25);
        // Offsets from the middle of the ball.
        let hips = r * v3(0.0, -0.14, -0.14);
        let ankle = [LEFT, RIGHT].map(|i| r * v3(out(i) * 0.12, -0.30, 0.16));
        let neck = hips + chest * rig.at(H::Head);
        let mut low = f32::MAX;
        for (p, radius) in [
            (hips, 0.20),
            (hips + chest * v3(0.0, 0.2, -0.05), 0.22),
            (neck + head * v3(0.0, 0.34, -0.05), 0.33),
            (ankle[0] + r * v3(0.0, -0.1, 0.1), 0.09),
            (ankle[1] + r * v3(0.0, -0.1, 0.1), 0.09),
        ] {
            low = low.min(p.y - radius);
        }
        // A crest may scuff the paving but not plough it: the ball rides up over it.
        for p in &rig.crest {
            low = low.min((neck + head * *p).y + CREST_DEEP);
        }
        let mid = Vec3::Y * (s.y - low);
        let ball = Body {
            hips: hips + mid,
            hip,
            chest,
            head,
            ankle: ankle.map(|p| p + mid),
            foot: [r * rx(0.4); 2],
            grip: mid + r * v3(-0.36, 0.02, 0.12),
            blade: look(frame * v3(-1.0, 0.03, -0.10), r * Vec3::Y),
            left: mid + r * v3(0.20, -0.18, 0.30),
            hold: 0.0,
            knees_out: 0.4,
        };
        let done = ramp(whole, whole + ROLL_RECOVERY, t);
        if done > 0.0 {
            let mut up = self.free(s, rig, c, stride);
            up.hips.y -= 0.12 * (1.0 - done);
            return ball.mix(&up, done);
        }
        ball
    }

    fn stumble(&self, s: &Samurai, rig: &HeroRig, c: &Scenery, t: f32, stride: f32) -> Body {
        let u = t / STUMBLE_TIME;
        let k = 1.0 - ramp(0.45, 1.0, u);
        let mut b = self.free(s, rig, c, stride);
        let knock = self.knock;
        let over = exp(Vec3::Y.cross(knock) * 0.62 * k);
        let flail = c.time * 25.0;
        b.hips += Vec3::Y * (-0.07 * k) + knock * 0.10 * k;
        b.chest = over * b.chest;
        b.head = exp(Vec3::Y.cross(knock) * -0.35 * k) * b.head * rz(0.25 * k * flail.sin());
        b.hip = exp(Vec3::Y.cross(knock) * 0.3 * k) * b.hip;
        let frame = ry(s.yaw);
        b.left = b.left.lerp(b.hips + b.chest * v3(0.50, 0.48 + 0.10 * flail.sin(), 0.10 * flail.cos()), k);
        b.grip = b.grip.lerp(b.hips + b.chest * v3(-0.46, 0.36, 0.05), k);
        b.blade = b.blade.slerp(look(frame * aimed(-1.75 + 0.25 * flail.sin() * k, 0.38), frame * v3(0.3, 0.9, 0.0)), k);
        // One foot off the floor, looking for somewhere to go.
        b.ankle[LEFT] += v3(0.0, 0.26, 0.0) * arch(u * 1.4) + knock * -0.18 * k;
        b.knees_out = 0.6;
        b
    }

    /// Somebody's phone has gone: down on both knees, sword laid back along the floor, waiting. Then a bow.
    fn kneel(&self, s: &Samurai, rig: &HeroRig, t: f32) -> Body {
        let f = s.yaw;
        let frame = ry(f);
        let k = smooth(t / 0.7);
        let bow = smooth(self.gone / BOW_TIME);
        let hips = v3(0.0, lerp(rig.hip, 0.34, k), -0.12 * k);
        let chest = ry(f) * rx(0.06 * k + 0.95 * bow);
        let ankle = [LEFT, RIGHT].map(|i| frame * v3(out(i) * 0.17, lerp(rig.ankle, 0.12, k), lerp(0.0, -0.36, k)));
        let knee = frame * v3(0.17, 0.30, 0.22);
        Body {
            hips,
            hip: ry(f) * rx(0.15 * bow),
            chest,
            head: ry(f) * rx(0.14 * k + 1.0 * bow),
            ankle,
            foot: [LEFT, RIGHT].map(|i| ry(f + out(i) * 0.1) * rx(1.35 * k)),
            grip: hips + frame * v3(-0.44, 0.16, 0.16),
            blade: look(frame * v3(-0.12, -0.13, -0.98), frame * v3(0.9, 0.45, 0.0)),
            left: knee.lerp(hips + chest * v3(0.32, 0.02, 0.05), 1.0 - k),
            hold: 0.0,
            knees_out: 0.25,
        }
    }

    /// How much of this samurai is there to see: whole, half seen through while missing, and nothing once gone.
    pub fn presence(&self, s: &Samurai) -> f32 {
        match s.stance {
            Stance::Away { t } => lerp(1.0, 0.5, span(0.0, 0.5, t)) * (1.0 - span(BOW_TIME, BOW_TIME + FADE_TIME, self.gone)),
            _ => 1.0,
        }
    }

    /// Flat on the face, crawling with one arm, dragging the sword that got them into this.
    fn down(&self, s: &Samurai, rig: &HeroRig, t: f32) -> Body {
        let f = s.yaw;
        let frame = ry(f);
        let fall = smooth(t / 0.38).powf(1.6);
        let thump = arch(span(0.38, 0.60, t)) * 0.07;
        let crawl = span(0.1, 0.5, self.speed);
        let a = self.walk * TAU * 2.2;
        let wave = self.waving * (1.0 - crawl * 0.6);
        let pulled = self.pulled;
        let prop = 0.50 * wave + 0.75 * pulled + 0.10 * (a.sin() * crawl);
        let lie = lerp(0.0, 1.38, fall);
        let hips = v3(0.0, lerp(rig.hip, 0.19, fall) + thump + 0.26 * pulled, 0.0) + heading(f) * lerp(0.0, -0.28, fall);
        let hip = ry(f + 0.12 * a.cos() * crawl) * rx(lie - 0.55 * pulled) * rz(0.10 * a.sin() * crawl);
        let chest = ry(f + 0.16 * a.sin() * crawl) * rx(lie - prop * fall - 0.10) * rz(0.12 * wave * (t * 10.0).sin());
        let ankle = [LEFT, RIGHT].map(|i| {
            let phase = (a + i as f32 * PI).sin() * crawl;
            let lying = v3(out(i) * 0.18, 0.13 + 0.12 * phase.max(0.0), -0.74 + 0.22 * phase.max(0.0));
            let kneel = v3(out(i) * 0.17, rig.ankle, -0.42);
            let lying = lying.lerp(kneel, pulled);
            frame * v3(out(i) * 0.18, rig.ankle, 0.0).lerp(lying, fall)
        });
        let foot = [LEFT, RIGHT].map(|_| ry(f) * rx(lerp(0.0, 1.35, fall)));
        let reach = v3(0.26, 0.06 + 0.10 * a.cos().max(0.0) * crawl, 0.50 + 0.17 * a.sin() * crawl);
        let mut left = frame * reach;
        // Over here!
        let wag = (t * 11.0).sin();
        left = left.lerp(frame * v3(0.52 + 0.30 * wag, 1.05 - 0.14 * wag.abs(), 0.16), wave * (1.0 - pulled));
        let to = (self.helper - self.pos).try_normalize().unwrap_or(heading(f));
        left = left.lerp(hips + to * 0.5 + Vec3::Y * 0.45, span(0.0, 0.4, pulled));
        let left = (hips + frame * v3(0.36, 0.0, 0.1)).lerp(left, fall);
        let grip = (hips + frame * v3(-0.42, 0.1, 0.1)).lerp(frame * v3(-0.46, 0.09, 0.02 - 0.05 * a.sin() * crawl), fall);
        let blade = look(frame * aimed(PI + 0.42, -0.012 - 0.1 * (1.0 - fall)), frame * v3(0.9, 0.35, 0.0));
        let up = 0.35 * wave + 0.2 * pulled;
        let look_at = f + aside(wrap(to.x.atan2(to.z) - f), 1.0) * span(0.0, 0.3, pulled);
        Body {
            hips,
            hip,
            chest,
            head: ry(look_at) * rx(lerp(0.0, 0.50 - up, fall)) * rz(0.12 * (t * 2.0).sin() * fall),
            ankle,
            foot,
            grip,
            blade,
            left,
            hold: 0.0,
            knees_out: 0.4,
        }
    }

    /// Hauled up, a hop to make sure everything still works, sword round the head and back on the shoulder.
    fn rise(&self, s: &Samurai, rig: &HeroRig, c: &Scenery, t: f32) -> Body {
        let u = t / RISE_TIME;
        let mut b = self.free(s, rig, c, 1.2);
        let k = 1.0 - ramp(0.0, 0.45, u);
        let hop = arch(span(0.25, 0.85, u)) * 0.24;
        let frame = ry(s.yaw);
        b.hips.y += hop - 0.32 * k;
        for a in &mut b.ankle {
            a.y += hop * 0.9;
        }
        b.chest *= rx(0.75 * k - 0.25 * arch(u));
        b.head *= rx(-0.25 * arch(u));
        let round = ease_out(u) * TAU;
        let whirl = arch(span(0.0, 0.9, u));
        b.grip = b.grip.lerp(b.hips + frame * v3(-0.16, 0.62, 0.12), whirl);
        b.blade = b.blade.slerp(look(aimed(s.yaw + PI + 0.2 - round, 0.45), Vec3::Y.cross(heading(s.yaw - round))), whirl);
        b.left = b.left.lerp(b.hips + b.chest * v3(0.46, 0.46, 0.05), whirl);
        b.knees_out = 0.5;
        b
    }

    /// Bends the limbs to fit and hangs the scarf.
    fn assemble(&mut self, b: &Body, s: &Samurai, rig: &HeroRig, dt: f32) {
        let base = self.pos;
        let set = |me: &mut Hero, j: H, at: Vec3, turn: Quat| {
            me.at[j as usize] = at;
            me.turn[j as usize] = turn;
        };
        let hips = b.hips;
        set(self, H::Pelvis, hips, b.hip);
        for (i, thigh, shin, foot) in [(LEFT, H::ThighL, H::ShinL, H::FootL), (RIGHT, H::ThighR, H::ShinR, H::FootR)] {
            let from = hips + b.hip * rig.at(thigh);
            let hinge = b.foot[i] * v3(0.35, 0.0, 0.0) + b.hip * v3(1.0, 0.0, -out(i) * b.knees_out);
            // A leg only folds so far: closer to the hip than this and the knee would not know where to go.
            // Further out it may be above the hip, the further the higher. With no bound there, a foot held up beside the hip dropped by half a leg
            // in the one picture in which it came near.
            let mut to = b.ankle[i];
            let clear = vec2(to.x - from.x, to.z - from.z).length_squared() - FOLD * FOLD;
            let most = from.y + clear.abs().sqrt().copysign(clear);
            to.y = to.y.min(lerp(to.y, most, self.upright));
            // A foot that is held up beside the hip in a stumble goes by where the knee has no side of its own: there it whipped across and back within
            // two pictures. It goes round at a pace of its own, as an elbow does.
            let line = (to - from).normalize_or(Vec3::NEG_Y);
            let want = (hinge - line * hinge.dot(line)).normalize_or(Vec3::ZERO);
            let old = b.hip * self.knee[i];
            let old = (old - line * old.dot(line)).normalize_or(want);
            let axis = if matches!(s.stance, Stance::Stumble { .. }) {
                let off = line.dot(old.cross(want)).atan2(old.dot(want));
                exp(line * off.clamp(-KNEE_TURNS * dt, KNEE_TURNS * dt)) * old
            } else {
                hinge
            };
            self.knee[i] = b.hip.conjugate() * axis.normalize_or(want);
            let bent = rig.leg[i].bend(from, to, axis);
            let knee = from + bent.first * rig.leg[i].a;
            set(self, thigh, from, bent.first);
            set(self, shin, knee, bent.second);
            set(self, foot, knee + bent.second * rig.leg[i].b, b.foot[i]);
        }
        let torso = hips + b.hip * rig.at(H::Torso);
        set(self, H::Torso, torso, b.chest);
        set(self, H::Head, torso + b.chest * rig.at(H::Head), b.head);

        // Right hand first: it owns the sword. If the arm is too short the sword comes to it, never the other way round.
        let along = b.blade * Vec3::Z;
        let hand_for = |shoulder: Vec3, hilt: Vec3| {
            let e = hilt - shoulder;
            let across = e - along * e.dot(along);
            look(along, b.blade * v3(0.0, 0.07, 0.0) - across)
        };
        let shoulder = [torso + b.chest * rig.at(H::UpperL), torso + b.chest * rig.at(H::UpperR)];
        let mut grip = b.grip;
        let hilt = grip + along * 0.09;
        let hand_r = hand_for(shoulder[RIGHT], hilt);
        // An elbow only folds so far either: a hand that gets too close to the shoulder goes round it, outside and in front.
        let front = |i: usize| b.chest * v3(out(i) * 0.5, -0.45, 0.74).normalize();
        let clear = |i: usize, d: Vec3| {
            let near = 1.0 - d.length() / ELBOW;
            if near <= 0.0 {
                return d;
            }
            (d + front(i) * ELBOW * near).normalize_or(front(i)) * ELBOW
        };
        // Eased, or a hilt that skims past the shoulder would be thrown from one side of it to the other. And its way there keeps as clear: straight
        // past the shoulder, or right across it in one picture, it would throw the elbow out and back. It goes round.
        let keep_clear = |me: &mut Hero, i: usize, d: Vec3| {
            me.dodge[i] += (clear(i, d) - d - me.dodge[i]) * chase(30.0, dt);
            let mut at = d + me.dodge[i];
            let was = b.chest * me.hand[i];
            let way = at - was;
            let nearest = was + way * (-was.dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
            if nearest.length() < ELBOW {
                let to = at.normalize_or(front(i));
                let from = was.normalize_or(to);
                let turn = log(Quat::from_rotation_arc(from, to));
                let part = if turn.length() > ROUND * dt { ROUND * dt / turn.length() } else { 1.0 };
                at = exp(turn * part) * from * lerp(was.length(), at.length(), part).max(ELBOW);
                me.dodge[i] = at - d;
            }
            me.hand[i] = b.chest.conjugate() * at;
            at
        };
        let wrist = hilt - hand_r * rig.grip[RIGHT];
        let d = wrist - shoulder[RIGHT];
        self.shift = keep_clear(self, RIGHT, d).clamp_length_max(rig.arm[RIGHT].reach() * 0.985) - d;
        grip += self.shift;
        // Never through the paving, at the size it is drawn.
        let tip = lerp(s.y, grip.y, HERO_SCALE) + along.y * 2.5;
        if tip < 0.04 {
            let lift = ((0.04 - tip) / HERO_SCALE).min(0.5);
            grip.y += lift;
            self.shift.y += lift;
        }
        set(self, H::Sword, grip, b.blade);
        // Elbows hang down and back; the one place this axis fails is a hand held out, forward and low, where none goes.
        let hinge = |i: usize| b.chest * v3(-1.0, 0.5 * out(i), -out(i));
        let flutter = (self.turning * 0.05).clamp(-0.4, 0.4);
        let arm = |me: &mut Hero, i: usize, wrist: Vec3, hand: Quat| {
            let (upper, fore, end) = if i == LEFT { (H::UpperL, H::ForeL, H::HandL) } else { (H::UpperR, H::ForeR, H::HandR) };
            // The hand goes where it must; the elbow follows at its own pace, rather than whip round when the hand passes close by.
            let line = (wrist - shoulder[i]).normalize_or(Vec3::NEG_Y);
            let want = (hinge(i) - line * hinge(i).dot(line)).normalize_or(Vec3::ZERO);
            let old = b.chest * me.fold[i];
            let old = (old - line * old.dot(line)).normalize_or(want);
            let off = line.dot(old.cross(want)).atan2(old.dot(want));
            let axis = exp(line * (off * chase(14.0, dt)).clamp(-8.0 * dt, 8.0 * dt)) * old;
            me.fold[i] = b.chest.conjugate() * axis;
            let bent = rig.arm[i].bend(shoulder[i], wrist, axis);
            let elbow = shoulder[i] + bent.first * rig.arm[i].a;
            set(me, upper, shoulder[i], bent.first);
            // The great sleeves swing about the arm as the body turns.
            set(me, fore, elbow, bent.second * ry(flutter));
            set(me, end, elbow + bent.second * rig.arm[i].b, hand);
        };
        // The same turn of the hand as above: a new one would swing the wrist back to where it must not be.
        let hilt = grip + along * 0.09;
        arm(self, RIGHT, hilt - hand_r * rig.grip[RIGHT], hand_r);
        let hilt = grip - along * 0.15;
        let on = hand_for(shoulder[LEFT], hilt);
        let on_wrist = hilt - on * rig.grip[LEFT];
        // A loose hand carries on the line of the forearm.
        let free = rig.arm[LEFT].bend(shoulder[LEFT], b.left, hinge(LEFT)).second * rx(-0.25);
        // Lets go rather than stretch.
        let stretch = (on_wrist - shoulder[LEFT]).length() / rig.arm[LEFT].reach();
        let hold = b.hold.clamp(0.0, 1.0) * (1.0 - span(1.05, 1.45, stretch));
        self.hold += (hold - self.hold).clamp(-9.0 * dt, 8.0 * dt);
        let hold = smooth(self.hold);
        let d = b.left.lerp(on_wrist, hold) - shoulder[LEFT];
        let to = shoulder[LEFT] + keep_clear(self, LEFT, d);
        arm(self, LEFT, to, free.slerp(on, hold));

        // Scarf: three lengths of cloth in the wind of our own making.
        let back = b.chest * Vec3::NEG_Z;
        let mut wind = flat(self.drift) * -0.22 + Vec3::Y * (-1.0 - s.vy * 0.12);
        wind += back * 0.25;
        let side = b.chest * Vec3::X;
        let mut from = torso;
        let mut up = b.chest;
        for (n, j) in [H::Scarf0, H::Scarf1, H::Scarf2].into_iter().enumerate() {
            let flap = (self.walk * TAU * 2.0 - n as f32 * 1.2).sin() * 0.16 * self.run + (self.blend * 3.0 + n as f32).sin() * 0.03;
            let mut goal = (wind + Vec3::Y * flap + side * flap * 0.6).normalize_or(Vec3::NEG_Y);
            // Stays outside the back.
            let inside = goal.dot(back) - 0.12;
            if inside < 0.0 {
                goal = (goal - back * inside).normalize_or(Vec3::NEG_Y);
            }
            let omega = [17.0, 12.0, 9.0][n];
            spring3(&mut self.scarf[n], &mut self.scarf_v[n], goal, omega, 0.42, dt);
            let dir = self.scarf[n].normalize_or(Vec3::NEG_Y);
            self.scarf[n] = dir;
            from += up * rig.at(j);
            let turn = hang(dir, side);
            set(self, j, from, turn);
            up = turn;
        }
        for p in &mut self.at {
            *p += base;
        }
    }

    /// Remembers where the blade has been, in steps finer than the picture.
    fn trail(&mut self, s: &Samurai, before: Vec3, dt: f32) {
        for p in &mut self.ribbon {
            p.age += dt;
        }
        let live = is_live(&s.stance);
        let spin = matches!(s.stance, Stance::Spin { .. });
        if live {
            self.ribbon_life = if spin { 0.42 } else { 0.17 };
        }
        let life = self.ribbon_life;
        self.ribbon.retain(|p| p.age < life);
        if dt <= 0.0 {
            return;
        }
        // Part of the last frame may have been live even if this one is not.
        let steps = if spin { 4 } else { 5 };
        let sword = H::Sword as usize;
        let now = (self.at[sword], self.turn[sword]);
        for i in 0..steps {
            let ago = dt * (1.0 - (i + 1) as f32 / steps as f32);
            let then = shifted(&s.stance, ago);
            if !is_live(&then) {
                continue;
            }
            let (at, turn) = if ago <= 1e-6 {
                now
            } else {
                let Some(b) = blade_at(&s.stance, ago) else { continue };
                let here = self.pos.lerp(before, ago / dt);
                (here + b.grip() + self.shift, b.turn())
            };
            let along = turn * Vec3::Z;
            let at = self.grown(at);
            let last = self.ribbon.last().map_or(f32::MAX, |p| p.tip.distance_squared(at + along * 2.5));
            if last < 1e-4 {
                continue;
            }
            self.ribbon.push(Slice { inner: at + along * 0.95, tip: at + along * 2.5, age: ago });
        }
    }

    pub fn draw(&self, rig: &HeroRig, look: &HeroLook, scene: &mut Scene) {
        let feet = self.pos + Vec3::Y * self.air;
        let about = |s: Vec3, p: Vec3| Mat4::from_translation(p) * Mat4::from_scale(s) * Mat4::from_translation(-p);
        let grow = about(Vec3::splat(HERO_SCALE), feet) * about(squash(1.0 + self.bounce), self.pos);
        for j in 0..HN {
            let Some(mesh) = rig.mesh[j] else { continue };
            let sword = j == H::Sword as usize;
            let at = if sword {
                // Thicker, but not longer.
                Mat4::from_scale_rotation_translation(v3(HERO_SCALE, HERO_SCALE, 1.0), self.turn[j], self.grown(self.at[j]))
            } else {
                grow * Mat4::from_rotation_translation(self.turn[j], self.at[j])
            };
            let mut i = Instance::new(mesh, at);
            i.tint = [look.lift; 3];
            i.glow = look.glow;
            i.flash = (self.flash * 0.8).min(1.0);
            i.opacity = look.opacity;
            i.outline = [look.colour[0], look.colour[1], look.colour[2], if sword { SWORD_OUTLINE } else { HERO_OUTLINE }];
            scene.instances.push(i);
        }
    }
}

fn shifted(s: &Stance, ago: f32) -> Stance {
    match *s {
        Stance::Slash { swing, t, centre } => Stance::Slash { swing, t: t - ago, centre },
        Stance::Spin { clockwise, t, start } => Stance::Spin { clockwise, t: t - ago, start },
        other => other,
    }
}

#[derive(Clone, Copy)]
pub struct HeroLook {
    /// The seat's own.
    pub colour: [f32; 3],
    pub glow: [f32; 3],
    pub opacity: f32,
    /// How much brighter than painted.
    pub lift: f32,
}

/// The blade of a stance, for anyone who wants to check it.
pub fn swept_yaw(s: &Stance) -> Option<f32> {
    blade_at(s, 0.0).map(|b: Blade| b.yaw)
}
