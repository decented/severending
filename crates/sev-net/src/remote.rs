//! One of the other phones, as the host knows it. Everything about a guest is in here and nothing of it is shared, so that one guest's bad
//! link or bad manners cost the others nothing.

use crate::channel::Channel;
use crate::eyes::Eyes;
use crate::host::snapshot_every;
use crate::inputs::InputQueue;
use crate::late::Late;
use crate::link::Link;
use crate::snapshot::{SharedPart, BASE_AGE};
use crate::wire::{clean_guest, Hello, Inputs, SeatInfo, Token};
use crate::{Carrier, Guest};
use sev_sim::{PieceId, Score, TICK_HZ};
use std::collections::VecDeque;

/// Snapshots whose confirmation is waited for.
const MAX_SCORES: usize = 240;

/// A guest that has not confirmed anything newer than this many ticks ago has no say in what everybody has seen.
const STALE: u32 = 2 * TICK_HZ;

/// Seconds there and back from which on a radio is too narrow for a whole place in full, and under which it no longer is. All of it at once would fill
/// such a way for a second or two, with everything newer behind it.
const NARROW_RTT: f64 = 0.5;
const WIDE_RTT: f64 = 0.3;

/// On such a way the samurai and the score go with the next part once the last word of them is this many ticks old.
const SAMURAI_AGE: u32 = 90;

/// How often a guest may ask for something that everybody has to be told about. Nobody presses buttons this fast. What is over the limit
/// waits its turn.
struct Allowance {
    left: f64,
    since: f64,
}

impl Allowance {
    const MOST: f64 = 20.0;
    const PER_SECOND: f64 = 10.0;

    fn take(&mut self, now: f64) -> bool {
        self.left = (self.left + (now - self.since) * Self::PER_SECOND).min(Self::MOST);
        self.since = now;
        let any = self.left >= 1.0;
        self.left -= if any { 1.0 } else { 0.0 };
        any
    }
}

/// Seat `n` belongs to `remotes[n - 1]`.
pub struct Remote {
    pub guest: Guest,
    pub token: Token,
    /// The join id of its hello. No two seats have the same.
    pub join: u64,
    /// Has confirmed its first welcome, and so has the token.
    pub welcomed: bool,
    /// Highest connection attempt accepted.
    pub attempt: u32,
    pub link: Box<dyn Link>,
    pub channel: Channel,
    pub ready: bool,
    pub again: bool,
    pub lost_at: Option<f64>,
    /// Lost for longer than anybody waits, or before it had even heard its welcome: the seat can go to somebody else.
    pub lapsed: bool,
    /// Said goodbye: its token is worth nothing any more.
    pub left: bool,
    /// The rules have been told that it is missing.
    pub away: bool,
    /// The rules have given up on it: no way back into this run.
    pub out: bool,
    /// Has been sent the whole state of the run, and has yet to confirm every message before this one.
    pub catching_up: Option<u32>,
    pub inputs: InputQueue,
    pub late: Late,
    pub eyes: Eyes,
    /// Score of each snapshot sent, until one is confirmed.
    pub scores: VecDeque<(u32, Score)>,
    /// The last score it is known to have seen.
    pub agreed: Score,
    pub snapshot_every: u32,
    pub next_snapshot: u32,
    /// The ticks of the last snapshots it was sent, and the newest of them that it says it has all of. Only that one can be a base, and only this
    /// phone suffers if it is not true.
    sent: VecDeque<u32>,
    have: Option<u32>,
    /// The newest input that came with a word on that.
    said: u32,
    /// The way to it is too narrow for whole snapshots, and the piece from which on the next one goes on.
    narrow: bool,
    turn: PieceId,
    /// The tick of the last such part that had the samurai and the score with it.
    samurai_told: Option<u32>,
    /// What it was last told about the room.
    pub told: Vec<u8>,
    allowance: Allowance,
}

impl Remote {
    pub fn new(
        hello: &Hello,
        token: Token,
        link: Box<dyn Link>,
        channel: Channel,
        carrier: Carrier,
    ) -> Remote {
        Remote {
            guest: clean_guest(&hello.guest),
            token,
            join: hello.join,
            welcomed: false,
            attempt: hello.attempt,
            link,
            channel,
            ready: false,
            again: false,
            lost_at: None,
            lapsed: false,
            left: false,
            away: false,
            out: false,
            catching_up: None,
            inputs: InputQueue::new(),
            late: Late::default(),
            eyes: Eyes::default(),
            scores: VecDeque::new(),
            agreed: Score::default(),
            snapshot_every: snapshot_every(carrier, None, 0),
            next_snapshot: 0,
            sent: VecDeque::new(),
            have: None,
            said: 0,
            narrow: false,
            turn: 0,
            samurai_told: None,
            told: Vec::new(),
            allowance: Allowance {
                left: Allowance::MOST,
                since: 0.0,
            },
        }
    }

    pub fn is_here(&self) -> bool {
        self.lost_at.is_none() && !self.left
    }

    /// Not here, and not coming back to this run.
    pub fn is_gone(&self) -> bool {
        self.left || self.out && self.lost_at.is_some()
    }

    /// Out of touch, and its seat kept for it a few seconds more.
    pub fn is_held(&self) -> bool {
        self.lost_at.is_some() && !self.is_free()
    }

    /// Whether somebody new can have its seat.
    pub fn is_free(&self) -> bool {
        self.left || self.lapsed
    }

    /// Whether the room waits for its word: it is here, or may be again any moment.
    pub fn is_waited_for(&self) -> bool {
        !self.is_gone() && !self.is_free()
    }

    pub fn may_ask(&mut self, now: f64) -> bool {
        self.allowance.take(now)
    }

    /// Next thing it asks for, if it is not asking too much.
    pub fn next_message(&mut self, now: f64) -> Option<Vec<u8>> {
        if self.channel.has_message() && self.may_ask(now) {
            self.channel.pop()
        } else {
            None
        }
    }

    /// It has said goodbye, or has been shown the door.
    pub fn leave(&mut self, now: f64) {
        (self.left, self.ready, self.again) = (true, false, false);
        self.lost_at = Some(now);
        self.catching_up = None;
    }

    /// Whether it keeps up with the run, whose score is `now`.
    pub fn keeps_up(&self, now: Score) -> bool {
        self.is_here() && self.catching_up.is_none() && self.agreed.ticks + STALE >= now.ticks
    }

    /// A new run starts.
    pub fn begin(&mut self) {
        // Ticks begin again at zero: what was confirmed of the last run says nothing about this one.
        self.channel.forget_tags();
        self.told.clear();
        (self.away, self.out, self.lapsed) = (false, false, false);
        self.catching_up = None;
        self.scores.clear();
        self.agreed = Score::default();
        self.next_snapshot = 0;
        self.has_nothing();
    }

    /// From here on it is told everything in full, until it says what it has.
    pub fn has_nothing(&mut self) {
        self.sent.clear();
        (self.have, self.said) = (None, 0);
        (self.turn, self.samurai_told) = (0, None);
    }

    /// Whether the way to it is too narrow for a whole place in full. It is told of one part at a time then, and the pieces take turns.
    pub fn is_narrow(&mut self) -> bool {
        let rtt = self.channel.rtt().unwrap_or(0.0);
        self.narrow = rtt > if self.narrow { WIDE_RTT } else { NARROW_RTT };
        self.narrow
    }

    /// The part of this tick whose turn it is, which `part` makes from this piece on, and with the samurai and the score or without. Each begins where
    /// the last one ended, however the place has changed since: nobody is told of twice before everybody has been told of once. Whoever waits goes on
    /// meanwhile as it was last told to. The samurai do not wait for the round to end: only the host's word puts this phone's own one right.
    pub fn next_turn(
        &mut self,
        tick: u32,
        part: impl FnOnce(PieceId, bool) -> Option<SharedPart>,
    ) -> Option<SharedPart> {
        let old = self.samurai_told.is_none_or(|t| tick - t >= SAMURAI_AGE);
        let part = part(self.turn, old)?;
        self.turn = part.hi().checked_add(1).unwrap_or(0);
        if old {
            self.samurai_told = Some(tick);
        }
        Some(part)
    }

    /// It is sent all of this tick's snapshot.
    pub fn is_sent(&mut self, tick: u32) {
        if self.sent.back().is_none_or(|t| *t < tick) {
            self.sent.push_back(tick);
        }
        let old = |t: &u32| tick - t > BASE_AGE;
        while self.sent.front().is_some_and(old) {
            self.sent.pop_front();
        }
    }

    /// It says with its inputs which snapshot it has all of. Only one that it has been sent counts, and nothing it had before this `epoch`. If it says
    /// that it has none, what it had was not what it was sent, and it is told everything in full until it says otherwise.
    pub fn says_it_has(&mut self, inputs: &Inputs, epoch: u8) {
        // A packet that was late has nothing to add. None is late by more than four seconds: then it was the last word that made no sense.
        let late = self.said.saturating_sub(inputs.newest);
        if inputs.epoch != epoch || (1..=240).contains(&late) {
            return;
        }
        self.said = inputs.newest;
        let Some(have) = inputs.have else {
            self.have = None;
            return;
        };
        // They are too close together for two to end alike.
        let which = self.sent.iter().copied().find(|t| *t as u16 == have);
        self.have = self.have.max(which);
    }

    /// What this tick's snapshot can be told as changes to.
    pub fn base(&self, tick: u32) -> Option<u32> {
        self.have.filter(|h| *h < tick && tick - h <= BASE_AGE)
    }

    pub fn snapshot_sent(&mut self, tick: u32, score: Score) {
        self.is_sent(tick);
        self.scores.push_back((tick, score));
        if self.scores.len() > MAX_SCORES {
            self.scores.pop_front();
        }
    }

    /// Move its agreed score up to the newest snapshot it has confirmed.
    pub fn note_agreed(&mut self) {
        let Some(confirmed) = self.channel.confirmed_tag else {
            return;
        };
        while let Some(&(_, score)) = self.scores.front().filter(|s| s.0 <= confirmed) {
            self.agreed = score;
            self.scores.pop_front();
        }
    }

    pub fn seat(&self) -> SeatInfo {
        SeatInfo {
            guest: self.guest.clone(),
            ready: self.ready,
            again: self.again,
            connected: self.is_here(),
            gone: self.is_gone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Deaf;

    impl Link for Deaf {
        fn send(&mut self, _: &[u8]) {}
        fn recv(&mut self) -> Option<Vec<u8>> {
            None
        }
        fn is_open(&self) -> bool {
            true
        }
    }

    /// Changes are only told to something that this phone was sent in this run and says it has, and to nothing that is too old.
    #[test]
    fn only_what_was_sent_in_this_run_is_built_on() {
        let hello = Hello {
            guest: Guest {
                name: "Otter".into(),
                crest: 5,
            },
            back: None,
            join: 1,
            attempt: 1,
            gave_up: false,
            echo: None,
            proof: None,
        };
        let channel = Channel::new(1, true, 0.0);
        let mut remote = Remote::new(&hello, [0; 16], Box::new(Deaf), channel, Carrier::Wifi);
        let word = |epoch, have| Inputs {
            epoch,
            newest: 5,
            mvs: vec![[0; 2]],
            actions: Vec::new(),
            have: Some(have),
        };
        (30..=60).step_by(3).for_each(|tick| remote.is_sent(tick));
        assert_eq!(remote.base(63), None);
        remote.says_it_has(&word(7, 45), 7);
        assert_eq!(remote.base(63), Some(45));
        remote.says_it_has(&word(7, 46), 7);
        remote.says_it_has(&word(7, 63), 7);
        assert_eq!(remote.base(63), Some(45), "it was never sent those");
        remote.says_it_has(&word(6, 60), 7);
        assert_eq!(remote.base(63), Some(45), "that is from before");
        remote.says_it_has(&word(7, 36), 7);
        assert_eq!(remote.base(63), Some(45), "an old packet that was late");
        assert_eq!(remote.base(45 + BASE_AGE), Some(45));
        assert_eq!(remote.base(46 + BASE_AGE), None);
        assert_eq!(remote.base(45), None);
        // It says that it has none, and an older word comes after that.
        let word_of = |newest, have| Inputs {
            newest,
            have,
            ..word(7, 0)
        };
        remote.says_it_has(&word_of(9, None), 7);
        assert_eq!(remote.base(63), None);
        remote.says_it_has(&word_of(8, Some(45)), 7);
        assert_eq!(remote.base(63), None, "that is what it no longer has");
        remote.says_it_has(&word_of(10, Some(48)), 7);
        remote.says_it_has(&word_of(9, None), 7);
        assert_eq!(remote.base(63), Some(48));
        remote.says_it_has(&word_of(u32::MAX, None), 7);
        remote.says_it_has(&word_of(11, Some(48)), 7);
        assert_eq!(remote.base(63), Some(48), "one false word is not the last");
        remote.begin();
        assert_eq!(remote.base(63), None);
        remote.says_it_has(&word(8, 45), 8);
        assert_eq!(remote.base(63), None, "not sent in this run");
    }
}
