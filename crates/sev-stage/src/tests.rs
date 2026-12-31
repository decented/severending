//! The stage against the real rules and the real models.

use super::*;
use glam::{vec2, Mat4, Quat};
use sev_net::{Phase, View};
use sev_render::{load_library, MeshStore};
use sev_sim::*;
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

mod bumps;
mod ending;
mod halves;
mod home;
mod lobbing;
mod newcomers;
mod ramming;
mod signs;
mod tryout;
mod warnings;

fn library() -> &'static Library {
    &models().0
}

fn models() -> &'static (Library, MeshStore) {
    static L: OnceLock<(Library, MeshStore)> = OnceLock::new();
    L.get_or_init(|| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/assets/models");
        let names = [
            "zombie_shuffler",
            "zombie_sprinter",
            "zombie_boxer",
            "zombie_hugger",
            "zombie_drummer",
            "zombie_stitcher",
            "zombie_rammer",
            "zombie_lobber",
            "samurai_a",
            "samurai_b",
            "samurai_c",
            "samurai_d",
            "props",
        ];
        let files: Vec<(&str, Vec<u8>)> =
            names.iter().map(|n| (*n, std::fs::read(dir.join(format!("{n}.glb"))).unwrap_or_else(|e| panic!("{n}.glb: {e}")))).collect();
        let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        load_library(&files).expect("models")
    })
}

fn view_of(world: &World) -> View {
    View {
        world: world.clone(),
        config: RunConfig::default(),
        seats: Vec::new(),
        me: 0,
        phase: Phase::Playing,
        rtt_ms: None,
        partner_left: false,
    }
}

fn quiet(players: u8) -> Sim {
    Sim::new(RunConfig { players, scenario: Scenario::Quiet, aim_assist: false, ..RunConfig::default() })
}

fn become_(sim: &mut Sim, kind: ZombieKind, parts: Parts, pos: Vec2) {
    let p = &mut sim.world_mut().pieces[0];
    (p.kind, p.parts, p.shape, p.pos, p.yaw) = (kind, parts, cut::shape_of(parts), pos, 0.0);
    p.legs = kind;
}

/// Runs about, swings at whatever is near, jumps and rolls now and then.
fn bot(w: &World, me: usize, n: u32) -> PlayerInput {
    let s = &w.players[me];
    let round = n as f32 * 0.012 + me as f32 * 2.0;
    let mv = (vec2(round.sin() * 7.0, round.cos() * 5.0) - s.pos).clamp_length_max(1.0);
    let num = n / 38 + 1;
    let near = w.pieces.iter().any(|p| p.pos.distance(s.pos) < 2.8);
    let action = match num % 11 {
        0 => Action::Spin { clockwise: num.is_multiple_of(2) },
        4 => Action::Jump,
        7 => Action::Roll,
        k if near => {
            Action::Slash([Swing::Right, Swing::Left, Swing::DownRight, Swing::UpLeft, Swing::DownLeft, Swing::UpRight][k as usize % 6])
        }
        _ => Action::Ping,
    };
    PlayerInput { mv, action: Some(action), action_num: num }
}

fn check(scene: &Scene, what: &str) {
    let ok = |v: Vec3, far: f32| v.is_finite() && v.length() < far;
    for i in &scene.instances {
        assert!(i.transform.is_finite(), "{what}: {:?}", i.transform);
        assert!(ok(i.transform.w_axis.truncate(), 60.0), "{what}: {:?}", i.transform.w_axis);
        assert!(i.flash.is_finite() && i.glow.iter().all(|g| g.is_finite()), "{what}");
    }
    for d in &scene.decals {
        assert!(ok(d.pos, 60.0) && d.yaw.is_finite() && d.size.is_finite() && d.color.iter().all(|c| c.is_finite()), "{what}: {d:?}");
    }
    for t in &scene.trails {
        assert!(t.points.iter().all(|p| ok(p.0, 60.0) && ok(p.1, 60.0)), "{what}");
    }
    for s in &scene.sprites {
        assert!(ok(s.pos, 80.0) && s.size.is_finite(), "{what}: {s:?}");
    }
    let c = &scene.camera;
    assert!(ok(c.eye, 80.0) && ok(c.target, 60.0) && c.eye.distance(c.target) > 5.0, "{what}: {c:?}");
}

#[test]
fn every_scenario_stays_finite_for_a_minute() {
    for (scenario, players) in
        [(Scenario::Run, 2), (Scenario::FirstMinute, 1), (Scenario::Stress, 2), (Scenario::Quiet, 1), (Scenario::Tryout, 1)]
    {
        let mut sim = Sim::new(RunConfig { players, scenario, seed: 3, ..RunConfig::default() });
        let mut stage = Stage::new(library());
        let mut most = (0, 0);
        for n in 0..3600u32 {
            if n % 200 != 199 {
                for s in &mut sim.world_mut().players {
                    s.balance = s.balance.max(2);
                }
            }
            let inputs = [bot(sim.world(), 0, n), if players > 1 { bot(sim.world(), 1, n) } else { PlayerInput::default() }];
            sim.step(&inputs);
            // Pauses, hiccups and spikes as well as steady frames.
            let dt = match n % 97 {
                13 => 0.0,
                29 => 0.1,
                41 => 0.02,
                _ => DT,
            };
            let opts = StageOptions { gesture_active: n % 50 < 8, reduced_motion: n > 3000, ..Default::default() };
            let mut view = view_of(sim.world());
            view.config.scenario = scenario;
            check(stage.frame(&view, sim.events(), dt, &opts), &format!("{scenario:?} at tick {n}"));
            assert!(stage.sounds().len() <= 10);
            assert!(stage.sounds().iter().all(|s| s.gain.is_finite() && s.gain <= 1.0 && s.pan.abs() <= 1.0 && s.pitch > 0.3));
            assert!(stage.scene().lights.len() < 64);
            most = (most.0.max(stage.particles()), most.1.max(stage.scene().instances.len()));
        }
        assert!(most.0 <= 400, "{scenario:?}: {} particles", most.0);
        println!("{scenario:?}: at most {} particles, {} instances", most.0, most.1);
    }
}

#[test]
fn the_menu_stays_finite_and_populated() {
    let mut stage = Stage::new(library());
    let world = World {
        tick: 0,
        players: Vec::new(),
        pieces: Vec::new(),
        offer: None,
        score: Score::default(),
        stalls: Default::default(),
        rescues: 0,
        over: None,
        place: Default::default(),
        bell: Default::default(),
        ways: Vec::new(),
        circles: Vec::new(),
        places: Vec::new(),
    };
    let view = view_of(&world);
    for _ in 0..3600 {
        let scene = stage.frame(&view, &[], DT, &StageOptions { menu: true, ..Default::default() });
        check(scene, "menu");
        assert!(scene.instances.len() > 80);
        assert!(scene.decals.iter().all(|d| d.shape == DecalShape::Blob), "nobody attacks on the front page");
    }
    assert!(matches!(stage.mood(), Mood::Menu));
}

/// Every mask that any chain of cuts can make, and those the stress scene starts with.
fn reachable(kind: ZombieKind) -> BTreeSet<u16> {
    let mut seen = BTreeSet::from([Parts::ALL.0]);
    let mut todo = vec![Parts::ALL];
    let swings = [
        None,
        Some(Swing::Left),
        Some(Swing::Right),
        Some(Swing::UpLeft),
        Some(Swing::UpRight),
        Some(Swing::DownLeft),
        Some(Swing::DownRight),
    ];
    while let Some(parts) = todo.pop() {
        for swing in swings {
            for k in 0..8 {
                let axis = Vec2::from_angle(k as f32 * PI / 4.0 + 0.1);
                if let cut::Outcome::Cut { loose, .. } = cut::choose_seam(kind, parts, swing, Vec2::ZERO, 0.0, axis) {
                    for half in [loose, parts.without(loose)] {
                        if seen.insert(half.0) {
                            todo.push(half);
                        }
                    }
                }
            }
        }
    }
    let hand_r = Parts::PALM_R.with(Parts::FINGERS_R);
    seen.extend([Parts::ARM_L.0, Parts::PALM_L.with(Parts::FINGERS_L).0, Parts::ARM_R.with(hand_r).0]);
    // Only the Try-out cuts legs apart.
    seen.extend([Parts::LEG_L.0, Parts::LEG_R.0]);
    seen
}

/// Whether a mask shows a node, worked out from the names alone.
fn shows(parts: Parts, name: &str) -> bool {
    // A model carries spare heads, `head_1` and `head_2` with their eyelids and jaws. None is chosen yet, so none is drawn.
    let head = ["head", "eyelid", "jaw"].iter().any(|h| name.starts_with(h));
    if head && (name.ends_with("_1") || name.ends_with("_2")) {
        return false;
    }
    if let Some(owner) = parts_of_node(name) {
        return parts.any(owner);
    }
    // On bodies of two kinds only.
    if name.starts_with("seam_") {
        return false;
    }
    let words: Vec<&str> = name.split('_').collect();
    let left = words.contains(&"l");
    let pick = |l, r| if left { l } else { r };
    let (arm, palm, fingers) =
        (pick(Parts::ARM_L, Parts::ARM_R), pick(Parts::PALM_L, Parts::PALM_R), pick(Parts::FINGERS_L, Parts::FINGERS_R));
    let (own, other) = match (words[1], *words.last().expect("a name")) {
        ("waist", "pelvis") => (Parts::LEGS, Parts::HEAD_TORSO),
        ("waist", "torso") => (Parts::HEAD_TORSO, Parts::LEGS),
        ("shoulder", "torso") => (Parts::HEAD_TORSO, arm),
        ("shoulder", "arm") => (arm, Parts::HEAD_TORSO),
        ("wrist", "arm") => (arm, palm),
        ("wrist", "hand") => (palm, arm),
        ("fingers", "palm") => (palm, fingers),
        ("fingers", "fingers") => (fingers, palm),
        ("hip", _) => (pick(Parts::LEG_L, Parts::LEG_R), Parts::LEGS),
        _ => panic!("unknown node {name}"),
    };
    parts.has(own) && !parts.any(other)
}

#[test]
fn exactly_the_parts_of_the_mask_are_shown() {
    let lib = library();
    let mut masks = 0;
    let kinds = [
        (ZombieKind::Shuffler, &lib.shuffler),
        (ZombieKind::Sprinter, &lib.sprinter),
        (ZombieKind::Boxer, &lib.boxer),
        (ZombieKind::Hugger, &lib.hugger),
        (ZombieKind::Drummer, &lib.drummer),
        (ZombieKind::Stitcher, &lib.stitcher),
        (ZombieKind::Rammer, &lib.rammer),
        (ZombieKind::Lobber, &lib.lobber),
    ];
    for (kind, model) in kinds {
        for bits in reachable(kind) {
            let parts = Parts(bits);
            masks += 1;
            let mut sim = quiet(1);
            become_(&mut sim, kind, parts, vec2(0.0, -4.0));
            sim.world_mut().players.clear();
            let mut stage = Stage::new(lib);
            let scene = stage.frame(&view_of(sim.world()), &[], DT, &StageOptions::default());
            let shown: BTreeSet<u32> = scene.instances.iter().map(|i| i.mesh.0).collect();
            assert_eq!(shown.len(), scene.instances.len(), "nothing is drawn twice");
            let expected: BTreeSet<u32> =
                model.nodes.iter().filter(|n| n.mesh.is_some() && shows(parts, &n.name)).filter_map(|n| n.mesh).map(|m| m.0).collect();
            let name = |id: &u32| model.nodes.iter().find(|n| n.mesh.is_some_and(|m| m.0 == *id)).map(|n| n.name.clone());
            let missing: Vec<_> = expected.difference(&shown).map(name).collect();
            let extra: Vec<_> = shown.difference(&expected).map(name).collect();
            assert!(missing.is_empty() && extra.is_empty(), "{kind:?} {bits:#b}: missing {missing:?}, extra {extra:?}");
        }
    }
    println!("{masks} masks");
    assert!(masks > 30);
}

type Joints = BTreeMap<(u32, u32), (Vec3, Quat)>;

/// Where every body mesh of every zombie is, by origin and mesh, so that a part keeps its key through a cut.
fn joints(stage: &Stage, world: &World) -> Joints {
    let mut all = Joints::new();
    for (a, _) in stage.actors.iter().zip(&world.pieces) {
        for j in 0..rig::JN {
            if a.parts.any(rig::part_of(j)) {
                all.insert((a.origin, j as u32), (a.at[j], a.turn[j]));
            }
        }
    }
    all
}

#[test]
fn nothing_pops_at_a_cut_or_a_change_of_mind() {
    let mut worst = (f32::MIN, String::new());
    let mut worst_cut = (0.0f32, String::new());
    let mut cuts = 0;
    let mut table: BTreeMap<String, (f32, u32)> = BTreeMap::new();
    for (scenario, seed) in [(Scenario::Stress, 5), (Scenario::Run, 11), (Scenario::Stress, 6)] {
        let mut sim = Sim::new(RunConfig { players: 2, scenario, seed, ..RunConfig::default() });
        let mut stage = Stage::new(library());
        let mut before = Joints::new();
        let mut was: BTreeMap<u32, Piece> = BTreeMap::new();
        for n in 0..2400u32 {
            for s in &mut sim.world_mut().players {
                s.balance = 3;
            }
            let inputs = [bot(sim.world(), 0, n), bot(sim.world(), 1, n)];
            sim.step(&inputs);
            stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
            let now = joints(&stage, sim.world());
            let cut: BTreeSet<u32> = sim
                .events()
                .iter()
                .filter_map(|e| if let Event::Cut { kept, loose, .. } = e { Some([*kept, *loose]) } else { None })
                .flatten()
                .collect();
            cuts += cut.len() / 2;
            let here: BTreeSet<u32> = sim.world().pieces.iter().map(|p| p.id).collect();
            for (key, (at, _)) in &now {
                let part = rig::part_of(key.1 as usize);
                let p = sim.world().pieces.iter().find(|p| p.origin == key.0 && p.parts.any(part)).expect("a piece");
                // Whose a part is may change as it lies there, if somebody else puts on the one like it: it is followed, and not its name. One that
                // has just been put on was the nearest of those that are gone.
                let gone = was.values().filter(|o| !here.contains(&o.id) && o.parts.any(part));
                let from = match was.get(&p.id) {
                    Some(o) if o.parts.any(part) => o.origin,
                    Some(o) => gone.min_by(|a, b| a.pos.distance(o.pos).total_cmp(&b.pos.distance(o.pos))).map_or(key.0, |o| o.origin),
                    None => key.0,
                };
                let Some((old, _)) = before.get(&(from, key.1)) else { continue };
                let step = at.distance(*old);
                let what = || {
                    format!(
                        "{scenario:?} tick {n}: {:?} {:?} joint {} was {:?} now {:?}",
                        p.kind,
                        p.shape,
                        key.1,
                        was.get(&p.id).map(|p| p.mind),
                        p.mind
                    )
                };
                if !cut.contains(&p.id) {
                    let name = |m: &Mind| format!("{m:?}").split([' ', '{']).next().unwrap_or("").to_string();
                    let attack = if let Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } = p.mind {
                        format!("{attack:?}")
                    } else {
                        String::new()
                    };
                    let row = format!(
                        "{:?} {:?} {} -> {} {attack}",
                        p.kind,
                        p.shape,
                        was.get(&p.id).map(|p| name(&p.mind)).unwrap_or_default(),
                        name(&p.mind)
                    );
                    let e = table.entry(row).or_default();
                    if step > e.0 {
                        *e = (step, key.1);
                    }
                }
                if cut.contains(&p.id) {
                    if step > worst_cut.0 {
                        worst_cut = (step, what());
                    }
                } else {
                    // Swinging limbs go up to about three times as fast as the body; a strike is over in a few frames.
                    let gone = was.get(&p.id).map_or(0.0, |o| o.pos.distance(p.pos));
                    let own = if matches!(p.mind, Mind::Strike { .. }) { 0.55 } else { 0.45 };
                    let over = step - own - 3.0 * gone;
                    if over > worst.0 {
                        worst = (over, what());
                    }
                }
            }
            before = now;
            was = sim.world().pieces.iter().map(|p| (p.id, p.clone())).collect();
        }
    }
    let mut table: Vec<_> = table.into_iter().collect();
    table.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
    for (what, (step, joint)) in table.iter().take(25) {
        println!("{step:.3} m  joint {joint:2}  {what}");
    }
    println!(
        "{cuts} cuts. Largest step of a joint in one frame: {:.3} m at a cut ({}), {:.3} m over the allowance otherwise ({})",
        worst_cut.0, worst_cut.1, worst.0, worst.1
    );
    assert!(cuts > 40, "only {cuts} cuts");
    assert!(worst_cut.0 < 0.05, "{:.3} m: {}", worst_cut.0, worst_cut.1);
    assert!(worst.0 < 0.0, "{:.3} m: {}", worst.0, worst.1);
}

#[test]
fn the_samurai_never_pops() {
    // Going steadily, and in the first moments of something new.
    let mut worst = [(0.0f32, String::new()), (0.0f32, String::new())];
    let mut flicker = (0.0f32, String::new());
    let mut flickers = 0;
    let mut seen = BTreeSet::new();
    for seed in 1..=8 {
        let mut sim = Sim::new(RunConfig { players: 2, scenario: Scenario::Run, seed, ..RunConfig::default() });
        let mut stage = Stage::new(library());
        let mut before: Option<[Vec<Vec3>; 2]> = None;
        let mut older: Option<[Vec<Vec3>; 2]> = None;
        let mut since: [(String, u32); 2] = Default::default();
        for n in 0..5400u32 {
            // Knocked down on schedule, and helped up again.
            if n % 900 == 700 {
                let w = sim.world_mut();
                let at = w.players[0].pos;
                let b = &mut w.players[1];
                (b.stance, b.balance, b.pos) = (Stance::Down { t: 0.0 }, 0, at + vec2(0.0, 1.0));
                (before, older) = (None, None);
            }
            let fallen = matches!(sim.world().players[1].stance, Stance::Down { .. });
            for s in &mut sim.world_mut().players {
                s.balance = s.balance.max(u8::from(!matches!(s.stance, Stance::Down { .. })) * 2);
            }
            let first = if fallen && n % 900 > 740 { PlayerInput::default() } else { bot(sim.world(), 0, n) };
            let inputs = [first, bot(sim.world(), 1, n)];
            sim.step(&inputs);
            stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
            let now = [0, 1].map(|k| stage.heroes[k].body(sim.world().players[k].pos));
            for (k, s) in sim.world().players.iter().enumerate() {
                let name = format!("{:?}", s.stance).split(' ').next().unwrap_or("").to_string();
                since[k] = if since[k].0 == name { (name.clone(), since[k].1 + 1) } else { (name.clone(), 0) };
                let new = usize::from(since[k].1 < 11);
                seen.insert(name);
                let Some(old) = &before else { continue };
                for (j, (a, b)) in now[k].iter().zip(&old[k]).enumerate() {
                    // Out and back again within two frames is a flicker, however small the joint.
                    if let Some(older) = &older {
                        let (first, then) = (*b - older[k][j], *a - *b);
                        let size = first.length().min(then.length());
                        if first.dot(then) < -0.5 * first.length() * then.length() {
                            flickers += u32::from(size > 0.12);
                            if size > flicker.0 {
                                flicker = (size, format!("seed {seed} tick {n}: player {k} joint {j} in {:?}", s.stance));
                            }
                        }
                    }
                    if a.distance(*b) > worst[new].0 {
                        worst[new] = (a.distance(*b), format!("seed {seed} tick {n}: player {k} joint {j} in {:?}", s.stance));
                    }
                }
            }
            older = before.replace(now);
        }
    }
    println!("{flickers} flickers over 0.12 m, the worst {flicker:?}");
    println!("stances seen: {seen:?}. Largest step of a joint about the body in one frame: {worst:?}");
    assert!(seen.len() >= 8, "{seen:?}");
    // In 86400 pictures of a samurai: elbows, in the four frames a sword has to get to the start of its cut.
    assert!(flickers < 140 && flicker.0 < 0.36, "{flickers}, {flicker:?}");
    // Hands go round with the blade at 17 degrees a frame. Over thirty fights: 0.47 m at the most, and 0.45 m in the first version played.
    assert!(worst[0].0 < 0.48, "{:?}", worst[0]);
    // A sword trailing behind has four frames to get to the start of its cut. Over thirty fights 0.58 m, and 0.59 m then.
    assert!(worst[1].0 < 0.60, "{:?}", worst[1]);
}

/// How far a joint goes out and comes back again within two pictures, at the most. `played`: the body picture by picture, about where it stands.
fn out_and_back(played: &[Vec<Vec3>], joints: &[rig::H]) -> f32 {
    let mut most = 0.0f32;
    for w in played.windows(3) {
        for j in joints.iter().map(|&j| j as usize) {
            let (first, then) = (w[1][j] - w[0][j], w[2][j] - w[1][j]);
            if first.dot(then) < -0.5 * first.length() * then.length() {
                most = most.max(first.length().min(then.length()));
            }
        }
    }
    most
}

/// From one cut into the next the hands pass close by the shoulders. They go round them: past the shoulder in a straight line, a hand was on the other
/// side of it for one picture, and the elbow out there and back again.
#[test]
fn elbows_stay_on_their_side_from_one_cut_to_the_next() {
    use rig::H::{ForeL, ForeR, HandL, HandR};
    let mut worst = (0.0f32, String::new());
    let mut over = 0;
    for first in STROKES {
        for then in STROKES {
            for gap in (0..44u32).step_by(4) {
                for mv in [Vec2::ZERO, vec2(1.0, 0.0), vec2(0.0, -1.0)] {
                    let mut sim = quiet(1);
                    sim.world_mut().players[0].pos = vec2(-3.0, 3.0);
                    let mut stage = Stage::new(library());
                    let mut played = Vec::new();
                    for n in 0..36 + gap {
                        sim.world_mut().pieces[0].pos = vec2(0.0, 40.0);
                        let (num, action) = if n < 12 {
                            (0, None)
                        } else if n < 24 + gap {
                            (1, Some(first))
                        } else {
                            (2, Some(then))
                        };
                        sim.step(&[PlayerInput { mv, action, action_num: num }]);
                        stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
                        played.push(stage.heroes[0].body(sim.world().players[0].pos));
                    }
                    let out = out_and_back(&played, &[ForeL, ForeR, HandL, HandR]);
                    over += u32::from(out > 0.25);
                    if out > worst.0 {
                        worst = (out, format!("{first:?}, {then:?} after {gap}, going {mv}"));
                    }
                }
            }
        }
    }
    println!("{over} times over 0.25 m, the worst {worst:?}");
    assert!(worst.0 < 0.25, "{worst:?}");
}

/// Knocked off its stride a samurai holds one foot up beside its hip. It stays up as the hip comes over it, or goes down, but not both in turn.
#[test]
fn a_foot_held_up_in_a_stumble_does_not_drop_and_come_back() {
    use rig::H::{FootL, FootR, ShinL, ShinR};
    let mut worst = (0.0f32, String::new());
    for start in 20..56u32 {
        for from in 0..8 {
            let push = Vec2::from_angle(from as f32 * TAU / 8.0);
            for mv in [vec2(0.0, -1.0), vec2(1.0, 0.0)] {
                let mut sim = quiet(1);
                sim.world_mut().players[0].pos = vec2(-3.0, 3.0);
                let mut stage = Stage::new(library());
                let mut played = Vec::new();
                for n in 0..start + 30 {
                    let w = sim.world_mut();
                    w.pieces[0].pos = vec2(0.0, 40.0);
                    if n == start {
                        (w.players[0].stance, w.players[0].vel) = (Stance::Stumble { t: 0.0 }, push * 4.0);
                    }
                    sim.step(&[PlayerInput { mv, ..Default::default() }]);
                    stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
                    played.push(stage.heroes[0].body(sim.world().players[0].pos));
                }
                let out = out_and_back(&played, &[ShinL, FootL, ShinR, FootR]);
                if out > worst.0 {
                    worst = (out, format!("hit in tick {start} from {push}, going {mv}"));
                }
            }
        }
    }
    println!("the worst {worst:?}");
    assert!(worst.0 < 0.25, "{worst:?}");
}

/// The yaw the rules sweep, written down again from the numbers in `tune`.
fn swept(s: &Stance) -> Option<f32> {
    match *s {
        Stance::Slash { swing, t, centre } if (tune::SLASH_STARTUP..=tune::SLASH_STARTUP + tune::SLASH_ACTIVE).contains(&t) => {
            let way = if matches!(swing, Swing::Left | Swing::UpLeft | Swing::DownLeft) { 1.0 } else { -1.0 };
            Some(centre + way * tune::SLASH_ARC * ((t - tune::SLASH_STARTUP) / tune::SLASH_ACTIVE - 0.5))
        }
        Stance::Spin { clockwise, t, start } if (tune::SPIN_STARTUP..=tune::SPIN_STARTUP + tune::SPIN_ACTIVE).contains(&t) => {
            let way = if clockwise { -1.0 } else { 1.0 };
            Some(start + way * TAU * (t - tune::SPIN_STARTUP) / tune::SPIN_ACTIVE)
        }
        _ => None,
    }
}

const STROKES: [Action; 8] = [
    Action::Slash(Swing::Left),
    Action::Slash(Swing::Right),
    Action::Slash(Swing::UpLeft),
    Action::Slash(Swing::UpRight),
    Action::Slash(Swing::DownLeft),
    Action::Slash(Swing::DownRight),
    Action::Spin { clockwise: true },
    Action::Spin { clockwise: false },
];

#[test]
fn the_blade_is_drawn_where_the_rules_sweep_it() {
    let mut checked = 0;
    for action in STROKES {
        for (from, mv) in [(Vec2::ZERO, Vec2::ZERO), (vec2(0.0, -1.0), vec2(1.0, 0.0)), (vec2(0.0, -1.0), vec2(0.0, 1.0))] {
            let mut sim = quiet(1);
            sim.world_mut().players[0].pos = vec2(0.0, 2.0);
            let mut stage = Stage::new(library());
            for n in 0..110u32 {
                sim.world_mut().pieces[0].pos = vec2(0.0, 40.0);
                let input =
                    PlayerInput { mv: if n < 30 { from } else { mv }, action: (n >= 30).then_some(action), action_num: u32::from(n >= 30) };
                sim.step(&[input]);
                stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
                let s = &sim.world().players[0];
                let Some(want) = swept(&s.stance) else { continue };
                let d = stage.heroes[0].blade_dir();
                let off = wrap(d.x.atan2(d.z) - want).abs();
                assert!(off < 0.02, "{action:?} at {:?}: {off:.3} rad off", s.stance);
                // The tip is out where the reach is, not hanging back at the hip.
                let tip = stage.heroes[0].tip();
                let out = vec2(tip.x, tip.z).distance(s.pos);
                assert!((1.9..3.2).contains(&out), "{action:?}: tip {out:.2} m out");
                // The ribbon's leading edge is the blade itself.
                let edge = stage.heroes[0].ribbon.last().expect("a live blade leaves a ribbon").tip;
                assert!(edge.distance(tip) < 0.02, "{action:?}: ribbon ends {:.3} m from the tip", edge.distance(tip));
                checked += 1;
            }
        }
    }
    println!("{checked} live frames checked");
    assert!(checked > 300);
}

#[test]
fn what_is_cut_is_where_the_blade_is() {
    // A ring of loose hands; the frame each is struck, the drawn blade has just crossed it.
    let mut hits = 0;
    for action in STROKES {
        for k in 0..24 {
            let bearing = k as f32 * TAU / 24.0;
            let mut sim = quiet(1);
            let pos = vec2(0.0, 2.0);
            sim.world_mut().players[0].pos = pos;
            let mut stage = Stage::new(library());
            let mut last = None;
            for n in 0..70u32 {
                let spot = pos + vec2(bearing.sin(), bearing.cos()) * 2.4;
                let hand = Parts::PALM_R.with(Parts::FINGERS_R);
                if n <= 11 {
                    become_(&mut sim, ZombieKind::Boxer, hand, spot);
                }
                sim.world_mut().players[0].shield = 9.0;
                sim.step(&[PlayerInput { action: (n >= 10).then_some(action), action_num: u32::from(n >= 10), ..Default::default() }]);
                stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
                let d = stage.heroes[0].blade_dir();
                let yaw = d.x.atan2(d.z);
                if sim.events().iter().any(|e| matches!(e, Event::Cut { .. } | Event::Bat { .. })) {
                    let before = wrap(last.expect("a frame before") - bearing);
                    let after = wrap(yaw - bearing);
                    // The hand is a disc and one tick turns the blade by up to 0.3 rad.
                    let near = before.abs().min(after.abs());
                    assert!(
                        near < 0.34 || before * after < 0.0,
                        "{action:?}, hand at {bearing:.2}: blade {before:.2} then {after:.2} away"
                    );
                    hits += 1;
                    break;
                }
                last = Some(yaw);
            }
        }
    }
    println!("{hits} hits");
    assert!(hits > 80);
}

/// The feet as drawn, on straights, round bends, backwards and while cutting.
#[test]
fn planted_feet_do_not_slide() {
    // Radians a second the stick goes round, and a cut every so many ticks.
    for (name, bend, every) in
        [("straight", 0.0f32, 0u32), ("curve", 1.5, 0), ("tight", 4.0, 0), ("cutting", 0.0, 45), ("backwards", 0.0, 0)]
    {
        let mut slides = Vec::new();
        for lap in 0..6u32 {
            let mut sim = quiet(1);
            sim.world_mut().players[0].pos = vec2(0.0, 9.0);
            let mut stage = Stage::new(library());
            let mut old: Option<[Vec3; 2]> = None;
            for n in 0..110u32 {
                sim.world_mut().pieces[0].pos = vec2(0.0, 40.0);
                let a = n as f32 / 60.0 * bend + if bend > 0.0 { lap as f32 } else { 0.0 };
                let mut input = PlayerInput { mv: vec2(a.sin(), -a.cos()), ..Default::default() };
                let num = (n + lap * 7).checked_div(every).unwrap_or(0);
                if num > 0 {
                    let swing = [Swing::DownLeft, Swing::Right, Swing::UpRight, Swing::Left][(num + lap) as usize % 4];
                    (input.action_num, input.action) = (num, Some(Action::Slash(swing)));
                }
                sim.step(&[input]);
                let mut view = view_of(sim.world());
                if name == "backwards" {
                    view.world.players[0].yaw += PI;
                }
                stage.frame(&view, sim.events(), DT, &StageOptions::default());
                let feet = stage.heroes[0].ankles();
                if let (Some(old), true) = (old, n > 40) {
                    for (a, b) in feet.iter().zip(&old) {
                        // Low in both pictures. A few of these are swinging through, so the last hundredths do not count.
                        if a.y < 0.19 && b.y < 0.19 {
                            slides.push(vec2(a.x - b.x, a.z - b.z).length() * 1000.0);
                        }
                    }
                }
                old = Some(feet);
            }
        }
        slides.sort_by(f32::total_cmp);
        let (n, most) = (slides.len(), slides[slides.len() * 94 / 100]);
        println!("{name}: {n} planted feet, 94 in 100 slide less than {most:.1} mm a frame");
        assert!(n > 60, "{name}: {n}");
        assert!(most < 2.0, "{name}: {most} mm");
    }
}

/// Runs with a fixed thumb for ten seconds. Returns how far the hero turned in all, how far the camera turned in all, and what is
/// left between the two at the end.
fn steady_thumb(angle: f32, latched: bool) -> (f32, f32, f32) {
    let mut cam = Rig::default();
    let (mut pos, mut vel) = (Vec2::ZERO, Vec2::ZERO);
    let anchor = cam.yaw;
    let (mut hero, mut turned, mut swung) = (None::<f32>, 0.0f32, 0.0f32);
    for _ in 0..600 {
        let base = if latched { anchor } else { cam.yaw };
        // Thumb to the right turns clockwise from above.
        let to = base - angle;
        vel += (vec2(to.sin(), to.cos()) * tune::RUN_SPEED - vel) * 0.2;
        pos += vel * DT;
        let was = cam.yaw;
        let c =
            cam.follow(&Subject { pos, vel, y: 0.0, crowd: 0.0, steering: true }, &Limits { gesture: false, reduced_motion: false }, DT);
        let by = wrap(cam.yaw - was);
        assert!(by.abs() <= 1.80 * DT, "turned at {} rad/s", by / DT);
        swung += by.abs();
        let along = c.target - c.eye;
        assert!(wrap(along.x.atan2(along.z) - cam.yaw).abs() < 1e-3, "the picture and the steering agree");
        let heading = vel.x.atan2(vel.y);
        if let Some(h) = hero {
            turned += wrap(heading - h);
        }
        hero = Some(heading);
    }
    (turned, swung, wrap(vel.x.atan2(vel.y) - cam.yaw).abs())
}

#[test]
fn a_steady_thumb_never_runs_in_circles() {
    for k in 0..16 {
        let angle = k as f32 * TAU / 16.0;
        let (turned, swung, _) = steady_thumb(angle, false);
        assert!(turned.abs() < 1.1, "thumb at {angle:.2}: hero turned {turned:.2} rad with raw steering");
        assert!(swung < 1.3, "thumb at {angle:.2}: camera turned {swung:.2} rad with raw steering");
        let (turned, swung, left) = steady_thumb(angle, true);
        assert!(turned.abs() < 0.05, "a latched thumb keeps its heading: {turned:.2}");
        let off = wrap(angle).abs();
        if off > 2.2 {
            assert!(left < 0.35, "thumb at {angle:.2}: camera ends {left:.2} rad from behind");
            assert!(swung < PI + 0.2, "goes round once: {swung:.2}");
        } else {
            assert_eq!(swung, 0.0, "thumb at {angle:.2}: nothing to correct");
        }
    }
}

/// A samurai whom the host has elsewhere is drawn going there, a quarter of a metre a picture at the most: the camera goes along, and never faster.
#[test]
fn the_camera_goes_along_with_whoever_is_put_right_and_does_not_jerk() {
    let mut cam = Rig::default();
    let limits = Limits { gesture: false, reduced_motion: false };
    let mut at = |x: f32| {
        let s = Subject { pos: Vec2::new(x, 0.0), vel: Vec2::ZERO, y: 0.0, crowd: 0.0, steering: true };
        cam.follow(&s, &limits, 1.0 / 60.0).eye
    };
    let mut was = at(0.0);
    let mut steps = vec![0.0];
    for k in 0..60 {
        let eye = at((k as f32 * 0.25).min(4.66));
        steps.push(eye.distance(was));
        was = eye;
    }
    let most = steps.iter().copied().fold(0.0, f32::max);
    let jerk = steps.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    println!("{most:.3} m in a picture at the most, {jerk:.3} more or less than in the one before");
    assert!(most <= 0.25 + 1e-3 && jerk < 0.07, "{steps:.3?}");
}

#[test]
fn the_camera_waits_for_gestures_and_keeps_its_side() {
    let towards = Subject { pos: Vec2::ZERO, vel: vec2(0.3, 6.0), y: 0.0, crowd: 0.0, steering: true };
    let free = Limits { gesture: false, reduced_motion: false };
    let mut cam = Rig::default();
    for _ in 0..45 {
        cam.follow(&towards, &free, DT);
    }
    assert_eq!(cam.yaw, PI, "0.75 s is not long enough");
    for _ in 0..200 {
        cam.follow(&towards, &Limits { gesture: true, ..free }, DT);
    }
    assert!(wrap(cam.yaw - PI).abs() < 1e-3, "frozen while a stroke is drawn");
    let mut way = 0.0;
    for n in 0..200 {
        // Small corrections either side of straight at the camera.
        let vel = vec2((n as f32 * 0.2).sin() * 1.2, 6.0);
        let was = cam.yaw;
        cam.follow(&Subject { vel, ..towards }, &free, DT);
        let by = wrap(cam.yaw - was);
        if by.abs() > 1e-3 && n < 90 {
            if way == 0.0 {
                way = by.signum();
            }
            assert_eq!(by.signum(), way, "one side only");
        }
    }
    assert!(wrap(cam.yaw - 0.0).abs() < 0.4, "settles behind: {}", cam.yaw);
    let mut calm = Rig::default();
    for _ in 0..300 {
        calm.follow(&towards, &Limits { gesture: false, reduced_motion: true }, DT);
    }
    assert_eq!(calm.yaw, PI, "reduced motion keeps the yaw");
}

/// Where it will stop stays put. What it has run past is not dangerous any more, and is not painted either.
#[test]
fn the_line_of_a_dash_ends_where_it_did_and_begins_at_the_runner() {
    let mut sim = quiet(1);
    become_(&mut sim, ZombieKind::Sprinter, Parts::ALL, vec2(0.0, -3.0));
    sim.world_mut().players[0].pos = vec2(0.0, 2.0);
    let mut stage = Stage::new(library());
    let (mut seen, mut spot) = (0, None);
    for _ in 0..400 {
        sim.world_mut().players[0].shield = 9.0;
        sim.step(&[]);
        let scene = stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        let lanes: Vec<_> = scene.decals.iter().filter(|d| d.shape == DecalShape::Lane).collect();
        match sim.world().pieces[0].mind {
            Mind::Strike { .. } => {
                assert_eq!(lanes.len(), 2, "both colours side by side");
                assert!(lanes.iter().any(|d| d.dashed) && lanes.iter().any(|d| !d.dashed));
                let runner = sim.world().pieces[0].pos;
                let way = Vec3::new(lanes[0].yaw.sin(), 0.0, lanes[0].yaw.cos());
                let end = lanes[0].pos + way * lanes[0].size.y;
                let (first, yaw) = *spot.get_or_insert((end, lanes[0].yaw));
                assert!(end.distance(first) < 1e-3 && lanes[0].yaw == yaw, "the end moved from {first} to {end}");
                let behind = (v3(runner.x, 0.0, runner.y) - lanes[0].pos).dot(way);
                assert!(behind.abs() < 0.02, "{behind} m of line behind the runner");
                seen += 1;
            }
            _ if seen > 0 => break,
            _ => {}
        }
    }
    assert!(seen > 20, "{seen}");
}

#[test]
fn a_frame_is_cheap() {
    // The dearest picture there is: two samurai and every piece the rules allow.
    let mut sim = Sim::new(RunConfig { players: 2, scenario: Scenario::Stress, ..RunConfig::default() });
    let mut stage = Stage::new(library());
    let mut views = Vec::new();
    for n in 0..600u32 {
        for s in &mut sim.world_mut().players {
            s.balance = 3;
        }
        let inputs = [bot(sim.world(), 0, n), bot(sim.world(), 1, n)];
        sim.step(&inputs);
        let mut view = view_of(sim.world());
        // A full house, whatever this run has come to.
        let more: Vec<Piece> =
            view.world.pieces.iter().cycle().take(tune::CEILING.saturating_sub(view.world.pieces.len())).cloned().collect();
        for (i, mut p) in more.into_iter().enumerate() {
            p.id += 100_000 * (i as u32 / view.world.pieces.len().max(1) as u32 + 1);
            p.pos += vec2(0.7, 0.4);
            view.world.pieces.push(p);
        }
        views.push((view, sim.events().to_vec()));
    }
    let pieces = views.iter().map(|v| v.0.world.pieces.len()).max().unwrap_or(0);
    let mut times: Vec<f32> = views
        .iter()
        .map(|(view, events)| {
            let start = std::time::Instant::now();
            stage.frame(view, events, DT, &StageOptions::default());
            start.elapsed().as_secs_f32() * 1000.0
        })
        .collect();
    times.sort_by(f32::total_cmp);
    let (mid, late) = (times[times.len() / 2], times[times.len() * 95 / 100]);
    println!("frame: median {mid:.3} ms, 95th percentile {late:.3} ms with up to {pieces} pieces");
    if !cfg!(debug_assertions) {
        assert!(mid < 1.5, "{mid} ms");
    }
}

#[test]
fn a_new_run_starts_clean() {
    let mut sim = Sim::new(RunConfig { players: 2, scenario: Scenario::Stress, ..RunConfig::default() });
    let mut stage = Stage::new(library());
    for n in 0..200 {
        let inputs = [bot(sim.world(), 0, n), bot(sim.world(), 1, n)];
        sim.step(&inputs);
        stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
    }
    let mut next = quiet(1);
    next.step(&[]);
    let scene = stage.frame(&view_of(next.world()), next.events(), DT, &StageOptions::default());
    assert!(scene.trails.is_empty());
    assert_eq!(stage.actors.len(), next.world().pieces.len());
    assert_eq!(stage.camera_yaw(), PI);
    let transform: Mat4 = stage.scene().instances[0].transform;
    assert!(transform.is_finite());
}

/// The app stops the clock while a run is paused and goes on asking for frames.
#[test]
fn a_pause_holds_the_picture() {
    let mut sim = Sim::new(RunConfig { players: 2, scenario: Scenario::Stress, seed: 5, ..RunConfig::default() });
    let mut stage = Stage::new(library());
    for n in 0..400u32 {
        sim.step(&[bot(sim.world(), 0, n), bot(sim.world(), 1, n)]);
        stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
    }
    let view = view_of(sim.world());
    let picture = |s: &Scene| (s.camera.eye, s.camera.target, s.instances.iter().map(|i| i.transform).collect::<Vec<_>>());
    // The first stopped frame may still take in the last tick.
    let held = picture(stage.frame(&view, &[], 0.0, &StageOptions::default()));
    for n in 0..240 {
        let now = picture(stage.frame(&view, &[], 0.0, &StageOptions::default()));
        assert_eq!(now.2.len(), held.2.len(), "after {n} stopped frames");
        assert!(now.0.distance(held.0) < 1e-4 && now.1.distance(held.1) < 1e-4, "the camera moved after {n} stopped frames");
        let most = now
            .2
            .iter()
            .zip(&held.2)
            .map(|(a, b)| (*a - *b).to_cols_array().iter().fold(0.0f32, |m, x| m.max(x.abs())))
            .fold(0.0, f32::max);
        assert!(most < 1e-4, "something moved by {most} after {n} stopped frames");
        assert!(stage.sounds().is_empty(), "a sound after {n} stopped frames");
        assert!(stage.rumble().is_none());
    }
}

#[test]
fn a_body_in_front_of_the_hero_fades_and_one_behind_does_not() {
    let mut sim = Sim::new(RunConfig { scenario: Scenario::Quiet, ..RunConfig::default() });
    let id = sim.spawn_zombie(ZombieKind::Shuffler, Vec2::ZERO, 0.0);
    let hero = Vec3::new(0.0, 0.9, 0.0);
    let eye = Vec3::new(0.0, 14.0, 8.0);
    let mut p = sim.world().pieces.iter().find(|p| p.id == id).unwrap().clone();
    p.pos = Vec2::new(0.0, 0.5);
    assert!(cover(&p, hero, eye) > 0.8);
    p.pos = Vec2::new(0.0, -1.2);
    assert!(cover(&p, hero, eye) < 0.05);
    p.pos = Vec2::new(2.0, 0.5);
    assert_eq!(cover(&p, hero, eye), 0.0);
}

fn frames(stage: &mut Stage, view: &View, n: u32, opts: &StageOptions) {
    for _ in 0..n {
        stage.frame(view, &[], DT, opts);
    }
}

fn heard(stage: &Stage, sfx: Sfx) -> bool {
    stage.sounds().iter().any(|s| s.sfx == sfx)
}

#[test]
fn whoever_is_about_to_strike_is_outlined_and_nobody_else() {
    let mut sim = quiet(1);
    let to = sim.world().players[0].pos;
    for (k, p) in sim.world_mut().pieces.iter_mut().enumerate() {
        p.pos = to + vec2(2.0 + k as f32, 0.0);
        p.mind = Mind::Roam;
    }
    // How many parts are outlined besides the hero's own.
    let outlined = |world: &World| {
        let mut stage = Stage::new(library());
        for _ in 0..12 {
            stage.frame(&view_of(world), &[], DT, &StageOptions::default());
        }
        let lines = stage.scene().instances.iter().filter(|i| i.outline[3] > 0.0 && i.outline[..3] != paint::COLOURS[0]);
        assert!(lines.clone().all(|i| i.outline[3] < paint::HERO_OUTLINE), "thinner than a hero's");
        lines.count()
    };
    assert_eq!(outlined(sim.world()), 0);
    sim.world_mut().pieces[0].mind = Mind::WindUp { attack: AttackKind::Swat, t: 0.3, total: 0.5 };
    let one = outlined(sim.world());
    assert!(one > 0 && one < 40, "one body, not the crowd: {one}");
}

#[test]
fn each_seat_has_its_own_outline_and_ring() {
    let mut sim = quiet(2);
    sim.world_mut().players[1].pos = sim.world().players[0].pos + vec2(3.0, 0.0);
    let hero_meshes: [BTreeSet<u32>; 2] =
        [&library().samurai_a, &library().samurai_b].map(|m| m.nodes.iter().filter_map(|n| n.mesh).map(|m| m.0).collect());
    for me in [0u8, 1] {
        let mut stage = Stage::new(library());
        let mut view = view_of(sim.world());
        view.me = me;
        let scene = stage.frame(&view, &[], DT, &StageOptions::default());
        for (k, meshes) in hero_meshes.iter().enumerate() {
            let body: Vec<_> = scene.instances.iter().filter(|i| meshes.contains(&i.mesh.0)).collect();
            assert!(body.len() >= rig::HN - 1, "{}", body.len());
            for i in &body {
                assert_eq!(i.outline[..3], paint::COLOURS[k], "seat {k}");
                assert!(i.outline[3] > 0.0);
            }
        }
        let zombies = scene.instances.iter().filter(|i| !hero_meshes.iter().any(|m| m.contains(&i.mesh.0)));
        assert!(zombies.clone().count() > 10 && zombies.clone().all(|i| i.outline[3] == 0.0), "nobody else is outlined");

        let near = |k: usize| {
            let at = flat(sim.world().players[k].pos);
            scene
                .decals
                .iter()
                .filter(move |d| d.pos.distance(at) < 1.0 && !matches!(d.shape, DecalShape::Blob | DecalShape::Arrow))
                .copied()
                .collect::<Vec<_>>()
        };
        let (solid, broken) = (near(0), near(1));
        assert!(matches!(solid[..], [Decal { shape: DecalShape::Ring { .. }, .. }]), "one whole ring: {solid:?}");
        assert_eq!(broken.len(), paint::RING_DASHES, "told apart without colour");
        let at = flat(sim.world().players[1].pos);
        for d in &broken {
            let middle = d.pos + heading(d.yaw) * d.size.y * 0.5;
            assert!(d.shape == DecalShape::Lane && (middle.distance(at) - paint::RING_RADIUS).abs() < 0.06, "{d:?}");
        }
        let covered: f32 = broken.iter().map(|d| d.size.y).sum();
        assert!((0.5..0.7).contains(&(covered / (TAU * paint::RING_RADIUS))), "gaps you can see");
        let (own, other) = if me == 0 { (solid[0], broken[0]) } else { (broken[0], solid[0]) };
        assert!(own.color[3] > other.color[3], "your own is a little stronger");
        // Attacks are amber or magenta and wide; these are neither.
        assert!(solid[0].size.x < 1.0 && broken[0].size.x < 0.05);
    }
}

#[test]
fn a_samurai_is_drawn_larger_but_reaches_no_further() {
    let mesh = |name: &str| library().samurai_a.find(name).and_then(|i| library().samurai_a.nodes[i].mesh).expect("a mesh").0;
    let mut farthest = 0.0f32;
    for action in STROKES {
        let mut sim = quiet(1);
        sim.world_mut().players[0].pos = vec2(0.0, 2.0);
        let mut stage = Stage::new(library());
        for n in 0..70u32 {
            sim.world_mut().pieces[0].pos = vec2(0.0, 40.0);
            sim.step(&[PlayerInput { action: (n >= 30).then_some(action), action_num: u32::from(n >= 30), ..Default::default() }]);
            let scene = stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
            let s = &sim.world().players[0];
            let find = |name| scene.instances.iter().find(|i| i.mesh.0 == mesh(name)).expect("drawn").transform;
            let head = find("head");
            assert!((head.x_axis.length() - paint::HERO_SCALE).abs() < 0.05, "{}", head.x_axis.length());
            let sword = find("sword");
            assert!((sword.z_axis.length() - 1.0).abs() < 1e-3, "the blade keeps its length");
            let tip = sword.transform_point3(Vec3::Z * 2.5);
            assert!(tip.distance(stage.heroes[0].tip()) < 1e-3);
            if swept(&s.stance).is_some() {
                farthest = farthest.max(vec2(tip.x, tip.z).distance(s.pos));
            }
        }
    }
    println!("the tip is drawn up to {farthest:.2} m out");
    assert!((tune::SLASH_REACH - 0.25..=tune::SLASH_REACH + 0.02).contains(&farthest), "{farthest}");
}

#[test]
fn a_hit_holds_the_sword_arm_and_nothing_else() {
    let mut sim = quiet(1);
    let pos = vec2(0.0, 2.0);
    let mut stage = Stage::new(library());
    let mut hit: Option<u32> = None;
    let (mut held, mut last) = (0, 0.0f32);
    let mut ran = Vec::new();
    for n in 0..80u32 {
        if n == 0 {
            sim.world_mut().players[0].pos = pos;
        }
        if hit.is_none() {
            let s = sim.world().players[0].pos;
            become_(&mut sim, ZombieKind::Shuffler, Parts::ALL, s + vec2(0.0, -1.9));
        }
        sim.world_mut().players[0].shield = 9.0;
        let action = (n >= 30).then_some(Action::Slash(Swing::Right));
        sim.step(&[PlayerInput { mv: vec2(0.0, -1.0), action, action_num: u32::from(n >= 30) }]);
        stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        let d = stage.heroes[0].blade_dir();
        let yaw = d.x.atan2(d.z);
        if let Some(at) = hit {
            if n - at <= 5 && wrap(yaw - last).abs() < 0.03 {
                held += 1;
            }
            if n - at < 8 {
                ran.push(stage.heroes[0].body(Vec2::ZERO)[rig::H::Pelvis as usize].z);
            }
            if n - at == 9 {
                let want = blade::blade_at(&sim.world().players[0].stance, 0.0).expect("still cutting").yaw;
                assert!(wrap(yaw - want).abs() < 0.12, "it has caught up again: {:.2}", wrap(yaw - want));
            }
        } else if sim.events().iter().any(|e| matches!(e, Event::Cut { .. })) {
            hit = Some(n);
        }
        last = yaw;
    }
    assert!(hit.is_some());
    assert!((2..=4).contains(&held), "40 to 60 ms: {held} frames");
    assert!(ran.windows(2).all(|w| w[1] < w[0] - 0.02), "the legs run on: {ran:?}");
}

#[test]
fn a_cut_face_is_bright_then_dull_and_old_ones_stay_dull() {
    let mut whole = quiet(1);
    let mut stage = Stage::new(library());
    become_(&mut whole, ZombieKind::Shuffler, Parts::ALL, vec2(0.0, -3.0));
    // Out of the way: beside a samurai a zombie stands back in the dark.
    whole.world_mut().players[0].pos = vec2(0.0, 9.0);
    let caps = |stage: &Stage| -> BTreeMap<u32, f32> {
        let names = &library().shuffler.nodes;
        let caps: BTreeSet<u32> = names.iter().filter(|n| n.name.starts_with("cap_")).filter_map(|n| n.mesh).map(|m| m.0).collect();
        stage.scene().instances.iter().filter(|i| caps.contains(&i.mesh.0)).map(|i| (i.mesh.0, i.tint[1])).collect()
    };
    let mut view = view_of(whole.world());
    frames(&mut stage, &view, 5, &StageOptions::default());
    assert!(caps(&stage).is_empty());
    let body: BTreeSet<u32> = library().shuffler.nodes.iter().filter_map(|n| n.mesh).map(|m| m.0).collect();
    let calm = stage.scene().instances.iter().filter(|i| body.contains(&i.mesh.0)).map(|i| i.tint[1]).fold(0.0, f32::max);
    let without = |parts: Parts, view: &mut View| {
        let p = &mut view.world.pieces[0];
        (p.parts, p.shape) = (parts, cut::shape_of(parts));
    };
    without(Parts::ALL.without(Parts::LEGS), &mut view);
    frames(&mut stage, &view, 1, &StageOptions::default());
    let first = caps(&stage);
    assert_eq!(first.len(), 1);
    assert!(first.values().all(|t| *t > 0.9), "{first:?}");
    frames(&mut stage, &view, 40, &StageOptions::default());
    assert!(caps(&stage).values().all(|t| *t < 0.35), "a dull rose: {:?}", caps(&stage));
    without(Parts::HEAD_TORSO, &mut view);
    frames(&mut stage, &view, 1, &StageOptions::default());
    let now = caps(&stage);
    assert_eq!(now.len(), 3);
    for (mesh, tint) in &now {
        assert_eq!(*tint > 0.9, !first.contains_key(mesh), "only the new ones: {now:?}");
    }
    let loose = stage.scene().instances.iter().filter(|i| !now.contains_key(&i.mesh.0)).map(|i| i.tint[1]).fold(0.0, f32::max);
    frames(&mut stage, &view, 40, &StageOptions::default());
    let settled = stage.scene().instances.iter().filter(|i| !now.contains_key(&i.mesh.0) && i.outline[3] == 0.0).map(|i| i.tint[1]);
    let settled = settled.fold(0.0, f32::max) / calm;
    assert!((0.4..0.65).contains(&settled), "loose parts are about half as bright: {settled} (was {loose})");
}

/// A library with a post of its own for every stall, as tall as its gap is long.
fn with_stalls() -> (Library, Vec<u32>) {
    let mut lib = library().clone();
    let mut meshes = Vec::new();
    for (i, spot) in Arena::fair().stalls.iter().enumerate() {
        let mesh = sev_render::MeshId(90_000 + i as u32);
        meshes.push(mesh.0);
        lib.arena.nodes.push(sev_render::Node {
            name: format!("stall_{}", spot.id),
            parent: None,
            offset: flat(spot.post),
            mesh: Some(mesh),
        });
    }
    (lib, meshes)
}

#[test]
fn stalls_follow_the_state_of_the_world() {
    let (lib, meshes) = with_stalls();
    let mut sim = quiet(1);
    sim.world_mut().players[0].pos = vec2(0.0, 5.0);
    for (i, spot) in Arena::fair().stalls.iter().enumerate() {
        let mut stage = Stage::new(&lib);
        let mut view = view_of(sim.world());
        view.world.stalls[i] = Stall::Up { rest: 0.0 };
        let height = stalls::toward(spot).abs().dot(spot.max - spot.min);
        // The top of the post, and how far over it is.
        let top = |stage: &Stage| {
            let it = stage.scene().instances.iter().filter(|x| x.mesh.0 == meshes[i]).collect::<Vec<_>>();
            assert_eq!(it.len(), 1, "drawn once");
            let foot = it[0].transform.transform_point3(Vec3::ZERO);
            assert!(foot.distance(flat(spot.post)) < 1e-3, "it turns about the foot of the post");
            it[0].transform.transform_point3(Vec3::Y * height)
        };
        frames(&mut stage, &view, 30, &StageOptions::default());
        assert!(top(&stage).y > height * 0.99, "stands");
        // Down it goes, faster and faster, and it cracks as it starts and crashes as it lands.
        let (mut last, mut speed, mut cracks, mut crashes, mut heaves) = (top(&stage).y, 0.0, 0, 0, 0);
        let mut stall = Stall::Falling { t: 0.0 };
        let mut landed = 0.0;
        for _ in 0..1400 {
            view.world.stalls[i] = stall;
            stage.frame(&view, &[], DT, &StageOptions::default());
            cracks += u32::from(heard(&stage, Sfx::StallCrack));
            crashes += u32::from(heard(&stage, Sfx::StallCrash));
            heaves += u32::from(heard(&stage, Sfx::StallHeave));
            let at = top(&stage);
            match stall {
                Stall::Falling { t } => {
                    assert!(at.y <= last + 1e-3, "never goes back up on its way");
                    if t < tune::STALL_FALL * 0.7 {
                        assert!(last - at.y >= speed - 0.02, "gathers speed");
                    }
                    speed = last - at.y;
                }
                Stall::Down { left } if left < tune::STALL_DOWN - 1.5 => {
                    landed += 1.0;
                    assert!(at.y < 0.25, "{}: lies down", spot.id);
                    let (min, max) = (spot.min - 0.05, spot.max + 0.6);
                    let p = vec2(at.x, at.z);
                    assert!(p.cmpge(min - 0.6).all() && p.cmple(max).all(), "{}: {p} is not across {min} {max}", spot.id);
                }
                Stall::Up { rest } if rest < tune::STALL_REST - 3.0 => assert!(at.y > height * 0.99, "stands again"),
                _ => {}
            }
            last = at.y;
            stall = stall.next();
        }
        assert_eq!((cracks, crashes, heaves), (1, 1, 1), "{}", spot.id);
        assert!(landed > 100.0);
    }
    // Nothing in the model, nothing on the screen.
    let mut stage = Stage::new(library());
    let mut view = view_of(sim.world());
    view.world.stalls = [Stall::Falling { t: 0.2 }; MAX_STALLS];
    let bare = stage.frame(&view, &[], DT, &StageOptions::default()).instances.len();
    assert!(!stage.scene().instances.iter().any(|i| meshes.contains(&i.mesh.0)));
    let mut stage = Stage::new(&lib);
    assert_eq!(stage.frame(&view, &[], DT, &StageOptions::default()).instances.len(), bare + MAX_STALLS);
}

#[test]
fn a_stall_shows_what_it_would_close_only_when_it_could() {
    let (lib, _) = with_stalls();
    let spot = &Arena::fair().stalls[0];
    let lines = |near: f32, stall: Stall| {
        let mut sim = quiet(1);
        sim.world_mut().pieces.clear();
        sim.world_mut().players[0].pos = spot.post + vec2(near, 0.0);
        let mut view = view_of(sim.world());
        view.world.stalls = [Stall::Up { rest: 5.0 }; MAX_STALLS];
        view.world.stalls[0] = stall;
        let mut stage = Stage::new(&lib);
        frames(&mut stage, &view, 60, &StageOptions::default());
        stage.scene().decals.iter().filter(|d| d.shape == DecalShape::Lane).count()
    };
    assert_eq!(lines(2.0, Stall::Up { rest: 0.0 }), 4);
    assert_eq!(lines(6.0, Stall::Up { rest: 0.0 }), 0, "too far");
    assert_eq!(lines(2.0, Stall::Up { rest: 5.0 }), 0, "resting");
    assert_eq!(lines(2.0, Stall::Down { left: 5.0 }), 0, "already across");
}

/// Once the arena has them: each real stall, tipped over, lies across its gap.
#[test]
fn the_models_of_the_stalls_fit_their_gaps() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/assets/models/arena.glb");
    let (lib, store) = load_library(&[("arena", &std::fs::read(path).expect("arena.glb"))]).expect("a model");
    for spot in &Arena::fair().stalls {
        let Some(root) = lib.arena.find(&format!("stall_{}", spot.id)) else {
            println!("no model for {} yet", spot.id);
            continue;
        };
        let turn = stalls::turn(stalls::toward(spot), PI * 0.5);
        let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
        let mut at = vec![None; lib.arena.nodes.len()];
        for (i, n) in lib.arena.nodes.iter().enumerate() {
            at[i] = if i == root { Some(Vec3::ZERO) } else { n.parent.and_then(|p| at[p]).map(|p: Vec3| p + n.offset) };
            if let (Some(from), Some(mesh)) = (at[i], n.mesh) {
                let (lo, hi) = store.bounds(mesh).expect("a mesh");
                for c in 0..8 {
                    let pick = |bit: usize, a: f32, b: f32| if c >> bit & 1 == 0 { a } else { b };
                    let p = from + v3(pick(0, lo.x, hi.x), pick(1, lo.y, hi.y), pick(2, lo.z, hi.z));
                    let p = lib.arena.nodes[root].offset + turn * p;
                    (min, max) = (min.min(p), max.max(p));
                }
            }
        }
        println!("{}: {min:.2} to {max:.2}, the gap is {} to {}", spot.id, spot.min, spot.max);
        let long = stalls::toward(spot).abs();
        let (from, to) = (vec2(min.x, min.z).dot(long), vec2(max.x, max.z).dot(long));
        let (a, b) = (spot.min.dot(long), spot.max.dot(long));
        assert!(to.min(b) - from.max(a) > 0.8 * (b - a), "{} leaves the gap open", spot.id);
    }
}

#[test]
fn the_end_of_a_night_settles_everybody_and_never_moves_the_rules() {
    for (seed, stop) in [(5, 233u32), (6, 401), (7, 612), (8, 777)] {
        let mut sim = Sim::new(RunConfig { players: 2, scenario: Scenario::Stress, seed, ..RunConfig::default() });
        let mut stage = Stage::new(library());
        for n in 0..stop {
            for s in &mut sim.world_mut().players {
                s.balance = 3;
            }
            sim.step(&[bot(sim.world(), 0, n), bot(sim.world(), 1, n)]);
            stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        }
        let mut view = view_of(sim.world());
        view.phase = Phase::Results;
        view.world.over = Some(End::Bell);
        let rules = view.world.clone();
        let (mut bells, mut sighs, mut dawn, mut before) = (0, 0, 0.0f32, joints(&stage, &view.world));
        let far = |a: &Joints, b: &Joints| {
            a.iter().filter_map(|(k, v)| b.get(k).map(|o| (v.0.distance(o.0), *k))).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default()
        };
        for n in 0..300u32 {
            let events: &[Event] = if n == 0 { &[Event::RunOver] } else { &[] };
            let scene = stage.frame(&view, events, DT, &StageOptions::default());
            check(scene, "the end");
            assert!(scene.post.dawn >= dawn, "it only gets lighter");
            dawn = scene.post.dawn;
            // Hair-thin lines are a ring, or what a stall would close.
            let hot = scene.decals.iter().filter(|d| {
                !matches!(d.shape, DecalShape::Blob | DecalShape::Ring { .. } | DecalShape::Shock | DecalShape::Arrow) && d.size.x > 0.05
            });
            assert_eq!(hot.count(), 0, "no attack is announced any more");
            assert!(!heard(&stage, Sfx::GameOver) && !heard(&stage, Sfx::Moan));
            bells += u32::from(heard(&stage, Sfx::NightBell));
            sighs += u32::from(heard(&stage, Sfx::Sigh));
            // 3.2 s after the bell the results come up.
            assert!(n < 191 || stage.actors.iter().all(|a| a.drawn.is_empty()), "seed {seed}, frame {n}: not all of them are ash");
            let now = joints(&stage, &view.world);
            let (step, at) = far(&now, &before);
            assert!(step < 0.45, "seed {seed}, frame {n}: joint {at:?} jumped {step:.2} m");
            if n > 180 {
                let whose = || view.world.pieces.iter().find(|p| p.origin == at.0 && p.parts.any(rig::part_of(at.1 as usize)));
                assert!(step < 0.02, "seed {seed}, frame {n}: joint {at:?} still moves {step:.3} m a frame: {:?}", whose());
            }
            before = now;
        }
        assert_eq!(view.world, rules, "the rules are where they were");
        assert!(dawn > 0.999 && bells == 2 && sighs > 0, "{dawn} {bells} {sighs}");
        assert!(stage.actors.iter().all(|a| a.drawn.is_empty()), "all of them are ash");
        for (a, p) in stage.actors.iter().zip(&rules.pieces) {
            let middle = a.middle();
            assert!(vec2(middle.x, middle.z).distance(p.pos) < 1.3, "{:?} wandered off", p.shape);
            if let Some(head) = a.joint(J::Head) {
                assert!(head.y < 0.95, "{:?} {:?} is still up: {:.2} m", p.kind, p.shape, head.y);
            }
        }
        for (k, s) in rules.players.iter().enumerate() {
            let tip = stage.heroes[k].tip();
            let down = matches!(s.stance, Stance::Down { .. });
            assert!(down || tip.y > 3.0, "seat {k} holds the sword up: {:.2} m", tip.y);
        }
        // Another night: everybody is up again.
        stage.frame(&view_of(quiet(1).world()), &[], DT, &StageOptions::default());
        assert_eq!(stage.scene().post.dawn, 0.0);
        assert!(stage.over.is_none());
    }
}

/// The rules' clock stands still from the end of a run on, and for a while whenever a phone hears nothing. Whoever breathes, bobs and twitches by it
/// is not put back by a fifth of a second for that, every two thirds of a second. As it should be, a lying leg twitches by 3 mm in a picture, a boxer
/// on its feet bobs by 35, and nobody stirs while nothing is heard; put back, they went 30 and 160.
#[test]
fn nobody_twitches_because_the_rules_stand_still() {
    let fell = End::Fell(FinalBlow { player: 0, kind: ZombieKind::Boxer, shape: Shape::Whole, attack: AttackKind::Jab });
    let mut all = Vec::new();
    let bobs = [ZombieKind::Boxer, ZombieKind::Shuffler, ZombieKind::Drummer];
    for (what, tick, over, kinds, parts, most) in [
        ("a leg after the bell", 200, Some(End::Bell), &[ZombieKind::Shuffler, ZombieKind::Sprinter][..], Parts::LEG_L, 0.01),
        ("a body after a run that is lost", 200, Some(fell), &bobs[..], Parts::ALL, 0.06),
        ("a body while nothing is heard", 200, None, &bobs[..], Parts::ALL, 0.01),
        ("a body in the countdown", 0, None, &bobs[..], Parts::ALL, 0.01),
    ] {
        let mut worst = (0.0f32, String::new());
        for &kind in kinds {
            for phase in (0..8).map(|k| k as f32 / 8.0) {
                let mut sim = quiet(1);
                become_(&mut sim, kind, parts, vec2(0.0, -3.0));
                let w = sim.world_mut();
                w.players[0].pos = vec2(0.0, 9.0);
                (w.pieces[0].phase, w.pieces[0].mind) = (phase, Mind::Roam);
                let mut stage = Stage::new(library());
                let mut view = view_of(sim.world());
                view.world.tick = tick;
                if tick == 0 {
                    view.phase = Phase::Countdown(3.0);
                }
                frames(&mut stage, &view, 1, &StageOptions::default());
                view.world.over = over;
                let mut before = joints(&stage, &view.world);
                for n in 0..480 {
                    frames(&mut stage, &view, 1, &StageOptions::default());
                    let now = joints(&stage, &view.world);
                    let step = now.iter().filter_map(|(k, v)| before.get(k).map(|o| v.0.distance(o.0))).fold(0.0, f32::max);
                    if n > 180 && step > worst.0 {
                        worst = (step, format!("{kind:?} of phase {phase}, picture {n}"));
                    }
                    before = now;
                }
            }
        }
        println!("{what}: {:.4} m of {most} m, {}", worst.0, worst.1);
        all.push((what, worst.0 < most));
    }
    assert!(all.iter().all(|a| a.1), "{all:?}");
}

/// A single leg is heard to leave the floor and to land by the same clock: as often as it hops, and not at all while the clock stands still, whatever
/// it had just begun.
#[test]
fn a_leg_that_hangs_in_its_hop_is_not_heard_in_every_picture() {
    for (what, passing) in [("hopping", true), ("while nothing is heard", false)] {
        let (mut least, mut most) = (u32::MAX, 0);
        for kind in [ZombieKind::Shuffler, ZombieKind::Sprinter] {
            for phase in (0..96).map(|k| k as f32 / 96.0) {
                let mut sim = quiet(1);
                become_(&mut sim, kind, Parts::LEG_L, vec2(0.0, -3.0));
                let w = sim.world_mut();
                w.players[0].pos = vec2(0.0, 1.0);
                (w.pieces[0].phase, w.pieces[0].mind) = (phase, Mind::Roam);
                let mut view = view_of(sim.world());
                view.world.tick = 200;
                let mut stage = Stage::new(library());
                let mut beats = 0;
                for n in 0..300 {
                    view.world.tick += u32::from(passing);
                    frames(&mut stage, &view, 1, &StageOptions::default());
                    beats += u32::from(n >= 180 && (heard(&stage, Sfx::Jump) || heard(&stage, Sfx::StepSoft)));
                }
                (least, most) = (least.min(beats), most.max(beats));
            }
        }
        println!("{what}: a leg is heard {least} to {most} times in two seconds");
        // Two seconds are not quite three hops, with two sounds each.
        let want = if passing { 5..=6 } else { 0..=0 };
        assert!(want.contains(&least) && want.contains(&most), "{what}: {least} to {most}");
    }
}

#[test]
fn the_sky_brightens_over_the_last_of_a_night_and_the_bell_waits_for_its_end() {
    let mut view = view_of(quiet(1).world());
    let mut stage = Stage::new(library());
    let mut light = |scenario: Scenario, left: f32, over: Option<End>, frames: u32| {
        view.config.scenario = scenario;
        view.world.over = over;
        view.world.score.ticks = ((tune::NIGHT_LENGTH - left) * TICK_HZ as f32) as u32;
        for _ in 0..frames {
            stage.frame(&view, &[], DT, &StageOptions::default());
        }
        (stage.scene().post.dawn, stage.scene().post.toll)
    };
    assert_eq!(light(Scenario::Night, 299.0, None, 1), (0.0, 0.0));
    assert_eq!(light(Scenario::Night, 30.0, None, 1), (0.0, 0.0));
    let mut before = 0.0;
    for left in [25.0, 20.0, 15.0, 10.0, 5.0, 0.0] {
        let (dawn, toll) = light(Scenario::Night, left, None, 1);
        assert!(dawn > before && dawn < 0.5 && toll == 0.0, "{left} s before: {dawn} {toll}");
        before = dawn;
    }
    // On from there, without a step back, to broad daylight.
    let (dawn, toll) = light(Scenario::Night, 0.0, Some(End::Bell), 1);
    assert!(dawn >= before && dawn < before + 0.05 && toll > 0.0, "{before} {dawn} {toll}");
    assert_eq!(light(Scenario::Night, 0.0, Some(End::Bell), 300), (1.0, 1.0));
    // There is no dawn in endless, however long it goes on.
    assert_eq!(light(Scenario::Run, 5.0, None, 1), (0.0, 0.0));
}

#[test]
fn a_run_that_is_lost_ends_as_it_always_did() {
    let mut sim = quiet(1);
    sim.step(&[]);
    let mut stage = Stage::new(library());
    let mut view = view_of(sim.world());
    frames(&mut stage, &view, 5, &StageOptions::default());
    view.world.over = Some(End::Fell(FinalBlow { player: 0, kind: ZombieKind::Boxer, shape: Shape::Whole, attack: AttackKind::Jab }));
    stage.frame(&view, &[Event::RunOver], DT, &StageOptions::default());
    assert!(heard(&stage, Sfx::GameOver) && !heard(&stage, Sfx::NightBell));
    frames(&mut stage, &view, 120, &StageOptions::default());
    assert_eq!(stage.scene().post.dawn, 0.0);
    assert!(stage.actors[0].joint(J::Head).expect("a head").y > 1.0, "nobody sits down");
}

/// A guest may hear that it is over before the picture that says how: then there is no sound of a loss until it is known to be one, and none after a bell.
#[test]
fn a_loss_is_not_heard_before_it_is_known() {
    let mut sim = quiet(1);
    sim.step(&[]);
    let fell = End::Fell(FinalBlow { player: 0, kind: ZombieKind::Boxer, shape: Shape::Whole, attack: AttackKind::Jab });
    for (end, losses) in [(End::Bell, 0), (fell, 1)] {
        let mut stage = Stage::new(library());
        let mut view = view_of(sim.world());
        frames(&mut stage, &view, 5, &StageOptions::default());
        for n in 0..40 {
            let events: &[Event] = if n == 0 { &[Event::RunOver] } else { &[] };
            stage.frame(&view, events, DT, &StageOptions::default());
            assert!(!heard(&stage, Sfx::GameOver), "{end:?}: {n} pictures before it is known");
        }
        view.world.over = Some(end);
        let mut told = 0;
        for _ in 0..200 {
            stage.frame(&view, &[], DT, &StageOptions::default());
            told += u32::from(heard(&stage, Sfx::GameOver));
        }
        assert_eq!(told, losses, "{end:?}");
        // What was never told does not go over into the next game.
        view.world.over = None;
        stage.frame(&view, &[Event::RunOver], DT, &StageOptions::default());
        stage.frame(&view_of(sim.world()), &[], DT, &StageOptions { menu: true, ..Default::default() });
        view.world.over = Some(fell);
        stage.frame(&view, &[], DT, &StageOptions::default());
        assert!(!heard(&stage, Sfx::GameOver), "{end:?}: the next game");
    }
}

#[test]
fn a_run_begins_above_the_roofs() {
    let sim = quiet(1);
    let film = |reduced_motion: bool| {
        let mut stage = Stage::new(library());
        let opts = StageOptions { reduced_motion, ..Default::default() };
        let mut out = Vec::new();
        for n in 0..=180u32 {
            let mut view = view_of(sim.world());
            view.phase = Phase::Countdown(3.0 - n as f32 * DT);
            let c = stage.frame(&view, &[], DT, &opts).camera;
            assert_eq!(stage.camera_yaw(), PI, "steering reads the heading");
            out.push(c.eye);
        }
        let view = view_of(sim.world());
        out.push(stage.frame(&view, &[], DT, &opts).camera.eye);
        out
    };
    let eyes = film(false);
    assert!(eyes[0].y > 35.0, "{}", eyes[0]);
    assert!(eyes.windows(2).all(|w| w[1].y <= w[0].y + 1e-3 && w[1].distance(w[0]) < 1.0), "down in one go");
    assert!(eyes[121].distance(eyes[180]) < 0.05 && eyes[181].distance(eyes[180]) < 0.05, "settled for the last second");
    let calm = film(true);
    assert!(calm.iter().all(|e| e.distance(calm[180]) < 0.05), "a plain cut");
    assert!(calm[180].distance(eyes[180]) < 0.3);
}

#[test]
fn different_blows_sound_different() {
    let mut cues = Cues::default();
    let mut ask = |f: &dyn Fn(&mut Cues)| {
        cues.begin(Vec3::ZERO, PI, 1.0);
        f(&mut cues);
        // A yelp of the one before may come first.
        *cues.sounds.last().expect("a sound")
    };
    let down = Some(Action::Slash(Swing::DownLeft));
    let up = Some(Action::Slash(Swing::UpLeft));
    let cut = |seam, stroke| move |c: &mut Cues| c.cut(seam, ZombieKind::Shuffler, stroke, 0, Vec3::ZERO);
    assert_eq!(ask(&cut(Seam::Waist, down)).sfx, Sfx::Slice);
    assert_eq!(ask(&cut(Seam::Shoulder(Side::Left), down)).sfx, Sfx::Clack);
    assert_eq!(ask(&cut(Seam::Wrist(Side::Left), up)).sfx, Sfx::Snick);
    let (heavy, light) = (ask(&cut(Seam::Waist, down)), ask(&cut(Seam::Waist, up)));
    assert!(heavy.gain > light.gain && heavy.pitch < light.pitch);
    let (big, small) =
        (ask(&|c: &mut Cues| c.bat(Shape::Legs, down, 0, Vec3::ZERO)), ask(&|c: &mut Cues| c.bat(Shape::Palm, down, 0, Vec3::ZERO)));
    assert!(big.gain > small.gain && big.pitch < small.pitch);
}

#[test]
fn calm_settings_keep_the_camera_still_when_a_stall_lands_and_a_night_ends() {
    let (lib, _) = with_stalls();
    let sim = quiet(1);
    let film = |opts: StageOptions, stall: Stall, over: Option<End>| {
        let mut stage = Stage::new(&lib);
        let mut view = view_of(sim.world());
        frames(&mut stage, &view, 60, &opts);
        (view.world.stalls[0], view.world.over) = (stall, over);
        let mut eyes = Vec::new();
        for _ in 0..240 {
            eyes.push(stage.frame(&view, &[], DT, &opts).camera.eye);
            view.world.stalls[0] = if over.is_some() { stall } else { view.world.stalls[0].next() };
        }
        eyes
    };
    let up = Stall::Up { rest: 9.0 };
    let apart = |a: &[Vec3], b: &[Vec3]| a.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    let calm = StageOptions { reduced_shake: true, ..Default::default() };
    let falls = Stall::Falling { t: 0.0 };
    assert!(apart(&film(calm, falls, None), &film(calm, up, None)) < 1e-4, "reduced shake");
    let lively = StageOptions::default();
    assert!(apart(&film(lively, falls, None), &film(lively, up, None)) > 0.01, "and without it the ground does shake");

    let still = StageOptions { reduced_motion: true, ..Default::default() };
    assert!(apart(&film(still, up, Some(End::Bell)), &film(still, up, None)) < 0.05, "reduced motion");
    assert!(apart(&film(lively, up, Some(End::Bell)), &film(lively, up, None)) > 1.0, "eases back otherwise");
}

/// Four samurai among the new kinds in the new states, before and after the bell: nothing is made of most of it yet, and nothing breaks.
#[test]
fn four_samurai_and_the_new_kinds_are_put_on() {
    let mut sim = Sim::new(RunConfig { players: 4, scenario: Scenario::Quiet, ..RunConfig::default() });
    let minds = [Mind::Roam, Mind::Held { by: 1 }, Mind::Drum { t: 0.0 }, Mind::Away { t: 0.0, total: 30.0 }];
    for i in 0..8 {
        let kind = if i % 2 == 0 { ZombieKind::Hugger } else { ZombieKind::Drummer };
        sim.spawn_zombie(kind, vec2(i as f32 - 4.0, -2.0), 0.0);
    }
    let mut world = sim.world().clone();
    for (p, mind) in world.pieces.iter_mut().zip(minds.iter().cycle()) {
        p.mind = *mind;
    }
    let mut stage = Stage::new(library());
    let events = [Event::Horn, Event::PlayerLeft { player: 3 }, Event::Ping { player: 3 }];
    for n in 0..600 {
        world.tick = n;
        if n == 300 {
            world.over = Some(End::Bell);
        }
        check(stage.frame(&view_of(&world), &events, DT, &StageOptions::default()), "four");
    }
}

/// The library with its triangles, for anything that has to be measured where it is drawn.
fn solid() -> &'static (Library, sev_render::MeshStore) {
    static L: OnceLock<(Library, sev_render::MeshStore)> = OnceLock::new();
    L.get_or_init(|| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/assets/models");
        let names = ["samurai_a", "samurai_b", "samurai_c", "samurai_d"];
        let files: Vec<(&str, Vec<u8>)> =
            names.iter().map(|n| (*n, std::fs::read(dir.join(format!("{n}.glb"))).expect("a model"))).collect();
        let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        load_library(&files).expect("models")
    })
}

/// Where the vertices of one node of one samurai are drawn.
fn drawn(scene: &Scene, seat: usize, node: &str) -> Option<(Mat4, Vec<Vec3>)> {
    let (library, store) = solid();
    let model = [&library.samurai_a, &library.samurai_b, &library.samurai_c, &library.samurai_d][seat];
    let mesh = model.find(node).and_then(|i| model.nodes[i].mesh).expect("a mesh");
    // The two libraries number their meshes differently.
    let other = [&self::library().samurai_a, &self::library().samurai_b, &self::library().samurai_c, &self::library().samurai_d][seat];
    let drawn = other.find(node).and_then(|i| other.nodes[i].mesh).expect("a mesh");
    let at = scene.instances.iter().find(|i| i.mesh == drawn)?.transform;
    Some((at, store.positions(mesh).iter().map(|p| at.transform_point3(*p)).collect()))
}

#[test]
fn no_crest_ploughs_the_floor_in_a_roll() {
    let mut sim = quiet(4);
    for (k, s) in sim.world_mut().players.iter_mut().enumerate() {
        s.pos = vec2(k as f32 * 3.0 - 4.5, 3.0);
    }
    let mut stage = Stage::new(library());
    let mut deepest = [f32::MAX; 4];
    let roll = PlayerInput { mv: vec2(0.0, -1.0), action: Some(Action::Roll), action_num: 1 };
    for n in 0..90u32 {
        sim.step(&if n >= 30 { [roll; 4] } else { [PlayerInput::default(); 4] });
        let scene = stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        for (k, deep) in deepest.iter_mut().enumerate() {
            let (_, head) = drawn(scene, k, "head").expect("a head");
            *deep = head.iter().fold(*deep, |m, p| m.min(p.y));
        }
    }
    println!("lowest of each helmet in a roll: {deepest:?}");
    assert!(deepest.iter().all(|d| *d >= -0.10), "{deepest:?}");
}

/// However long the rules make a roll here, slide and all, the samurai stays down to its end and gets up after it.
#[test]
fn nobody_stands_up_while_still_sliding() {
    for place in [Place::Fair, Place::Bath] {
        let mut sim = Sim::new(RunConfig { scenario: Scenario::Quiet, place, aim_assist: false, ..RunConfig::default() });
        sim.world_mut().players[0].pos = vec2(-6.0, 8.0);
        sim.world_mut().pieces[0].pos = vec2(0.0, 40.0);
        let mut stage = Stage::new(library());
        let whole = tune::roll_time(place) + tune::roll_slide(place);
        let roll = PlayerInput { mv: vec2(1.0, 0.0), action: Some(Action::Roll), action_num: 1 };
        let (mut late, mut after) = (0, 1.0f32);
        for n in 0..180u32 {
            sim.step(&[if n >= 30 { roll } else { PlayerInput::default() }]);
            stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
            let upright = stage.heroes[0].upright();
            match sim.world().players[0].stance {
                Stance::Roll { t, .. } if t > whole * 0.5 && t < whole * 0.84 => {
                    late += 1;
                    assert!(upright < 0.1, "{place:?}: standing {upright} at {t} of {whole}");
                }
                Stance::Free if n > 30 => after = upright,
                _ => {}
            }
        }
        assert!(late > 5 && after > 0.95, "{place:?}: {late} {after}");
    }
}

#[test]
fn a_resting_blade_clears_every_helmet() {
    let mut sim = quiet(4);
    for (k, s) in sim.world_mut().players.iter_mut().enumerate() {
        s.pos = vec2(k as f32 * 3.0 - 4.5, 3.0);
    }
    let mut stage = Stage::new(library());
    let mut closest = [f32::MAX; 4];
    for n in 0..900u32 {
        sim.world_mut().pieces.clear();
        sim.step(&[]);
        let scene = stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        if n < 30 {
            continue;
        }
        for (k, close) in closest.iter_mut().enumerate() {
            let (sword, _) = drawn(scene, k, "sword").expect("a sword");
            let (from, to) = (sword.transform_point3(Vec3::Z * 0.3), sword.transform_point3(Vec3::Z * 2.5));
            let (_, head) = drawn(scene, k, "head").expect("a head");
            for p in head {
                let along = ((p - from).dot(to - from) / (to - from).length_squared()).clamp(0.0, 1.0);
                *close = close.min(p.distance(from.lerp(to, along)));
            }
        }
    }
    println!("nearest the resting blade comes to each helmet: {closest:?}");
    assert!(closest.iter().all(|d| *d > 0.05), "{closest:?}");
}

const KINDS: [ZombieKind; 5] = [ZombieKind::Shuffler, ZombieKind::Sprinter, ZombieKind::Boxer, ZombieKind::Hugger, ZombieKind::Drummer];

/// The furthest any joint of the only piece is from a spot, along the floor.
fn farthest(stage: &Stage, from: Vec2) -> f32 {
    let a = &stage.actors[0];
    let joints = (0..rig::JN).filter(|&j| a.parts.any(rig::part_of(j)));
    joints.map(|j| vec2(a.at[j].x, a.at[j].z).distance(from)).fold(0.0, f32::max)
}

#[test]
fn a_piece_that_comes_back_by_a_gate_does_not_slide_there() {
    let gate = &Arena::fair().spawns[0];
    // As the rules send a straggler in again, and then anything that might still be going head over heels.
    let loose = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
    let cases = KINDS.map(|k| (k, Parts::ALL, Mind::Roam, Mind::Arrive { t: 0.0 })).into_iter().chain(
        [Parts::HEAD_TORSO, Parts::LEGS, loose].map(|parts| {
            let going = Mind::Tumble { t: 0.1, total: 1.0 };
            (ZombieKind::Shuffler, parts, going, Mind::Tumble { t: 0.12, total: 1.0 })
        }),
    );
    for (kind, parts, before, after) in cases {
        let mut sim = quiet(1);
        become_(&mut sim, kind, parts, vec2(-gate.pos.x.signum() * 10.0, -gate.pos.y));
        let mut stage = Stage::new(library());
        let mut view = view_of(sim.world());
        view.world.pieces[0].mind = before;
        for _ in 0..8 {
            stage.frame(&view, &[], DT, &StageOptions::default());
        }
        assert!(view.world.pieces[0].pos.distance(gate.pos) > 20.0, "a long way");
        let p = &mut view.world.pieces[0];
        (p.pos, p.mind, p.yaw) = (gate.pos, after, gate.facing.x.atan2(gate.facing.y));
        for n in 0..12 {
            stage.frame(&view, &[], DT, &StageOptions::default());
            let off = farthest(&stage, gate.pos);
            assert!(off < 2.0, "{kind:?} {parts:?}, frame {n}: still {off} m from the gate");
        }
    }
}

/// What the picture says a zombie is: its outfit, and which of the heads it wears.
fn dressed(scene: &Scene, kind: ZombieKind) -> (BTreeSet<u8>, BTreeSet<u32>) {
    let l = library();
    let model = [&l.shuffler, &l.sprinter, &l.boxer, &l.hugger, &l.drummer, &l.stitcher, &l.rammer, &l.lobber][rig::row(kind)];
    let mesh = |name: &str| model.find(name).and_then(|i| model.nodes[i].mesh).map(|m| m.0);
    let heads: BTreeSet<u32> = ["head", "head_1", "head_2"].iter().filter_map(|n| mesh(n)).collect();
    assert_eq!(heads.len(), paint::HEADS, "{kind:?}");
    let worn = scene.instances.iter().filter(|i| i.outfit > 0);
    (worn.clone().map(|i| i.outfit).collect(), worn.filter(|i| heads.contains(&i.mesh.0)).map(|i| i.mesh.0).collect())
}

#[test]
fn a_zombie_keeps_its_head_and_clothes_through_cuts_joins_and_on_a_guest() {
    for kind in KINDS {
        let mut seen = BTreeSet::new();
        for origin in 1..30u32 {
            let mut sim = quiet(1);
            become_(&mut sim, kind, Parts::ALL, vec2(0.0, -3.0));
            sim.world_mut().pieces[0].origin = origin;
            let whole = view_of(sim.world());
            let mut stage = Stage::new(library());
            let first = dressed(stage.frame(&whole, &[], DT, &StageOptions::default()), kind);
            assert_eq!((first.0.len(), first.1.len()), (1, 1), "one outfit, one head");
            // In two.
            let mut cut = view_of(sim.world());
            let mut legs = cut.world.pieces[0].clone();
            let p = &mut cut.world.pieces[0];
            (p.parts, p.shape) = (Parts::HEAD_TORSO, cut::shape_of(Parts::HEAD_TORSO));
            legs.id += 1000;
            (legs.parts, legs.shape) = (Parts::LEGS, Shape::Legs);
            cut.world.pieces.push(legs);
            assert_eq!(dressed(stage.frame(&cut, &[], DT, &StageOptions::default()), kind), first, "cut");
            // And together again.
            for _ in 0..40 {
                assert_eq!(dressed(stage.frame(&whole, &[], DT, &StageOptions::default()), kind), first, "joined");
            }
            // Somebody who comes in now has seen none of it.
            let mut guest = Stage::new(library());
            assert_eq!(dressed(guest.frame(&whole, &[], DT, &StageOptions::default()), kind), first, "a guest");
            seen.insert(first);
        }
        assert_eq!(seen.iter().map(|s| &s.1).collect::<BTreeSet<_>>().len(), paint::HEADS, "{kind:?}: every head is worn");
        assert!(seen.len() > 6, "{kind:?}: nine looks to be had, {} seen", seen.len());
    }
}

#[test]
fn two_halves_stand_up_into_each_other() {
    let mut sim = quiet(1);
    become_(&mut sim, ZombieKind::Shuffler, Parts::ALL, vec2(0.0, -3.0));
    let whole = view_of(sim.world());
    let mut apart = view_of(sim.world());
    let mut legs = apart.world.pieces[0].clone();
    let p = &mut apart.world.pieces[0];
    (p.parts, p.shape) = (Parts::HEAD_TORSO, Shape::Upper);
    p.mind = Mind::Recover { t: 0.0, total: 9.0 };
    legs.id += 1000;
    legs.pos.x += 1.6;
    (legs.parts, legs.shape, legs.mind) = (Parts::LEGS, Shape::Legs, Mind::Recover { t: 0.0, total: 9.0 });
    apart.world.pieces.push(legs);
    let mut joined = view_of(sim.world());
    joined.world.pieces[0].mind = Mind::Tripped { t: 0.3, total: 1.2 };
    drop(whole);

    let mut stage = Stage::new(library());
    for _ in 0..60 {
        stage.frame(&apart, &[], DT, &StageOptions::default());
    }
    let at = |stage: &Stage| stage.actors[0].at;
    let shin = rig::J::ShinL as usize;
    let lay = stage.actors[1].at[shin];
    stage.frame(&joined, &[], DT, &StageOptions::default());
    assert!(at(&stage)[shin].distance(lay) < 0.15, "the legs start where they lay: {}", at(&stage)[shin].distance(lay));
    let mut before = at(&stage);
    let mut highest = 0.0f32;
    for n in 0..60 {
        stage.frame(&joined, &[], DT, &StageOptions::default());
        let now = at(&stage);
        let step = now.iter().zip(&before).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
        assert!(step < 0.4, "frame {n}: {step} m at once");
        highest = highest.max(now[rig::J::Head as usize].y);
        before = now;
    }
    assert!(highest > 1.2, "they meet standing: {highest}");
    const { assert!(actor::JOIN_TIME < 0.5) };
}

#[test]
fn four_seats_are_told_apart_without_colour() {
    let mut sim = quiet(4);
    for (k, s) in sim.world_mut().players.iter_mut().enumerate() {
        s.pos = vec2(k as f32 * 4.0 - 6.0, 3.0);
    }
    let mut stage = Stage::new(library());
    let scene = stage.frame(&view_of(sim.world()), &[], DT, &StageOptions::default());
    let count = |k: usize| {
        let at = flat(sim.world().players[k].pos);
        scene.decals.iter().filter(|d| d.pos.distance(at) < 1.2 && d.shape != DecalShape::Blob).count()
    };
    assert_eq!([count(0), count(1), count(2), count(3)], [1, paint::RING_DASHES, 2, paint::RING_DOTS]);
}

#[test]
fn whoever_is_missing_kneels_half_there_then_bows_and_is_gone() {
    let mut sim = quiet(4);
    for (k, s) in sim.world_mut().players.iter_mut().enumerate() {
        s.pos = vec2(k as f32 * 4.0 - 6.0, 3.0);
    }
    let mut stage = Stage::new(library());
    stage.frame(&view_of(sim.world()), &[], DT, &StageOptions::default());
    sim.set_here(3, false);
    let meshes: BTreeSet<u32> = library().samurai_d.nodes.iter().filter_map(|n| n.mesh).map(|m| m.0).collect();
    let head = library().samurai_d.find("head").and_then(|i| library().samurai_d.nodes[i].mesh).expect("a head").0;
    let wait = (tune::AWAY_TIME / DT) as u32;
    for n in 0..wait + 200 {
        sim.world_mut().pieces.clear();
        sim.step(&[]);
        let scene = stage.frame(&view_of(sim.world()), sim.events(), DT, &StageOptions::default());
        let there: Vec<_> = scene.instances.iter().filter(|i| meshes.contains(&i.mesh.0)).collect();
        if n == 200 {
            assert!(there.iter().all(|i| (i.opacity - 0.5).abs() < 0.01), "half seen through");
            let y = there.iter().find(|i| i.mesh.0 == head).expect("a head").transform.w_axis.y;
            assert!(y < 1.2, "kneeling: the head is at {y}");
        }
        if n > wait + 100 {
            let at = flat(sim.world().players[3].pos);
            assert!(there.is_empty() && !scene.decals.iter().any(|d| d.pos.distance(at) < 1.0), "gone, ring and all");
        }
    }
}

/// A linear colour as somebody sees it who is missing one kind of cone (Machado and others, at full strength), in CIE Lab.
fn seen(c: [f32; 3], eyes: usize) -> [f32; 3] {
    const EYES: [[[f32; 3]; 3]; 4] = [
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
        [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
        [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
    ];
    let [r, g, b] = EYES[eyes].map(|row| (row[0] * c[0] + row[1] * c[1] + row[2] * c[2]).clamp(0.0, 1.0));
    let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.9505);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.089);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

#[test]
fn the_second_palette_is_told_apart_by_any_eyes_on_every_floor() {
    // Linear: the fair's violet paving, the bathhouse's teal tiles, the train's dark red boards, snow by night.
    let floors = [[0.07, 0.06, 0.20], [0.04, 0.10, 0.12], [0.10, 0.035, 0.03], [0.55, 0.65, 0.80]];
    let apart = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt();
    for eyes in 0..4 {
        let (low, high) = (seen(fx::ORANGE, eyes), seen(fx::BLUE, eyes));
        assert!(apart(low, high) > 60.0, "eyes {eyes}: {}", apart(low, high));
        // In lightness alone, too.
        assert!(low[0] - high[0] > 20.0, "eyes {eyes}: {} against {}", low[0], high[0]);
        for (n, floor) in floors.iter().enumerate() {
            let floor = seen(*floor, eyes);
            for mark in [low, high] {
                assert!(apart(mark, floor) > 24.0, "eyes {eyes}, floor {n}: {}", apart(mark, floor));
            }
        }
    }
}

#[test]
fn asked_for_the_second_palette_marks_and_attackers_turn_orange_and_blue() {
    let marks = |second: bool| {
        let mut sim = quiet(1);
        sim.world_mut().players[0].pos = vec2(0.0, 3.0);
        become_(&mut sim, ZombieKind::Shuffler, Parts::ALL, vec2(0.0, 1.8));
        let mut stage = Stage::new(library());
        let opts = StageOptions { second_palette: second, ..Default::default() };
        let mut world = sim.world().clone();
        let mut colours = Vec::new();
        let mut edges = Vec::new();
        for attack in [AttackKind::Swat, AttackKind::Headbutt, AttackKind::Kick, AttackKind::Jab, AttackKind::Trip, AttackKind::Hug] {
            world.pieces[0].mind = Mind::WindUp { attack, t: 0.4, total: 0.9 };
            let mut scene = stage.frame(&view_of(&world), &[], DT, &opts).clone();
            for _ in 0..30 {
                scene = stage.frame(&view_of(&world), &[], DT, &opts).clone();
            }
            colours.extend(
                scene
                    .decals
                    .iter()
                    .filter(|d| matches!(d.shape, DecalShape::Arc { .. } | DecalShape::Lane | DecalShape::Disc))
                    .map(|d| d.color),
            );
            let edge = scene.instances.iter().map(|i| i.outline).filter(|o| o[3] > 0.0 && o[3] < paint::HERO_OUTLINE);
            edges.extend(edge.filter(|o| {
                fx::edge_of(sev_sim::Band::Low, second)[..] == o[..3] || fx::edge_of(sev_sim::Band::High, second)[..] == o[..3]
            }));
        }
        assert!(!edges.is_empty(), "the attacker wears the colour of its mark");
        colours
    };
    for (second, palette) in [(false, [fx::AMBER, fx::MAGENTA]), (true, [fx::ORANGE, fx::BLUE])] {
        let found = marks(second);
        for want in palette {
            assert!(found.iter().any(|c| c[..3] == want), "{second}: {want:?} in {found:?}");
        }
        assert!(found.iter().all(|c| palette.iter().any(|p| c[..3] == *p)), "{found:?}");
    }
}

#[test]
fn a_wind_up_is_heard_however_full_the_frame() {
    let mut cues = cues::Cues::default();
    cues.begin(Vec3::ZERO, 0.0, DT);
    let soft = [
        Sfx::Join,
        Sfx::SplashSmall,
        Sfx::StepSoft,
        Sfx::PickUp,
        Sfx::DrumPulse,
        Sfx::SlideWet,
        Sfx::RollWet,
        Sfx::ClimbOut,
        Sfx::Land,
        Sfx::Clack,
    ];
    for sfx in soft {
        cues.play(sfx, 0.6, Vec3::X * 2.0, 1.0);
    }
    assert_eq!(cues.sounds.len(), soft.len());
    for attack in [AttackKind::Hug, AttackKind::Thump, AttackKind::Jab] {
        cues.wind_up(attack, Vec3::X * 6.0);
    }
    for sfx in [Sfx::HugAww, Sfx::DrumHup, Sfx::GloveTap] {
        assert!(cues.sounds.iter().any(|s| s.sfx == sfx), "{sfx:?}");
    }
    assert_eq!(cues.sounds.len(), soft.len());
    // Further off is fainter.
    let gain = |far: f32| {
        let mut cues = cues::Cues::default();
        cues.begin(Vec3::ZERO, 0.0, DT);
        cues.play(Sfx::Join, 0.6, Vec3::X * far, 1.0);
        cues.sounds.first().map_or(0.0, |s| s.gain)
    };
    assert!(gain(2.0) > gain(8.0) && gain(8.0) > gain(16.0) && gain(2.0) < 0.6);
}

#[test]
fn a_boxer_and_a_hugger_are_told_apart_by_their_hands() {
    for parts in [Parts::ALL, Parts::ALL.without(Parts::LEGS)] {
        // The widest the boxer's hands ever get apart, the narrowest the hugger's.
        let spans = [ZombieKind::Boxer, ZombieKind::Hugger].map(|kind| {
            let mut sim = quiet(1);
            sim.world_mut().players[0].pos = vec2(0.0, 12.0);
            become_(&mut sim, kind, parts, vec2(0.0, -3.0));
            let mut view = view_of(sim.world());
            view.world.pieces[0].mind = Mind::Roam;
            let mut stage = Stage::new(library());
            let (mut least, mut most) = (f32::MAX, 0.0f32);
            for n in 0..180 {
                view.world.pieces[0].pos.y += 0.9 * DT;
                stage.frame(&view, &[], DT, &StageOptions::default());
                if n >= 40 {
                    let hand = |j| stage.actors[0].joint(j).expect("a hand");
                    let span = hand(rig::J::PalmL).distance(hand(rig::J::PalmR));
                    (least, most) = (least.min(span), most.max(span));
                }
            }
            (least, most)
        });
        assert!(spans[1].0 > spans[0].1 + 0.3, "{parts:?}: boxer {:?}, hugger {:?}", spans[0], spans[1]);
    }
}

#[test]
fn a_zombie_dozes_in_the_steam_and_wakes_with_a_start_when_it_goes() {
    let mut sim = Sim::new(RunConfig { scenario: Scenario::Quiet, place: Place::Bath, ..RunConfig::default() });
    become_(&mut sim, ZombieKind::Shuffler, Parts::ALL, vec2(-13.0, -11.0));
    sim.world_mut().players[0].pos = vec2(12.0, 12.0);
    let mut view = view_of(sim.world());
    view.world.pieces[0].mind = Mind::Roam;
    // The first tick at which the north-west quarter is thick, and one at which it is clear again.
    let thick = (0..u32::MAX).find(|&t| sev_sim::place::steam_at(t, vec2(-13.0, -11.0)) >= 1.0).expect("steam");
    let clear = (thick..u32::MAX).find(|&t| sev_sim::place::steam_at(t, vec2(-13.0, -11.0)) == 0.0).expect("clear");
    let head = |stage: &Stage| stage.actors[0].joint(rig::J::Head).expect("a head").y;
    let mut stage = Stage::new(library());
    view.world.score.ticks = clear;
    frames(&mut stage, &view, 90, &StageOptions::default());
    let awake = head(&stage);
    view.world.score.ticks = thick;
    frames(&mut stage, &view, 90, &StageOptions::default());
    assert!(stage.actors[0].dozing && head(&stage) < awake - 0.05, "{} {awake}", head(&stage));
    let nodding = head(&stage);
    view.world.score.ticks = clear;
    frames(&mut stage, &view, 12, &StageOptions::default());
    assert!(!stage.actors[0].dozing && head(&stage) > nodding + 0.25, "{} {nodding}", head(&stage));
    // A samurai at its elbow wakes it, steam or no steam.
    view.world.score.ticks = thick;
    view.world.players[0].pos = view.world.pieces[0].pos + vec2(2.0, 0.0);
    frames(&mut stage, &view, 2, &StageOptions::default());
    assert!(!stage.actors[0].dozing);
}

#[test]
fn beside_a_samurai_only_an_attacker_stays_bright_and_the_marks_are_drawn_again_over_the_crowd() {
    let mut sim = quiet(1);
    let at = sim.world().players[0].pos + vec2(1.0, 0.0);
    become_(&mut sim, ZombieKind::Shuffler, Parts::ALL, at);
    let body: BTreeSet<u32> = library().shuffler.nodes.iter().filter_map(|n| n.mesh).map(|m| m.0).collect();
    let mut view = view_of(sim.world());
    let tint = |stage: &Stage| stage.scene().instances.iter().filter(|i| body.contains(&i.mesh.0)).map(|i| i.tint[1]).fold(0.0, f32::max);
    let mut stage = Stage::new(library());
    frames(&mut stage, &view, 40, &StageOptions::default());
    let beside = tint(&stage);
    view.world.pieces[0].mind = Mind::WindUp { attack: AttackKind::Swat, t: 0.3, total: 0.9 };
    frames(&mut stage, &view, 1, &StageOptions::default());
    assert!(tint(&stage) > beside * 1.6, "{} {beside}", tint(&stage));
    let crowns = &stage.scene().crowns;
    assert!(crowns.iter().any(|d| matches!(d.shape, DecalShape::Ring { .. })), "{crowns:?}");
    assert_eq!(crowns.iter().filter(|d| d.shape == DecalShape::Arrow).count(), 1);
}
