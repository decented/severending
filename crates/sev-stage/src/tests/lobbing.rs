//! A Lobber's throw from the first bend to the thud, played by the rules: what is seen of it and what is heard.

use super::*;
use rig::J;

const HAND: Parts = Parts::PALM_L.with(Parts::FINGERS_L);
const HAND_R: Parts = Parts::PALM_R.with(Parts::FINGERS_R);
const ARM: Parts = Parts::ARM_L.with(HAND);
const ARM_R: Parts = Parts::ARM_R.with(HAND_R);
const TORSO: Parts = Parts::ALL.without(Parts::LEGS);
/// At the top of the square, with nothing hard near by.
const TOP: Vec2 = vec2(0.0, 15.0);

/// Bodies that can throw, and things there are to be thrown.
const WHO: [Parts; 6] =
    [Parts::ALL, Parts::ALL.without(ARM_R), Parts::ALL.without(ARM), Parts::ALL.without(HAND_R).without(ARM), TORSO, TORSO.without(ARM)];
const WHAT: [(ZombieKind, Parts); 5] = [
    (ZombieKind::Shuffler, ARM),
    (ZombieKind::Shuffler, ARM_R),
    (ZombieKind::Sprinter, Parts::ARM_L),
    (ZombieKind::Shuffler, HAND),
    (ZombieKind::Boxer, HAND_R),
];

/// A Lobber with something beside it to throw, and a samurai who stands there; nobody else.
struct Play {
    sim: Sim,
    stage: Stage,
    lobber: PieceId,
    load: PieceId,
    /// Shown as on the phone of a guest: nobody tells that one how fast something climbs.
    guest: bool,
}

impl Play {
    fn new(who: Parts, (kind, what): (ZombieKind, Parts)) -> Play {
        let mut sim = Sim::new(RunConfig { seed: 5, players: 1, scenario: Scenario::Quiet, aim_assist: false, ..RunConfig::default() });
        sim.world_mut().players[0].pos = TOP;
        sim.world_mut().pieces.clear();
        let at = TOP - vec2(0.0, 6.0);
        let mut put = |kind, parts, at, mind| {
            let id = sim.spawn_zombie(kind, at, 0.0);
            let p = sim.world_mut().pieces.iter_mut().find(|p| p.id == id).expect("just put there");
            (p.parts, p.shape, p.mind, p.vel) = (parts, cut::shape_of(parts), mind, Vec2::ZERO);
            id
        };
        let lobber = put(ZombieKind::Lobber, who, at, Mind::Roam);
        let load = put(kind, what, at + vec2(1.6, 0.4), Mind::Tripped { t: 0.0, total: 1e9 });
        Play { sim, stage: Stage::new(library()), lobber, load, guest: false }
    }

    /// One tick and its picture.
    fn step(&mut self) {
        self.sim.world_mut().players[0].balance = 3;
        self.sim.step(&[PlayerInput::default()]);
        self.show();
    }

    fn show(&mut self) {
        let mut view = view_of(self.sim.world());
        if self.guest {
            let thrown = view.world.pieces.iter_mut().filter(|p| matches!(p.mind, Mind::Thrown { .. }));
            thrown.for_each(|p| p.vy = 0.0);
        }
        self.stage.frame(&view, self.sim.events(), DT, &StageOptions::default());
        check(self.stage.scene(), "a throw");
    }

    fn piece(&self, id: PieceId) -> &Piece {
        self.sim.world().pieces.iter().find(|p| p.id == id).expect("it is gone")
    }

    fn actor(&self, id: PieceId) -> &Actor {
        self.stage.actors.iter().find(|a| a.id == id).expect("it is not shown")
    }

    fn rig(&self, id: PieceId) -> &rig::ZombieRig {
        &self.stage.zombies[rig::body(rig::halves(self.piece(id)))]
    }

    /// On to the first picture in which this is so.
    fn until(&mut self, what: impl Fn(&Play) -> bool) {
        for _ in 0..900 {
            self.step();
            if what(self) {
                return;
            }
        }
        panic!("it never came to that: {:?} {:?}", self.piece(self.lobber), self.piece(self.load));
    }

    fn winds_up(&self) -> bool {
        matches!(self.piece(self.lobber).mind, Mind::WindUp { attack: AttackKind::Throw, .. })
    }

    fn flies(&self) -> bool {
        matches!(self.piece(self.load).mind, Mind::Thrown { .. })
    }

    /// The lowest of what is drawn of it.
    fn lowest(&self, id: PieceId) -> f32 {
        let own = &self.stage.scene().instances[self.actor(id).drawn.clone()];
        let all = own
            .iter()
            .flat_map(|i| models().1.positions(i.mesh).into_iter().map(|p| i.transform.transform_point3(p).y).collect::<Vec<_>>());
        all.fold(f32::MAX, f32::min)
    }

    /// The circles on the floor: where, how large, how full.
    fn rings(&self) -> Vec<Decal> {
        let ring = |d: &&Decal| matches!(d.shape, DecalShape::Disc | DecalShape::Arc { .. });
        self.stage.scene().decals.iter().filter(ring).copied().collect()
    }
}

/// How far a part goes into the floor when it tumbles just as this one does, and nobody has thrown it.
fn just_tumbles(p: &Piece) -> f32 {
    let mut play = Play::new(Parts::ALL, (p.kind, p.parts));
    let (lobber, load) = (play.lobber, play.load);
    play.sim.world_mut().pieces.retain(|q| q.id != lobber);
    let mut deep = 0.0f32;
    for n in 0..60 {
        if n == 5 {
            let q = play.sim.world_mut().pieces.iter_mut().find(|q| q.id == load).expect("there");
            (q.mind, q.vel, q.vy, q.y, q.yaw) = (p.mind, p.vel, p.vy, p.y, p.yaw);
        }
        play.step();
        if n >= 5 && matches!(play.piece(load).mind, Mind::Tumble { .. }) {
            deep = deep.max(-play.lowest(load));
        }
    }
    deep
}

/// From lying on the floor to lying there again, for every body that can throw and everything it can have: the hand goes down to it, has it until it lets
/// go, and from there it is on its way within a tenth of a second. It is one and the same thing all the time, and drawn once.
#[test]
fn hand_and_load_go_together_from_the_floor_to_the_throw() {
    let mut tumbles = Vec::new();
    let mut worst_air = (0.0f32, String::new());
    let (mut worst_hand, mut worst_join, mut worst_late, mut worst_step, mut worst_low) =
        (0.0f32, 0.0f32, 0.0f32, (0.0f32, String::new()), (0.0f32, String::new()));
    for who in WHO {
        for (what, guest) in WHAT.iter().flat_map(|w| [(*w, false), (*w, true)]) {
            let mut play = Play { guest, ..Play::new(who, what) };
            let (mut before, mut off): (Option<[Vec3; rig::JN]>, Option<Vec3>) = (None, None);
            let (mut held, mut flown, mut down) = (0, 0, 0);
            let (mut deep, mut fallen) = (0.0f32, None);
            for n in 0..900 {
                play.step();
                let p = play.piece(play.load).clone();
                let name =
                    format!("{who:?} throws {:?} {:?}, picture {n}, {:?}, {:?}", what.0, what.1, play.piece(play.lobber).mind, p.mind);
                let a = play.actor(play.load);
                // No joint of it goes further in a picture than one that is thrown.
                let joints: Vec<usize> = (0..rig::JN).filter(|&j| p.parts.any(rig::part_of(j))).collect();
                if let Some(old) = before.filter(|_| n > 5) {
                    for &j in &joints {
                        let step = a.at[j].distance(old[j]);
                        if step > worst_step.0 {
                            worst_step = (step, format!("{name}, joint {j}"));
                        }
                    }
                }
                before = Some(a.at);
                // Once, and all of it.
                let meshes = joints.iter().filter(|&&j| play.rig(play.load).mesh_of(j, 0).is_some()).count();
                assert!(a.drawn.len() >= meshes && a.drawn.len() <= meshes + 2, "{name}: {} shapes", a.drawn.len());
                let whole: usize = play.stage.actors.iter().map(|a| a.drawn.len()).sum();
                let zombies = play.stage.scene().instances.iter().filter(|i| i.outfit > 0).count();
                assert_eq!(whole, zombies, "{name}: drawn beside its own");
                match p.mind {
                    Mind::Held { .. } => {
                        held += 1;
                        let up = p.y / tune::HOLD_HEIGHT;
                        let hand = play.actor(play.lobber).grip(play.rig(play.lobber), up);
                        let elbow = |j: J| a.at[j as usize];
                        let at = match (p.parts.any(Parts::ARM_L), p.parts.any(Parts::ARM_R)) {
                            (true, _) => elbow(J::ForeL),
                            (_, true) => elbow(J::ForeR),
                            _ => a.pos,
                        };
                        if up >= 0.76 {
                            worst_hand = worst_hand.max(at.distance(hand.at));
                            assert!(at.distance(hand.at) < 0.03, "{name}: {:.2} m out of its hand", at.distance(hand.at));
                        }
                        let low = -play.lowest(play.load);
                        // Before that it lies as it lay.
                        if up > 0.2 && low > worst_low.0 {
                            worst_low = (low, format!("{name}, {up:.2} of the way up"));
                        }
                    }
                    Mind::Thrown { t, .. } => {
                        flown += 1;
                        // What the rules have is where its middle is; near the floor it lies on that.
                        let way = v3(p.pos.x, p.y, p.pos.y);
                        let now = a.centre() - way;
                        let last = off.replace(now);
                        // On its first picture it is as far on from the hand as it goes in one.
                        if let Some(last) = last {
                            if p.y > 0.4 {
                                worst_join = worst_join.max(now.distance(last));
                                assert!(now.distance(last) < 0.1, "{name}: a jump of {:.2} m", now.distance(last));
                            }
                        }
                        if t > crate::actor::ON_ITS_WAY && p.y > 0.4 {
                            worst_late = worst_late.max(now.length());
                            assert!(now.length() < 0.02, "{name}: {:.2} m off its way", now.length());
                        }
                        if -play.lowest(play.load) > worst_air.0 {
                            worst_air = (-play.lowest(play.load), name.clone());
                        }
                    }
                    _ => {}
                }
                if flown > 0 && !play.flies() {
                    down += 1;
                    deep = deep.max(-play.lowest(play.load));
                    if down == 1 {
                        if deep > worst_air.0 {
                            worst_air = (deep, name.clone());
                        }
                        fallen = Some(p.clone());
                    }
                }
                // What it does once it is itself again is no longer the throw.
                if down > 0 && !matches!(p.mind, Mind::Tumble { .. }) {
                    break;
                }
            }
            assert!(held > 60 && flown >= air_ticks() as usize - 1 && down > 30, "{who:?} {what:?}: {held} {flown} {down}");
            tumbles.push((deep, just_tumbles(&fallen.expect("it came down"))));
        }
    }
    println!("{worst_hand:.3} m between hand and load, {worst_join:.3} m of a jump as it leaves, {worst_late:.3} m off its way after that");
    println!(
        "{:.3} m the longest step of a joint of it in a picture ({}); held {:.3} m into the floor ({})",
        worst_step.0, worst_step.1, worst_low.0, worst_low.1
    );
    let (thrown, plain) = tumbles.iter().fold((0.0f32, 0.0f32), |m, t| (m.0.max(t.0), m.1.max(t.1)));
    println!("into the floor as it tumbles afterwards: {:.3} m, and {:.3} m when the same part tumbles without a throw", thrown, plain);
    println!("{:.3} m into the floor in the air and as it comes down ({})", worst_air.0, worst_air.1);
    assert!(worst_air.0 < 0.10, "it comes down through the floor");
    assert!(thrown < plain + 0.02, "it tumbles as parts do");
    assert!(worst_step.0 < 0.48, "something leaps");
    assert!(worst_low.0 < 0.10, "it ploughs along the floor");
}

/// How the hand and what it throws stand as it lets go: the last pictures of the arm and the first of the flight, measured on whoever is drawn.
#[test]
fn it_lets_go_where_the_throw_begins() {
    for who in WHO {
        let mut play = Play::new(who, WHAT[0]);
        play.until(Play::winds_up);
        let mut last = Vec3::ZERO;
        let mut highest = 0.0f32;
        while !play.flies() {
            last = play.actor(play.load).centre();
            highest = highest.max(last.y);
            play.step();
        }
        let p = play.piece(play.load);
        let (first, way) = (play.actor(play.load).centre(), v3(p.pos.x, p.y, p.pos.y));
        println!(
            "{who:?}: up to {highest:.2} m; hand {last:.2}, first in the air {first:.2}, by the rules {way:.2}, off {:.2} m",
            last.distance(way)
        );
        // Over the top of its head, whole or not.
        let head = play.actor(play.lobber).joint(J::Head).expect("a head").y;
        assert!(highest > head + 0.3, "{who:?}: no higher than {highest:.2} m, its head is at {head:.2} m");
        // So near that the rest of the way is made up for in the tenth of a second there is, by less than 0.1 m in a picture.
        assert!(last.distance(way) < 0.6, "{who:?}: {:.2} m from where the throw begins", last.distance(way));
    }
}

/// Its shadow is under it all the way to the middle of the circle, and as strong at the top as at the end.
#[test]
fn its_shadow_runs_to_the_spot() {
    let mut play = Play::new(Parts::ALL, WHAT[0]);
    play.until(Play::flies);
    let spot = play.sim.world().circles[0].at;
    let mut far = f32::MAX;
    while play.flies() {
        let under = play.piece(play.load).pos;
        let blob = |d: &&Decal| d.shape == DecalShape::Blob && d.pos.distance(flat(under)) < 0.55 && d.color[3] > 0.5 && d.size.x < 0.4;
        let shadow = play.stage.scene().decals.iter().find(blob).expect("a shadow under it");
        let now = vec2(shadow.pos.x, shadow.pos.z).distance(spot);
        assert!(now < far + 0.02, "it goes back");
        far = now;
        play.step();
    }
    assert!(far < 0.45, "it ends {far:.2} m from the spot");
}

/// The circle is where the rules have it, from the first picture of the wind-up until the one in which it is down, and fills up to that. In no other picture
/// is there one, and none is drawn round whoever throws. Two halves: neither a jump nor a roll helps.
#[test]
fn the_circle_is_where_the_rules_have_it() {
    for who in [Parts::ALL, TORSO] {
        let mut play = Play::new(who, WHAT[0]);
        let mut seen = 0;
        for _ in 0..900 {
            play.step();
            let w = play.sim.world();
            let rings = play.rings();
            assert_eq!(!rings.is_empty(), play.winds_up() || play.flies(), "{who:?}");
            let Some(c) = w.circles.first() else {
                assert!(rings.is_empty());
                if seen > 0 {
                    break;
                }
                continue;
            };
            seen += 1;
            assert_eq!(rings.len(), 2, "{rings:?}");
            let left = c.lands.saturating_sub(w.tick) as f32 / crate::signs::FILLS as f32;
            for r in rings {
                assert!(r.pos.distance(flat(c.at)) < 1e-3 && r.size == Vec2::splat(tune::THROW_RADIUS), "{r:?}");
                assert!((r.fill - (1.0 - left).clamp(0.01, 1.0)).abs() < 1e-3, "{r:?}, {left}");
            }
        }
        assert!(seen as f32 > (tune::THROW.wind + tune::THROW_AIR) / DT - 3.0, "{seen} pictures");
    }
}

/// Struck as it winds up: the circle is gone in the same picture, what it held falls out of its hand, and nothing more is heard of the throw.
#[test]
fn called_off_it_is_gone_in_the_same_picture() {
    for after in [3, 15, 40, 65] {
        let mut play = Play::new(Parts::ALL, WHAT[0]);
        play.until(Play::winds_up);
        for _ in 0..after {
            play.step();
        }
        assert!(play.winds_up() && !play.rings().is_empty());
        let old = play.actor(play.load).at;
        let id = play.lobber;
        let lobber = play.sim.world_mut().pieces.iter_mut().find(|p| p.id == id).expect("there");
        lobber.mind = Mind::Tumble { t: 0.0, total: 0.8 };
        for n in 0..90 {
            play.step();
            assert!(play.rings().is_empty() && !play.flies(), "{after}: picture {n}");
            let words = play.stage.sounds().iter().filter(|s| s.warns || s.sfx == Sfx::Dodge).count();
            assert_eq!(words, 0, "{after}: heard in picture {n}");
            if n == 0 {
                let a = play.actor(play.load);
                let far = (0..rig::JN).filter(|&j| ARM.any(rig::part_of(j))).map(|j| a.at[j].distance(old[j])).fold(0.0, f32::max);
                assert!(far < 0.25, "{after}: it leaps {far:.2} m out of the hand");
            }
            if play.sim.world().circles.iter().any(|c| c.piece == play.load) {
                break;
            }
        }
    }
}

/// It calls as it begins and once more, each time with the seconds until what it throws is down; that is heard in the air once, and once as it lands.
#[test]
fn a_throw_is_called_heard_in_the_air_and_heard_to_land() {
    for (who, what) in [(Parts::ALL, WHAT[0]), (TORSO, WHAT[3])] {
        let mut play = Play::new(who, what);
        play.until(Play::winds_up);
        let lands = play.sim.world().circles[0].lands;
        let (mut calls, mut air, mut down) = (Vec::new(), Vec::new(), Vec::new());
        loop {
            let tick = play.sim.world().tick;
            for s in play.stage.sounds() {
                if s.warns {
                    assert_eq!(s.sfx, Sfx::Boing, "{:?}", play.piece(play.load).mind);
                    let left = (lands - tick) as f32 * DT;
                    assert!((s.due - left).abs() < 1e-3, "{} instead of {left}", s.due);
                    calls.push(tick);
                }
                if s.sfx == Sfx::Dodge {
                    air.push(tick);
                }
                if s.sfx == Sfx::Land && s.pitch < 0.9 {
                    down.push(tick);
                }
            }
            if tick > lands + 30 {
                break;
            }
            play.step();
        }
        let begins = calls[0];
        println!(
            "{who:?}: called {:?} ticks before it is down, in the air {air:?}, down {down:?} of {lands}",
            calls.iter().map(|t| lands - t).collect::<Vec<_>>()
        );
        assert_eq!(calls.len(), 2);
        assert!((lands - begins) as f32 * DT > tune::THROW.wind + tune::THROW_AIR - 0.05);
        assert_eq!((air.len(), down.len()), (1, 1), "{air:?} {down:?}");
        assert!(air[0] + air_ticks() <= lands + 1 && down[0] == lands);
    }
}

/// It is a warning of a blow like a Sprinter's squeak, so on a phone's speaker each of its calls is as loud as that. The same distance is the same for both.
#[test]
fn its_call_is_as_loud_as_a_squeak() {
    for place in [Place::Fair, Place::Bath] {
        let squeak = super::ramming::loud(place, Sfx::Squeak, 0.8, 1.2);
        let calls = crate::cues::WINDS.map(|(_, gain, pitch)| super::ramming::loud(place, Sfx::Boing, gain, pitch));
        println!("{place:?}: squeak {squeak:.1} dB, calls {calls:.1?}");
        assert!(calls.iter().all(|c| *c >= squeak), "{place:?}: too soft beside {squeak:.1}: {calls:.1?}");
    }
}

/// Over again while something is in the air: neither that, nor its circle, nor a sound of it is left.
#[test]
fn nothing_is_left_of_it_in_the_next_game() {
    for phase in 0..3 {
        let mut play = Play::new(Parts::ALL, WHAT[0]);
        play.until(|p| match phase {
            0 => p.piece(p.load).y > 0.5,
            1 => p.winds_up(),
            _ => p.flies(),
        });
        for _ in 0..8 {
            play.step();
        }
        let next = Sim::new(RunConfig { scenario: Scenario::Quiet, ..RunConfig::default() });
        let mut fresh = Stage::new(library());
        for n in 0..90 {
            let view = view_of(next.world());
            play.stage.frame(&view, &[], DT, &StageOptions::default());
            fresh.frame(&view, &[], DT, &StageOptions::default());
            assert_eq!(play.stage.scene().instances.len(), fresh.scene().instances.len(), "picture {n}");
            assert!(play.rings().is_empty() && play.stage.sounds().iter().all(|s| !s.warns && s.sfx != Sfx::Dodge), "picture {n}");
        }
    }
}

/// What is drawn and heard of everybody but the Lobber, as one number: a night with Rammers, a run, the stress scene and the Try-out.
#[test]
#[ignore = "for comparing two states of the tree by hand"]
fn everybody_else_as_a_number() {
    use std::hash::{DefaultHasher, Hash, Hasher};
    for (scenario, players, seed) in
        [(Scenario::Night, 2, 3), (Scenario::Run, 1, 7), (Scenario::Stress, 2, 3), (Scenario::Tryout, 1, 5), (Scenario::FirstMinute, 1, 3)]
    {
        for place in [Place::Fair, Place::Bath] {
            let mut sim = Sim::new(RunConfig { players, scenario, seed, place, ..RunConfig::default() });
            sim.keep_lobbers_out();
            let mut stage = Stage::new(library());
            let mut h = DefaultHasher::new();
            let mut kinds = BTreeSet::new();
            for n in 0..5400u32 {
                for s in &mut sim.world_mut().players {
                    s.balance = s.balance.max(2);
                }
                let inputs = [bot(sim.world(), 0, n), if players > 1 { bot(sim.world(), 1, n) } else { PlayerInput::default() }];
                sim.step(&inputs);
                let mut view = view_of(sim.world());
                view.config.scenario = scenario;
                stage.frame(&view, sim.events(), DT, &StageOptions::default());
                kinds.extend(sim.world().pieces.iter().map(|p| p.kind as u8));
                for i in &stage.scene().instances {
                    i.transform.to_cols_array().iter().for_each(|v| v.to_bits().hash(&mut h));
                    (i.mesh.0, i.flash.to_bits(), i.opacity.to_bits()).hash(&mut h);
                }
                for d in &stage.scene().decals {
                    (d.pos.x.to_bits(), d.pos.z.to_bits(), d.size.x.to_bits(), d.color[3].to_bits(), d.fill.to_bits()).hash(&mut h);
                }
                for s in stage.sounds() {
                    (s.sfx as usize, s.gain.to_bits(), s.pitch.to_bits(), s.warns).hash(&mut h);
                }
            }
            println!("{scenario:?} {place:?}: {:016x}, kinds {kinds:?}", h.finish());
        }
    }
}
