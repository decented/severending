//! The night's bell has rung. The rules stand still from that tick on, so everything here runs on the stage's own clock: what was in the
//! air comes down, whoever was busy finishes, and then the sun is up: each of them sags in its own way and goes to ash.

use crate::math::*;
use crate::pose::*;
use crate::rig::J;
use glam::{Quat, Vec3};
use sev_sim::tune::*;
use sev_sim::{Arena, Mind, Piece, Place, Samurai, Shape, Stance, World};
use std::f32::consts::PI;

/// Seconds of the stage's clock from the bell to broad daylight: before the results come up.
pub const DAWN: f32 = 2.0;
/// And until the bell hangs still again.
pub const RINGS: f32 = 4.0;
/// How light it has got by itself when the bell rings, out of 1.
const FIRST: f32 = 0.30;
/// When a piece that has nothing left to do begins to go to ash, and when nothing is left of it. All of it before the results come up.
const ASH: (f32, f32) = (0.40, 1.30);
/// Nothing that tumbles is waited for longer: by then it has come down. What a blow has knocked away would lie there for a good second more, and with
/// that it would still be there as the results come up.
const LANDED: f32 = 1.2;
/// The samurai look round first.
const LIFT: (f32, f32) = (0.9, 1.6);
/// The sound goes round the square; nobody sits down before it has reached them.
const SOUND: f32 = 42.0;

/// How light it is, 0 night to 1 sunrise, `ticks` into a run and `e` seconds after its bell.
pub fn light(ticks: u32, night: bool, e: f32) -> f32 {
    let left = NIGHT_LENGTH - ticks as f32 * sev_sim::DT;
    let before = if night { FIRST * smooth(1.0 - left / FIRST_LIGHT) } else { 0.0 };
    lerp(before, 1.0, smooth(e / DAWN))
}

/// How much of a piece is ash that has had nothing left to do for `t` seconds.
pub fn ash(t: f32) -> f32 {
    span(ASH.0, ASH.1, t)
}

/// How high something thrown is `e` seconds later.
fn height(y: f32, vy: f32, e: f32) -> f32 {
    if y <= 0.0 && vy <= 0.0 {
        return y;
    }
    (y + vy * e - 0.5 * GRAVITY * e * e).max(0.0)
}

/// A piece `e` seconds after the rules stopped, and how long it has had nothing left to do.
pub fn piece(p: &Piece, e: f32) -> (Piece, Option<f32>) {
    let mut q = p.clone();
    let (left, mind) = match p.mind {
        Mind::Arrive { t } => (ARRIVE_TIME - t, Mind::Arrive { t: t + e }),
        Mind::Tumble { t, total } => ((total - t).min(LANDED), Mind::Tumble { t: t + e, total }),
        _ => (0.0, Mind::Roam),
    };
    q.y = height(p.y, p.vy, e);
    if e < left {
        q.mind = mind;
        (q, None)
    } else {
        q.mind = Mind::Roam;
        (q.vel, q.vy) = (glam::Vec2::ZERO, 0.0);
        (q, Some(e - left.max(0.0)))
    }
}

/// How long after the bell a piece this far from it gives up.
pub fn delay(far: f32, seed: f32) -> f32 {
    (far / SOUND).min(0.45) + 0.12 * seed
}

/// A samurai `e` seconds after the rules stopped: finishes the stroke, the jump or the roll, then stands easy.
pub fn samurai(s: &Samurai, e: f32, place: Place) -> Samurai {
    let mut q = s.clone();
    q.vel = glam::Vec2::ZERO;
    q.y = height(s.y, s.vy, e);
    q.shield = (s.shield - e).max(0.0);
    let (left, stance) = match s.stance {
        Stance::Free => (0.0, Stance::Free),
        Stance::Slash { swing, t, centre } => {
            (SLASH_STARTUP + SLASH_ACTIVE + SLASH_RECOVERY - t, Stance::Slash { swing, t: t + e, centre })
        }
        Stance::Spin { clockwise, t, start } => {
            (SPIN_STARTUP + SPIN_ACTIVE + SPIN_RECOVERY - t, Stance::Spin { clockwise, t: t + e, start })
        }
        Stance::Jump { t } => (JUMP_AIR + JUMP_RECOVERY - t, Stance::Jump { t: t + e }),
        Stance::Roll { t, yaw } => (crate::hero::rolling(place) + ROLL_RECOVERY - t, Stance::Roll { t: t + e, yaw }),
        Stance::Stumble { t } => (STUMBLE_TIME - t, Stance::Stumble { t: t + e }),
        Stance::Rising { t } => (RISE_TIME - t, Stance::Rising { t: t + e }),
        // A friend on the floor is still on the floor, but may wave.
        Stance::Down { t } => (f32::MAX, Stance::Down { t: t + e }),
        Stance::Away { t } => (f32::MAX, Stance::Away { t: t + e }),
    };
    q.stance = if e < left { stance } else { Stance::Free };
    q
}

/// How far up the swords are.
pub fn cheer(e: f32) -> f32 {
    ramp(LIFT.0, LIFT.1, e)
}

/// The ways a whole zombie calls it a night.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Sit,
    Kneel,
    Back,
    Bow,
    /// Was lying there already.
    Stay,
}

pub fn way(seed: f32, tripped: bool) -> Way {
    match (seed * 4.0) as u32 {
        _ if tripped => Way::Stay,
        0 => Way::Sit,
        1 => Way::Kneel,
        2 => Way::Back,
        _ => Way::Bow,
    }
}

/// The pose of something that has given up, `t` seconds ago.
pub fn pose(c: &Ctx, way: Way, t: f32, p: &mut Pose) {
    // First everything stops and droops, then it goes down.
    let u = span(0.22, 1.25, t);
    match c.shape {
        Shape::Whole => whole(c, way, u, t, p),
        Shape::Upper => upper(c, u, p),
        Shape::Legs => legs_down(c, u, p),
        Shape::Leg => crate::leg::pose(c, p),
        _ => crate::bits::pose(c, p),
    }
    // The last of it is a drop, not a glide.
    p.scale = squash(1.0 - 0.13 * arch(span(0.88, 1.25, span(0.22, 1.25, t) + (t - 1.25).max(0.0) * 1.2)));
    p.stiff = 0.8;
}

/// Out of the legs' own way: the pelvis tips back as the seat goes down.
fn seat(c: &Ctx, p: &mut Pose, k: f32, apart: [f32; 2], out_front: [f32; 2]) {
    p.pos = v3(0.0, lerp(c.rig.waist - 0.06, 0.18, k), -0.30 * k);
    p.set(J::Pelvis, rx(-1.25 * k));
    let feet = [LEFT, RIGHT].map(|i| Foot {
        at: v3(out(i) * lerp(0.17, apart[i], k), 0.0, lerp(0.02, out_front[i], k)),
        // Heels down, toes up, once the weight is off them.
        pitch: -1.05 * ramp(0.55, 1.0, k),
        yaw: out(i) * lerp(0.15, 0.45, k),
    });
    legs(c.rig, p, feet, 0.35);
}

fn whole(c: &Ctx, way: Way, u: f32, t: f32, p: &mut Pose) {
    let k = ease_drop(u);
    let droop = ramp(0.0, 0.25, t);
    let breath = c.s(1.7, 0.0);
    let nod = 0.05 * c.s(0.9, 1.0);
    let list = if c.seed > 0.5 { 1.0 } else { -1.0 };
    let mut lids = [0.45 * droop + 0.40 * k, 0.55 * droop + 0.40 * k];
    match way {
        Way::Sit => {
            seat(c, p, k, [0.20, 0.24], [0.30, 0.34]);
            p.set(J::Torso, rx(0.22 * droop + 0.18 * k + 0.03 * breath) * rz(list * 0.12 * k));
            p.set(J::Head, rx(0.35 * droop + 0.20 * k + nod) * rz(list * 0.22 * k));
            for i in [LEFT, RIGHT] {
                arm(p, i, lerp(0.15, 0.50, k), 0.10 + 0.18 * k, 0.05, 0.25 + 0.25 * k);
                hand(p, i, 0.5 + 0.3 * k, 0.2);
            }
        }
        Way::Kneel | Way::Bow => {
            // Down on both knees and back on the heels; one of them goes on until the forehead is on the floor.
            let bow = if way == Way::Bow { ramp(0.55, 1.0, u) } else { 0.0 };
            p.pos = v3(0.0, lerp(c.rig.waist - 0.06, 0.37, k), lerp(0.0, -0.05, k));
            p.set(J::Pelvis, rx(0.10 * k + 0.45 * bow));
            let feet = [LEFT, RIGHT].map(|i| Foot {
                at: v3(out(i) * 0.17, 0.0, lerp(0.02, -0.30, k)),
                pitch: 1.25 * k,
                yaw: out(i) * 0.1 * (1.0 - k),
            });
            legs(c.rig, p, feet, 0.25);
            p.set(J::Torso, rx(0.22 * droop + 0.20 * k + 0.95 * bow + 0.03 * breath) * rz(list * 0.07 * k * (1.0 - bow)));
            p.set(J::Head, rx(0.35 * droop + 0.30 * k - 0.35 * bow + nod) * rz(-list * 0.18 * k));
            for i in [LEFT, RIGHT] {
                arm(p, i, lerp(0.15, 0.30, k) + 2.1 * bow, 0.10 + 0.10 * k, 0.0, 0.15 + 0.15 * k);
                hand(p, i, 0.4, 0.15);
            }
        }
        Way::Back => {
            // Sits, thinks better of it, and lies right back.
            let sit = ease_drop(span(0.0, 0.6, u));
            let lie = ramp(0.48, 1.0, u);
            seat(c, p, sit, [0.22, 0.17], [0.32, lerp(0.30, 0.16, lie)]);
            p.set(J::Torso, rx(0.22 * droop + 0.15 * sit - 1.72 * lie + 0.02 * breath) * rz(list * 0.06 * lie));
            p.set(J::Head, rx(0.35 * droop * (1.0 - lie) + 0.10 * lie) * rz(list * 0.30 * lie));
            for i in [LEFT, RIGHT] {
                arm(p, i, lerp(0.20, 0.10, lie), 0.12 + (1.25 + 0.2 * out(i) * list) * lie, 0.05, 0.25);
                hand(p, i, 0.4 * (1.0 - lie), 0.25);
            }
            lids = lids.map(|l| lerp(l, 1.0, lie));
        }
        Way::Stay => {
            p.rot = rx(1.50);
            p.pos = v3(0.0, 0.2, 0.35);
            p.set(J::Head, rx(-0.45 + 0.30 * k) * ry(0.6 * list * k));
            for i in [LEFT, RIGHT] {
                p.set([J::ThighL, J::ThighR][i], rz(out(i) * 0.20));
                p.set([J::FootL, J::FootR][i], rx(0.7));
                arm(p, i, 2.6 - 0.3 * k, 0.35 + 0.2 * k, 0.1, 0.5);
                hand(p, i, 0.2, 0.1);
            }
        }
    }
    p.floor = Some(0.0);
    face(p, c, 0.30 * arch(span(0.1, 0.9, t)) + 0.08 + 0.05 * breath, lids);
}

/// Sinks, then lets go.
fn ease_drop(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    lerp(smooth(u), u * u, 0.45)
}

fn upper(c: &Ctx, u: f32, p: &mut Pose) {
    let k = ease_drop(u);
    let breath = 0.02 * c.s(1.7, 0.0);
    let list = if c.seed > 0.5 { 1.0 } else { -1.0 };
    let over = c.seed > 0.45;
    // Down on its chin, or over on its back.
    let pitch = lerp(0.95, if over { 1.42 } else { -1.40 }, k) + breath;
    p.rot = rx(pitch) * rz(list * 0.10 * k);
    p.pos = v3(0.0, 0.17 - 0.12 * pitch.cos(), -0.22 * pitch.sin());
    p.set(J::Head, if over { rx(-0.45 + 0.15 * k) * ry(0.7 * list * k) } else { rx(0.10) * rz(0.3 * list * k) });
    for i in [LEFT, RIGHT] {
        if over {
            arm(p, i, lerp(1.6, 2.5, k), 0.3 + 0.25 * k, 0.1, 0.5);
        } else {
            arm(p, i, lerp(1.4, 0.15, k), 0.3 + 1.0 * k, 0.1, 0.3);
        }
        hand(p, i, 0.2, 0.2);
    }
    p.floor = Some(0.0);
    face(p, c, 0.12, [0.45 + 0.5 * k, 0.55 + 0.4 * k]);
}

fn legs_down(c: &Ctx, u: f32, p: &mut Pose) {
    let k = ease_drop(u);
    seat(c, p, k, [0.20, 0.24], [0.28, 0.33]);
    if c.seed > 0.5 {
        // Topples over sideways the moment it sits.
        let fall = ramp(0.55, 1.0, u);
        p.rot = rz((if c.seed > 0.75 { 1.0 } else { -1.0 }) * PI * 0.45 * fall) * Quat::IDENTITY;
    }
    p.floor = Some(0.0);
}

/// Sound rings of the bell: when each stroke falls, and how loud.
pub const TOLLS: [(f32, f32); 2] = [(0.0, 1.0), (2.1, 0.55)];

/// How brightly the bell shines `e` seconds after its first stroke.
pub fn ringing(e: f32) -> f32 {
    TOLLS.iter().map(|(at, loud)| if e >= *at { loud * (-(e - at) * 1.6).exp() } else { 0.0 }).sum::<f32>().min(1.2)
}

/// Which stroke falls between two moments.
pub fn toll(before: f32, now: f32) -> Option<f32> {
    TOLLS.iter().find(|(at, _)| (before < *at && *at <= now) || (*at == 0.0 && before == 0.0 && now > 0.0)).map(|t| t.1)
}

/// Where a sword held up in triumph is, from the hips.
pub fn salute(chest: Quat, time: f32) -> (Vec3, Vec3) {
    let sway = 0.06 * (time * 1.7).sin();
    (chest * v3(-0.24, 0.82, 0.12), v3(-0.16 + sway, 1.0, 0.10).normalize())
}

/// The world as it is shown `e` seconds after the bell, and how long each piece has been at rest. The rules' own is left alone.
pub fn world(w: &World, e: f32, rests: &mut Vec<Option<f32>>) -> World {
    let at = Arena::of(w.place).bell;
    let bell = glam::Vec2::new(at[0], at[2]);
    rests.clear();
    let mut out = World {
        tick: w.tick,
        players: w.players.iter().map(|s| samurai(s, e, w.place)).collect(),
        pieces: Vec::with_capacity(w.pieces.len()),
        offer: None,
        score: w.score,
        stalls: w.stalls,
        rescues: w.rescues,
        over: w.over,
        place: w.place,
        bell: w.bell,
        ways: Vec::new(),
        circles: Vec::new(),
        places: Vec::new(),
    };
    for p in &w.pieces {
        // The sound has to get there first; until then they stand and listen.
        let heard = delay(p.pos.distance(bell), hash(p.id));
        let (q, rest) = piece(p, e);
        rests.push(rest.map(|t| t.min((e - heard).max(0.0))));
        out.pieces.push(q);
    }
    out
}
