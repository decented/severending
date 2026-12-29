//! What is told of a piece, all of it in whole numbers, and how to tell it in few bits: in full, or as what is different from what the other phone
//! already has. A piece that lies there, or walks on the way it did, takes a single bit.
//!
//! Reading treats its input as hostile: it never panics, never trusts a number to be in its range, and gives `None` for what makes no sense.

use crate::numbers::{
    attack_number, attack_of, kind_number, kind_of, parts_number, parts_of, state_number, state_of,
    State, ATTACK, KIND, PARTS, STATE,
};
use crate::wire::{BitReader, BitWriter};
use glam::Vec2;
use sev_sim::cut::shape_of;
use sev_sim::mind::ticks_left;
use sev_sim::tune::GRAVITY;
use sev_sim::{
    AttackKind, Circle, Mind, Parts, Piece, PieceId, Way, World, ZombieKind, DT, MAX_PLAYERS,
};
use std::f32::consts::TAU;

/// Steps to the metre, and bits with the sign: 64 m either way.
const PLACE: (f32, u32) = (256.0, 15);
/// Steps to the metre a second, and bits with the sign.
const SPEED: (f32, u32) = (10.0, 8);
const HEIGHT: (f32, u32) = (64.0, 9);
const ANGLE: u32 = 9;
const PHASE: u32 = 6;
/// Half the width of a way, and the radius of a circle.
const HALF: (f32, u32) = (64.0, 8);
const RADIUS: (f32, u32) = (64.0, 9);
/// When something announced begins or lands, from the tick it is told in: 17 seconds either way.
const WHEN: u32 = 11;
/// Ticks a way is run in, less one.
const RUN: u32 = 9;
/// The bits of a small difference, and of two that are not so small. Whatever is further off is told in full. The widths are the cheapest for the
/// crowds of the tests, with four to twelve ticks from one snapshot to the next: `the_widths_fit_what_occurs` prints how often each is used.
type Off = [u32; 3];
const PLACE_OFF: Off = [5, 7, 10];
const SPEED_OFF: Off = [3, 5, 6];
const HEIGHT_OFF: Off = [3, 6, 8];
const TURN_OFF: Off = [5, 7, 9];

/// A checksum in sixteen bits, in whole numbers and so the same on every phone. It finds what has drifted apart, not what somebody has made to fit.
#[derive(Default)]
pub struct Sum(u32);

impl Sum {
    fn add(&mut self, word: u32) {
        let word = word.wrapping_mul(0xcc9e_2d51).rotate_left(15);
        let all = self.0 ^ word.wrapping_mul(0x1b87_3593);
        self.0 = all
            .rotate_left(13)
            .wrapping_mul(5)
            .wrapping_add(0xe654_6b64);
    }

    pub fn end(self) -> u16 {
        let all = (self.0 ^ self.0 >> 16).wrapping_mul(0x85eb_ca6b);
        let all = (all ^ all >> 13).wrapping_mul(0xc2b2_ae35);
        (all ^ all >> 16) as u16
    }
}

/// The way of a charge or a hop, as announced.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Lane {
    /// The first `count`, two to five, are in use. The others are zero.
    points: [[i32; 2]; 5],
    count: u32,
    half: u32,
    from: u32,
    ticks: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Ring {
    at: [i32; 2],
    radius: u32,
    lands: u32,
}

/// What a piece is doing. Times are ticks of the host's clock and so stay the same as long as it does it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Doing {
    state: State,
    /// The tick in which its time was zero. Zero for what has no time.
    since: u32,
    /// How long it takes, in ticks, rounded. Zero for what has no end of its own.
    total: u32,
    /// The rules count in fractions of a second and may take one tick more than that. Told for what is announced.
    more: bool,
    /// Of a wind-up and of a strike, and where it is aimed.
    attack: Option<(AttackKind, i32)>,
    by: PieceId,
}

/// An attack as it was told.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Attack {
    pub kind: AttackKind,
    /// It strikes. Else it winds up.
    pub strikes: bool,
    /// The tick in which that began, and the one in which it ends: to the tick, as the rules count.
    pub since: u32,
    pub ends: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Record {
    pub id: PieceId,
    origin: PieceId,
    kind: ZombieKind,
    legs: ZombieKind,
    parts: Parts,
    target: u32,
    phase: u32,
    pos: [i32; 2],
    vel: [i32; 2],
    y: i32,
    vy: i32,
    yaw: i32,
    doing: Doing,
    lane: Option<Box<Lane>>,
    ring: Option<Box<Ring>>,
    /// Where it announced its blow, if it winds up without a lane and a ring and has been moved from there: see [`Record::may_be_off`].
    place: Option<[i32; 2]>,
}

/// As a whole number of steps with a sign, as near as its bits allow. What is not a number becomes zero.
fn signed(value: f32, (steps, bits): (f32, u32)) -> i32 {
    let limit = (1i32 << (bits - 1)) - 1;
    ((value * steps).round() as i32).clamp(-limit, limit)
}

fn unsigned(value: f32, (steps, bits): (f32, u32)) -> u32 {
    ((value * steps).round() as u32).min((1 << bits) - 1)
}

fn turned(angle: f32) -> i32 {
    let turns = if angle.is_finite() { angle / TAU } else { 0.0 };
    let steps = (1 << ANGLE) as f32;
    (turns.rem_euclid(1.0) * steps).round() as i32 & ((1 << ANGLE) - 1)
}

/// Between minus pi and pi.
fn angle(steps: i32) -> f32 {
    let half = 1 << (ANGLE - 1);
    let whole = 1 << ANGLE;
    let steps = if steps > half { steps - whole } else { steps };
    steps as f32 / whole as f32 * TAU
}

fn ticks(secs: f32) -> u32 {
    (secs / DT).round() as u32
}

fn secs(ticks: u32) -> f32 {
    ticks as f32 / 60.0
}

fn place(v: Vec2) -> [i32; 2] {
    [signed(v.x, PLACE), signed(v.y, PLACE)]
}

fn metres(p: [i32; 2]) -> Vec2 {
    Vec2::new(p[0] as f32, p[1] as f32) / PLACE.0
}

impl Doing {
    fn of(p: &Piece, tick: u32) -> Doing {
        let (t, total) = match p.mind {
            Mind::Roam | Mind::Held { .. } => (None, 0.0),
            Mind::Arrive { t } | Mind::Drum { t } => (Some(t), 0.0),
            Mind::Tumble { t, total }
            | Mind::Tripped { t, total }
            | Mind::WindUp { t, total, .. }
            | Mind::Strike { t, total, .. }
            | Mind::Recover { t, total }
            | Mind::Away { t, total }
            | Mind::Thrown { t, total } => (Some(t), total),
        };
        let (since, total) = (
            t.map_or(0, |t| tick.wrapping_sub(ticks(t))),
            if asks(State::of(&p.mind, false)).total {
                ticks(total).clamp(1, TOTAL_MOST)
            } else {
                0
            },
        );
        let end = since.wrapping_add(total);
        Doing {
            state: State::of(&p.mind, p.homeward),
            since,
            total,
            more: ticks_left(&p.mind).is_some_and(|n| tick.wrapping_add(n) == end.wrapping_add(1)),
            attack: match p.mind {
                Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } => {
                    Some((attack, turned(p.aim)))
                }
                _ => None,
            },
            by: if let Mind::Held { by } = p.mind {
                by
            } else {
                0
            },
        }
    }

    fn mind(&self, tick: u32) -> Mind {
        let age = tick.wrapping_sub(self.since);
        let timed = asks(self.state).total;
        let t = secs(if timed { age.min(self.total) } else { age });
        let total = secs(self.total);
        // `attack` goes with these two states and no other: see `read`.
        let attack = self.attack.map_or(AttackKind::Swat, |a| a.0);
        match self.state {
            State::Arrive => Mind::Arrive { t },
            State::Roam | State::Homeward => Mind::Roam,
            State::Tumble => Mind::Tumble { t, total },
            State::Tripped => Mind::Tripped { t, total },
            State::WindUp => Mind::WindUp { attack, t, total },
            State::Strike => Mind::Strike { attack, t, total },
            State::Recover => Mind::Recover { t, total },
            State::Held => Mind::Held { by: self.by },
            State::Drum => Mind::Drum { t },
            State::Away => Mind::Away { t, total },
            State::Thrown => Mind::Thrown { t, total },
        }
    }

    fn write(&self, w: &mut BitWriter, tick: u32) {
        w.put(state_number(self.state), STATE);
        let what = asks(self.state);
        if let (true, Some((attack, aim))) = (what.attack, self.attack) {
            w.put(attack_number(attack), ATTACK);
            w.put(aim as u32, ANGLE);
        }
        if what.time {
            w.var(tick.wrapping_sub(self.since));
        }
        if what.total {
            w.var(self.total);
        }
        if what.attack {
            w.flag(self.more);
        }
        if what.by {
            w.var(self.by);
        }
    }

    fn read(r: &mut BitReader, tick: u32) -> Option<Doing> {
        let state = state_of(r.get(STATE)?)?;
        let what = asks(state);
        let attack = if what.attack {
            Some((attack_of(r.get(ATTACK)?)?, r.get(ANGLE)? as i32))
        } else {
            None
        };
        let since = if what.time {
            tick.wrapping_sub(r.var()?)
        } else {
            0
        };
        // Whoever draws it divides by it.
        let total = if what.total {
            r.var().filter(|t| (1..=TOTAL_MOST).contains(t))?
        } else {
            0
        };
        Some(Doing {
            state,
            since,
            total,
            more: what.attack && r.flag()?,
            attack,
            by: if what.by { r.var()? } else { 0 },
        })
    }
}

/// The longest that anything timed may take: a minute. Nothing in the rules comes near.
const TOTAL_MOST: u32 = 3600;

/// What is told of a state besides its number.
struct Asks {
    attack: bool,
    time: bool,
    total: bool,
    by: bool,
}

fn asks(state: State) -> Asks {
    let (attack, time, total, by) = match state {
        State::Roam | State::Homeward => (false, false, false, false),
        State::Held => (false, false, false, true),
        State::Arrive | State::Drum => (false, true, false, false),
        State::Tumble | State::Tripped | State::Recover | State::Away | State::Thrown => {
            (false, true, true, false)
        }
        State::WindUp | State::Strike => (true, true, true, false),
    };
    Asks {
        attack,
        time,
        total,
        by,
    }
}

/// A tick somewhere around `tick`, in [`WHEN`] bits.
fn write_when(w: &mut BitWriter, when: u32, tick: u32) {
    w.signed(when.wrapping_sub(tick) as i32, WHEN);
}

fn read_when(r: &mut BitReader, tick: u32) -> Option<u32> {
    tick.checked_add_signed(r.signed(WHEN)?)
}

/// A tick as near to `when` as can be told.
fn tellable(when: u32, tick: u32) -> u32 {
    let most = (1i64 << (WHEN - 1)) - 1;
    let off = (when as i64 - tick as i64).clamp(-most, most);
    (tick as i64 + off).clamp(0, u32::MAX as i64) as u32
}

impl Lane {
    /// `None` for a way that leads nowhere: it has no two points or no time.
    fn of(way: &Way, tick: u32) -> Option<Lane> {
        let count = (way.count as usize).min(way.points.len());
        if count < 2 || way.ticks == 0 {
            return None;
        }
        let mut points = [[0; 2]; 5];
        for (to, from) in points.iter_mut().zip(&way.points[..count]) {
            *to = place(*from);
        }
        Some(Lane {
            points,
            count: count as u32,
            half: unsigned(way.half, HALF).max(1),
            from: tellable(way.from, tick),
            ticks: (way.ticks as u32).min(1 << RUN),
        })
    }

    fn way(&self, piece: PieceId) -> Way {
        Way {
            piece,
            points: self.points.map(metres),
            count: self.count as u8,
            half: self.half as f32 / HALF.0,
            from: self.from,
            ticks: self.ticks as u16,
        }
    }

    fn write(&self, w: &mut BitWriter, tick: u32) {
        w.put(self.count - 2, 2);
        for point in &self.points[..self.count as usize] {
            point.iter().for_each(|&v| w.signed(v, PLACE.1));
        }
        w.put(self.half, HALF.1);
        write_when(w, self.from, tick);
        w.put(self.ticks - 1, RUN);
    }

    fn read(r: &mut BitReader, tick: u32) -> Option<Lane> {
        let count = r.get(2)? + 2;
        let mut points = [[0; 2]; 5];
        for point in points.iter_mut().take(count as usize) {
            *point = [r.signed(PLACE.1)?, r.signed(PLACE.1)?];
        }
        Some(Lane {
            points,
            count,
            half: r.get(HALF.1).filter(|h| *h > 0)?,
            from: read_when(r, tick)?,
            ticks: r.get(RUN)? + 1,
        })
    }
}

impl Ring {
    fn of(circle: &Circle, tick: u32) -> Ring {
        Ring {
            at: place(circle.at),
            radius: unsigned(circle.radius, RADIUS).max(1),
            lands: tellable(circle.lands, tick),
        }
    }

    fn circle(&self, piece: PieceId) -> Circle {
        Circle {
            piece,
            at: metres(self.at),
            radius: self.radius as f32 / RADIUS.0,
            lands: self.lands,
        }
    }

    fn write(&self, w: &mut BitWriter, tick: u32) {
        self.at.iter().for_each(|&v| w.signed(v, PLACE.1));
        w.put(self.radius, RADIUS.1);
        write_when(w, self.lands, tick);
    }

    fn read(r: &mut BitReader, tick: u32) -> Option<Ring> {
        Some(Ring {
            at: [r.signed(PLACE.1)?, r.signed(PLACE.1)?],
            radius: r.get(RADIUS.1).filter(|n| *n > 0)?,
            lands: read_when(r, tick)?,
        })
    }
}

/// Numbers near to what was foreseen take the bits of one of the classes, the first that fits; any others are told as they are.
fn write_near<const N: usize>(
    w: &mut BitWriter,
    now: [i32; N],
    foreseen: [i32; N],
    off: Off,
    full: u32,
) {
    let fits = |bits: u32| {
        let limit = 1 << (bits - 1);
        (0..N).all(|i| (-limit..limit).contains(&(now[i] - foreseen[i])))
    };
    let class = off.iter().position(|&bits| fits(bits));
    // 0, 10, 110, and 111 for in full.
    let (number, bits) = [(0b0, 1), (0b01, 2), (0b011, 3), (0b111, 3)][class.unwrap_or(off.len())];
    w.put(number, bits);
    for i in 0..N {
        match class {
            Some(c) => w.signed(now[i] - foreseen[i], off[c]),
            None => w.signed(now[i], full),
        }
    }
}

fn read_near<const N: usize>(
    r: &mut BitReader,
    foreseen: [i32; N],
    off: Off,
    full: u32,
) -> Option<[i32; N]> {
    let mut class = Some(0);
    while r.flag()? {
        class = class.map(|c| c + 1).filter(|c| *c < off.len());
        if class.is_none() {
            break;
        }
    }
    let limit = (1 << (full - 1)) - 1;
    let mut now = foreseen;
    for v in &mut now {
        *v = match class {
            Some(c) => *v + r.signed(off[c])?,
            None => r.signed(full)?,
        };
        if !(-limit..=limit).contains(v) {
            return None;
        }
    }
    Some(now)
}

/// Rounded to the nearest, the same on every phone.
fn div(a: i64, b: i64) -> i64 {
    (2 * a + b).div_euclid(2 * b)
}

impl Record {
    pub fn of(p: &Piece, tick: u32) -> Record {
        Record {
            id: p.id,
            origin: p.origin,
            kind: p.kind,
            legs: p.legs,
            parts: p.parts.tidy(),
            target: (p.target as u32).min(MAX_PLAYERS as u32 - 1),
            phase: unsigned(p.phase, (63.0, PHASE)),
            pos: place(p.pos),
            vel: [signed(p.vel.x, SPEED), signed(p.vel.y, SPEED)],
            y: unsigned(p.y, HEIGHT) as i32,
            vy: signed(p.vy, SPEED),
            yaw: turned(p.yaw),
            doing: Doing::of(p, tick),
            lane: None,
            ring: None,
            place: None,
        }
    }

    pub fn piece(&self, tick: u32) -> Piece {
        let yaw = angle(self.yaw);
        Piece {
            id: self.id,
            origin: self.origin,
            kind: self.kind,
            legs: self.legs,
            shape: shape_of(self.parts),
            parts: self.parts,
            pos: metres(self.pos),
            y: self.y as f32 / HEIGHT.0,
            vel: Vec2::new(self.vel[0] as f32, self.vel[1] as f32) / SPEED.0,
            vy: self.vy as f32 / SPEED.0,
            yaw,
            mind: self.doing.mind(tick),
            aim: self.doing.attack.map_or(yaw, |a| angle(a.1)),
            target: self.target as u8,
            phase: self.phase as f32 / 63.0,
            born_swing: 0,
            timer: 0.0,
            timer2: 0.0,
            homeward: self.doing.state == State::Homeward,
        }
    }

    /// Every number there is of it goes into the checksum. They are all named, so that none that is added later is left out.
    pub fn count_into(&self, sum: &mut Sum) {
        let Record {
            id,
            origin,
            kind,
            legs,
            parts,
            target,
            phase,
            pos,
            vel,
            y,
            vy,
            yaw,
            doing,
            lane,
            ring,
            place,
        } = self;
        let Doing {
            state,
            since,
            total,
            more,
            attack,
            by,
        } = doing;
        let kinds = kind_number(*kind) | kind_number(*legs) << 8;
        let marks =
            lane.is_some() as u32 | (ring.is_some() as u32) << 1 | (place.is_some() as u32) << 2;
        let does = state_number(*state) | (*more as u32) << 8 | marks << 16;
        let aims = attack.map_or(0, |(a, aim)| (attack_number(a) + 1) << 16 | aim as u32);
        let (x, z) = (pos[0] as u32, pos[1] as u32);
        let speed = (vel[0] as u32 & 0xffff) | (vel[1] as u32) << 16;
        let height = (*y as u32 & 0xffff) | (*vy as u32) << 16;
        let looks = parts.0 as u32 | target << 16 | phase << 24;
        for word in [*id, *origin, kinds, looks, x, z, speed, height] {
            sum.add(word);
        }
        for word in [*yaw as u32, does, *since, *total, aims, *by] {
            sum.add(word);
        }
        if let Some(lane) = lane {
            let Lane {
                points,
                count,
                half,
                from,
                ticks,
            } = &**lane;
            points.iter().flatten().for_each(|v| sum.add(*v as u32));
            [*count, *half, *from, *ticks]
                .iter()
                .for_each(|v| sum.add(*v));
        }
        if let Some(ring) = ring {
            let Ring { at, radius, lands } = &**ring;
            let all = [at[0] as u32, at[1] as u32, *radius, *lands];
            all.iter().for_each(|v| sum.add(*v));
        }
        if let Some(place) = place {
            place.iter().for_each(|v| sum.add(*v as u32));
        }
    }

    /// Whose it is and what.
    pub fn part_of(&self) -> (PieceId, Parts) {
        (self.origin, self.parts)
    }

    pub fn way(&self) -> Option<Way> {
        self.lane.as_ref().map(|l| l.way(self.id))
    }

    pub fn circle(&self) -> Option<Circle> {
        self.ring.as_ref().map(|r| r.circle(self.id))
    }

    /// Where it announced the blow it winds up to. That is where it stands, unless something else is told.
    pub fn place(&self) -> Option<Vec2> {
        let line = self.lane.as_ref().map(|l| l.points[0]);
        let circle = self.ring.as_ref().map(|r| r.at);
        let place = line.or(circle).or(self.place).unwrap_or(self.pos);
        (self.doing.state == State::WindUp).then(|| metres(place))
    }

    /// Only of these it is told whether they are off their place: a lane begins there, and a ring lies round it.
    fn may_be_off(&self) -> bool {
        self.doing.state == State::WindUp && self.lane.is_none() && self.ring.is_none()
    }

    pub fn attack(&self) -> Option<Attack> {
        let Doing {
            since, total, more, ..
        } = self.doing;
        Some(Attack {
            kind: self.doing.attack?.0,
            strikes: self.doing.state == State::Strike,
            since,
            ends: since.wrapping_add(total + more as u32),
        })
    }

    /// Where it would be after `ticks` more if it went on the way it does: straight on, and falling if it is in the air. The same numbers on both
    /// phones, so there is no fraction in it.
    pub fn onward(&self, ticks: u32) -> Record {
        let n = ticks as i64;
        let mut next = self.clone();
        let limit = (1i64 << (PLACE.1 - 1)) - 1;
        for i in 0..2 {
            let step = div(self.vel[i] as i64 * n * PLACE.0 as i64, 60 * SPEED.0 as i64);
            next.pos[i] = (self.pos[i] as i64 + step).clamp(-limit, limit) as i32;
        }
        if self.y != 0 || self.vy != 0 {
            let pull = GRAVITY as i64;
            let up = self.vy as i64 * n * HEIGHT.0 as i64 * 120 / SPEED.0 as i64;
            let y = self.y as i64 + div(up - pull * n * (n + 1) * HEIGHT.0 as i64, 7200);
            let vy = self.vy as i64 - div(pull * n * SPEED.0 as i64, 60);
            let limit = (1i64 << (SPEED.1 - 1)) - 1;
            (next.y, next.vy) = if y > 0 {
                (y.min((1 << HEIGHT.1) - 1) as i32, vy.max(-limit) as i32)
            } else {
                (0, 0)
            };
        }
        next
    }

    /// Everything. Ids count up from `prev`.
    pub fn write_full(&self, w: &mut BitWriter, prev: PieceId, tick: u32) {
        w.var(self.id.wrapping_sub(prev));
        self.write_looks(w);
        self.pos.iter().for_each(|&v| w.signed(v, PLACE.1));
        w.put(self.yaw as u32, ANGLE);
        let moving = self.vel != [0; 2];
        w.flag(moving);
        if moving {
            self.vel.iter().for_each(|&v| w.signed(v, SPEED.1));
        }
        let raised = self.y != 0 || self.vy != 0;
        w.flag(raised);
        if raised {
            w.put(self.y as u32, HEIGHT.1);
            w.signed(self.vy, SPEED.1);
        }
        self.doing.write(w, tick);
        self.write_marks(w, tick);
    }

    pub fn read_full(r: &mut BitReader, prev: PieceId, tick: u32) -> Option<Record> {
        let id = prev.wrapping_add(r.var()?);
        let mut record = Record {
            id,
            origin: id,
            kind: ZombieKind::Shuffler,
            legs: ZombieKind::Shuffler,
            parts: Parts::ALL,
            target: 0,
            phase: 0,
            pos: [0; 2],
            vel: [0; 2],
            y: 0,
            vy: 0,
            yaw: 0,
            doing: Doing {
                state: State::Roam,
                since: 0,
                total: 0,
                more: false,
                attack: None,
                by: 0,
            },
            lane: None,
            ring: None,
            place: None,
        };
        record.read_looks(r)?;
        record.pos = [r.signed(PLACE.1)?, r.signed(PLACE.1)?];
        record.yaw = r.get(ANGLE)? as i32;
        if r.flag()? {
            record.vel = [r.signed(SPEED.1)?, r.signed(SPEED.1)?];
        }
        if r.flag()? {
            (record.y, record.vy) = (r.get(HEIGHT.1)? as i32, r.signed(SPEED.1)?);
        }
        record.doing = Doing::read(r, tick)?;
        record.read_marks(r, tick)?;
        Some(record)
    }

    fn write_looks(&self, w: &mut BitWriter) {
        w.flag(self.origin == self.id);
        if self.origin != self.id {
            w.var(self.id.wrapping_sub(self.origin));
        }
        let (number, split) = parts_number(self.parts);
        w.put(number, PARTS);
        w.flag(split.is_some());
        if let Some(split) = split {
            w.put(split, 4);
        }
        w.put(kind_number(self.kind), KIND);
        w.flag(self.legs != self.kind);
        if self.legs != self.kind {
            w.put(kind_number(self.legs), KIND);
        }
        w.put(self.target, 2);
        w.put(self.phase, PHASE);
    }

    fn read_looks(&mut self, r: &mut BitReader) -> Option<()> {
        self.origin = if r.flag()? {
            self.id
        } else {
            self.id.wrapping_sub(r.var()?)
        };
        let number = r.get(PARTS)?;
        let split = if r.flag()? { Some(r.get(4)?) } else { None };
        self.parts = parts_of(number, split)?;
        self.kind = kind_of(r.get(KIND)?)?;
        self.legs = if r.flag()? {
            kind_of(r.get(KIND)?)?
        } else {
            self.kind
        };
        self.target = r.get(2)?;
        self.phase = r.get(PHASE)?;
        Some(())
    }

    fn same_looks(&self, other: &Record) -> bool {
        let looks = |r: &Record| (r.origin, r.parts, r.kind, r.legs, r.target, r.phase);
        looks(self) == looks(other)
    }

    fn write_marks(&self, w: &mut BitWriter, tick: u32) {
        w.flag(self.lane.is_some());
        if let Some(lane) = &self.lane {
            lane.write(w, tick);
        }
        w.flag(self.ring.is_some());
        if let Some(ring) = &self.ring {
            ring.write(w, tick);
        }
        if self.may_be_off() {
            w.flag(self.place.is_some());
            if let Some(place) = self.place {
                write_near(w, place, self.pos, PLACE_OFF, PLACE.1);
            }
        }
    }

    /// What it does and where it is have been read by then.
    fn read_marks(&mut self, r: &mut BitReader, tick: u32) -> Option<()> {
        self.lane = if r.flag()? {
            Some(Box::new(Lane::read(r, tick)?))
        } else {
            None
        };
        self.ring = if r.flag()? {
            Some(Box::new(Ring::read(r, tick)?))
        } else {
            None
        };
        self.place = if self.may_be_off() && r.flag()? {
            Some(read_near(r, self.pos, PLACE_OFF, PLACE.1)?)
        } else {
            None
        };
        Some(())
    }

    /// What has become of this piece in the `ticks` since the other phone had it: `now`, or nothing any more.
    pub fn write_since(&self, w: &mut BitWriter, now: Option<&Record>, tick: u32, ticks: u32) {
        let foreseen = self.onward(ticks);
        w.flag(now != Some(&foreseen));
        let Some(now) = now else {
            // Changed, but in none of the three ways there are.
            return w.put(0, 3);
        };
        if *now == foreseen {
            return;
        }
        let moved = (now.pos, now.vel) != (foreseen.pos, foreseen.vel);
        let turned = now.yaw != foreseen.yaw;
        let fell = (now.y, now.vy) != (foreseen.y, foreseen.vy);
        let does = now.doing != foreseen.doing;
        let looks = !now.same_looks(&foreseen);
        let marks =
            (&now.lane, &now.ring, now.place) != (&foreseen.lane, &foreseen.ring, foreseen.place);
        let other = fell || does || looks || marks;
        [moved, turned, other].iter().for_each(|&f| w.flag(f));
        if moved {
            write_near(w, now.pos, foreseen.pos, PLACE_OFF, PLACE.1);
            write_near(w, now.vel, foreseen.vel, SPEED_OFF, SPEED.1);
        }
        if turned {
            // The short way round. The furthest there is still fits in the bits of a whole turn.
            let half = 1 << (ANGLE - 1);
            let by = (now.yaw - foreseen.yaw + half).rem_euclid(1 << ANGLE) - half;
            write_near(w, [by], [0], TURN_OFF, ANGLE + 1);
        }
        if other {
            [fell, does, looks, marks].iter().for_each(|&f| w.flag(f));
            if fell {
                let (is, was) = ([now.y, now.vy], [foreseen.y, foreseen.vy]);
                write_near(w, is, was, HEIGHT_OFF, HEIGHT.1 + 1);
            }
            if does {
                now.doing.write(w, tick);
            }
            if looks {
                now.write_looks(w);
            }
            if marks {
                now.write_marks(w, tick);
            }
        }
    }

    /// `Some(None)` if it is gone.
    pub fn read_since(&self, r: &mut BitReader, tick: u32, ticks: u32) -> Option<Option<Record>> {
        let mut now = self.onward(ticks);
        if !r.flag()? {
            return Some(Some(now));
        }
        let (moved, turned, other) = (r.flag()?, r.flag()?, r.flag()?);
        if !(moved || turned || other) {
            return Some(None);
        }
        if moved {
            now.pos = read_near(r, now.pos, PLACE_OFF, PLACE.1)?;
            now.vel = read_near(r, now.vel, SPEED_OFF, SPEED.1)?;
        }
        if turned {
            let [by] = read_near(r, [0], TURN_OFF, ANGLE + 1)?;
            now.yaw = (now.yaw + by).rem_euclid(1 << ANGLE);
        }
        if other {
            let (fell, does, looks, marks) = (r.flag()?, r.flag()?, r.flag()?, r.flag()?);
            if fell {
                let [y, vy] = read_near(r, [now.y, now.vy], HEIGHT_OFF, HEIGHT.1 + 1)?;
                let limit = 1 << (SPEED.1 - 1);
                if !(0..1 << HEIGHT.1).contains(&y) || vy.abs() >= limit {
                    return None;
                }
                (now.y, now.vy) = (y, vy);
            }
            if does {
                now.doing = Doing::read(r, tick)?;
            }
            if looks {
                now.read_looks(r)?;
            }
            if marks {
                now.read_marks(r, tick)?;
            }
        }
        Some(Some(now))
    }
}

/// Everything there is to tell of the pieces of this world and of what they have announced, in the order of their ids.
pub fn records(world: &World) -> Vec<Record> {
    let tick = world.tick;
    let pieces = world.pieces.iter();
    let mut all: Vec<Record> = pieces.map(|p| Record::of(p, tick)).collect();
    all.sort_unstable_by_key(|r| r.id);
    // What was announced goes with whoever announced it, and so does its end.
    for way in &world.ways {
        if let Ok(i) = all.binary_search_by_key(&way.piece, |r| r.id) {
            all[i].lane = Lane::of(way, tick).map(Box::new);
        }
    }
    for circle in &world.circles {
        if let Ok(i) = all.binary_search_by_key(&circle.piece, |r| r.id) {
            all[i].ring = Some(Box::new(Ring::of(circle, tick)));
        }
    }
    for (piece, at) in &world.places {
        if let Ok(i) = all.binary_search_by_key(piece, |r| r.id) {
            all[i].place = all[i].may_be_off().then(|| place(*at));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::tests::busy_world;
    use crate::tests::made::Crowd;

    /// `now` as read by a phone that has `base`, and the bits that took.
    fn told(base: &Record, now: Option<&Record>, tick: u32, ticks: u32) -> (Option<Record>, usize) {
        let mut w = BitWriter::default();
        base.write_since(&mut w, now, tick, ticks);
        let mut r = BitReader::new(&w.bytes);
        let got = base.read_since(&mut r, tick, ticks);
        let got = got.expect("what is written can be read");
        assert!(r.is_done());
        (got, w.bits())
    }

    fn whole(now: &Record, prev: PieceId, tick: u32) -> (Record, usize) {
        let mut w = BitWriter::default();
        now.write_full(&mut w, prev, tick);
        let mut r = BitReader::new(&w.bytes);
        let got = Record::read_full(&mut r, prev, tick);
        assert!(r.is_done());
        (got.expect("what is written can be read"), w.bits())
    }

    fn announced(world: &mut World) {
        let tick = world.tick;
        for (i, p) in world.pieces.iter().enumerate().filter(|i| i.0 % 3 == 0) {
            let points = std::array::from_fn(|k| p.pos + Vec2::new(k as f32, -(i as f32) * 0.1));
            world.ways.push(Way {
                piece: p.id,
                points,
                count: 2 + (i % 4) as u8,
                half: 0.2 + i as f32 * 0.02,
                from: tick + 50 - i as u32,
                ticks: 1 + 5 * i as u16,
            });
        }
        for (i, p) in world.pieces.iter().enumerate().filter(|i| i.0 % 5 == 0) {
            world.circles.push(Circle {
                piece: p.id,
                at: -p.pos,
                radius: 0.5 + i as f32 * 0.05,
                lands: tick + i as u32,
            });
        }
        // Near by, further off, and as far as can be told: those who do not wind up have none.
        for (i, p) in world.pieces.iter().enumerate() {
            let off = [0.1, 0.4, 1.5, 200.0][i % 4];
            world.places.push((p.id, p.pos + Vec2::new(off, -off)));
        }
    }

    /// Anything can become anything else: what the other phone makes of it is the same to the last bit, whatever it had before.
    #[test]
    fn every_change_comes_through() {
        let mut world = busy_world(120);
        announced(&mut world);
        let all = records(&world);
        assert_eq!(all.iter().filter(|r| r.lane.is_some()).count(), 40);
        let off = all.iter().filter(|r| r.place.is_some());
        assert!(off.clone().count() > 3 && off.clone().all(Record::may_be_off));
        for (i, now) in all.iter().enumerate() {
            assert_eq!(&whole(now, now.id.wrapping_sub(1), world.tick).0, now);
            assert_eq!(&whole(now, now.id.wrapping_sub(90_000), world.tick).0, now);
            for (k, other) in all.iter().enumerate() {
                let base = Record {
                    id: now.id,
                    ..other.clone()
                };
                let ticks = 1 + ((i + k) % 90) as u32;
                let (got, _) = told(&base, Some(now), world.tick, ticks);
                assert_eq!(got.as_ref(), Some(now), "{base:?}");
            }
            assert_eq!(told(now, None, world.tick, 7), (None, 4));
        }
    }

    /// Whatever lies there costs a bit, and so does whatever walks straight on, falls freely or winds up on the spot.
    #[test]
    fn what_goes_on_as_it_did_takes_one_bit() {
        let mut world = busy_world(14);
        announced(&mut world);
        world.pieces.iter_mut().for_each(|p| p.vel = Vec2::ZERO);
        for p in world.pieces.iter_mut().filter(|p| p.id % 3 == 0) {
            p.vel = Vec2::new(3.0, -1.5);
        }
        (world.pieces[5].y, world.pieces[5].vy) = (1.0, 3.0);
        let before = records(&world);
        for ticks in 1..=12 {
            world.tick += 1;
            for p in &mut world.pieces {
                p.pos += p.vel * DT;
                match &mut p.mind {
                    Mind::Arrive { t }
                    | Mind::Tumble { t, .. }
                    | Mind::Tripped { t, .. }
                    | Mind::WindUp { t, .. }
                    | Mind::Strike { t, .. }
                    | Mind::Recover { t, .. } => *t += DT,
                    _ => {}
                }
                if p.y > 0.0 || p.vy != 0.0 {
                    p.vy -= GRAVITY * DT;
                    p.y = (p.y + p.vy * DT).max(0.0);
                    p.vy = if p.y > 0.0 { p.vy } else { 0.0 };
                }
            }
            for (was, now) in before.iter().zip(&records(&world)) {
                let (got, bits) = told(was, Some(now), world.tick, ticks);
                assert_eq!(got.as_ref(), Some(now));
                // Rounding moves it by a step now and then.
                assert!(bits == 1 || bits < 50, "{ticks}: {bits} for {now:?}");
                if now.vel == [0; 2] && now.y == 0 && was.y == 0 {
                    assert_eq!(bits, 1, "{ticks}: {now:?}");
                }
            }
        }
    }

    /// What was announced is told whole, and goes with the attack.
    #[test]
    fn ways_and_circles_come_and_go() {
        let mut world = busy_world(20);
        let before = records(&world);
        announced(&mut world);
        let after = records(&world);
        for (was, now) in before.iter().zip(&after) {
            let got = told(was, Some(now), world.tick, 0).0.unwrap();
            assert_eq!((got.way(), got.circle()), (now.way(), now.circle()));
            let own = world.ways.iter().find(|w| w.piece == now.id);
            assert_eq!(got.way().is_some(), own.is_some());
            if let (Some(way), Some(own)) = (got.way(), own) {
                assert_eq!(
                    (way.count, way.from, way.ticks),
                    (own.count, own.from, own.ticks)
                );
                assert!((way.half - own.half).abs() < 0.01);
                let points = own.points.iter().zip(&way.points).take(own.count as usize);
                for (a, b) in points {
                    assert!(a.distance(*b) < 0.004);
                }
            }
            if let Some(circle) = got.circle() {
                let own = world.circles.iter().find(|c| c.piece == now.id).unwrap();
                assert!(circle.lands == own.lands && circle.at.distance(own.at) < 0.004);
                assert!((circle.radius - own.radius).abs() < 0.01);
            }
            assert_eq!(told(now, Some(was), world.tick, 0).0.as_ref(), Some(was));
        }
        // Whoever is not there announces nothing, and a way that leads nowhere is none.
        let piece = world.ways[0].piece;
        world.ways[0].count = 1;
        world.ways[1].ticks = 0;
        world.ways[2].count = 200;
        world.ways[3].piece = 4_000;
        let told: Vec<Way> = records(&world).iter().filter_map(Record::way).collect();
        assert!(told
            .iter()
            .all(|w| w.piece != piece && w.piece != 4_000 && w.count >= 2));
        assert_eq!(told.len(), world.ways.len() - 3);
    }

    /// How far apart two snapshots are in bits, in a crowd as it occurs: this is where the widths above come from. And what a piece in the air costs
    /// as it is, against telling where it will come down: for that it would have to come down there.
    #[test]
    fn the_widths_fit_what_occurs() {
        for crowd in [Crowd::Real, Crowd::Worst] {
            for ticks in [4, 9, 12] {
                let (mut bits, mut n, mut one, mut near) = (0, 0, 0, [[0usize; 4]; 4]);
                let (mut flights, mut flown, mut astray) = (0, 0, Vec::new());
                let mut world = busy_world(0);
                for tick in (100..1400).step_by(37) {
                    world.tick = tick - ticks;
                    world.pieces.clone_from(&crowd.at(tick - ticks).0);
                    let before = records(&world);
                    world.tick = tick;
                    world.pieces.clone_from(&crowd.at(tick).0);
                    for now in &records(&world) {
                        let was = before.iter().find(|r| r.id == now.id);
                        let took = was.map_or_else(
                            || whole(now, now.id - 1, tick).1,
                            |was| told(was, Some(now), tick, ticks).1,
                        );
                        (bits, n, one) = (bits + took, n + 1, one + (took == 1) as usize);
                        let Some(was) = was else { continue };
                        let on = was.onward(ticks);
                        let most = |a: [i32; 2], b: [i32; 2]| {
                            (0..2).map(|i| (a[i] - b[i]).unsigned_abs()).max().unwrap()
                        };
                        let half = 1 << (ANGLE - 1);
                        let by = (now.yaw - on.yaw + half).rem_euclid(2 * half) - half;
                        let off = [
                            (most(now.pos, on.pos), PLACE_OFF),
                            (most(now.vel, on.vel), SPEED_OFF),
                            (by.unsigned_abs(), TURN_OFF),
                            (most([now.y, now.vy], [on.y, on.vy]), HEIGHT_OFF),
                        ];
                        for (class, (off, widths)) in near.iter_mut().zip(off) {
                            let class_of = widths.iter().position(|w| off < 1 << (w - 1));
                            class[class_of.unwrap_or(3)] += 1;
                        }
                        if was.y > 0 && now.y > 0 {
                            (flights, flown) = (flights + took, flown + 1);
                            astray.push(metres(now.pos).distance(metres(on.pos)));
                        }
                    }
                }
                astray.sort_by(f32::total_cmp);
                let at = |of: usize| astray.get(astray.len() * of / 100).copied().unwrap_or(0.0);
                println!(
                    "{crowd:?}, {ticks} ticks: {:.1} bits each, {:.0} of 100 take one; place, speed, turn, height by class {near:?}; in the air {:.1} bits, off a free flight by {:.2} m, nine in ten {:.2} m",
                    bits as f64 / n as f64,
                    100.0 * one as f64 / n as f64,
                    flights as f64 / flown.max(1) as f64,
                    at(50),
                    at(90)
                );
            }
        }
    }
}
