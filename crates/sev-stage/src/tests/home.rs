//! Parts that run home in the Try-out: how they set out, run and arrive, and that nobody takes one for an attack.
//! The marks have their numbers written out.

use super::*;
use rig::J;

const HAND: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
const HAND_R: Parts = Parts::PALM_R.with(Parts::FINGERS_R);
const ARM: Parts = Parts::ARM_L.with(HAND);
const ARM_R: Parts = Parts::ARM_R.with(HAND_R);
/// Hips, thighs, shins and feet.
const BELOW: std::ops::Range<usize> = 0..7;
/// Where the samurai stands, and a home for whoever sets out near them.
const ME: Vec2 = vec2(0.0, 13.0);
const FAR: Vec2 = vec2(-21.0, -13.0);

/// Every kind of part that goes home, and what is left of whoever it goes to.
fn runners() -> [(ZombieKind, Parts, Parts); 8] {
    use ZombieKind::*;
    [
        (Shuffler, ARM, Parts::ALL.without(ARM)),
        (Sprinter, ARM_R, Parts::ALL.without(ARM_R)),
        (Hugger, Parts::ARM_L, Parts::ALL.without(ARM)),
        (Shuffler, HAND_R, Parts::ALL.without(HAND_R)),
        (Drummer, HAND, Parts::ALL.without(HAND)),
        (Boxer, HAND, Parts::ALL.without(HAND)),
        (Shuffler, Parts::LEG_R, Parts::LEG_L),
        (Sprinter, Parts::LEG_L, Parts::LEG_R),
    ]
}

fn shown_as_tryout(world: &World) -> View {
    let mut view = view_of(world);
    view.config.scenario = Scenario::Tryout;
    view
}

fn put(s: &mut Sim, kind: ZombieKind, parts: Parts, at: Vec2, mind: Mind) -> PieceId {
    let id = s.spawn_zombie(kind, at, 0.0);
    let p = s.world_mut().pieces.last_mut().unwrap();
    (p.parts, p.shape, p.mind) = (parts, cut::shape_of(parts), mind);
    id
}

/// One piece of a zombie, alone, some way off the samurai.
fn alone(kind: ZombieKind, parts: Parts, mind: Mind) -> View {
    let mut sim = quiet(1);
    become_(&mut sim, kind, parts, vec2(0.0, -3.0));
    let w = sim.world_mut();
    w.players[0].pos = vec2(0.0, 9.0);
    w.pieces[0].mind = mind;
    shown_as_tryout(w)
}

const LIES: Mind = Mind::Tripped { t: 0.0, total: 1e9 };

fn find(s: &Sim, id: PieceId) -> Option<&Piece> {
    s.world().pieces.iter().find(|p| p.id == id)
}

/// The same with nobody on the way anywhere.
fn nobody_leaves(mut view: View) -> View {
    view.world.pieces.iter_mut().for_each(|p| p.homeward = false);
    view
}

/// One part among so many others that it has to go, its home, and two stages that watch: one is told that it is on its way, the other never is.
struct Trip {
    sim: Sim,
    part: PieceId,
    home: PieceId,
    me: Vec2,
    told: Stage,
    untold: Stage,
    /// The word to set out came with the last tick.
    off: bool,
}

impl Trip {
    fn new((kind, parts, body): (ZombieKind, Parts, Parts), from: Vec2, to: Vec2, body_kind: ZombieKind) -> Trip {
        let mut sim = Sim::new(RunConfig { seed: 1, scenario: Scenario::Tryout, ..RunConfig::default() });
        // Asleep behind the samurai for good: nobody else is to take part.
        sim.world_mut().pieces.iter_mut().for_each(|p| p.mind = LIES);
        let part = put(&mut sim, kind, parts, from, Mind::Roam);
        let home = put(&mut sim, if body == Parts::LEG_L || body == Parts::LEG_R { kind } else { body_kind }, body, to, LIES);
        // Left legs of Boxers, for which there is no right one anywhere.
        for k in 0..tune::TRYOUT_SMALL {
            put(&mut sim, ZombieKind::Boxer, Parts::LEG_L, vec2(20.0 + (k % 6) as f32 * 0.5, -14.5 + (k / 6) as f32 * 0.5), LIES);
        }
        let mut t = Trip { sim, part, home, me: ME, told: Stage::new(library()), untold: Stage::new(library()), off: false };
        // The rest that everybody has after a cut, and time for the camera.
        for _ in 0..30 {
            t.tick();
            if t.off {
                break;
            }
        }
        t
    }

    fn tick(&mut self) {
        let me = self.me;
        let s = &mut self.sim.world_mut().players[0];
        (s.pos, s.vel, s.balance, s.shield) = (me, Vec2::ZERO, 3, 1.0);
        self.sim.step(&[]);
        self.off = self.sim.events().iter().any(|e| matches!(e, Event::Homeward { piece, .. } if *piece == self.part));
        let view = shown_as_tryout(self.sim.world());
        self.told.frame(&view, self.sim.events(), DT, &StageOptions::default());
        self.untold.frame(&nobody_leaves(view), self.sim.events(), DT, &StageOptions::default());
    }

    fn runs(&self) -> bool {
        self.sim.homeward().any(|r| r.0 == self.part)
    }

    /// The part, or what it has gone to.
    fn shown(&self, id: PieceId) -> Option<(&Actor, &Actor)> {
        let of = |s: &Stage| s.actors.iter().position(|a| a.id == id);
        Some((&self.told.actors[of(&self.told)?], &self.untold.actors[of(&self.untold)?]))
    }

    /// How far apart the two stages show it, at the joint where they differ most.
    fn apart(&self, id: PieceId) -> f32 {
        let Some((a, b)) = self.shown(id) else { return 0.0 };
        let own = (0..rig::JN).filter(|&j| a.parts.any(rig::part_of(j)));
        own.map(|j| a.at[j].distance(b.at[j])).fold(0.0, f32::max)
    }
}

/// Mark 1: a walking one that is given an arm or a hand goes on as if nothing had happened, from the hips down.
#[test]
fn whoever_walks_goes_on_walking_as_it_is_given_a_limb() {
    let mut worst = 0.0f32;
    for kind in [ZombieKind::Shuffler, ZombieKind::Sprinter, ZombieKind::Boxer, ZombieKind::Hugger, ZombieKind::Drummer] {
        for limb in [ARM, ARM_R, Parts::ARM_L, HAND, HAND_R] {
            let lacks = if limb == Parts::ARM_L { ARM } else { limb };
            let mut sim = quiet(1);
            become_(&mut sim, kind, Parts::ALL.without(lacks), vec2(-18.0, -12.0));
            let mut stages = [Stage::new(library()), Stage::new(library())];
            let mut old: Option<[Vec3; 2]> = None;
            let (mut still, mut far) = (0, 0.0);
            for n in 0..200 {
                // Too far off for an attack.
                let me = sim.world().pieces[0].pos + vec2(14.0, 0.0);
                let s = &mut sim.world_mut().players[0];
                (s.pos, s.vel, s.balance, s.shield) = (me, Vec2::ZERO, 3, 1.0);
                sim.step(&[]);
                let mut plain = shown_as_tryout(sim.world());
                let body = plain.world.pieces[0].clone();
                if n < 60 {
                    // The limb comes running, of another kind.
                    let mut part = body.clone();
                    (part.id, part.origin, part.kind) = (body.id + 1000, body.id + 1000, ZombieKind::Shuffler);
                    part.legs = part.kind;
                    (part.parts, part.shape, part.mind) = (limb, cut::shape_of(limb), Mind::Roam);
                    part.pos += vec2(0.9, 0.2);
                    plain.world.pieces.push(part);
                }
                let mut given = plain.clone();
                if n >= 60 {
                    given.world.pieces[0].parts = body.parts.with(limb);
                }
                for (stage, view) in stages.iter_mut().zip([&given, &plain]) {
                    stage.frame(view, &[], DT, &StageOptions::default());
                }
                let [a, b] = [&stages[0].actors[0], &stages[1].actors[0]];
                let off = BELOW.map(|j| a.at[j].distance(b.at[j])).fold(0.0, f32::max);
                worst = worst.max(off);
                assert!(off <= 0.01, "{kind:?} given {limb:?}: {:.0} mm off in picture {} after it", off * 1000.0, n - 60);
                // On its feet, and walking.
                let feet = [a.at[J::FootL as usize], a.at[J::FootR as usize]];
                if let (Some(old), true) = (old, n >= 60) {
                    let moved = feet.iter().zip(&old).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
                    still = if moved < 0.002 { still + 1 } else { 0 };
                    far += moved;
                    assert!(still < 10, "{kind:?} given {limb:?} stands still");
                    assert_eq!(body.mind, Mind::Roam);
                    assert!(a.at[J::Torso as usize].y > 0.5, "{kind:?} given {limb:?} lies there: {:?}, {:?}", a.at[7], b.at[7]);
                }
                old = Some(feet);
            }
            assert!(far > 1.0, "{kind:?}: its feet moved {far} m");
        }
    }
    println!("hips, legs and feet at most {:.2} mm apart", worst * 1000.0);
}

/// Where the skeleton has the topmost joint of a limb.
fn place_of(a: &Actor, stage: &Stage, limb: Parts) -> Vec3 {
    let j = rig::root_joint(limb);
    let up = rig::parent(j).unwrap();
    let rig = &stage.zombies[rig::body((a.kind, a.legs))];
    a.at[up] + a.turn[up] * rig.offset_of(j, paint::head_of(a.origin))
}

/// Mark 2: the new limb is at its place within 0.35 s, whatever its new body is at meanwhile, and no joint of it leaps.
#[test]
fn a_new_limb_is_at_its_place_soon_and_does_not_leap() {
    let swat = |t| Mind::WindUp { attack: AttackKind::Swat, t, total: 0.7 };
    let hits = |t| Mind::Strike { attack: AttackKind::Swat, t, total: 0.25 };
    let trips = |t| Mind::Tripped { t, total: 1.2 };
    let reels = |t| Mind::Tumble { t, total: 0.8 };
    type Then = Option<fn(f32) -> Mind>;
    let whatever: [(&str, Then); 5] =
        [("walks", None), ("winds up", Some(swat)), ("strikes", Some(hits)), ("falls", Some(trips)), ("reels", Some(reels))];
    let (mut worst, mut slowest) = (0.0f32, 0.0f32);
    for (kind, from) in [
        (ZombieKind::Shuffler, ZombieKind::Sprinter),
        (ZombieKind::Sprinter, ZombieKind::Sprinter),
        (ZombieKind::Boxer, ZombieKind::Drummer),
    ] {
        for limb in [ARM, ARM_R, HAND, HAND_R] {
            for (name, then) in whatever {
                for when in [0, 1, 5, 11] {
                    let mut view = alone(kind, Parts::ALL.without(limb), Mind::Roam);
                    let mut part = view.world.pieces[0].clone();
                    (part.id, part.origin, part.kind, part.parts, part.shape) = (900, 900, from, limb, cut::shape_of(limb));
                    part.legs = from;
                    part.pos += vec2(-0.8, 0.4);
                    view.world.pieces.push(part);
                    let mut stage = Stage::new(library());
                    frames(&mut stage, &view, 50, &StageOptions::default());
                    let own: Vec<usize> = (0..rig::JN).filter(|&j| limb.any(rig::part_of(j))).collect();
                    let mut old: Vec<Vec3> = own.iter().map(|&j| stage.actors[1].at[j]).collect();
                    view.world.pieces.truncate(1);
                    view.world.pieces[0].parts = Parts::ALL;
                    let mut there = 0.0;
                    for n in 0..60 {
                        let p = &mut view.world.pieces[0];
                        p.pos.y += 1.7 * DT;
                        if let (Some(then), true) = (then, n >= when) {
                            p.mind = then((n - when) as f32 * DT);
                        }
                        frames(&mut stage, &view, 1, &StageOptions::default());
                        let a = &stage.actors[0];
                        for (&j, old) in own.iter().zip(&mut old) {
                            let leap = a.at[j].distance(*old);
                            worst = worst.max(leap);
                            assert!(
                                leap <= 0.6,
                                "{kind:?} {name} after {when}, given {limb:?}: joint {j} leaps {leap:.2} m in picture {n}"
                            );
                            *old = a.at[j];
                        }
                        if a.at[own[0]].distance(place_of(a, &stage, limb)) > 0.01 {
                            there = (n + 1) as f32 * DT;
                        }
                    }
                    slowest = slowest.max(there);
                    assert!(there <= 0.35, "{kind:?} {name} after {when}, given {limb:?}: at its place after {there:.2} s");
                    // Whoever falls or strikes has no time to wait for it: what is left of the way takes two and a half times less.
                    let so_far = when as f32 * DT;
                    let soon = so_far + (0.224 - so_far).max(0.0) / 2.5 + 2.0 * DT;
                    assert!(
                        then.is_none() || there <= soon,
                        "{kind:?} {name} after {when}, given {limb:?}: at its place after {there:.3} s, not {soon:.3}"
                    );
                }
            }
        }
    }
    println!("at its place after {slowest:.3} s at the latest, furthest leap {:.0} mm", worst * 1000.0);
}

/// Somebody whole but for an arm, and a stranger's arm lying beside them; and the same one moment later, when it has been given it.
fn given_an_arm(config: Scenario) -> (View, View) {
    let mut before = alone(ZombieKind::Shuffler, Parts::ALL.without(ARM), Mind::Roam);
    before.config.scenario = config;
    let mut part = before.world.pieces[0].clone();
    (part.id, part.origin, part.kind, part.legs) = (900, 900, ZombieKind::Sprinter, ZombieKind::Sprinter);
    (part.parts, part.shape) = (ARM, Shape::Arm);
    part.pos += vec2(-0.9, 0.5);
    before.world.pieces.push(part);
    let mut after = view_of(&before.world);
    after.config.scenario = config;
    after.world.pieces.truncate(1);
    after.world.pieces[0].parts = Parts::ALL;
    (before, after)
}

/// Half way into a run or up to a body, a limb is between two movements that both go on turning. It stays on the side it goes round by, however far
/// that gets. With the short way looked for anew in every picture, the hand leapt from behind the arm to in front of it as the short way became the
/// long one.
#[test]
fn a_limb_between_two_movements_never_changes_sides() {
    let stage = Stage::new(library());
    let rig = &stage.zombies[rig::body((ZombieKind::Boxer, ZombieKind::Boxer))];
    let own: Vec<usize> = (0..rig::JN).filter(|&j| ARM_R.any(rig::part_of(j))).collect();
    let hung = |at: &mut [Vec3; rig::JN], turn: &[Quat; rig::JN]| {
        for j in own[1..].iter().copied() {
            let up = rig::parent(j).unwrap();
            at[j] = at[up] + turn[up] * rig.offset[j];
        }
    };
    // Stretched out along the floor, or hanging from a body that faces this way.
    let lying = |yaw: f32| hang(heading(yaw), Vec3::Y);
    // On its back, on its belly, or on either side.
    let sides = [0.0, 1.0, 2.0, 3.0].map(|k| ry(k * TAU / 4.0));
    let step = |now: &[Vec3; rig::JN], old: &[Vec3; rig::JN]| own.iter().map(|&j| now[j].distance(old[j])).fold(0.0, f32::max);
    let mut worst = [(0.0f32, 0, 0); 2];
    for n in 0..72 {
        let lies = n as f32 * TAU / 72.0;
        let mut p = alone(ZombieKind::Boxer, ARM_R, Mind::Roam).world.pieces[0].clone();
        let (top, start) = (own[0], flat(p.pos) + Vec3::Y * 0.12);

        // Into a run: the rules still turn it one way as it crawls, at twelve radians a second, while the run turns the other.
        for (turns, side) in [-0.2, 0.2].into_iter().flat_map(|t| sides.map(|s| (t, s))) {
            p.yaw = lies;
            let mut run = homing::Homing::new(&p, false);
            let went = vec2(1.9f32.sin(), 1.9f32.cos()) * 0.03;
            let mut old: Option<[Vec3; rig::JN]> = None;
            for k in 0..12 {
                p.pos += went;
                p.yaw += turns;
                let (mut at, mut turn) = ([start; rig::JN], [lying(p.yaw) * side; rig::JN]);
                at[top] = flat(p.pos) + Vec3::Y * 0.12;
                hung(&mut at, &turn);
                run.step(&p, rig, true, went, DT, &mut at, &mut turn);
                if let Some(old) = old.replace(at) {
                    let leap = step(&at, &old) - 3.0 * went.length();
                    if leap > worst[0].0 {
                        worst[0] = (leap, n, k);
                    }
                }
            }
        }

        // Up to a body that turns as fast as any does.
        let (mut at, turn) = ([start; rig::JN], [lying(lies); rig::JN]);
        hung(&mut at, &turn);
        let mut fit = homing::Fit::new(ARM_R, &at, &turn);
        let mut old = at;
        for k in 0..30 {
            let mut turn = [ry(k as f32 * 0.2); rig::JN];
            let mut at = [start + Vec3::Y * 0.9; rig::JN];
            hung(&mut at, &turn);
            fit.step(rig, DT, &mut at, &mut turn);
            let leap = step(&at, &old);
            if leap > worst[1].0 {
                worst[1] = (leap, n, k);
            }
            old = at;
        }
    }
    println!("into a run and up to a body (metres, where it lay, picture): {worst:?}");
    // As in `nothing_pops_at_a_cut_or_a_change_of_mind`.
    assert!(worst.iter().all(|w| w.0 < 0.45), "{worst:?}");
}

/// Any body may wear anybody's arm, in every game: it goes on with what it is at, and the arm comes up from where it lay.
#[test]
fn a_strangers_arm_is_put_on_alike_in_every_game() {
    for config in [Scenario::Run, Scenario::Night, Scenario::Tryout] {
        let (mut before, mut after) = given_an_arm(config);
        let mut stage = Stage::new(library());
        for _ in 0..50 {
            before.world.pieces[0].pos.y += 1.7 * DT;
            frames(&mut stage, &before, 1, &StageOptions::default());
        }
        let (body, lay) = (stage.actors[0].at, stage.actors[1].at[J::PalmL as usize]);
        after.world.pieces[0].pos = before.world.pieces[0].pos + vec2(0.0, 1.7 * DT);
        frames(&mut stage, &after, 1, &StageOptions::default());
        let a = &stage.actors[0];
        for j in BELOW {
            assert!(a.at[j].distance(body[j]) < 0.10, "{config:?}: joint {j} of the body leaps {:.2} m", a.at[j].distance(body[j]));
        }
        let off = a.at[J::PalmL as usize].distance(lay);
        assert!(off < 0.12, "{config:?}: the hand is {off:.2} m from where it lay");
    }
}

/// The bell rings while an arm, or one half of a body, is on its way up, or a hand on its way home: all of it gets there without a leap, and no end
/// face stays open.
#[test]
fn whatever_is_on_its_way_when_the_bell_rings_gets_there() {
    let caps = |stage: &Stage| {
        let of: BTreeSet<u32> = stage.zombies.iter().flat_map(|r| r.caps.iter().filter_map(|c| c.mesh)).map(|m| m.0).collect();
        stage.scene().instances.iter().filter(|i| of.contains(&i.mesh.0)).count()
    };
    let halves = || {
        let mut before = alone(ZombieKind::Shuffler, Parts::HEAD_TORSO, LIES);
        let mut legs = before.world.pieces[0].clone();
        (legs.id, legs.parts, legs.shape) = (900, Parts::LEGS, Shape::Legs);
        legs.pos.x += 1.4;
        before.world.pieces.push(legs);
        let mut after = view_of(&before.world);
        after.world.pieces.truncate(1);
        let p = &mut after.world.pieces[0];
        (p.parts, p.shape) = (Parts::HEAD_TORSO.with(Parts::LEGS), Shape::Whole);
        p.mind = Mind::Tripped { t: 0.3, total: 1.2 };
        (before, after)
    };
    let mut worst = 0.0f32;
    for (what, (before, after), open) in [("an arm", given_an_arm(Scenario::Night), 0), ("a half", halves(), 2)] {
        for when in [1, 4, 7, 11, 16] {
            let (mut stage, mut view) = (Stage::new(library()), view_of(&after.world));
            frames(&mut stage, &before, 60, &StageOptions::default());
            frames(&mut stage, &after, when, &StageOptions::default());
            view.phase = Phase::Results;
            view.world.over = Some(End::Bell);
            let mut old = stage.actors[0].at;
            for n in 0..60 {
                frames(&mut stage, &view, 1, &StageOptions::default());
                let a = &stage.actors[0];
                for j in (0..rig::JN).filter(|&j| a.parts.any(rig::part_of(j))) {
                    let leap = a.at[j].distance(old[j]);
                    worst = worst.max(leap);
                    assert!(leap < 0.35, "{what}, rung after {when}, picture {n}: joint {j} leaps {leap:.2} m");
                }
                old = a.at;
                assert!(n < 24 || caps(&stage) == open, "{what}, rung after {when}, picture {n}: {} end faces, not {open}", caps(&stage));
            }
        }
    }
    println!("furthest leap {:.0} mm", worst * 1000.0);
    // Whoever was running home on its fingers is let down gently.
    let mut view = alone(ZombieKind::Shuffler, HAND_R, Mind::Roam);
    view.world.pieces[0].homeward = true;
    let mut stage = Stage::new(library());
    for _ in 0..70 {
        view.world.pieces[0].pos.y += tune::HOME_SPEED * DT;
        view.world.pieces[0].vel = vec2(0.0, tune::HOME_SPEED);
        frames(&mut stage, &view, 1, &StageOptions::default());
    }
    assert!(stage.actors[0].is_homing());
    let mut old = stage.actors[0].at;
    view.phase = Phase::Results;
    view.world.over = Some(End::Bell);
    for n in 0..40 {
        frames(&mut stage, &view, 1, &StageOptions::default());
        let a = &stage.actors[0];
        for j in (0..rig::JN).filter(|&j| a.parts.any(rig::part_of(j))) {
            let leap = a.at[j].distance(old[j]);
            assert!(leap < 0.12, "picture {n} after the bell: joint {j} of a hand on its way leaps {leap:.2} m");
        }
        old = a.at;
        assert!(n < 12 || !a.is_homing(), "still running {n} pictures after the bell");
    }
}

/// Mark 2: cut while the limb is on its way up, either half goes on from where it is, and nothing hangs in the air.
#[test]
fn a_limb_on_its_way_up_is_cut_off_with_its_body() {
    let rest = Parts::ALL.without(ARM);
    // What stays under the old name, and what goes under a new one.
    for (kept, loose) in [
        (rest, ARM),
        (Parts::ALL.without(HAND), HAND),
        (Parts::LEGS, Parts::ALL.without(Parts::LEGS)),
        (Parts::ALL.without(Parts::LEGS), Parts::LEGS),
        (Parts::ALL.without(ARM_R), ARM_R),
    ] {
        for when in [1, 6, 12] {
            let mut view = alone(ZombieKind::Shuffler, rest, Mind::Roam);
            let mut part = view.world.pieces[0].clone();
            (part.id, part.origin, part.parts, part.shape) = (900, 900, ARM, Shape::Arm);
            part.pos.x += 0.9;
            view.world.pieces.push(part);
            let mut stage = Stage::new(library());
            frames(&mut stage, &view, 50, &StageOptions::default());
            view.world.pieces.truncate(1);
            view.world.pieces[0].parts = Parts::ALL;
            frames(&mut stage, &view, when, &StageOptions::default());
            let mut old = joints(&stage, &view.world);
            let mut other = view.world.pieces[0].clone();
            (other.id, other.parts, other.shape, other.vel) = (901, loose, cut::shape_of(loose), vec2(2.0, 0.0));
            let p = &mut view.world.pieces[0];
            (p.parts, p.shape) = (kept, cut::shape_of(kept));
            view.world.pieces.push(other);
            for n in 0..90 {
                for p in &mut view.world.pieces {
                    p.mind = Mind::Tumble { t: n as f32 * DT, total: if p.shape == Shape::Whole { 0.8 } else { 0.7 } };
                    if n as f32 * DT > 0.7 {
                        p.mind = LIES;
                    }
                }
                frames(&mut stage, &view, 1, &StageOptions::default());
                let what = format!("{kept:?} and {loose:?} cut after {when}, picture {n}");
                check(stage.scene(), &what);
                let now = joints(&stage, &view.world);
                for (key, (at, _)) in &now {
                    let leap = at.distance(old[key].0);
                    assert!(leap <= 0.6, "{what}: joint {} leaps {leap:.2} m", key.1);
                }
                old = now;
                // Its topmost joint is where its body has it, unless it is that body.
                for a in stage.actors.iter().filter(|a| a.parts.has(ARM) && a.parts != ARM && n > 21) {
                    let off = a.at[J::UpperL as usize].distance(place_of(a, &stage, ARM));
                    assert!(off < 0.01, "{what}: the arm is {off:.2} m from its shoulder");
                }
                for a in stage.actors.iter().filter(|a| a.parts == ARM || a.parts == HAND) {
                    assert!(n < 70 || a.at[rig::root_joint(a.parts)].y < 0.5, "{what}: it hangs in the air");
                }
            }
        }
    }
}

/// The same by the rules, from the first step to the shoulder: nobody jumps as the two become one, and the limb wears its new body's clothes.
#[test]
fn a_part_reaches_a_walking_one_by_the_rules() {
    for (kind, limb, body) in [runners()[0], runners()[1], runners()[3], runners()[4]] {
        let mut trip = Trip::new((kind, limb, body), vec2(-13.0, -4.0), vec2(-13.0, -13.0), ZombieKind::Sprinter);
        let home = trip.home;
        trip.sim.world_mut().pieces.iter_mut().find(|p| p.id == home).unwrap().mind = Mind::Roam;
        let mut old = BTreeMap::new();
        let mut met = None;
        for n in 0..600 {
            trip.tick();
            let joined = trip.sim.events().iter().any(|e| matches!(e, Event::Joined { piece } if *piece == home));
            if joined {
                assert_eq!(find(&trip.sim, home).unwrap().mind, Mind::Roam);
                met = Some(n);
            }
            let (a, _) = trip.shown(home).unwrap();
            for j in 0..rig::JN {
                let now = a.at[j];
                if let Some(was) = old.insert(j, now) {
                    let most = if limb.any(rig::part_of(j)) { 0.6 } else { 0.2 };
                    assert!(
                        now.distance(was) < most || !a.parts.any(rig::part_of(j)),
                        "{kind:?} {limb:?}: joint {j} moves {:.2} m",
                        now.distance(was)
                    );
                }
            }
            // Until then a limb that is not there yet is where the part is.
            if let (None, Some((part, _))) = (met, trip.shown(trip.part)) {
                for j in (0..rig::JN).filter(|&j| limb.any(rig::part_of(j))) {
                    old.insert(j, part.at[j]);
                }
            }
            if met.is_some_and(|m| n > m + 60) {
                break;
            }
        }
        assert!(met.is_some(), "{kind:?} {limb:?} never got there");
        assert_eq!(trip.told.actors.iter().find(|a| a.id == home).unwrap().parts, Parts::ALL);
    }
}

/// How far what is on the floor slides, one figure for each time it is put down, in metres: of all points of a part that are less than 2 cm above the
/// floor in two pictures running, the one that moves least counts.
#[derive(Default)]
struct Slides {
    old: Vec<(u32, usize, Vec3)>,
    step: f32,
    down: bool,
    all: Vec<f32>,
    /// The most in one picture.
    most: f32,
}

impl Slides {
    fn look(&mut self, stage: &Stage, id: PieceId) {
        let store = &models().1;
        let (_, shapes) = stage.figures().find(|f| f.0 == id).unwrap();
        let mut low = Vec::new();
        for i in shapes {
            for (v, at) in store.positions(i.mesh).into_iter().enumerate() {
                let at = i.transform.transform_point3(at);
                if at.y < 0.02 {
                    low.push((i.mesh.0, v, at));
                }
            }
        }
        let was: BTreeMap<_, _> = self.old.iter().map(|o| ((o.0, o.1), o.2)).collect();
        let slide = low.iter().filter_map(|l| was.get(&(l.0, l.1)).map(|w| vec2(w.x - l.2.x, w.z - l.2.z).length())).min_by(f32::total_cmp);
        match slide {
            Some(s) => {
                self.step += s;
                self.most = self.most.max(s);
                self.down = true;
            }
            None => self.up(),
        }
        self.old = low;
    }

    fn up(&mut self) {
        if std::mem::take(&mut self.down) {
            self.all.push(std::mem::take(&mut self.step));
        }
    }

    /// Something else is looked at from now on.
    fn cut(&mut self) {
        self.up();
        self.old.clear();
    }

    /// How many steps, the middle one and the worst in millimetres, and the worst of one picture.
    fn told(&mut self) -> (usize, f32, f32, f32) {
        self.cut();
        self.all.sort_by(f32::total_cmp);
        let at = |k: usize| self.all.get(k).copied().unwrap_or(0.0) * 1000.0;
        (self.all.len(), at(self.all.len() / 2), at(self.all.len().saturating_sub(1)), self.most * 1000.0)
    }
}

/// Mark 3: what is down while a part runs home slides no further in a step than at its usual pace.
#[test]
fn what_is_put_down_on_the_way_home_stays_there() {
    let mut worse = Vec::new();
    for (kind, parts, body) in runners() {
        // As it has always gone: after a samurai a good way off, for half a minute.
        let mut sim = quiet(1);
        become_(&mut sim, kind, parts, vec2(0.0, -6.0));
        let mut stage = Stage::new(library());
        let mut usual = Slides::default();
        for n in 0..1800 {
            let at = sim.world().pieces[0].pos;
            let s = &mut sim.world_mut().players[0];
            // Round the square, always out of its reach.
            let round = n as f32 / 240.0;
            (s.pos, s.vel, s.balance, s.shield) = (vec2(round.sin(), round.cos()) * 7.0, Vec2::ZERO, 3, 1.0);
            if s.pos.distance(at) < 4.0 {
                s.pos = at + (s.pos - at).normalize_or(Vec2::X) * 4.0;
            }
            sim.step(&[]);
            let view = shown_as_tryout(sim.world());
            stage.frame(&view, &[], DT, &StageOptions::default());
            if n > 60 && view.world.pieces[0].mind == Mind::Roam {
                usual.look(&stage, view.world.pieces[0].id);
            } else {
                usual.cut();
            }
        }
        // On its way, there and back from corner to corner.
        let mut home = Slides::default();
        for (from, to) in [(vec2(18.0, 3.0), FAR), (vec2(-13.0, 6.0), vec2(21.0, -5.0)), (vec2(12.0, 8.0), vec2(-20.0, 4.0))] {
            let mut trip = Trip::new((kind, parts, body), from, to, ZombieKind::Sprinter);
            for _ in 0..900 {
                trip.tick();
                let there = find(&trip.sim, trip.home).zip(find(&trip.sim, trip.part)).is_none_or(|(h, p)| h.pos.distance(p.pos) < 1.4);
                if !trip.runs() || there {
                    break;
                }
                home.look(&trip.told, trip.part);
            }
            home.cut();
        }
        let (u, h) = (usual.told(), home.told());
        println!(
            "{kind:?} {:?}: usually {} steps, {:.0} mm in the middle, {:.0} at worst, {:.0} in a picture; home {} steps, {:.0}, {:.0}, {:.0}",
            cut::shape_of(parts),
            u.0,
            u.1,
            u.2,
            u.3,
            h.0,
            h.1,
            h.2,
            h.3
        );
        assert!(h.0 > 20 && u.0 > 0, "{kind:?} {parts:?}: {} and {} steps", h.0, u.0);
        if h.2 > u.2 || h.1 > u.1 {
            worse.push(format!("{kind:?} {parts:?}"));
        }
    }
    assert!(worse.is_empty(), "they slide more than usual: {worse:?}");
}

/// What makes a player jump out of the way.
const WARNS: [Sfx; 8] = [Sfx::Squeak, Sfx::GloveTap, Sfx::HugAww, Sfx::DrumHup, Sfx::Groan, Sfx::Scuttle, Sfx::Tick, Sfx::TrainHorn];

/// Mark 4: it looks like somebody on an errand of their own: other than it always does, but with nothing on it, under it or about it that says "attack".
#[test]
fn a_part_on_its_way_home_is_no_attack() {
    for second_palette in [false, true] {
        for part in runners() {
            let mut trip = Trip::new(part, vec2(-13.0, 4.0), FAR, ZombieKind::Sprinter);
            trip.me = vec2(-7.0, 9.0);
            let (mut unlike, mut n) = (0, 0);
            while trip.runs() && n < 300 {
                trip.tick();
                n += 1;
                let what = format!("{part:?}, picture {n}");
                let opts = StageOptions { second_palette, ..Default::default() };
                let view = shown_as_tryout(trip.sim.world());
                // The same moment once more, in this palette.
                trip.told.frame(&view, &[], 0.0, &opts);
                let scene = trip.told.scene();
                let Some(p) = find(&trip.sim, trip.part) else { break };
                // Its home lies there and is not ready for it yet: it stands and waits.
                if find(&trip.sim, trip.home).is_some_and(|h| h.pos.distance(p.pos) < 1.0) {
                    n -= 1;
                    break;
                }
                assert!(trip.told.signs().all(|(id, signs)| id != trip.part || signs.is_empty()), "{what}");
                // Nor from anybody else: what there is is the samurai's own, and where somebody new comes in.
                for d in scene.decals.iter().filter(|d| !matches!(d.shape, DecalShape::Blob | DecalShape::Shock)) {
                    assert!(vec2(d.pos.x, d.pos.z).distance(trip.me) < 1.6, "{what}: {d:?} at {}", p.pos);
                }
                let (_, shapes) = trip.told.figures().find(|f| f.0 == trip.part).unwrap();
                assert!(shapes.iter().all(|i| i.outline[3] == 0.0 && i.glow == [0.0; 3] && i.flash < 0.01), "{what} glows");
                assert!(!trip.told.sounds().iter().any(|s| WARNS.contains(&s.sfx)), "{what}: {:?}", trip.told.sounds());
                assert!(trip.told.rumble().is_none(), "{what}");
                unlike += usize::from(trip.apart(trip.part) > 0.05);
            }
            assert!(n > 100, "{part:?} was off for {n} pictures only");
            // But for its first few pictures, and a hand now and then in mid stride, it never looks as it does when it is after somebody.
            assert!(unlike * 10 > n * 8, "{part:?} looks as always in {} of {n} pictures", n - unlike);
        }
    }
}

/// It goes hand or foot first, and never looks round at the samurai.
#[test]
fn it_leans_the_way_it_runs() {
    for part in runners() {
        let mut trip = Trip::new(part, vec2(13.0, 3.0), FAR, ZombieKind::Sprinter);
        let mut last = find(&trip.sim, trip.part).unwrap().pos;
        let mut along = Vec::new();
        for n in 0..200 {
            trip.tick();
            let Some(p) = find(&trip.sim, trip.part).filter(|_| trip.runs()) else { break };
            let way = (p.pos - last).normalize_or_zero();
            last = p.pos;
            let a = trip.shown(trip.part).unwrap().0;
            let own: Vec<usize> = (0..rig::JN).filter(|&j| part.1.any(rig::part_of(j))).collect();
            let (top, end) = (a.at[own[0]], a.at[own[own.len() - 1]]);
            let ahead = vec2(end.x - top.x, end.z - top.z).dot(way);
            // Of a leg the hip is in front, of an arm the hand.
            if n > 15 {
                along.push(if part.1.any(Parts::LEG_L.with(Parts::LEG_R)) { -ahead } else { ahead });
            }
        }
        let mean = along.iter().sum::<f32>() / along.len() as f32;
        let own = if part.1 == Parts::LEG_L || part.1 == Parts::LEG_R { 0.02 } else { 0.04 };
        assert!(along.len() > 60 && mean > own, "{part:?}: {mean:.3} m ahead on average over {} pictures", along.len());
    }
}

/// Mark 5: whatever ends its way, a third of a second later it looks as if it had never set out.
#[test]
fn a_part_that_is_not_on_its_way_any_more_looks_like_any_other() {
    let mut slowest = Vec::new();
    for part in runners() {
        for end in ["struck", "gave up", "home gone", "joined", "run over"] {
            for after in [3, 5, 9, 25, 31, 44, 58] {
                let mut trip = Trip::new(part, vec2(-13.0, 4.0), FAR, ZombieKind::Sprinter);
                (0..after).for_each(|_| trip.tick());
                assert!(trip.runs(), "{part:?} is not off");
                let (id, home) = (trip.part, trip.home);
                assert!(after < 20 || trip.apart(id) > 0.05, "{part:?} looks as always on its way");
                let w = trip.sim.world_mut();
                let i = w.pieces.iter().position(|p| p.id == id).unwrap();
                let h = w.pieces.iter().position(|p| p.id == home).unwrap();
                match end {
                    // The samurai is beside it, and cuts.
                    "struck" => {}
                    // Its home gets what it lacks from somebody else, or there is a samurai beside it.
                    "gave up" => {
                        let limb = part.1.with(part.2);
                        w.pieces[h].parts = limb;
                        w.pieces[h].shape = cut::shape_of(limb);
                    }
                    "home gone" => {
                        w.pieces[h].kind = ZombieKind::Boxer;
                        w.pieces[h].legs = ZombieKind::Boxer;
                        w.pieces[h].parts = Parts::LEG_L;
                        w.pieces[h].shape = Shape::Leg;
                    }
                    "joined" => {
                        let to = w.pieces[i].pos + vec2(-0.75, 0.0);
                        (w.pieces[h].pos, w.pieces[h].mind) = (to, Mind::Roam);
                    }
                    _ => {}
                }
                // As hard as it gets to tell: the samurai straight ahead, so that it need not even turn round.
                if after % 2 == 1 && end != "struck" {
                    let p = find(&trip.sim, id).unwrap();
                    trip.me = p.pos + p.vel.normalize_or_zero() * 9.5;
                }
                let mut over = None;
                let mut like = None;
                for n in 0..240 {
                    if end == "struck" && over.is_none() {
                        let num = 1 + n as u32 / 60;
                        let me = find(&trip.sim, id).map_or(trip.me, |p| p.pos + p.vel * 0.1 + vec2(0.0, 1.3));
                        let s = &mut trip.sim.world_mut().players[0];
                        (s.pos, s.vel, s.yaw, s.balance) = (me, Vec2::ZERO, PI, 3);
                        let input = PlayerInput { action: Some(Action::Spin { clockwise: true }), action_num: num, ..Default::default() };
                        trip.sim.step(&[input]);
                        let view = shown_as_tryout(trip.sim.world());
                        let events = trip.sim.events().to_vec();
                        trip.told.frame(&view, &events, DT, &StageOptions::default());
                        trip.untold.frame(&nobody_leaves(view), &events, DT, &StageOptions::default());
                    } else {
                        trip.tick();
                    }
                    if end == "run over" && over.is_none() {
                        trip.sim.world_mut().over = Some(End::Fell(FinalBlow {
                            player: 0,
                            kind: ZombieKind::Sprinter,
                            shape: Shape::Legs,
                            attack: AttackKind::LegCharge,
                        }));
                        over = Some(n);
                    }
                    if over.is_none() && !trip.runs() {
                        over = Some(n);
                        // Not so full a floor any more, or it would be off again once it is up.
                        let filled =
                            trip.sim.world_mut().pieces.iter_mut().filter(|p| p.kind == ZombieKind::Boxer && p.parts == Parts::LEG_L);
                        filled.take(9).for_each(|p| (p.parts, p.shape) = (Parts::LEGS, Shape::Legs));
                    }
                    let Some(o) = over else { continue };
                    let of = if find(&trip.sim, id).is_some() { id } else { home };
                    // A blow throws it about: that is shown at once, and what it looks like counts once it is up.
                    let thrown = find(&trip.sim, of).is_none_or(|p| !matches!(p.mind, Mind::Roam));
                    if end == "struck" && thrown {
                        (like, over) = (None, Some(n));
                        continue;
                    }
                    if trip.apart(of) > 0.05 {
                        like = None;
                    } else {
                        like = like.or(Some(n - o));
                    }
                    if like.is_some_and(|l| n - o > l + 40) {
                        break;
                    }
                }
                let Some(like) = like else { panic!("{part:?} {end} after {after}: never looks like any other, ran on: {}", trip.runs()) };
                slowest.push((like as f32 * DT, end, part));
            }
        }
    }
    for end in ["struck", "gave up", "home gone", "joined", "run over"] {
        let worst = slowest.iter().filter(|s| s.1 == end).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        println!("{end}: like any other after {:.3} s at the latest, {:?}", worst.0, worst.2);
    }
    let worst = slowest.iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    assert!(worst.0 <= 0.3 + 1e-4, "{worst:?}");
}

/// Who sets out is heard, softly: no louder than the samurai's own quietest step, once for all of a moment, not again for half a second, and nothing
/// from further off than 12 m.
#[test]
fn setting_out_is_heard_softly_and_seldom() {
    let mut view = alone(ZombieKind::Shuffler, ARM, Mind::Roam);
    view.world.players[0].pos = Vec2::ZERO;
    for n in 1..4u32 {
        let mut more = view.world.pieces[0].clone();
        (more.id, more.origin) = (more.id + n, more.origin + n);
        view.world.pieces.push(more);
    }
    // Pictures in which something is heard, and the loudest of it.
    let mut listen = |far: f32, when: &[(u32, usize)]| {
        let mut stage = Stage::new(library());
        for p in &mut view.world.pieces {
            (p.pos, p.homeward) = (vec2(0.0, -far), false);
        }
        frames(&mut stage, &view, 60, &StageOptions::default());
        let (mut all, mut loud) = (Vec::new(), 0.0f32);
        for n in 0..90u32 {
            // One after the other, so that nobody sets out twice.
            for (p, k) in view.world.pieces.iter_mut().zip(0..) {
                p.homeward = when.iter().zip(0..).any(|(w, first)| w.0 <= n && (first..first + w.1).contains(&k));
            }
            frames(&mut stage, &view, 1, &StageOptions::default());
            assert!(stage.rumble().is_none());
            for s in stage.sounds().iter().filter(|s| s.sfx != Sfx::Moan) {
                assert!(!WARNS.contains(&s.sfx), "{s:?}");
                // What a loose arm does without a word makes no sound.
                all.push(n);
                loud = loud.max(s.gain);
            }
        }
        (all, loud)
    };
    let (one, loud) = listen(1.0, &[(5, 1)]);
    println!("heard in pictures {one:?}, gain {loud:.3} at 1 m");
    assert!(!one.is_empty() && one[0] == 5 && *one.last().unwrap() < 5 + 15, "{one:?}");
    // The samurai's quietest step is asked for at 0.30.
    assert!(loud < 0.30 / (1.0 + (1.0f32 / 9.0).powi(2)), "{loud}");
    assert_eq!(listen(1.0, &[(5, 4)]).0, one, "once for all of a moment");
    assert_eq!(listen(1.0, &[(5, 1), (20, 1), (33, 1)]).0, one, "not twice in half a second");
    assert_eq!(listen(1.0, &[(5, 1), (36, 1)]).0.len(), one.len() * 2, "but then again");
    assert!(!listen(11.5, &[(5, 1)]).0.is_empty());
    assert!(listen(12.5, &[(5, 1)]).0.is_empty(), "nothing beyond 12 m");

    // One small puff of dust, and none after it.
    let mut dust = |leaves: bool| {
        let mut stage = Stage::new(library());
        view.world.pieces.iter_mut().for_each(|p| p.homeward = false);
        frames(&mut stage, &view, 60, &StageOptions::default());
        view.world.pieces[0].homeward = leaves;
        frames(&mut stage, &view, 1, &StageOptions::default());
        let at_once = stage.particles();
        frames(&mut stage, &view, 30, &StageOptions::default());
        (at_once, stage.particles())
    };
    let ((none, later), (some, after)) = (dust(false), dust(true));
    assert!((1..=8).contains(&(some - none)) && after - later <= some - none, "{none}, {some}, then {later}, {after}");
}

/// Mark 6: far more pieces than there is room for, by the rules and through the stage: every one is drawn, whole and in its place.
#[test]
fn a_hundred_and_eighty_pieces_are_all_drawn() {
    let mut s = Sim::new(RunConfig { seed: 2, scenario: Scenario::Tryout, ..RunConfig::default() });
    let kinds = [ZombieKind::Shuffler, ZombieKind::Sprinter, ZombieKind::Boxer, ZombieKind::Hugger, ZombieKind::Drummer];
    let ground = Arena::fair();
    let mut k = 0u32;
    for n in 0..60 {
        for parts in [Parts::ALL.without(Parts::LEGS), Parts::LEG_L, Parts::LEG_R] {
            let at = loop {
                k += 1;
                let at = vec2(math::hash(k) * 46.0 - 23.0, math::hash(k ^ 0x77) * 32.0 - 16.0);
                if geom::is_free(ground, at, 0.45) {
                    break at;
                }
            };
            put(&mut s, kinds[n % 5], parts, at, Mind::Roam);
        }
    }
    let mut stage = Stage::new(library());
    let (mut most, mut over, mut longest) = (0, 0, 0.0f32);
    for n in 0..30 * 60 {
        let me = &mut s.world_mut().players[0];
        (me.pos, me.vel, me.balance, me.shield) = (vec2(0.0, 13.0), Vec2::ZERO, 3, 1.0);
        s.step(&[]);
        let view = shown_as_tryout(s.world());
        let start = std::time::Instant::now();
        stage.frame(&view, s.events(), DT, &StageOptions::default());
        longest = longest.max(start.elapsed().as_secs_f32() * 1000.0);
        check(stage.scene(), &format!("tick {n}"));
        let pieces = &view.world.pieces;
        (most, over) = (most.max(pieces.len()), over + usize::from(pieces.len() > 112));
        assert!(stage.sounds().len() <= 10, "tick {n}: {} sounds in one picture", stage.sounds().len());
        let figures: BTreeMap<PieceId, usize> = stage.figures().map(|(id, shapes)| (id, shapes.len())).collect();
        assert_eq!(figures.len(), pieces.len());
        for p in pieces {
            let own = (0..rig::JN).filter(|&j| p.parts.any(rig::part_of(j))).count();
            assert!(figures[&p.id] >= own, "tick {n}: {} shapes of {:?}", figures[&p.id], p.parts);
        }
    }
    println!("up to {most} pieces, {over} pictures with more than 112, the longest took {longest:.2} ms");
    assert!(most >= 180 && over > 30, "{most} pieces, more than 112 in {over} pictures");
}

/// A part that has to wait beside its home is on its way all the time. It looks like any other meanwhile, and runs like one on its way when it runs on.
#[test]
fn it_runs_on_after_a_wait() {
    for part in runners() {
        let mut trip = Trip::new(part, vec2(12.0, 2.0), vec2(4.0, -2.0), ZombieKind::Sprinter);
        let (id, home) = (trip.part, trip.home);
        let shown = |t: &Trip| t.told.homing().any(|i| i == id);
        (0..150).for_each(|_| trip.tick());
        assert!(trip.runs() && find(&trip.sim, id).unwrap().vel.length() < 0.5, "{part:?} does not wait");
        assert!(!shown(&trip) && trip.apart(id) < 0.05, "{part:?} is shown running and stands");
        // Its home is somewhere else all of a sudden.
        trip.sim.world_mut().pieces.iter_mut().find(|p| p.id == home).unwrap().pos = vec2(-12.0, -8.0);
        let again = (0..60).position(|_| {
            trip.tick();
            shown(&trip)
        });
        assert!(again.is_some_and(|n| n < 30), "{part:?} is shown running after {again:?} pictures");
        (0..20).for_each(|_| trip.tick());
        assert!(shown(&trip) && trip.apart(id) > 0.05, "{part:?} looks as always");
    }
}

/// Who runs home is said by the piece itself: not by the word to set out, nor by its pace.
#[test]
fn who_runs_home_is_what_the_piece_says() {
    for says in [false, true] {
        let mut view = alone(ZombieKind::Shuffler, ARM, Mind::Roam);
        let id = view.world.pieces[0].id;
        let mut stage = Stage::new(library());
        frames(&mut stage, &view, 60, &StageOptions::default());
        for n in 0..90 {
            let p = &mut view.world.pieces[0];
            // Straight on at the full pace of those who run home, and once at a pace that nobody would take for it.
            p.vel = vec2(0.0, -if n < 60 { tune::HOME_SPEED } else { 1.1 });
            (p.yaw, p.aim, p.homeward) = (PI, PI, says);
            p.pos += p.vel * DT;
            // The word comes to whoever does not run, too.
            let word = [Event::Homeward { piece: id, home: 7 }];
            stage.frame(&view, if n == 0 && !says { &word } else { &[] }, DT, &StageOptions::default());
            assert_eq!(stage.homing().any(|i| i == id), says, "picture {n}");
        }
    }
}

/// Sent off while it still lies there, it gets up first: shown running from the picture in which it is on its feet, however long that takes.
#[test]
fn whoever_is_sent_off_lying_runs_once_it_is_up() {
    for late in [0, 1, 2, 4, 40, 130] {
        let mut view = alone(ZombieKind::Shuffler, ARM, LIES);
        let id = view.world.pieces[0].id;
        let mut stage = Stage::new(library());
        frames(&mut stage, &view, 60, &StageOptions::default());
        for n in 0..160 {
            let p = &mut view.world.pieces[0];
            p.homeward = true;
            if n >= late {
                (p.mind, p.vel) = (Mind::Roam, vec2(tune::HOME_SPEED, 0.0));
                (p.yaw, p.aim) = (PI * 0.5, PI * 0.5);
                p.pos += p.vel * DT;
            }
            frames(&mut stage, &view, 1, &StageOptions::default());
            assert_eq!(stage.homing().any(|i| i == id), n >= late, "{late} pictures late, picture {n}");
        }
    }
}

/// Stuck among others it runs by the rules and does not get anywhere: what counts is how far it comes.
#[test]
fn who_is_stuck_is_not_shown_running() {
    let mut view = alone(ZombieKind::Sprinter, ARM, Mind::Roam);
    let id = view.world.pieces[0].id;
    let mut stage = Stage::new(library());
    frames(&mut stage, &view, 60, &StageOptions::default());
    for n in 0..200 {
        let p = &mut view.world.pieces[0];
        p.vel = vec2(0.0, -tune::HOME_SPEED);
        (p.yaw, p.aim, p.homeward) = (PI, PI, true);
        let stuck = (30..150).contains(&n);
        if !stuck {
            p.pos += p.vel * DT;
        }
        frames(&mut stage, &view, 1, &StageOptions::default());
        let shown = stage.homing().any(|i| i == id);
        assert!(shown || stuck, "picture {n}: it runs and is not shown so");
        assert!(!shown || !(50..150).contains(&n), "picture {n}: it is stuck and shown running");
    }
}

/// The same part can be called back and sent off again, even within the second. It is seen to set out once in two seconds at most.
#[test]
fn it_sets_out_once_however_often_it_is_sent() {
    // Dust, steps heard and pictures in which it has perked up, if it is on its way in these pictures. It stands from `stands` on, if at all.
    let fuss = |on: &[std::ops::Range<u32>], stands: std::ops::Range<u32>| {
        let mut view = alone(ZombieKind::Shuffler, ARM, Mind::Roam);
        view.world.players[0].pos = vec2(0.0, 1.0);
        let mut stage = Stage::new(library());
        frames(&mut stage, &view, 60, &StageOptions::default());
        let (mut dust, mut steps, mut perked, mut had) = (0, 0, 0, stage.particles());
        for n in 0..260u32 {
            let p = &mut view.world.pieces[0];
            // Round and round, always near.
            let turn = n as f32 * 0.06;
            (p.yaw, p.aim) = (turn, turn);
            p.vel = if stands.contains(&n) { Vec2::ZERO } else { vec2(turn.sin(), turn.cos()) * tune::HOME_SPEED };
            p.pos += p.vel * DT;
            p.homeward = on.iter().any(|o| o.contains(&n));
            frames(&mut stage, &view, 1, &StageOptions::default());
            // A petal comes by itself, a puff is three.
            dust += usize::from(stage.particles() >= had + 3);
            had = stage.particles();
            steps += stage.sounds().iter().filter(|s| s.sfx == Sfx::StepSoft && s.pitch > 1.4).count();
            perked += usize::from(stage.actors[0].perked());
        }
        (dust, steps, perked)
    };
    let on = 5..260;
    let once = fuss(std::slice::from_ref(&on), 0..0);
    assert!(once.0 == 1 && once.1 == 4 && (6..=12).contains(&once.2), "{once:?}");
    assert_eq!(fuss(&[5..20, 21..50, 51..260], 0..0), once, "again within the second");
    assert_eq!(fuss(&[on], 30..88), once, "after a wait");
    assert_eq!(fuss(&[5..30, 90..260], 30..88), once, "again within two seconds, after a rest");
    let twice = fuss(&[5..90, 150..260], 90..148);
    assert_eq!(twice, (once.0 * 2, once.1 * 2, once.2 * 2), "after two seconds and a rest");
}

/// How often something was so, for how many ticks in all, and for how many in one piece at most.
#[derive(Default)]
struct Spells {
    now: BTreeMap<PieceId, u32>,
    times: u32,
    ticks: u32,
    longest: u32,
}

impl Spells {
    /// Whom it is so of in this tick.
    fn tick(&mut self, who: &BTreeSet<PieceId>) {
        self.now.retain(|id, _| who.contains(id));
        for id in who {
            let n = self.now.entry(*id).or_default();
            *n += 1;
            self.times += u32::from(*n == 1);
            self.ticks += 1;
            self.longest = self.longest.max(*n);
        }
    }
}

impl std::fmt::Display for Spells {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} times, {} ticks, longest {}", self.times, self.ticks, self.longest)
    }
}

/// One run of the real thing, five minutes and on until enough parts have set out: who is shown running home against who runs home by the rules.
/// What was missed, if anything.
fn agrees(seed: u64) -> Option<String> {
    let mut sim = Sim::new(RunConfig { scenario: Scenario::Tryout, seed, ..RunConfig::default() });
    let mut stage = Stage::new(library());
    let (mut sent, mut ran, mut warned, mut never) = (0, 0, 0, 0);
    let (mut unseen, mut untrue, mut after) = (Spells::default(), Spells::default(), Spells::default());
    let mut on_the_way = BTreeSet::new();
    // Since when it is on its way and not shown yet, and how much of that it was getting up. Then whoever was late: how many, the longest, and of that up.
    let mut waiting = BTreeMap::<PieceId, (u32, u32)>::new();
    let (mut late, mut longest, mut upright) = (0, 0, 0);
    let (mut over, mut waits, mut waited) = (0, 0, 0);
    for n in 0..900 * TICK_HZ {
        if n >= 300 * TICK_HZ && sent > 60 {
            break;
        }
        sim.world_mut().players[0].balance = 3;
        let input = bot(sim.world(), 0, n);
        let was: BTreeMap<PieceId, Vec2> = sim.world().pieces.iter().map(|p| (p.id, p.pos)).collect();
        sim.step(&[input]);
        let left = sim.events().iter().filter(|e| matches!(e, Event::Homeward { .. })).count();
        sent += left;
        stage.frame(&shown_as_tryout(sim.world()), sim.events(), DT, &StageOptions::default());
        let pieces = &sim.world().pieces;
        let shown: BTreeSet<PieceId> = stage.homing().collect();
        let old = std::mem::replace(&mut on_the_way, pieces.iter().filter(|p| p.homeward).map(|p| p.id).collect());
        // One that is stuck or waits is on its way and does not run.
        let went = |p: &Piece| was.get(&p.id).map_or(0.0, |w| w.distance(p.pos));
        let runs: BTreeSet<PieceId> =
            pieces.iter().filter(|p| p.homeward && p.mind == Mind::Roam && went(p) > 3.0 * DT).map(|p| p.id).collect();
        ran += runs.len() as u32;
        unseen.tick(&runs.difference(&shown).copied().collect());
        untrue.tick(&shown.difference(&on_the_way).copied().collect());
        // Only just not any more, and still shown.
        after.tick(
            &shown.iter().filter(|id| !on_the_way.contains(id) && (old.contains(id) || after.now.contains_key(id))).copied().collect(),
        );
        for id in on_the_way.difference(&old) {
            waiting.insert(*id, (0, 0));
        }
        waiting.retain(|id, (ticks, lay)| {
            if shown.contains(id) {
                late += u32::from(*ticks > 0);
                longest = longest.max(*ticks);
                upright = upright.max(*ticks - *lay);
                return false;
            }
            never += u32::from(!on_the_way.contains(id));
            *ticks += 1;
            *lay += u32::from(pieces.iter().any(|p| p.id == *id && p.mind != Mind::Roam));
            on_the_way.contains(id)
        });
        warned += on_the_way.iter().filter(|id| stage.signs().any(|s| s.0 == **id && !s.1.is_empty())).count();
        // How long more than may lie about did, and how long at most without any of them setting out.
        let small = |p: &&Piece| !matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs);
        let full = pieces.iter().filter(small).count() - on_the_way.len() > tune::TRYOUT_SMALL;
        over += u32::from(full);
        waits = if full && left == 0 { waits + 1 } else { 0 };
        waited = waits.max(waited);
    }
    let share = unseen.ticks as f32 / ran.max(1) as f32;
    let line = format!(
        "seed {seed}: {sent} sent in {:.0} s; {ran} ticks of running, not shown {:.1}% ({unseen}); shown and not so {untrue}; late at the start {late}, \
         longest {longest}, {upright} of it on its feet; late at the end {after}; never shown {never}; warned of {warned} ticks; too many lay for {:.0} s, \
         {:.1} s with nobody setting out",
        sim.world().tick as f32 * DT,
        share * 100.0,
        over as f32 * DT,
        waited as f32 * DT
    );
    println!("{line}");
    let fine = sent > 60 && share < 0.03 && untrue.longest <= 18 && warned == 0;
    (!fine).then_some(line)
}

/// Plays all of them to the end, each judged by itself, and only then says which of them missed.
fn all_agree(seeds: std::ops::RangeInclusive<u64>) {
    let missed: Vec<String> = seeds.filter_map(agrees).collect();
    assert!(missed.is_empty(), "missed:\n{}", missed.join("\n"));
}

/// Who is shown running home is who runs home by the rules, and nothing warns of them: twenty runs, in five lots so that it does not take long.
#[test]
fn on_a_full_floor_the_rules_and_the_picture_agree() {
    all_agree(1..=4);
}

#[test]
fn on_a_full_floor_they_agree_in_four_more() {
    all_agree(904001..=904004);
}

#[test]
fn on_a_full_floor_they_agree_in_another_four() {
    all_agree(904005..=904008);
}

#[test]
fn on_a_full_floor_they_agree_in_yet_another_four() {
    all_agree(904009..=904012);
}

#[test]
fn on_a_full_floor_they_agree_in_the_last_four() {
    all_agree(904013..=904016);
}

/// While the game stands still a host may go on naming parts that set out, each with a number of its own. No more of them are remembered than there can be
/// parts, and afterwards everything is as it was.
#[test]
fn who_sets_out_while_it_stands_still_is_not_remembered_for_ever() {
    let mut view = alone(ZombieKind::Shuffler, ARM, Mind::Roam);
    let part = view.world.pieces[0].clone();
    let mut stage = Stage::new(library());
    stage.frame(&view, &[], DT, &StageOptions::default());
    let named = |from: u32| (from..from + 40).map(|id| Piece { id, origin: id, homeward: true, ..part.clone() }).collect::<Vec<_>>();
    view.phase = Phase::Paused { by: 0 };
    for n in 0..100 {
        view.world.pieces = named(1000 + 40 * n);
        stage.frame(&view, &[], 0.0, &StageOptions::default());
        assert!(stage.set_out.len() <= tune::CEILING, "{} after {n} pictures", stage.set_out.len());
    }
    assert_eq!(stage.set_out.last().map(|s| s.0), Some(4999), "the newest are kept");
    // It goes on: they are forgotten in their time, and the next one is seen to set out, once.
    view.phase = Phase::Playing;
    view.world.pieces = named(4960);
    for _ in 0..130 {
        view.world.tick += 1;
        stage.frame(&view, &[], DT, &StageOptions::default());
    }
    assert!(stage.set_out.is_empty());
    view.world.pieces = named(4961);
    stage.frame(&view, &[], DT, &StageOptions::default());
    assert_eq!(stage.set_out.iter().map(|s| s.0).collect::<Vec<_>>(), [5000]);
    // Another game knows nothing of it.
    view.world.tick = 0;
    view.world.pieces = named(9000);
    view.world.pieces.iter_mut().for_each(|p| p.homeward = false);
    stage.frame(&view, &[], DT, &StageOptions::default());
    assert!(stage.set_out.is_empty());
}

/// In the game itself there are never nearly as many at once, so nobody is ever forgotten too early.
#[test]
fn never_do_so_many_set_out_at_once() {
    let mut most = 0;
    for (seed, players) in [(1, 1), (2, 2), (3, 4), (4, 4)] {
        let mut sim = Sim::new(RunConfig { seed, players, scenario: Scenario::Night, ..RunConfig::default() });
        let mut stage = Stage::new(library());
        for n in 0..18_000 {
            for s in &mut sim.world_mut().players {
                s.balance = 3;
            }
            let inputs: Vec<_> = (0..players as usize).map(|k| bot(sim.world(), k, n)).collect();
            sim.step(&inputs);
            let mut view = view_of(sim.world());
            view.config.scenario = Scenario::Night;
            stage.frame(&view, sim.events(), DT, &StageOptions::default());
            most = most.max(stage.set_out.len());
        }
    }
    println!("at most {most} at once, room for {}", tune::CEILING);
    assert!(most > 0 && most <= tune::CEILING / 2, "{most}");
}
