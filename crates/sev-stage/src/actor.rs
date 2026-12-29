//! One zombie, or one part of one, as it is being shown: blends between poses, loose joints, tumbling, and staying itself through a cut.

use crate::finale;
use crate::homing::{Fit, Homing};
use crate::leg;
use crate::math::*;
use crate::paint;
use crate::pose::{arm_joints, leg_joints, Ctx, Load, Pose, LEFT, RIGHT};
use crate::rig::{cap_has_rag, cap_shows, halves, parent, part_of, root_joint, ZombieRig, ABOVE, CAP_N, J, JN};
use crate::zombie;
use glam::{Mat4, Quat, Vec2, Vec3};
use sev_render::{Instance, Scene};
use sev_sim::{AttackKind, Mind, Parts, Piece, PieceId, Shape, ZombieKind};

/// How long both halves hang in the moment of a cut before they fly.
pub const HIT_STOP: f32 = 0.055;

/// What there is to know about the surroundings.
pub struct Around<'a> {
    pub dt: f32,
    /// Seconds of the run, and what they were in the last picture: the clock may have stood still since.
    pub clock: f32,
    pub clock_before: f32,
    /// The hunted, where they are shown.
    pub prey: &'a [Vec3],
    pub climb: f32,
    /// It has somebody in its arms.
    pub carrying: bool,
    /// A Lobber: how far it has got with picking something up, 0 to 1, and the middle of that as it is shown.
    pub load: Option<(f32, Vec3)>,
    /// It is in a Lobber's hand itself, or about to be.
    pub hand: Option<Grip>,
    /// The night is over: seconds since this one gave up.
    pub rest: Option<f32>,
    /// Standing about in the steam with nobody near: it has nodded off.
    pub dozing: bool,
}

/// A Lobber's hand round something.
#[derive(Clone, Copy, Debug)]
pub struct Grip {
    /// The middle of its fist, and how that is turned.
    pub at: Vec3,
    pub turn: Quat,
    /// How far it has got with picking up what it holds, 0 to 1.
    pub up: f32,
}

/// When in the picking up a hand is at what lies there, and when that is firmly in it.
const TAKEN: (f32, f32) = (0.38, 0.60);

/// Something in a Lobber's hand: how it lay as it was taken.
#[derive(Clone, Copy, Debug)]
struct Grasp {
    pos: Vec3,
    rot: Quat,
    /// How it was turned in the last picture.
    was: Quat,
}

/// How fast something turns about the fist it is in at the most, in radians a second: a whole arm has weight, however quickly a wrist turns over.
const SWIVELS: f32 = 18.0;

/// Something in the air.
#[derive(Clone, Copy, Debug)]
struct Flight {
    age: f32,
    /// How far off its way it was as it left the hand, and how it was turned.
    off: Vec3,
    rot: Quat,
    /// What it turns about.
    over: Vec3,
}

/// How something is turned in a hand: across the palm like a stick, its lower end where the thumb is.
fn in_hand() -> Quat {
    rx(-std::f32::consts::FRAC_PI_2)
}

/// Seconds after leaving the hand that it is on the way the rules have for it.
pub const ON_ITS_WAY: f32 = 0.1;
/// How often it turns over in the air.
const TURNS: f32 = 1.6;

/// Something that happened to a body this frame that is worth seeing or hearing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Thud {
    Landed {
        at: Vec3,
        speed: f32,
    },
    /// A foot, elbow or knuckle came down.
    Step {
        at: Vec3,
        weight: f32,
    },
    /// A single leg off the floor, and one that has come to lie on it.
    Hop {
        at: Vec3,
    },
    Flop {
        at: Vec3,
        weight: f32,
    },
    /// Thrown: out of the hand, and down.
    Flies {
        at: Vec3,
    },
    CameDown {
        at: Vec3,
    },
}

/// A tumble: flies, spins, bounces, comes to rest the way the piece likes to lie.
#[derive(Clone, Copy, Debug)]
struct Body {
    centre: Vec3,
    fall: f32,
    spin: Vec3,
    /// Centre of the body from its topmost joint, in that joint's frame.
    mid: Vec3,
    off: Vec2,
    down: bool,
}

pub struct Actor {
    pub id: PieceId,
    pub origin: PieceId,
    pub kind: ZombieKind,
    /// What it walks on.
    pub legs: ZombieKind,
    pub shape: Shape,
    pub parts: Parts,
    pub seen: u32,
    /// Where its shapes stand in the last picture's instances.
    pub drawn: std::ops::Range<usize>,
    /// The topmost joint as shown, in the world.
    pub pos: Vec3,
    pub rot: Quat,
    q: [Quat; JN],
    spin: [Vec3; JN],
    /// Every joint as shown, in the world.
    pub at: [Vec3; JN],
    pub turn: [Quat; JN],
    scale: Vec3,
    sink: Vec3,

    off_pos: Vec3,
    off_rot: Vec3,
    off_q: [Vec3; JN],
    /// What each joint was asked for last frame.
    asked: [Quat; JN],
    blend: f32,
    blend_len: f32,

    key: (u8, Option<AttackKind>, Shape),
    mind_t: f32,
    walk: f32,
    last: Vec2,
    last_yaw: f32,
    speed: f32,
    way: f32,
    turning: f32,
    drift: Vec3,
    awake: f32,
    body: Option<Body>,
    pub freeze: f32,
    /// Eases towards see-through while this body hides the player's own samurai.
    pub fade: f32,
    /// How far it has stepped back into the dark beside a samurai.
    pub hush: f32,
    pub dozing: bool,
    /// Seconds it has been nodding, and what is left of the start it wakes with.
    dozed: f32,
    stir: f32,
    pub flash: f32,
    shove: Option<Shove>,
    /// Where it stood and which way it aimed when it committed: the floor shape stays there.
    pub mark: Vec2,
    pub mark_aim: f32,
    /// What it attacked with last.
    attack: Option<AttackKind>,
    /// Metres of a crooked way behind it, and whether it has hurt somebody on it: then nobody has to fear the rest.
    ran: f32,
    pub spent: bool,
    fresh: bool,
    /// Seconds since it was last cut, and since each end face was.
    pub since_cut: f32,
    cap_age: [f32; CAP_N],
    /// How it lies down at the end of the night.
    bed: finale::Way,
    join: Option<Join>,
    /// Put together and not yet up, as the rules have it: it met standing and does not flop down again.
    mended: bool,
    /// The rules have it on its way home and on its feet. Whether it is to perk up in the next picture, for having just set out.
    homeward: bool,
    perks: bool,
    /// For how long it has got nowhere.
    stands: f32,
    /// Shown running home, or only just not any more.
    home: Option<Homing>,
    /// Limbs that are being put on as it walks.
    fits: Vec<Fit>,
    /// What the last picture's floor has of its attack.
    pub signs: std::ops::Range<usize>,
    grasp: Option<Grasp>,
    flight: Option<Flight>,
    /// Where what it picks up lay, in the world. `None` while it has nothing in its hand.
    took: Option<Vec3>,
}

/// Somebody ran into it.
struct Shove {
    t: f32,
    way: Vec3,
    much: f32,
    /// How much of it is shown.
    lean: f32,
    step: f32,
}

/// Seconds until a shoulder is forgotten.
const SHOVED: f32 = 0.42;

/// Two halves on their way to being one.
struct Join {
    t: f32,
    /// Where every joint of either half was when the rules made them one.
    at: [Vec3; JN],
    turn: [Quat; JN],
    had: Parts,
}

/// No piece gets this far in one frame by moving.
const PUT_ELSEWHERE: f32 = 6.0;

/// Whoever waits beside its home or is stuck gets nowhere: slower than this for so long, and it looks like any other until it moves on.
const STANDS: (f32, f32) = (1.0, 0.3);

/// Seconds from two halves to one.
pub const JOIN_TIME: f32 = 0.48;

/// The state of whoever has given up for the night.
const RESTING: u8 = 7;
const DOZING: u8 = 12;
const STIRRING: u8 = 13;
/// The state of whatever a Lobber has thrown.
const THROWN: u8 = 11;
/// How long the start lasts that a dozing zombie wakes with.
const STIR: f32 = 0.55;
/// Seconds after giving up that the seat meets the floor.
const SEATED: f32 = 1.15;

/// Longer ago than anything here cares about.
const LONG_AGO: f32 = 9.0;

fn key_of(p: &Piece) -> (u8, Option<AttackKind>, Shape) {
    let (k, a) = match p.mind {
        Mind::Arrive { .. } => (0, None),
        Mind::Roam => (1, None),
        Mind::Tumble { .. } => (2, None),
        Mind::Tripped { .. } => (3, None),
        Mind::WindUp { attack, .. } => (4, Some(attack)),
        Mind::Strike { attack, .. } => (5, Some(attack)),
        Mind::Recover { .. } => (6, None),
        Mind::Held { .. } => (8, None),
        Mind::Drum { .. } => (9, None),
        Mind::Away { .. } => (10, None),
        Mind::Thrown { .. } => (THROWN, None),
    };
    (k, a, p.shape)
}

fn mind_time(m: &Mind) -> f32 {
    match *m {
        Mind::Roam | Mind::Held { .. } => 0.0,
        Mind::Drum { t }
        | Mind::Away { t, .. }
        | Mind::Thrown { t, .. }
        | Mind::Arrive { t }
        | Mind::Tumble { t, .. }
        | Mind::Tripped { t, .. }
        | Mind::WindUp { t, .. }
        | Mind::Strike { t, .. }
        | Mind::Recover { t, .. } => t,
    }
}

/// How eagerly a joint follows its pose, how much it overshoots, how far behind it may get. `None` follows exactly.
fn looseness(j: usize) -> Option<(f32, f32, f32)> {
    const TORSO: usize = J::Torso as usize;
    const HEAD: usize = J::Head as usize;
    const JAW: usize = J::Jaw as usize;
    match j {
        TORSO => Some((24.0, 0.62, 0.9)),
        HEAD => Some((13.0, 0.34, 0.9)),
        JAW => Some((22.0, 0.22, 0.5)),
        12 | 16 => Some((17.0, 0.42, 1.3)),
        13 | 17 => Some((17.0, 0.36, 1.2)),
        14 | 18 => Some((15.0, 0.26, 1.0)),
        15 | 19 => Some((18.0, 0.24, 0.8)),
        _ => None,
    }
}

/// Which way a joint's own bone runs from it, for swinging it about.
fn bone(j: usize) -> Vec3 {
    if j == J::Torso as usize || j == J::Head as usize {
        Vec3::Y
    } else {
        Vec3::NEG_Y
    }
}

impl Actor {
    pub fn new(p: &Piece) -> Actor {
        Actor {
            id: p.id,
            origin: p.origin,
            kind: p.kind,
            legs: halves(p).1,
            shape: p.shape,
            parts: p.parts,
            seen: 0,
            drawn: 0..0,
            pos: flat(p.pos),
            rot: Quat::IDENTITY,
            q: [Quat::IDENTITY; JN],
            spin: [Vec3::ZERO; JN],
            at: [flat(p.pos); JN],
            turn: [Quat::IDENTITY; JN],
            scale: Vec3::ONE,
            sink: Vec3::ZERO,
            off_pos: Vec3::ZERO,
            off_rot: Vec3::ZERO,
            off_q: [Vec3::ZERO; JN],
            asked: [Quat::IDENTITY; JN],
            blend: 1.0,
            blend_len: 0.1,
            key: key_of(p),
            mind_t: mind_time(&p.mind),
            walk: p.phase * 3.0,
            last: p.pos,
            last_yaw: p.yaw,
            speed: 0.0,
            way: 0.0,
            turning: 0.0,
            drift: Vec3::ZERO,
            awake: 9.0,
            body: None,
            freeze: 0.0,
            flash: 0.0,
            shove: None,
            fade: 0.0,
            hush: 0.0,
            dozing: false,
            dozed: 0.0,
            stir: 0.0,
            mark: p.pos,
            mark_aim: p.aim,
            attack: None,
            ran: f32::MAX,
            spent: false,
            fresh: true,
            since_cut: LONG_AGO,
            cap_age: [LONG_AGO; CAP_N],
            bed: finale::Way::Sit,
            join: None,
            mended: false,
            homeward: false,
            perks: false,
            stands: 0.0,
            home: None,
            fits: Vec::new(),
            signs: 0..0,
            grasp: None,
            flight: None,
            took: None,
        }
    }

    /// `p` made of these two: it starts where each of them lay, and they stand up into each other.
    pub fn joined(a: &Actor, b: &Actor, p: &Piece) -> Actor {
        let mut n = Actor::new(p);
        let (mut at, mut turn) = ([Vec3::ZERO; JN], [Quat::IDENTITY; JN]);
        let had = a.parts.with(b.parts);
        for j in 0..JN {
            let from = if a.parts.any(part_of(j)) { a } else { b };
            (at[j], turn[j]) = (from.at[j], from.turn[j]);
        }
        n.fade = a.fade.max(b.fade);
        n.mended = p.shape == Shape::Whole;
        n.join = Some(Join { t: 0.0, at, turn, had });
        n
    }

    /// A part of `whole` that has just become a piece of its own: it starts exactly where and how it was.
    pub fn parted(whole: &Actor, p: &Piece) -> Actor {
        let mut a = Actor::new(p);
        a.pos = whole.pos;
        a.fade = whole.fade;
        a.rot = whole.rot;
        a.q = whole.q;
        a.spin = whole.spin;
        a.asked = whole.asked;
        a.at = whole.at;
        a.turn = whole.turn;
        a.scale = whole.scale;
        a.sink = whole.sink;
        a.drift = whole.drift;
        a.walk = whole.walk;
        a.last_yaw = whole.last_yaw;
        a.last = whole.last;
        a.speed = whole.speed;
        a.way = whole.way;
        a.fresh = false;
        a.cap_age = whole.cap_age;
        a.parts = whole.parts;
        a.shape = whole.shape;
        a.fits = whole.fits.clone();
        let laid_over = whole.home.is_some() || !whole.fits.is_empty();
        a.keep(p);
        if laid_over {
            a.stay_as_shown();
        }
        a
    }

    /// Whether it is on its way home by the rules. True if it has only now set out.
    pub fn bound_for_home(&mut self, now: bool) -> bool {
        let sets_out = now && !self.homeward;
        self.homeward = now;
        if sets_out {
            self.stands = 0.0;
        }
        sets_out
    }

    /// It is seen to set out.
    pub fn perk_up(&mut self) {
        self.perks = true;
    }

    /// Whether it is perking up at this moment, as it sets out.
    #[cfg(test)]
    pub fn perked(&self) -> bool {
        self.home.as_ref().is_some_and(|h| h.scale != Vec3::ONE)
    }

    /// Whether it is shown running home.
    pub fn is_homing(&self) -> bool {
        self.home.as_ref().is_some_and(|h| h.on)
    }

    /// It has got more on it and goes on with whatever it was at. `limbs` come from where they were.
    pub fn take_on(&mut self, p: &Piece, limbs: Vec<Fit>) {
        for j in (0..JN).filter(|&j| p.parts.any(part_of(j)) && !self.parts.any(part_of(j))) {
            (self.q[j], self.asked[j]) = (Quat::IDENTITY, Quat::IDENTITY);
            (self.spin[j], self.off_q[j]) = (Vec3::ZERO, Vec3::ZERO);
        }
        self.parts = p.parts;
        self.fits.extend(limbs);
    }

    /// Whatever was laid over what it does counts from here on as its own doing.
    fn stay_as_shown(&mut self) {
        if let Some(h) = self.home.take() {
            self.scale = h.scale;
        }
        let root = root_joint(self.parts);
        for j in self.joints() {
            self.q[j] = match parent(j).filter(|&up| j != root && self.parts.any(part_of(up))) {
                Some(up) => (self.turn[up].conjugate() * self.turn[j]).normalize(),
                None if j == root && self.shape != Shape::Whole => Quat::IDENTITY,
                None => self.q[j],
            };
            (self.asked[j], self.spin[j]) = (self.q[j], Vec3::ZERO);
        }
        if self.shape != Shape::Whole {
            (self.pos, self.rot) = (self.at[root], self.turn[root]);
        }
    }

    /// Where it has just bounced off something, and the direction from there into that. Called once a frame with the points of the crooked way it is
    /// on and how many metres of it are behind it.
    pub fn bounced(&mut self, way: Option<(&[Vec2], f32)>) -> Option<(Vec2, Vec2)> {
        let was = std::mem::replace(&mut self.ran, way.map_or(f32::MAX, |w| w.1));
        let (points, gone) = way?;
        // Winding up for the next one.
        self.spent &= self.key.0 != 4;
        let mut along = 0.0;
        let mut hit = None;
        for w in points.windows(3) {
            along += w[0].distance(w[1]);
            if was < along && along <= gone {
                let into = (w[1] - w[0]).normalize_or_zero() - (w[2] - w[1]).normalize_or_zero();
                hit = Some((w[1], into.normalize_or_zero()));
            }
        }
        hit
    }

    /// Take on a smaller mask without moving anything that is left.
    pub fn keep(&mut self, p: &Piece) {
        if self.home.is_some() {
            self.stay_as_shown();
        }
        self.fits = self.fits.iter().filter_map(|f| f.with(p.parts)).collect();
        let root = root_joint(p.parts);
        let limb = p.shape != Shape::Whole;
        if limb {
            self.pos = self.at[root];
            self.rot = self.turn[root];
            self.q[root] = Quat::IDENTITY;
            self.spin[root] = Vec3::ZERO;
        }
        // Only the face just made is fresh: old cuts stay dull.
        for (n, age) in self.cap_age.iter_mut().enumerate() {
            if cap_shows(n, p.parts) && !cap_shows(n, self.parts) {
                *age = 0.0;
            }
        }
        self.since_cut = 0.0;
        self.parts = p.parts;
        self.shape = p.shape;
        self.freeze = HIT_STOP;
        self.flash = 1.0;
        // The cut starts a new state whatever the mind said before.
        self.key = (u8::MAX, None, p.shape);
        self.body = None;
    }

    /// By the shoulder of somebody, that way.
    pub fn shoved(&mut self, way: Vec3, much: f32) {
        let (lean, step) = self.shove.as_ref().map_or((0.0, 0.0), |s| (s.lean, s.step));
        self.shove = Some(Shove { t: 0.0, way, much, lean, step });
    }

    /// Leans away and catches itself with a step, and nothing else about it changes: what it is about to do has to be as plain as before.
    fn give(&mut self, p: &Piece, rig: &ZombieRig, dt: f32, resting: bool, pose: &mut Pose) {
        let Some(s) = &mut self.shove else { return };
        s.t += dt;
        let steady = match p.mind {
            _ if resting => 0.0,
            Mind::Roam => 1.0,
            Mind::Recover { .. } => 0.6,
            Mind::WindUp { .. } => 0.35,
            Mind::Arrive { .. } => 0.3,
            _ => 0.0,
        };
        let build = match p.kind {
            // As good as a wall.
            ZombieKind::Rammer => 0.2,
            ZombieKind::Sprinter => 1.15,
            _ => 1.0,
        };
        let (t, much) = (s.t, s.much * steady * build);
        let goal = much * ramp(0.0, 0.09, t) * (1.0 - ramp(0.17, SHOVED, t));
        s.lean += (goal - s.lean).clamp(-14.0 * dt, 14.0 * dt);
        let walks = steady == 1.0 && p.kind != ZombieKind::Rammer && matches!(p.shape, Shape::Whole | Shape::Legs) && self.awake > 0.8;
        let far = if walks { much.min(1.2) * (ramp(0.02, 0.15, t) - ramp(0.24, SHOVED, t)) } else { 0.0 };
        s.step += (far - s.step).clamp(-14.0 * dt, 14.0 * dt);
        let lift = if walks { arch(span(0.02, 0.15, t)) + arch(span(0.24, SHOVED, t)) } else { 0.0 };
        let (lean, step) = (s.lean, s.step);
        let way = ry(-p.yaw) * s.way;
        if t > SHOVED && lean <= 0.0 && step <= 0.0 {
            self.shove = None;
            return;
        }
        let tip = |much: f32| exp(Vec3::Y.cross(way) * much);
        let about = |q: Quat, by: Quat| pose.rot.conjugate() * by * pose.rot * q;
        match p.shape {
            Shape::Upper => {
                pose.rot = tip(0.20 * lean) * pose.rot;
                pose.pos += way * (0.08 * lean);
            }
            Shape::Whole | Shape::Legs => {
                let hips = pose.rot * pose.get(J::Pelvis);
                // Where each foot is, and how the knee over it folds.
                let feet = [LEFT, RIGHT].map(|side| {
                    let [thigh, shin, foot] = leg_joints(side);
                    let first = hips * pose.get(thigh);
                    let second = first * pose.get(shin);
                    let bent = Bent { first, second };
                    (rig.leg[side].end(pose.pos + hips * rig.at(thigh), &bent), first * Vec3::X, second * pose.get(foot))
                });
                let (torso, pelvis) = (about(pose.get(J::Torso), tip(0.36 * lean)), about(pose.get(J::Pelvis), tip(0.12 * lean)));
                if p.shape == Shape::Whole {
                    pose.set(J::Torso, torso);
                }
                pose.set(J::Pelvis, pelvis);
                pose.pos += way * (0.11 * lean) - Vec3::Y * (0.03 * lean);
                let hips = pose.rot * pelvis;
                let outer = if way.x > 0.0 { LEFT } else { RIGHT };
                for side in [LEFT, RIGHT] {
                    let [thigh, shin, foot] = leg_joints(side);
                    let (mut to, hinge, sole) = feet[side];
                    if side == outer {
                        to += way * (0.30 * step) + Vec3::Y * (0.07 * lift * much.min(1.0));
                    }
                    let bent = rig.leg[side].bend(pose.pos + hips * rig.at(thigh), to, hinge);
                    pose.set(thigh, hips.conjugate() * bent.first);
                    pose.set(shin, bent.first.conjugate() * bent.second);
                    pose.set(foot, bent.second.conjugate() * sole);
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, p: &Piece, rig: &ZombieRig, around: &Around, thuds: &mut Vec<Thud>) {
        let dt = around.dt;
        self.flash = (self.flash - dt / 0.10).max(0.0);
        self.since_cut += dt;
        for age in &mut self.cap_age {
            *age += dt;
        }
        if matches!(p.mind, Mind::WindUp { .. }) {
            self.mark = p.pos;
            self.mark_aim = p.aim;
        } else if let Mind::Strike { t, .. } = p.mind {
            if self.key.0 != 4 && self.key.0 != 5 {
                // Never saw it wind up: work out where it must have been.
                self.mark = p.pos - p.vel * t;
                self.mark_aim = p.aim;
            }
            // Whoever is shouldered aside takes their blow along, and its mark with it. A line and a circle that were announced stay on the floor.
            self.mark = sev_sim::mind::struck_from(p, self.mark);
        }
        if let Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } = p.mind {
            self.attack = Some(attack);
        }
        if !matches!(p.mind, Mind::Roam) {
            if self.home.is_some() {
                self.stay_as_shown();
            }
            self.fits.iter_mut().for_each(|f| f.hurry = true);
        }
        if self.freeze > 0.0 && !self.fresh {
            self.freeze -= dt;
            self.last = p.pos;
            if self.freeze > 0.0 {
                return;
            }
        }

        // As it lay in the last picture, before anything of this one.
        self.grasp = around.hand.map(|_| self.grasp.unwrap_or(Grasp { pos: self.pos, rot: self.rot, was: self.rot }));
        self.took = around.load.map(|l| self.took.unwrap_or(l.1));

        // How it has moved.
        let step = p.pos - self.last;
        self.last = p.pos;
        let went = step.length();
        let jumped = went > 1.5;
        if went > PUT_ELSEWHERE {
            // In at a gate from the far side: nothing of where it was comes with it.
            (self.fresh, self.body, self.join, self.home) = (true, None, None, None);
            (self.spin, self.drift) = ([Vec3::ZERO; JN], Vec3::ZERO);
        }
        let turned = if dt > 0.0 { wrap(p.yaw - self.last_yaw) / dt } else { 0.0 };
        if dt > 0.0 {
            let speed = if jumped { 0.0 } else { p.vel.length().min(went / dt + 0.5) };
            self.speed += (speed - self.speed) * chase(14.0, dt);
            if went > 0.15 * dt && !jumped {
                let way = wrap(step.x.atan2(step.y) - p.yaw);
                self.way = wrap(self.way + wrap(way - self.way) * chase(12.0, dt));
            }
            self.turning += (turned - self.turning) * chase(8.0, dt);
        }
        // The rules may face a piece another way from one tick to the next.
        let whipped = wrap(p.yaw - self.last_yaw).abs() > 0.45;
        self.last_yaw = p.yaw;
        (self.kind, self.legs) = halves(p);
        let stride = zombie::stride(p.shape, self.legs, self.speed);
        let before = self.walk;
        if !jumped {
            self.walk += went / stride;
        }
        // Waking with a start, but never over anything the rules are doing with it.
        let roaming = around.rest.is_none() && matches!(p.mind, Mind::Roam);
        self.dozing = around.dozing && roaming;
        if self.dozing {
            (self.dozed, self.stir) = (self.dozed + dt, 0.0);
        } else {
            if self.dozed > 0.5 && roaming {
                self.stir = STIR;
            }
            self.dozed = 0.0;
            self.stir = if roaming { (self.stir - dt).max(0.0) } else { 0.0 };
        }
        if self.legs == ZombieKind::Sprinter && p.shape == Shape::Whole && roaming && !self.dozing {
            // Even standing still it keeps jogging on the spot.
            self.walk += zombie::on_the_spot(self.speed) * 2.4 * dt;
        }

        // A change of state blends out whatever the difference is.
        let key = match key_of(p) {
            _ if around.rest.is_some() => (RESTING, None, p.shape),
            _ if self.dozing => (DOZING, None, p.shape),
            _ if self.stir > 0.0 => (STIRRING, None, p.shape),
            key => key,
        };
        let t = around.rest.unwrap_or(mind_time(&p.mind));
        let changed = key != self.key || t + 0.05 < self.mind_t || whipped;
        let was = self.key.0;
        self.key = key;
        self.mind_t = t;
        if key.0 == RESTING && was != RESTING {
            self.bed = finale::way(hash(p.id), was == 3);
        }
        if key.0 == 2 || key.0 == 3 {
            self.awake = 0.0;
        } else {
            self.awake += dt;
        }

        let frame = ry(p.yaw);
        let prey = around.prey.get(p.target as usize).or(around.prey.first()).copied().unwrap_or(flat(p.pos) + frame * v3(0.0, 1.0, 5.0));
        let to = prey - flat(p.pos);
        let range = Vec2::new(to.x, to.z).length();
        let high = if matches!(p.shape, Shape::Whole) { 1.45 } else { 0.4 };
        self.mended &= matches!(p.mind, Mind::Tripped { .. });
        let ctx = Ctx {
            rig,
            kind: p.kind,
            legs: self.legs,
            shape: p.shape,
            parts: p.parts,
            // Limbs lie as they do after a fall.
            mind: match around.rest {
                Some(_) => Mind::Tumble { t: 0.0, total: 1.0 },
                None if self.mended => Mind::Roam,
                None => p.mind,
            },
            seed: p.phase,
            clock: around.clock + p.phase * 7.0,
            walk: self.walk,
            stride,
            speed: self.speed,
            way: self.way,
            turn: self.turning,
            look_yaw: wrap(to.x.atan2(to.z) - p.yaw),
            look_pitch: (to.y + 1.2 - high).atan2(range.max(0.5)),
            range,
            last: self.attack,
            awake: self.awake,
            climb: around.climb,
            carrying: around.carrying,
            load: around.load.zip(self.took).map(|((up, _), at)| Load { up, lay: frame.conjugate() * (at - flat(p.pos)) }),
            dozing: self.dozing,
            stir: if self.stir > 0.0 { 1.0 - self.stir / STIR } else { 0.0 },
        };
        let mut pose = Pose::default();
        match around.rest {
            Some(t) => finale::pose(&ctx, self.bed, t, &mut pose),
            None => zombie::pose(&ctx, &mut pose),
        }
        self.give(p, rig, dt, around.rest.is_some(), &mut pose);
        let mut goal_pos = flat(p.pos) + Vec3::Y * p.y + frame * pose.pos;
        let goal_rot = frame * pose.rot;
        if let Some(lift) = pose.floor {
            goal_pos.y += lift + p.y - self.lowest(rig, goal_pos, goal_rot, &pose.q);
        }

        // Halves that are still coming together do not go head over heels as well.
        let tumbling = matches!(p.mind, Mind::Tumble { .. }) && !self.upright(p) && self.join.is_none();
        if !matches!(p.mind, Mind::Thrown { .. }) && self.flight.take().is_some() {
            thuds.push(Thud::CameDown { at: flat(p.pos) });
        }
        if self.fresh {
            self.fresh = false;
            (self.pos, self.rot, self.q, self.scale) = (goal_pos, goal_rot, pose.q, pose.scale);
            self.asked = pose.q;
            self.blend = 1.0;
            // Where the joints are, for a tumble that starts from here.
            for j in (0..JN).filter(|&j| p.parts.any(part_of(j))) {
                self.place(rig, j);
            }
        } else if changed {
            self.blend = 0.0;
            self.blend_len = match key.0 {
                RESTING if matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs) => 0.40,
                RESTING => 0.70 + 0.5 * hash(p.id),
                DOZING => 0.7,
                STIRRING => 0.08,
                _ if was == 2 || was == 3 => 0.32,
                _ if was == u8::MAX => 0.30,
                5 if matches!(key.1, Some(AttackKind::Dash | AttackKind::LegCharge | AttackKind::Hop | AttackKind::Ram)) => 0.13,
                5 => 0.07,
                _ if whipped => 0.20,
                6 if p.kind == ZombieKind::Sprinter => 0.18,
                6 => 0.12,
                _ => 0.12,
            };
            // Carry on with last frame's movement while blending.
            let carried = self.pos + flat(step);
            self.off_pos = carried - goal_pos;
            self.off_rot = log(self.rot * goal_rot.conjugate());
            for j in self.joints() {
                // A loose joint is already somewhere on its way: what blends is where it is going.
                let from = if looseness(j).is_none() || was == 2 || was == u8::MAX { self.q[j] } else { self.asked[j] };
                self.off_q[j] = log(from * pose.q[j].conjugate());
            }
        }
        if tumbling && (changed || self.body.is_none()) {
            self.launch(p);
        } else if !tumbling {
            self.body = None;
        }

        self.blend += dt;
        let k = 1.0 - smooth(self.blend / self.blend_len);
        let old = self.pos;
        // A knock squashes; a tumbling body gets over it in its own time.
        let rate = if self.body.is_some() || dt <= 0.0 { chase(16.0, dt) } else { chase(40.0, dt).max(1.0 - k) };
        self.scale = self.scale.lerp(pose.scale, rate);

        if let Mind::Tumble { t, total } = p.mind {
            if self.body.is_some() {
                self.tumble(p, rig, t / total.max(0.1), goal_pos, goal_rot, &pose, around, thuds);
                if dt > 0.0 {
                    self.drift = (self.pos - old) / dt;
                }
                self.put_on(rig, dt);
                return;
            }
        }
        self.pos = goal_pos + self.off_pos * k;
        self.rot = (exp(self.off_rot * k) * goal_rot).normalize();
        let held_by = self.held_by(rig);
        if let (Some(hand), Some(lay)) = (&around.hand, &mut self.grasp) {
            let k = ramp(TAKEN.0, TAKEN.1, hand.up);
            let turn = lay.was.rotate_towards(lay.rot.slerp(hand.turn * in_hand(), k), SWIVELS * dt).normalize();
            lay.was = turn;
            let to = hand.at - turn * held_by;
            (self.pos, self.rot) = (lay.pos.lerp(to, k), turn);
        }
        let on_its_way = match p.mind {
            Mind::Thrown { t, total } => Some(self.fly(p, t, total, dt, thuds)),
            _ => None,
        };
        // Whoever has it in the hand or has thrown it says how it is turned, down to the topmost bone.
        let stiff = (around.hand.is_some() || on_its_way.is_some()).then(|| root_joint(self.parts));
        let drift = if dt > 0.0 && !jumped { ((self.pos - old) / dt).clamp_length_max(20.0) } else { self.drift };
        let push = if dt > 0.0 { ((drift - self.drift) / dt).clamp_length_max(90.0) } else { Vec3::ZERO };
        self.drift = drift;
        for j in self.joints() {
            let goal = (exp(self.off_q[j] * k) * pose.q[j]).normalize();
            self.asked[j] = goal;
            if stiff == Some(j) {
                (self.q[j], self.spin[j]) = (Quat::IDENTITY, Vec3::ZERO);
                self.place(rig, j);
                continue;
            }
            match looseness(j) {
                Some((omega, zeta, limit)) => {
                    let above = self.above(j);
                    // What is hung on something that jerks swings the other way.
                    let swing = (above * self.q[j] * bone(j)).cross(-push) * 0.9;
                    self.spin[j] += above.conjugate() * swing * dt;
                    let eager = omega * pose.stiff;
                    spring_turn(&mut self.q[j], &mut self.spin[j], goal, eager, zeta * pose.stiff.sqrt().clamp(0.8, 1.6), limit, dt);
                }
                None => self.q[j] = goal,
            }
            self.place(rig, j);
        }
        if matches!(p.kind, ZombieKind::Rammer | ZombieKind::Lobber | ZombieKind::Stitcher) {
            self.lift_arms(rig);
        }
        if let Some(hand) = &around.hand {
            // It does not turn through the floor on the way into the hand.
            let low = self.low_point(rig, &self.at, &self.turn);
            let by = (0.05 - low).max(0.0) * ramp(0.0, 0.3, hand.up) * (1.0 - ramp(0.58, 0.75, hand.up));
            self.shift(Vec3::Y * by);
        }
        if let Some(middle) = on_its_way {
            self.put_middle(rig, middle);
        }
        self.sink = Vec3::ZERO;
        match around.rest {
            // Sits down with a bump.
            Some(t) if (t - dt..t).contains(&SEATED) && matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs) => {
                thuds.push(Thud::Landed { at: flat(p.pos), speed: 2.2 });
            }
            Some(_) => {}
            None => {
                let was = around.clock_before.min(around.clock) + p.phase * 7.0;
                self.footfalls(p, before, [was, ctx.clock], dt, thuds);
            }
        }
        // Whatever was on its way when the bell rang still gets there.
        self.knit(p, rig, dt);
        self.put_on(rig, dt);
        if dt > 0.0 {
            self.stands = if went < STANDS.0 * dt { self.stands + dt } else { 0.0 };
        }
        let runs = self.homeward && self.stands < STANDS.1;
        let perks = std::mem::take(&mut self.perks);
        match &mut self.home {
            Some(h) if perks => h.perk_up(),
            None if runs => self.home = Some(Homing::new(p, perks)),
            _ => {}
        }
        if let Some(mut h) = self.home.take() {
            if h.step(p, rig, runs, step, dt, &mut self.at, &mut self.turn) {
                self.home = Some(h);
            }
        }
    }

    /// Whatever limb is still on its way to its place on this body.
    fn put_on(&mut self, rig: &ZombieRig, dt: f32) {
        let (at, turn) = (&mut self.at, &mut self.turn);
        self.fits.retain_mut(|f| f.step(rig, dt, at, turn));
    }

    /// The joining, over whatever the pose says: up off the floor to meet standing, one stretch too far, a wobble, done.
    fn knit(&mut self, p: &Piece, rig: &ZombieRig, dt: f32) {
        let Some(mut join) = self.join.take() else { return };
        join.t += dt;
        let u = join.t / JOIN_TIME;
        if u >= 1.0 {
            return;
        }
        let meet = ramp(0.0, 0.45, u);
        let settle = ramp(0.62, 1.0, u);
        // How it would stand, straight up, where it is.
        let height = if p.parts.has(Parts::LEGS) { rig.waist } else { 0.15 };
        let root = flat(p.pos) + Vec3::Y * height;
        let face = ry(p.yaw);
        let mut stand = [Vec3::ZERO; JN];
        for j in self.joints() {
            stand[j] = match parent(j) {
                Some(up) if self.parts.any(part_of(up)) => stand[up] + face * rig.offset_of(j, paint::head_of(self.origin)),
                _ => root,
            };
        }
        let stretch = 1.0 + 0.16 * arch(span(0.2, 0.7, u)) - 0.09 * arch(span(0.62, 0.86, u));
        for j in self.joints() {
            let mut up = stand[j];
            up.y *= stretch;
            let (from, turned) = if join.had.any(part_of(j)) { (join.at[j], join.turn[j]) } else { (up, face) };
            let mut at = from.lerp(up, meet);
            // Up and over, not through each other.
            at.y += 0.25 * arch(meet);
            let wobble = rz(0.22 * arch(span(0.5, 1.0, u)) * (u * 38.0).sin());
            self.at[j] = at.lerp(self.at[j], settle);
            self.turn[j] = turned.slerp(face * wobble, meet).slerp(self.turn[j], settle);
        }
        // Lit for a moment where they meet.
        self.flash = self.flash.max(0.3 * arch(span(0.38, 0.62, u)));
        self.join = Some(join);
    }

    /// Wholes stagger and freshly parted legs run on; everything else goes head over heels.
    fn upright(&self, p: &Piece) -> bool {
        match p.shape {
            Shape::Whole => true,
            Shape::Legs => matches!(p.mind, Mind::Tumble { total, .. } if total > 0.7),
            _ => false,
        }
    }

    fn joints(&self) -> impl Iterator<Item = usize> {
        let parts = self.parts;
        (0..JN).filter(move |&j| parts.any(part_of(j)))
    }

    /// The rotation a joint turns in, from what has been placed so far.
    fn above(&self, j: usize) -> Quat {
        match parent(j) {
            Some(up) if self.parts.any(part_of(up)) => self.turn[up],
            _ => self.rot,
        }
    }

    fn place(&mut self, rig: &ZombieRig, j: usize) {
        let (pos, rot) = match parent(j) {
            Some(up) if self.parts.any(part_of(up)) => {
                (self.at[up] + self.turn[up] * rig.offset_of(j, paint::head_of(self.origin)), self.turn[up])
            }
            _ => (self.pos, self.rot),
        };
        self.at[j] = pos;
        self.turn[j] = rot * self.q[j];
    }

    /// Arms this long go through the floor on their way from one pose to the next: they are lifted at the shoulder as far as that takes. Only in the
    /// picture; what the joints are on their way to stays as it is.
    fn lift_arms(&mut self, rig: &ZombieRig) {
        for side in [LEFT, RIGHT] {
            let chain = arm_joints(side).map(|j| j as usize);
            let shoulder = self.at[chain[0]];
            if !self.parts.has(Parts::HEAD_TORSO) || !self.parts.any(part_of(chain[0])) {
                continue;
            }
            for _ in 0..5 {
                let mut deepest = (-0.005, Vec3::ZERO);
                for b in rig.bumps.iter().filter(|b| chain[1..].contains(&b.joint) && self.parts.any(part_of(b.joint))) {
                    let at = self.at[b.joint] + self.turn[b.joint] * b.at;
                    if at.y - b.r < deepest.0 {
                        deepest = (at.y - b.r, at);
                    }
                }
                let (low, at) = deepest;
                if low >= -0.005 {
                    break;
                }
                let arm = at - shoulder;
                let long = arm.length().max(0.05);
                let ahead = v3(arm.x, 0.0, arm.z).try_normalize().unwrap_or(self.rot * Vec3::Z);
                let up = ((arm.y - low) / long).clamp(-1.0, 1.0).asin() - (arm.y / long).clamp(-1.0, 1.0).asin();
                let lift = Quat::from_axis_angle(ahead.cross(Vec3::Y).normalize_or(Vec3::X), up);
                for j in chain {
                    self.at[j] = shoulder + lift * (self.at[j] - shoulder);
                    self.turn[j] = lift * self.turn[j];
                }
            }
        }
    }

    /// The hand it carries with, for whoever is drawn in it.
    pub fn grip(&self, rig: &ZombieRig, up: f32) -> Grip {
        let side = if self.parts.has(Parts::ARM_R) { RIGHT } else { LEFT };
        let [_, fore, palm, _] = arm_joints(side).map(|j| j as usize);
        if !self.parts.any(part_of(palm)) {
            // Stuck on the end of its sleeve.
            let turn = self.turn[fore];
            return Grip { at: self.at[fore] + turn * rig.offset_of(palm, 0), turn, up };
        }
        let fist = if side == RIGHT { v3(0.0, -0.15, 0.06) } else { v3(0.0, -0.09, 0.02) };
        Grip { at: self.at[palm] + self.turn[palm] * fist, turn: self.turn[palm], up }
    }

    /// Where a hand takes hold of it, from its topmost joint: an arm by the elbow, a hand by its cut end.
    fn held_by(&self, rig: &ZombieRig) -> Vec3 {
        match root_joint(self.parts) {
            j if j == J::UpperL as usize => rig.at(J::ForeL),
            j if j == J::UpperR as usize => rig.at(J::ForeR),
            _ => v3(0.0, 0.02, 0.0),
        }
    }

    /// Out of the hand from where that is, and in a moment on the way through the air that the rules have for it, head over heels. Where its middle is
    /// to be in this picture.
    fn fly(&mut self, p: &Piece, t: f32, total: f32, dt: f32, thuds: &mut Vec<Thud>) -> Vec3 {
        let here = flat(p.pos) + Vec3::Y * p.y;
        if self.flight.is_none() {
            // The joints are still those of the last picture. How far it has climbed since then is told by the arc: a guest has no word of that speed.
            let high = |t: f32| sev_sim::arc(Vec2::ZERO, Vec2::ZERO, (t / total.max(0.1)).clamp(0.0, 1.0)).1;
            let since = dt.min(t);
            let before = here - flat(p.vel) * since - Vec3::Y * (high(t) - high(t - since));
            let over = Vec3::Y.cross(flat(p.vel)).try_normalize().unwrap_or(Vec3::X);
            self.flight = Some(Flight { age: 0.0, off: self.centre() - before, rot: self.turn[root_joint(self.parts)], over });
            thuds.push(Thud::Flies { at: here });
        }
        let Some(f) = &mut self.flight else { return here };
        f.age += dt;
        self.rot = (exp(f.over * (TURNS * std::f32::consts::TAU * t / total.max(0.1))) * f.rot).normalize();
        here + f.off * (1.0 - span(0.0, ON_ITS_WAY, f.age))
    }

    /// Moves the whole of it so that its middle is there, or as low as the floor lets it be.
    fn put_middle(&mut self, rig: &ZombieRig, to: Vec3) {
        let by = to - self.centre();
        let low = self.low_point(rig, &self.at, &self.turn) + by.y;
        // Its sleeve is a little wider than its bones.
        let by = by + Vec3::Y * (0.05 - low).max(0.0);
        self.shift(by);
    }

    fn shift(&mut self, by: Vec3) {
        self.pos += by;
        for j in self.joints() {
            self.at[j] += by;
        }
    }

    /// Lowest point of a pose above the floor.
    fn lowest(&self, rig: &ZombieRig, pos: Vec3, rot: Quat, q: &[Quat; JN]) -> f32 {
        let mut at = [Vec3::ZERO; JN];
        let mut turn = [Quat::IDENTITY; JN];
        for j in self.joints() {
            let (up_pos, up) = match parent(j) {
                Some(u) if self.parts.any(part_of(u)) => (at[u] + turn[u] * rig.offset_of(j, paint::head_of(self.origin)), turn[u]),
                _ => (pos, rot),
            };
            at[j] = up_pos;
            turn[j] = up * q[j];
        }
        self.low_point(rig, &at, &turn)
    }

    fn low_point(&self, rig: &ZombieRig, at: &[Vec3; JN], turn: &[Quat; JN]) -> f32 {
        let mut low = f32::MAX;
        for b in &rig.bumps {
            if self.parts.any(part_of(b.joint)) {
                low = low.min(at[b.joint].y + (turn[b.joint] * b.at).y - b.r);
            }
        }
        if low == f32::MAX {
            0.0
        } else {
            low
        }
    }

    /// The middle of all its bones.
    pub fn centre(&self) -> Vec3 {
        let mut sum = Vec3::ZERO;
        let mut n = 0.0;
        for j in self.joints() {
            if (J::LidL as usize..=J::Jaw as usize).contains(&j) {
                continue;
            }
            sum += self.at[j] + self.turn[j] * bone(j) * 0.12;
            n += 1.0;
        }
        if n > 0.0 {
            sum / n
        } else {
            self.pos
        }
    }

    fn launch(&mut self, p: &Piece) {
        let centre = self.centre();
        let dir = flat(p.vel).try_normalize().unwrap_or(heading(p.yaw));
        let over = Vec3::Y.cross(dir);
        let r = p.phase * 2.0 - 1.0;
        let hard = span(0.0, 8.0, p.vel.length());
        let (tip, twirl) = match p.shape {
            Shape::Upper => (4.2, 7.0),
            Shape::Legs => (11.0, 3.0),
            Shape::Leg => (9.0, 5.0),
            Shape::Arm | Shape::Sleeve => (10.0, 6.0),
            _ => (14.0, 9.0),
        };
        self.body = Some(Body {
            centre,
            fall: p.vy,
            spin: (over * tip * (0.8 + 0.4 * r.abs()) + Vec3::Y * twirl * if r > 0.0 { 1.0 } else { -1.0 } + dir * r * 2.0)
                * (0.35 + 0.65 * hard),
            mid: self.rot.conjugate() * (centre - self.pos),
            off: Vec2::new(centre.x, centre.z) - p.pos,
            down: false,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn tumble(
        &mut self,
        p: &Piece,
        rig: &ZombieRig,
        u: f32,
        goal_pos: Vec3,
        goal_rot: Quat,
        pose: &Pose,
        around: &Around,
        thuds: &mut Vec<Thud>,
    ) {
        let dt = around.dt;
        let Some(mut b) = self.body else { return };
        let settle = ramp(0.42, 0.95, u) * if b.down { 1.0 } else { ramp(0.55, 0.8, u) };
        b.off *= (-7.0 * dt).exp();
        let rest = goal_pos + goal_rot * b.mid - flat(p.pos);
        let at = p.pos + b.off + Vec2::new(rest.x, rest.z) * settle;
        b.fall -= sev_sim::tune::GRAVITY * dt;
        b.centre = v3(at.x, b.centre.y + b.fall * dt, at.y);
        let was = self.rot;
        if settle > 0.0 {
            spring_turn(&mut self.rot, &mut b.spin, goal_rot, 15.0 * settle, 0.55, 4.0, dt);
        } else {
            self.rot = (exp(b.spin * dt) * self.rot).normalize();
        }
        if b.down {
            b.spin *= (-5.0 * dt).exp();
        }
        self.pos = b.centre - self.rot * b.mid;
        // Limbs flop: they hang, they trail behind the spin, and they only slowly remember what they are for.
        let whirl = log(self.rot * was.conjugate()) / dt.max(1e-3);
        let limp = 1.0 - 0.75 * settle;
        for j in self.joints() {
            match looseness(j) {
                Some((omega, zeta, _)) if !(j == J::Jaw as usize) => {
                    let above = self.above(j);
                    let dir = above * self.q[j] * bone(j);
                    let mut torque = dir.cross(Vec3::NEG_Y) * 60.0 * limp;
                    torque -= whirl * 2.2 * limp;
                    self.spin[j] += above.conjugate() * torque * dt;
                    let goal = if j == J::Head as usize { pose.q[j] } else { Quat::IDENTITY.slerp(pose.q[j], 0.35 + 0.65 * settle) };
                    spring_turn(&mut self.q[j], &mut self.spin[j], goal, omega * lerp(1.0, 0.5, limp), zeta * 0.8, 1.35, dt);
                }
                Some(_) => self.q[j] = rx(0.25),
                None => {
                    // Lids at half mast; loose legs trail.
                    let goal = pose.q[j];
                    let k = chase(12.0, dt);
                    self.q[j] = self.q[j].slerp(goal, k);
                }
            }
            self.place(rig, j);
        }
        let low = self.low_point(rig, &self.at, &self.turn);
        // While the clock stands still, so does everybody.
        if low < 0.0 && dt > 0.0 {
            let up = Vec3::Y * -low;
            b.centre += up;
            self.pos += up;
            for j in self.joints() {
                self.at[j] += up;
            }
            if b.fall < 0.0 {
                let hit = -b.fall;
                if hit > 1.4 {
                    b.fall = hit * sev_sim::tune::RESTITUTION;
                    // Friction turns the slide into a roll.
                    b.spin = b.spin * 0.55 + Vec3::Y.cross(flat(p.vel)) * 0.8;
                    thuds.push(Thud::Landed { at: v3(b.centre.x, 0.0, b.centre.z), speed: hit });
                    for j in self.joints() {
                        self.spin[j] *= 0.5;
                    }
                    self.scale = crate::pose::squash(1.0 - (hit * 0.04).min(0.22));
                } else {
                    b.fall = 0.0;
                }
                b.down = true;
            }
        }
        self.body = Some(b);
    }

    fn footfalls(&self, p: &Piece, before: f32, clock: [f32; 2], dt: f32, thuds: &mut Vec<Thud>) {
        if self.is_homing() {
            return;
        }
        if p.shape == Shape::Leg {
            // It hops by the clock, not by the metre.
            let at = flat(p.pos);
            match p.mind {
                Mind::Roam if self.awake > 0.75 => {
                    let (up, down) = leg::beats(clock);
                    if up {
                        thuds.push(Thud::Hop { at });
                    }
                    if down {
                        thuds.push(Thud::Step { at, weight: if p.kind == ZombieKind::Shuffler { 0.55 } else { 0.4 } });
                    }
                }
                Mind::Tripped { t, .. } | Mind::Recover { t, .. } => {
                    if let Some((when, weight)) = leg::flop(&p.mind) {
                        if (t - dt..t).contains(&when) {
                            thuds.push(Thud::Flop { at, weight });
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if self.speed < 0.5 {
            return;
        }
        let (steps, weight) = match (p.shape, self.legs) {
            (Shape::Whole | Shape::Legs, ZombieKind::Shuffler) => (2.0, 0.6),
            (Shape::Whole | Shape::Legs, ZombieKind::Rammer) => (2.0, 1.0),
            (Shape::Whole | Shape::Legs, _) => (2.0, if self.speed > 5.0 { 1.0 } else { 0.35 }),
            (Shape::Upper, _) => (2.0, 0.2),
            _ => return,
        };
        if (before * steps).floor() != (self.walk * steps).floor() {
            thuds.push(Thud::Step { at: flat(p.pos), weight });
        }
    }

    /// Adds every part and end face this piece has to the scene.
    pub fn draw(&self, rig: &ZombieRig, look: &Look, scene: &mut Scene) {
        // Squash, and this one's own size, about the floor under the body.
        let (middle, scale) = match &self.home {
            Some(h) => (self.at[root_joint(self.parts)], h.scale),
            None => (self.pos, self.scale),
        };
        let foot = v3(middle.x, 0.0, middle.z);
        let (own, size) = paint::variety(self.origin);
        let turn = Mat4::from_quat(ry(look.yaw));
        let bend = Mat4::from_translation(foot) * turn * Mat4::from_scale(scale * size) * turn.transpose() * Mat4::from_translation(-foot);
        let shade = |c: [f32; 3]| [0, 1, 2].map(|i| c[i] * own[i] * lerp(1.0, paint::HUSH[i], look.hush));
        let head = paint::head_of(self.origin);
        // Which row of the renderer's outfits; the first outfit is how the model is painted.
        let outfit = rig.rows.map(|row| (row * paint::OUTFITS + paint::outfit_of(self.origin) + 1) as u8);
        let mut put = |j: usize, mesh, at: Mat4, tint, glow: f32| {
            let mut i = Instance::new(mesh, bend * at);
            i.tint = tint;
            i.flash = (self.flash * self.flash * 0.45).max(look.flash);
            i.glow = look.glow.map(|g| g * glow);
            i.opacity = 1.0 - look.fade;
            i.casts_shadow = look.shadow;
            i.outline = look.edge;
            i.outfit = outfit[usize::from(j >= ABOVE)];
            scene.instances.push(i);
        };
        let body = paint::body_tint(self.shape, self.since_cut, look.down, look.menace);
        let tint = shade(body);
        for j in self.joints() {
            if let Some(mesh) = rig.mesh_of(j, head) {
                put(j, mesh, Mat4::from_rotation_translation(self.turn[j], self.at[j]), tint, 1.0);
            }
        }
        for (n, c) in rig.caps.iter().enumerate() {
            let open = |f: &Fit| f.is_open(|parts| cap_shows(n, parts), self.parts);
            if !cap_shows(n, self.parts) && !self.fits.iter().any(open) {
                continue;
            }
            if let Some(mesh) = c.mesh {
                let at = Mat4::from_rotation_translation(self.turn[c.joint], self.at[c.joint] + self.turn[c.joint] * c.offset);
                let face = if cap_has_rag(n) { paint::rag_tint(body) } else { paint::cap_tint(self.cap_age[n]) };
                put(c.joint, mesh, at, shade(face), 0.4);
            }
        }
        if let Some((offset, mesh)) = rig.seam.filter(|_| self.is_sewn()) {
            let torso = J::Torso as usize;
            let at = Mat4::from_rotation_translation(self.turn[torso], self.at[torso] + self.turn[torso] * offset);
            put(torso, mesh, at, shade(paint::thread_tint(body)), 1.0);
        }
    }

    /// Whether the thread is round its waist: not before both halves have met.
    fn is_sewn(&self) -> bool {
        self.shape == Shape::Whole && self.join.as_ref().is_none_or(|j| j.t > JOIN_TIME * 0.4)
    }

    /// Which kind this much of it is of.
    pub fn kind_of(&self, parts: Parts) -> ZombieKind {
        let below = Parts::LEGS.with(Parts::LEG_L).with(Parts::LEG_R);
        if parts.0 & !below.0 == 0 {
            self.legs
        } else {
            self.kind
        }
    }

    /// Middle of the body, for effects.
    pub fn middle(&self) -> Vec3 {
        let root = root_joint(self.parts);
        self.at[root] + self.turn[root] * bone(root) * 0.15
    }
    /// World position of a joint this piece has.
    pub fn joint(&self, j: J) -> Option<Vec3> {
        self.parts.any(part_of(j as usize)).then(|| self.at[j as usize])
    }
}

/// How a body is lit this frame.
#[derive(Clone, Copy, Default)]
pub struct Look {
    pub yaw: f32,
    pub glow: [f32; 3],
    pub flash: f32,
    /// How close to striking, 0 to 1.
    pub menace: f32,
    /// Lying there and no danger to anybody, 0 to 1.
    pub down: f32,
    /// Colour and width of the line around whoever is about to strike.
    pub edge: [f32; 4],
    pub shadow: bool,
    /// How see-through, 0 (solid) to 1.
    pub fade: f32,
    /// Standing beside a samurai and no danger this moment, 0 to 1: darker and duller.
    pub hush: f32,
}
