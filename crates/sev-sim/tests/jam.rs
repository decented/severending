//! A full place: a sword always cuts, who may come and get up, and loose parts that back off to mend. In nights and in endless, at the fair and in the
//! Bathhouse, for one samurai and for several.

mod common;
use common::*;
use glam::{vec2, Vec2};
use sev_sim::tune::*;
use sev_sim::*;

const PLACES: [Place; 2] = [Place::Fair, Place::Bath];
const SCENARIOS: [Scenario; 2] = [Scenario::Night, Scenario::Run];

/// Where the samurai stand.
fn middle(place: Place) -> Vec2 {
    if place == Place::Bath {
        vec2(-4.0, 12.0)
    } else {
        vec2(0.0, 2.0)
    }
}

/// This far into the second minute, with so many pieces: Boxers' halves standing quite still somewhere out of the way, body and legs side by side.
fn full(place: Place, scenario: Scenario, players: u8, pieces: usize) -> Sim {
    let mut s = sim_in(place, players, scenario, 60 + players as u64);
    let w = s.world_mut();
    (w.tick, w.score.ticks) = (100 * TICK_HZ, 100 * TICK_HZ);
    stand(&mut s);
    let arena = Arena::of(place);
    let mut rng = sev_sim::rng::Rng::new(7);
    while s.world().pieces.len() < pieces {
        let mut origin = None;
        let spot = loop {
            let p = vec2(rng.range(-20.0, 20.0), rng.range(-15.0, 15.0));
            if geom::is_free(arena, p, 0.5) && p.distance(middle(place)) > 6.0 {
                break p;
            }
        };
        for parts in [Parts::ALL.without(Parts::LEGS), Parts::LEGS].into_iter().take(pieces - s.world().pieces.len()) {
            let id = s.spawn_zombie(ZombieKind::Boxer, spot, 0.0);
            let p = s.world_mut().pieces.last_mut().unwrap();
            (p.parts, p.shape, p.origin) = (parts, cut::shape_of(parts), *origin.get_or_insert(id));
            let last = s.world().pieces.len() - 1;
            freeze(&mut s, last);
        }
    }
    s
}

/// Unharmed and side by side, the first of them looking at whoever comes from the south.
fn stand(s: &mut Sim) {
    let at = middle(s.world().place);
    for (k, p) in s.world_mut().players.iter_mut().enumerate() {
        (p.pos, p.vel, p.yaw, p.balance, p.shield) = (at + vec2(k as f32 * 0.8, 0.0), Vec2::ZERO, 0.0, 3, 1.0);
    }
}

/// The first samurai strikes at a piece that has just come up to them. What the blow did, and how many pieces there are then, whoever has
/// come in meanwhile left out.
fn strike(s: &mut Sim, action: Action, parts: Parts) -> (Vec<Event>, usize) {
    let at = middle(s.world().place);
    s.spawn_zombie(ZombieKind::Shuffler, at + vec2(0.0, 1.6), std::f32::consts::PI);
    let p = s.world_mut().pieces.last_mut().unwrap();
    (p.parts, p.shape) = (parts, cut::shape_of(parts));
    let last = s.world().pieces.len() - 1;
    strike_at(s, action, last)
}

/// The same with one who is there already.
fn strike_at(s: &mut Sim, action: Action, i: usize) -> (Vec<Event>, usize) {
    let at = middle(s.world().place);
    let p = &mut s.world_mut().pieces[i];
    (p.pos, p.yaw) = (at + vec2(0.0, 1.6), std::f32::consts::PI);
    let (id, mut came) = (p.id, 0);
    freeze(s, i);
    let num = s.world().players[0].last_action_num + 1;
    let mut told = Vec::new();
    for tick in 0..50 {
        stand(s);
        s.step(&[PlayerInput { mv: Vec2::ZERO, action: (tick == 0).then_some(action), action_num: num }]);
        told.extend(s.events().iter().filter(|e| match e {
            Event::Cut { kept, .. } => *kept == id,
            Event::Bat { piece, .. } => *piece == id,
            _ => false,
        }));
        came += s.events().iter().filter(|e| matches!(e, Event::Arrive { .. })).count();
    }
    (told, s.world().pieces.len() - came)
}

/// However many pieces there are, a blow takes apart just what it would in an empty place: a whole one, a torso with an arm, a pair of legs.
#[test]
fn a_blade_cuts_however_many_there_are() {
    let blows = [
        (Action::Slash(Swing::Left), Seam::Waist),
        (Action::Slash(Swing::UpRight), Seam::Shoulder(Side::Right)),
        (Action::Slash(Swing::DownLeft), Seam::Shoulder(Side::Right)),
        (Action::Spin { clockwise: true }, Seam::Waist),
    ];
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in 1..=4u8 {
            for pieces in [40, 95, 96, 112, 113, 178] {
                for (action, at) in blows {
                    let who = format!("{place:?} {scenario:?} with {players}, {pieces} pieces, {action:?}");
                    let (told, len) = strike(&mut full(place, scenario, players, pieces), action, Parts::ALL);
                    let [Event::Cut { seam, .. }] = told[..] else { panic!("{who}: {told:?}") };
                    assert!(seam == at || matches!((seam, at), (Seam::Shoulder(_), Seam::Shoulder(_))), "{who}: {seam:?}");
                    assert_eq!(len, pieces + 2, "{who}");
                    let (told, len) = strike(&mut full(place, scenario, players, pieces), action, Parts::HEAD_TORSO.with(Parts::ARM_L));
                    assert!(matches!(told[..], [Event::Cut { seam: Seam::Shoulder(Side::Left), .. }]), "{who}: {told:?}");
                    assert_eq!(len, pieces + 2, "{who}");
                }
            }
        }
    }
}

/// No cut is ever left out for want of room. In a place filled to its 180 pieces every stroke does to everything just what it does in an empty one, and an
/// arm or a hand that has lain there longer makes room.
#[test]
fn at_the_ceiling_a_blade_cuts_as_in_an_empty_place() {
    let hand = Parts::PALM_L.with(Parts::FINGERS_L);
    let arm = Parts::ARM_L.with(hand);
    let what = [
        Parts::ALL,
        Parts::ALL.without(arm),
        Parts::ALL.without(Parts::LEGS),
        Parts::HEAD_TORSO.with(arm),
        Parts::HEAD_TORSO.with(Parts::LEGS),
        Parts::LEGS,
        arm,
        Parts::HEAD_TORSO,
        Parts::LEG_L,
        Parts::ARM_L,
        hand,
    ];
    use Swing::*;
    let mut strokes: Vec<Action> = [Left, Right, UpLeft, UpRight, DownLeft, DownRight].map(Action::Slash).to_vec();
    strokes.extend([true, false].map(|clockwise| Action::Spin { clockwise }));
    let mut cuts = 0;
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in [1, 4u8] {
            for (&action, parts) in strokes.iter().flat_map(|a| what.map(|w| (a, w))) {
                let who = format!("{place:?} {scenario:?} with {players}, {action:?} at {parts:?}");
                let outcome = |told: &[Event]| match told {
                    [Event::Cut { seam, .. }] => Some(*seam),
                    [Event::Bat { .. }] => None,
                    other => panic!("{who}: {other:?}"),
                };
                let (told, _) = strike(&mut full(place, scenario, players, 0), action, parts);
                let empty = outcome(&told);
                // 179 there, twelve of them arms, and the one that is struck.
                let mut s = full(place, scenario, players, 179);
                for p in s.world_mut().pieces.iter_mut().filter(|p| p.shape == Shape::Legs).take(12) {
                    (p.parts, p.shape) = (arm, Shape::Arm);
                }
                let (told, len) = strike(&mut s, action, parts);
                assert_eq!(outcome(&told), empty, "{who}: not as in an empty place");
                assert!(len <= 180, "{who}: {len} pieces");
                cuts += empty.is_some() as usize;
            }
        }
    }
    assert!(cuts > 250, "{cuts}");
}

/// Its pieces stay a load that phones can be measured with.
#[test]
fn the_stress_scene_stays_within_its_limit() {
    let mut s = sim(2, Scenario::Stress, 3);
    let mut most = 0;
    for t in 0..60 * TICK_HZ {
        s.world_mut().players.iter_mut().for_each(|p| p.balance = 3);
        let spin = PlayerInput { action: Some(Action::Spin { clockwise: true }), action_num: t / 70 + 1, ..Default::default() };
        s.step(&[spin, spin]);
        most = most.max(s.world().pieces.len());
    }
    // 28 heads, all their legs apart, and 60 small parts of which half are those legs.
    assert!((90..=140).contains(&most), "{most}");
}

/// As many zombies as this at rest, each in two halves far from everybody.
fn halves(place: Place, scenario: Scenario, players: u8, zombies: usize) -> Sim {
    full(place, scenario, players, 2 * zombies)
}

/// Who may come is counted by heads: no newcomer more than there may be, and none kept out before that, however many pieces lie about. In a night
/// four places are kept for each row that has its moment, except with nobody standing: after 100 s that is the third act's and the last one.
#[test]
fn newcomers_are_counted_by_heads() {
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in 1..=4u8 {
            let most = MOST[players as usize - 1].1;
            for (short, stands) in [(6, true), (6, false), (1, true), (0, false)] {
                let who = format!("{place:?} {scenario:?} with {players}, {short} short, somebody stands: {stands}");
                let first = most - short - if scenario == Scenario::Night && short > 0 { 8 } else { 0 };
                let mut s = halves(place, scenario, players, first - stands as usize);
                if stands {
                    s.spawn_zombie(ZombieKind::Boxer, Arena::of(place).spawns[0].pos, 0.0);
                    let last = s.world().pieces.len() - 1;
                    freeze(&mut s, last);
                }
                let (mut came, mut full_at) = (0, most);
                let mut known: std::collections::BTreeSet<_> = s.world().pieces.iter().map(|p| p.id).collect();
                // Its clock was put forward in one go: for a tick it would be as if nobody had stood in all that time, and no places would be kept. So that
                // tick goes by before the first Rammer and the first Lobber are due. From the next one on both are, at once.
                s.world_mut().tick = 10 * TICK_HZ;
                for t in 0..80 * TICK_HZ {
                    if t == 1 {
                        s.world_mut().tick = 100 * TICK_HZ;
                    }
                    stand(&mut s);
                    s.step(&[]);
                    // Whoever had fallen behind and comes in again is nobody new.
                    came += s.events().iter().filter(|e| matches!(e, Event::Arrive { piece, .. } if known.insert(*piece))).count();
                    // Whoever has come in stands.
                    let kept = scenario == Scenario::Night && up(&s) > 0 && s.world().score.ticks < 190 * TICK_HZ;
                    full_at = if kept { most - 8 } else { most };
                    assert!(heads(&s) <= full_at.max(first), "{who}: {} heads", heads(&s));
                    // They stand about where they came in, or are no longer on their feet.
                    for i in 0..s.world().pieces.len() {
                        if s.world().pieces[i].mind == Mind::Roam {
                            freeze(&mut s, i);
                        }
                    }
                }
                assert_eq!(came, full_at.saturating_sub(first), "{who}");
            }
        }
    }
}

/// All in pieces, none of them out of reach, and the last on its feet has just been cut in two: the next one comes in after 4.5 s of a night, and
/// after 8 s in endless, as long as there is a place for one more head.
#[test]
fn with_nobody_left_standing_the_next_one_comes() {
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in 1..=4u8 {
            let who = format!("{place:?} {scenario:?} with {players}");
            let bare = if scenario == Scenario::Night { 4.5 } else { 8.0 };
            let mut s = ringed(place, scenario, players, 2 * (MOST[players as usize - 1].1 - 3), 1.5, 4.5);
            for n in 0..3 {
                let came = (1..=9 * TICK_HZ).find_map(|waited| {
                    stand(&mut s);
                    s.step(&[]);
                    let id = s.events().iter().find_map(|e| if let Event::Arrive { piece, .. } = e { Some(*piece) } else { None })?;
                    Some((id, waited as f32 * DT))
                });
                let Some((id, waited)) = came else { panic!("{who}: nobody for 9 s") };
                // It stands for a tick, then it is in two, and both halves are with the others.
                stand(&mut s);
                s.step(&[]);
                let at = middle(place) + vec2(0.0, 2.0);
                let kind = s.world().pieces.iter().find(|p| p.id == id).unwrap().kind;
                s.spawn_zombie(kind, at, 0.0);
                for p in s.world_mut().pieces.iter_mut().filter(|p| p.id >= id) {
                    p.parts = if p.id == id { Parts::ALL.without(Parts::LEGS) } else { Parts::LEGS };
                    (p.shape, p.origin, p.pos, p.mind) = (cut::shape_of(p.parts), id, at, Mind::Roam);
                }
                // The first was overdue.
                assert!(n == 0 || waited <= bare + 0.1, "{who}: after {waited} s");
            }
        }
    }
}

/// Halves in a ring round the samurai, body and legs of one zombie side by side, on their feet and ready to fight.
fn ringed(place: Place, scenario: Scenario, players: u8, pieces: usize, near: f32, far: f32) -> Sim {
    let mut s = full(place, scenario, players, 0);
    let (arena, at) = (Arena::of(place), middle(place));
    let mut rng = sev_sim::rng::Rng::new(11);
    while s.world().pieces.len() < pieces {
        let spot = loop {
            let p = at + geom::dir(rng.range(-3.1, 3.1)) * rng.range(near, far);
            if geom::is_free(arena, p, 0.9) {
                break p;
            }
        };
        let kind = [ZombieKind::Shuffler, ZombieKind::Sprinter, ZombieKind::Boxer][rng.below(3)];
        let mut origin = None;
        for parts in [Parts::ALL.without(Parts::LEGS), Parts::LEGS].into_iter().take(pieces - s.world().pieces.len()) {
            let id = s.spawn_zombie(kind, spot, 0.0);
            let p = s.world_mut().pieces.last_mut().unwrap();
            (p.parts, p.shape, p.origin) = (parts, cut::shape_of(parts), *origin.get_or_insert(id));
        }
    }
    s
}

/// One that stands out of the way: with nobody on their feet halves this far off set off for each other from where they are, and turn no backs.
fn somebody_stands(s: &mut Sim) {
    s.spawn_zombie(ZombieKind::Boxer, Arena::of(s.world().place).spawns[0].pos, 0.0);
    let last = s.world().pieces.len() - 1;
    freeze(s, last);
}

fn nearest(s: &Sim, at: Vec2) -> f32 {
    s.world().players.iter().map(|p| p.pos.distance(at)).fold(f32::MAX, f32::min)
}

/// With room to stand and nobody come or got up for 4 s they turn their backs: no more than eight at a time, only those nobody is near. They never
/// strike meanwhile, nor go any faster than they ever do, and it does lead to somebody whole again.
#[test]
fn after_a_quiet_while_a_few_at_a_time_back_off_to_mend() {
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in 1..=4u8 {
            let who = format!("{place:?} {scenario:?} with {players}");
            let mut s = ringed(place, scenario, players, 2 * MOST[players as usize - 1].1 - 2, 6.0, 8.5);
            somebody_stands(&mut s);
            let (mut turned, mut most, mut whole) = (0, 0, 0);
            let (mut old, mut fresh): (Vec<PieceId>, u32) = (Vec::new(), s.world().tick - 5 * TICK_HZ);
            for _ in 0..60 * TICK_HZ {
                stand(&mut s);
                let was = s.world().pieces.clone();
                s.step(&[]);
                let (now, tick): (Vec<PieceId>, u32) = (s.backing_off().map(|b| b.0).collect(), s.world().tick);
                assert!(now.len() <= 8, "{who}: {} at once", now.len());
                for id in &now {
                    let p = s.world().pieces.iter().find(|p| p.id == *id).unwrap();
                    assert!(matches!(p.mind, Mind::Roam | Mind::Tripped { .. }) && p.shape != Shape::Whole, "{who}: {p:?}");
                    if !old.contains(id) {
                        turned += 1;
                        assert!(tick - fresh > 4 * TICK_HZ, "{who}: another sets off {} ticks after somebody came or got up", tick - fresh);
                        let from = was.iter().find(|p| p.id == *id).unwrap().pos;
                        assert!(nearest(&s, from) > REUNITE_SCARE, "{who}: turned its back {} m off", nearest(&s, from));
                    } else if let Some(o) = was.iter().find(|p| p.id == *id) {
                        // The boxers' side step comes on top, and being shoved by others.
                        assert!(p.vel.length() <= HAND_BURST_SPEED, "{who}: {} m/s", p.vel.length());
                        assert!(!matches!(o.mind, Mind::WindUp { .. } | Mind::Strike { .. }), "{who}");
                    }
                }
                for e in s.events() {
                    match *e {
                        Event::WindUp { piece, .. } => assert!(!now.contains(&piece), "{who}: strikes with its back turned"),
                        Event::Joined { piece } if s.world().pieces.iter().any(|p| p.id == piece && p.shape == Shape::Whole) => {
                            (whole, fresh) = (whole + 1, tick);
                        }
                        Event::Arrive { .. } => fresh = tick,
                        _ => {}
                    }
                }
                most = most.max(now.len());
                old = now;
            }
            println!("{who}: {turned} turned their backs, {most} at once, {whole} got up");
            assert!(turned >= 2 && whole >= 1, "{who}: {turned} turned, {whole} got up");
        }
    }
}

/// With as many on their feet as there may be nobody turns their back, however many are near.
#[test]
fn with_no_room_to_stand_nobody_backs_off() {
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in 1..=4u8 {
            let (wholes, zombies) = MOST[players as usize - 1];
            let mut s = ringed(place, scenario, players, 2 * (zombies - wholes), 6.0, 8.5);
            for _ in 0..wholes {
                s.spawn_zombie(ZombieKind::Boxer, Arena::of(place).spawns[0].pos, 0.0);
                let last = s.world().pieces.len() - 1;
                freeze(&mut s, last);
            }
            for _ in 0..20 * TICK_HZ {
                stand(&mut s);
                s.step(&[]);
                assert_eq!(s.backing_off().count(), 0, "{place:?} {scenario:?} with {players}");
            }
        }
    }
}

/// Whoever is followed turns round and fights: within 5 m of a samurai none has its back turned, and before long it strikes.
#[test]
fn backing_off_ends_where_a_samurai_comes_near() {
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in [1u8, 2] {
            let who = format!("{place:?} {scenario:?} with {players}");
            let mut s = ringed(place, scenario, players, 2 * MOST[players as usize - 1].1 - 2, 6.0, 8.5);
            somebody_stands(&mut s);
            let mut chased = 0;
            for _ in 0..20 {
                let next = (0..10 * TICK_HZ).find_map(|_| {
                    stand(&mut s);
                    s.step(&[]);
                    let first = s.backing_off().next();
                    first
                });
                let Some((id, _)) = next else { break };
                let Some(at) = s.world().pieces.iter().find(|p| p.id == id).map(|p| p.pos) else { break };
                // Everybody goes after that one, and stays.
                for tick in 0..6 * TICK_HZ {
                    let to = s.world().pieces.iter().find(|p| p.id == id).map_or(at, |p| p.pos);
                    for p in &mut s.world_mut().players {
                        (p.pos, p.balance, p.shield) = (to + (p.pos - to).clamp_length(0.9, 1.0), 3, 1.0);
                    }
                    s.step(&[]);
                    assert!(s.backing_off().all(|b| b.0 != id), "{who}: still going after {tick} ticks");
                    let struck = |e: &Event| matches!(*e, Event::WindUp { piece, .. } if piece == id);
                    if s.events().iter().any(struck) {
                        chased += 1;
                        break;
                    }
                }
            }
            println!("{who}: {chased} turned round and struck");
            assert!(chased >= 1, "{who}: {chased}");
        }
    }
}

/// Whoever gets nowhere with its back turned, at the corner of a stall or behind others, does not stand there: it fights on.
#[test]
fn nobody_stands_about_with_its_back_turned() {
    for (place, players, seed) in [(Place::Fair, 3, 1006), (Place::Fair, 4, 1012), (Place::Bath, 4, 1010)] {
        let mut s = sim_in(place, players, Scenario::Run, seed);
        let mut bots: Vec<bot::Bot> = (0..players as usize).map(|k| bot::Bot::new(k, seed * 2 + k as u64, 20)).collect();
        let mut since: std::collections::BTreeMap<PieceId, (Vec2, u32)> = Default::default();
        let (mut longest, mut turned) = (0, 0);
        while s.world().over.is_none() {
            let inputs: Vec<PlayerInput> = bots.iter_mut().map(|b| b.input(s.world())).collect();
            s.step(&inputs);
            let tick = s.world().tick;
            // Out of reach they may wait for each other.
            let going: Vec<PieceId> = s.backing_off().filter(|b| !b.1).map(|b| b.0).collect();
            since.retain(|id, _| going.contains(id));
            for id in going {
                let at = s.world().pieces.iter().find(|p| p.id == id).unwrap().pos;
                let spot = since.entry(id).or_insert_with(|| {
                    turned += 1;
                    (at, tick)
                });
                if spot.0.distance(at) > 0.25 {
                    *spot = (at, tick);
                }
                longest = longest.max(tick - spot.1);
            }
        }
        println!("{place:?} with {players}, seed {seed}: {turned} turned their backs, one stood for {:.1} s", longest as f32 * DT);
        assert!(turned > 0 && longest as f32 * DT <= 4.0, "{place:?} with {players}, seed {seed}: {turned}, {} s", longest as f32 * DT);
    }
}

/// Whoever has got out of reach and finds too many standing to get up does not wait there for ever: after 8 s both of the two go back to the fight,
/// and leave their places to others.
#[test]
fn nobody_waits_for_ever_out_of_reach() {
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in [1u8, 4] {
            let who = format!("{place:?} {scenario:?} with {players}");
            let (wholes, zombies) = MOST[players as usize - 1];
            let mut s = ringed(place, scenario, players, 2 * (zombies - wholes), 6.0, 8.5);
            // Held where they are until it is a jam, 4 s after the last newcomer: by themselves they would be at the samurai by then. Who comes in stays there.
            let halves = s.world().pieces.len();
            (0..halves).for_each(|i| freeze(&mut s, i));
            let mut last = s.world().tick;
            for _ in 0..40 * TICK_HZ {
                stand(&mut s);
                if s.world().tick == last + 4 * TICK_HZ + 1 {
                    s.world_mut().pieces[..halves].iter_mut().for_each(|p| p.mind = Mind::Roam);
                }
                s.step(&[]);
                if s.backing_off().next().is_some() {
                    break;
                }
                if s.events().iter().any(|e| matches!(e, Event::Arrive { .. })) {
                    last = s.world().tick;
                    (0..s.world().pieces.len()).for_each(|i| freeze(&mut s, i));
                }
            }
            assert!(s.backing_off().next().is_some(), "{who}: nobody turned their back");
            // They have set off. Now so many stand that nobody else may get up.
            while up(&s) < wholes {
                s.spawn_zombie(ZombieKind::Boxer, Arena::of(place).spawns[0].pos, 0.0);
                let last = s.world().pieces.len() - 1;
                freeze(&mut s, last);
            }
            let mut since: std::collections::BTreeMap<PieceId, u32> = Default::default();
            let mut gave_up: std::collections::BTreeMap<PieceId, (u32, Vec2)> = Default::default();
            let (mut longest, mut fought) = (0, 0);
            for tick in 0..40 * TICK_HZ {
                stand(&mut s);
                s.step(&[]);
                let now: Vec<(PieceId, bool)> = s.backing_off().collect();
                for (&id, &t) in &since {
                    let p = s.world().pieces.iter().find(|p| p.id == id).unwrap();
                    if !now.iter().any(|b| b.0 == id) && tick - t >= 7 * TICK_HZ {
                        gave_up.insert(id, (tick, p.pos));
                    }
                }
                // It is on its way to a samurai soon after, and has not turned round again at once.
                for (id, (t, from)) in gave_up.clone() {
                    let p = s.world().pieces.iter().find(|p| p.id == id).unwrap();
                    if tick - t == 5 * TICK_HZ {
                        assert!(p.pos.distance(from) > 0.5, "{who}: still there 5 s later, {p:?}");
                        gave_up.remove(&id);
                        fought += 1;
                    } else {
                        assert!(!now.iter().any(|b| b.0 == id), "{who}: turned its back again after {} ticks", tick - t);
                    }
                }
                since.retain(|id, _| now.contains(&(*id, true)));
                for (id, _) in now.iter().filter(|b| b.1) {
                    longest = longest.max(tick - *since.entry(*id).or_insert(tick));
                }
            }
            println!("{who}: out of reach for {:.2} s at most, {fought} fought on", longest as f32 * DT);
            assert!(
                longest as f32 * DT <= 8.1 && s.backing_off().count() == 0 && fought >= 2,
                "{who}: {} s, {fought}",
                longest as f32 * DT
            );
        }
    }
}

/// Samurai on one spot who do nothing but strike, for five minutes: the worst there is for a crowd that wants to be left alone. How many
/// were cut in two, and how long nobody new was on their feet, or nobody at all.
fn strike_from_one_spot(place: Place, scenario: Scenario, players: u8) -> (usize, Waits) {
    let who = format!("{place:?} {scenario:?} with {players}");
    let mut s = sim_in(place, players, scenario, 77);
    let at = middle(place);
    let (mut most, mut full, mut cuts) = (0, 0u32, 0);
    let (mut waiting, mut longest) = (Waiting::default(), Waits::default());
    while s.world().over.is_none() && s.world().tick < 300 * TICK_HZ {
        for (k, p) in s.world_mut().players.iter_mut().enumerate() {
            (p.pos, p.vel, p.balance) = (at + vec2(k as f32 * 0.1, 0.0), Vec2::ZERO, 3);
        }
        let was = s.world().pieces.clone();
        let t = s.world().tick;
        let blow = |k: u32| {
            let swing = [Swing::Left, Swing::UpRight, Swing::Right, Swing::DownLeft][((t / 25 + k) % 4) as usize];
            let action =
                if (t / 25 + k).is_multiple_of(5) { Action::Spin { clockwise: k.is_multiple_of(2) } } else { Action::Slash(swing) };
            PlayerInput { mv: geom::dir((t / 25 + k) as f32 * 1.7) * 0.01, action: Some(action), action_num: t / 25 + 1 }
        };
        s.step(&[blow(0), blow(1), blow(2), blow(3)][..players as usize]);
        check_world(&s);
        let mut in_two = Vec::new();
        for e in s.events() {
            match *e {
                Event::Cut { kept, seam: Seam::Waist, .. } => in_two.push(kept),
                Event::Bat { piece, .. } if !in_two.contains(&piece) => {
                    let whole = was.iter().any(|p| p.id == piece && p.shape == Shape::Whole);
                    assert!(!whole, "{who} tick {t}: batted away whole with {} pieces", was.len());
                }
                _ => {}
            }
        }
        cuts += in_two.len();
        let waits = waiting.see(&s);
        if scenario == Scenario::Run || t > ACTS[1] as u32 * TICK_HZ {
            longest.most(waits);
        }
        most = most.max(s.world().pieces.len());
        full += (heads(&s) >= MOST[players as usize - 1].1) as u32;
    }
    let secs = |t: u32| t as f32 * DT;
    println!(
        "{who}: {cuts} cut in two, most {most} pieces, {:.1} s with all there may be, nobody new for {:.2} s ({:.2} with nothing to get up), nobody up for {:.2} s ({:.2})",
        secs(full),
        longest.new,
        longest.new_held,
        longest.bare,
        longest.bare_held
    );
    (cuts, longest)
}

/// Where, what and with how many, the cuts, and how long nobody came.
type Played = (Place, Scenario, u8, usize, Waits);

/// In both places, nights and endless, with one to four: played once for both tests.
fn from_one_spot() -> &'static [Played] {
    static PLAYED: std::sync::OnceLock<Vec<Played>> = std::sync::OnceLock::new();
    PLAYED.get_or_init(|| {
        let mut all = Vec::new();
        for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
            all.extend((1..=4u8).map(|players| (place, scenario, players)));
        }
        side_by_side(&all, |(place, scenario, players)| {
            let (cuts, waits) = strike_from_one_spot(place, scenario, players);
            (place, scenario, players, cuts, waits)
        })
    })
}

/// It always finds something to cut, and whoever is whole is cut in two.
#[test]
fn striking_from_one_spot_for_five_minutes() {
    for &(place, scenario, players, cuts, _) in from_one_spot() {
        assert!(cuts > 20, "{place:?} {scenario:?} with {players}: {cuts} cuts");
    }
}

/// Mark 8, where it is hardest to keep: 20 s at the most with nobody new on their feet while there is room for one more. While every head is in and all that
/// could mend lies within 5 m of them the rules let nobody get up: that time does not count, and is told.
#[test]
fn striking_from_one_spot_keeps_nobody_out_for_twenty_seconds() {
    let late: Vec<_> = from_one_spot().iter().filter(|r| r.4.new > 20.0).collect();
    assert!(late.is_empty(), "{late:#?}");
}

/// Nor, in a night, is there nobody at all on their feet for more than 5 s.
#[test]
fn striking_from_one_spot_leaves_no_night_bare() {
    let bare: Vec<_> = from_one_spot().iter().filter(|r| r.1 == Scenario::Night && r.4.bare > 5.0).collect();
    assert!(bare.is_empty(), "{bare:#?}");
}

/// With everybody within 5 m of the samurai and somebody standing the next one comes no later than the longest wait there may be, for as long as there is a
/// place for one more head.
#[test]
fn with_everybody_near_the_next_one_comes_in_time() {
    for (place, scenario) in PLACES.into_iter().flat_map(|p| SCENARIOS.map(|s| (p, s))) {
        for players in 1..=4u8 {
            let who = format!("{place:?} {scenario:?} with {players}");
            let kept = if scenario == Scenario::Night { 8 } else { 0 };
            let short = 3;
            let mut s = ringed(place, scenario, players, 2 * (MOST[players as usize - 1].1 - kept - short - 1), 1.5, 4.5);
            s.spawn_zombie(ZombieKind::Boxer, Arena::of(place).spawns[0].pos, 0.0);
            let last = s.world().pieces.len() - 1;
            freeze(&mut s, last);
            let quiet = NIGHT_QUIET * if players == 1 { ALONE_GAP } else { 1.0 };
            let (mut came, mut since) = (0, s.world().tick);
            while came < short {
                stand(&mut s);
                s.step(&[]);
                let now = s.world().tick;
                let new = s.events().iter().filter(|e| matches!(e, Event::Arrive { .. })).count();
                if new > 0 {
                    (came, since) = (came + new, now);
                    // Whoever has come in stays there.
                    let last = s.world().pieces.len() - 1;
                    freeze(&mut s, last);
                }
                let waited = (now - since) as f32 * DT;
                assert!(waited <= quiet + 0.05, "{who}: nobody for {waited} s after {came}");
            }
        }
    }
}
