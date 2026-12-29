//! What only the Rammer, the Lobber and the Stitcher do, measured on the triangles that are drawn.

use super::*;
use rig::J;

const NEW: [ZombieKind; 3] = [ZombieKind::Rammer, ZombieKind::Lobber, ZombieKind::Stitcher];
const FIVE: [ZombieKind; 5] = [ZombieKind::Shuffler, ZombieKind::Sprinter, ZombieKind::Rammer, ZombieKind::Lobber, ZombieKind::Stitcher];
const UPPER: Parts = Parts::ALL.without(Parts::LEGS);
const LIMB_L: Parts = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
const LIMB_R: Parts = Parts::ARM_R.with(Parts::PALM_R).with(Parts::FINGERS_R);

fn alone(kind: ZombieKind, parts: Parts, mind: Mind) -> View {
    let mut sim = quiet(1);
    become_(&mut sim, kind, parts, vec2(0.0, -3.0));
    let w = sim.world_mut();
    w.players[0].pos = vec2(0.0, 7.0);
    w.pieces[0].mind = mind;
    view_of(w)
}

/// Every vertex that is drawn of the zombie, with the joint it hangs from.
fn skin(stage: &Stage, joint: impl Fn(usize) -> bool) -> Vec<Vec3> {
    let a = &stage.actors[0];
    let rig = &stage.zombies[rig::body((a.kind, a.legs))];
    let head = paint::head_of(a.origin);
    let of: Vec<u32> = (0..rig::JN).filter(|&j| joint(j)).filter_map(|j| rig.mesh_of(j, head)).map(|m| m.0).collect();
    let all = stage.scene().instances.iter().filter(|i| of.contains(&i.mesh.0));
    all.flat_map(|i| models().1.positions(i.mesh).into_iter().map(|p| i.transform.transform_point3(p)).collect::<Vec<_>>()).collect()
}

fn lowest(points: &[Vec3]) -> f32 {
    points.iter().map(|p| p.y).fold(f32::MAX, f32::min)
}

fn fists(j: usize) -> bool {
    [J::PalmL, J::FingersL, J::PalmR, J::FingersR].iter().any(|&h| h as usize == j)
}

/// One thing after another: how long, how fast it goes meanwhile, and what the rules say it is at.
type Beat = (f32, f32, fn(f32) -> Mind);

fn beat(long: f32, speed: f32, mind: fn(f32) -> Mind) -> Beat {
    (long, speed, mind)
}

fn life(shape: Shape, kind: ZombieKind) -> Vec<Beat> {
    let mut all: Vec<Beat> = vec![beat(0.8, 0.0, |_| Mind::Roam), beat(1.6, 1.3, |_| Mind::Roam)];
    let blow: Vec<Beat> = match (shape, kind) {
        (Shape::Whole, ZombieKind::Rammer) => vec![
            beat(1.4, 0.0, |t| Mind::WindUp { attack: AttackKind::Ram, t, total: 1.4 }),
            beat(1.5, 7.0, |t| Mind::Strike { attack: AttackKind::Ram, t, total: 1.5 }),
            beat(2.4, 0.0, |t| Mind::Recover { t, total: 2.4 }),
        ],
        (Shape::Upper, ZombieKind::Rammer) => vec![
            beat(1.2, 0.0, |t| Mind::WindUp { attack: AttackKind::Slam, t, total: 1.2 }),
            beat(0.2, 0.0, |t| Mind::Strike { attack: AttackKind::Slam, t, total: 0.2 }),
            beat(1.3, 0.0, |t| Mind::Recover { t, total: 1.3 }),
        ],
        (Shape::Legs, ZombieKind::Rammer) => vec![
            beat(1.0, 0.0, |t| Mind::WindUp { attack: AttackKind::Ram, t, total: 1.0 }),
            beat(1.2, 5.0, |t| Mind::Strike { attack: AttackKind::Ram, t, total: 1.2 }),
            beat(1.5, 0.0, |t| Mind::Recover { t, total: 1.5 }),
        ],
        (Shape::Whole | Shape::Upper, ZombieKind::Lobber) => vec![
            beat(0.8, 0.0, |t| Mind::WindUp { attack: AttackKind::Swat, t, total: 0.8 }),
            beat(0.2, 0.0, |t| Mind::Strike { attack: AttackKind::Swat, t, total: 0.2 }),
            beat(0.9, 0.0, |t| Mind::Recover { t, total: 0.9 }),
            beat(1.2, 0.0, |t| Mind::WindUp { attack: AttackKind::Throw, t, total: 1.2 }),
            beat(0.2, 0.0, |t| Mind::Strike { attack: AttackKind::Throw, t, total: 0.2 }),
            beat(0.9, 0.0, |t| Mind::Recover { t, total: 0.9 }),
        ],
        (Shape::Legs, _) => vec![
            beat(0.6, 0.0, |t| Mind::WindUp { attack: AttackKind::Kick, t, total: 0.6 }),
            beat(0.2, 0.0, |t| Mind::Strike { attack: AttackKind::Kick, t, total: 0.2 }),
            beat(0.6, 0.0, |t| Mind::Recover { t, total: 0.6 }),
        ],
        _ => vec![
            beat(0.8, 0.0, |t| Mind::WindUp { attack: AttackKind::Swat, t, total: 0.8 }),
            beat(0.2, 0.0, |t| Mind::Strike { attack: AttackKind::Swat, t, total: 0.2 }),
            beat(0.9, 0.0, |t| Mind::Recover { t, total: 0.9 }),
        ],
    };
    all.extend(blow);
    if shape == Shape::Whole {
        all.push(beat(1.2, 0.0, |t| Mind::Tripped { t, total: 1.2 }));
    }
    all.push(beat(1.0, 1.3, |_| Mind::Roam));
    all
}

/// Each new one, whole and in every half, through all it does: nothing of it leaps, and nothing of it ploughs through the floor.
#[test]
fn the_new_ones_move_without_a_leap_and_above_the_floor() {
    let mut told = Vec::new();
    for kind in NEW {
        for parts in
            [Parts::ALL, Parts::ALL.without(LIMB_R), UPPER, UPPER.without(LIMB_L), UPPER.without(LIMB_L).without(LIMB_R), Parts::LEGS]
        {
            let shape = cut::shape_of(parts);
            let mut view = alone(kind, parts, Mind::Roam);
            let mut stage = Stage::new(library());
            frames(&mut stage, &view, 30, &StageOptions::default());
            let mut old = stage.actors[0].at;
            let (mut deepest, mut furthest) = ((0.0f32, String::new()), (0.0f32, String::new()));
            for (beat, (long, speed, mind)) in life(shape, kind).into_iter().enumerate() {
                for n in 0..(long / DT) as u32 {
                    let p = &mut view.world.pieces[0];
                    p.mind = mind(n as f32 * DT);
                    p.vel = vec2(0.0, speed);
                    p.pos.y += speed * DT;
                    // Nobody runs into the samurai here.
                    view.world.players[0].pos.y = view.world.pieces[0].pos.y + 7.0;
                    frames(&mut stage, &view, 1, &StageOptions::default());
                    check(stage.scene(), "a new one");
                    let a = &stage.actors[0];
                    let what = || format!("{kind:?} {parts:?}, beat {beat}, picture {n}");
                    for j in (0..rig::JN).filter(|&j| a.parts.any(rig::part_of(j))) {
                        let leap = a.at[j].distance(old[j]) - speed * DT;
                        if leap > furthest.0 {
                            furthest = (leap, format!("{}: joint {j}", what()));
                        }
                    }
                    old = a.at;
                    let low = -lowest(&skin(&stage, |_| true));
                    if low > deepest.0 {
                        let of = (0..rig::JN).filter(|&j| a.parts.any(rig::part_of(j)));
                        let j = of.min_by(|&x, &y| lowest(&skin(&stage, |j| j == x)).total_cmp(&lowest(&skin(&stage, |j| j == y))));
                        deepest = (low, format!("{}: joint {j:?}", what()));
                    }
                }
            }
            told.push((furthest, deepest));
        }
    }
    for (leap, low) in &told {
        println!("leaps {:.3} m ({}), {:.3} m into the floor ({})", leap.0, leap.1, low.0, low.1);
    }
    // As the older kinds are held to, and a hand's breadth of the floor.
    assert!(told.iter().all(|t| t.0 .0 < 0.48), "something leaps");
    assert!(told.iter().all(|t| t.1 .0 < 0.10), "something is in the floor");
}

/// A Stitcher's bare torso rocks along on its cut end, and its needle hangs lower than that. How far it is tipped to that side as it sets out goes by
/// the clock: it stays out of the floor whenever that is.
#[test]
fn a_stitchers_needle_stays_out_of_the_floor_whenever_it_sets_out() {
    let mut worst = (0.0f32, String::new());
    for start in (0..400u32).step_by(16) {
        let mut view = alone(ZombieKind::Stitcher, UPPER.without(LIMB_L).without(LIMB_R), Mind::Roam);
        view.world.tick += start;
        let mut stage = Stage::new(library());
        for n in 0..90 {
            view.world.tick += 1;
            let p = &mut view.world.pieces[0];
            p.vel = vec2(0.0, if n < 40 { 0.0 } else { 1.3 });
            p.pos += p.vel * DT;
            frames(&mut stage, &view, 1, &StageOptions::default());
            let low = -lowest(&skin(&stage, |_| true));
            if low > worst.0 {
                worst = (low, format!("set out in tick {}, picture {n}", start + 40));
            }
        }
    }
    println!("{:.3} m into the floor ({})", worst.0, worst.1);
    // As above.
    assert!(worst.0 < 0.10, "{worst:?}");
}

/// The circle says when: up over its head before, down on the floor in the tick in which it hurts, with both fists or the one it has.
#[test]
fn a_slam_is_on_the_floor_as_it_hurts() {
    for parts in [UPPER, UPPER.without(LIMB_L), UPPER.without(LIMB_R), Parts::ALL] {
        let mut view = alone(ZombieKind::Rammer, parts, Mind::Roam);
        let mut stage = Stage::new(library());
        frames(&mut stage, &view, 30, &StageOptions::default());
        let total = tune::SLAM.wind;
        for n in 0..(total / DT) as u32 {
            view.world.pieces[0].mind = Mind::WindUp { attack: AttackKind::Slam, t: n as f32 * DT, total };
            frames(&mut stage, &view, 1, &StageOptions::default());
            if n as f32 * DT > 0.6 * total && (n as f32 * DT) < 0.8 * total {
                let head = stage.actors[0].joint(J::Head).expect("a head").y;
                let up = skin(&stage, fists).iter().map(|p| p.y).fold(0.0, f32::max);
                assert!(up > head + 0.35, "{parts:?}, {n}: its fists are at {up:.2} m, its head at {head:.2} m");
            }
        }
        for n in 0..8 {
            view.world.pieces[0].mind = Mind::Strike { attack: AttackKind::Slam, t: n as f32 * DT, total: 0.2 };
            frames(&mut stage, &view, 1, &StageOptions::default());
            let low = lowest(&skin(&stage, fists));
            println!("{parts:?}, {n} pictures after the hit: {low:.3} m");
            assert!(
                n == 0 || (-0.10..0.12).contains(&low),
                "{parts:?}, {n} pictures after the hit: its fists are {low:.2} m off the floor"
            );
        }
    }
}

/// Nothing of a running Rammer is further ahead than its forehead, and that is where a samurai's body is.
#[test]
fn a_rammer_comes_forehead_first() {
    let mut view = alone(ZombieKind::Rammer, Parts::ALL, Mind::Roam);
    let mut stage = Stage::new(library());
    frames(&mut stage, &view, 20, &StageOptions::default());
    for n in 0..70 {
        let p = &mut view.world.pieces[0];
        p.mind = Mind::Strike { attack: AttackKind::Ram, t: n as f32 * DT, total: 1.5 };
        (p.vel.y, p.pos.y) = (7.0, p.pos.y + 7.0 * DT);
        frames(&mut stage, &view, 1, &StageOptions::default());
        if n < 25 {
            continue;
        }
        let ahead = |points: Vec<Vec3>| points.into_iter().max_by(|a, b| a.z.total_cmp(&b.z)).expect("a point");
        let head = ahead(skin(&stage, |j| (J::Head as usize..=J::Jaw as usize).contains(&j)));
        let rest = ahead(skin(&stage, |j| !(J::Head as usize..=J::Jaw as usize).contains(&j)));
        assert!(head.z > rest.z, "picture {n}: something is {:.2} m ahead of its head", rest.z - head.z);
        assert!((0.5..1.5).contains(&head.y), "picture {n}: its forehead is at {:.2} m", head.y);
    }
}

/// Which cells of the picture somebody covers, seen as the camera of the game sees them.
fn outline(stage: &Stage) -> BTreeSet<(i32, i32)> {
    let (camera, a) = (&stage.scene().camera, &stage.actors[0]);
    let ahead = (camera.target - camera.eye).normalize();
    let side = ahead.cross(Vec3::Y).normalize();
    let up = side.cross(ahead);
    let foot = flat(vec2(a.pos.x, a.pos.z));
    // Two pixels of a phone.
    let cell = |x: f32| (x / 0.045).floor() as i32;
    let mut out = BTreeSet::new();
    for p in skin(stage, |_| true) {
        let d = p - foot;
        let (x, y) = (cell(d.dot(side)), cell(d.dot(up)));
        // Vertices are further apart than cells in places.
        out.extend([(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]);
    }
    out
}

/// What a kind is must be told by its outline: no two of the five may cover each other more than the Shuffler and the Sprinter do, whom everybody
/// has told apart from the first day. Walking, from eight sides.
#[test]
fn the_five_are_told_apart_by_their_outlines() {
    let walk = |kind: ZombieKind| -> Vec<BTreeSet<(i32, i32)>> {
        let mut out = Vec::new();
        for k in 0..8 {
            let mut view = alone(kind, Parts::ALL, Mind::Roam);
            let yaw = k as f32 * PI / 4.0;
            let way = vec2(yaw.sin(), yaw.cos()) * 1.3;
            (view.world.pieces[0].yaw, view.world.pieces[0].vel, view.world.pieces[0].pos) = (yaw, way, vec2(0.0, 3.0));
            let mut stage = Stage::new(library());
            for _ in 0..40 + k * 5 {
                view.world.pieces[0].pos += way * DT;
                frames(&mut stage, &view, 1, &StageOptions::default());
            }
            out.push(outline(&stage));
        }
        out
    };
    let all = FIVE.map(walk);
    let alike = |a: usize, b: usize| {
        let share = |(x, y): (&BTreeSet<_>, &BTreeSet<_>)| x.intersection(y).count() as f32 / x.union(y).count() as f32;
        all[a].iter().zip(&all[b]).map(share).sum::<f32>() / 8.0
    };
    let known = alike(0, 1);
    let mut close = Vec::new();
    for (a, one) in FIVE.iter().enumerate() {
        for (b, other) in FIVE.iter().enumerate().skip(a + 1) {
            let k = alike(a, b);
            println!("{one:?} and {other:?}: {:.0} % of their outlines in common", k * 100.0);
            if k > known + 1e-6 {
                close.push(format!("{one:?} and {other:?}"));
            }
        }
    }
    assert!(close.is_empty(), "more alike than Shuffler and Sprinter ({:.0} %): {close:?}", known * 100.0);
}
