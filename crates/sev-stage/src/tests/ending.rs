//! What is announced on the floor and called out ends with the game, and only with it.

use super::ramming::winding;
use super::*;
use sev_sim::Circle;

const TORSO: Parts = Parts::ALL.without(Parts::LEGS);
const ARM: Parts = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
/// The tick in which all of them begin to wind up, longer after the start than a night lasts: so late it is in Endless.
const LATE: u32 = 20_000;

/// A Rammer about to run, one without legs about to slam, a Lobber about to throw and a Shuffler about to swat, `n` ticks into their wind-ups, which all
/// last longer than that: a line, two circles and a fan.
fn all_at_once(n: u32, from: u32) -> View {
    let mut view = winding(Parts::ALL, n as f32 * DT);
    let w = &mut view.world;
    let (tick, first) = (from + n, w.pieces[0].clone());
    w.ways.iter_mut().for_each(|w| w.from = from + 84);
    let mut put = |more: u32, kind, parts, at: Vec2, mind| {
        let id = first.id + more;
        let aim = heading_to(at, vec2(0.0, 7.0));
        w.pieces.push(Piece {
            id,
            origin: id,
            kind,
            legs: kind,
            parts,
            shape: cut::shape_of(parts),
            pos: at,
            timer: at.x,
            timer2: at.y,
            aim,
            yaw: aim,
            mind,
            ..first.clone()
        });
        id
    };
    let winds = |attack, total| Mind::WindUp { attack, t: n as f32 * DT, total };
    let slams = put(1, ZombieKind::Rammer, TORSO, vec2(1.6, 7.0), winds(AttackKind::Slam, 1.4));
    let throws = put(2, ZombieKind::Lobber, Parts::ALL, vec2(4.0, 3.0), winds(AttackKind::Throw, 1.4));
    let arm = put(3, ZombieKind::Shuffler, ARM, vec2(4.0, 3.5), Mind::Held { by: throws });
    put(4, ZombieKind::Shuffler, Parts::ALL, vec2(-1.2, 7.0), winds(AttackKind::Swat, 1.4));
    w.circles = vec![
        Circle { piece: slams, at: vec2(1.6, 7.0), radius: tune::SLAM_RADIUS, lands: from + 84 },
        Circle { piece: arm, at: vec2(0.0, 7.0), radius: tune::THROW_RADIUS, lands: from + 84 + 42 },
    ];
    w.tick = tick;
    w.score.ticks = tick;
    view
}

fn heading_to(from: Vec2, to: Vec2) -> f32 {
    (to.x - from.x).atan2(to.y - from.y)
}

/// The events of the tick in which they begin.
fn they_begin(view: &View) -> Vec<Event> {
    let begins = |p: &Piece| match p.mind {
        Mind::WindUp { attack, .. } => Some(Event::WindUp { piece: p.id, attack }),
        _ => None,
    };
    view.world.pieces.iter().filter_map(begins).collect()
}

/// Whose marks are on the floor.
fn marked(stage: &Stage) -> BTreeSet<PieceId> {
    stage.signs().filter(|s| !s.1.is_empty()).map(|s| s.0).collect()
}

fn warned(stage: &Stage) -> Vec<Sfx> {
    stage.sounds().iter().filter(|s| s.warns).map(|s| s.sfx).collect()
}

/// Anything on the floor that says where a blow will be, whoever's it is.
fn is_mark(d: &&Decal) -> bool {
    let is_none = matches!(d.shape, DecalShape::Blob | DecalShape::Ring { .. } | DecalShape::Shock | DecalShape::Arrow);
    !is_none && d.size.x > 0.05
}

/// So many ticks of it from the beginning on: what is marked and called out in each picture.
fn told(stage: &mut Stage, from: u32, ticks: u32) -> Vec<(BTreeSet<PieceId>, Vec<Sfx>)> {
    let one = |n: u32| {
        let view = all_at_once(n, from);
        let events = if n == 0 { they_begin(&view) } else { Vec::new() };
        stage.frame(&view, &events, DT, &StageOptions::default());
        (marked(stage), warned(stage))
    };
    (0..ticks).map(one).collect()
}

/// Line, circles and fan are there in the last picture before the end, and in none after it, nor is anybody warned of what does not come any more: after the
/// bell and after a game that is lost, on the phone of the host and on one that joined, which may hear of the last wind-ups when it is all over. In a game
/// that begins right after that everything is told as in the first.
#[test]
fn nothing_is_announced_after_the_end() {
    let fell = End::Fell(FinalBlow { player: 0, kind: ZombieKind::Boxer, shape: Shape::Whole, attack: AttackKind::Jab });
    let whole = told(&mut Stage::new(library()), 500, 80);
    // The second call of a slam comes 0.55 s after its first: it is still to come when the game ends here.
    let last = 25;
    for (over, guest) in [(End::Bell, false), (End::Bell, true), (fell, false), (fell, true)] {
        let who = format!("{over:?}, joined: {guest}");
        let mut stage = Stage::new(library());
        let before = told(&mut stage, LATE, last);
        let marks = before.last().expect("some").0.len();
        assert_eq!(marks, 4, "{who}: a line, two circles and a fan");
        assert!(stage.scene().decals.iter().filter(is_mark).count() >= 4, "{who}");
        let mut view = all_at_once(last, LATE);
        view.world.over = Some(over);
        for n in 0..150 {
            let mut events = if n == 0 { vec![Event::RunOver] } else { Vec::new() };
            if n == if guest { 3 } else { 0 } {
                events.extend(they_begin(&view));
            }
            if n == 1 {
                view.phase = Phase::Results;
            }
            stage.frame(&view, &events, DT, &StageOptions::default());
            assert!(marked(&stage).is_empty(), "{who}, picture {n}: {:?}", marked(&stage));
            assert_eq!(stage.scene().decals.iter().filter(is_mark).count(), 0, "{who}, picture {n}: marks on the floor");
            assert_eq!(warned(&stage), [], "{who}, picture {n}");
        }
        assert_eq!(told(&mut stage, 500, 80), whole, "{who}: the next game");
    }
}

/// Endless goes on after five minutes, and so does what is announced in it; and neither a new act nor a pause takes any of it away.
#[test]
fn as_long_as_the_game_goes_on_everything_is_announced() {
    let mut stage = Stage::new(library());
    let early = told(&mut stage, 500, 80);
    assert_eq!(early.iter().map(|t| t.1.len()).sum::<usize>(), 9, "{early:?}");
    assert_eq!(told(&mut Stage::new(library()), LATE, 80), early, "after more than five minutes");
    let mut stage = Stage::new(library());
    told(&mut stage, LATE, 25);
    let view = all_at_once(25, LATE);
    stage.frame(&view, &[Event::Act { act: 2 }], DT, &StageOptions::default());
    assert_eq!(marked(&stage).len(), 4, "a new act");
    let paused = View { phase: Phase::Paused { by: 0 }, ..view };
    for _ in 0..30 {
        stage.frame(&paused, &[], DT, &StageOptions::default());
        assert_eq!(marked(&stage).len(), 4, "a pause");
    }
}
