//! The phone that runs the simulation. Practice is the same thing with nobody else in the room.
//!
//! The host sits in seat 0; seat `n` belongs to `remotes[n - 1]`. Seats close up only in the lobby: once a run has begun, a seat is a samurai,
//! and it stays where it is until the room is a lobby again.

use crate::blend;
use crate::channel::{Channel, MAX_MESSAGE};
use crate::lan::Beacon;
use crate::link::{Link, Listener};
use crate::moved::Moved;
use crate::predict::MAX_CATCH_UP;
use crate::remote::Remote;
use crate::rules::{Rules, Run};
use crate::session::{Stats, COUNTDOWN, COUNTDOWN_AGAIN, KEEP_ALIVE, SILENCE, WINDOW};
use crate::snapshot::{self, SharedPart, Shelf, LEAST_PART};
use crate::wire::{
    challenge, clean_guest, control, event_messages, number, pack_mv, peek, random, read_message,
    refusal, snapshot_message, unpack_mv, Header, Hello, Inputs, Message, SeatInfo, Stage, ToGuest,
    ToHost, Token, PROTOCOL,
};
use crate::{Carrier, Closed, Guest, Phase, Seat, View};
use sev_sim::tune::{FAR_ENOUGH, LATE_MOST};
use sev_sim::{Action, Event, PlayerInput, RunConfig, Scenario, Score, Stance, World};
use sev_sim::{DT, MAX_PLAYERS};
use std::collections::VecDeque;

/// Links that have not earned a seat: how many, and for how long. Nothing is remembered about them, so losing one costs its owner nothing but
/// another knock.
const MAX_STRANGERS: usize = 8;
const STRANGER_AGE: f64 = 10.0;
/// Strangers heard in one frame, and packets of each.
const MOST_KNOCKS: usize = 64;
const MOST_FROM_ONE: usize = 4;
/// Packets looked at per link and frame.
pub(crate) const MAX_READ: usize = 256;
/// Bluetooth snapshots: 20 a second, or 12 when the link is slow.
pub(crate) const BLUETOOTH_EVERY: u32 = 3;
pub(crate) const SLOW_EVERY: u32 = 5;
const SLOW_RTT: f64 = 0.25;
const RECOVERED_RTT: f64 = 0.18;

/// A tick's snapshot, as often as it has to be told differently.
struct Packed {
    tick: u32,
    globals: Vec<u8>,
    /// What is each guest's own, and the length of the longest.
    own: Vec<Vec<u8>>,
    longest: usize,
    budget: usize,
    /// By what the guest has already.
    told: Vec<(Option<u32>, Vec<SharedPart>)>,
}

impl Packed {
    fn parts(&mut self, shelf: &Shelf, seat: usize, base: Option<u32>) -> Vec<Vec<u8>> {
        let at = self.told.iter().position(|t| t.0 == base);
        let at = at.unwrap_or_else(|| {
            let (tick, own) = (self.tick, self.longest);
            let parts = snapshot::encode_shared(shelf, tick, base, &self.globals, own, self.budget);
            self.told.push((base, parts));
            self.told.len() - 1
        });
        let parts = self.told[at].1.iter();
        parts.map(|p| p.for_guest(&self.own[seat])).collect()
    }

    /// The one part to send now to a phone that is hard to reach, with its tag. It goes in one packet with the messages that are due, and they come
    /// first: a cut, a blow and a pause matter more than where somebody far off is now.
    fn next_part(
        &self,
        shelf: &Shelf,
        seat: usize,
        remote: &mut Remote,
        now: f64,
    ) -> Option<(Vec<u8>, Option<u32>)> {
        let room = remote.channel.room_beside_messages(now, LEAST_PART);
        if room == 0 {
            return None;
        }
        let (tick, globals, own) = (self.tick, &self.globals, self.longest);
        let budget = room.min(self.budget);
        let part = remote.next_turn(tick, |from, samurai| {
            let globals = samurai.then_some(&globals[..]);
            snapshot::encode_from(from, shelf, tick, globals, own, budget)
        })?;
        let tag = part.has_globals().then_some(tick);
        Some((part.for_guest(&self.own[seat]), tag))
    }
}

/// What a hello comes to. The numbers are indices into the remotes.
enum Verdict {
    /// An old attempt of a phone in a seat, or a copy of the last one.
    Stale,
    /// Nothing but this answer.
    Tell(Vec<u8>),
    /// The phone in that seat: it has proved it.
    Back(usize),
    /// The phone in that seat, which never heard its welcome.
    Reseat(usize),
    /// Somebody new, for that seat.
    New(usize),
}

struct Stranger {
    link: Box<dyn Link>,
    since: f64,
}

/// A phone the host does not want back.
struct Removed {
    join: u64,
    device: String,
}

pub struct Host {
    rules: Rules,
    carrier: Carrier,
    guest: Guest,
    config: RunConfig,
    room: u64,
    /// What the numbers given to newcomers are made with.
    secret: [u8; 16],
    now: f64,
    listener: Option<Box<dyn Listener>>,
    pub beacon: Option<Beacon>,
    strangers: Vec<Stranger>,
    remotes: Vec<Remote>,
    removed: Vec<Removed>,
    /// Phones the room holds, this one included.
    most: usize,
    ready: bool,
    again: bool,
    closed: Option<Closed>,
    /// Someone came, went, changed their mind or changed the settings: [`Host::settle_room`] has work to do.
    changed: bool,

    stage: Stage,
    /// The run began with three or four: it goes on without a phone that drops out, where one that began with two waits for it.
    goes_on: bool,
    /// Paused when the other phone dropped out: go back to that, not into the run.
    paused_by: Option<u8>,
    epoch: u8,
    runs: u8,
    run: Option<Box<dyn Run>>,
    /// Seed of the last run, so that playing again is not the same run again.
    last_seed: Option<u64>,
    acc: f32,
    prev: World,
    /// Who was moved far of late, and is drawn on the way.
    moved: Moved,
    /// The last snapshots as they were told: what the next ones are told as changes to.
    shelf: Shelf,
    tapped: VecDeque<Action>,
    next_num: u32,
    agreed: Score,

    pub events: Vec<Event>,
    pub view: View,
    pub stats: Stats,
    /// Times a snapshot has been packed.
    #[cfg(test)]
    pub packed: u32,
    /// For every tick the input that was used for the first guest, and whether it was there in time.
    #[cfg(test)]
    pub used: Vec<(u32, u32, bool)>,
}

impl Host {
    pub fn new(
        guest: Guest,
        config: RunConfig,
        listener: Option<Box<dyn Listener>>,
        carrier: Carrier,
        rules: Rules,
    ) -> Host {
        let guest = clean_guest(&guest);
        let room = u64::from_le_bytes(random());
        let most = match carrier {
            _ if listener.is_none() => 1,
            Carrier::Wifi => MAX_PLAYERS,
            Carrier::Bluetooth => 2,
        };
        // The try-out is for one player: such a room is closed before anybody can knock.
        let refused = listener.is_some() && config.scenario == Scenario::Tryout;
        let config = if listener.is_some() {
            RunConfig {
                players: 2,
                ..config
            }
        } else {
            config
        };
        let world = (rules.new_run)(config).world().clone();
        let view = View {
            world: world.clone(),
            config,
            seats: Vec::new(),
            me: 0,
            phase: Phase::Lobby,
            rtt_ms: None,
            partner_left: false,
        };
        let mut host = Host {
            rules,
            carrier,
            guest,
            config,
            room,
            secret: random(),
            now: 0.0,
            listener,
            beacon: None,
            strangers: Vec::new(),
            remotes: Vec::new(),
            removed: Vec::new(),
            most,
            ready: false,
            again: false,
            closed: refused.then_some(Closed::Left),
            changed: false,
            stage: Stage::Lobby,
            goes_on: false,
            paused_by: None,
            epoch: 0,
            runs: 0,
            run: None,
            last_seed: None,
            acc: 0.0,
            prev: world,
            moved: Moved::default(),
            shelf: Shelf::default(),
            tapped: VecDeque::new(),
            next_num: 1,
            agreed: Score::default(),
            events: Vec::new(),
            view,
            stats: Stats::default(),
            #[cfg(test)]
            packed: 0,
            #[cfg(test)]
            used: Vec::new(),
        };
        host.refresh_view();
        host
    }

    pub fn room(&self) -> u64 {
        self.room
    }

    fn is_practice(&self) -> bool {
        self.listener.is_none()
    }

    // ------------------------------------------------------------------------------------------------------------------------- the app's side

    pub fn set_ready(&mut self, ready: bool) {
        if matches!(self.stage, Stage::Lobby | Stage::Countdown(_)) || self.again {
            self.ready = ready;
            self.changed = true;
            self.settle_room();
        }
    }

    /// Practice only: no need to be ready first.
    pub fn start_now(&mut self) {
        if self.is_practice() && self.stage == Stage::Lobby {
            self.ready = true;
            self.start_countdown(COUNTDOWN);
        }
    }

    pub fn set_config(&mut self, config: RunConfig) {
        if config.scenario == Scenario::Tryout && !self.is_practice() {
            return;
        }
        if self.stage == Stage::Lobby || self.again {
            self.config = config;
            self.last_seed = None;
            self.changed = true;
            self.settle_room();
        }
    }

    pub fn pause(&mut self, by: u8) {
        if matches!(self.stage, Stage::Playing | Stage::Resuming(_)) {
            self.set_stage(Stage::Paused { by });
        }
    }

    pub fn resume(&mut self) {
        if matches!(self.stage, Stage::Paused { .. }) {
            self.set_stage(Stage::Resuming(COUNTDOWN));
        }
    }

    pub fn play_again(&mut self) {
        if !matches!(self.stage, Stage::Results | Stage::Interrupted) {
            return;
        }
        // After a run that stopped early it is the room they go back to, and there everybody says so once they are ready.
        (self.again, self.ready) = (true, self.stage == Stage::Results);
        if !self.remotes.iter().any(Remote::is_here) {
            // Nobody to wait for.
            self.remotes.clear();
        }
        self.changed = true;
        self.settle_room();
    }

    /// Take somebody's seat away for as long as the room exists. Not during a run.
    pub fn remove(&mut self, seat: u8) {
        if self.stage.in_run() || self.closed.is_some() {
            return;
        }
        let remote = (seat as usize).checked_sub(1);
        let remote = remote.and_then(|seat| self.remotes.get_mut(seat));
        let Some(remote) = remote.filter(|r| !r.left) else {
            return;
        };
        self.removed.push(Removed {
            join: remote.join,
            device: remote.link.device(),
        });
        // If all three are lost it hears the same when it asks why the host has gone quiet.
        let no = refusal(remote.channel.session, Some(Closed::Removed));
        (0..3).for_each(|_| remote.link.send(&no));
        remote.leave(self.now);
        self.changed = true;
        self.settle_room();
    }

    pub fn leave(&mut self) {
        if self.closed.is_some() {
            return;
        }
        self.closed = Some(Closed::Left);
        self.beacon = None;
        self.strangers.clear();
        self.note_agreed();
        let unfinished = self.stage.in_run();
        if unfinished {
            // Everybody keeps the same result: the last one that all who keep up have seen.
            self.stage = Stage::Interrupted;
            self.send_stage();
        }
        self.run = None;
        for remote in self.remotes.iter_mut().filter(|r| !r.left) {
            remote.channel.push(control(&ToGuest::Bye));
            // There may be no later frame to repeat it in.
            for _ in 0..3 {
                remote.channel.hurry();
                send(remote, &mut self.stats, self.now, Vec::new(), true);
            }
        }
        self.refresh_view();
    }

    // ----------------------------------------------------------------------------------------------------------------------------- every frame

    pub fn update(&mut self, dt: f32, input: PlayerInput) {
        self.now += dt as f64;
        if self.closed.is_some() {
            // Keep saying goodbye for as long as the app keeps us.
            for remote in &mut self.remotes {
                if remote.left || remote.channel.is_settled() {
                    continue;
                }
                for _ in 0..MAX_READ {
                    let Some(packet) = remote.link.recv() else {
                        break;
                    };
                    remote.channel.receive(self.now, &packet);
                    while remote.channel.pop().is_some() {}
                }
                send(remote, &mut self.stats, self.now, Vec::new(), false);
            }
            return;
        }
        self.read_links();
        self.note_agreed();
        self.watch_for_silence();
        self.settle_room();
        self.run_timers(dt);
        self.step(dt, input);
        self.settle_room();
        self.write_links();
        let (seats, playing) = (self.announced(), self.is_shut());
        if let Some(beacon) = &mut self.beacon {
            beacon.tick(self.now, &self.guest, seats, playing);
        }
        self.refresh_view();
    }

    /// Phones in the room and phones it holds, for the beacon. A room nobody can join shows as full.
    pub fn announced(&self) -> (u8, u8) {
        let players = if self.is_shut() {
            self.most
        } else {
            1 + self.remotes.iter().filter(|r| !r.is_free()).count()
        };
        (players as u8, self.most as u8)
    }

    /// From the countdown until the run is over nobody new gets a seat: everybody who has one then has a samurai in the run.
    fn is_shut(&self) -> bool {
        self.stage.in_run() || matches!(self.stage, Stage::Countdown(_))
    }

    fn read_links(&mut self) {
        // Those with a seat first. Nobody loses one in here: that waits for `settle_room`, so the numbers hold.
        for seat in 0..self.remotes.len() {
            self.read_remote(seat);
        }
        for i in (0..self.strangers.len()).rev() {
            self.read_stranger(i);
        }
        for _ in 0..MOST_KNOCKS {
            let Some(link) = self.listener.as_mut().and_then(|l| l.accept()) else {
                break;
            };
            if self.strangers.len() >= MAX_STRANGERS {
                self.strangers.remove(0);
            }
            let since = self.now;
            self.strangers.push(Stranger { link, since });
            // Heard at once, so that a crowd of others cannot push out a phone that has already knocked.
            self.read_stranger(self.strangers.len() - 1);
        }
        let now = self.now;
        self.strangers
            .retain(|s| s.link.is_open() && now - s.since < STRANGER_AGE);
    }

    fn read_remote(&mut self, seat: usize) {
        // What it asked for last time and had to wait for.
        self.listen(seat);
        for _ in 0..MAX_READ {
            let remote = &mut self.remotes[seat];
            let Some(packet) = remote.link.recv() else {
                return;
            };
            self.stats.packets_in += 1;
            self.stats.bytes_in += packet.len() as u64;
            if let Some(lossy) = remote.channel.receive(self.now, &packet) {
                remote.welcomed |= remote.channel.first_delivered();
                if !lossy.is_empty() {
                    if let Some(inputs) = Inputs::read(lossy) {
                        remote.inputs.confirmed = remote.channel.confirmed_tag;
                        remote.inputs.push(&inputs);
                        remote.says_it_has(&inputs, self.epoch);
                    }
                }
                self.listen(seat);
            } else if let Some((session, hello)) = read_hello(&packet) {
                // The same link, starting over. Without its proof this changes nothing: anybody could have sent it. Nor is a word about
                // somebody else passed on to the phone in this seat.
                if hello.join != remote.join {
                    continue;
                }
                let device = remote.link.device();
                match self.verdict(session, &hello, &device) {
                    // Asked for only now, or hellos without proof would use up what it may ask.
                    Verdict::Back(who) if who == seat && self.may_return(seat) => {
                        self.welcome_back(seat, (session, hello), &packet, None, None);
                    }
                    Verdict::Tell(answer) => self.remotes[seat].link.send(&answer),
                    // Nothing new, or a seat that is not confirmed yet: over the same link that is not begun again. The phone asks over a new
                    // one a second later, and gets in there.
                    _ => {}
                }
            }
        }
    }

    fn listen(&mut self, seat: usize) {
        while let Some(message) = self.remotes[seat].next_message(self.now) {
            if let Some(Message::Control(message)) = read_message::<ToHost>(&message) {
                self.hear(seat, message);
            }
        }
    }

    fn hear(&mut self, seat: usize, message: ToHost) {
        let in_run = self.stage.in_run();
        let remote = &mut self.remotes[seat];
        // Whoever has left has no more say, and whoever is out of this run has none in it: only leaving is still open to them.
        if remote.left || remote.out && in_run && message != ToHost::Bye {
            return;
        }
        match message {
            ToHost::Hello(_) => {}
            ToHost::Ready(ready) => {
                if matches!(self.stage, Stage::Lobby | Stage::Countdown(_)) || remote.again {
                    remote.ready = ready;
                    self.changed = true;
                }
            }
            ToHost::Pause => self.pause(seat as u8 + 1),
            ToHost::Resume => self.resume(),
            ToHost::Again => {
                if !in_run {
                    // Asked for on the results. Heard in the lobby, after a dropout, it still means ready.
                    remote.again = matches!(self.stage, Stage::Results | Stage::Interrupted);
                    remote.ready = self.stage != Stage::Interrupted;
                    self.changed = true;
                }
            }
            ToHost::Bye => {
                remote.leave(self.now);
                self.changed = true;
                if in_run {
                    if self.goes_on {
                        self.set_here(seat, false);
                    } else {
                        self.interrupt();
                    }
                }
            }
        }
    }

    /// Someone without a seat has said something.
    fn read_stranger(&mut self, i: usize) {
        for _ in 0..MOST_FROM_ONE {
            let link = &mut self.strangers[i].link;
            let Some(packet) = link.recv() else {
                return;
            };
            let device = link.device();
            let verdict = match (peek(&packet), read_hello(&packet)) {
                (Some((version, session)), _) if version != PROTOCOL => {
                    let no = refusal(session, Some(Closed::WrongVersion));
                    self.answer(i, &packet, &no);
                    continue;
                }
                (_, Some((session, hello))) => {
                    (self.verdict(session, &hello, &device), (session, hello))
                }
                _ => continue,
            };
            let (seat, hello, token) = match verdict {
                (Verdict::Stale, _) => continue,
                (Verdict::Back(seat) | Verdict::Reseat(seat), _) if !self.may_return(seat) => {
                    continue;
                }
                (Verdict::Tell(answer), _) => {
                    self.answer(i, &packet, &answer);
                    continue;
                }
                (Verdict::New(seat), hello) => {
                    let link = self.strangers.remove(i).link;
                    self.welcome(seat, hello, &packet, link);
                    return self.read_remote(seat);
                }
                (Verdict::Back(seat), hello) => (seat, hello, None),
                (Verdict::Reseat(seat), hello) => {
                    let token = random();
                    let remote = &mut self.remotes[seat];
                    remote.token = token;
                    remote.guest = clean_guest(&hello.1.guest);
                    (seat, hello, Some(token))
                }
            };
            let link = self.strangers.remove(i).link;
            self.welcome_back(seat, hello, &packet, Some(link), token);
            // The rest of what it has sent, too: a hello that has waited for a host that was asleep says nothing about the way it came.
            return self.read_remote(seat);
        }
    }

    /// A stranger's address may be made up: never send there more than has come from it.
    fn answer(&mut self, stranger: usize, heard: &[u8], answer: &[u8]) {
        if answer.len() <= heard.len() {
            self.strangers[stranger].link.send(answer);
        }
    }

    /// What this hello comes to. Looking at it changes nothing, whoever sent it.
    fn verdict(&self, session: u32, hello: &Hello, device: &str) -> Verdict {
        let no = |why| Verdict::Tell(refusal(session, why));
        let same = |r: &Remote| !r.left && r.join == hello.join;
        let known = self.remotes.iter().position(same);
        let verdict = if let Some(seat) = known {
            let r = &self.remotes[seat];
            match hello.back {
                // A seat that nobody has confirmed is given again to the device that has it, not to whoever has heard its hello.
                _ if !r.welcomed && r.link.device() != device => return no(None),
                _ if hello.attempt <= r.attempt => return Verdict::Stale,
                _ if r.out && self.stage.in_run() => return no(None),
                Some(room) if room == self.room => Verdict::Back(seat),
                None if !r.welcomed => Verdict::Reseat(seat),
                _ => return no(Some(Closed::RoomFull)),
            }
        } else if self.is_removed(hello.join, device) {
            return no(Some(Closed::Removed));
        } else {
            match self.free_seat() {
                Some(seat) if !self.is_shut() => Verdict::New(seat),
                Some(_) => return no(None),
                // An app that was killed in a run and started again finds its own old seat still held for it. It may wait for that. (Interrupted:
                // the seat lapses a frame after the run, or before it.)
                None if (self.is_shut() || self.stage == Stage::Interrupted)
                    && self.remotes.iter().any(Remote::is_held) =>
                {
                    return no(None);
                }
                None => return no(Some(Closed::RoomFull)),
            }
        };
        // Nobody gets further without showing that what is sent to their address reaches them.
        let number = number(&self.secret, device, hello.join);
        if hello.echo != Some(number) {
            return Verdict::Tell(challenge(session, &number));
        }
        match verdict {
            Verdict::Back(seat)
                if hello.proof != Some(hello.signed(&self.remotes[seat].token, session)) =>
            {
                if self.remotes[seat].welcomed {
                    no(Some(Closed::RoomFull))
                } else {
                    // Its old seat had lapsed and an earlier hello of its own has just got it this one: it cannot know the new token yet.
                    Verdict::Reseat(seat)
                }
            }
            verdict => verdict,
        }
    }

    /// Coming back costs the host the whole world, so it is rationed like everything else a guest asks for. One that is refused is heard again
    /// when it repeats its hello.
    fn may_return(&mut self, seat: usize) -> bool {
        self.remotes[seat].may_ask(self.now)
    }

    /// By the phone's join id, or by its device whatever it calls itself now. A phone still in its seat never gets this far.
    fn is_removed(&self, join: u64, device: &str) -> bool {
        let same = |r: &Removed| r.join == join || !device.is_empty() && r.device == device;
        self.removed.iter().any(same)
    }

    /// Where someone new sits, if anywhere, once the room is open. The lowest free seat; on the results those of the last run keep theirs, so
    /// that is after them, or in the place of one who is gone.
    fn free_seat(&self) -> Option<usize> {
        match self.remotes.len() {
            others if 1 + others < self.most => Some(others),
            _ => self.remotes.iter().position(Remote::is_free),
        }
    }

    fn welcome(
        &mut self,
        seat: usize,
        (session, hello): (u32, Hello),
        packet: &[u8],
        mut link: Box<dyn Link>,
    ) {
        link.seated();
        let mut channel = new_channel(self.carrier, session, self.now);
        channel.receive(self.now, packet);
        let token = random();
        let mut remote = Remote::new(&hello, token, link, channel, self.carrier);
        // It has no part in the results the others are looking at: for this one the next run is all there is.
        remote.again = matches!(self.stage, Stage::Results | Stage::Interrupted);
        match self.remotes.get_mut(seat) {
            Some(lost) => *lost = remote,
            None => self.remotes.push(remote),
        }
        self.count_players();
        self.greet(seat, Some(token));
        self.send_stage_to(seat);
    }

    fn welcome_back(
        &mut self,
        seat: usize,
        (session, hello): (u32, Hello),
        packet: &[u8],
        link: Option<Box<dyn Link>>,
        token: Option<Token>,
    ) {
        let goes_on = self.goes_on && self.stage.in_run();
        if goes_on {
            // It has not been heard for a while, whether or not that was noticed here.
            self.lose(seat);
        }
        let remote = &mut self.remotes[seat];
        if let Some(mut link) = link {
            link.seated();
            remote.link = link;
        }
        if goes_on && hello.gave_up {
            // It has already shown its player the end of this run. The others play on.
            remote.out = true;
            self.changed = true;
            remote.link.send(&refusal(session, None));
            return;
        }
        remote.channel = new_channel(self.carrier, session, self.now);
        remote.channel.receive(self.now, packet);
        remote.attempt = hello.attempt;
        // A phone that proved itself has the token; one that was given a new one has yet to confirm it.
        remote.welcomed = token.is_none();
        (remote.lost_at, remote.lapsed) = (None, false);
        remote.scores.clear();
        remote.told.clear();
        if goes_on {
            remote.inputs.start(self.epoch);
            remote.next_snapshot = 0;
        } else {
            if hello.gave_up && self.stage.in_run() {
                self.interrupt();
            }
            self.stage = self.waiting_for(seat).unwrap_or(self.stage);
        }
        self.greet(seat, token);
        if self.run.is_some() {
            self.send_whole_world(Some(seat), true);
            let remote = &mut self.remotes[seat];
            remote.catching_up = Some(remote.channel.next_message());
        }
        self.send_stage_to(seat);
    }

    /// What a phone that has just connected needs to know about the room.
    fn greet(&mut self, seat: usize, token: Option<Token>) {
        let room = self.room;
        self.remotes[seat]
            .channel
            .push(control(&ToGuest::Welcome { room, token }));
        self.tell_room(seat);
        self.changed = true;
    }

    /// The stage of a run of two that stands still until this phone is back in it. `None` if there is no run.
    fn waiting_for(&mut self, seat: usize) -> Option<Stage> {
        if let Stage::Paused { by } = self.stage {
            self.paused_by = Some(by);
        }
        let left = match self.stage {
            Stage::Waiting { left, .. } => left,
            _ => WINDOW,
        };
        let seat = seat as u8 + 1;
        let waiting = Stage::Waiting { seat, left };
        self.stage.in_run().then_some(waiting)
    }

    /// A phone has dropped out: hold its seat.
    fn lose(&mut self, seat: usize) {
        let remote = &mut self.remotes[seat];
        if !remote.is_here() {
            return;
        }
        log::info!("the phone in seat {} has gone quiet", seat + 1);
        (remote.lost_at, remote.lapsed) = (Some(self.now), false);
        (remote.catching_up, remote.ready) = (None, remote.ready && remote.again);
        self.changed = true;
        if self.stage.in_run() && self.goes_on {
            self.set_here(seat, false);
        } else if let Some(waiting) = self.waiting_for(seat) {
            self.set_stage(waiting);
        } else if let Stage::Countdown(_) = self.stage {
            self.set_stage(Stage::Lobby);
        }
    }

    /// Tell the rules, once, that this player's phone is missing or back.
    fn set_here(&mut self, seat: usize, here: bool) {
        let remote = &mut self.remotes[seat];
        if remote.away == here {
            remote.away = !here;
            if let Some(run) = &mut self.run {
                run.set_here(seat as u8 + 1, here);
            }
        }
    }

    fn watch_for_silence(&mut self) {
        for seat in 0..self.remotes.len() {
            let r = &self.remotes[seat];
            let quiet = self.now - r.channel.last_heard > SILENCE;
            if r.is_here() && (quiet || !r.link.is_open() || r.channel.is_clogged()) {
                self.lose(seat);
            }
            let r = &mut self.remotes[seat];
            let over = |t: f64| !r.welcomed || self.now - t >= WINDOW as f64;
            if !r.lapsed && r.lost_at.is_some_and(over) {
                r.lapsed = true;
                self.changed = true;
            }
        }
    }

    fn run_timers(&mut self, dt: f32) {
        // In a pause nobody would be told that it is on its feet again: it gets up when the run moves.
        if self.goes_on && self.stage == Stage::Playing {
            for seat in 0..self.remotes.len() {
                if self.has_caught_up(seat) {
                    self.remotes[seat].agreed = self.score();
                    self.set_here(seat, true);
                }
            }
        }
        match &mut self.stage {
            Stage::Countdown(left) | Stage::Resuming(left) => {
                *left -= dt;
                if *left <= 0.0 {
                    self.start_moving();
                }
            }
            Stage::Waiting { left, seat } => {
                *left -= dt;
                let (expired, seat) = (*left <= 0.0, *seat as usize - 1);
                if seat < self.remotes.len() && self.has_caught_up(seat) {
                    self.agreed = self.score();
                    self.remotes[seat].agreed = self.agreed;
                    let next = self
                        .paused_by
                        .take()
                        .map_or(Stage::Resuming(COUNTDOWN), |by| Stage::Paused { by });
                    self.set_stage(next);
                } else if expired {
                    self.interrupt();
                }
            }
            _ => {}
        }
    }

    /// True once, when a phone that has come back has confirmed the whole state of the run.
    fn has_caught_up(&mut self, seat: usize) -> bool {
        let r = &mut self.remotes[seat];
        let done = r.is_here() && r.catching_up.is_some_and(|m| r.channel.has_confirmed(m));
        if done {
            r.catching_up = None;
        }
        done
    }

    // --------------------------------------------------------------------------------------------------------------------------------- the room

    fn seats_ready(&self) -> bool {
        let others = self.remotes.iter().all(|r| r.is_here() && r.ready);
        self.ready && others && (self.is_practice() || !self.remotes.is_empty())
    }

    /// Everybody still here wants to play again. One that has only just dropped out is waited for.
    fn all_want_more(&self) -> bool {
        let mut others = self.remotes.iter().filter(|r| r.is_waited_for());
        self.again && others.all(|r| r.is_here() && r.again)
    }

    /// A run has as many samurai as there are people in the room when it starts.
    fn count_players(&mut self) {
        if !self.is_practice() {
            self.config.players = (1 + self.remotes.len()).max(2) as u8;
        }
    }

    /// Deal with whatever has changed in the room since last time, all at once: whoever has gone from a lobby gives up the seat, those above
    /// move down, everybody is told, and a countdown starts or stops. At most once a frame however much one guest has to say.
    fn settle_room(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        if matches!(self.stage, Stage::Lobby | Stage::Countdown(_)) {
            let before = self.remotes.len();
            self.remotes.retain(|r| !r.left && !r.lapsed);
            if self.remotes.len() < before && self.stage != Stage::Lobby {
                self.set_stage(Stage::Lobby);
            }
        }
        let again = self.all_want_more();
        if again {
            self.back_to_lobby();
        }
        if !self.stage.in_run() {
            self.count_players();
        }
        self.tell_everybody();
        match self.stage {
            Stage::Lobby if self.seats_ready() => {
                // Another place has to be got ready on every phone.
                let same = again && self.prev.place == self.config.place;
                self.start_countdown(if same { COUNTDOWN_AGAIN } else { COUNTDOWN });
            }
            Stage::Countdown(_) if !self.seats_ready() => self.set_stage(Stage::Lobby),
            _ => {}
        }
    }

    fn tell_everybody(&mut self) {
        (0..self.remotes.len()).for_each(|seat| self.tell_room(seat));
    }

    /// Who is in the room, and which of them you are. Not said twice.
    fn tell_room(&mut self, seat: usize) {
        if !self.can_reach(seat) {
            return;
        }
        let me = SeatInfo {
            guest: self.guest.clone(),
            ready: self.ready,
            again: self.again,
            connected: true,
            gone: false,
        };
        let others = self.remotes.iter().map(Remote::seat);
        let message = control(&ToGuest::Room {
            seats: std::iter::once(me).chain(others).collect(),
            you: seat as u8 + 1,
            config: self.config,
        });
        let remote = &mut self.remotes[seat];
        if remote.told != message {
            remote.channel.push(message.clone());
            remote.told = message;
        }
    }

    /// Whether there is any point in saying something to this phone. One that has dropped out may still hear us, and must then learn that it is
    /// not heard, or that it is too late.
    fn can_reach(&self, seat: usize) -> bool {
        let r = &self.remotes[seat];
        !r.left && (!self.goes_on || !r.lapsed)
    }

    /// Whether this phone is sent the run as it happens. One that comes back gets the whole state instead.
    fn follows(&self, seat: usize) -> bool {
        let r = &self.remotes[seat];
        !r.left && (!self.goes_on || r.is_here())
    }

    fn back_to_lobby(&mut self) {
        (self.again, self.goes_on) = (false, false);
        self.remotes.retain(Remote::is_here);
        self.remotes.iter_mut().for_each(|r| r.again = false);
        if self.remotes.is_empty() && !self.is_practice() {
            self.ready = false;
        }
        self.set_stage(Stage::Lobby);
    }

    fn start_countdown(&mut self, seconds: f32) {
        // The first minute and the test scenes are meant to repeat exactly; a real run is not.
        if self.last_seed == Some(self.config.seed)
            && matches!(
                self.config.scenario,
                Scenario::Night | Scenario::Run | Scenario::Tryout
            )
        {
            let mixed =
                (self.config.seed ^ self.config.seed >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            self.config.seed = (mixed ^ mixed >> 27).wrapping_add(0x9e37_79b9_7f4a_7c15);
        }
        self.last_seed = Some(self.config.seed);
        let run = (self.rules.new_run)(self.config);
        self.prev = run.world().clone();
        // Its ticks begin at nought again: whoever was moved in the last run is not drawn as moved in this one.
        self.moved = Moved::default();
        self.run = Some(run);
        self.runs = self.runs.wrapping_add(1);
        self.agreed = Score::default();
        self.paused_by = None;
        self.goes_on = self.remotes.len() > 1;
        self.stage = Stage::Countdown(seconds);
        self.remotes.iter_mut().for_each(Remote::begin);
        // The new seed first, then the world it made, then the word to begin.
        self.tell_everybody();
        self.send_whole_world(None, true);
        self.send_stage();
    }

    fn start_moving(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.acc = 0.0;
        if let Some(run) = &self.run {
            self.prev.clone_from(run.world());
        }
        self.tapped.clear();
        for remote in &mut self.remotes {
            remote.inputs.start(self.epoch);
        }
        self.set_stage(Stage::Playing);
    }

    /// A run of two is over before its end.
    fn interrupt(&mut self) {
        // The guest never saw what happened after the last snapshot it confirmed, so that is where the run counts to.
        self.note_agreed();
        (self.ready, self.again, self.paused_by) = (false, false, None);
        for remote in &mut self.remotes {
            (remote.ready, remote.again, remote.catching_up) = (false, false, None);
        }
        self.set_stage(Stage::Interrupted);
        self.changed = true;
    }

    fn score(&self) -> Score {
        self.run
            .as_ref()
            .map_or(Score::default(), |r| r.world().score)
    }

    fn set_stage(&mut self, stage: Stage) {
        if self.stage == Stage::Playing {
            // The simulation stops here. All phones must stop in the same state, this one too, so this one snapshot may not get lost.
            self.acc = 1.0;
            self.send_whole_world(None, false);
        }
        self.stage = stage;
        self.send_stage();
    }

    fn send_stage(&mut self) {
        (0..self.remotes.len()).for_each(|seat| self.send_stage_to(seat));
    }

    fn send_stage_to(&mut self, seat: usize) {
        if !self.can_reach(seat) {
            return;
        }
        let tick = self.run.as_ref().map_or(0, |r| r.world().tick);
        let score = self.score();
        let remote = &mut self.remotes[seat];
        let (stage, agreed) = match self.stage {
            // The rules gave up on it before the end: for this one the run stopped there.
            Stage::Results | Stage::Interrupted if remote.again => (Stage::Lobby, self.agreed),
            Stage::Results if remote.out => (Stage::Interrupted, remote.agreed),
            Stage::Results => (Stage::Results, score),
            stage => (stage, self.agreed),
        };
        remote.channel.push(control(&ToGuest::Stage {
            stage,
            epoch: self.epoch,
            tick,
            agreed,
        }));
    }

    // --------------------------------------------------------------------------------------------------------------------------------- the run

    fn step(&mut self, dt: f32, input: PlayerInput) {
        if self.stage != Stage::Playing || self.run.is_none() {
            return;
        }
        if let Some(action) = input.action.filter(|_| self.tapped.len() < 3) {
            self.tapped.push_back(action);
        }
        self.acc += dt / DT;
        let ticks = (self.acc as u32).min(MAX_CATCH_UP);
        self.acc = (self.acc - ticks as f32).min(1.0);
        let mv = unpack_mv(pack_mv(input.mv));
        for _ in 0..ticks {
            let action = self.tapped.pop_front();
            let mut inputs = [PlayerInput::default(); MAX_PLAYERS];
            inputs[0] = PlayerInput {
                mv,
                action,
                action_num: if action.is_some() { self.next_num } else { 0 },
            };
            self.next_num += action.is_some() as u32;
            let Some(run) = &mut self.run else { return };
            let next = run.world().tick + 1;
            for (i, (remote, input)) in self.remotes.iter_mut().zip(&mut inputs[1..]).enumerate() {
                let theirs = remote.inputs.take();
                let (mut late, mut sight) = (0, None);
                if !remote.away {
                    *input = theirs;
                    late = remote.late.all(remote.inputs.seen, next);
                    sight = remote.eyes.next(remote.inputs.sure_seen, next);
                }
                run.set_late(i as u8 + 1, late.min(LATE_MOST));
                run.set_sight(i as u8 + 1, late, sight);
            }
            #[cfg(test)]
            if let Some((seq, there)) = self.remotes.first().and_then(|r| r.inputs.used()) {
                self.used.push((next, seq, there));
            }
            self.prev.clone_from(run.world());
            run.step(&inputs);
            let room = run.made_room();
            for (k, s) in run.world().players.iter().enumerate() {
                if room.get(k).is_some_and(|far| *far > FAR_ENOUGH) {
                    let from = &mut self.prev.players[k].pos;
                    let since = run.world().tick as f64 - 1.0;
                    self.moved.begin(k, since, *from, s.pos);
                    *from = s.pos;
                }
            }
            let events: Vec<Event> = run.events().iter().map(|e| e.as_told()).collect();
            self.events.extend_from_slice(&events);
            let (tick, over) = (run.world().tick, run.world().over.is_some());
            let messages = event_messages(tick, &events);
            for event in &events {
                let (Event::SwingStart { player, .. } | Event::PlayerLeft { player }) = *event
                else {
                    continue;
                };
                let seat = (player as usize).checked_sub(1);
                let Some(remote) = seat.and_then(|s| self.remotes.get_mut(s)) else {
                    continue;
                };
                if matches!(event, Event::SwingStart { .. }) {
                    // Aim assist may have turned it. The guest can still follow if it hears before the blade moves, so do not wait for the beat.
                    remote.next_snapshot = remote.next_snapshot.min(tick);
                } else {
                    // Back too late to have caught up in time counts as not back.
                    (remote.out, remote.ready) = (true, false);
                    (remote.catching_up, self.changed) = (None, true);
                    remote.lost_at = remote.lost_at.or(Some(self.now));
                }
            }
            for seat in 0..self.remotes.len() {
                if !self.follows(seat) {
                    continue;
                }
                // All of the tick: they are heard in their order, and one that is lost keeps those after it waiting.
                let hurt = events.iter().any(|e| {
                    matches!(*e, Event::Hurt { player, .. } | Event::Tripped { player, .. } if player as usize == seat + 1)
                });
                let channel = &mut self.remotes[seat].channel;
                for message in messages.iter().cloned() {
                    if hurt {
                        channel.push_twice(message);
                    } else {
                        channel.push(message);
                    }
                }
            }
            if over {
                (self.ready, self.again) = (false, false);
                for remote in &mut self.remotes {
                    (remote.ready, remote.again) = (false, false);
                }
                self.set_stage(Stage::Results);
                self.changed = true;
                return;
            }
        }
    }

    /// The agreed score is the newest that everybody who keeps up with the run has confirmed: the lowest of theirs.
    fn note_agreed(&mut self) {
        self.remotes.iter_mut().for_each(Remote::note_agreed);
        let now = self.score();
        let counts = |r: &&Remote| !self.goes_on || r.keeps_up(now);
        let lowest = self.remotes.iter().filter(counts).map(|r| r.agreed);
        let agreed = lowest.min_by_key(|s| s.ticks).unwrap_or(now);
        if agreed.ticks >= self.agreed.ticks {
            self.agreed = agreed;
        }
    }

    /// Pack the world once, for however many guests. What differs from one to the next goes with it.
    fn pack(&mut self, budget: usize) -> Option<Packed> {
        let world = self.run.as_ref()?.world();
        let own: Vec<Vec<u8>> = self
            .remotes
            .iter()
            .map(|r| snapshot::own_bytes(&r.inputs.report()))
            .collect();
        let longest = own.iter().map(Vec::len).max()?;
        #[cfg(test)]
        {
            self.packed += 1;
        }
        self.shelf.put(world, self.runs);
        Some(Packed {
            tick: world.tick,
            globals: snapshot::pack_globals(world),
            own,
            longest,
            budget,
            told: Vec::new(),
        })
    }

    /// The full state, reliably, to one guest or to all that follow the run.
    fn send_whole_world(&mut self, only: Option<usize>, reset: bool) {
        let Some(mut packed) = self.pack(MAX_MESSAGE - 1) else {
            return;
        };
        for seat in 0..self.remotes.len() {
            if only.is_some_and(|o| o != seat) || !self.follows(seat) {
                continue;
            }
            let remote = &mut self.remotes[seat];
            if reset {
                remote.has_nothing();
            }
            remote.is_sent(packed.tick);
            for (i, part) in packed.parts(&self.shelf, seat, None).iter().enumerate() {
                remote.channel.push(snapshot_message(reset && i == 0, part));
            }
        }
    }

    fn write_links(&mut self) {
        // Made when the first guest is due one, and the same for all that have the same to go by.
        let mut packed: Option<Packed> = None;
        for seat in 0..self.remotes.len() {
            if !self.can_reach(seat) {
                continue;
            }
            let follows = self.follows(seat);
            let now = self.now;
            let remote = &mut self.remotes[seat];
            let mut parts = Vec::new();
            let mut hold = false;
            remote.snapshot_every =
                snapshot_every(self.carrier, remote.channel.rtt(), remote.snapshot_every);
            let alive = now - remote.channel.last_sent >= KEEP_ALIVE;
            if remote.channel.is_full() {
                if alive {
                    let packet = remote.channel.bare(now);
                    self.stats.sent(&packet);
                    remote.link.send(&packet);
                }
                continue;
            }
            if let (Stage::Playing, Some(run), true) = (self.stage, &self.run, follows) {
                let (tick, score) = (run.world().tick, run.world().score);
                if tick >= remote.next_snapshot {
                    // Keep the average rate even when the frame rate is low and uneven: a late one does not push back the next.
                    remote.next_snapshot = (remote.next_snapshot + remote.snapshot_every)
                        .max((tick + 1).saturating_sub(remote.snapshot_every));
                    remote.snapshot_sent(tick, score);
                    let base = remote.base(tick);
                    if packed.is_none() {
                        packed = self.pack(snapshot::PART);
                    }
                    let in_full = base.is_none() && self.carrier == Carrier::Bluetooth;
                    let narrow = in_full && self.remotes[seat].is_narrow();
                    if let (Some(packed), true) = (&packed, narrow) {
                        let part =
                            packed.next_part(&self.shelf, seat, &mut self.remotes[seat], now);
                        parts.extend(part);
                    } else if let Some(packed) = &mut packed {
                        let told = packed.parts(&self.shelf, seat, base);
                        let tagged = |(i, p)| (p, (i == 0).then_some(tick));
                        parts = told.into_iter().enumerate().map(tagged).collect();
                    }
                }
                // Events ride with the next snapshot rather than in packets of their own.
                let last_sent = self.remotes[seat].channel.last_sent;
                hold = parts.is_empty() && now - last_sent < 0.045;
            }
            if hold {
                continue;
            }
            let remote = &mut self.remotes[seat];
            send(remote, &mut self.stats, now, parts, alive);
        }
    }

    pub fn refresh_view(&mut self) {
        let view = &mut self.view;
        view.config = self.config;
        view.phase = match self.stage {
            _ if self.closed.is_some() => Phase::Closed(self.closed.unwrap_or(Closed::Left)),
            Stage::Lobby => Phase::Lobby,
            Stage::Countdown(left) => Phase::Countdown(left),
            Stage::Playing => Phase::Playing,
            Stage::Paused { by } => Phase::Paused { by },
            Stage::Waiting { seat, left } => Phase::Waiting { seat, left },
            Stage::Resuming(left) => Phase::Resuming(left),
            Stage::Results | Stage::Interrupted if self.again => Phase::Lobby,
            Stage::Results => Phase::Results,
            Stage::Interrupted => Phase::Interrupted,
        };
        if let Some(run) = &self.run {
            blend::world(
                &self.prev,
                run.world(),
                self.acc.clamp(0.0, 1.0),
                &mut view.world,
            );
            let now = run.world().tick as f64 - 1.0 + self.acc.clamp(0.0, 1.0) as f64;
            for (k, s) in view.world.players.iter_mut().enumerate() {
                s.pos += self.moved.by(k, now);
            }
        }
        if self.stage == Stage::Interrupted {
            view.world.score = self.agreed;
        }
        view.seats.truncate(1 + self.remotes.len());
        let me = Seat {
            guest: self.guest.clone(),
            ready: self.ready,
            connected: true,
            gone: false,
        };
        set_seat(&mut view.seats, 0, &me);
        view.rtt_ms = None;
        view.partner_left = !self.remotes.is_empty() && self.remotes.iter().all(|r| r.is_gone());
        for (seat, remote) in self.remotes.iter().enumerate() {
            let here = remote.is_here();
            let info = remote.seat().into();
            set_seat(&mut view.seats, seat + 1, &info);
            if let Some(samurai) = view.world.players.get_mut(seat + 1) {
                samurai.connected = here && !matches!(samurai.stance, Stance::Away { .. });
            }
            let rtt = remote.channel.rtt().filter(|_| here);
            view.rtt_ms = view.rtt_ms.max(rtt.map(|s| (s * 1000.0) as u32));
        }
    }

    pub fn carrier(&self) -> Carrier {
        self.carrier
    }

    #[cfg(test)]
    pub fn remote_for_tests(&self, seat: usize) -> &Remote {
        &self.remotes[seat]
    }

    #[cfg(test)]
    pub fn join_ids(&self) -> Vec<u64> {
        self.remotes.iter().map(|r| r.join).collect()
    }

    #[cfg(test)]
    pub fn runs_for_tests(&self) -> u8 {
        self.runs
    }

    /// Say this to everybody, so that it cannot get lost, as a host may that means harm.
    #[cfg(test)]
    pub fn says_for_tests(&mut self, message: &[u8]) {
        let remotes = self.remotes.iter_mut();
        remotes.for_each(|r| r.channel.push(message.to_vec()));
    }

    #[cfg(test)]
    pub fn token_for_tests(&self, seat: usize) -> Token {
        self.remotes[seat - 1].token
    }

    /// What the numbers are made with: a recording only gets into a host that gives the same ones.
    #[cfg(test)]
    pub fn secret_for_tests(&mut self) -> &mut [u8; 16] {
        &mut self.secret
    }
}

/// Over Bluetooth, keep between one and three full snapshots on their way.
fn new_channel(carrier: Carrier, session: u32, now: f64) -> Channel {
    let channel = Channel::new(session, true, now);
    match carrier {
        Carrier::Wifi => channel,
        Carrier::Bluetooth => channel.over_deep_queue(1100, 4000),
    }
}

/// Ticks between snapshots. Over Bluetooth, 20 a second drops to 12 while the confirmations show the round trip past a quarter of a
/// second, which means packets are piling up on the way, and comes back once it is well below that.
pub(crate) fn snapshot_every(carrier: Carrier, rtt: Option<f64>, current: u32) -> u32 {
    if carrier == Carrier::Wifi {
        return 2;
    }
    match rtt {
        Some(rtt) if rtt > SLOW_RTT => SLOW_EVERY,
        Some(rtt) if rtt >= RECOVERED_RTT && current == SLOW_EVERY => SLOW_EVERY,
        _ => BLUETOOTH_EVERY,
    }
}

impl From<SeatInfo> for Seat {
    fn from(info: SeatInfo) -> Seat {
        Seat {
            guest: info.guest,
            ready: info.ready,
            connected: info.connected,
            gone: info.gone,
        }
    }
}

pub fn set_seat(seats: &mut Vec<Seat>, i: usize, seat: &Seat) {
    match seats.get_mut(i) {
        Some(old) if old == seat => {}
        Some(old) => old.clone_from(seat),
        None => seats.push(seat.clone()),
    }
}

fn send(
    remote: &mut Remote,
    stats: &mut Stats,
    now: f64,
    parts: Vec<(Vec<u8>, Option<u32>)>,
    always: bool,
) {
    for packet in remote.channel.packets(now, parts, always) {
        stats.sent(&packet);
        remote.link.send(&packet);
    }
}

/// The session id and hello of a packet that opens a connection: its first reliable message, numbered zero.
fn read_hello(packet: &[u8]) -> Option<(u32, Hello)> {
    let (header, rest) = Header::read(packet)?;
    let (frame, rest) = rest.split_first_chunk::<4>()?;
    let len = u16::from_le_bytes([frame[2], frame[3]]) as usize;
    if header.from_host || header.messages == 0 || frame[..2] != [0, 0] {
        return None;
    }
    match read_message::<ToHost>(rest.get(..len)?)? {
        Message::Control(ToHost::Hello(hello)) => Some((header.session, hello)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_slows_down_past_a_quarter_second_and_recovers() {
        let mut every = snapshot_every(Carrier::Bluetooth, None, 0);
        assert_eq!(every, 3, "20 a second to begin with");
        for (rtt, want) in [
            (0.1, 3),
            (0.24, 3),
            (0.26, 5),
            (0.22, 5),
            (0.19, 5),
            (0.17, 3),
            (0.22, 3),
            (0.9, 5),
            (0.05, 3),
        ] {
            every = snapshot_every(Carrier::Bluetooth, Some(rtt), every);
            assert_eq!(every, want, "at {rtt}");
        }
        assert_eq!(snapshot_every(Carrier::Wifi, Some(0.9), 2), 2);
    }
}
