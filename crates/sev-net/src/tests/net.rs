//! A pretend network on a pretend clock, and two or more phones playing over it. Nothing here sleeps.

use super::made::Crowd;
use crate::channel::Channel;
use crate::link::{Link, Listener, MAX_PACKET};
use crate::rules::{Rules, Run};
use crate::session::{Connect, Session};
use crate::wire::{
    control, read_challenge, read_message, read_refusal, Hello, Message, ToGuest, ToHost, Token,
    MAGIC,
};
use crate::{Carrier, Closed, Guest, Phase};
use glam::Vec2;
use sev_sim::cut::shape_of;
use sev_sim::tune::{DASH_SPEED, DASH_TIME};
use sev_sim::{
    Action, AttackKind, Event, FinalBlow, Mind, Parts, Piece, PieceId, PlayerInput, RunConfig,
    Scenario, Shape, Sight, Sim, Stall, Stance, Swing, Way, World, ZombieKind, DT, MAX_PLAYERS,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

/// Seconds this thread has worked. A clock would count what else the computer is doing.
pub fn worked() -> f64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: it only writes to `t`.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
}

/// The median and the 99th percentile.
pub fn usual_and_high(mut all: Vec<f64>) -> (f64, f64) {
    all.sort_by(f64::total_cmp);
    (all[all.len() / 2], all[all.len() * 99 / 100])
}

/// The most a host's frame may take, on this computer, whoever floods it: 99 of 100 stay under this.
pub const LONGEST_FRAME: f64 = 0.002;

pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Seconds, and shares of one.
#[derive(Clone, Copy)]
pub struct Weather {
    pub latency: f64,
    pub jitter: f64,
    pub loss: f64,
    pub twice: f64,
    /// Bytes a second each way, behind a queue without an end, as Android's Bluetooth sockets have. Zero: no limit.
    pub rate: f64,
}

pub const CALM: Weather = Weather {
    latency: 0.01,
    jitter: 0.0,
    loss: 0.0,
    twice: 0.0,
    rate: 0.0,
};
/// Bluetooth as the marks mean it: 30 ms each way and 30 kB a second.
pub const RADIO: Weather = Weather {
    latency: 0.03,
    rate: 30_000.0,
    ..CALM
};
/// The brief's bad evening: 80 ms give or take 40, 5% lost, some repeated, and plenty out of order because of the jitter.
pub const ROUGH: Weather = Weather {
    latency: 0.08,
    jitter: 0.04,
    loss: 0.05,
    twice: 0.02,
    rate: 0.0,
};
/// A poor link: slow, uneven, losing one packet in twelve.
pub const POOR: Weather = Weather {
    latency: 0.12,
    jitter: 0.06,
    loss: 0.08,
    twice: 0.02,
    rate: 0.0,
};

/// What a way across the internet does that the tables of weather leave out. Nothing, as a rule.
#[derive(Clone, Copy, Default)]
pub struct Twist {
    /// Seconds that the way towards the host takes longer than the way back, half of it taken from that.
    pub uphill: f64,
    /// The chance of a packet to be the first of a gap in which everything that way is lost, and how long one is, in seconds.
    pub gaps: (f64, f64),
}

/// Packets a socket keeps for a host that does not read them.
const SOCKET: usize = 128;

struct Pipe {
    flying: Vec<(f64, u64, Vec<u8>)>,
    /// When everything handed to a link with a limited rate will have left.
    free: f64,
    /// When this end was dropped.
    closed: Option<f64>,
}

pub struct Net {
    pub now: f64,
    pub weather: Weather,
    /// Which directions work: towards the host, towards the guest.
    pub up: [bool; 2],
    /// A link with a limited rate sends nothing until then, but goes on taking packets.
    pub stuck_until: f64,
    /// Phones with weather of their own, by number.
    pub special: Vec<(usize, Weather)>,
    pub twist: Twist,
    /// Until when everything is lost, towards the host and towards the guest.
    gone_until: [f64; 2],
    /// Links do not say whose they are, as over Bluetooth.
    pub nameless: bool,
    /// Phones out of range: nothing of theirs arrives, nothing reaches them and they cannot dial.
    pub cut: Vec<usize>,
    dice: Dice,
    pipes: Vec<[Pipe; 2]>,
    /// Whose link each of them is.
    owners: Vec<usize>,
    knocks: VecDeque<usize>,
    pub largest: usize,
    /// Every packet sent, for the fuzz test to chew on.
    pub tape: Option<Vec<Vec<u8>>>,
    sent: u64,
}

#[derive(Clone)]
pub struct Wire(Arc<Mutex<Net>>);

const HOST: usize = 0;
const GUEST: usize = 1;

impl Wire {
    pub fn new(seed: u64, weather: Weather) -> Wire {
        Wire(Arc::new(Mutex::new(Net {
            now: 0.0,
            weather,
            up: [true, true],
            stuck_until: 0.0,
            special: Vec::new(),
            twist: Twist::default(),
            gone_until: [0.0; 2],
            nameless: false,
            cut: Vec::new(),
            dice: Dice(seed),
            pipes: Vec::new(),
            owners: Vec::new(),
            knocks: VecDeque::new(),
            largest: 0,
            tape: None,
            sent: 0,
        })))
    }
    pub fn net(&self) -> MutexGuard<'_, Net> {
        self.0.lock().unwrap()
    }
    pub fn set_up(&self, up: bool) {
        self.net().up = [up, up];
    }
    pub fn listener(&self) -> Box<dyn Listener> {
        Box::new(Door(self.clone()))
    }
    /// A new link to the host, if the network works.
    pub fn dial(&self) -> Option<Box<dyn Link>> {
        self.dial_as(1)
    }
    pub fn dial_as(&self, phone: usize) -> Option<Box<dyn Link>> {
        let mut net = self.net();
        if net.up != [true, true] || net.cut.contains(&phone) {
            return None;
        }
        let pipe = || Pipe {
            flying: Vec::new(),
            free: 0.0,
            closed: None,
        };
        net.pipes.push([pipe(), pipe()]);
        net.owners.push(phone);
        let id = net.pipes.len() - 1;
        net.knocks.push_back(id);
        Some(Box::new(End {
            wire: self.clone(),
            id,
            side: GUEST,
        }))
    }
    pub fn dialler(&self) -> Connect {
        self.dialler_as(1)
    }
    pub fn dialler_as(&self, phone: usize) -> Connect {
        let wire = self.clone();
        Box::new(move || wire.dial_as(phone))
    }
    /// Take this phone out of range, or bring it back.
    pub fn cut(&self, phone: usize, cut: bool) {
        let mut net = self.net();
        net.cut.retain(|p| *p != phone);
        if cut {
            net.cut.push(phone);
        }
    }
    /// Put these packets into the newest link of this phone, for the host, as far as its socket holds them.
    pub fn pour(&self, phone: usize, packets: impl IntoIterator<Item = Vec<u8>>) {
        let mut net = self.net();
        let now = net.now;
        let id = net.owners.iter().rposition(|o| *o == phone).unwrap();
        let flying = &mut net.pipes[id][HOST].flying;
        for packet in packets {
            if flying.len() < SOCKET {
                flying.push((now, 0, packet));
            }
        }
    }
    pub fn links_made(&self) -> usize {
        self.net().pipes.len()
    }
    /// Deliver these packets once more, to whichever end they were for.
    pub fn replay(&self, packets: &[Vec<u8>]) {
        let mut net = self.net();
        let (now, id) = (net.now, net.pipes.len() - 1);
        for (i, packet) in packets.iter().enumerate() {
            let to = if from_host(packet) { GUEST } else { HOST };
            net.pipes[id][to]
                .flying
                .push((now, i as u64, packet.clone()));
        }
    }
    /// Cut every existing link for good, as a Bluetooth radio does. New ones can be made.
    pub fn sever(&self) {
        let mut net = self.net();
        let now = net.now;
        for pipe in net.pipes.iter_mut().flatten() {
            pipe.closed = pipe.closed.or(Some(now - 10.0));
            pipe.flying.clear();
        }
    }
}

struct Door(Wire);

impl Listener for Door {
    fn accept(&mut self) -> Option<Box<dyn Link>> {
        let id = self.0.net().knocks.pop_front()?;
        Some(Box::new(End {
            wire: self.0.clone(),
            id,
            side: HOST,
        }))
    }
}

struct End {
    wire: Wire,
    id: usize,
    side: usize,
}

impl Link for End {
    fn send(&mut self, packet: &[u8]) {
        assert!(
            !packet.is_empty() && packet.len() <= MAX_PACKET,
            "a packet of {} bytes",
            packet.len()
        );
        let mut net = self.wire.net();
        let net = &mut *net;
        net.largest = net.largest.max(packet.len());
        if let Some(tape) = net.tape.as_mut().filter(|t| t.len() < 4000) {
            tape.push(packet.to_vec());
        }
        let to = 1 - self.side;
        let owner = net.owners[self.id];
        let special = net.special.iter().find(|s| s.0 == owner);
        let weather = special.map_or(net.weather, |s| s.1);
        let twist = net.twist;
        // Nobody rolls for it where there are none: the other tests' dice fall as they did.
        if twist.gaps.0 > 0.0 && net.now >= net.gone_until[to] && net.dice.unit() < twist.gaps.0 {
            net.gone_until[to] = net.now + twist.gaps.1;
        }
        let up = net.up[to] && !net.cut.contains(&owner) && net.now >= net.gone_until[to];
        let uphill = twist.uphill * if to == HOST { 0.5 } else { -0.5 };
        let copies = 1 + (net.dice.unit() < weather.twice) as usize;
        for _ in 0..copies {
            let lost = net.dice.unit() < weather.loss;
            let leaves = if weather.rate > 0.0 {
                let free = &mut net.pipes[self.id][to].free;
                *free = free.max(net.now).max(net.stuck_until) + packet.len() as f64 / weather.rate;
                *free
            } else {
                net.now
            };
            let due =
                leaves + weather.latency + uphill + (net.dice.unit() * 2.0 - 1.0) * weather.jitter;
            net.sent += 1;
            if up && !lost && net.pipes[self.id][self.side].closed.is_none() {
                net.pipes[self.id][to]
                    .flying
                    .push((due, net.sent, packet.to_vec()));
            }
        }
    }
    fn recv(&mut self) -> Option<Vec<u8>> {
        let mut net = self.wire.net();
        let now = net.now;
        let flying = &mut net.pipes[self.id][self.side].flying;
        let next = (0..flying.len())
            .filter(|&i| flying[i].0 <= now)
            .min_by(|&a, &b| {
                let key = |i: usize| (flying[i].0, flying[i].1 as f64);
                key(a).partial_cmp(&key(b)).unwrap()
            })?;
        Some(flying.swap_remove(next).2)
    }
    fn is_open(&self) -> bool {
        let net = self.wire.net();
        let gone = |side: usize| {
            net.pipes[self.id][side]
                .closed
                .is_some_and(|t| net.now > t + 0.15)
        };
        !gone(0) && !gone(1)
    }
    fn device(&self) -> String {
        let net = self.wire.net();
        let named = |owner| format!("phone {owner}");
        if net.nameless {
            return String::new();
        }
        named(net.owners[self.id])
    }
}

impl Drop for End {
    fn drop(&mut self) {
        let mut net = self.wire.net();
        let now = net.now;
        let end = &mut net.pipes[self.id][self.side].closed;
        *end = end.or(Some(now));
    }
}

/// How the watched simulation of this thread behaves, and what it has seen.
#[derive(Default)]
pub struct Script {
    /// In this tick everybody is moved so far, as they are where there is no room.
    pub moved: Option<(u32, Vec2)>,
    /// Hands and arms lie about from the start.
    pub litter: bool,
    /// End the run on this tick.
    pub end_at: Option<u32>,
    /// Keep everybody on their feet.
    pub no_knockdowns: bool,
    /// Blows land on them and do nothing.
    pub shielded: bool,
    /// Zombies stand about, neither hitting nor being hit.
    pub harmless: bool,
    /// Keep the first zombie winding up two metres from the guest's samurai, in this direction.
    pub attacker_at: Option<f32>,
    /// From this tick on the first zombie runs past the samurai in this seat once: from nine metres north of it, this far to its side.
    pub runner: Option<(u32, f32, usize)>,
    /// Where it set off.
    pub runner_from: Option<Vec2>,
    /// Knock the guest's samurai down on this tick, and keep it at the host's feet until it is pulled up.
    pub knock_down_at: Option<u32>,
    /// The guest's samurai starts here, or whoever the runner is after.
    pub place_guest: Option<Vec2>,
    /// Set these stalls falling at this tick.
    pub fell_at: Option<(u32, u8)>,
    /// Start the run at this second of play, as if nothing had happened until then.
    pub skip_to: u32,
    /// Add zombies until there are this many pieces.
    pub fill_to: usize,
    /// How late the rules were last told that each player is.
    pub late: [u8; 4],
    /// Show this crowd to the phones as well, until the place is full.
    pub crowd: Option<Crowd>,
    /// At these ticks, put ten bodies there with somebody else's legs beside each, far from the samurai.
    pub strangers: Vec<u32>,
    /// Every action the simulation was given: run, player, number.
    pub actions: Vec<(u32, u8, u32)>,
    pub runs: u32,
    pub ticks: u32,
    /// Every word about who is here and who is not: tick, player, here.
    pub here: Vec<(u32, u8, bool)>,
    /// Every attack from its first tick on.
    pub begun: Vec<Begun>,
    /// The pieces the host had, by tick, in this run.
    pub here_by_tick: BTreeMap<u32, BTreeSet<PieceId>>,
    /// Keep the next: whoever looks at the zombies of a picture needs it.
    pub keeps_zombies: bool,
    /// What the parts of every zombie came to on the host, in this run and in the one before it.
    pub zombies: [History; 2],
    /// Before every tick of the host's: puts everybody where a scene wants them.
    pub stage: Option<fn(&mut Sim)>,
    /// Shown every tick of the host's as it is over, and what happened in it.
    pub each_tick: Option<fn(&World, &[Event])>,
}

/// An attack in the first tick of its wind-up.
#[derive(Clone, Debug)]
pub struct Begun {
    pub piece: Piece,
    pub way: Option<Way>,
    /// Where everybody is, and how late the rules had been told that they are.
    pub players: Vec<Vec2>,
    pub late: [u8; 4],
}

/// The parts there are of a zombie, and all of them added up: more than those if one is there twice.
pub type Sum = (u16, u32);
/// By zombie: from which tick on it was so. Nothing left of it is `(0, 0)`.
pub type History = BTreeMap<PieceId, Vec<(u32, Sum)>>;

const ONE: u16 = Parts::ALL.singly().0;
/// Every part of a zombie once.
pub const WHOLE: Sum = (ONE, ONE as u32);
/// Ticks by which a picture may hold a zombie back, and those for which it goes on without word.
const HELD_BACK: u32 = 36;

fn add_up(world: &World) -> BTreeMap<PieceId, Sum> {
    let mut sums: BTreeMap<PieceId, Sum> = BTreeMap::new();
    for p in &world.pieces {
        let (sum, parts) = (sums.entry(p.origin).or_default(), p.parts.singly().0);
        *sum = (sum.0 | parts, sum.1 + parts as u32);
    }
    sums
}

/// The zombies that are not in this picture as the host had them at some time from 36 ticks before it to the tick after it: something is short, or there
/// twice, or still there though the host has lost it, or nothing is to be seen of one at all. Since a part may crumble, and be worn by somebody else, only
/// the host can say how much there is of one.
pub fn odd_zombies(world: &World) -> Vec<(PieceId, Sum)> {
    let from = world.tick.saturating_sub(HELD_BACK);
    let seen = add_up(world);
    let odd = |history: &History| -> Vec<(PieceId, Sum)> {
        let known: BTreeSet<PieceId> = history.keys().chain(seen.keys()).copied().collect();
        let all = known
            .iter()
            .map(|origin| (*origin, seen.get(origin).copied().unwrap_or_default()));
        all.filter(|(origin, sum)| {
            let had = history.get(origin).map_or(&[][..], |h| h);
            let since = had.partition_point(|h| h.0 <= from);
            // Before there was one there was nothing of it.
            let then = since.checked_sub(1).map_or((0, 0), |i| had[i].1);
            let later = had[since..].iter().take_while(|h| h.0 <= world.tick + 1);
            then != *sum && !later.into_iter().any(|h| h.1 == *sum)
        })
        .collect()
    };
    script(|s| {
        assert!(s.keeps_zombies);
        // A picture is of one run: while the next one begins it may still be of the one before.
        let [now, before] = &s.zombies;
        let is_old = !before.is_empty() && odd(before).is_empty();
        if is_old {
            Vec::new()
        } else {
            odd(now)
        }
    })
}

/// Whoever the host had all the time from 36 ticks before this picture to the tick after it is in it, and nobody whom it had at none of them.
pub fn as_many_as_the_host(picture: &World) {
    let seen: BTreeSet<PieceId> = picture.pieces.iter().map(|p| p.id).collect();
    let ticks = picture.tick.saturating_sub(HELD_BACK)..=picture.tick + 1;
    let (always, ever) = script(|s| {
        let mut had = s.here_by_tick.range(ticks).map(|h| h.1);
        let first = had.next().expect("the host was there").clone();
        had.fold((first.clone(), first), |(always, ever), h| {
            (&always & h, &ever | h)
        })
    });
    let (missing, odd) = (&always - &seen, &seen - &ever);
    assert!(
        missing.is_empty() && odd.is_empty(),
        "missing: {missing:?}; not there on the host: {odd:?}"
    );
}

impl Script {
    fn write_down(&mut self, world: &World) {
        for p in &world.pieces {
            if matches!(p.mind, Mind::WindUp { t: 0.0, .. }) {
                self.begun.push(Begun {
                    piece: p.clone(),
                    way: world.ways.iter().find(|w| w.piece == p.id).copied(),
                    players: world.players.iter().map(|s| s.pos).collect(),
                    late: self.late,
                });
            }
        }
        let here = world.pieces.iter().map(|p| p.id).collect();
        self.here_by_tick.insert(world.tick, here);
        if !self.keeps_zombies {
            return;
        }
        let (now, history) = (add_up(world), &mut self.zombies[0]);
        for (origin, all) in history.iter_mut() {
            let sum = now.get(origin).copied().unwrap_or_default();
            if all.last().is_none_or(|l| l.1 != sum) {
                all.push((world.tick, sum));
            }
        }
        for (origin, sum) in now {
            let first = || vec![(world.tick, sum)];
            history.entry(origin).or_insert_with(first);
        }
    }
}

thread_local! {
    pub static SCRIPT: RefCell<Script> = RefCell::default();
}

pub fn script<T>(f: impl FnOnce(&mut Script) -> T) -> T {
    SCRIPT.with(|s| f(&mut s.borrow_mut()))
}

/// The real simulation, watched and nudged. What the phones are shown of it is kept beside it if there is more to see than the rules know of.
struct Watched(Sim, Option<Shown>);

struct Shown(Crowd, World, Vec<Event>);

impl Shown {
    fn new(crowd: Crowd, sim: &Sim) -> Shown {
        let mut shown = Shown(crowd, sim.world().clone(), Vec::new());
        shown.look(sim);
        shown
    }
    fn look(&mut self, sim: &Sim) {
        let Shown(crowd, world, events) = self;
        world.clone_from(sim.world());
        crowd.join(world);
        events.clear();
        events.extend_from_slice(sim.events());
        events.extend_from_slice(&crowd.at(world.tick).1);
    }
}

impl Watched {
    fn bring_strangers(&mut self) {
        let torso = Parts::ALL.without(Parts::LEGS);
        for z in 0..10u32 {
            let mut origin = None;
            for (parts, spot, y) in [(torso, z, 5.5), (Parts::LEGS, (z + 3) % 10, 7.0)] {
                let at = Vec2::new(-1.0 + spot as f32 * 1.2, y);
                let id = self.0.spawn_zombie(ZombieKind::Boxer, at, 0.0);
                let Some(p) = self.0.world_mut().pieces.iter_mut().find(|p| p.id == id) else {
                    return;
                };
                (p.parts, p.shape, p.mind) = (parts, shape_of(parts), Mind::Roam);
                p.origin = *origin.get_or_insert(id);
            }
        }
    }
}

impl Run for Watched {
    fn step(&mut self, inputs: &[PlayerInput]) {
        let before = self.0.world().tick;
        if script(|s| s.strangers.contains(&before)) {
            self.bring_strangers();
        }
        if let Some(yaw) = script(|s| s.attacker_at) {
            let world = self.0.world_mut();
            let at = world.players[1].pos + Vec2::new(yaw.sin(), yaw.cos()) * 2.0;
            let mind = Mind::WindUp {
                attack: AttackKind::Swat,
                t: 0.0,
                total: 5.0,
            };
            (world.pieces[0].pos, world.pieces[0].mind) = (at, mind);
        }
        if let Some((from, side, seat)) =
            script(|s| s.runner).filter(|r| (r.0..r.0 + 72).contains(&before))
        {
            let world = self.0.world_mut();
            let start = script(|s| {
                *s.runner_from
                    .get_or_insert(world.players[seat].pos + Vec2::new(side, -9.0))
            });
            let t = (before - from) as f32 * DT;
            let p = &mut world.pieces[0];
            (p.kind, p.parts, p.shape) = (ZombieKind::Sprinter, Parts::ALL, Shape::Whole);
            p.legs = p.kind;
            (p.pos, p.aim, p.yaw) = (start + Vec2::new(0.0, DASH_SPEED * t), 0.0, 0.0);
            (p.timer, p.timer2) = (start.x, start.y);
            p.mind = Mind::Strike {
                attack: AttackKind::Dash,
                t,
                total: DASH_TIME,
            };
        }
        if let Some(put) = script(|s| s.stage) {
            put(&mut self.0);
        }
        Sim::step(&mut self.0, inputs);
        script(|s| {
            s.ticks += 1;
            for (player, input) in inputs
                .iter()
                .enumerate()
                .filter(|(_, i)| i.action.is_some())
            {
                s.actions.push((s.runs, player as u8, input.action_num));
            }
            let world = self.0.world_mut();
            if s.no_knockdowns {
                world
                    .players
                    .iter_mut()
                    .filter(|p| p.balance > 0 || !matches!(p.stance, Stance::Down { .. }))
                    .for_each(|p| p.balance = p.balance.max(2));
            }
            if let Some((_, by)) = s.moved.filter(|m| m.0 == world.tick) {
                world.players.iter_mut().for_each(|p| p.pos += by);
            }
            if s.shielded {
                world.players.iter_mut().for_each(|p| p.shield = 1.0);
            }
            if s.knock_down_at == Some(world.tick) {
                let fallen = &mut world.players[1];
                (fallen.balance, fallen.stance) = (0, Stance::Down { t: 0.0 });
            }
            if s.knock_down_at.is_some() && matches!(world.players[1].stance, Stance::Down { .. }) {
                world.players[1].pos = world.players[0].pos;
            }
            if let Some((_, mask)) = s.fell_at.filter(|f| f.0 == world.tick) {
                for (i, stall) in world.stalls.iter_mut().enumerate() {
                    if mask >> i & 1 == 1 {
                        *stall = Stall::Falling { t: 0.0 };
                    }
                }
            }
            if s.harmless {
                world
                    .pieces
                    .iter_mut()
                    .skip(s.runner.is_some_and(|r| (r.0..r.0 + 72).contains(&before)) as usize)
                    .for_each(|p| p.mind = Mind::Arrive { t: 0.0 });
            }
            if s.end_at.is_some_and(|t| before + 1 >= t) && world.over.is_none() {
                world.over = Some(sev_sim::End::Fell(FinalBlow {
                    player: 1,
                    kind: ZombieKind::Boxer,
                    shape: Shape::Arm,
                    attack: AttackKind::GlovePunch,
                }));
            }
        });
        if let Some(shown) = &mut self.1 {
            shown.look(&self.0);
        }
        // What the phones are told, which is the made crowd if there is one.
        script(|s| s.write_down(self.world()));
        if let Some(look) = script(|s| s.each_tick) {
            look(self.world(), self.events());
        }
    }
    fn world(&self) -> &World {
        self.1.as_ref().map_or(self.0.world(), |shown| &shown.1)
    }
    fn events(&self) -> &[Event] {
        self.1.as_ref().map_or(self.0.events(), |shown| &shown.2)
    }
    fn made_room(&self) -> [f32; MAX_PLAYERS] {
        let tick = self.world().tick;
        match script(|s| s.moved).filter(|m| m.0 == tick) {
            Some((_, by)) => [by.length(); MAX_PLAYERS],
            None => *self.0.made_room(),
        }
    }
    fn set_late(&mut self, player: u8, ticks: u8) {
        script(|s| s.late[player as usize] = ticks);
        self.0.set_late(player as usize, ticks);
    }
    fn set_sight(&mut self, player: u8, late: u8, sight: Option<Sight>) {
        self.0.set_sight(player as usize, late, sight);
    }
    fn set_here(&mut self, player: u8, here: bool) {
        script(|s| s.here.push((self.0.world().tick, player, here)));
        self.0.set_here(player, here);
    }
}

pub const WATCHED: Rules = Rules {
    new_run: |config| {
        let mut sim = Sim::new(config);
        let skip = script(|s| s.skip_to) * sev_sim::TICK_HZ;
        (sim.world_mut().tick, sim.world_mut().score.ticks) = (skip, skip);
        if let (Some(at), Some(guest)) = (
            script(|s| s.place_guest),
            sim.world_mut()
                .players
                .get_mut(script(|s| s.runner).map_or(1, |r| r.2)),
        ) {
            guest.pos = at;
        }
        script(|s| {
            s.runs += 1;
            s.here_by_tick.clear();
            s.zombies.swap(0, 1);
            s.zombies[0].clear();
            while sim.world().pieces.len() < s.fill_to {
                let n = sim.world().pieces.len() as f32;
                sim.spawn_zombie(
                    ZombieKind::Sprinter,
                    Vec2::new((n * 1.7).sin() * 11.0, (n * 0.9).cos() * 9.0),
                    n,
                );
            }
        });
        if script(|s| s.litter) {
            let hand = Parts::PALM_L.with(Parts::FINGERS_L);
            for n in 0..48 {
                let at = Vec2::new((n % 8) as f32 * 1.6 - 5.6, (n / 8) as f32 * 1.4 - 3.5);
                let id = sim.spawn_zombie(ZombieKind::Shuffler, at, 0.0);
                let new = sim.world_mut().pieces.iter_mut().find(|p| p.id == id);
                if let Some(p) = new {
                    p.parts = [hand, Parts::ARM_L][n % 2];
                    p.shape = shape_of(p.parts);
                }
            }
        }
        let shown = script(|s| s.crowd).map(|crowd| Shown::new(crowd, &sim));
        Box::new(Watched(sim, shown))
    },
    step_samurai: sev_sim::step_among,
    give_way: sev_sim::bodies::give_way,
};

/// What is missed in a test that asks several things, or one of several links: gathered, and told all together at its end, so that none hides behind
/// another. Dropped without that it says nothing.
#[derive(Default)]
pub struct Red(Vec<String>);

impl Red {
    pub fn ask(&mut self, ok: bool, what: impl Into<String>) {
        if !ok {
            let what = what.into();
            println!("RED {what}");
            self.0.push(what);
        }
    }
    pub fn tell(self) {
        assert!(self.0.is_empty(), "{:#?}", self.0);
    }
}

/// A few seeds from `first` on. `SEV_NET_SEEDS=200` makes a long soak of it.
pub fn seeds(first: u64) -> std::ops::Range<u64> {
    first
        ..first
            + std::env::var("SEV_NET_SEEDS")
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(4)
}

pub fn guest(name: &str, crest: u8) -> Guest {
    Guest {
        name: name.into(),
        crest,
    }
}

pub fn config(scenario: Scenario) -> RunConfig {
    RunConfig {
        seed: 77,
        players: 2,
        scenario,
        ..Default::default()
    }
}

/// A thumb that wanders and swipes.
pub struct Thumb {
    dice: Dice,
    mv: Vec2,
    pub idle: bool,
    /// Go this way, idle or not.
    pub hold: Option<Vec2>,
    /// Do this next, idle or not.
    pub tap: Option<Action>,
    pub taps: u32,
}

impl Thumb {
    fn input(&mut self, dt: f64) -> PlayerInput {
        if self.idle || self.tap.is_some() || self.hold.is_some() {
            return PlayerInput {
                mv: self.hold.unwrap_or_default(),
                action: self.tap.take(),
                ..Default::default()
            };
        }
        if self.dice.unit() < dt * 3.0 {
            let angle = self.dice.unit() as f32 * std::f32::consts::TAU;
            self.mv = Vec2::from_angle(angle) * [0.0, 0.5, 1.0, 1.0][self.dice.below(4)];
        }
        let action = (self.dice.unit() < dt * 1.5).then(|| match self.dice.below(6) {
            0 => Action::Jump,
            1 => Action::Roll,
            2 => Action::Spin { clockwise: true },
            3 => Action::Slash(Swing::UpLeft),
            4 => Action::Slash(Swing::DownRight),
            _ => Action::Slash(Swing::Left),
        });
        self.taps += action.is_some() as u32;
        PlayerInput {
            mv: self.mv,
            action,
            action_num: 0,
        }
    }
}

pub struct Phone {
    pub session: Session,
    pub thumb: Thumb,
    pub events: Vec<Event>,
    /// Seconds per frame.
    pub frame: f64,
    next: f64,
    last: f64,
    pub phases: Vec<Phase>,
    /// Real seconds each update took, if somebody wants to know.
    pub cost: Option<Vec<f64>>,
    /// The crest it goes by in a party.
    pub crest: u8,
}

impl Phone {
    pub fn new(session: Session, seed: u64, frame: f64) -> Phone {
        let thumb = Thumb {
            dice: Dice(seed),
            mv: Vec2::ZERO,
            idle: false,
            hold: None,
            tap: None,
            taps: 0,
        };
        Phone {
            session,
            thumb,
            events: Vec::new(),
            frame,
            next: 0.0,
            last: 0.0,
            phases: Vec::new(),
            cost: None,
            crest: 0,
        }
    }
    fn frame(&mut self, now: f64) {
        let dt = now - std::mem::replace(&mut self.last, now);
        let input = if self.phase() == Phase::Playing {
            self.thumb.input(dt)
        } else {
            PlayerInput::default()
        };
        let start = worked();
        self.session.update(dt as f32, input);
        if let Some(cost) = &mut self.cost {
            cost.push(worked() - start);
        }
        self.events.extend(self.session.drain_events());
        let phase = self.phase();
        let same = |a: &Phase| std::mem::discriminant(a) == std::mem::discriminant(&phase);
        if !self.phases.last().is_some_and(same) {
            self.phases.push(phase);
        }
        let view = self.session.view();
        assert!((view.me as usize) < view.world.players.len());
        for p in &view.world.players {
            assert!(p.pos.is_finite() && p.y.is_finite() && p.yaw.is_finite());
        }
    }
    /// No frames for so many seconds.
    pub fn stall(&mut self, seconds: f64) {
        self.next += seconds;
    }
    pub fn phase(&self) -> Phase {
        self.session.view().phase
    }
    pub fn world(&self) -> &World {
        &self.session.view().world
    }
}

/// Two phones and the network between them.
pub struct Duo {
    pub wire: Wire,
    pub host: Phone,
    pub guest: Phone,
    /// Called for the guest's world after each of its frames.
    pub check: fn(&World),
}

impl Duo {
    pub fn new(seed: u64, weather: Weather, carrier: Carrier, config: RunConfig) -> Duo {
        let wire = Wire::new(seed, weather);
        let host = Session::host_with(
            guest("Heron", 3),
            config,
            Some(wire.listener()),
            carrier,
            WATCHED,
        );
        let join = Session::join_with(
            guest("Otter", 5),
            guest("Heron", 3),
            wire.dialler(),
            carrier,
            WATCHED,
        );
        Duo {
            wire,
            host: Phone::new(host, seed + 1, 1.0 / 60.0),
            // Never quite in step with the host.
            guest: Phone::new(join, seed + 2, 1.0 / 61.7),
            check: |_| {},
        }
    }

    /// Let time pass, a millisecond at a time.
    pub fn pass(&mut self, seconds: f64) {
        self.pass_until(seconds, |_| false);
    }

    /// Returns true if it happened in time.
    pub fn pass_until(&mut self, seconds: f64, done: impl Fn(&Duo) -> bool) -> bool {
        for _ in 0..(seconds * 1000.0).round() as u64 {
            let now = {
                let mut net = self.wire.net();
                net.now += 0.001;
                net.now
            };
            let mut framed = false;
            if now >= self.host.next {
                self.host.next = now.max(self.host.next + self.host.frame);
                self.host.frame(now);
                framed = true;
            }
            if now >= self.guest.next {
                self.guest.next = now.max(self.guest.next + self.guest.frame);
                self.guest.frame(now);
                (self.check)(self.guest.world());
                framed = true;
            }
            if framed && done(self) {
                return true;
            }
        }
        false
    }

    pub fn both(&self, phase: fn(&Phase) -> bool) -> bool {
        phase(&self.host.phase()) && phase(&self.guest.phase())
    }

    /// From nothing to a run in progress.
    pub fn play(&mut self) {
        assert!(
            self.pass_until(5.0, |d| d.guest.phase() == Phase::Lobby),
            "the guest gets in"
        );
        self.host.session.set_ready(true);
        self.guest.session.set_ready(true);
        assert!(
            self.pass_until(6.0, |d| d.both(|p| *p == Phase::Playing)),
            "the run starts"
        );
    }
}

const NAMES: [&str; 6] = ["Heron", "Otter", "Crane", "Badger", "Swift", "Marten"];
/// Never quite in step with the host, nor with each other.
const FRAMES: [f64; 6] = [60.0, 61.7, 58.9, 60.6, 59.3, 62.1];

/// A host and any number of guests. `phones[0]` is the host.
pub struct Party {
    pub wire: Wire,
    pub phones: Vec<Phone>,
    seed: u64,
    /// Called for each guest's world after each of its frames.
    pub check: fn(&World),
}

impl Party {
    /// So many phones, every one of them already in the lobby, seated in the order of their numbers.
    pub fn new(phones: usize, seed: u64, weather: Weather, config: RunConfig) -> Party {
        let wire = Wire::new(seed, weather);
        let host = Session::host_with(
            guest(NAMES[0], 0),
            config,
            Some(wire.listener()),
            Carrier::Wifi,
            WATCHED,
        );
        let mut party = Party {
            wire,
            phones: vec![Phone::new(host, seed + 1, 1.0 / FRAMES[0])],
            seed,
            check: |_| {},
        };
        for i in 1..phones {
            party.knock();
            assert!(
                party.pass_until(5.0, |p| p.phones[i].phase() == Phase::Lobby),
                "phone {i} gets in: {:?}",
                party.phones[i].phase()
            );
        }
        // Everybody has heard of everybody.
        party.pass(0.6);
        party
    }

    /// One more phone wants in.
    pub fn knock(&mut self) -> usize {
        let i = self.phones.len();
        self.phones.push(self.phone(i, NAMES[i]));
        i
    }

    pub fn phone(&self, i: usize, name: &str) -> Phone {
        let join = Session::join_with(
            guest(name, i as u8),
            guest(NAMES[0], 0),
            self.wire.dialler_as(i),
            Carrier::Wifi,
            WATCHED,
        );
        let mut phone = Phone::new(join, self.seed + 1 + i as u64, 1.0 / FRAMES[i]);
        phone.last = self.wire.net().now;
        phone.crest = i as u8;
        phone
    }

    pub fn pass(&mut self, seconds: f64) {
        self.pass_until(seconds, |_| false);
    }

    /// Returns true if it happened in time.
    pub fn pass_until(&mut self, seconds: f64, done: impl Fn(&Party) -> bool) -> bool {
        for _ in 0..(seconds * 1000.0).round() as u64 {
            let now = {
                let mut net = self.wire.net();
                net.now += 0.001;
                net.now
            };
            let mut framed = false;
            for (i, phone) in self.phones.iter_mut().enumerate() {
                if now >= phone.next {
                    phone.next = now.max(phone.next + phone.frame);
                    phone.frame(now);
                    if i > 0 {
                        (self.check)(phone.world());
                    }
                    framed = true;
                }
            }
            if framed && done(self) {
                return true;
            }
        }
        false
    }

    pub fn phases(&self) -> Vec<Phase> {
        self.phones.iter().map(Phone::phase).collect()
    }

    pub fn all(&self, phase: fn(&Phase) -> bool) -> bool {
        self.phones.iter().all(|p| phase(&p.phase()))
    }

    pub fn all_ready(&mut self) {
        self.phones
            .iter_mut()
            .for_each(|p| p.session.set_ready(true));
    }

    /// From the lobby to a run in progress.
    pub fn play(&mut self) {
        self.all_ready();
        assert!(
            self.pass_until(6.0, |p| p.all(|p| *p == Phase::Playing)),
            "the run starts: {:?}",
            self.phases()
        );
    }

    /// Who this phone thinks is in the room.
    pub fn names(&self, phone: usize) -> Vec<String> {
        let seats = &self.phones[phone].session.view().seats;
        seats.iter().map(|s| s.guest.name.clone()).collect()
    }
}

/// Whether this packet is one of the host's. Everything without a header is.
pub fn from_host(packet: &[u8]) -> bool {
    packet[0] != MAGIC || packet[15] & 0x20 != 0
}

/// The first packet of a connection, as anybody can make it.
pub fn first_packet(session: u32, hello: Hello) -> Vec<u8> {
    let mut channel = Channel::new(session, false, 0.0);
    channel.push(control(&ToHost::Hello(hello)));
    channel.packets(0.0, Vec::new(), true).remove(0)
}

/// A guest made by hand. It knocks as an honest one does, and once it has a seat it says what it likes.
pub struct Crow {
    pub wire: Wire,
    pub link: Box<dyn Link>,
    pub channel: Channel,
    pub hello: Hello,
    /// What it signs its hello with.
    pub token: Option<Token>,
    /// Repeats the number it is given.
    pub echoes: bool,
    pub seated: bool,
    pub refused: Option<Option<Closed>>,
    /// Bytes sent and received.
    pub traffic: [usize; 2],
}

impl Crow {
    /// Knocks from this phone's address, as somebody nobody knows.
    pub fn new(wire: &Wire, phone: usize, join: u64) -> Crow {
        let hello = Hello {
            guest: guest("Crow", 7),
            back: None,
            join,
            attempt: 0,
            gave_up: false,
            echo: None,
            proof: None,
        };
        Crow::with(wire, phone, hello)
    }

    pub fn with(wire: &Wire, phone: usize, hello: Hello) -> Crow {
        Crow {
            wire: wire.clone(),
            link: wire.dial_as(phone).unwrap(),
            channel: Channel::new(0, false, 0.0),
            hello,
            token: None,
            echoes: true,
            seated: false,
            refused: None,
            traffic: [0; 2],
        }
    }

    pub fn knock(&mut self) {
        self.starts_over();
        self.speak();
    }

    /// Has a hello ready, to go out with whatever else it says before it speaks.
    pub fn starts_over(&mut self) {
        self.hello.attempt += 1;
        let session = (self.hello.join as u32) << 8 | self.hello.attempt & 0xff;
        self.channel = Channel::new(session, false, self.wire.net().now);
        let signed = |token| self.hello.signed(&token, session);
        self.hello.proof = self.token.map(signed);
        self.says(ToHost::Hello(self.hello.clone()));
    }

    pub fn says(&mut self, message: ToHost) {
        self.channel.push(control(&message));
    }

    pub fn speak(&mut self) {
        let now = self.wire.net().now;
        for packet in self.channel.packets(now, Vec::new(), true) {
            self.traffic[0] += packet.len();
            self.link.send(&packet);
        }
    }

    /// Takes in what has come and confirms it, so that the host has no reason to drop it.
    pub fn hears(&mut self) {
        let now = self.wire.net().now;
        while let Some(packet) = self.link.recv() {
            self.traffic[1] += packet.len();
            if let Some((_, number)) = read_challenge(&packet) {
                if self.echoes && self.hello.echo != Some(number) {
                    self.hello.echo = Some(number);
                    self.knock();
                }
            } else if let Some((_, why)) = read_refusal(&packet) {
                self.refused = Some(why);
            }
            self.channel.receive(now, &packet);
            while let Some(message) = self.channel.pop() {
                let message = read_message::<ToGuest>(&message);
                if let Some(Message::Control(ToGuest::Welcome { room, token })) = message {
                    self.seated = true;
                    self.hello.back = Some(room);
                    self.token = token.or(self.token);
                }
            }
        }
        if self.seated {
            self.speak();
        }
    }

    pub fn lives(&mut self, party: &mut Party, seconds: f64) {
        for _ in 0..(seconds * 50.0) as u32 {
            self.hears();
            party.pass(0.02);
        }
    }

    /// Joins the room and is ready.
    pub fn joins(party: &mut Party, join: u64) -> Crow {
        let mut crow = Crow::new(&party.wire, 8, join);
        crow.knock();
        crow.lives(party, 0.6);
        assert!(crow.seated, "{:?}", crow.refused);
        crow.says(ToHost::Ready(true));
        crow
    }
}
