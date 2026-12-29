//! The pose of one zombie or part of one, and what the posing functions know about it.

use crate::math::*;
use crate::rig::{ZombieRig, J, JN};
use glam::{Quat, Vec3};
use sev_sim::{AttackKind, Mind, Parts, Shape, ZombieKind};

/// A target pose in the piece's own frame: the floor under it, turned to its yaw.
#[derive(Clone, Debug)]
pub struct Pose {
    /// The topmost joint: the waist for bodies and legs, the shoulder, wrist or knuckles for the rest.
    pub pos: Vec3,
    pub rot: Quat,
    /// Each joint relative to its parent. The topmost joint of a loose limb is `rot` itself, so its own entry stays at rest.
    pub q: [Quat; JN],
    /// Squash and stretch about the floor.
    pub scale: Vec3,
    /// Multiplies how eagerly loose joints follow.
    pub stiff: f32,
    /// Stand the lowest point of the body this high above the floor, whatever `pos.y` says.
    pub floor: Option<f32>,
}

impl Default for Pose {
    fn default() -> Self {
        Pose { pos: Vec3::ZERO, rot: Quat::IDENTITY, q: [Quat::IDENTITY; JN], scale: Vec3::ONE, stiff: 1.0, floor: None }
    }
}

impl Pose {
    pub fn set(&mut self, j: J, q: Quat) {
        self.q[j as usize] = q;
    }
    pub fn get(&self, j: J) -> Quat {
        self.q[j as usize]
    }
    /// `k` of the way from this one to another, 0 to 1.
    pub fn towards(&mut self, other: &Pose, k: f32) {
        self.pos = self.pos.lerp(other.pos, k);
        self.rot = self.rot.slerp(other.rot, k);
        self.scale = self.scale.lerp(other.scale, k);
        for (q, to) in self.q.iter_mut().zip(&other.q) {
            *q = q.slerp(*to, k);
        }
        self.floor = match (self.floor, other.floor) {
            (Some(a), Some(b)) => Some(lerp(a, b, k)),
            (a, b) => a.or(b),
        };
    }
}

#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub rig: &'a ZombieRig,
    pub kind: ZombieKind,
    /// What it walks on: of another kind only under a whole one.
    pub legs: ZombieKind,
    pub shape: Shape,
    pub parts: Parts,
    pub mind: Mind,
    /// Own random number, 0 to 1.
    pub seed: f32,
    /// Seconds of the run plus the piece's phase: the clock the rules time hops and bursts with.
    pub clock: f32,
    /// Gait cycles walked so far, and the metres one cycle covers.
    pub walk: f32,
    pub stride: f32,
    pub speed: f32,
    /// Direction of travel and of the locked attack, relative to the facing.
    pub way: f32,
    pub turn: f32,
    /// Where the prey is, relative to the facing: yaw and pitch from the head.
    pub look_yaw: f32,
    pub look_pitch: f32,
    pub range: f32,
    /// What it attacked with last: getting over it does not say.
    pub last: Option<AttackKind>,
    /// Seconds since it last picked itself up.
    pub awake: f32,
    /// Height of a barrier underfoot.
    pub climb: f32,
    /// A hugger with somebody in its arms.
    pub carrying: bool,
    /// A Lobber with something in its hand.
    pub load: Option<Load>,
    /// Nodded off in the steam.
    pub dozing: bool,
    /// How far through waking with a start, 0 when not.
    pub stir: f32,
}

/// What a Lobber has picked up, or is picking up.
#[derive(Clone, Copy, Debug)]
pub struct Load {
    /// How far it has got with picking it up, 0 to 1.
    pub up: f32,
    /// Where that lay, in the frame of whoever picks it up.
    pub lay: Vec3,
}

impl Ctx<'_> {
    pub fn s(&self, rate: f32, offset: f32) -> f32 {
        (self.clock * rate + self.seed * 17.0 + offset).sin()
    }
    /// The hand it fights with: the right, if it still has it.
    pub fn fighting_side(&self) -> usize {
        if self.parts.has(Parts::ARM_R) {
            RIGHT
        } else {
            LEFT
        }
    }
}

pub const LEFT: usize = 0;
pub const RIGHT: usize = 1;

/// +1 for a left limb, -1 for a right one: towards the outside along X.
pub fn out(side: usize) -> f32 {
    if side == LEFT {
        1.0
    } else {
        -1.0
    }
}

pub fn arm_joints(side: usize) -> [J; 4] {
    if side == LEFT {
        [J::UpperL, J::ForeL, J::PalmL, J::FingersL]
    } else {
        [J::UpperR, J::ForeR, J::PalmR, J::FingersR]
    }
}
pub fn leg_joints(side: usize) -> [J; 3] {
    if side == LEFT {
        [J::ThighL, J::ShinL, J::FootL]
    } else {
        [J::ThighR, J::ShinR, J::FootR]
    }
}

/// An arm by its joints. `raise` lifts it forward, `spread` out to the side, `swing` turns it about the vertical, outwards and back.
pub fn arm(p: &mut Pose, side: usize, raise: f32, spread: f32, swing: f32, elbow: f32) {
    let s = out(side);
    let [upper, fore, ..] = arm_joints(side);
    p.set(upper, ry(s * swing) * rz(s * spread) * rx(-raise));
    p.set(fore, rx(-elbow));
}

/// `droop` lets the hand hang back from the wrist, `curl` closes the fingers.
pub fn hand(p: &mut Pose, side: usize, droop: f32, curl: f32) {
    let [_, _, palm, fingers] = arm_joints(side);
    p.set(palm, rx(droop));
    p.set(fingers, rz(-out(side) * curl));
}

/// One foot of a gait. `along` runs the way the body travels.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub along: f32,
    pub up: f32,
    /// Toe down is positive.
    pub pitch: f32,
}

/// A foot at `phase` of its cycle. While it is down it goes back exactly as fast as the body goes forward, so it stays where it was put.
pub fn step(phase: f32, duty: f32, stride: f32, lift: f32) -> Step {
    let p = phase.rem_euclid(1.0);
    let half = duty * stride * 0.5;
    if p < duty {
        let u = p / duty;
        let roll = ramp(0.7, 1.0, u);
        Step { along: half * (1.0 - 2.0 * u), up: 0.0, pitch: roll * 0.55 - (1.0 - ramp(0.0, 0.18, u)) * 0.25 }
    } else {
        let u = (p - duty) / (1.0 - duty);
        let k = lerp(u, smooth(u), 0.85);
        let up = lift * (u * std::f32::consts::PI).sin().max(0.0).powf(0.8);
        Step { along: lerp(-half, half, k), up, pitch: 0.55 + lift * arch(u) - 0.80 * ramp(0.1, 1.0, u) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Foot {
    /// Point on the floor under the ankle, in the piece's frame.
    pub at: Vec3,
    pub pitch: f32,
    pub yaw: f32,
}

/// Extra height the ankle needs so that a tipped foot rests on its toe or heel.
pub fn tip_lift(pitch: f32, ankle: f32, toe: f32) -> f32 {
    let (s, c) = pitch.sin_cos();
    let z = if pitch > 0.0 { toe } else { -0.1 };
    (ankle * c + z * s - ankle).max(0.0)
}

/// Bends both legs so that the feet get where they are wanted. The pelvis must be posed first.
pub fn legs(rig: &ZombieRig, p: &mut Pose, feet: [Foot; 2], knees_out: f32) {
    let hips = p.rot * p.get(J::Pelvis);
    for side in [LEFT, RIGHT] {
        let [thigh, shin, foot] = leg_joints(side);
        let f = feet[side];
        let from = p.pos + hips * rig.at(thigh);
        let to = f.at + Vec3::Y * (rig.ankle + tip_lift(f.pitch, rig.ankle, rig.toe[side]));
        let hinge = ry(f.yaw) * Vec3::X + hips * v3(0.6, 0.0, -out(side) * knees_out);
        let bent = rig.leg[side].bend(from, to, hinge);
        p.set(thigh, hips.conjugate() * bent.first);
        p.set(shin, bent.first.conjugate() * bent.second);
        p.set(foot, bent.second.conjugate() * ry(f.yaw) * rx(f.pitch));
    }
}

/// Bends an arm so that the wrist gets to `to`. The torso must be posed first.
pub fn reach(rig: &ZombieRig, p: &mut Pose, side: usize, to: Vec3, pole: Vec3) {
    let chest = p.rot * p.get(J::Torso);
    let [upper, fore, ..] = arm_joints(side);
    let from = p.pos + chest * rig.at(upper);
    let bent = rig.arm[side].solve(from, to, pole);
    p.set(upper, chest.conjugate() * bent.first);
    p.set(fore, bent.first.conjugate() * bent.second);
}

/// Turns the hand of a reaching arm: which way the fingers point, and which way the palm faces, in the piece's frame.
pub fn lay_hand(p: &mut Pose, side: usize, fingers: Vec3, palm: Vec3) {
    let [upper, fore, wrist, _] = arm_joints(side);
    let arm = p.rot * p.get(J::Torso) * p.get(upper) * p.get(fore);
    // The palm of a hanging hand faces the body: -X on the left, +X on the right.
    p.set(wrist, arm.conjugate() * hang(fingers, palm * -out(side)));
}

/// `gape` opens the jaw, `lids` closes the eyes: 0 as modelled, 1 shut.
pub fn face(p: &mut Pose, c: &Ctx, gape: f32, lids: [f32; 2]) {
    // A blink, sometimes two, every few seconds.
    let period = 2.6 + c.seed * 2.2;
    let t = (c.clock + c.seed * 9.0).rem_euclid(period);
    let blink = arch(span(0.0, 0.16, t)).max(arch(span(0.24, 0.38, t)) * f32::from(u8::from(c.seed > 0.5)));
    let shut = |k: f32| rx(k.max(blink).clamp(-0.4, 1.0) * 1.25);
    p.set(J::LidL, shut(lids[0]));
    p.set(J::LidR, shut(lids[1]));
    p.set(J::Jaw, rx(gape.clamp(0.0, 1.0) * 0.6));
}

/// Head towards the prey on top of `base`, whatever the chest is doing.
pub fn track(p: &mut Pose, c: &Ctx, base: Quat, amount: f32) {
    let chest = p.rot * p.get(J::Torso);
    let yaw = c.look_yaw.clamp(-1.9, 1.9) * amount;
    let want = ry(yaw) * rx(-c.look_pitch.clamp(-0.5, 0.7) * amount);
    // Only so far as a neck goes.
    let local = log(chest.conjugate() * want).clamp_length_max(1.25);
    p.set(J::Head, exp(local) * base);
}

/// Keeps the volume while changing the height.
pub fn squash(y: f32) -> Vec3 {
    let w = 1.0 / y.max(0.2).sqrt();
    v3(w, y, w)
}
