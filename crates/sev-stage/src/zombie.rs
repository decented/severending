//! Bodies: whole zombies, grounded uppers and legs that have somewhere to be. Every function here is a pure pose of the moment.

use crate::math::*;
use crate::newcomers::*;
use crate::pose::*;
use crate::rig::{ABOVE, J};
use glam::{Quat, Vec3};
use sev_sim::{AttackKind, Mind, Parts, Shape, ZombieKind};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Metres covered by one full gait cycle. The kind is that of the legs, if it has any.
pub fn stride(shape: Shape, kind: ZombieKind, speed: f32) -> f32 {
    use ZombieKind::*;
    match (shape, kind) {
        (Shape::Whole, Shuffler) => 1.05,
        (Shape::Whole, Rammer) => lerp(1.15, 2.5, span(2.0, 7.0, speed)),
        (Shape::Whole, Lobber) => lerp(1.35, 2.0, span(2.0, 6.0, speed)),
        (Shape::Whole, Stitcher) => 0.72,
        (Shape::Whole, Sprinter) => lerp(0.8, 2.3, span(2.4, 10.0, speed)),
        (Shape::Whole, Boxer) => 0.85,
        (Shape::Whole, Hugger) => 0.95,
        (Shape::Whole, Drummer) => 0.8,
        (Shape::Legs, Shuffler) => 1.15,
        (Shape::Legs, Rammer) => lerp(1.15, 2.1, span(2.5, 6.0, speed)),
        (Shape::Legs, Lobber) => lerp(1.35, 2.0, span(2.5, 6.0, speed)),
        (Shape::Legs, Stitcher) => lerp(0.8, 1.5, span(2.0, 6.0, speed)),
        (Shape::Legs, Sprinter) => lerp(1.05, 2.2, span(2.5, 8.0, speed)),
        (Shape::Legs, Boxer) => 1.0,
        (Shape::Upper, Sprinter) => 0.95,
        (Shape::Upper, Rammer | Lobber) => 0.95,
        (Shape::Upper, _) => 0.7,
        _ => 0.5,
    }
}

pub fn pose(c: &Ctx, p: &mut Pose) {
    if matches!(c.mind, Mind::Held { .. } | Mind::Thrown { .. }) {
        return held(c, p);
    }
    match c.shape {
        Shape::Whole => {
            whole(c, p);
            if let (Some(load), Mind::Roam | Mind::Recover { .. }) = (c.load, c.mind) {
                carry(c, p, load);
            }
        }
        Shape::Upper => upper(c, p),
        Shape::Legs => loose_legs(c, p),
        Shape::Leg => crate::leg::pose(c, p),
        _ => crate::bits::pose(c, p),
    }
}

pub fn foot(at: Vec3, pitch: f32, yaw: f32) -> Foot {
    Foot { at, pitch, yaw }
}

/// Feet for a walk in the direction of travel.
pub fn walking_feet(c: &Ctx, phase: [f32; 2], duty: [f32; 2], lift: [f32; 2], width: f32, toes_out: f32) -> [Foot; 2] {
    let moving = span(0.05, 0.6, c.speed);
    // Walking backwards is still walking: keep the feet pointing with the body.
    let turned = c.way.clamp(-0.9, 0.9) * moving;
    std::array::from_fn(|side| {
        let s = step(phase[side], duty[side], c.stride, lift[side]);
        let base = v3(out(side) * width, s.up * moving + c.climb, 0.0);
        foot(base + heading(c.way) * (s.along * moving), s.pitch * moving * c.way.cos().max(0.2), turned + out(side) * toes_out)
    })
}

pub fn stand(p: &mut Pose, c: &Ctx, drop: f32, sway: Vec3) {
    p.pos = v3(sway.x, c.rig.waist - drop + sway.y + c.climb, sway.z);
}

fn whole(c: &Ctx, p: &mut Pose) {
    match c.mind {
        Mind::Arrive { t } => arrive(c, p, t),
        Mind::Roam if c.dozing => doze(c, p),
        Mind::Roam if c.stir > 0.0 => startle(c, p),
        Mind::Roam if c.legs != c.kind => walk_in_halves(c, p),
        Mind::Roam => walk(c, p),
        Mind::Drum { t } => drum(c, p, t),
        Mind::Held { .. } | Mind::Away { .. } | Mind::Thrown { .. } => shuffle(c, p),
        Mind::Tumble { t, total } => stagger(c, p, t / total),
        Mind::Tripped { t, total } => fall_flat(c, p, t, total),
        Mind::WindUp { attack, t, total } => match attack {
            AttackKind::Dash => crouch(c, p, t / total),
            AttackKind::Jab => load_jab(c, p, t / total),
            AttackKind::Hug => load_hug(c, p, t / total),
            AttackKind::Thump => load_thump(c, p, t / total),
            AttackKind::Headbutt => load_butt(c, p, t / total),
            AttackKind::Ram => load_ram(c, p, t / total),
            AttackKind::Slam => load_slam(c, p, t / total),
            AttackKind::Throw => load_throw(c, p, t / total),
            _ if c.kind == ZombieKind::Lobber => load_pitch(c, p, t / total),
            _ => load_swat(c, p, t / total),
        },
        Mind::Strike { attack, t, total } => match attack {
            AttackKind::Dash => dash(c, p, t),
            AttackKind::Jab => jab(c, p, t / total),
            AttackKind::Hug => hug(c, p, t / total),
            AttackKind::Thump => thump(c, p, t / total),
            AttackKind::Headbutt => butt(c, p, t / total),
            AttackKind::Ram => ram(c, p, t),
            AttackKind::Slam => slam(c, p, t / total),
            AttackKind::Throw => let_go(c, p, t / total),
            _ => swat(c, p, t / total),
        },
        Mind::Recover { t, total } if c.last == Some(AttackKind::Headbutt) => butted(c, p, t, total),
        Mind::Recover { t, total } if c.last == Some(AttackKind::Ram) => winded(c, p, t, total),
        Mind::Recover { t, total } if c.last == Some(AttackKind::Slam) => slammed(c, p, t / total, walk),
        Mind::Recover { t, total } if c.last == Some(AttackKind::Throw) => thrown(c, p, t / total, walk),
        Mind::Recover { t, total } => match c.kind {
            ZombieKind::Sprinter => puffed(c, p, t / total),
            ZombieKind::Boxer => overreached(c, p, t / total),
            ZombieKind::Shuffler | ZombieKind::Rammer | ZombieKind::Lobber | ZombieKind::Stitcher => carried_round(c, p, t, total),
            ZombieKind::Hugger => hugged_air(c, p, t / total),
            ZombieKind::Drummer => march(c, p),
        },
    }
}

fn walk(c: &Ctx, p: &mut Pose) {
    match c.kind {
        ZombieKind::Shuffler => shuffle(c, p),
        ZombieKind::Hugger => waddle(c, p),
        ZombieKind::Drummer => march(c, p),
        ZombieKind::Sprinter => jog(c, p),
        ZombieKind::Boxer => bob(c, p),
        ZombieKind::Rammer => stomp(c, p),
        ZombieKind::Lobber => stroll(c, p),
        ZombieKind::Stitcher => sew_along(c, p),
    }
}

/// So much of what these hips do and its own would not do a torso goes along with.
const FOLLOWS: f32 = 0.5;

/// Hips and legs walk as their kind does, and the torso on them does what its own kind does, at their stride.
fn walk_in_halves(c: &Ctx, p: &mut Pose) {
    let mut below = Pose::default();
    walk(&Ctx { kind: c.legs, ..*c }, &mut below);
    walk(c, p);
    let sways = Quat::IDENTITY.slerp(below.get(J::Pelvis) * p.get(J::Pelvis).conjugate(), FOLLOWS);
    let (chest, head) = (p.get(J::Torso), p.get(J::Head));
    let turned = sways * chest;
    p.set(J::Torso, turned);
    // It goes on looking where it looks.
    p.set(J::Head, turned.conjugate() * chest * head);
    p.q[..ABOVE].copy_from_slice(&below.q[..ABOVE]);
    (p.pos, p.rot, p.scale, p.floor) = (below.pos, below.rot, below.scale, below.floor);
}

/// Nodded off on its feet in the steam: arms hanging, head down, swaying. If it drifts, it drags its feet; it never
/// steps on the spot.
fn doze(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let sway = c.s(1.2, 0.0);
    let feet = walking_feet(c, [w, w + 0.5], [0.68, 0.68], [0.035, 0.035], 0.17, 0.15);
    stand(p, c, 0.14, v3(0.055 * sway, 0.0, 0.02 * c.s(0.8, 1.0)));
    p.set(J::Pelvis, rz(-0.05 * sway));
    legs(c.rig, p, feet, 0.3);
    p.set(J::Torso, rz(-0.07 * sway) * rx(0.60));
    p.set(J::Head, rx(0.75) * rz(0.14 * c.s(1.2, -0.9)));
    for side in [LEFT, RIGHT] {
        let s = out(side);
        arm(p, side, 0.28 + 0.06 * c.s(1.2, s), 0.04, 0.0, 0.08);
        hand(p, side, 0.25, 0.5);
    }
    face(p, c, 0.45, [0.85, 0.85]);
    p.stiff = 0.6;
}

/// Wakes: up on its toes with its arms flung out, eyes wide.
fn startle(c: &Ctx, p: &mut Pose) {
    let k = 1.0 - ramp(0.55, 1.0, c.stir);
    let hop = arch(span(0.0, 0.6, c.stir));
    stand(p, c, 0.05, v3(0.0, 0.20 * hop, -0.08 * k));
    // The rules may have it on the move already.
    let mut feet = walking_feet(c, [c.walk, c.walk + 0.5], [0.56, 0.56], [0.10, 0.10], 0.22, 0.3);
    for f in &mut feet {
        f.at.y += 0.14 * hop;
        f.pitch += 0.5 * hop;
    }
    legs(c.rig, p, feet, 0.4);
    p.set(J::Torso, rx(-0.28 * k));
    p.set(J::Head, rx(-0.35 * k));
    for side in [LEFT, RIGHT] {
        arm(p, side, 0.4 + 2.0 * k, 0.3 + 0.8 * k, 0.0, 0.5);
        hand(p, side, -0.4 * k, 0.0);
    }
    face(p, c, 0.9 * k, [-0.35, -0.35]);
    p.stiff = 3.5;
}

/// The enormous shoe has to be fetched along behind; the rest lurches after it.
fn shuffle(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    // It lives on one leg: over quickly on to the good one, and a long slow heave back.
    let a = w * TAU + 0.45 * (w * TAU + 0.6).sin();
    let go = span(0.1, 1.2, c.speed);
    // Left steps smartly, right drags its sole.
    let mut feet = walking_feet(c, [w, w + 0.45], [0.66, 0.52], [0.13, 0.015], 0.17, 0.12);
    feet[RIGHT].yaw -= 0.3 * go;
    feet[RIGHT].pitch = feet[RIGHT].pitch.clamp(-0.05, 0.22);
    let lurch = (a - 0.9).sin();
    let heavy = (-(a - 0.5).sin()).max(0.0);
    stand(p, c, 0.075 + 0.035 * go * (a * 2.0).cos().max(-0.4) + 0.045 * go * heavy, v3(0.085 * go * a.cos(), 0.0, 0.075 * go * lurch));
    p.set(J::Pelvis, ry(-0.18 * go * a.cos()) * rz(0.14 * go * (a - 0.4).sin()));
    legs(c.rig, p, feet, 0.25);
    let idle = c.s(1.3, 0.0);
    let twist = 0.22 * go * (a - 0.5).cos() + 0.05 * idle;
    p.set(J::Torso, ry(twist) * rz(-0.10 - 0.25 * go * (a - 0.8).sin()) * rx(0.22 + 0.16 * go * lurch + 0.03 * idle));
    // Lagging head on a loose neck: the springs do the rest.
    track(p, c, rz(0.30 * go * (a - 1.9).sin() - 0.14) * rx(0.12 * go * (a * 2.0 - 1.2).sin()), 0.75);
    let near = 1.0 - span(2.0, 7.0, c.range);
    for side in [LEFT, RIGHT] {
        let s = out(side);
        let flap = (a + s * 1.1).sin();
        let uneven = if side == LEFT { 0.12 } else { -0.18 };
        arm(
            p,
            side,
            lerp(0.75, 1.42, near) + 0.16 * flap * go + 0.08 * c.s(1.9, s) + uneven,
            0.12,
            0.06 + 0.1 * flap,
            0.32 + 0.12 * c.s(1.4, 2.0 * s),
        );
        hand(p, side, 0.75 + 0.3 * flap, 0.15 + 0.15 * c.s(3.1, s));
    }
    face(p, c, 0.30 + 0.28 * lurch.max(0.0) + 0.1 * c.s(2.3, 0.0), [0.10, 0.28]);
}

/// Jogs as if warming up for something: knees high, elbows out, chest first.
/// How much of a sprinter's jog goes nowhere.
pub fn on_the_spot(speed: f32) -> f32 {
    1.0 - span(0.4, 1.6, speed)
}

fn jog(c: &Ctx, p: &mut Pose) {
    let slow = on_the_spot(c.speed);
    let w = c.walk;
    let a = w * TAU;
    let mut feet = walking_feet(c, [w, w + 0.5], [0.42, 0.42], [0.20, 0.20], 0.13, 0.05);
    for (side, f) in feet.iter_mut().enumerate() {
        let up = (a + side as f32 * PI + PI * 0.62).sin().max(0.0) * slow;
        f.at.y += up * 0.18;
        f.pitch = f.pitch.max(up * 0.5);
    }
    let bounce = (a * 2.0 - 0.6).cos();
    stand(p, c, 0.055 + 0.04 * bounce, v3(0.02 * a.cos(), 0.0, 0.0));
    p.set(J::Pelvis, ry(-0.22 * a.cos()) * rz(0.07 * a.sin()) * rx(-0.05));
    legs(c.rig, p, feet, 0.15);
    p.set(J::Torso, ry(0.30 * a.cos()) * rz(-0.06 * a.sin()) * rx(0.06 + 0.04 * bounce));
    track(p, c, rz(0.10 * (a - 1.0).sin()) * rx(0.10 * (a * 2.0 - 1.4).cos()), 0.8);
    for side in [LEFT, RIGHT] {
        let pump = (a + side as f32 * PI + PI).cos();
        // Elbows out like a pair of jug handles.
        arm(p, side, 0.25 + 0.75 * pump, 0.75, 0.15, 1.75 + 0.2 * pump);
        hand(p, side, 0.1, 0.9);
    }
    face(p, c, 0.25 + 0.2 * bounce.max(0.0), [-0.1, -0.1]);
}

/// Guard up, bobbing and weaving, with a little shuffle of the feet and a tap of the gloves now and then.
fn bob(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let a = w * TAU;
    let beat = c.clock * 6.6 + c.seed * 8.0;
    let hop = beat.sin().abs();
    let mut feet = walking_feet(c, [w, w + 0.5], [0.56, 0.56], [0.10, 0.10], 0.17, 0.25);
    for (side, f) in feet.iter_mut().enumerate() {
        // Side-on stance: left foot leads.
        f.at.z += 0.10 * out(side);
        f.at.y += 0.11 * hop;
    }
    let weave = (beat * 0.5).sin();
    stand(p, c, 0.15 - 0.17 * hop, v3(0.07 * weave, 0.0, 0.02));
    p.set(J::Pelvis, ry(-0.30 + 0.08 * a.cos()) * rz(-0.05 * weave));
    legs(c.rig, p, feet, 0.45);
    p.set(J::Torso, ry(-0.34 + 0.12 * weave) * rz(-0.20 * weave) * rx(0.24 + 0.06 * hop));
    track(p, c, rz(0.18 * weave) * rx(0.10), 0.95);
    let tap = arch(span(0.0, 0.3, (c.clock + c.seed * 5.0).rem_euclid(2.3)));
    guard(c, p, 0.10 * (beat - 0.7).sin(), tap);
    face(p, c, 0.12 + 0.12 * hop, [0.35, 0.35]);
}

/// Both gloves in front of the chin; `tap` knocks them together.
fn guard(c: &Ctx, p: &mut Pose, jiggle: f32, tap: f32) {
    let chest = p.rot * p.get(J::Torso);
    for side in [LEFT, RIGHT] {
        let s = out(side);
        let lead = if side == LEFT { 0.08 } else { 0.0 };
        // Gloves together before the face, elbows down by the ribs: a narrow, closed shape.
        let at = v3(s * lerp(0.15, 0.10, tap), 0.42 + 0.6 * s * jiggle + 0.05 * tap, 0.30 + lead + 0.05 * tap);
        reach(c.rig, p, side, p.pos + chest * at, chest * v3(s * 0.12, -1.0, 0.1));
        lay_hand(p, side, chest * v3(-s * 0.15, 0.95, 0.25), chest * v3(-s, 0.0, -0.3));
    }
}

/// Lost an arm or was clouted, but still on its feet: windmills round on one leg.
fn stagger(c: &Ctx, p: &mut Pose, u: f32) {
    let k = 1.0 - ramp(0.55, 1.0, u);
    let a = u * 13.0 + c.seed * 5.0;
    let lost = if c.parts.has(Parts::ARM_L) { -1.0 } else { 1.0 };
    let hop = (u * PI * 3.0).sin().abs();
    stand(p, c, 0.10 - 0.05 * hop, v3(0.10 * a.sin() * k, 0.0, 0.0));
    p.set(J::Pelvis, rz(0.22 * k * a.cos()) * rx(-0.15 * k));
    let feet = [LEFT, RIGHT].map(|side| {
        let s = out(side);
        let b = a * 0.75 + side as f32 * PI;
        let up = b.sin().max(0.0) * 0.30 * k;
        foot(v3(s * (0.17 + 0.10 * k), up, 0.18 * b.cos() * k), up * 1.2, s * 0.4 * k)
    });
    legs(c.rig, p, feet, 0.4);
    p.set(J::Torso, ry(lost * 0.5 * k) * rz(0.35 * k * (a * 0.8).sin()) * rx(0.15 - 0.28 * k));
    // Looks to see where the arm went.
    p.set(J::Head, ry(lost * 0.9 * k) * rx(0.3 * k) * rz(-0.2 * lost * k));
    for side in [LEFT, RIGHT] {
        arm(p, side, 1.2 * k + 0.6 * (a + side as f32 * 2.0).sin() * k + 0.3, 1.1 * k, 0.0, 0.5);
        hand(p, side, 0.5, 0.0);
    }
    p.stiff = lerp(1.0, 0.45, k);
    face(p, c, 0.35 * k, [0.45, 0.62]);
}

/// Goes over its own feet, lies there thinking about it, gets up.
fn fall_flat(c: &Ctx, p: &mut Pose, t: f32, total: f32) {
    let down = smooth(span(0.0, 0.32, t)).powf(1.4);
    let up = ramp(total - 0.48, total, t);
    let lie = (down * (1.0 - up)).clamp(0.0, 1.0);
    let skid = arch(span(0.30, 0.50, t));
    p.rot = rx(1.50 * lie);
    p.pos = v3(0.0, lerp(c.rig.waist - 0.05, 0.2, lie), 0.35 * lie);
    let kick = (t * 16.0).sin() * lie * (1.0 - up) * 0.35;
    p.set(J::Pelvis, rx(0.25 * arch(up)));
    for (side, thigh, shin, ankle) in [(LEFT, J::ThighL, J::ShinL, J::FootL), (RIGHT, J::ThighR, J::ShinR, J::FootR)] {
        let s = out(side);
        let k = kick * s;
        p.set(thigh, rx(-0.9 * arch(up) - k * 0.3) * rz(s * 0.12 * lie));
        p.set(shin, rx(0.4 * lie + 0.5 * k.max(0.0) + 1.4 * arch(up) + 0.8 * skid));
        p.set(ankle, rx(0.7 * lie));
    }
    p.set(J::Torso, rx(-0.15 * lie - 0.35 * arch(up)));
    p.set(J::Head, rx(-0.55 * lie - 0.2 * skid) * ry(0.3 * lie * c.s(3.0, 0.0)));
    for side in [LEFT, RIGHT] {
        // Arms fly up on the way down, then push.
        let raise = lerp(0.4, 2.7, span(0.0, 0.25, t)) - 1.5 * arch(up) - 1.4 * ramp(0.9, 1.0, up);
        arm(p, side, raise, 0.35, 0.1, 0.35 + 1.0 * arch(up));
        hand(p, side, 0.2, 0.0);
    }
    p.stiff = 0.7;
    p.floor = (lie > 0.02).then_some(0.03 * skid);
    face(p, c, 0.5 * (1.0 - up), [0.5, 0.5]);
}

/// Hauls itself up over the threshold of its gate: hands, eyes, one leg, then the lot.
fn arrive(c: &Ctx, p: &mut Pose, t: f32) {
    let u = t / sev_sim::tune::ARRIVE_TIME;
    let peep = ramp(0.0, 0.22, u);
    let haul = ramp(0.38, 0.72, u);
    let done = ramp(0.74, 1.0, u);
    let wait = arch(span(0.22, 0.42, u));
    p.pos = v3(0.0, c.rig.waist - 0.06 * done + lerp(-1.75, -0.95, peep) + 0.95 * haul - 0.05 * wait, lerp(-0.75, 0.0, haul));
    p.set(J::Torso, rx(lerp(0.15, 0.75, haul) * (1.0 - done) + 0.18 * done));
    p.set(J::Pelvis, rx(0.5 * haul * (1.0 - done)));
    // One knee up over the sill, then the other.
    let waist = p.pos;
    let feet = [LEFT, RIGHT].map(|side| {
        let lag = side as f32 * 0.16;
        let over = ramp(0.40 + lag, 0.66 + lag, u);
        let up = arch(span(0.40 + lag, 0.72 + lag, u)) * 0.30;
        let dangling = waist + v3(out(side) * 0.15, 0.05 - c.rig.waist, -0.1);
        foot(dangling.lerp(v3(out(side) * 0.17, up, 0.0), over), 0.7 * (1.0 - over), out(side) * 0.15)
    });
    legs(c.rig, p, feet, 0.4);
    let shake = (c.clock * 30.0).sin() * 0.12 * arch(span(0.8, 1.0, u));
    p.set(J::Head, ry(0.7 * wait * (c.clock * 5.0).sin() + shake) * rx(-0.35 * (1.0 - done)));
    let hold = 1.0 - ramp(0.6, 0.85, u);
    for side in [LEFT, RIGHT] {
        let s = out(side);
        let [upper, fore, ..] = arm_joints(side);
        // Hands stay hooked on the sill until the weight is over it.
        reach(c.rig, p, side, v3(s * 0.32, 0.07, lerp(-0.42, -0.10, haul)), v3(s * 0.8, 0.6, -0.5));
        let hooked = [p.get(upper), p.get(fore)];
        arm(p, side, 0.9, 0.2, 0.1, 0.5);
        for (j, q) in [upper, fore].into_iter().zip(hooked) {
            p.set(j, p.get(j).slerp(q, hold));
        }
        hand(p, side, 0.9 * hold + 0.5, 0.5 * hold);
    }
    p.stiff = 1.6;
    face(p, c, 0.2 + 0.4 * haul * (1.0 - done), [0.1, 0.2]);
}

/// Draws one arm right back and up like a tennis serve, the other pointing at the victim.
fn load_swat(c: &Ctx, p: &mut Pose, u: f32) {
    let back = ramp(0.0, 0.38, u);
    let hold = ramp(0.45, 0.85, u);
    let go = ramp(0.86, 1.0, u);
    // Goes on leaning long after anybody else would have hit something, front foot off the floor.
    let deep = ramp(0.22, 0.80, u) * (1.0 - go);
    let hit = c.fighting_side();
    let s = out(hit);
    let shiver = (c.clock * 55.0).sin() * 0.03 * hold * (1.0 - go);
    stand(p, c, 0.07 + 0.09 * back - 0.03 * go, v3(s * (0.03 + 0.05 * deep), 0.0, -0.10 * back - 0.08 * deep + 0.14 * go));
    p.set(J::Pelvis, ry(s * 0.25 * back) * rx(-0.12 * back - 0.12 * deep) * rz(s * 0.10 * deep));
    let feet = [LEFT, RIGHT].map(|side| {
        if side == hit {
            foot(v3(out(side) * 0.20, 0.0, -0.16 * back), 0.0, out(side) * 0.22)
        } else {
            foot(v3(out(side) * 0.20, 0.13 * deep, 0.22 * back + 0.05 * deep), -0.45 * deep, out(side) * 0.22)
        }
    });
    legs(c.rig, p, feet, 0.3);
    // Turning towards the striking hand takes that shoulder back.
    p.set(
        J::Torso,
        ry(s * (0.95 * back + shiver) - s * 0.35 * go)
            * rz(s * (0.20 * back + 0.12 * deep))
            * rx(0.10 - 0.50 * back - 0.24 * deep + 0.37 * go),
    );
    track(p, c, rz(-s * 0.15 * back) * rx(-0.1 * back), 1.0);
    // Straight out to the side and as far back as it goes: any higher and it would hide behind that head.
    arm(p, hit, 0.30, 1.72 * back + 0.18 * hold, 0.10 * back, 0.30 - 0.15 * back);
    hand(p, hit, 0.55 * back - 0.9 * go, 0.0);
    arm(p, 1 - hit, 1.50, 0.15, 0.0, 0.05);
    hand(p, 1 - hit, 0.3, 0.8 * back);
    p.stiff = 2.2;
    face(p, c, 0.25 + 0.75 * back, [-0.2, -0.05]);
}

/// On your marks, get set.
fn crouch(c: &Ctx, p: &mut Pose, u: f32) {
    let marks = ramp(0.0, 0.32, u);
    let set = ramp(0.48, 0.66, u);
    let go = ease_in(span(0.88, 1.0, u));
    let shiver = (c.clock * 60.0).sin() * 0.012 * set * (1.0 - go);
    let hips = lerp(lerp(c.rig.waist - 0.05, 0.42, marks), 0.70, set);
    p.pos = v3(shiver, hips, -0.18 * marks + 0.12 * go);
    p.set(J::Pelvis, rx(0.55 * marks + 0.35 * set));
    let feet = [foot(v3(0.13, 0.0, 0.14 * marks), 0.55 * marks, 0.0), foot(v3(-0.13, 0.0, -0.52 * marks), 0.95 * marks, 0.0)];
    legs(c.rig, p, feet, 0.15);
    // Bottom up, nose down.
    p.set(J::Torso, rx(lerp(0.15, 0.95, marks) + 0.42 * set - 0.5 * go));
    p.set(J::Head, rx(-0.55 * marks - 0.55 * set + 0.3 * go) * rz(shiver * 6.0));
    for side in [LEFT, RIGHT] {
        let s = out(side);
        let [upper, fore, ..] = arm_joints(side);
        reach(c.rig, p, side, v3(s * 0.4, 0.7, 0.1).lerp(v3(s * 0.27, 0.13, 0.42), marks), v3(s * 0.8, 0.2, -0.6));
        lay_hand(p, side, v3(s * 0.3, -0.55, 0.8), v3(0.0, -1.0, -0.4));
        // One arm goes up and one back as it leaves the blocks.
        p.set(upper, p.get(upper).slerp(rz(s * 0.5) * rx(1.2 * s), go));
        p.set(fore, p.get(fore).slerp(rx(-0.4), go));
    }
    p.stiff = 2.4;
    face(p, c, 0.15 + 0.5 * set, [-0.25, -0.25]);
}

/// Two bounces, two taps of the gloves, then the right goes all the way back.
fn load_jab(c: &Ctx, p: &mut Pose, u: f32) {
    let bouncing = 1.0 - ramp(0.60, 0.70, u);
    let beat = (span(0.0, 0.62, u) * 2.0).fract();
    let hop = arch(beat) * bouncing;
    let land = (1.0 - span(0.0, 0.35, beat)) * bouncing * span(0.0, 0.1, u);
    let load = ramp(0.62, 0.84, u);
    let hit = c.fighting_side();
    let s = out(hit);
    stand(p, c, 0.13 + 0.07 * land + 0.12 * load - 0.24 * hop, v3(0.0, 0.0, -0.12 * load));
    p.set(J::Pelvis, ry(-0.25 + s * 0.35 * load));
    let feet = [LEFT, RIGHT].map(|side| {
        let z = if side == hit { -0.16 - 0.14 * load } else { 0.13 + 0.06 * load };
        foot(v3(out(side) * 0.21, 0.21 * hop, z), 0.5 * hop, out(side) * 0.3)
    });
    legs(c.rig, p, feet, 0.5);
    p.set(J::Torso, ry(s * 1.05 * load - 0.15 * (1.0 - load)) * rz(s * 0.10 * load) * rx(0.22 + 0.10 * land - 0.18 * load));
    track(p, c, rx(0.12 + 0.15 * land), 1.0);
    let tap = (1.0 - span(0.10, 0.34, (beat - 0.5).abs())) * bouncing;
    guard(c, p, 0.0, tap);
    let [upper, fore, palm, _] = arm_joints(hit);
    let from = [upper, fore, palm].map(|j| p.get(j));
    // Glove cocked right behind the ear.
    arm(p, hit, 0.35, 1.25, 1.0, 1.9);
    p.set(palm, Quat::IDENTITY);
    for (j, q) in [upper, fore, palm].into_iter().zip(from) {
        p.set(j, q.slerp(p.get(j), load));
    }
    p.scale = squash(1.0 - 0.10 * land + 0.05 * hop);
    p.stiff = 2.4;
    face(p, c, 0.10 + 0.35 * load, [0.1, 0.1]);
}

fn swat(c: &Ctx, p: &mut Pose, u: f32) {
    let hit = c.fighting_side();
    let s = out(hit);
    let k = ease_out(u);
    stand(p, c, 0.13, v3(-s * 0.03 * k, 0.0, 0.10 + 0.08 * k));
    p.set(J::Pelvis, ry(s * lerp(0.25, -0.30, k)));
    let feet = [LEFT, RIGHT].map(|side| {
        let back = side == hit;
        foot(v3(out(side) * 0.20, 0.0, if back { -0.18 } else { 0.26 }), if back { 0.5 * k } else { 0.0 }, out(side) * 0.2)
    });
    legs(c.rig, p, feet, 0.3);
    // The arm comes round flat at head height, body and all.
    p.set(J::Torso, ry(s * lerp(0.6, -0.95, k)) * rx(lerp(0.0, 0.32, k)) * rz(-s * 0.12 * k));
    track(p, c, rx(0.1), 0.8);
    arm(p, hit, 1.62, 0.0, lerp(1.0, -0.5, k), 0.12);
    hand(p, hit, 0.1, 0.0);
    arm(p, 1 - hit, 0.2, 0.7, 0.5, 0.8);
    p.stiff = 4.0;
    face(p, c, 0.9, [-0.1, -0.1]);
}

fn jab(c: &Ctx, p: &mut Pose, u: f32) {
    let hit = c.fighting_side();
    let s = out(hit);
    let k = ease_out(u * 1.8);
    stand(p, c, 0.20, v3(0.0, 0.0, 0.22 * k));
    p.set(J::Pelvis, ry(s * lerp(0.1, -0.45, k)));
    let feet = [LEFT, RIGHT].map(|side| {
        let back = side == hit;
        foot(v3(out(side) * 0.18, 0.0, if back { -0.36 * k } else { 0.42 * k }), if back { 0.7 * k } else { 0.0 }, out(side) * 0.2)
    });
    legs(c.rig, p, feet, 0.3);
    p.set(J::Torso, ry(s * lerp(0.9, -0.85, k)) * rx(lerp(0.05, 0.38, k)));
    track(p, c, rx(0.05), 0.9);
    let chest = p.rot * p.get(J::Torso);
    let from = p.pos + chest * c.rig.at(arm_joints(hit)[0]);
    reach(c.rig, p, hit, from + v3(-s * 0.04, 0.02, 1.0) * lerp(0.15, 0.6, k), v3(s, -0.4, 0.0));
    lay_hand(p, hit, v3(0.0, 0.05, 1.0), v3(0.0, -1.0, 0.0));
    reach(c.rig, p, 1 - hit, p.pos + chest * v3(-s * 0.18, 0.28, 0.30), chest * v3(-s, -0.8, 0.0));
    lay_hand(p, 1 - hit, chest * v3(0.0, 0.9, 0.4), chest * v3(s, 0.0, 0.0));
    p.scale = v3(0.96, 0.96, 1.0 + 0.10 * arch(u));
    p.stiff = 5.0;
    face(p, c, 0.55, [0.0, 0.0]);
}

/// Flat out: all lean, legs a blur, arms with ideas of their own.
fn dash(c: &Ctx, p: &mut Pose, t: f32) {
    let a = c.walk * TAU;
    let start = ease_out(t / 0.18);
    let feet = [LEFT, RIGHT].map(|side| {
        let s = step(c.walk + side as f32 * 0.5, 0.26, c.stride, 0.34);
        // Out of the blocks with short steps.
        let k = lerp(0.35, 1.0, start);
        foot(v3(out(side) * 0.10, s.up * k, (s.along - 0.08) * k), s.pitch * 1.3 * k, 0.0)
    });
    let bounce = (a * 2.0 - 0.9).cos();
    stand(p, c, 0.10 + 0.04 * bounce, v3(0.0, 0.0, 0.06));
    p.set(J::Pelvis, ry(-0.25 * a.cos()) * rx(0.25 * start));
    legs(c.rig, p, feet, 0.1);
    p.set(J::Torso, ry(0.22 * a.cos()) * rx(0.62 * start + 0.05 * bounce) * rz(0.08 * a.sin()));
    p.set(J::Head, rx(-0.60 * start + 0.12 * bounce) * rz(0.22 * (a * 0.5 + 0.4).sin()));
    for side in [LEFT, RIGHT] {
        let b = c.clock * 24.0 + side as f32 * 2.3;
        // Streaming up and back, flapping like washing.
        arm(p, side, 2.75 + 0.55 * b.sin(), 0.55 + 0.3 * (b * 0.7).cos(), 0.2, 0.45 + 0.35 * (b + 1.0).sin());
        hand(p, side, 0.7 * (b * 1.1).sin(), 0.0);
    }
    p.stiff = 1.8;
    face(p, c, 0.75 + 0.25 * bounce, [-0.3, -0.3]);
}

/// The boxer put too much into it: hops back into the guard.
fn overreached(c: &Ctx, p: &mut Pose, u: f32) {
    let k = 1.0 - ramp(0.1, 0.8, u);
    let hit = c.fighting_side();
    let s = out(hit);
    stand(p, c, 0.13 + 0.09 * k, v3(0.0, 0.0, 0.16 * k));
    p.set(J::Pelvis, ry(-s * 0.35 * k - 0.25 * (1.0 - k)));
    let feet = [LEFT, RIGHT].map(|side| {
        let back = side == hit;
        let z = if back { lerp(-0.10, -0.34, k) } else { lerp(0.10, 0.40, k) };
        foot(v3(out(side) * 0.19, 0.07 * arch(span(0.2, 0.7, u)), z), if back { 0.6 * k } else { 0.0 }, out(side) * 0.25)
    });
    legs(c.rig, p, feet, 0.4);
    p.set(J::Torso, ry(-s * 0.75 * k - 0.3 * (1.0 - k)) * rx(0.24 + 0.22 * k));
    track(p, c, rx(0.25 * k), 0.8);
    guard(c, p, 0.0, 0.0);
    let [upper, fore, palm, _] = arm_joints(hit);
    let from = [upper, fore, palm].map(|j| p.get(j));
    arm(p, hit, 1.3, 0.1, -0.3, 0.2);
    p.set(palm, Quat::IDENTITY);
    for (j, q) in [upper, fore, palm].into_iter().zip(from) {
        p.set(j, q.slerp(p.get(j), k));
    }
    face(p, c, 0.2 + 0.4 * k, [0.3, 0.3]);
}

/// The shuffler follows its own arm round and nearly goes with it.
pub fn carried_round(c: &Ctx, p: &mut Pose, t: f32, total: f32) {
    let k = 1.0 - ramp(0.25, 1.0, t / total);
    let hit = c.fighting_side();
    let s = out(hit);
    let wob = (t * 11.0).sin() * k;
    stand(p, c, 0.08 + 0.07 * k, v3(0.05 * wob, 0.0, 0.08 * k));
    p.set(J::Pelvis, ry(-s * 0.35 * k) * rz(0.08 * wob));
    let feet = [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.20, 0.0, if side == hit { -0.2 } else { 0.2 } * k), 0.0, out(side) * 0.2));
    legs(c.rig, p, feet, 0.3);
    p.set(J::Torso, ry(-s * k) * rx(0.18 + 0.30 * k) * rz(-s * 0.2 * k + 0.1 * wob));
    track(p, c, rz(0.2 * wob) * rx(0.2 * k), 0.6);
    for side in [LEFT, RIGHT] {
        if side == hit {
            arm(p, side, lerp(0.9, 0.7, k), 0.15 + 0.4 * k, -0.7 * k, 0.35);
        } else {
            arm(p, side, 0.9 - 0.9 * k, 0.15 + 0.4 * k, 0.3 * k, 0.35);
        }
        hand(p, side, 0.8, 0.1);
    }
    p.stiff = 0.7;
    face(p, c, 0.45, [0.3, 0.5]);
}

// With nothing left to swing: the head, on its own two feet.

/// How far it bends for that: right back in the wind-up, and down behind its own forehead.
const BUTT_BACK: f32 = -0.78;
const BUTT_DOWN: f32 = 1.12;
/// Where its waist is then. The hips go forward as the head goes back, and back as it comes down: what gets there first is the forehead,
/// and not much further ahead than the body that the rules have run into somebody.
const BUTT_HIPS: [f32; 2] = [0.17, -0.30];

/// Whatever arms there are go the other way.
fn trailing_arms(p: &mut Pose, raise: f32, spread: f32) {
    for side in [LEFT, RIGHT] {
        arm(p, side, raise, spread, 0.0, 0.25);
        hand(p, side, 0.3, 0.2);
    }
}

/// Both feet planted, belly out, and back goes the head until it looks at the sky.
fn load_butt(c: &Ctx, p: &mut Pose, u: f32) {
    let back = ramp(0.0, 0.50, u);
    let go = ease_in(span(0.88, 1.0, u));
    // Nearly goes over.
    let teeter = (c.clock * 24.0).sin() * 0.045 * ramp(0.35, 0.7, u) * (1.0 - go);
    stand(p, c, 0.08 + 0.08 * back, v3(teeter * 0.5, 0.0, BUTT_HIPS[0] * back * (1.0 - go)));
    p.set(J::Pelvis, rx(-0.30 * back + 0.35 * go));
    legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.24, 0.0, 0.0), 0.0, out(side) * 0.30)), 0.6);
    p.set(J::Torso, rx(lerp(0.15, BUTT_BACK, back) + 0.55 * go) * rz(teeter));
    p.set(J::Head, rx(-0.42 * back + 0.35 * go) * rz(teeter * 2.0));
    trailing_arms(p, lerp(0.5, -0.4, back), 0.35 + 0.25 * back);
    p.stiff = 2.2;
    face(p, c, 0.20 + 0.45 * back, [-0.2, -0.2]);
}

/// Down it comes, crown first, with everything behind it.
fn butt(c: &Ctx, p: &mut Pose, u: f32) {
    let k = ease_out(u * 1.6);
    stand(p, c, 0.14 + 0.04 * k, v3(0.0, 0.0, BUTT_HIPS[1] * k));
    p.set(J::Pelvis, rx(lerp(0.05, 0.40, k)));
    // One foot under it and one still where it pushed off.
    let feet = [foot(v3(0.19, 0.0, 0.16 * k), 0.0, 0.15), foot(v3(-0.19, 0.0, -0.52 * k), 0.65 * k, -0.15)];
    legs(c.rig, p, feet, 0.4);
    p.set(J::Torso, rx(lerp(-0.23, BUTT_DOWN, k)));
    p.set(J::Head, rx(lerp(-0.25, 0.30, k)));
    trailing_arms(p, -0.8, 0.45);
    p.scale = v3(1.0, 1.0, 1.0 + 0.08 * arch(u));
    p.stiff = 4.5;
    face(p, c, 0.7, [0.9, 0.9]);
}

/// It hurt it as well: comes up slowly, shaking what it did it with.
fn butted(c: &Ctx, p: &mut Pose, t: f32, total: f32) {
    let k = 1.0 - ramp(0.20, 0.95, t / total);
    let wob = (t * 13.0).sin() * k;
    stand(p, c, 0.08 + 0.10 * k, v3(0.05 * wob, 0.0, BUTT_HIPS[1] * k));
    p.set(J::Pelvis, rx(0.40 * k) * rz(0.06 * wob));
    let feet = [foot(v3(0.20, 0.0, 0.16 * k), 0.0, 0.2), foot(v3(-0.20, 0.0, -0.52 * k), 0.65 * k, -0.2)];
    legs(c.rig, p, feet, 0.4);
    p.set(J::Torso, rx(0.18 + (BUTT_DOWN - 0.18) * k) * rz(0.10 * wob));
    p.set(J::Head, rz(0.38 * wob) * rx(0.30 * k));
    trailing_arms(p, lerp(0.8, -0.3, k), 0.3);
    p.stiff = 0.9;
    face(p, c, 0.35, [0.75 * k + 0.1, 0.55 * k + 0.2]);
}

/// `k` of the way to holding on to its own knees. Legs and torso must be posed first.
pub fn hands_on_knees(c: &Ctx, p: &mut Pose, k: f32) {
    for (side, thigh) in [(LEFT, J::ThighL), (RIGHT, J::ThighR)] {
        let s = out(side);
        let hips = p.get(J::Pelvis);
        let knee = p.pos + hips * (c.rig.at(thigh) + p.get(thigh) * c.rig.leg[side].a);
        reach(c.rig, p, side, knee + v3(s * 0.05, 0.12, 0.02), v3(s, 0.3, -0.2));
        lay_hand(p, side, v3(-s * 0.3, -0.6, 0.6), v3(-s * 0.2, -1.0, 0.0));
        let [upper, fore, palm, _] = arm_joints(side);
        for j in [upper, fore, palm] {
            p.set(j, Quat::IDENTITY.slerp(p.get(j), k));
        }
    }
}

/// Hands on knees, blowing like a kettle.
fn puffed(c: &Ctx, p: &mut Pose, u: f32) {
    let k = ramp(0.0, 0.18, u) * (1.0 - ramp(0.82, 1.0, u));
    let puff = (c.clock * 13.0).sin();
    stand(p, c, 0.07 + 0.16 * k, v3(0.0, 0.0, -0.16 * k));
    p.set(J::Pelvis, rx(0.40 * k));
    legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.21, 0.0, 0.02), 0.0, out(side) * 0.35)), 0.6);
    p.set(J::Torso, rx(0.10 + (0.78 + 0.13 * puff) * k));
    p.set(J::Head, rx(-0.45 * k + 0.12 * puff * k) * rz(0.12 * c.s(2.0, 0.0)));
    hands_on_knees(c, p, k);
    p.scale = squash(1.0 + 0.035 * puff * k);
    p.stiff = 1.4;
    face(p, c, 0.65 + 0.35 * puff, [0.55, 0.55]);
}

// The hugger.

/// Arms wide and ready for anybody: `open` 0 is the walking hold, 1 as far as they go.
fn open_arms(c: &Ctx, p: &mut Pose, open: f32, sway: f32) {
    for side in [LEFT, RIGHT] {
        let s = out(side);
        let breathe = 0.07 * c.s(1.7, s * 1.3);
        arm(p, side, lerp(1.95, 2.15, open) + breathe + s * sway, lerp(0.85, 1.05, open), -0.1 * open, lerp(0.30, 0.15, open));
        hand(p, side, -0.55, -0.45);
    }
}

/// Both arms round something in front of the chest.
fn clasp(c: &Ctx, p: &mut Pose) {
    let chest = p.rot * p.get(J::Torso);
    for side in [LEFT, RIGHT] {
        let s = out(side);
        reach(c.rig, p, side, p.pos + chest * v3(s * 0.30, 0.10, 0.50), chest * v3(s, -0.2, -0.3));
        lay_hand(p, side, chest * v3(-s * 0.75, 0.1, 0.65), chest * v3(-s, 0.0, -0.4));
    }
}

/// Rolls from foot to foot, broad and unhurried, never putting its arms down.
fn waddle(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let a = w * TAU;
    let go = span(0.1, 1.2, c.speed);
    let feet = walking_feet(c, [w, w + 0.5], [0.60, 0.60], [0.10, 0.10], 0.23, 0.38);
    let roll = a.sin() * go;
    let idle = c.s(1.1, 0.0);
    stand(p, c, 0.07 + 0.045 * go * (a * 2.0).cos(), v3(0.13 * roll + 0.025 * idle * (1.0 - go), 0.0, 0.05));
    p.set(J::Pelvis, rz(-0.14 * roll) * ry(-0.14 * a.cos() * go));
    legs(c.rig, p, feet, 0.5);
    // Leaning back on its heels, rolling from side to side.
    p.set(J::Torso, rz(0.24 * roll + 0.03 * idle) * ry(0.12 * a.cos() * go) * rx(-0.30));
    track(p, c, rz(0.16 * c.s(0.9, 1.0) - 0.08 * roll), 0.7);
    if c.carrying {
        clasp(c, p);
        face(p, c, 0.45, [0.55, 0.55]);
    } else {
        open_arms(c, p, 1.0 - span(2.0, 6.0, c.range), 0.14 * roll);
        face(p, c, 0.30 + 0.12 * idle.max(0.0), [0.18, 0.18]);
    }
}

/// Opens up as wide as a gate and leans back on its heels, beaming.
fn load_hug(c: &Ctx, p: &mut Pose, u: f32) {
    let open = ramp(0.0, 0.45, u);
    let go = ramp(0.86, 1.0, u);
    let shiver = (c.clock * 50.0).sin() * 0.03 * ramp(0.5, 0.8, u) * (1.0 - go);
    stand(p, c, 0.08 + 0.10 * open, v3(shiver, 0.0, -0.14 * open + 0.2 * go));
    let feet = [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.25, 0.0, -0.02), 0.0, out(side) * 0.4));
    legs(c.rig, p, feet, 0.6);
    // Starts from the reach it walks with, and opens out wider and further back.
    p.set(J::Torso, rx(lerp(-0.30, -0.55, open) + 0.55 * go) * rz(shiver * 3.0));
    track(p, c, rx(-0.1 * open), 1.0);
    for side in [LEFT, RIGHT] {
        arm(p, side, lerp(2.15, 1.55, open), lerp(1.05, 1.75, open), -0.45 * open + 0.4 * go, lerp(0.15, 0.05, open));
        hand(p, side, -0.55, -0.45);
    }
    p.stiff = 2.2;
    face(p, c, 0.25 + 0.75 * open, [0.6 * open, 0.6 * open]);
}

/// Lunges forward and closes both arms on whatever is there.
fn hug(c: &Ctx, p: &mut Pose, u: f32) {
    let k = ease_out(u * 1.7);
    stand(p, c, 0.14, v3(0.0, 0.0, 0.30 * k));
    let feet = [foot(v3(0.22, 0.0, 0.42 * k), 0.0, 0.3), foot(v3(-0.22, 0.0, -0.20 * k), 0.6 * k, -0.3)];
    legs(c.rig, p, feet, 0.4);
    p.set(J::Torso, rx(lerp(-0.25, 0.42, k)));
    track(p, c, rx(0.05), 0.9);
    let chest = p.rot * p.get(J::Torso);
    for side in [LEFT, RIGHT] {
        let s = out(side);
        let wide = v3(s * 0.85, 0.30, 0.05);
        let shut = v3(-s * 0.04, 0.16 - 0.05 * s, 0.55);
        reach(c.rig, p, side, p.pos + chest * wide.lerp(shut, k), chest * v3(s, -0.2, -0.2));
        lay_hand(p, side, chest * v3(-s * k, 0.05, 0.6), chest * v3(-s, 0.0, -0.4));
    }
    p.stiff = 4.5;
    face(p, c, 0.8, [0.7, 0.7]);
}

/// Holding nobody: rocks a moment, then opens up again.
fn hugged_air(c: &Ctx, p: &mut Pose, u: f32) {
    let k = 1.0 - ramp(0.45, 0.9, u);
    let rock = (u * PI * 3.0).sin() * k;
    stand(p, c, 0.09, v3(0.05 * rock, 0.0, 0.10 * k));
    legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.23, 0.0, 0.0), 0.0, out(side) * 0.35)), 0.5);
    p.set(J::Torso, rz(0.18 * rock) * rx(0.2 * k));
    track(p, c, rz(-0.2 * rock), 0.6);
    open_arms(c, p, 0.0, 0.0);
    let held = [LEFT, RIGHT].map(|side| arm_joints(side).map(|j| p.get(j)));
    clasp(c, p);
    for side in [LEFT, RIGHT] {
        for (j, q) in arm_joints(side).into_iter().zip(held[side]) {
            p.set(j, q.slerp(p.get(j), k));
        }
    }
    face(p, c, 0.3, [0.8 * k, 0.8 * k]);
}

// The drummer.

/// Seconds from one beat of the drum to the next.
pub const BEAT: f32 = 0.5;
/// Where the middle of the drum's skin is, from the waist joint.
const SKIN_AT: Vec3 = Vec3::new(0.0, 0.205, 0.50);
/// Which way the right-hand stick runs from its fingers at rest; the left one is mirrored in X.
const STICK: Vec3 = Vec3::new(-0.527, 0.126, 0.844);

/// Both sticks over the drum: `lift` 0 is on the skin, 1 up by the ears, for the left and the right.
fn sticks(c: &Ctx, p: &mut Pose, lift: [f32; 2]) {
    let chest = p.rot * p.get(J::Torso);
    for side in [LEFT, RIGHT] {
        let s = out(side);
        let up = lift[side];
        let wrist = v3(s * lerp(0.40, 0.46, up), 0.30 + 0.34 * up, lerp(0.30, 0.16, up));
        reach(c.rig, p, side, p.pos + chest * wrist, chest * v3(s, -0.5, -0.4));
        let at = SKIN_AT + v3(s * 0.10, 0.02, -0.02);
        let way = (at - wrist).normalize().lerp(v3(-s * 0.15, 0.95, 0.25), up).normalize();
        let [upper, fore, palm, fingers] = arm_joints(side);
        let arm = chest * p.get(upper) * p.get(fore);
        let stick = v3(-s * STICK.x, STICK.y, STICK.z).normalize();
        p.set(palm, arm.conjugate() * Quat::from_rotation_arc(stick, chest * way));
        p.set(fingers, Quat::IDENTITY);
    }
}

/// Where a stick is in the beat: down on the beat, up between.
fn beat_lift(beats: f32) -> f32 {
    (beats.rem_euclid(1.0) * PI).sin().max(0.0).powf(0.6)
}

/// Marches with its knees up and its back arched against the weight of the drum, tapping as it goes.
fn march(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let a = w * TAU;
    let go = span(0.1, 1.2, c.speed);
    let feet = walking_feet(c, [w, w + 0.5], [0.55, 0.55], [0.22, 0.22], 0.17, 0.2);
    stand(p, c, 0.06 + 0.04 * go * (a * 2.0).cos(), v3(0.04 * a.sin() * go, 0.0, 0.0));
    p.set(J::Pelvis, ry(-0.16 * a.cos() * go) * rz(0.07 * a.sin() * go));
    legs(c.rig, p, feet, 0.3);
    p.set(J::Torso, rx(-0.16 + 0.04 * (a * 2.0).cos() * go) * rz(-0.08 * a.sin() * go));
    track(p, c, rz(0.12 * a.sin() * go) * rx(0.1), 0.8);
    let tap = c.clock * 2.0;
    sticks(c, p, [0.25 + 0.2 * beat_lift(tap), 0.25 + 0.2 * beat_lift(tap + 0.5)]);
    face(p, c, 0.2 + 0.15 * go, [0.2, 0.2]);
}

/// Feet planted, the whole body in it: the right stick on the beat, the left between, and everybody can see the time.
fn drum(c: &Ctx, p: &mut Pose, t: f32) {
    let beats = t / BEAT;
    let hit = 1.0 - span(0.0, 0.3, beats.rem_euclid(1.0));
    let dip = (beats.rem_euclid(1.0) * PI).sin();
    let sway = (beats * PI).sin();
    if c.shape == Shape::Upper {
        // Sat on its cut end, so that the drum stays off the floor.
        p.pos = v3(0.0, 0.14 + 0.03 * dip, 0.0);
        p.rot = rx(-0.12) * rz(0.12 * sway);
    } else {
        stand(p, c, 0.11 - 0.05 * dip, v3(0.05 * sway, 0.0, 0.0));
        p.set(J::Pelvis, rz(-0.06 * sway));
        legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.22, 0.0, 0.0), 0.0, out(side) * 0.3)), 0.6);
    }
    p.set(J::Torso, rx(-0.10 + 0.10 * hit) * rz(0.10 * sway));
    track(p, c, rz(-0.22 * sway) * rx(0.14 * hit), 0.4);
    sticks(c, p, [beat_lift(beats + 0.5), beat_lift(beats)]);
    p.scale = squash(1.0 - 0.05 * hit);
    p.stiff = 2.5;
    face(p, c, 0.35 + 0.5 * dip, [0.75, 0.75]);
}

/// Both sticks right up over its head, leaning back behind the drum.
fn load_thump(c: &Ctx, p: &mut Pose, u: f32) {
    let up = ramp(0.0, 0.5, u);
    let shiver = (c.clock * 55.0).sin() * 0.03 * ramp(0.55, 0.8, u);
    stand(p, c, 0.07 + 0.08 * up, v3(shiver, 0.0, -0.10 * up));
    legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.23, 0.0, 0.0), 0.0, out(side) * 0.35)), 0.6);
    p.set(J::Torso, rx(-0.38 * up));
    track(p, c, rx(-0.2 * up), 1.0);
    sticks(c, p, [up * 1.25, up * 1.25]);
    p.scale = squash(1.0 + 0.07 * up);
    p.stiff = 2.2;
    face(p, c, 0.3 + 0.7 * up, [-0.2, -0.2]);
}

/// Down with everything, belly first.
fn thump(c: &Ctx, p: &mut Pose, u: f32) {
    let k = ease_out(u * 2.0);
    stand(p, c, 0.07 + 0.14 * k, v3(0.0, 0.0, 0.12 * k));
    legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.25, 0.0, 0.0), 0.0, out(side) * 0.4)), 0.7);
    p.set(J::Torso, rx(lerp(-0.38, 0.30, k)));
    track(p, c, rx(0.15), 0.8);
    sticks(c, p, [1.25 * (1.0 - k), 1.25 * (1.0 - k)]);
    p.scale = squash(1.0 - 0.14 * arch(span(0.0, 0.7, u)));
    p.stiff = 4.5;
    face(p, c, 0.9, [0.6, 0.6]);
}

// In a hugger's arms.

/// Being carried: across the arms, wriggling a little. The rules say where.
fn held(c: &Ctx, p: &mut Pose) {
    let wriggle = c.s(7.0, 0.0);
    match c.shape {
        Shape::Upper | Shape::Whole => {
            p.pos = v3(0.0, -0.28, 0.02);
            p.rot = rz(0.25 + 0.08 * wriggle) * rx(-0.2);
            for side in [LEFT, RIGHT] {
                arm(p, side, 1.0 + 0.3 * c.s(5.0, out(side)), 0.9, 0.0, 0.6);
            }
            face(p, c, 0.25, [0.1, 0.1]);
        }
        Shape::Legs => {
            p.rot = rz(1.35) * rx(0.08 * wriggle);
            p.pos = p.rot * v3(0.0, 0.3, 0.0);
            for (thigh, shin, s) in [(J::ThighL, J::ShinL, 1.0), (J::ThighR, J::ShinR, -1.0)] {
                p.set(thigh, rx(-0.5 + 0.4 * c.s(9.0, s * 1.6)) * rz(s * 0.15));
                p.set(shin, rx(0.8 + 0.5 * c.s(9.0, s * 1.6 + 1.0)));
            }
        }
        _ => p.rot = rz(FRAC_PI_2 * 0.8 + 0.2 * wriggle),
    }
}

// Uppers.

/// The torso resting on its cut end, tipped forward by `pitch`.
pub fn prone(c: &Ctx, p: &mut Pose, pitch: f32) {
    p.rot = rx(pitch);
    p.pos = v3(0.0, 0.17 - 0.12 * pitch.cos() + c.rig.bulk * pitch.sin().max(0.0), -0.22 * pitch.sin());
}

pub fn hand_on_floor(c: &Ctx, p: &mut Pose, side: usize, at: Vec3) {
    let s = out(side);
    let glove = matches!(c.kind, ZombieKind::Boxer | ZombieKind::Rammer);
    let high = match c.kind {
        ZombieKind::Boxer => 0.16,
        ZombieKind::Rammer => 0.24,
        _ => 0.08,
    };
    reach(c.rig, p, side, at + Vec3::Y * high, v3(s * 0.9, 0.7, -0.5));
    if glove {
        lay_hand(p, side, v3(0.0, -0.35, 1.0), v3(0.0, -1.0, -0.3));
    } else {
        lay_hand(p, side, v3(s * 0.25, -0.25, 1.0), v3(0.0, -1.0, -0.2));
    }
}

fn upper(c: &Ctx, p: &mut Pose) {
    let arms = [c.parts.has(Parts::ARM_L), c.parts.has(Parts::ARM_R)];
    match c.mind {
        Mind::Drum { t } => drum(c, p, t),
        Mind::WindUp { attack: AttackKind::Slam, t, total } => load_slam(c, p, t / total),
        Mind::Strike { attack: AttackKind::Slam, t, total } => slam(c, p, t / total),
        Mind::Recover { t, total } if c.last == Some(AttackKind::Slam) && arms != [false, false] => {
            slammed(c, p, t / total, |c, p| drag_along(c, p, arms));
        }
        Mind::WindUp { attack: AttackKind::Throw, t, total } => load_throw(c, p, t / total),
        Mind::Strike { attack: AttackKind::Throw, t, total } => let_go(c, p, t / total),
        Mind::Recover { t, total } if c.last == Some(AttackKind::Throw) && arms != [false, false] => {
            thrown(c, p, t / total, |c, p| drag_along(c, p, arms));
        }
        Mind::Roam | Mind::Recover { .. } if c.load.is_some() => {
            // The hand that carries does not pull.
            let hit = c.fighting_side();
            let pulls = [LEFT, RIGHT].map(|side| arms[side] && side != hit);
            if pulls == [false, false] {
                rock_along(c, p);
            } else {
                drag_along(c, p, pulls);
            }
            if let Some(load) = c.load {
                carry(c, p, load);
            }
        }
        Mind::WindUp { attack: AttackKind::Headbutt, t, total } => {
            let u = t / total;
            let back = ramp(0.0, 0.6, u);
            let go = ease_in(span(0.9, 1.0, u));
            // Leans so far back that it nearly goes over.
            let teeter = (c.clock * 26.0).sin() * 0.05 * back;
            prone(c, p, 0.25 - 1.05 * back + teeter + 0.9 * go);
            p.set(J::Head, rx(-0.35 * back) * rz(teeter * 2.0));
            p.stiff = 2.0;
            p.floor = Some(0.0);
            face(p, c, 0.15 + 0.3 * back, [-0.2, -0.2]);
        }
        Mind::Strike { attack: AttackKind::Headbutt, t, total } => {
            let k = ease_out(t / total * 1.6);
            prone(c, p, lerp(0.0, 1.45, k));
            p.set(J::Head, rx(lerp(-0.4, 0.35, k)));
            p.scale = v3(1.0, 1.0, 1.0 + 0.12 * arch(t / total));
            p.stiff = 4.0;
            p.floor = Some(0.18 * arch(t / total));
            face(p, c, 0.6, [0.9, 0.9]);
        }
        Mind::WindUp { t, total, .. } => {
            // Props itself up on one arm and hoists the other.
            let u = t / total;
            let back = ramp(0.0, 0.5, u);
            let go = ramp(0.88, 1.0, u);
            let hit = c.fighting_side();
            let s = out(hit);
            let shiver = (c.clock * 55.0).sin() * 0.03 * ramp(0.5, 0.8, u);
            prone(c, p, lerp(0.9, 0.05, back) + 0.2 * go);
            p.rot = ry(s * (0.75 * back + shiver - 0.2 * go)) * p.rot * rz(s * 0.10 * back);
            if arms[1 - hit] {
                hand_on_floor(c, p, 1 - hit, v3(-s * 0.36, 0.0, 0.12));
            }
            if c.kind == ZombieKind::Boxer {
                arm(p, hit, 0.5, 1.25, 0.95, 1.9);
            } else {
                arm(p, hit, 0.35, 2.0 * back, 0.2, 0.5 - 0.3 * back);
            }
            hand(p, hit, 0.4 * back - 0.6 * go, 0.0);
            track(p, c, rx(-0.05), 1.0);
            p.stiff = 2.2;
            face(p, c, 0.2 + 0.7 * back, [-0.2, 0.0]);
        }
        Mind::Strike { t, total, .. } => {
            let k = ease_out(t / total);
            let hit = c.fighting_side();
            let s = out(hit);
            prone(c, p, lerp(0.15, 0.55, k));
            p.rot = ry(s * lerp(0.7, -0.75, k)) * p.rot;
            if c.kind == ZombieKind::Boxer {
                let from = p.pos + p.rot * c.rig.at(arm_joints(hit)[0]);
                reach(c.rig, p, hit, from + v3(-s * 0.03, 0.05, 1.0) * lerp(0.2, 0.6, ease_out(k * 1.5)), v3(s, -0.3, 0.0));
                lay_hand(p, hit, Vec3::Z, Vec3::NEG_Y);
            } else {
                arm(p, hit, 1.7, 0.0, lerp(1.0, -0.6, k), 0.1);
                hand(p, hit, 0.1, 0.0);
            }
            if arms[1 - hit] {
                hand_on_floor(c, p, 1 - hit, v3(-s * 0.38, 0.0, 0.10));
            }
            track(p, c, Quat::IDENTITY, 0.7);
            p.stiff = 4.5;
            face(p, c, 0.9, [0.0, 0.0]);
        }
        _ if arms == [false, false] => rock_along(c, p),
        _ if c.kind == ZombieKind::Boxer => hop_along(c, p),
        _ if c.kind == ZombieKind::Hugger => reach_along(c, p),
        _ => drag_along(c, p, arms),
    }
}

/// Half a boxer keeps its guard up and hops on its cut end.
fn hop_along(c: &Ctx, p: &mut Pose) {
    let go = span(0.02, 0.35, c.speed);
    let beat = c.walk * TAU;
    let hop = beat.sin().abs();
    p.rot = rz(0.12 * (beat * 0.5).sin()) * rx(0.16);
    p.pos = v3(0.0, 0.1, 0.0);
    p.floor = Some(0.14 * hop * go);
    p.scale = squash(1.0 - 0.08 * (1.0 - hop) * go);
    guard(c, p, 0.05 * (beat - 0.7).sin(), 0.0);
    track(p, c, rx(0.05), 0.9);
    bewildered(c, p);
    face(p, c, 0.15 + 0.15 * hop, [0.35, 0.35]);
}

/// Half a hugger rocks along on its cut end, leaning back, arms still out for anybody.
fn reach_along(c: &Ctx, p: &mut Pose) {
    let go = span(0.02, 0.35, c.speed);
    let a = c.walk * TAU;
    let roll = a.sin();
    p.rot = rz(0.22 * roll * go + 0.04 * c.s(1.1, 0.0)) * rx(-0.22);
    p.pos = v3(0.05 * roll * go, 0.1, 0.0);
    p.floor = Some(0.05 * (a * 2.0).cos().max(0.0) * go);
    open_arms(c, p, 0.4, 0.12 * roll);
    track(p, c, rz(-0.10 * roll), 0.7);
    bewildered(c, p);
    face(p, c, 0.35, [0.18, 0.18]);
}

/// Where did the rest go? Down at the cut, one way, the other way, and only then back to business.
fn bewildered(c: &Ctx, p: &mut Pose) {
    if matches!(c.mind, Mind::Roam) && c.awake < 1.9 {
        let k = ramp(0.0, 0.25, c.awake) * (1.0 - ramp(1.45, 1.9, c.awake));
        let first = if c.seed > 0.5 { 1.0 } else { -1.0 };
        let side = lerp(ramp(0.40, 0.65, c.awake), -1.0, ramp(0.90, 1.20, c.awake)) * first;
        let down = 0.55 * (1.0 - ramp(0.35, 0.60, c.awake)) + 0.18;
        p.set(J::Head, p.get(J::Head).slerp(ry(1.05 * side) * rx(down) * rz(-0.12 * side), 0.9 * k));
    }
}

/// Hand over hand, chest up, chin out, as if this had been the plan.
fn drag_along(c: &Ctx, p: &mut Pose, arms: [bool; 2]) {
    let w = c.walk;
    let a = w * TAU;
    let go = span(0.02, 0.35, c.speed);
    let rest = match c.mind {
        Mind::Recover { t, total } => 1.0 - ramp(0.3, 1.0, t / total),
        _ => 0.0,
    };
    let both = arms[LEFT] && arms[RIGHT];
    // With one arm each pull swings the whole body round.
    let heave = if both { (a * 2.0 - 0.8).sin() } else { (a - 0.8).sin() };
    let one = if arms[RIGHT] { 1.0 } else { -1.0 };
    let roll = if both { 0.10 } else { 0.22 * one } * a.sin();
    let pushup = arch(span(0.0, 0.55, c.awake));
    // Under a back like the Rammer's nobody would see which way it looks: it comes up on its fists.
    let low = if c.kind == ZombieKind::Rammer { 0.50 } else { 0.98 };
    prone(c, p, low - 0.13 * heave * go - 0.25 * pushup + 0.35 * rest);
    p.pos.z += 0.05 * heave * go;
    p.rot = ry(-0.12 * a.cos() * go + if both { 0.0 } else { roll * 0.8 * go }) * rz(roll * go) * p.rot;
    for side in [LEFT, RIGHT] {
        if !arms[side] {
            continue;
        }
        let phase = w + if both { side as f32 * 0.5 } else { 0.0 };
        let st = step(phase, 0.62, c.stride, 0.17);
        let x = if both { 0.40 } else { 0.22 };
        hand_on_floor(c, p, side, v3(out(side) * (x + 0.06 * st.up), st.up * go, 0.36 + st.along * go));
        // The free hand flaps over, wrist first.
        let [_, _, palm, _] = arm_joints(side);
        let k = (st.up / 0.17).min(1.0) * go;
        p.set(palm, p.get(palm).slerp(rx(0.9), k * 0.8));
    }
    track(p, c, rz(-0.14 + 0.12 * (a - 1.2).sin() * go) * rx(0.10 * heave * go), 0.9);
    bewildered(c, p);
    // Mildly inconvenienced.
    let cross = 1.0 - span(0.4, 2.0, c.awake);
    face(p, c, 0.18 + 0.2 * heave.max(0.0) * go, [0.30 + 0.25 * cross, 0.38 + 0.3 * cross]);
}

/// No arms, no legs, no change of plan: rocks forward on its cut end like a skittle that means business.
fn rock_along(c: &Ctx, p: &mut Pose) {
    let go = span(0.02, 0.35, c.speed);
    let a = c.walk * TAU;
    let k = a.sin();
    let rest = match c.mind {
        Mind::Recover { t, total } => 1.0 - ramp(0.25, 0.9, t / total),
        _ => 0.0,
    };
    let lean = lerp(0.12, 0.30 + 0.34 * k, go) + 1.2 * rest;
    p.rot = ry(0.18 * (a * 0.5).sin() * go) * rx(lean) * rz(0.10 * c.s(2.2, 0.0) + 0.12 * (a * 0.5).cos() * go);
    p.pos = v3(0.0, 0.1, -0.05 - 0.2 * rest);
    p.floor = Some(0.09 * (a - 0.6).sin().max(0.0) * go);
    p.scale = squash(1.0 - 0.07 * (-(a - 0.6).sin()).max(0.0) * go);
    track(p, c, rz(0.10 * c.s(2.2, 1.0)), 0.85);
    bewildered(c, p);
    face(p, c, 0.15 + 0.1 * k * go, [0.45, 0.6]);
}

// Legs.

fn loose_legs(c: &Ctx, p: &mut Pose) {
    match c.mind {
        Mind::Tumble { t, total } if total > 0.7 => run_on(c, p, t / total),
        Mind::WindUp { attack: AttackKind::LegCharge | AttackKind::Ram, t, total } => {
            let u = t / total;
            let k = ramp(0.0, 0.35, u);
            let paw = if (0.3..0.85).contains(&u) { (span(0.30, 0.85, u) * 3.0).fract() } else { 0.0 };
            let shiver = (c.clock * 60.0).sin() * 0.015 * k;
            stand(p, c, 0.10 + 0.24 * k, v3(shiver, 0.0, -0.10 * k));
            p.set(J::Pelvis, rx(0.75 * k));
            // Paws the ground like a small blue bull.
            let feet =
                [foot(v3(0.13, 0.0, 0.16 * k), 0.2 * k, 0.0), foot(v3(-0.13, 0.10 * arch(paw), (-0.20 - 0.30 * paw) * k), 0.9 * k, 0.0)];
            legs(c.rig, p, feet, 0.15);
            p.stiff = 2.0;
        }
        Mind::Strike { attack: AttackKind::LegCharge | AttackKind::Ram, .. } => {
            let a = c.walk * TAU;
            let feet = [LEFT, RIGHT].map(|side| {
                let s = step(c.walk + side as f32 * 0.5, 0.28, c.stride, 0.34);
                foot(v3(out(side) * 0.10, s.up, s.along - 0.05), s.pitch * 1.2, 0.0)
            });
            stand(p, c, 0.10 + 0.05 * (a * 2.0 - 0.9).cos(), Vec3::ZERO);
            p.set(J::Pelvis, ry(-0.3 * a.cos()) * rx(0.55) * rz(0.1 * a.sin()));
            legs(c.rig, p, feet, 0.1);
        }
        Mind::WindUp { t, total, .. } => {
            // The kicking leg goes a long way back; the rest leans to keep it company.
            let u = t / total;
            let k = ramp(0.0, 0.55, u);
            let hold = (c.clock * 50.0).sin() * 0.02 * ramp(0.55, 0.8, u);
            let kicker = kicking_foot(c);
            let s = out(kicker);
            stand(p, c, 0.12 + 0.05 * k, v3(-s * 0.09 * k, 0.0, 0.05 * k));
            p.set(J::Pelvis, ry(s * 0.35 * k) * rx(0.42 * k + hold) * rz(s * 0.16 * k));
            let feet = [LEFT, RIGHT].map(|side| {
                if side == kicker {
                    foot(v3(s * 0.20, 0.34 * k, -0.52 * k), k, -s * 0.35 * k)
                } else {
                    foot(v3(out(side) * 0.10, 0.0, 0.05), 0.0, 0.0)
                }
            });
            legs(c.rig, p, feet, 0.2);
            p.stiff = 2.0;
        }
        Mind::Strike { t, total, .. } => {
            // A big shoe takes a moment to get going.
            let u = t / total * 1.25;
            kick(c, p, lerp(smooth(u), ease_out(u), 0.45));
        }
        Mind::Recover { t, total } if total < 0.8 => {
            // Hops about on the other foot.
            let u = t / total;
            let k = 1.0 - ramp(0.0, 0.7, u);
            let kicker = kicking_foot(c);
            let s = out(kicker);
            let hop = (u * PI * 3.0).sin().abs() * k;
            stand(p, c, 0.09 - 0.04 * hop, v3(-s * 0.05 * k, 0.0, 0.0));
            p.set(J::Pelvis, rx(-0.30 * k) * rz(0.18 * k * (t * 14.0).sin()));
            let feet = [LEFT, RIGHT].map(|side| {
                if side == kicker {
                    foot(v3(s * 0.15, 0.28 * k, 0.45 * k), -0.5 * k, 0.0)
                } else {
                    foot(v3(out(side) * 0.13, 0.08 * hop, 0.0), 0.4 * hop, 0.0)
                }
            });
            legs(c.rig, p, feet, 0.3);
        }
        _ => strut(c, p),
    }
}

fn kicking_foot(c: &Ctx) -> usize {
    if c.kind == ZombieKind::Shuffler || c.seed < 0.5 {
        RIGHT
    } else {
        LEFT
    }
}

fn kick(c: &Ctx, p: &mut Pose, k: f32) {
    let kicker = kicking_foot(c);
    let s = out(kicker);
    stand(p, c, 0.08 - 0.02 * k, v3(-s * 0.06, 0.0, lerp(0.05, -0.06, k)));
    p.set(J::Pelvis, ry(s * lerp(0.35, -0.5, k)) * rx(lerp(0.4, -0.55, k)));
    let feet = [LEFT, RIGHT].map(|side| {
        if side == kicker {
            // Through low and up: an arc about the hip.
            let a = lerp(-0.95, 1.25, k);
            foot(v3(s * lerp(0.2, 0.02, k), 0.62 * (1.0 - a.cos()), 0.60 * a.sin()), 0.5 - 1.05 * k, 0.0)
        } else {
            foot(v3(out(side) * 0.10, 0.0, 0.04), 0.45 * k, 0.0)
        }
    });
    legs(c.rig, p, feet, 0.15);
    p.stiff = 4.0;
}

/// Marches off with great purpose and no head to tell it where.
fn strut(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let a = w * TAU;
    let go = span(0.1, 1.2, c.speed);
    let big = c.kind == ZombieKind::Shuffler;
    // How long a foot is down, how high it goes, how wide it stands: heavy ones, long ones and hurried ones.
    let (duty, lift, wide, toes) = match c.kind {
        ZombieKind::Rammer => (0.60, 0.17, 0.24, 0.30),
        ZombieKind::Lobber => (0.50, 0.28, 0.11, 0.35),
        ZombieKind::Stitcher => (0.58, 0.12, 0.20, 0.35),
        _ => (0.54, 0.24, 0.13, 0.10),
    };
    let mut feet = walking_feet(c, [w, w + 0.5], [duty, duty], [lift, if big { 0.13 } else { lift }], wide, toes);
    if big {
        feet[RIGHT].pitch = feet[RIGHT].pitch.clamp(-0.2, 0.35);
    }
    // Taps a foot while waiting.
    feet[LEFT].pitch -= 0.30 * (c.clock * 9.0).sin().max(0.0) * (1.0 - go);
    let bounce = (a * 2.0 - 0.8).cos() * go;
    stand(p, c, 0.06 + 0.045 * bounce, v3(0.045 * a.sin() * go, 0.0, 0.0));
    // Hips lead: a swagger with nobody in it. Leans into turns.
    p.set(
        J::Pelvis,
        ry(-0.34 * a.cos() * go) * rz(0.17 * (a - 0.3).sin() * go - 0.10 * c.turn.clamp(-2.0, 2.0)) * rx(-0.20 * go + 0.08 * bounce),
    );
    legs(c.rig, p, feet, 0.25);
}

/// Just been parted from the rest: the legs run on for a few steps, each shorter than the last, brake splay-footed, and only then
/// notice how light they are.
fn run_on(c: &Ctx, p: &mut Pose, u: f32) {
    let wild = 1.0 - ramp(0.35, 1.0, u);
    // Two full strides, slowing down.
    let gait = c.seed + 2.0 * (1.0 - (1.0 - u).powf(1.3));
    let brake = arch(span(0.45, 1.0, u));
    let feet = [LEFT, RIGHT].map(|side| {
        let s = step(gait + side as f32 * 0.5, 0.42, lerp(0.80, 0.35, u), lerp(0.26, 0.10, u));
        let at = v3(out(side) * (0.12 + 0.10 * wild + 0.08 * brake), s.up, s.along + 0.14 * brake);
        foot(at, s.pitch * (1.0 - 0.6 * brake), out(side) * (0.15 + 0.4 * brake))
    });
    stand(p, c, 0.09 + 0.09 * brake, v3(0.0, 0.0, -0.06 * brake));
    // Leans into the run, then sits back on the brakes; the hips go on wobbling like a dropped plate.
    let ring = u * 16.0 + c.seed * 6.0;
    p.set(
        J::Pelvis,
        ry(-0.28 * (gait * TAU).cos() * wild) * rx(0.40 * wild - 0.42 * brake + 0.16 * ring.sin() * wild) * rz(0.24 * wild * ring.cos()),
    );
    legs(c.rig, p, feet, 0.3);
    p.stiff = 0.8;
}
