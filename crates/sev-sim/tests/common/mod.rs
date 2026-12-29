#![allow(dead_code)]

pub mod touch;

use glam::{vec2, Vec2};
use sev_sim::cut::shape_of;
use sev_sim::rng::Rng;
use sev_sim::*;

pub fn sim(players: u8, scenario: Scenario, seed: u64) -> Sim {
    Sim::new(RunConfig { seed, players, scenario, ..RunConfig::default() })
}

pub fn act(action: Action, num: u32) -> PlayerInput {
    PlayerInput { mv: Vec2::ZERO, action: Some(action), action_num: num }
}

pub fn run(sim: &mut Sim, ticks: u32) -> Vec<Event> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        sim.step(&[]);
        all.extend_from_slice(sim.events());
    }
    all
}

/// Holds a piece still, open to the blade.
pub fn freeze(sim: &mut Sim, i: usize) {
    let p = &mut sim.world_mut().pieces[i];
    p.mind = Mind::Recover { t: 0.0, total: 1e9 };
    p.vel = Vec2::ZERO;
    p.y = 0.0;
    p.vy = 0.0;
}

/// A quiet fair with one frozen zombie at the origin facing south and one samurai two metres south of it facing north.
pub fn duel(kind: ZombieKind) -> Sim {
    let mut s = sim(1, Scenario::Quiet, 7);
    let w = s.world_mut();
    w.players[0].pos = vec2(0.0, 2.0);
    let p = &mut w.pieces[0];
    p.kind = kind;
    p.pos = Vec2::ZERO;
    p.yaw = 0.0;
    freeze(&mut s, 0);
    s
}

/// Swings once and runs the swing out, returning its events.
pub fn slash(s: &mut Sim, action: Action) -> Vec<Event> {
    let num = s.world().players[0].last_action_num + 1;
    s.step(&[act(action, num)]);
    let mut all = s.events().to_vec();
    all.extend(run(s, 75));
    all
}

/// Puts every piece back where the next swing can reach it.
pub fn gather(s: &mut Sim) {
    for i in 0..s.world().pieces.len() {
        freeze(s, i);
        s.world_mut().pieces[i].pos = vec2(0.0, 0.0);
    }
}

pub fn random_input(rng: &mut Rng, prev: &mut PlayerInput) -> PlayerInput {
    if rng.below(30) == 0 {
        let a = rng.range(-3.2, 3.2);
        prev.mv = vec2(a.sin(), a.cos()) * if rng.below(5) == 0 { 0.0 } else { 1.0 };
    }
    prev.action = None;
    if rng.below(12) == 0 {
        const SWINGS: [Swing; 6] = [Swing::Left, Swing::Right, Swing::UpLeft, Swing::UpRight, Swing::DownLeft, Swing::DownRight];
        prev.action = Some(match rng.below(11) {
            n @ 0..=5 => Action::Slash(SWINGS[n]),
            6 => Action::Spin { clockwise: true },
            7 => Action::Spin { clockwise: false },
            8 => Action::Jump,
            9 => Action::Roll,
            _ => Action::Ping,
        });
        prev.action_num += 1;
    }
    *prev
}

/// A run of its own place.
pub fn sim_in(place: Place, players: u8, scenario: Scenario, seed: u64) -> Sim {
    Sim::new(RunConfig { seed, players, scenario, place, ..RunConfig::default() })
}

/// Per zombie its parts, with what has crumbled of it, are there once each; everything is finite, inside its place and within the limits.
pub fn check_world(s: &Sim) {
    let w = s.world();
    let arena = Arena::of(w.place);
    let mut seen: Vec<(PieceId, u16)> = Vec::with_capacity(64);
    for p in &w.pieces {
        let parts = p.parts.singly().0;
        match seen.iter_mut().find(|e| e.0 == p.origin) {
            Some(e) => {
                assert_eq!(e.1 & parts, 0, "overlapping masks at tick {}", w.tick);
                e.1 |= parts;
            }
            None => seen.push((p.origin, parts)),
        }
        assert!(p.parts.0 != 0);
        assert_eq!(p.shape, sev_sim::cut::shape_of(p.parts));
        assert!(!matches!(p.shape, Shape::Palm | Shape::Fingers), "a hand has come apart at tick {}", w.tick);
        assert!(p.pos.is_finite() && p.vel.is_finite() && p.y.is_finite() && p.yaw.is_finite(), "NaN at tick {}", w.tick);
        let r = sev_sim::cut::radius_of(p.shape);
        // Loose pieces may be over the water or in it, but not what is carried: nobody carries anything through the pool or a wall.
        let afloat = p.shape != Shape::Whole
            && (p.y > 0.0 || matches!(p.mind, Mind::Tumble { .. } | Mind::Away { .. }))
            && arena.pools.iter().any(|o| p.pos.distance(p.pos.clamp(o.min, o.max)) < r);
        // What a Lobber has thrown is above all of that.
        assert!(
            matches!(p.mind, Mind::Thrown { .. })
                || afloat && !matches!(p.mind, Mind::Held { .. })
                || sev_sim::geom::is_free(arena, p.pos, r - 0.02),
            "{:?} at {} tick {}",
            p.shape,
            p.pos,
            w.tick
        );
    }
    for (origin, mask) in seen {
        let gone = s.crumbled(origin).0;
        assert_eq!(gone & mask, 0, "origin {origin} has what has crumbled of it at tick {}", w.tick);
        assert_eq!(gone | mask, Parts::ALL.singly().0, "origin {origin} lost parts at tick {}", w.tick);
    }
    for p in &w.players {
        assert!(p.pos.is_finite() && p.y.is_finite() && p.yaw.is_finite());
        assert!(sev_sim::geom::is_free(arena, p.pos, 0.33), "samurai at {} tick {}", p.pos, w.tick);
    }
    assert!(w.pieces.len() <= 180, "{} pieces at tick {}", w.pieces.len(), w.tick);
    // The stress scene starts with as many as it likes.
    if s.config().scenario != Scenario::Stress {
        let most = MOST[w.players.len() - 1];
        assert!(up(s) <= most.0, "{} on their feet at tick {}", up(s), w.tick);
        assert!(heads(s) <= most.1, "{} zombies at tick {}", heads(s), w.tick);
    }
    let huggers = w.pieces.iter().filter(|p| p.kind == ZombieKind::Hugger && p.shape == Shape::Whole).count();
    assert!(huggers <= sev_sim::tune::HUGGERS, "{huggers} huggers at tick {}", w.tick);
}

/// On their feet.
pub fn up(s: &Sim) -> usize {
    s.world().pieces.iter().filter(|p| p.shape == Shape::Whole).count()
}

/// Zombies in the place, standing or in pieces.
pub fn heads(s: &Sim) -> usize {
    s.world().pieces.iter().filter(|p| p.parts.has(Parts::HEAD_TORSO)).count()
}

/// How many may be on their feet, and how many zombies in the place, by the number of samurai.
pub const MOST: [(usize, usize); 4] = [(12, 24), (16, 28), (20, 32), (20, 32)];

/// Whether a samurai is here and on their feet.
pub fn standing(s: &Samurai) -> bool {
    s.connected && !matches!(s.stance, Stance::Down { .. } | Stance::Away { .. })
}

/// Reads mark 8 of `home.md`, tick by tick: for how long nobody new has been on their feet, whether come in or put together, and for how long nobody has
/// been on their feet at all.
#[derive(Default)]
pub struct Waiting {
    whole: Vec<PieceId>,
    /// The procession that opens the last act has come.
    opened: usize,
    new: [u32; 2],
    bare: [u32; 2],
}

/// In seconds. What the rules themselves forbid is not in `new` and `bare` but beside them: with every head in that there may be, somebody can only get up
/// out of pieces that nobody stands within 5 m of.
#[derive(Clone, Copy, Default, Debug)]
pub struct Waits {
    /// With nobody new on their feet, and room for one more there.
    pub new: f32,
    pub new_held: f32,
    /// With nobody on their feet.
    pub bare: f32,
    pub bare_held: f32,
    /// No place for a newcomer, on their feet or by heads.
    pub full: bool,
}

impl Waits {
    /// The longest of each.
    pub fn most(&mut self, o: Waits) {
        self.new = self.new.max(o.new);
        self.new_held = self.new_held.max(o.new_held);
        self.bare = self.bare.max(o.bare);
        self.bare_held = self.bare_held.max(o.bare_held);
    }
}

impl Waiting {
    /// After every step.
    pub fn see(&mut self, s: &Sim) -> Waits {
        let (w, night) = (s.world(), s.config().scenario == Scenario::Night);
        let here = w.players.iter().filter(|p| p.connected).count().max(1);
        let (up, most) = (up(s), MOST[here - 1]);
        let came = s.events().iter().any(|e| matches!(e, Event::Arrive { .. }));
        let whole = |p: &&Piece| p.shape == Shape::Whole;
        let fresh = came || w.pieces.iter().filter(whole).any(|p| !self.whole.contains(&p.id));
        self.whole.clear();
        self.whole.extend(w.pieces.iter().filter(whole).map(|p| p.id));
        if came {
            self.opened = self.opened.max(3 - rows_to_come(w.score.ticks as f32 * DT));
        }
        // Four places are kept for each procession that opens an act and for the one before the bell, but not from a place where nobody stands.
        let kept = if night && up > 0 { 4 * (3 - self.opened) } else { 0 };
        let all_in = heads(s) + kept >= most.1;
        let can = !all_in || could_get_up(w);
        let count = |of: &mut [u32; 2], over: bool| {
            if over {
                *of = [0; 2];
            } else {
                of[!can as usize] += 1;
            }
            of.map(|t| t as f32 * DT)
        };
        let new = count(&mut self.new, fresh || up >= most.0);
        let bare = count(&mut self.bare, up > 0);
        Waits { new: new[0], new_held: new[1], bare: bare[0], bare_held: bare[1], full: all_in || up >= most.0 }
    }
}

/// How many of the three rows of a night that have their moment are still to come after `t` seconds: those that open an act, and the one before the bell.
pub fn rows_to_come(t: f32) -> usize {
    let at = [tune::ACTS[1] + tune::PARADE_FIRST, tune::ACTS[2] + tune::PARADE_FIRST, tune::NIGHT_LENGTH - tune::NIGHT_RUSH];
    at.iter().filter(|m| t < **m).count()
}

/// Whether there is a body and two legs of its kind that nobody stands within 5 m of. A leg that runs home asks about the home only, and a hugger about nobody.
fn could_get_up(w: &World) -> bool {
    let hugger = w.pieces.iter().any(|p| p.kind == ZombieKind::Hugger && p.shape == Shape::Whole);
    let far = |p: &Piece| hugger || w.players.iter().filter(|s| standing(s)).all(|s| s.pos.distance(p.pos) >= 5.0);
    w.pieces.iter().filter(|b| b.shape == Shape::Upper && far(b)).any(|b| {
        let leg = |of: Parts| w.pieces.iter().any(|p| p.kind == b.kind && p.parts == of && (p.homeward || far(p)));
        // One that has a leg already lacks only the other.
        let has = |of: Parts| b.parts.singly().has(of);
        leg(Parts::LEGS) || (has(Parts::LEG_L) || leg(Parts::LEG_L)) && (has(Parts::LEG_R) || leg(Parts::LEG_R))
    })
}

/// Goes to whatever is nearest and strikes at it all the time, every way there is.
pub fn at_the_nearest(w: &World, k: usize, rng: &mut Rng, i: &mut PlayerInput) {
    use Swing::*;
    let me = &w.players[k];
    let there = w.pieces.iter().filter(|p| !matches!(p.mind, Mind::Arrive { .. }));
    let nearest = there.min_by(|a, b| a.pos.distance_squared(me.pos).total_cmp(&b.pos.distance_squared(me.pos)));
    i.mv = nearest.map_or(Vec2::ZERO, |p| (p.pos - me.pos).clamp_length_max(1.0));
    i.action = None;
    if me.stance == Stance::Free {
        i.action_num += 1;
        let n = rng.below(8);
        i.action = Some(if n < 6 {
            Action::Slash([Left, Right, UpLeft, UpRight, DownLeft, DownRight][n])
        } else {
            Action::Spin { clockwise: n == 6 }
        });
    }
}

/// Does these on two threads, or on SEV_HANDS, as this machine has others to serve, and gives what came of them in their order.
pub fn side_by_side<T: Copy + Sync, R: Send>(jobs: &[T], work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let hands: usize = std::env::var("SEV_HANDS").ok().and_then(|n| n.parse().ok()).unwrap_or(2).max(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let hand = || {
        let mut done = Vec::new();
        loop {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(&job) = jobs.get(n) else { return done };
            done.push((n, work(job)));
        }
    };
    let mut all: Vec<(usize, R)> = std::thread::scope(|t| {
        let hands: Vec<_> = (0..hands).map(|_| t.spawn(hand)).collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    all.sort_by_key(|a| a.0);
    all.into_iter().map(|a| a.1).collect()
}

/// Whether a blade that comes this way can cut something of these parts: whoever is whole, an arm off any body, a hand off an arm and one leg from the other,
/// the last two not from below.
pub fn can_be_cut(parts: Parts, from_below: bool) -> bool {
    match shape_of(parts) {
        Shape::Whole => true,
        Shape::Upper => parts.any(Parts::ARM_L.with(Parts::ARM_R)),
        Shape::Arm | Shape::Legs => !from_below,
        _ => false,
    }
}

// Staging.

/// One more piece, held still. Returns where it is in the list.
pub fn put(s: &mut Sim, kind: ZombieKind, parts: Parts, at: Vec2) -> usize {
    s.spawn_zombie(kind, at, 0.0);
    let i = s.world().pieces.len() - 1;
    freeze(s, i);
    let p = &mut s.world_mut().pieces[i];
    (p.parts, p.shape, p.pos, p.yaw) = (parts, shape_of(parts), at, 0.0);
    i
}

/// Swings and stops at the tick the blade meets something.
pub fn strike(s: &mut Sim, action: Action) -> Event {
    let num = s.world().players[0].last_action_num + 1;
    s.step(&[act(action, num)]);
    for _ in 0..60 {
        if let Some(e) = s.events().iter().find(|e| matches!(e, Event::Cut { .. } | Event::Bat { .. })) {
            return *e;
        }
        s.step(&[]);
    }
    let me = &s.world().players[0];
    let near: Vec<_> =
        s.world().pieces.iter().filter(|p| p.pos.distance(me.pos) < 4.0).map(|p| (p.id, p.parts, p.pos - me.pos, p.mind)).collect();
    panic!("{action:?} met nothing: {:?} looking {}, near {near:?}", me.stance, me.yaw);
}

/// The fair with these stalls across their gaps.
pub fn fair(fallen: u8) -> Ground<'static> {
    Ground { fallen, ..Ground::clear(Arena::fair()) }
}

/// Whether a body of this radius has room here, lying stalls counted as walls.
pub fn free(ground: Ground, at: Vec2, r: f32) -> bool {
    geom::is_free(ground.arena, at, r) && ground.fallen_stalls().all(|s| at.distance(at.clamp(s.min, s.max)) >= r - 1e-3)
}

/// Anywhere at the fair with room to stand.
pub fn spot(rng: &mut Rng, ground: Ground, r: f32) -> Vec2 {
    loop {
        let at = vec2(rng.range(-24.0, 24.0), rng.range(-17.0, 17.0));
        if free(ground, at, r) {
            return at;
        }
    }
}

/// Holds a piece still so that it takes no part in anything, looking for its other half included.
pub fn still(s: &mut Sim, i: usize) {
    freeze(s, i);
    s.world_mut().pieces[i].mind = Mind::Tripped { t: 0.0, total: 1e9 };
}

/// A zombie of this kind in these pieces at these places, left to themselves. Returns its name.
pub fn in_pieces(s: &mut Sim, kind: ZombieKind, pieces: &[(Parts, Vec2)]) -> PieceId {
    let first = s.world().pieces.len();
    for &(parts, at) in pieces {
        let i = put(s, kind, parts, at);
        let origin = s.world().pieces[first].id;
        let p = &mut s.world_mut().pieces[i];
        (p.origin, p.mind) = (origin, Mind::Roam);
    }
    s.world().pieces[first].id
}

/// Every zombie has one of everything, but for what has crumbled of it, and legs of its own kind.
pub fn all_there(s: &Sim) {
    let w = s.world();
    let heads: Vec<&Piece> = w.pieces.iter().filter(|p| p.parts.has(Parts::HEAD_TORSO)).collect();
    for head in &heads {
        let own = w.pieces.iter().filter(|p| p.origin == head.origin);
        let sum = own.clone().fold(s.crumbled(head.origin).0, |sum, p| {
            assert_eq!(sum & p.parts.singly().0, 0, "one of zombie {}'s parts is there twice", head.origin);
            sum | p.parts.singly().0
        });
        assert_eq!(sum, Parts::ALL.singly().0, "zombie {} lacks something", head.origin);
        let legs = own.filter(|p| p.parts.singly().any(Parts::LEGS.singly()));
        assert!(legs.clone().all(|p| p.kind == head.kind), "zombie {} has another kind's legs", head.origin);
    }
    assert!(w.pieces.iter().all(|p| heads.iter().any(|h| h.origin == p.origin)), "a part of nobody");
}

/// How deep a samurai and somebody whole or a torso are in each other, for every two that touch: the samurai, the piece, metres. What is carried or in
/// the water touches nobody, nor does a samurai whose phone is gone for good.
pub fn overlaps(w: &World) -> Vec<(usize, PieceId, f32)> {
    let pools = &Arena::of(w.place).pools;
    let mut all = Vec::new();
    for (k, s) in w.players.iter().enumerate() {
        if matches!(s.stance, Stance::Away { t } if t >= sev_sim::tune::AWAY_TIME) {
            continue;
        }
        for p in w.pieces.iter().filter(|p| matches!(p.shape, Shape::Whole | Shape::Upper) && !matches!(p.mind, Mind::Held { .. })) {
            let deep = sev_sim::cut::radius_of(p.shape) + sev_sim::tune::SAMURAI_RADIUS - p.pos.distance(s.pos);
            if deep > 0.0 && !pools.iter().any(|o| p.pos.cmpgt(o.min).all() && p.pos.cmplt(o.max).all()) {
                all.push((k, p.id, deep));
            }
        }
    }
    all
}
