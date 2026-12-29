//! What only the three new kinds do: the Rammer's stomp, its run and its slam, the Lobber's stroll and its wind-up, the Stitcher at its thread.
//! Legs are asked for by where the feet go, so that each of these works on the legs of any kind.

use crate::math::*;
use crate::pose::*;
use crate::rig::J;
use crate::zombie::{foot, hand_on_floor, hands_on_knees, prone, stand, walking_feet};
use glam::Vec3;
use sev_sim::{tune, Parts, Shape};
use std::f32::consts::{PI, TAU};

// The Rammer.

/// Its wrists this high, its fists nearly touch the floor.
const KNUCKLES: f32 = 0.46;

/// A fist hanging from its long arm, wrist at `at`.
fn fist(c: &Ctx, p: &mut Pose, side: usize, at: Vec3) {
    let s = out(side);
    reach(c.rig, p, side, at, v3(s, 0.25, -0.5));
    lay_hand(p, side, v3(-s * 0.15, -1.0, 0.15), v3(-s, 0.0, 0.1));
}

/// Wide, slow, all its weight from one foot over to the other, and its fists swing along just off the floor.
pub fn stomp(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let a = w * TAU;
    let go = span(0.1, 1.0, c.speed);
    // Over whichever foot is down.
    let over = (a - 2.0).cos() * go;
    // Each step comes down like a sack.
    let thud = (-7.0 * (w * 2.0).rem_euclid(1.0)).exp() * go;
    let idle = c.s(1.0, 0.0) * (1.0 - go);
    let mut feet = walking_feet(c, [w, w + 0.5], [0.64, 0.64], [0.15, 0.15], 0.25, 0.28);
    feet.iter_mut().for_each(|f| f.pitch = f.pitch.clamp(-0.10, 0.40));
    stand(p, c, 0.05 + 0.05 * thud, v3(0.10 * over + 0.02 * idle, 0.0, 0.0));
    p.set(J::Pelvis, rz(-0.08 * over) * ry(-0.14 * a.cos() * go));
    legs(c.rig, p, feet, 0.7);
    p.set(J::Torso, ry(0.18 * a.cos() * go) * rz(-0.17 * over + 0.02 * idle) * rx(0.18 + 0.08 * thud));
    track(p, c, rx(-0.10 + 0.14 * thud) * rz(0.08 * over), 0.7);
    for side in [LEFT, RIGHT] {
        let swing = (a + side as f32 * PI + PI).cos() * go;
        let at = v3(out(side) * 0.74 + 0.10 * over, KNUCKLES + 0.09 * swing.abs() - 0.03 * thud, 0.12 + 0.34 * swing);
        fist(c, p, side, at);
    }
    face(p, c, 0.20 + 0.3 * thud, [0.25, 0.25]);
}

/// Head down and one foot back along the floor, and once more; then it sits back on its heels.
pub fn load_ram(c: &Ctx, p: &mut Pose, u: f32) {
    let low = ramp(0.0, 0.20, u);
    let scrape = span(0.14, 0.80, u) * 2.0;
    let k = if scrape < 2.0 { scrape.fract() } else { 0.0 };
    // Back along the floor, then up and round to the front.
    let z = if k < 0.55 { lerp(0.16, -0.50, smooth(k / 0.55)) } else { lerp(-0.50, 0.16, smooth((k - 0.55) / 0.45)) };
    let up = 0.20 * arch(span(0.55, 1.0, k));
    let nod = arch(span(0.0, 0.75, k));
    let set = ramp(0.80, 0.92, u);
    let go = ease_in(span(0.94, 1.0, u));
    let shiver = (c.clock * 50.0).sin() * 0.012 * set;
    stand(p, c, 0.10 * low + 0.05 * nod + 0.08 * set, v3(0.06 * low + shiver, 0.0, -0.06 * low - 0.18 * set + 0.24 * go));
    p.set(J::Pelvis, rx(0.25 * low));
    let feet = [foot(v3(0.27, 0.0, 0.16 * low), 0.0, 0.3), foot(v3(-0.25, up, z * low), 0.30 * low + 0.5 * arch(span(0.5, 0.9, k)), -0.25)];
    legs(c.rig, p, feet, 0.6);
    p.set(J::Torso, rx(0.18 + 0.32 * low + 0.24 * nod + 0.16 * set));
    // Up between the two nods, to see that you are still there; forehead first at the end.
    p.set(J::Head, rx(-0.45 * low + 0.60 * nod + 0.55 * set));
    for side in [LEFT, RIGHT] {
        arm(p, side, 0.45 - 0.75 * low - 0.35 * set, 0.30 + 0.20 * low, 0.0, 0.35 + 0.45 * low);
        hand(p, side, 0.0, 0.0);
    }
    p.stiff = 2.0;
    face(p, c, 0.15 + 0.35 * nod + 0.4 * set, [-0.2, -0.2]);
}

/// Forehead first and everything else after it, in heavy steps.
pub fn ram(c: &Ctx, p: &mut Pose, t: f32) {
    let a = c.walk * TAU;
    let start = ease_out(t / 0.22);
    let thud = (-5.0 * (c.walk * 2.0).rem_euclid(1.0)).exp();
    let over = (a - 1.6).cos();
    let feet = [LEFT, RIGHT].map(|side| {
        let s = step(c.walk + side as f32 * 0.5, 0.40, c.stride, 0.20);
        foot(v3(out(side) * 0.18, s.up * start, (s.along - 0.10) * start), s.pitch * start, out(side) * 0.10)
    });
    stand(p, c, 0.12 + 0.06 * thud, v3(0.05 * over, 0.0, 0.02));
    p.set(J::Pelvis, ry(-0.20 * a.cos()) * rx(0.30 * start));
    legs(c.rig, p, feet, 0.3);
    p.set(J::Torso, rx(0.45 + 0.50 * start + 0.08 * thud) * rz(-0.12 * over));
    p.set(J::Head, rx(0.15 * start - 0.10 * thud));
    for side in [LEFT, RIGHT] {
        // Carried behind, out to the sides, thrown up at every step.
        arm(p, side, -0.35 * start + 0.18 * (a + side as f32 * PI).sin(), 0.55 + 0.12 * thud, 0.0, 0.30);
        hand(p, side, 0.0, 0.0);
    }
    p.stiff = 1.8;
    face(p, c, 0.65 + 0.3 * thud, [-0.3, -0.3]);
}

/// Bent over, hands on its knees. If it has run into something hard, its head goes round as well.
pub fn winded(c: &Ctx, p: &mut Pose, t: f32, total: f32) {
    let u = t / total;
    let k = ramp(0.0, 0.12, u) * (1.0 - ramp(0.82, 1.0, u));
    let breath = (t * 6.5).sin();
    let dizzy = k * span(tune::RAM.recover + 0.1, tune::RAM_STUNNED, total);
    stand(p, c, 0.06 + 0.12 * k, v3(0.08 * dizzy * (t * 4.0).sin(), 0.0, -0.10 * k));
    p.set(J::Pelvis, rx(0.35 * k));
    legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.27, 0.0, 0.02), 0.0, out(side) * 0.35)), 0.7);
    p.set(J::Torso, rx(0.18 + (0.66 + 0.09 * breath) * k) * rz(0.14 * dizzy * (t * 4.0).cos()));
    p.set(J::Head, rz(0.55 * dizzy * (t * 5.0).sin()) * rx(-0.20 * k + 0.30 * dizzy * (t * 5.0).cos() + 0.08 * breath * k));
    hands_on_knees(c, p, k);
    p.scale = squash(1.0 + 0.03 * breath * k);
    p.stiff = 1.2;
    face(p, c, 0.5 + 0.35 * breath * k, [0.45 + 0.2 * dizzy, 0.45]);
}

/// Both fists on the floor in front, or the one it has.
fn fists_down(c: &Ctx, p: &mut Pose) {
    let whole = c.shape == Shape::Whole;
    if whole {
        stand(p, c, 0.24, v3(0.0, 0.0, -0.04));
        p.set(J::Pelvis, rx(0.35));
        legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.30, 0.0, -0.06), 0.0, out(side) * 0.35)), 0.7);
        p.set(J::Torso, rx(0.85));
        p.set(J::Head, rx(-0.35));
    } else {
        prone(c, p, 0.75);
        p.floor = Some(0.0);
        p.set(J::Head, rx(-0.30));
    }
    let both = c.parts.has(Parts::ARM_L.with(Parts::ARM_R));
    for side in [LEFT, RIGHT] {
        let x = if both { 0.22 } else { 0.05 };
        fist(c, p, side, v3(out(side) * x, KNUCKLES - 0.05, if whole { 0.72 } else { 0.62 }));
    }
    face(p, c, 0.7, [0.6, 0.6]);
}

/// Up go the fists as far as they get, it hangs there, and in the last moment of the wind-up it comes down: the blow lands with the strike, though the
/// arms are three pictures behind what they are asked for.
pub fn load_slam(c: &Ctx, p: &mut Pose, u: f32) {
    let up = ramp(0.0, 0.48, u);
    let go = ease_in(span(0.82, 0.94, u));
    let shiver = (c.clock * 48.0).sin() * 0.03 * ramp(0.5, 0.75, u) * (1.0 - go);
    let lean = lerp(0.20, -0.42, up) + shiver;
    if c.shape == Shape::Whole {
        // On tiptoe.
        stand(p, c, 0.06 - 0.09 * up, v3(0.0, 0.0, -0.06 * up));
        p.set(J::Pelvis, rx(-0.12 * up));
        legs(c.rig, p, [LEFT, RIGHT].map(|side| foot(v3(out(side) * 0.27, 0.0, 0.0), 0.5 * up, out(side) * 0.3)), 0.5);
        p.set(J::Torso, rx(lean));
    } else {
        prone(c, p, lerp(0.9, 0.0, up) + shiver);
        p.floor = Some(0.0);
    }
    p.set(J::Head, rx(0.30 * up));
    for side in [LEFT, RIGHT] {
        arm(p, side, lerp(0.4, 2.75, up), lerp(0.3, 0.42, up), 0.0, lerp(0.5, 0.35, up));
        hand(p, side, 0.0, 0.0);
    }
    face(p, c, 0.2 + 0.7 * up, [-0.25, -0.25]);
    if go > 0.0 {
        let mut down = Pose::default();
        fists_down(c, &mut down);
        p.towards(&down, go);
    }
    p.stiff = lerp(2.2, 6.0, go);
}

/// They stay down.
pub fn slam(c: &Ctx, p: &mut Pose, u: f32) {
    fists_down(c, p);
    p.scale = squash(1.0 - 0.12 * arch(u.min(1.0)));
    p.stiff = 6.0;
}

/// And come up again slowly, one breath at a time.
pub fn slammed(c: &Ctx, p: &mut Pose, u: f32, rest: impl Fn(&Ctx, &mut Pose)) {
    rest(c, p);
    let mut down = Pose::default();
    fists_down(c, &mut down);
    let k = 1.0 - ramp(0.25, 0.95, u) + 0.05 * (u * 14.0).sin() * arch(u);
    p.towards(&down, k.clamp(0.0, 1.0));
    p.stiff = 1.0;
}

// The Lobber.

/// Strolls along on springs, a thumb in the strap of its basket, the long arm swinging past its knees.
pub fn stroll(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let a = w * TAU;
    let go = span(0.1, 1.2, c.speed);
    let spring = (a * 2.0 - 0.7).cos() * go;
    let feet = walking_feet(c, [w, w + 0.5], [0.56, 0.56], [0.19, 0.19], 0.11, 0.32);
    let idle = c.s(1.2, 0.0);
    stand(p, c, 0.05 + 0.035 * spring, v3(-0.03 + 0.03 * a.sin() * go, 0.0, 0.0));
    p.set(J::Pelvis, ry(-0.24 * a.cos() * go) * rz(0.06 * a.sin() * go));
    legs(c.rig, p, feet, 0.35);
    // Away from the weight on its shoulder.
    p.set(J::Torso, ry(0.20 * a.cos() * go) * rz(0.15 + 0.06 * (a - 0.4).sin() * go + 0.02 * idle) * rx(-0.06 + 0.05 * spring));
    // Its head goes forward and back like a hen's.
    track(p, c, rz(-0.10) * rx(0.12 * (a * 2.0 - 1.6).cos() * go), 0.8);
    let swing = (a + RIGHT as f32 * PI + PI).cos() * go;
    arm(p, RIGHT, 0.12 + 0.70 * swing, 0.20 + 0.03 * idle, 0.0, 0.14 + 0.25 * swing.max(0.0));
    hand(p, RIGHT, 0.25 - 0.35 * swing, 0.2);
    let chest = p.rot * p.get(J::Torso);
    reach(c.rig, p, LEFT, p.pos + chest * v3(0.17, 0.22, 0.25), chest * v3(1.0, -0.5, -0.2));
    lay_hand(p, LEFT, chest * v3(-0.5, 0.8, 0.1), chest * v3(-0.5, 0.0, -1.0));
    face(p, c, 0.22 + 0.12 * spring.max(0.0), [0.05, 0.30]);
}

/// As if there were a ball in it: hands together, knee up, the long arm goes right back, and it hangs there on one leg.
pub fn load_pitch(c: &Ctx, p: &mut Pose, u: f32) {
    let knee = ramp(0.0, 0.40, u);
    let back = ramp(0.22, 0.62, u);
    let go = ramp(0.86, 1.0, u);
    let hit = c.fighting_side();
    let s = out(hit);
    let teeter = (c.clock * 20.0).sin() * 0.03 * ramp(0.5, 0.8, u) * (1.0 - go);
    let held = knee * (1.0 - go);
    stand(p, c, 0.06 + 0.03 * back, v3(s * 0.09 * held + teeter * 0.5, 0.0, -0.10 * held + 0.14 * go));
    p.set(J::Pelvis, ry(s * 0.55 * held) * rx(-0.15 * held) * rz(s * 0.10 * held));
    let feet = [LEFT, RIGHT].map(|side| {
        if side == hit {
            foot(v3(out(side) * 0.10, 0.0, -0.06 * knee - 0.10 * go), 0.0, out(side) * 0.6 * knee)
        } else {
            foot(v3(out(side) * 0.10, 0.44 * held, 0.12 * held + 0.26 * go), 0.35 * held, out(side) * 0.1)
        }
    });
    legs(c.rig, p, feet, 0.2);
    p.set(
        J::Torso,
        ry(s * (0.35 * knee + 0.70 * back) - s * 0.45 * go) * rz(s * (0.10 * knee + 0.16 * back) + teeter) * rx(-0.30 * back + 0.32 * go),
    );
    track(p, c, rz(-s * 0.15 * back), 1.0);
    // Up and out behind: above the basket, where it is seen from the front as from above.
    arm(p, hit, lerp(1.0, 0.75, back), 0.10 + 1.75 * back, 0.25 * back, lerp(1.2, 0.12, back));
    hand(p, hit, 0.9 * back - 1.3 * go, 0.15);
    arm(p, 1 - hit, lerp(1.1, 1.55, back), 0.10, 0.0, lerp(1.2, 0.10, back));
    hand(p, 1 - hit, 0.3, 0.7 * back);
    p.stiff = 2.2;
    face(p, c, 0.15 + 0.55 * back, [-0.1, 0.35]);
}

/// Lower and forward by so much, with its feet where they are.
fn squat(c: &Ctx, p: &mut Pose, by: Vec3) {
    let hips = p.rot * p.get(J::Pelvis);
    let feet = [LEFT, RIGHT].map(|side| {
        let [thigh, shin, foot] = leg_joints(side);
        let first = hips * p.get(thigh);
        let second = first * p.get(shin);
        let ankle = c.rig.leg[side].end(p.pos + hips * c.rig.at(thigh), &Bent { first, second });
        (ankle, first * Vec3::X, second * p.get(foot))
    });
    p.pos += by;
    for side in [LEFT, RIGHT] {
        let [thigh, shin, foot] = leg_joints(side);
        let (ankle, hinge, sole) = feet[side];
        let bent = c.rig.leg[side].bend(p.pos + hips * c.rig.at(thigh), ankle, hinge);
        p.set(thigh, hips.conjugate() * bent.first);
        p.set(shin, bent.first.conjugate() * bent.second);
        p.set(foot, bent.second.conjugate() * sole);
    }
}

/// Over whatever else it does: down to what lies there, up again with it, and then along with it, held up before its shoulder for everybody to see.
pub fn carry(c: &Ctx, p: &mut Pose, load: Load) {
    let hit = c.fighting_side();
    let s = out(hit);
    let [upper, fore, palm, fingers] = arm_joints(hit);
    let whole = c.shape == Shape::Whole;
    let down = ramp(0.0, 0.24, load.up) * (1.0 - ramp(if whole { 0.56 } else { 0.46 }, 1.0, load.up));
    let aside = load.lay.x.atan2(load.lay.z.max(0.05)).clamp(-1.4, 1.4) * down;
    if whole {
        p.rot = ry(aside * 0.35) * p.rot;
        squat(c, p, ry(aside) * v3(0.0, -0.42 * down, 0.08 * down));
        p.set(J::Torso, ry(aside * 0.60) * rx(1.30 * down) * p.get(J::Torso));
        p.set(J::Head, rx(-0.30 * down) * p.get(J::Head));
    } else {
        p.rot = ry(aside * 0.8) * rx(0.20 * down) * p.rot;
    }
    let sway = 0.10 * (c.walk * TAU + hit as f32 * PI + PI).cos() * span(0.1, 1.2, c.speed) + 0.04 * c.s(1.2, 0.5);
    if whole {
        arm(p, hit, 1.15 + sway, 0.50, 0.10, 1.10);
    } else {
        // Clear of the floor and of the arm that pulls.
        arm(p, hit, 2.25 + sway, 0.55, 0.10, 0.75);
    }
    hand(p, hit, 0.0, 1.1);
    if down > 0.0 {
        // The hand goes there and back in a straight line, whatever the elbow has to do for that.
        let along = [upper, fore, palm].map(|j| p.get(j));
        let first = p.rot * p.get(J::Torso) * p.get(upper);
        let up_there = c.rig.arm[hit].end(p.pos + p.rot * p.get(J::Torso) * c.rig.at(upper), &Bent { first, second: first * p.get(fore) });
        let there = load.lay + v3(0.0, 0.14, -0.04);
        // Up first and then round: what it holds hangs down from it.
        let over = Vec3::Y * (if whole { 0.10 } else { 0.45 } * (down * PI).sin() * ramp(0.45, 0.55, load.up));
        reach(c.rig, p, hit, up_there.lerp(there, down) + over, v3(s, 0.5, -0.4));
        lay_hand(p, hit, v3(0.0, -1.0, 0.25), v3(-s, 0.0, 0.1));
        for (j, q) in [upper, fore, palm].into_iter().zip(along) {
            p.set(j, q.slerp(p.get(j), ramp(0.0, 0.9, down)));
        }
        p.set(fingers, rz(-s * lerp(1.1, lerp(0.1, 1.1, ramp(0.30, 0.45, load.up)), down)));
    }
    let going_down = ramp(0.0, 0.1, load.up) * (1.0 - ramp(0.5, 0.7, load.up));
    // A torso swings what it has round from its side, half its own length long: not in a jerk.
    let calm = if whole { 1.0 } else { lerp(0.72, 1.0, (going_down + ramp(0.95, 1.0, load.up)).min(1.0)) };
    p.stiff = p.stiff.max(1.0) * calm + 2.0 * going_down;
}

/// The moment it lets go: the long arm straight out in front, where what it throws sets off.
fn at_release(c: &Ctx, p: &mut Pose) {
    let hit = c.fighting_side();
    let s = out(hit);
    let wrist = if c.shape == Shape::Whole {
        stand(p, c, 0.10, v3(0.0, 0.0, 0.10));
        p.set(J::Pelvis, ry(-s * 0.25));
        legs(c.rig, p, stride_out(hit, 0.0), 0.2);
        p.set(J::Torso, ry(-s * 0.30) * rx(0.26));
        v3(s * 0.10, 1.10, 0.62)
    } else {
        prone(c, p, 0.42);
        p.rot = ry(-s * 0.25) * p.rot;
        prop(c, p, hit);
        v3(s * 0.10, 0.92, 0.55)
    };
    reach(c.rig, p, hit, wrist, v3(s, -0.4, -0.2));
    lay_hand(p, hit, v3(0.0, 0.35, 1.0), v3(0.0, -1.0, 0.35));
    let [.., fingers] = arm_joints(hit);
    p.set(fingers, rz(-s * 0.9));
    if c.shape == Shape::Whole {
        arm(p, 1 - hit, -0.5, 0.7, 0.0, 0.5);
        hand(p, 1 - hit, 0.3, 0.2);
    }
    track(p, c, rx(-0.10), 0.8);
    face(p, c, 0.8, [-0.2, 0.0]);
}

/// Onto the front foot, the one behind up on its toes by so much.
fn stride_out(hit: usize, heel: f32) -> [Foot; 2] {
    [LEFT, RIGHT].map(|side| {
        if side == hit {
            foot(v3(out(side) * 0.15, 0.0, -0.24), 0.30 + 0.5 * heel, out(side) * 0.5)
        } else {
            foot(v3(out(side) * 0.14, 0.0, 0.28), 0.0, out(side) * 0.1)
        }
    })
}

/// A torso on the arm it does not throw with, if it has that.
fn prop(c: &Ctx, p: &mut Pose, hit: usize) {
    if c.parts.has(if hit == LEFT { Parts::ARM_R } else { Parts::ARM_L }) {
        hand_on_floor(c, p, 1 - hit, v3(-out(hit) * 0.36, 0.0, 0.14));
    }
}

/// With what it holds right back behind it, as for its swat; then the long arm comes over the top, and is out in front as the wind-up ends, though the
/// arms are three pictures behind what they are asked for.
pub fn load_throw(c: &Ctx, p: &mut Pose, u: f32) {
    let hit = c.fighting_side();
    let s = out(hit);
    if c.shape == Shape::Whole {
        load_pitch(c, p, u.min(0.86));
    } else {
        let back = ramp(0.0, 0.5, u);
        let shiver = (c.clock * 55.0).sin() * 0.03 * ramp(0.5, 0.75, u);
        prone(c, p, lerp(0.9, -0.05, back));
        p.rot = ry(s * (0.75 * back + shiver)) * p.rot * rz(s * 0.10 * back);
        prop(c, p, hit);
        arm(p, hit, lerp(2.25, 0.9, back), lerp(0.55, 1.7, back), 0.25 * back, lerp(0.75, 0.15, back));
        hand(p, hit, 0.7 * back, 0.0);
        track(p, c, rx(-0.05), 1.0);
        face(p, c, 0.2 + 0.6 * back, [-0.2, 0.1]);
    }
    let [.., fingers] = arm_joints(hit);
    p.set(fingers, rz(-s * 1.1));
    let over = ramp(0.78, 0.88, u);
    let out_front = span(0.86, 0.96, u);
    if over > 0.0 {
        let mut release = Pose::default();
        at_release(c, &mut release);
        let mut top = release.clone();
        arm(&mut top, hit, 2.75, 0.25, 0.0, 0.35);
        hand(&mut top, hit, 0.5, 1.1);
        p.towards(&top, over);
        p.towards(&release, out_front);
    }
    p.stiff = lerp(2.2, 5.0, over);
}

/// The arm goes on down across its body and takes the rest of it along.
fn carried_over(c: &Ctx, p: &mut Pose) {
    let hit = c.fighting_side();
    let s = out(hit);
    if c.shape == Shape::Whole {
        stand(p, c, 0.15, v3(-s * 0.03, 0.0, 0.16));
        p.set(J::Pelvis, ry(-s * 0.45));
        legs(c.rig, p, stride_out(hit, 1.0), 0.2);
        p.set(J::Torso, ry(-s * 0.55) * rx(0.70) * rz(-s * 0.12));
    } else {
        prone(c, p, 0.80);
        p.rot = ry(-s * 0.60) * p.rot;
        prop(c, p, hit);
    }
    track(p, c, rx(-0.20), 0.9);
    arm(p, hit, 1.05, -0.25, -0.75, 0.25);
    hand(p, hit, 0.6, 0.1);
    if c.shape == Shape::Whole {
        arm(p, 1 - hit, -0.7, 0.6, 0.0, 0.4);
        hand(p, 1 - hit, 0.3, 0.2);
    }
    face(p, c, 0.6, [-0.1, 0.2]);
}

/// Lets go and follows through.
pub fn let_go(c: &Ctx, p: &mut Pose, u: f32) {
    at_release(c, p);
    let mut on = Pose::default();
    carried_over(c, &mut on);
    p.towards(&on, ease_out(u));
    p.stiff = 4.0;
}

/// Hangs there for a moment, watching where that goes, and comes up again.
pub fn thrown(c: &Ctx, p: &mut Pose, u: f32, rest: impl Fn(&Ctx, &mut Pose)) {
    rest(c, p);
    let mut on = Pose::default();
    carried_over(c, &mut on);
    p.towards(&on, 1.0 - ramp(0.20, 0.80, u));
    p.stiff = 1.2;
}

// The Stitcher.

/// Bent double over its work as it goes: one hand holds it out at arm's length, to be seen through those glasses, and the other draws the thread right
/// across to the far side, as far as it will go, and comes back for more. Nobody else has their back as flat and their arms as wide.
pub fn sew_along(c: &Ctx, p: &mut Pose) {
    let w = c.walk;
    let a = w * TAU;
    let go = span(0.1, 1.2, c.speed);
    let feet = walking_feet(c, [w, w + 0.5], [0.58, 0.58], [0.09, 0.09], 0.20, 0.30);
    let roll = (a - 1.8).cos() * go;
    stand(p, c, 0.05 + 0.03 * go * (a * 2.0).cos(), v3(0.05 * roll, 0.0, 0.04));
    p.set(J::Pelvis, rz(-0.06 * roll) * ry(-0.16 * a.cos() * go));
    legs(c.rig, p, feet, 0.5);
    // Out slowly, back quickly.
    let t = (c.clock * 0.62 + c.seed).fract();
    let pull = if t < 0.62 { smooth(t / 0.62) } else { 1.0 - smooth((t - 0.62) / 0.38) };
    // On somebody else's legs it stands up straighter and holds its work low and far out, or nobody would see its own seam.
    let sewn = c.shape == Shape::Whole && c.legs != c.kind;
    let stoop = if sewn { 0.30 } else { 0.80 };
    p.set(J::Torso, ry(-0.30 * pull + 0.08 * a.cos() * go) * rz(-0.09 * roll + 0.10 * pull) * rx(stoop - 0.12 * pull));
    // Follows the needle, then looks up at whoever is there.
    track(p, c, ry(-0.25 * pull) * rx(0.10 - 0.25 * pull), 0.65);
    let chest = p.rot * p.get(J::Torso);
    let work = if sewn { v3(0.80, 0.30, 0.25) } else { v3(0.70, 0.85, 0.30) };
    let drawn = v3(-0.92, 0.74, 0.05);
    reach(c.rig, p, LEFT, p.pos + chest * work, chest * v3(1.0, -0.4, -0.3));
    lay_hand(p, LEFT, chest * v3(0.5, 0.7, 0.4), chest * v3(-0.8, 0.2, -0.4));
    let at = work.lerp(drawn, pull) + v3(-0.14 * (1.0 - pull), 0.06, 0.0) + Vec3::Y * 0.14 * arch(pull);
    reach(c.rig, p, RIGHT, p.pos + chest * at, chest * v3(-1.0, -0.6, -0.4));
    lay_hand(p, RIGHT, chest * v3(0.2 - 0.6 * pull, 0.9, 0.3), chest * v3(0.6, 0.0, -0.8));
    face(p, c, 0.12 + 0.25 * pull, [0.45 - 0.35 * pull, 0.30]);
}
