//! What travels in a packet: the header every packet starts with, the control messages, and the small helpers that pack numbers tightly.
//!
//! Everything here treats its input as hostile: reading never panics, never trusts a length and never yields a number that is not finite.

use crate::{Closed, Guest};
use glam::Vec2;
use serde::{Deserialize, Serialize};
use sev_sim::tune::BALANCE;
use sev_sim::{Action, Arena, Event, Place, RunConfig, Scenario, Score, Swing, MAX_PLAYERS};
use siphasher::sip128::SipHasher24;

/// First byte of every packet.
pub const MAGIC: u8 = 0x5e;
/// First byte of a refusal, the one packet whose layout never changes between versions.
pub const REFUSAL_MAGIC: u8 = 0xa1;
/// First byte of the number the host wants to see in a phone's next hello.
pub const CHALLENGE_MAGIC: u8 = 0xa2;
/// Two phones with the same number here have to have all of this in common. Raise it in every build for a phone in which any of it has changed:
/// - what is sent: this file, `snapshot.rs`, `record.rs`, `numbers.rs` and the sim's public types;
/// - what a guest works out from it and the host leaves out: `Record::onward`, with `tune::GRAVITY`, and `cut::shape_of`;
/// - what a guest reckons ahead by the rules: how a samurai moves, the arenas, the stalls and bells, and how long each attack takes.
///
/// A test in `tests/version.rs` notices the first two. Nothing notices the last: the host puts it right, but it jerks.
pub const PROTOCOL: u8 = 11;
pub const HEADER: usize = 16;
/// Most reliable messages one packet can carry.
pub const MAX_MESSAGES: usize = 31;
pub const MAX_NAME: usize = 16;

const HAS_LOSSY: u8 = 0x80;
const HAS_ACK: u8 = 0x40;
const FROM_HOST: u8 = 0x20;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Header {
    /// Made up by the guest for each attempt to connect, so packets of an earlier connection can never be mistaken for this one's.
    pub session: u32,
    pub seq: u16,
    /// Newest packet heard and a bit for each of the 32 before it.
    pub ack: Option<(u16, u32)>,
    /// Milliseconds between hearing that packet and sending this one.
    pub ack_delay: u8,
    pub from_host: bool,
    pub messages: u8,
    pub lossy: bool,
}

impl Header {
    pub fn write(&self, out: &mut Vec<u8>) {
        let (ack, bits) = self.ack.unwrap_or((0, 0));
        out.push(MAGIC);
        out.push(PROTOCOL);
        out.extend_from_slice(&self.session.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&ack.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.push(self.ack_delay);
        let mut flags = self.messages.min(MAX_MESSAGES as u8);
        flags |= if self.lossy { HAS_LOSSY } else { 0 };
        flags |= if self.ack.is_some() { HAS_ACK } else { 0 };
        flags |= if self.from_host { FROM_HOST } else { 0 };
        out.push(flags);
    }

    pub fn read(packet: &[u8]) -> Option<(Header, &[u8])> {
        let (head, rest) = packet.split_at_checked(HEADER)?;
        if head[0] != MAGIC || head[1] != PROTOCOL {
            return None;
        }
        let u16_at = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);
        let u32_at =
            |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        let flags = head[15];
        let header = Header {
            session: u32_at(2),
            seq: u16_at(6),
            ack: (flags & HAS_ACK != 0).then(|| (u16_at(8), u32_at(10))),
            ack_delay: head[14],
            from_host: flags & FROM_HOST != 0,
            messages: flags & MAX_MESSAGES as u8,
            lossy: flags & HAS_LOSSY != 0,
        };
        Some((header, rest))
    }
}

/// Session id and version of a packet from any version of the game.
pub fn peek(packet: &[u8]) -> Option<(u8, u32)> {
    match packet {
        [MAGIC, version, a, b, c, d, ..] => Some((*version, u32::from_le_bytes([*a, *b, *c, *d]))),
        _ => None,
    }
}

/// The host's answer to a phone it will not seat. Needs no memory of that phone, so strangers cost nothing. No reason means: not
/// now, but ask again. A run has begun or is about to, or a seat is held for somebody who may not come back.
pub fn refusal(session: u32, reason: Option<Closed>) -> Vec<u8> {
    let mut out = vec![REFUSAL_MAGIC, PROTOCOL];
    out.extend_from_slice(&session.to_le_bytes());
    out.push(match reason {
        Some(Closed::RoomFull) => 1,
        Some(Closed::WrongVersion) => 2,
        Some(Closed::Removed) => 4,
        None => 5,
        Some(_) => 3,
    });
    out
}

pub fn read_refusal(packet: &[u8]) -> Option<(u32, Option<Closed>)> {
    let [REFUSAL_MAGIC, _, a, b, c, d, reason] = packet else {
        return None;
    };
    let reason = match reason {
        1 => Some(Closed::RoomFull),
        2 => Some(Closed::WrongVersion),
        4 => Some(Closed::Removed),
        5 => None,
        _ => Some(Closed::HostLeft),
    };
    Some((u32::from_le_bytes([*a, *b, *c, *d]), reason))
}

/// The secret of a seat. The host sends it once, with the first welcome; after that the phone only ever proves that it knows it.
pub type Token = [u8; 16];
/// What the host asks a phone to repeat.
pub type Nonce = [u8; 16];

/// The number for this phone, wherever it says it is: whoever repeats it does get what is sent there. A keyed hash of the address and the
/// phone's join id, so that the host need not remember anybody it has given one.
pub fn number(secret: &[u8; 16], device: &str, join: u64) -> Nonce {
    let mut message = join.to_le_bytes().to_vec();
    message.extend_from_slice(device.as_bytes());
    SipHasher24::new_with_key(secret).hash(&message).as_bytes()
}

/// Host to a phone whose hello does not have its number in it. Shorter than any hello.
pub fn challenge(session: u32, number: &Nonce) -> Vec<u8> {
    let mut out = vec![CHALLENGE_MAGIC, PROTOCOL];
    out.extend_from_slice(&session.to_le_bytes());
    out.extend_from_slice(number);
    out
}

pub fn read_challenge(packet: &[u8]) -> Option<(u32, Nonce)> {
    let [CHALLENGE_MAGIC, PROTOCOL, a, b, c, d, number @ ..] = packet else {
        return None;
    };
    Some((
        u32::from_le_bytes([*a, *b, *c, *d]),
        number.try_into().ok()?,
    ))
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub guest: Guest,
    /// The room of an earlier welcome, when coming back. It takes a proof.
    pub back: Option<u64>,
    /// Made up once by the joining phone and kept across redials, so that a host that was stalled knows its own newcomer again.
    pub join: u64,
    /// Rises with every attempt, so neither a delayed old hello nor a copy of the last one does anything.
    pub attempt: u32,
    /// This phone has already called the run off.
    pub gave_up: bool,
    /// The last number the host has given this phone. Without it a hello gets nothing but the number.
    pub echo: Option<Nonce>,
    /// [`Hello::signed`] with the token, when coming back.
    pub proof: Option<[u8; 16]>,
}

impl Hello {
    /// Only whoever has the token can make this: SipHash-2-4, keyed with it, of the rest of the hello and the connection it opens.
    pub fn signed(&self, token: &Token, session: u32) -> [u8; 16] {
        let bare = Hello {
            proof: None,
            ..self.clone()
        };
        let message = postcard::to_extend(&bare, session.to_le_bytes().to_vec());
        SipHasher24::new_with_key(token)
            .hash(&message.unwrap_or_default())
            .as_bytes()
    }
}

/// Reliable messages from the guest.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum ToHost {
    Hello(Hello),
    Ready(bool),
    Pause,
    Resume,
    Again,
    Bye,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct SeatInfo {
    pub guest: Guest,
    pub ready: bool,
    pub again: bool,
    pub connected: bool,
    /// Not coming back to this run.
    pub gone: bool,
}

/// Where the room is, as the host sees it. Times are seconds left.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Stage {
    Lobby,
    Countdown(f32),
    Playing,
    Paused { by: u8 },
    Waiting { seat: u8, left: f32 },
    Resuming(f32),
    Results,
    Interrupted,
}

impl Stage {
    /// A run exists and has not ended.
    pub fn in_run(self) -> bool {
        matches!(
            self,
            Stage::Playing | Stage::Paused { .. } | Stage::Waiting { .. } | Stage::Resuming(_)
        )
    }

    /// Make a stage read from the network safe to use.
    fn checked(self) -> Stage {
        let secs = |s: f32| {
            if s.is_finite() {
                s.clamp(0.0, 10.0)
            } else {
                0.0
            }
        };
        match self {
            Stage::Countdown(s) => Stage::Countdown(secs(s)),
            Stage::Resuming(s) => Stage::Resuming(secs(s)),
            Stage::Waiting { seat, left } => Stage::Waiting {
                // The host does not wait for itself. Seat 0 is said here only, by a phone that is out of touch.
                seat: seat.clamp(1, MAX_PLAYERS as u8 - 1),
                left: secs(left),
            },
            Stage::Paused { by } => Stage::Paused {
                by: by.min(MAX_PLAYERS as u8 - 1),
            },
            other => other,
        }
    }
}

/// Reliable messages from the host.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum ToGuest {
    /// Always followed by a `Room`.
    Welcome {
        room: u64,
        /// Only in the first welcome to a seat.
        token: Option<Token>,
    },
    /// Who sits where. `you` is in the same message, so that a guest that moves down a seat never has one without the other.
    Room {
        seats: Vec<SeatInfo>,
        you: u8,
        config: RunConfig,
    },
    Stage {
        stage: Stage,
        /// Rises each time the simulation starts moving. Inputs carry it, so the ones made before a pause are not used after it.
        epoch: u8,
        /// The simulation's tick when this was sent.
        tick: u32,
        /// The last score all phones are known to have seen.
        agreed: Score,
    },
    Bye,
}

/// A reliable message is one of these. The first byte says which.
const CONTROL: u8 = 0;
const EVENTS: u8 = 1;
const SNAPSHOT: u8 = 2;
const SNAPSHOT_RESET: u8 = 3;

/// A decoded reliable message, still borrowing its bytes where it is large.
#[derive(Debug)]
pub enum Message<'a, C> {
    Control(C),
    Events(u32, Vec<Event>),
    /// One part of a snapshot. `true` means forget everything known about the run first.
    Snapshot(bool, &'a [u8]),
}

pub fn control<C: Serialize>(message: &C) -> Vec<u8> {
    postcard::to_extend(message, vec![CONTROL]).unwrap_or_default()
}

pub fn snapshot_message(reset: bool, part: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(part.len() + 1);
    out.push(if reset { SNAPSHOT_RESET } else { SNAPSHOT });
    out.extend_from_slice(part);
    out
}

/// Events of one tick, split so that no message grows past a comfortable size.
pub fn event_messages(tick: u32, events: &[Event]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    for event in events {
        let Ok(bytes) = postcard::to_stdvec(event) else {
            continue;
        };
        match out.last_mut() {
            Some(last) if last.len() + bytes.len() <= 500 => last.extend_from_slice(&bytes),
            _ => {
                let mut message = vec![EVENTS];
                message.extend_from_slice(&tick.to_le_bytes());
                message.extend_from_slice(&bytes);
                out.push(message);
            }
        }
    }
    out
}

pub fn read_message<'a, C: Deserialize<'a>>(bytes: &'a [u8]) -> Option<Message<'a, C>> {
    let (&kind, body) = bytes.split_first()?;
    match kind {
        CONTROL => postcard::from_bytes(body).ok().map(Message::Control),
        EVENTS => {
            let (tick, mut rest) = body.split_first_chunk::<4>()?;
            let mut events = Vec::new();
            while !rest.is_empty() {
                let (event, left) = postcard::take_from_bytes::<Event>(rest).ok()?;
                if event_is_sane(&event) {
                    events.push(event);
                }
                rest = left;
            }
            Some(Message::Events(u32::from_le_bytes(*tick), events))
        }
        SNAPSHOT => Some(Message::Snapshot(false, body)),
        SNAPSHOT_RESET => Some(Message::Snapshot(true, body)),
        _ => None,
    }
}

impl ToGuest {
    /// Make a message from the network safe to use. `None` if there is no sense in it.
    pub fn checked(self) -> Option<ToGuest> {
        Some(match self {
            ToGuest::Stage {
                stage,
                epoch,
                tick,
                agreed,
            } => ToGuest::Stage {
                stage: stage.checked(),
                epoch,
                tick,
                agreed,
            },
            ToGuest::Room {
                mut seats,
                you,
                config,
            } => {
                // Nobody can be asked to the try-out: it is for one player.
                if config.scenario == Scenario::Tryout {
                    return None;
                }
                // Seat 0 is the host's own.
                if !(2..=MAX_PLAYERS).contains(&seats.len())
                    || !(1..seats.len()).contains(&(you as usize))
                {
                    return None;
                }
                for seat in &mut seats {
                    seat.guest = clean_guest(&seat.guest);
                }
                let players = config.players.clamp(2, MAX_PLAYERS as u8);
                ToGuest::Room {
                    seats,
                    you,
                    config: RunConfig { players, ..config },
                }
            }
            other => other,
        })
    }
}

/// Whoever draws or plays an event will look things up by its numbers, so they must all point at something. Every kind is listed on purpose: a
/// new one has to be thought about here.
pub fn event_is_sane(event: &Event) -> bool {
    Place::ALL
        .iter()
        .any(|&place| event_fits(event, Arena::of(place)))
}

/// [`event_is_sane`] for the one place being played: what the event points at is there.
pub fn event_fits(event: &Event, arena: &Arena) -> bool {
    let someone = |player: u8| (player as usize) < MAX_PLAYERS;
    let passage = |i: u8| (i as usize) < arena.passages.len();
    match *event {
        Event::SwingStart { player, centre, .. } => someone(player) && centre.is_finite(),
        Event::Cut {
            player, at, dir, ..
        }
        | Event::Bat {
            player, at, dir, ..
        } => someone(player) && at.iter().all(|v| v.is_finite()) && dir.is_finite(),
        Event::Whiff { player }
        | Event::Jump { player }
        | Event::Land { player }
        | Event::Roll { player }
        | Event::Dodge { player, .. }
        | Event::Tripped { player, .. }
        | Event::Down { player }
        | Event::Ping { player }
        | Event::OfferEnter { player }
        | Event::OfferCross { player } => someone(player),
        Event::Hurt {
            player, balance, ..
        } => someone(player) && balance <= BALANCE,
        Event::Snag { player, barrier } => {
            someone(player) && (barrier as usize) < arena.barriers.len()
        }
        Event::RescueStart { fallen, by } | Event::Rescued { fallen, by } => {
            someone(fallen) && someone(by)
        }
        Event::RescueBroken { fallen } => someone(fallen),
        Event::Arrive { spawn, .. } => (spawn as usize) < arena.spawns.len(),
        Event::OfferOpen { passage: i, .. }
        | Event::OfferDone { passage: i }
        | Event::OfferClose { passage: i } => passage(i),
        Event::StallCut { player, stall } => {
            someone(player) && (stall as usize) < arena.stalls.len()
        }
        Event::StallDown { stall } | Event::StallUp { stall } => {
            (stall as usize) < arena.stalls.len()
        }
        // The first act starts with the run and is never announced.
        Event::Act { act } => act > 0 && (act as usize) < sev_sim::tune::ACTS.len(),
        Event::WindUp { .. } | Event::Strike { .. } | Event::Director(_) | Event::RunOver => true,
        Event::Beam { player, balance } => someone(player) && balance <= BALANCE,
        Event::Overboard { at, dir, .. } => at.iter().all(|v| v.is_finite()) && dir.is_finite(),
        Event::Crumbled { pos, .. } | Event::Slammed { pos, .. } | Event::CameDown { pos, .. } => {
            pos.is_finite()
        }
        Event::Flung { dir, .. } => dir.is_finite(),
        Event::Shoved { player, dir, .. } => someone(player) && dir.is_finite(),
        Event::Bumped {
            player, at, hard, ..
        } => someone(player) && at.is_finite() && hard.is_finite(),
        Event::BellStruck { player } | Event::BellHit { player } | Event::PlayerLeft { player } => {
            someone(player)
        }
        Event::Horn
        | Event::TunnelIn
        | Event::Picked { .. }
        | Event::Thrown { .. }
        | Event::Joined { .. }
        | Event::Drummed { .. }
        | Event::Homeward { .. }
        | Event::RamOver { .. } => true,
    }
}

/// Names come from other phones: no control or text-direction characters, at most 16 characters, never empty.
pub fn clean_guest(guest: &Guest) -> Guest {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x2069 | 0xfeff)
    };
    let name: String = guest
        .name
        .chars()
        .filter(|&c| !hidden(c))
        .take(MAX_NAME)
        .collect();
    let name = name.trim();
    Guest {
        name: if name.is_empty() {
            "Guest".into()
        } else {
            name.into()
        },
        crest: guest.crest,
    }
}

/// Movement as sent: the guest predicts with exactly the value the host will read.
pub fn pack_mv(mv: Vec2) -> [i8; 2] {
    let mv = if mv.is_finite() {
        mv.clamp_length_max(1.0)
    } else {
        Vec2::ZERO
    };
    [(mv.x * 127.0).round() as i8, (mv.y * 127.0).round() as i8]
}

pub fn unpack_mv(mv: [i8; 2]) -> Vec2 {
    (Vec2::new(mv[0] as f32, mv[1] as f32) / 127.0).clamp_length_max(1.0)
}

const SWINGS: [Swing; 6] = [
    Swing::Left,
    Swing::Right,
    Swing::UpLeft,
    Swing::UpRight,
    Swing::DownLeft,
    Swing::DownRight,
];

fn pack_action(action: Action) -> u8 {
    match action {
        Action::Slash(swing) => SWINGS.iter().position(|&s| s == swing).unwrap_or(0) as u8,
        Action::Spin { clockwise } => 6 + clockwise as u8,
        Action::Jump => 8,
        Action::Roll => 9,
        Action::Ping => 10,
    }
}

fn unpack_action(code: u8) -> Option<Action> {
    Some(match code {
        0..=5 => Action::Slash(SWINGS[code as usize]),
        6 | 7 => Action::Spin {
            clockwise: code == 7,
        },
        8 => Action::Jump,
        9 => Action::Roll,
        10 => Action::Ping,
        _ => return None,
    })
}

/// An action and the input it belongs to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NumberedAction {
    pub num: u32,
    pub seq: u32,
    pub action: Action,
}

/// How many inputs each packet repeats, and how many unconfirmed actions it can carry.
pub const REPEAT_INPUTS: usize = 10;
pub const REPEAT_ACTIONS: usize = 6;

/// The guest's lossy payload: its last few inputs and every action the host has not confirmed.
#[derive(Clone, PartialEq, Debug)]
pub struct Inputs {
    pub epoch: u8,
    /// Sequence number of the last entry of `mvs`; the others count down from it.
    pub newest: u32,
    pub mvs: Vec<[i8; 2]>,
    pub actions: Vec<NumberedAction>,
    /// The low half of the tick of the newest snapshot this phone has all of: what the next ones may be told as changes to. `None` if it has none that
    /// can be built on.
    pub have: Option<u16>,
}

/// Set in the byte of the counts if a [`Inputs::have`] follows it.
const HAS_SNAPSHOT: u8 = 0x80;

impl Inputs {
    pub fn write(&self) -> Vec<u8> {
        let mvs = &self.mvs[self.mvs.len().saturating_sub(REPEAT_INPUTS)..];
        let actions = &self.actions[..self.actions.len().min(REPEAT_ACTIONS)];
        let mut out = vec![self.epoch];
        out.extend_from_slice(&self.newest.to_le_bytes());
        let has = if self.have.is_some() { HAS_SNAPSHOT } else { 0 };
        out.push((mvs.len() | actions.len() << 4) as u8 | has);
        if let Some(have) = self.have {
            out.extend_from_slice(&have.to_le_bytes());
        }
        for mv in mvs {
            out.extend([mv[0] as u8, mv[1] as u8]);
        }
        for a in actions {
            out.extend_from_slice(&a.num.to_le_bytes());
            out.extend_from_slice(
                &(self.newest.wrapping_sub(a.seq).min(u16::MAX as u32) as u16).to_le_bytes(),
            );
            out.push(pack_action(a.action));
        }
        out
    }

    pub fn read(bytes: &[u8]) -> Option<Inputs> {
        let (head, mut rest) = bytes.split_at_checked(6)?;
        let newest = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
        let (mv_count, action_count) = ((head[5] & 15) as usize, (head[5] >> 4 & 7) as usize);
        let mut have = None;
        if head[5] & HAS_SNAPSHOT != 0 {
            let (tick, after) = rest.split_first_chunk::<2>()?;
            (have, rest) = (Some(u16::from_le_bytes(*tick)), after);
        }
        if mv_count > REPEAT_INPUTS
            || action_count > REPEAT_ACTIONS
            || rest.len() != mv_count * 2 + action_count * 7
        {
            return None;
        }
        let (mv_bytes, action_bytes) = rest.split_at(mv_count * 2);
        let mvs = mv_bytes
            .chunks_exact(2)
            .map(|b| [b[0] as i8, b[1] as i8])
            .collect();
        let actions = action_bytes
            .chunks_exact(7)
            .map(|b| {
                Some(NumberedAction {
                    num: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    seq: newest.checked_sub(u16::from_le_bytes([b[4], b[5]]) as u32)?,
                    action: unpack_action(b[6])?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Inputs {
            epoch: head[0],
            newest,
            mvs,
            actions,
            have,
        })
    }
}

/// Writes whole numbers of bits.
#[derive(Default)]
pub struct BitWriter {
    pub bytes: Vec<u8>,
    used: usize,
}

impl BitWriter {
    pub fn put(&mut self, value: u32, bits: u32) {
        for i in 0..bits {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let last = self.bytes.len() - 1;
            self.bytes[last] |= ((value >> i & 1) as u8) << (self.used % 8);
            self.used += 1;
        }
    }
    pub fn flag(&mut self, on: bool) {
        self.put(on as u32, 1);
    }
    /// Small numbers take few bits: groups of four with a continuation bit.
    pub fn var(&mut self, mut value: u32) {
        loop {
            self.put(value & 15, 4);
            value >>= 4;
            self.flag(value != 0);
            if value == 0 {
                return;
            }
        }
    }
    /// A number with a sign, that has to fit.
    pub fn signed(&mut self, value: i32, bits: u32) {
        debug_assert!((-(1 << (bits - 1))..1 << (bits - 1)).contains(&value));
        self.put(value as u32, bits);
    }
    /// How far it has got, to come back to if what follows does not fit.
    pub fn bits(&self) -> usize {
        self.used
    }
    pub fn back_to(&mut self, bits: usize) {
        self.used = bits;
        self.bytes.truncate(bits.div_ceil(8));
        if let (Some(last), true) = (self.bytes.last_mut(), !bits.is_multiple_of(8)) {
            *last &= (1 << (bits % 8)) - 1;
        }
    }
}

pub struct BitReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        BitReader { bytes, at: 0 }
    }
    pub fn get(&mut self, bits: u32) -> Option<u32> {
        let mut value = 0;
        for i in 0..bits {
            let byte = *self.bytes.get(self.at / 8)?;
            value |= ((byte >> (self.at % 8) & 1) as u32) << i;
            self.at += 1;
        }
        Some(value)
    }
    pub fn flag(&mut self) -> Option<bool> {
        Some(self.get(1)? != 0)
    }
    pub fn var(&mut self) -> Option<u32> {
        let mut value = 0u32;
        for group in 0..8 {
            value |= self.get(4)? << (group * 4);
            if !self.flag()? {
                return Some(value);
            }
        }
        None
    }
    pub fn signed(&mut self, bits: u32) -> Option<i32> {
        let shift = 32 - bits;
        Some((self.get(bits)? << shift) as i32 >> shift)
    }
    /// Go on with the next whole byte.
    pub fn next_byte(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }
    /// Nothing is left but what fills the last byte.
    pub fn is_done(&self) -> bool {
        self.at.div_ceil(8) >= self.bytes.len()
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("every supported system has a random source");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trips() {
        for ack in [None, Some((65535, 0x8000_0001))] {
            let h = Header {
                session: 0xdead_beef,
                seq: 40_000,
                ack,
                ack_delay: 9,
                from_host: true,
                messages: 31,
                lossy: true,
            };
            let mut out = Vec::new();
            h.write(&mut out);
            assert_eq!(out.len(), HEADER);
            assert_eq!(Header::read(&out), Some((h, &[][..])));
            assert_eq!(peek(&out), Some((PROTOCOL, h.session)));
            out[1] += 1;
            assert_eq!(Header::read(&out), None);
        }
        for why in [
            None,
            Some(Closed::RoomFull),
            Some(Closed::WrongVersion),
            Some(Closed::Removed),
        ] {
            assert_eq!(read_refusal(&refusal(7, why)), Some((7, why)));
        }
    }

    /// A proof is good for one hello on one connection: nothing in it can be changed.
    #[test]
    fn a_proof_covers_the_whole_hello() {
        let hello = Hello {
            guest: Guest {
                name: "Wren".into(),
                crest: 1,
            },
            back: Some(9),
            join: 5,
            attempt: 3,
            gave_up: false,
            echo: Some([1; 16]),
            proof: None,
        };
        let right = hello.signed(&[7; 16], 1);
        let sent = Hello {
            proof: Some(right),
            ..hello.clone()
        };
        assert_eq!(sent.signed(&[7; 16], 1), right);
        assert!(hello.signed(&[8; 16], 1) != right && hello.signed(&[7; 16], 2) != right);
        for other in [
            Hello {
                attempt: 4,
                ..hello.clone()
            },
            Hello {
                gave_up: true,
                ..hello.clone()
            },
            Hello {
                echo: None,
                ..hello.clone()
            },
        ] {
            assert_ne!(other.signed(&[7; 16], 1), right);
        }
        let numbers = [("a", 1), ("b", 1), ("a", 2)].map(|(d, j)| number(&[3; 16], d, j));
        assert!(numbers[0] != numbers[1] && numbers[0] != numbers[2]);
        // The shortest hello there can be still gets a shorter answer.
        let short = Hello {
            guest: Guest {
                name: String::new(),
                crest: 0,
            },
            back: None,
            join: 0,
            attempt: 0,
            gave_up: false,
            echo: None,
            proof: None,
        };
        let packet = HEADER + 4 + control(&ToHost::Hello(short)).len();
        assert!(challenge(1, &numbers[0]).len() < packet, "{packet}");
    }

    /// Version 10 and this one have nothing to say to each other, whichever of the two is hosting.
    #[test]
    fn the_version_before_is_refused() {
        assert_eq!(PROTOCOL, 11);
        let header = Header {
            session: 7,
            seq: 1,
            ack: None,
            ack_delay: 0,
            from_host: true,
            messages: 0,
            lossy: false,
        };
        let mut packet = Vec::new();
        header.write(&mut packet);
        packet[1] = 7;
        assert_eq!(Header::read(&packet), None);
        assert_eq!(peek(&packet), Some((7, 7)), "so that it can be told why");
        let mut other = challenge(7, &[1; 16]);
        other[1] = 7;
        assert_eq!(read_challenge(&other), None);
        let mut told = refusal(7, Some(Closed::WrongVersion));
        told[1] = 7;
        assert_eq!(read_refusal(&told), Some((7, Some(Closed::WrongVersion))));
    }

    fn seat(name: &str) -> SeatInfo {
        SeatInfo {
            guest: Guest {
                name: name.into(),
                crest: 0,
            },
            ready: true,
            again: false,
            connected: true,
            gone: false,
        }
    }

    /// Seat 0 means that this phone itself is out of touch, and that counts as time in the game. No host can say so.
    #[test]
    fn nobody_is_told_to_wait_for_the_host() {
        for said in 0..=u8::MAX {
            let Stage::Waiting { seat, .. } = (Stage::Waiting {
                seat: said,
                left: 5.0,
            })
            .checked() else {
                panic!("another stage");
            };
            assert_eq!(seat, said.clamp(1, MAX_PLAYERS as u8 - 1));
        }
    }

    /// A guest looks itself up by `you`, and samurai by seat: neither may point past the end.
    #[test]
    fn rooms_that_make_no_sense_are_dropped() {
        for seats in 0..7usize {
            for you in 0..9u8 {
                let room = ToGuest::Room {
                    seats: vec![seat("Wr\u{202e}en"); seats],
                    you,
                    config: RunConfig {
                        players: 200,
                        ..RunConfig::default()
                    },
                };
                let bytes = control(&room);
                let Some(Message::Control(read)) = read_message::<ToGuest>(&bytes) else {
                    panic!("a room decodes");
                };
                let sound = (2..=4).contains(&seats) && you >= 1 && (you as usize) < seats;
                match read.checked() {
                    Some(ToGuest::Room { seats, config, .. }) => {
                        assert!(sound && config.players == 4);
                        assert!(seats.iter().all(|s| s.guest.name == "Wren"));
                    }
                    None => assert!(!sound, "{seats} seats, {you}"),
                    other => panic!("{other:?}"),
                }
            }
        }
        // Nor can anybody be asked to the try-out, which is for one.
        for scenario in [Scenario::Night, Scenario::Run, Scenario::Tryout] {
            let room = ToGuest::Room {
                seats: vec![seat("Wren"); 2],
                you: 1,
                config: RunConfig {
                    scenario,
                    ..RunConfig::default()
                },
            };
            assert_eq!(room.checked().is_some(), scenario != Scenario::Tryout);
        }
        // The longest there can be still fits in one message.
        let room = ToGuest::Room {
            seats: vec![seat(&"\u{1f3ef}".repeat(MAX_NAME)); MAX_PLAYERS],
            you: 3,
            config: RunConfig {
                seed: u64::MAX,
                ..RunConfig::default()
            },
        };
        assert!(control(&room).len() < crate::channel::MAX_MESSAGE);
        for stage in [
            Stage::Paused { by: 200 },
            Stage::Waiting {
                seat: 9,
                left: f32::NAN,
            },
        ] {
            assert!(matches!(
                stage.checked(),
                Stage::Paused { by: 3 } | Stage::Waiting { seat: 3, left: 0.0 }
            ));
        }
    }

    #[test]
    fn new_events_that_point_nowhere_are_dropped() {
        let good = [
            Event::Horn,
            Event::Beam {
                player: 3,
                balance: 1,
            },
            Event::PlayerLeft { player: 2 },
        ];
        let bad = [
            Event::Beam {
                player: 4,
                balance: 1,
            },
            Event::Beam {
                player: 0,
                balance: 200,
            },
            Event::BellHit { player: 9 },
            Event::Overboard {
                piece: 1,
                at: [f32::NAN, 0.0, 0.0],
                dir: Vec2::X,
            },
        ];
        assert!(good.iter().all(event_is_sane) && !bad.iter().any(event_is_sane));
        assert!(!event_fits(
            &Event::StallDown { stall: 0 },
            Arena::of(Place::Bath)
        ));
        let start = ToGuest::Room {
            seats: vec![seat("Wren"); 2],
            you: 1,
            config: RunConfig {
                players: 2,
                place: Place::Snow,
                ..RunConfig::default()
            },
        };
        let bytes = control(&start);
        assert!(
            matches!(read_message::<ToGuest>(&bytes), Some(Message::Control(ToGuest::Room { config, .. })) if config.place == Place::Snow)
        );
    }

    #[test]
    fn inputs_round_trip_and_lie_detection() {
        let actions = vec![
            NumberedAction {
                num: 5,
                seq: 99,
                action: Action::Slash(Swing::DownRight),
            },
            NumberedAction {
                num: 6,
                seq: 100,
                action: Action::Spin { clockwise: true },
            },
        ];
        let inputs = Inputs {
            epoch: 3,
            newest: 100,
            mvs: vec![[127, 0], [0, -127], [3, 4]],
            actions,
            have: None,
        };
        for have in [None, Some(0), Some(0xfffe)] {
            let inputs = Inputs {
                have,
                ..inputs.clone()
            };
            let bytes = inputs.write();
            assert_eq!(Inputs::read(&bytes), Some(inputs));
            for cut in 0..bytes.len() {
                assert_eq!(Inputs::read(&bytes[..cut]), None);
            }
        }
        assert_eq!(Inputs::read(&[]), None);
    }

    #[test]
    fn events_that_point_nowhere_are_dropped() {
        let good = [
            Event::StallCut {
                player: 1,
                stall: 3,
            },
            Event::StallDown { stall: 0 },
            Event::StallUp { stall: 3 },
            Event::Act { act: 1 },
            Event::Act { act: 2 },
            Event::RunOver,
        ];
        let bad = [
            Event::StallCut {
                player: 4,
                stall: 0,
            },
            Event::StallCut {
                player: 0,
                stall: 4,
            },
            Event::StallDown { stall: 4 },
            Event::StallUp { stall: 255 },
            Event::Act { act: 0 },
            Event::Act { act: 3 },
            Event::Act { act: 255 },
        ];
        let both: Vec<Event> = good.iter().chain(&bad).copied().collect();
        let message = event_messages(9, &both).remove(0);
        let Some(Message::Events(9, kept)) = read_message::<ToGuest>(&message) else {
            panic!("events decode");
        };
        assert_eq!(kept, good);
    }

    /// Places and speeds in events are told in hundredths, and the host shows what it tells: both phones have the same to the last bit.
    #[test]
    fn an_event_is_told_in_few_bytes_and_shown_the_same_by_both() {
        let (at, dir) = ([-23.4567, 1.2345, 14.0009], Vec2::new(-6.6666, 5.4321));
        let all = [
            Event::Cut {
                player: 1,
                seam: sev_sim::Seam::Waist,
                kind: sev_sim::ZombieKind::Boxer,
                kept: 3000,
                loose: 3001,
                at,
                dir,
            },
            Event::Bat {
                player: 1,
                piece: 3000,
                at,
                dir,
            },
            Event::Overboard {
                piece: 3000,
                at,
                dir,
            },
            Event::Crumbled {
                piece: 3000,
                pos: dir,
            },
            Event::Slammed {
                piece: 3000,
                pos: dir,
            },
            Event::Flung {
                by: 1,
                piece: 3000,
                dir,
            },
            Event::Shoved {
                player: 1,
                piece: 3000,
                dir,
            },
        ];
        for event in all {
            let shown = event.as_told();
            assert_eq!(shown.as_told(), shown);
            for sent in [event, shown] {
                let message = event_messages(9, &[sent]).remove(0);
                let Some(Message::Events(9, heard)) = read_message::<ToGuest>(&message) else {
                    panic!("events decode");
                };
                assert_eq!(heard, [shown]);
                // Five of them for the kind of message and the tick.
                assert!(message.len() <= 5 + 19, "{event:?}: {}", message.len());
            }
            if let Event::Cut {
                at: told, dir: way, ..
            } = shown
            {
                let off = at.iter().zip(told).map(|(a, b)| (a - b).abs());
                assert!(off.fold(0.0, f32::max) < 0.0051 && dir.distance(way) < 0.008);
            }
        }
        // What cannot be is told as something that can.
        let odd = Event::Crumbled {
            piece: 1,
            pos: Vec2::new(f32::NAN, 1e30),
        };
        assert!(event_is_sane(&odd.as_told()));
    }

    #[test]
    fn movement_is_always_a_sane_length() {
        for mv in [
            Vec2::new(f32::NAN, 0.0),
            Vec2::new(f32::INFINITY, 1.0),
            Vec2::splat(1e30),
            Vec2::new(0.6, -0.8),
        ] {
            assert!(unpack_mv(pack_mv(mv)).length() <= 1.0001);
        }
        for a in -128..=127i8 {
            assert!(unpack_mv([a, -128]).length() <= 1.0001);
        }
    }

    #[test]
    fn bits_round_trip() {
        let mut w = BitWriter::default();
        w.put(5, 3);
        w.var(0);
        w.var(u32::MAX);
        w.var(300);
        w.signed(-3159, 15);
        let before = (w.bits(), w.bytes.clone());
        w.put(u32::MAX, 29);
        w.back_to(before.0);
        assert_eq!((w.bits(), &w.bytes), (before.0, &before.1));
        w.signed(255, 9);
        w.signed(-256, 9);
        let mut r = BitReader::new(&w.bytes);
        assert_eq!(r.get(3), Some(5));
        assert_eq!(
            (r.var(), r.var(), r.var()),
            (Some(0), Some(u32::MAX), Some(300))
        );
        assert_eq!(r.signed(15), Some(-3159));
        assert!(!r.is_done());
        assert_eq!((r.signed(9), r.signed(9)), (Some(255), Some(-256)));
        assert!(r.is_done());
        r.next_byte();
        assert_eq!(r.flag(), None);
        assert_eq!(BitReader::new(&[]).flag(), None);
    }

    #[test]
    fn names_are_cleaned() {
        let clean = |s: &str| {
            clean_guest(&Guest {
                name: s.into(),
                crest: 1,
            })
            .name
        };
        assert_eq!(clean("  Bob\u{202e}by\n "), "Bobby");
        assert_eq!(clean(&"x".repeat(99)).len(), MAX_NAME);
        assert_eq!(clean("\u{200b}"), "Guest");
    }
}
