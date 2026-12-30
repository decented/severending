//! The phone that joins. It draws the host's run a moment late, except its own samurai, which it moves at once.

use crate::channel::Channel;
use crate::host::{set_seat, BLUETOOTH_EVERY, SLOW_EVERY};
use crate::link::Link;
use crate::predict::{Drift, Predictor};
use crate::replica::Replica;
use crate::rules::Rules;
use crate::session::{Connect, Stats, KEEP_ALIVE, SILENCE, WINDOW};
use crate::snapshot::{Globals, InputReport};
use crate::wire::{
    clean_guest, control, event_fits, random, read_challenge, read_message, read_refusal, Hello,
    Message, Nonce, SeatInfo, Stage, ToGuest, ToHost, Token,
};
use crate::{Carrier, Closed, Guest, Phase, Seat, View};
use sev_sim::tune::AWAY_TIME;
use sev_sim::{
    act_at, Arena, Event, Piece, PlayerInput, RunConfig, Samurai, Scenario, Score, Shape, Stall,
    Stance, MAX_PLAYERS, MAX_STALLS,
};

const MAX_READ: usize = 256;
/// Parts of snapshots read in a frame, the newest first. An honest host tells one snapshot of a few parts in that time.
pub(crate) const MOST_PARTS: usize = 12;
/// Events read in a frame, in their order. An honest host has some twenty to tell a second.
pub(crate) const MOST_EVENTS: usize = 256;
/// A Bluetooth radio moves only a packet or two in each direction every 15 ms, however small: send inputs every other tick there.
const BLUETOOTH_INPUTS: f64 = 0.03;
/// Ask for another link if the last one has not led anywhere for this long. A Bluetooth connection can take several seconds to open, and
/// asking again throws the pending one away.
const REDIAL_WIFI: f64 = 3.0;
const REDIAL_BLUETOOTH: f64 = 10.0;
/// How long the first join keeps trying.
const FIRST_WIFI: f64 = 8.0;
const FIRST_BLUETOOTH: f64 = 25.0;
/// How soon to ask again when there was no link to be had.
const RETRY: f64 = 0.25;
/// How soon to ask again for a seat while the others are in a run.
const ASK_AGAIN: f64 = 0.8;
/// How long the host's "wait" holds without being repeated.
const WAITING_KNOWN: f64 = 5.0;
/// After a run is over, how long to keep trying to find the host again for another.
const LINGER: f64 = 60.0;

/// The run is over on the host; this phone shows it once playback gets there.
struct Ending {
    tick: u32,
    by: f64,
}

/// What the player has been told about this run by its events, as far as they would miss it: what goes down with a broken link is told on the
/// way back, if it is still so.
#[derive(Default)]
struct Told {
    down: [bool; MAX_PLAYERS],
    left: [bool; MAX_PLAYERS],
    act: u8,
    over: bool,
}

impl Told {
    /// Take note of an event. False if they have been told already.
    fn is_news(&mut self, event: &Event) -> bool {
        match *event {
            Event::Down { player } => self.down[player as usize] = true,
            Event::Rescued { fallen, .. } => self.down[fallen as usize] = false,
            Event::PlayerLeft { player } => self.left[player as usize] = true,
            Event::Act { act } => self.act = act,
            // The results say so just as well, and can be first.
            Event::RunOver => return !std::mem::replace(&mut self.over, true),
            _ => {}
        }
        true
    }

    /// What they have yet to hear of a run that has come to this without them.
    fn missed(&self, players: &[Samurai], act: u8) -> Vec<Event> {
        let mut news = Vec::new();
        let standing = |s: &Samurai| s.balance > 0 && !matches!(s.stance, Stance::Away { .. });
        for (i, s) in players.iter().enumerate().take(MAX_PLAYERS) {
            let player = i as u8;
            if matches!(s.stance, Stance::Away { t } if t >= AWAY_TIME) {
                if !self.left[i] {
                    news.push(Event::PlayerLeft { player });
                }
            } else if (s.balance == 0) != self.down[i] {
                // Whoever is nearest is the likeliest to have pulled them up.
                let far = |k: &usize| players[*k].pos.distance_squared(s.pos);
                let others = (0..players.len()).filter(|k| *k != i && standing(&players[*k]));
                let by = others.min_by(|a, b| far(a).total_cmp(&far(b)));
                news.push(if s.balance > 0 {
                    let by = by.unwrap_or(i) as u8;
                    Event::Rescued { fallen: player, by }
                } else {
                    Event::Down { player }
                });
            }
        }
        if act > self.act {
            news.push(Event::Act { act });
        }
        news
    }
}

/// The host's newest word on this phone's own samurai.
struct Truth {
    samurai: Samurai,
    stalls: [Stall; MAX_STALLS],
    ticks: u32,
    report: InputReport,
}

pub struct Joined {
    rules: Rules,
    carrier: Carrier,
    guest: Guest,
    connect: Connect,
    link: Option<Box<dyn Link>>,
    channel: Option<Channel>,
    attempt: u32,
    /// Sent with every hello of this session.
    join: u64,
    /// Room and token of the last welcome.
    back: Option<(u64, Token)>,
    /// The number the host last gave us, for every hello from then on.
    echo: Option<Nonce>,
    now: f64,
    /// Welcomed over the current channel, and not silent since.
    connected: bool,
    /// When the current attempt to reach the host began.
    since: f64,
    next_dial: f64,
    /// When the host last said that we get in, only not before its run is over.
    told_to_wait: Option<f64>,
    /// Parts of snapshots read in this frame.
    pub(crate) parts_read: usize,
    pub(crate) events_read: usize,
    /// What was too much for the last frame of the message then read, and its tick. It never is more than one message holds.
    unread: Option<(u32, Vec<Event>)>,
    /// What this frame has brought of a snapshot, if anything: the own samurai goes by it once all that is here has been read.
    news: bool,
    /// The world of another run has come, but not yet the word of how far that run is. Until then the settings and the stage are those of the one before.
    another: bool,
    truth: Option<Truth>,
    /// How long the host has been saying that it cannot hear us.
    unheard: f32,
    gave_up: bool,
    closed: Option<Closed>,

    stage: Stage,
    ending: Option<Ending>,
    told: Told,
    /// The link broke during this run, so its end may have gone down with it.
    broke: bool,
    agreed: Score,
    /// Always one of `seats`, and never the host's.
    seat: u8,
    seats: Vec<SeatInfo>,
    again: bool,
    /// Of the run that is on or being looked at, and what the host has chosen for the next.
    config: RunConfig,
    next: RunConfig,
    pub(crate) replica: Replica,
    pub(crate) predictor: Predictor,

    pub events: Vec<Event>,
    pub view: View,
    pub stats: Stats,
}

impl Joined {
    pub fn new(
        guest: Guest,
        host: Guest,
        connect: Connect,
        carrier: Carrier,
        rules: Rules,
    ) -> Joined {
        let guest = clean_guest(&guest);
        let config = RunConfig {
            players: 2,
            ..Default::default()
        };
        // Something to draw behind the menus until the host sends the real thing.
        let world = (rules.new_run)(config).world().clone();
        let start = world
            .players
            .last()
            .cloned()
            .unwrap_or_else(|| Samurai::at(Default::default()));
        let mut joined = Joined {
            rules,
            carrier,
            connect,
            link: None,
            channel: None,
            attempt: 0,
            join: u64::from_le_bytes(random()),
            back: None,
            echo: None,
            now: 0.0,
            connected: false,
            since: 0.0,
            next_dial: 0.0,
            told_to_wait: None,
            parts_read: 0,
            events_read: 0,
            unread: None,
            news: false,
            another: false,
            truth: None,
            unheard: 0.0,
            gave_up: false,
            closed: None,
            stage: Stage::Lobby,
            ending: None,
            told: Told::default(),
            broke: false,
            agreed: Score::default(),
            seat: 1,
            seats: [clean_guest(&host), guest.clone()]
                .map(|guest| SeatInfo {
                    guest,
                    ready: false,
                    again: false,
                    connected: true,
                    gone: false,
                })
                .into(),
            guest,
            again: false,
            config,
            next: config,
            replica: Replica::new(),
            predictor: Predictor::new(1, start),
            events: Vec::new(),
            view: View {
                world,
                config,
                seats: Vec::new(),
                me: 1,
                phase: Phase::Connecting,
                rtt_ms: None,
                partner_left: false,
            },
            stats: Stats::default(),
        };
        joined.refresh_view();
        joined
    }

    pub fn drift(&self) -> Drift {
        self.predictor.drift
    }

    /// The input, and part of the next, with which this phone draws its own samurai.
    #[cfg(test)]
    pub fn own_input(&self) -> Option<f64> {
        self.predictor.input_clock()
    }

    #[cfg(test)]
    pub fn session_id(&self) -> u32 {
        self.channel.as_ref().map_or(0, |c| c.session)
    }

    // ------------------------------------------------------------------------------------------------------------------------- the app's side

    pub fn set_ready(&mut self, ready: bool) {
        self.seats[self.seat as usize].ready = ready;
        self.tell(ToHost::Ready(ready));
    }

    pub fn pause(&mut self) {
        self.tell(ToHost::Pause);
    }

    pub fn resume(&mut self) {
        self.tell(ToHost::Resume);
    }

    pub fn play_again(&mut self) {
        if !matches!(self.stage, Stage::Results | Stage::Interrupted)
            || self.again
            || self.closed.is_some()
        {
            return;
        }
        self.again = true;
        self.move_on();
        self.seats[self.seat as usize].ready = self.stage == Stage::Results;
        if self.connected {
            self.tell(ToHost::Again);
        } else {
            // One more full window to find the host.
            (self.since, self.next_dial) = (self.now, self.now);
        }
    }

    pub fn leave(&mut self) {
        if self.closed.is_none() {
            self.close(Closed::Left);
            self.say_goodbye();
        }
    }

    fn say_goodbye(&mut self) {
        let (Some(channel), Some(link)) = (&mut self.channel, &mut self.link) else {
            return;
        };
        channel.push(control(&ToHost::Bye));
        // There may be no later frame to repeat it in.
        for _ in 0..3 {
            channel.hurry();
            for packet in channel.packets(self.now, Vec::new(), true) {
                self.stats.sent(&packet);
                link.send(&packet);
            }
        }
    }

    fn tell(&mut self, message: ToHost) {
        if let Some(channel) = self.channel.as_mut().filter(|_| self.connected) {
            channel.push(control(&message));
        }
    }

    fn close(&mut self, why: Closed) {
        self.closed = Some(why);
        self.predictor.stop();
        self.refresh_view();
    }

    // ----------------------------------------------------------------------------------------------------------------------------- every frame

    /// `slept`: more time than `dt` has really passed since the last frame.
    pub fn update(&mut self, dt: f32, input: PlayerInput, slept: bool) {
        self.now += dt as f64;
        if self.closed.is_some() {
            self.flush_goodbye();
            return;
        }
        self.read_link();
        if self.closed.is_some() {
            return;
        }
        self.put_right();
        if slept {
            // Our clock has slipped, and a pile of old snapshots has just arrived at once. Neither says anything about the network.
            self.replica.restart();
        }
        self.keep_connected(dt);
        if let Stage::Countdown(left) | Stage::Resuming(left) | Stage::Waiting { left, .. } =
            &mut self.stage
        {
            *left = (*left - dt).max(0.0);
        }
        self.predictor.have = self.replica.have().map(|tick| tick as u16);
        let payload = self.predictor.update(
            dt,
            input,
            &self.rules,
            self.replica.word(),
            &mut self.events,
        );
        self.write_link(payload);

        let moving = self.connected && self.stage == Stage::Playing && self.ending.is_none();
        let interval = match self.carrier {
            Carrier::Wifi => 2,
            // The host slows down on a slow link: stay far enough behind for what actually arrives.
            Carrier::Bluetooth if self.replica.spacing() >= SLOW_EVERY => SLOW_EVERY,
            Carrier::Bluetooth => BLUETOOTH_EVERY,
        };
        self.replica.advance(dt as f64, self.now, interval, moving);
        let clock = self.predictor.clock().filter(|_| moving);
        self.replica.own = clock.map(|c| c + self.replica.lag);
        self.replica.me = Some((self.seat, self.predictor.view().pos));
        self.replica.show(&mut self.view.world);
        self.predictor.show_others(dt, &mut self.view.world.pieces);
        let first = self.events.len();
        self.replica.take_events(&mut self.events);
        let mut i = first;
        while i < self.events.len() {
            if self.is_own_bump(&self.events[i]) || self.predictor.is_echo(&self.events[i]) {
                self.events.remove(i);
            } else {
                i += 1;
            }
        }
        if self
            .ending
            .as_ref()
            .is_some_and(|e| self.replica.at() >= e.tick as f64 || self.now >= e.by)
        {
            self.ending = None;
            self.stage = Stage::Results;
        }
        self.take_note(first);
        self.refresh_view();
    }

    /// Whoever the own samurai bumps into is told by this phone, as it is drawn: the host's word of it comes later, or is of a bump that was never
    /// seen here. Only what it kicks aside with the foot is not reckoned here, and that is told by the host alone.
    fn is_own_bump(&self, event: &Event) -> bool {
        let Event::Bumped { player, piece, .. } = *event else {
            return false;
        };
        let small = |p: &Piece| !matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs);
        let mut pieces = self.view.world.pieces.iter();
        player == self.seat && !pieces.any(|p| p.id == piece && small(p))
    }

    /// Remember what this frame's events say, and drop an end that has been told. If the word of it went down with the link, the results do.
    fn take_note(&mut self, first: usize) {
        let mut i = first;
        while i < self.events.len() {
            if self.told.is_news(&self.events[i]) {
                i += 1;
            } else {
                self.events.remove(i);
            }
        }
        let over = self.stage == Stage::Results && self.view.world.over.is_some();
        if over && self.broke && self.told.is_news(&Event::RunOver) {
            self.events.push(Event::RunOver);
        }
    }

    /// Say goodbye until the host has heard it, for as long as the app keeps us.
    fn flush_goodbye(&mut self) {
        let (Some(channel), Some(link)) = (&mut self.channel, &mut self.link) else {
            return;
        };
        if self.closed != Some(Closed::Left) || channel.is_settled() {
            return;
        }
        while let Some(packet) = link.recv() {
            channel.receive(self.now, &packet);
        }
        for packet in channel.packets(self.now, Vec::new(), false) {
            link.send(&packet);
        }
    }

    fn read_link(&mut self) {
        (self.parts_read, self.events_read) = (0, 0);
        // What had to wait last time.
        self.listen();
        // What may get lost is read once all of it is here, as only the newest of it counts.
        let mut parts = Vec::new();
        for _ in 0..MAX_READ {
            if self.closed.is_some() {
                return;
            }
            let Some(packet) = self.link.as_mut().and_then(|l| l.recv()) else {
                break;
            };
            let Some(channel) = &mut self.channel else {
                return;
            };
            self.stats.packets_in += 1;
            self.stats.bytes_in += packet.len() as u64;
            if let Some((session, number)) = read_challenge(&packet) {
                if session == channel.session && !self.connected && self.echo != Some(number) {
                    self.echo = Some(number);
                    self.knock();
                }
                continue;
            }
            if let Some((session, why)) = read_refusal(&packet) {
                let removed = why == Some(Closed::Removed);
                if session == channel.session && (removed || !self.connected) {
                    self.refused(why);
                    return;
                }
                continue;
            }
            let Some(lossy) = channel.receive(self.now, &packet) else {
                continue;
            };
            self.listen();
            if self.closed.is_some() || self.channel.is_none() {
                return;
            }
            if !lossy.is_empty() && self.connected {
                parts.push(lossy.to_vec());
            }
        }
        self.take_newest(parts);
    }

    /// Everything that cannot get lost, in its order. After so many parts of snapshots, or so many events, the rest waits for the next frame.
    /// There it is held up: with [`Channel::receive`] nothing more is taken in while too much waits, and the host sends it again.
    fn listen(&mut self) {
        while self.parts_read < MOST_PARTS && self.events_read < MOST_EVENTS {
            if let Some((tick, events)) = self.unread.take() {
                self.take_events(tick, events);
                continue;
            }
            let Some(bytes) = self.channel.as_mut().and_then(|c| c.pop()) else {
                return;
            };
            match read_message::<ToGuest>(&bytes) {
                Some(Message::Control(message)) => {
                    if let Some(message) = message.checked() {
                        // What it says may be about what comes after this. Not before every message: all that takes its time.
                        if self.starts_or_stops(&message) {
                            self.put_right();
                        }
                        self.hear(message);
                    }
                }
                Some(Message::Events(tick, events)) => self.take_events(tick, events),
                Some(Message::Snapshot(reset, part)) => self.take_snapshot(part, reset),
                None => {}
            }
            if self.closed.is_some() {
                return;
            }
        }
    }

    /// The events of one message, or of what is left of it, as far as there is room for them in this frame.
    fn take_events(&mut self, tick: u32, mut events: Vec<Event>) {
        let left = MOST_EVENTS - self.events_read;
        if events.len() > left {
            self.unread = Some((tick, events.split_off(left)));
        }
        // One that says nothing takes its time as well.
        self.events_read += events.len().max(1);
        let arena = Arena::of(self.config.place);
        events.retain(|e| event_fits(e, arena));
        let me = self.seat;
        let mine = |e: &Event| matches!(*e, Event::Hurt { player, .. } | Event::Tripped { player, .. } if player == me);
        if events.iter().any(mine) && !self.replica.is_from_nowhere(tick) {
            self.predictor.is_hurt();
        }
        self.replica.push_events(tick, events, me);
    }

    /// Those of this frame's parts that say something new, but no more than there is time for: the oldest are let go, as if they had been lost.
    fn take_newest(&mut self, parts: Vec<Vec<u8>>) {
        let news = |part: Vec<u8>| Some((self.replica.news(&part)?, part));
        let mut parts: Vec<(u32, Vec<u8>)> = parts.into_iter().filter_map(news).collect();
        let left = MOST_PARTS - self.parts_read.min(MOST_PARTS);
        if parts.len() > left {
            parts.sort_by_key(|p| p.0);
            parts.drain(..parts.len() - left);
        }
        for (_, part) in parts {
            self.take_snapshot(&part, false);
        }
    }

    fn take_snapshot(&mut self, bytes: &[u8], reset: bool) {
        if !reset && self.replica.news(bytes).is_none() {
            return;
        }
        self.parts_read += 1;
        let Some(part) = self.replica.read(bytes) else {
            return;
        };
        let moving = self.stage == Stage::Playing;
        let report = part.report;
        let back = reset && self.replica.run() == Some(part.run);
        if reset && !back {
            // Another run, whether from its beginning or not.
            (self.told, self.broke) = (Told::default(), false);
            self.another = true;
        }
        self.news = true;
        let Some(Globals {
            players,
            stalls,
            score,
            ..
        }) = self.replica.insert(self.now, part, reset, moving)
        else {
            return;
        };
        let night = self.config.scenario == Scenario::Night;
        let act = if night { act_at(score.ticks) } else { 0 };
        if reset && !back {
            self.told.act = act;
        }
        if back {
            for event in self.told.missed(&players, act) {
                self.told.is_news(&event);
                self.events.push(event);
            }
        }
        let Some(truth) = players.get(self.seat as usize) else {
            return;
        };
        if reset {
            self.truth = None;
            self.predictor.place(truth.clone(), stalls, score.ticks);
        } else {
            self.truth = Some(Truth {
                samurai: truth.clone(),
                stalls,
                ticks: score.ticks,
                report,
            });
        }
    }

    /// The own samurai starts from the host's newest word, among everybody as they are by the same word: a snapshot comes in several parts, and the
    /// samurai are in the first.
    fn put_right(&mut self) {
        if !std::mem::take(&mut self.news) {
            return;
        }
        let word = self.replica.word();
        if let Some(t) = self.truth.take() {
            self.predictor
                .correct(&t.samurai, t.stalls, t.ticks, &t.report, &self.rules, word);
        } else {
            self.predictor.again(&self.rules, word);
        }
    }

    /// Whether the own samurai starts or stops by this. After it there is nothing to be worked out again, so that is no way to have it done often.
    fn starts_or_stops(&self, message: &ToGuest) -> bool {
        match message {
            ToGuest::Stage { .. } | ToGuest::Bye => true,
            ToGuest::Room { seats, you, .. } => {
                self.stage.in_run() && seats.get(*you as usize).is_some_and(|s| s.gone)
            }
            ToGuest::Welcome { .. } => false,
        }
    }

    fn hear(&mut self, message: ToGuest) {
        match message {
            ToGuest::Welcome { room, token } => {
                self.connected = true;
                self.told_to_wait = None;
                self.gave_up = false;
                self.unheard = 0.0;
                if let Some(token) = token {
                    self.back = Some((room, token));
                }
                if let Some(link) = &mut self.link {
                    link.confirmed();
                }
                if self.again {
                    self.tell(ToHost::Again);
                }
            }
            ToGuest::Room { seats, you, config } => {
                (self.seats, self.next) = (seats, config);
                // In a run it is for the one after. Whoever was out of touch as this one ended has yet to hear so.
                if !self.stage.in_run() {
                    self.move_on();
                }
                self.sit(you);
                if self.stage.in_run() && self.seats[self.seat as usize].gone {
                    // Back, but too late: the others play on without this phone.
                    self.sit_out();
                }
            }
            ToGuest::Stage {
                stage,
                epoch,
                tick,
                agreed,
            } => {
                // The settings change with the stage, neither before nor after it: whoever missed all of a run would see its results as those of the run
                // before, or that run as if they were in it. The host tells its settings before it sends a world.
                let another = std::mem::take(&mut self.another);
                if another {
                    self.config = self.next;
                    self.predictor.set_place(self.config.place);
                }
                self.agreed = agreed;
                self.ending = None;
                self.unheard = 0.0;
                let half_trip = self
                    .channel
                    .as_ref()
                    .and_then(|c| c.rtt())
                    .unwrap_or(0.0)
                    .min(1.0) as f32
                    / 2.0;
                match stage {
                    Stage::Playing => {
                        self.predictor.start(epoch);
                        self.replica.restart();
                    }
                    _ => self.predictor.stop(),
                }
                self.stage = match stage {
                    // The other players are still being shown a moment ago: let them get to the end first. Not if this phone was playing in another run.
                    Stage::Results if self.stage == Stage::Playing && !another => {
                        self.ending = Some(Ending {
                            tick,
                            by: self.now + 1.0,
                        });
                        Stage::Playing
                    }
                    Stage::Countdown(left) => Stage::Countdown((left - half_trip).max(0.0)),
                    Stage::Resuming(left) => Stage::Resuming((left - half_trip).max(0.0)),
                    other => other,
                };
                if !matches!(stage, Stage::Results | Stage::Interrupted) {
                    self.again = false;
                }
                self.move_on();
            }
            ToGuest::Bye => self.close(Closed::HostLeft),
        }
    }

    /// What the host has chosen for the next run becomes ours, unless the last one is still being looked at: that stays what it was, or its
    /// lanterns would be kept for a place where nobody won them.
    fn move_on(&mut self) {
        let over =
            matches!(self.stage, Stage::Results | Stage::Interrupted) || self.ending.is_some();
        if self.again || !over {
            self.config = self.next;
            self.predictor.set_place(self.config.place);
        }
    }

    /// Take this seat. Those above one that has been left move down, before a run and never during one.
    fn sit(&mut self, seat: u8) {
        if std::mem::replace(&mut self.seat, seat) == seat {
            return;
        }
        self.predictor.set_player(seat);
        // That was about whoever sits there now.
        self.truth = None;
        if let Some(samurai) = self.view.world.players.get(seat as usize) {
            let (stalls, ticks) = (self.view.world.stalls, self.view.world.score.ticks);
            self.predictor.place(samurai.clone(), stalls, ticks);
        }
    }

    /// The host will not have us now. `None`: not before the run is over that the others are in.
    fn refused(&mut self, why: Option<Closed>) {
        let over = matches!(self.stage, Stage::Results | Stage::Interrupted);
        match why {
            Some(Closed::Removed) => self.close(Closed::Removed),
            _ if self.stage.in_run() || over && !self.again => self.sit_out(),
            Some(why) => self.close(why),
            // Wait for them, for as long as it takes.
            None => {
                (self.since, self.next_dial) = (self.now, self.now + ASK_AGAIN);
                self.told_to_wait = Some(self.now);
            }
        }
    }

    /// The host is there and lets us in at the next break. Not so any more once it has been silent for a while.
    pub fn waits_for_a_break(&self) -> bool {
        self.phase() == Phase::Connecting
            && self
                .told_to_wait
                .is_some_and(|t| self.now - t < WAITING_KNOWN)
    }

    /// The host is there but has moved on without us. The run just played still deserves its last screen.
    fn sit_out(&mut self) {
        self.give_up();
        self.predictor.stop();
        if self.connected {
            (self.connected, self.broke, self.since) = (false, true, self.now);
        }
        self.next_dial = f64::INFINITY;
        (self.link, self.channel) = (None, None);
    }

    /// The window ran out with the run unfinished.
    fn give_up(&mut self) {
        if self.stage.in_run() {
            if let Some(score) = self.replica.newest_score() {
                self.agreed = score;
            }
            self.stage = Stage::Interrupted;
            self.ending = None;
            self.gave_up = true;
        }
    }

    fn keep_connected(&mut self, dt: f32) {
        if self.connected {
            // The host may have lost us while we still hear it: during a run it waits for us, otherwise it only shows our seat as empty.
            let waiting_for_me =
                matches!(self.stage, Stage::Waiting { seat, .. } if seat == self.seat);
            let missed = waiting_for_me || !self.seats[self.seat as usize].connected;
            self.unheard = if missed { self.unheard + dt } else { 0.0 };
            let quiet = self
                .channel
                .as_ref()
                .is_none_or(|c| self.now - c.last_heard > SILENCE || c.is_clogged());
            let open = self.link.as_ref().is_some_and(|l| l.is_open());
            if open && !quiet && self.unheard < SILENCE as f32 {
                return;
            }
            log::info!("lost the host");
            self.connected = false;
            self.broke = true;
            self.since = self.now;
            self.predictor.stop();
            if open {
                // It may come back to life: try over the same link first, then over a new one.
                self.knock();
                self.next_dial = self.now + 1.0;
            } else {
                self.next_dial = self.now;
            }
        }

        let tried = self.now - self.since;
        let (first, redial) = match self.carrier {
            Carrier::Wifi => (FIRST_WIFI, REDIAL_WIFI),
            Carrier::Bluetooth => (FIRST_BLUETOOTH, REDIAL_BLUETOOTH),
        };
        match self.stage {
            _ if self.back.is_none() && tried >= first => return self.close(Closed::Unreachable),
            _ if self.back.is_none() => {}
            stage if stage.in_run() && tried >= WINDOW as f64 => self.give_up(),
            stage if stage.in_run() => {}
            Stage::Results | Stage::Interrupted if !self.again => {
                if tried >= LINGER {
                    return;
                }
            }
            _ if tried >= WINDOW as f64 => return self.close(Closed::Unreachable),
            _ => {}
        }
        if self.link.as_ref().is_some_and(|l| !l.is_open()) {
            self.link = None;
            self.next_dial = self.next_dial.min(self.now + RETRY);
        }
        if self.now >= self.next_dial {
            match (self.connect)() {
                Some(link) => {
                    self.link = Some(link);
                    self.next_dial = self.now + redial;
                    self.knock();
                }
                None => self.next_dial = self.now + RETRY,
            }
        }
    }

    /// Introduce ourselves over the current link, as a new connection.
    fn knock(&mut self) {
        self.attempt += 1;
        let mut channel = Channel::new(u32::from_le_bytes(random()), false, self.now);
        if self.carrier == Carrier::Bluetooth {
            // A second of inputs at least: only a radio that has stopped should hold them back.
            channel = channel.over_deep_queue(1500, 3000);
        }
        let mut hello = Hello {
            guest: self.guest.clone(),
            back: self.back.map(|b| b.0),
            join: self.join,
            attempt: self.attempt,
            gave_up: self.gave_up,
            echo: self.echo,
            proof: None,
        };
        hello.proof = self
            .back
            .map(|(_, token)| hello.signed(&token, channel.session));
        channel.push(control(&ToHost::Hello(hello)));
        (self.channel, self.unread) = (Some(channel), None);
    }

    fn write_link(&mut self, payload: Option<Vec<u8>>) {
        let (Some(channel), Some(link)) = (&mut self.channel, &mut self.link) else {
            return;
        };
        let quiet = self.now - channel.last_sent;
        let alive = self.connected && quiet >= KEEP_ALIVE;
        if channel.is_full() {
            if alive {
                let packet = channel.bare(self.now);
                self.stats.sent(&packet);
                link.send(&packet);
            }
            return;
        }
        // Every payload repeats the last ten inputs, so skipping some loses nothing. An action does not wait.
        let pace = self.carrier == Carrier::Bluetooth
            && quiet < BLUETOOTH_INPUTS
            && !self.predictor.has_news();
        let lossy = payload
            .filter(|_| self.connected && !pace)
            .map(|p| (p, None));
        if lossy.is_some() {
            self.predictor.told();
        }
        for packet in channel.packets(self.now, lossy.into_iter().collect(), alive) {
            self.stats.sent(&packet);
            link.send(&packet);
        }
    }

    fn phase(&self) -> Phase {
        if let Some(why) = self.closed {
            return Phase::Closed(why);
        }
        if self.back.is_none() {
            return Phase::Connecting;
        }
        match self.stage {
            Stage::Lobby | Stage::Countdown(_) if !self.connected => Phase::Connecting,
            Stage::Results | Stage::Interrupted if self.again && !self.connected => {
                Phase::Connecting
            }
            Stage::Results | Stage::Interrupted if self.again => Phase::Lobby,
            Stage::Results => Phase::Results,
            Stage::Interrupted => Phase::Interrupted,
            _ if !self.connected => Phase::Waiting {
                seat: 0,
                left: (WINDOW - (self.now - self.since) as f32).max(0.0),
            },
            Stage::Lobby => Phase::Lobby,
            Stage::Countdown(left) => Phase::Countdown(left),
            Stage::Playing => Phase::Playing,
            Stage::Paused { by } => Phase::Paused { by },
            Stage::Waiting { seat, left } => Phase::Waiting { seat, left },
            Stage::Resuming(left) => Phase::Resuming(left),
        }
    }

    pub fn refresh_view(&mut self) {
        let phase = self.phase();
        let view = &mut self.view;
        view.phase = phase;
        view.config = self.config;
        view.world.place = self.config.place;
        view.me = self.seat;
        // Before the first run there may be more people in the room than in the world behind the menus.
        let starts = &Arena::of(self.config.place).player_starts;
        for i in view.world.players.len()..=self.seat as usize {
            let at = starts.get(i).copied().unwrap_or_default();
            view.world.players.push(Samurai::at(at));
        }
        view.seats.truncate(self.seats.len());
        for (i, info) in self.seats.iter().enumerate() {
            let me = i == self.seat as usize;
            let mut seat = Seat::from(info.clone());
            seat.connected = me || seat.connected && (self.connected || self.back.is_none());
            seat.gone &= !me;
            if let Some(samurai) = view.world.players.get_mut(i) {
                let away = matches!(samurai.stance, Stance::Away { .. });
                samurai.connected = seat.connected && !(away && !me);
            }
            set_seat(&mut view.seats, i, &seat);
        }
        if let Some(samurai) = view.world.players.get_mut(self.seat as usize) {
            *samurai = self.predictor.view();
            self.predictor.is_drawn();
        }
        if matches!(self.stage, Stage::Interrupted | Stage::Results) && self.back.is_some() {
            view.world.score = self.agreed;
        }
        let rtt = self
            .channel
            .as_ref()
            .filter(|_| self.connected)
            .and_then(|c| c.rtt());
        view.rtt_ms = rtt.map(|s| (s * 1000.0) as u32);
    }

    pub fn carrier(&self) -> Carrier {
        self.carrier
    }
}
