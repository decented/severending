//! What a phone that joined has in its records afterwards, over the real session, with the save read again from the disk: what somebody honest has
//! played counts even if they missed the beginning or had given up in between, a game they were never in counts for nothing, and for the rest the host is
//! believed.

use sev_net::{Guest, Phase, Room, Session, View};
use sev_sim::{lanterns, End, Event, Place, PlayerInput, RunConfig, Scenario, Score, TICK_HZ};
use severending::audio_glue::Audio;
use severending::bot::Bot;
use severending::cli::Options;
use severending::game::{FrameIn, Game, Insets, TouchPhase};
use severending::net_glue::Run;
use severending::platform::Desktop;
use severending::render_glue::library;
use severending::settings::{Save, PLACE};
use severending::ui::menus::Cmd;
use std::cell::Cell;
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const DT: f32 = 1.0 / 60.0;

/// Between one phone and the host: passes everything on, or nothing, or holds back what the host says until it is let go.
struct Relay {
    near: UdpSocket,
    far: UdpSocket,
    phone: Option<SocketAddr>,
    host: SocketAddr,
    up: bool,
    held: Option<Vec<Vec<u8>>>,
    /// What carries the phone's "again" does not get through, and how often that was so.
    no_again: bool,
    dropped: u32,
    /// Nor does what carries the first word from now on that begins like this, and nothing else is held up by that. Which one it is: the connection and the
    /// number of the message.
    no_word: Option<&'static [u8]>,
    word: Option<(Vec<u8>, u16)>,
    dropped_words: u32,
    /// What the host said meanwhile and what got through.
    passed: u32,
}

/// "Again" from a phone, and "the game goes on" from the host, as they are written.
const AGAIN: &[u8] = &[0, 4];
const MOVES: &[u8] = &[0, 2, 2];

/// The messages in a packet that are sent until they are confirmed, by number.
fn messages(packet: &[u8]) -> Vec<(u16, &[u8])> {
    let mut found = Vec::new();
    let (Some(&flags), Some(mut rest)) = (packet.get(15), packet.get(16..)) else {
        return found;
    };
    for _ in 0..flags & 31 {
        let Some((head, after)) = rest.split_at_checked(4) else {
            break;
        };
        let len = u16::from_le_bytes([head[2], head[3]]) as usize;
        let Some((message, after)) = after.split_at_checked(len) else {
            break;
        };
        found.push((u16::from_le_bytes([head[0], head[1]]), message));
        rest = after;
    }
    found
}

impl Relay {
    fn new(host: SocketAddr) -> Relay {
        let open = || {
            let s = UdpSocket::bind("127.0.0.1:0").unwrap();
            s.set_nonblocking(true).unwrap();
            s
        };
        Relay {
            near: open(),
            far: open(),
            phone: None,
            host,
            up: true,
            held: None,
            no_again: false,
            dropped: 0,
            no_word: None,
            word: None,
            dropped_words: 0,
            passed: 0,
        }
    }
    fn pump(&mut self) {
        let mut b = [0; 2048];
        while let Ok((n, from)) = self.near.recv_from(&mut b) {
            self.phone = Some(from);
            let lost = self.no_again && messages(&b[..n]).iter().any(|m| m.1 == AGAIN);
            self.dropped += lost as u32;
            if self.up && !lost {
                let _ = self.far.send_to(&b[..n], self.host);
            }
        }
        while let Ok((n, _)) = self.far.recv_from(&mut b) {
            if let Some(held) = &mut self.held {
                held.push(b[..n].to_vec());
            } else if self.up && self.is_the_word(&b[..n]) {
                self.dropped_words += 1;
            } else if let (true, Some(to)) = (self.up, self.phone) {
                let _ = self.near.send_to(&b[..n], to);
                self.passed += self.no_word.is_some() as u32;
            }
        }
    }
    fn is_the_word(&mut self, packet: &[u8]) -> bool {
        let Some(begins) = self.no_word else {
            return false;
        };
        let (words, of) = (messages(packet), &packet[2..6]);
        if self.word.is_none() {
            let word = words.iter().find(|m| m.1.starts_with(begins));
            self.word = word.map(|m| (of.to_vec(), m.0));
        }
        let it = self.word.as_ref();
        it.is_some_and(|(from, n)| from == of && words.iter().any(|m| m.0 == *n))
    }
    fn let_go(&mut self) {
        for words in self.held.take().unwrap() {
            let _ = self.near.send_to(&words, self.phone.unwrap());
        }
    }
}

/// Somebody at a phone: a capable player, or nobody.
struct Seat(Session, Option<Bot>);

impl Seat {
    fn step(&mut self, dt: f32) {
        let input = self.1.as_mut().map(|b| b.input(self.0.view(), dt));
        self.0.update(dt, input.unwrap_or_default());
    }
}

/// The session of the phone that is looked at. If there is something in `lie`, a changed host says that the game is over and that this was it.
struct Joined {
    seat: Seat,
    view: View,
    lie: Rc<Cell<Option<Score>>>,
    dt: Rc<Cell<f32>>,
    /// Whoever holds it has put it down.
    idle: Rc<Cell<bool>>,
}

impl Run for Joined {
    fn update(&mut self, _: f32, _: PlayerInput) {
        if self.idle.get() {
            self.seat.1 = None;
        }
        self.seat.step(self.dt.get());
        self.view = self.seat.0.view().clone();
        if let Some(score) = self.lie.get() {
            self.view.phase = Phase::Results;
            (self.view.world.score, self.view.world.rescues) = (score, 0);
            self.view.world.over = Some(End::Bell);
        }
    }
    fn view(&self) -> &View {
        &self.view
    }
    fn drain_events(&mut self) -> Vec<Event> {
        self.seat.0.drain_events()
    }
    fn set_ready(&mut self, ready: bool) {
        self.seat.0.set_ready(ready);
    }
    fn start_now(&mut self) {}
    fn pause(&mut self) {
        self.seat.0.pause();
    }
    fn resume(&mut self) {
        self.seat.0.resume();
    }
    fn play_again(&mut self) {
        self.seat.0.play_again();
    }
    fn leave(&mut self) {
        self.seat.0.leave();
    }
}

fn person(name: &str) -> Guest {
    Guest {
        name: name.into(),
        crest: 1,
    }
}

struct Table {
    host: Seat,
    others: Vec<Seat>,
    relay: Relay,
    g: Game,
    dir: PathBuf,
    lie: Rc<Cell<Option<Score>>>,
    /// Seconds from one picture to the next on the phone.
    dt: Rc<Cell<f32>>,
    idle: Rc<Cell<bool>>,
    /// The app is behind something else: it draws nothing and only keeps in touch.
    hidden: bool,
    /// How large the picture is drawn, in pixels to a point.
    ppp: f32,
    /// Pictures in which the phone was in the running game.
    playing: u32,
    /// What the phone has shown, one after the other.
    shown: Vec<String>,
    n: u32,
}

impl Table {
    /// Everybody is in the room and ready: a host, `others` and the phone that is looked at, behind the relay.
    fn new(port: u16, seed: u64, others: usize, able: bool) -> Table {
        let mut t = Table::open(port, seed, others, able);
        t.begin(2 + others);
        t
    }

    fn open(port: u16, seed: u64, others: usize, able: bool) -> Table {
        let bot = || able.then(Bot::default);
        let config = RunConfig {
            scenario: Scenario::Night,
            seed,
            ..RunConfig::default()
        };
        let host = Session::host_wifi_on(person("Heron"), config, port).unwrap();
        let addr: SocketAddr = ([127, 0, 0, 1], host.local_addr().unwrap().port()).into();
        let relay = Relay::new(addr);
        let near = relay.near.local_addr().unwrap();
        let session = Session::join_wifi(person("Crane"), &Room::at(near));
        let (models, _) = library(config.place);
        let opts = Options {
            seed: Some(5),
            ..Options::default()
        };
        let name = format!("severending-keeps-{}-{port}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let (desktop, silent) = (Box::new(Desktop), Audio::silent());
        let mut g = Game::new(opts, Some(dir.clone()), &models, desktop, silent);
        let (lie, dt) = (Rc::new(Cell::new(None)), Rc::new(Cell::new(DT)));
        let idle = Rc::new(Cell::new(false));
        g.run = Some(Box::new(Joined {
            view: session.view().clone(),
            seat: Seat(session, bot()),
            lie: lie.clone(),
            dt: dt.clone(),
            idle: idle.clone(),
        }));
        let join = |_| Seat(Session::join_wifi(person("Otter"), &Room::at(addr)), bot());
        Table {
            host: Seat(host, bot()),
            others: (0..others).map(join).collect(),
            relay,
            g,
            dir,
            lie,
            dt,
            idle,
            hidden: false,
            ppp: 1.0,
            playing: 0,
            shown: Vec::new(),
            n: 0,
        }
    }

    fn begin(&mut self, seats: usize) {
        self.until(|t| {
            let all = t.host.0.view().seats.len() == seats && t.phase() == Phase::Lobby;
            all && t.host.0.view().phase == Phase::Lobby
        });
        self.host.0.set_ready(true);
        self.others.iter_mut().for_each(|o| o.0.set_ready(true));
        self.g.run.as_mut().unwrap().set_ready(true);
        self.until(|t| matches!(t.host.0.view().phase, Phase::Countdown(_)));
        self.playing = 0;
    }

    fn step(&mut self) {
        for s in std::iter::once(&mut self.host).chain(&mut self.others) {
            s.step(DT);
            s.0.drain_events();
        }
        self.relay.pump();
        if self.hidden {
            assert!(self.g.background_tick(self.dt.get()));
        } else {
            let (_, ppp) = self.g.frame(&FrameIn {
                dt: self.dt.get(),
                size_px: (2400, 1080),
                native_ppp: 2.625,
                mm_per_px: 0.06,
                insets: Insets::default(),
            });
            self.ppp = ppp;
        }
        self.relay.pump();
        std::thread::sleep(Duration::from_micros(200));
        self.playing += (self.phase() == Phase::Playing) as u32;
        let phase = format!("{:?}", self.phase());
        let phase = phase.split(['(', ' ']).next().unwrap();
        if self.shown.last().is_none_or(|s| s != phase) {
            self.shown.push(phase.into());
        }
        self.n += 1;
        assert!(self.n < 60_000, "it does not end: {:?}", self.phase());
    }

    fn until(&mut self, done: impl Fn(&Table) -> bool) {
        while !done(self) {
            self.step();
        }
    }

    fn phase(&self) -> Phase {
        self.g.run.as_ref().unwrap().view().phase
    }
    /// Which game it is, by the host and by the phone.
    fn seeds(&self) -> (u64, u64) {
        let phone = self.g.run.as_ref().unwrap().view().config.seed;
        (self.host.0.view().config.seed, phone)
    }
    fn ticks(&self) -> u32 {
        self.host.0.view().world.score.ticks
    }
    fn over(&self) -> bool {
        self.host.0.view().phase == Phase::Results
    }

    /// The game moves for so many seconds, and the link goes just before it does. Then the host pauses until the phone is there again, and lets it go
    /// on. False if it ended meanwhile.
    fn misses(&mut self, seconds: f32) -> bool {
        self.until(|t| {
            matches!(t.host.0.view().phase, Phase::Countdown(left) | Phase::Resuming(left) if left < 0.2)
        });
        self.relay.up = false;
        self.until(|t| t.host.0.view().phase == Phase::Playing);
        let to = self.ticks() + (seconds * TICK_HZ as f32) as u32;
        self.until(|t| t.ticks() >= to || t.over());
        if !self.over() {
            self.host.0.pause();
        }
        self.relay.up = true;
        if self.over() {
            return false;
        }
        self.until(|t| t.phase() == Phase::Paused { by: 0 });
        (0..60).for_each(|_| self.step());
        self.host.0.resume();
        true
    }

    /// In a pause the phone is out of touch. What it asks after seven seconds gets through, and the answer is on its way until it has given up at ten:
    /// then it is back in the game that it has just been told is broken off.
    fn is_let_in_after_giving_up(&mut self) {
        // Its next try is due as it gives up, and would be the same moment with even pictures. These leave two between.
        self.dt.set(0.016);
        self.relay.up = false;
        self.until(|t| matches!(t.phase(), Phase::Waiting { seat: 0, left } if left < 3.5));
        (self.relay.up, self.relay.held) = (true, Some(Vec::new()));
        self.until(|t| t.phase() == Phase::Interrupted);
        self.relay.let_go();
        (0..10).for_each(|_| self.step());
        assert_eq!(self.phase(), Phase::Paused { by: 0 }, "not let in");
        self.dt.set(DT);
    }

    /// The lanterns and the best night, as they are found when the app is opened again.
    fn on_disk(&self) -> (u8, u32) {
        let save = Save::load(&self.dir);
        (
            save.lanterns_at(PLACE),
            save.bests.get(PLACE).map_or(0, |b| b.night),
        )
    }

    /// What the host has at the end, by the rules.
    fn won(&self) -> (u8, u32) {
        let v = self.host.0.view();
        let total = v.world.score.total(v.config.passages);
        (lanterns(&v.world, &v.config), total)
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Twice the others begin without this phone and wait for it in a pause, and it is there for all the rest. The night is theirs like everybody else's.
#[test]
fn whoever_missed_the_beginning_keeps_the_night() {
    let mut wrong = Vec::new();
    let lasted = (0..8).any(|k| {
        let mut t = Table::new(41_341 + k, 11 + k as u64, 1, true);
        assert!(t.misses(8.5) && t.misses(8.5));
        assert_eq!(t.playing, 0, "it has not been in it yet");
        t.until(|t| t.over() && t.phase() == Phase::Results);
        (0..60).for_each(|_| t.step());
        let (won, here) = (t.won(), t.playing / TICK_HZ);
        let what = format!(
            "{} s, {here} s of them here: {won:?} won, {:?} kept",
            t.ticks() / TICK_HZ,
            t.on_disk()
        );
        println!("{what}");
        if t.on_disk() != won {
            wrong.push(what);
        }
        won.0 != 0
    });
    assert!(lasted, "no night was lasted");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Near the end of a night the phone gives up in a pause and is let in again after all. Then it misses what is left and is back for the results: it has
/// been in that game, so the night is theirs. Being told of the end again adds nothing.
#[test]
fn whoever_gave_up_and_came_back_to_the_same_game_keeps_the_night() {
    let mut wrong = Vec::new();
    let lasted = (0..8).any(|k| {
        let mut t = Table::new(41_441 + k, 11 + k as u64, 1, true);
        t.until(|t| t.ticks() >= 296 * TICK_HZ || t.over());
        if t.over() {
            return false;
        }
        t.host.0.pause();
        t.until(|t| t.phase() == Phase::Paused { by: 0 });
        let played = t.playing;
        t.is_let_in_after_giving_up();
        t.host.0.resume();
        t.until(|t| matches!(t.phase(), Phase::Resuming(left) if left < 0.2));
        t.relay.up = false;
        t.until(Table::over);
        assert!(matches!(t.phase(), Phase::Waiting { seat: 0, .. }));
        t.relay.up = true;
        t.until(|t| t.phase() == Phase::Results);
        (0..60).for_each(|_| t.step());
        assert_eq!(t.playing, played, "it was in the running game again");
        let (won, kept) = (t.won(), t.on_disk());
        let what = format!(
            "{} s, {} s of them here: {won:?} won, {kept:?} kept",
            t.ticks() / TICK_HZ,
            played / TICK_HZ
        );
        println!("{what}");
        for _ in 0..2 {
            t.relay.up = false;
            (0..3 * TICK_HZ).for_each(|_| t.step());
            t.relay.up = true;
            (0..5 * TICK_HZ).for_each(|_| t.step());
            assert_eq!(t.on_disk(), kept, "told again");
        }
        if kept != won {
            wrong.push(what);
        }
        won.0 != 0
    });
    assert!(lasted, "no night was lasted");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The host's own app, for what it makes of a choice in the open room: what it tells the session is kept here.
struct Chooser {
    view: View,
    told: Rc<Cell<Option<RunConfig>>>,
}

impl Run for Chooser {
    fn update(&mut self, _: f32, _: PlayerInput) {}
    fn view(&self) -> &View {
        &self.view
    }
    fn drain_events(&mut self) -> Vec<Event> {
        Vec::new()
    }
    fn set_ready(&mut self, _: bool) {}
    fn start_now(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn play_again(&mut self) {}
    fn set_config(&mut self, config: RunConfig) {
        self.told.set(Some(config));
    }
    fn leave(&mut self) {}
}

/// What the app tells the session when the host picks what is picked already. `fixed`: a seed from the command line.
fn picks_the_same(view: &View, fixed: Option<u64>, by_place: bool) -> RunConfig {
    let (models, _) = library(view.config.place);
    let opts = Options {
        seed: fixed,
        ..Options::default()
    };
    let mut g = Game::new(opts, None, &models, Box::new(Desktop), Audio::silent());
    let told = Rc::new(Cell::new(None));
    g.run = Some(Box::new(Chooser {
        view: view.clone(),
        told: told.clone(),
    }));
    if by_place {
        g.perform(Cmd::WhereTo);
        g.perform(Cmd::ChoosePlace(view.config.place));
    } else {
        g.perform(Cmd::Mode(view.config.scenario == Scenario::Run));
    }
    told.get().expect("the session was told")
}

/// The answer to what the phone asked before it gave up: the welcome is there first, and the word that the game stands in a pause comes `late` pictures
/// after it, or is lost and sent again. With `tap`, a finger comes up from "Back to the room" in the first picture after the welcome.
fn lets_go_in_the_gap(t: &mut Table, late: Option<u32>, tap: bool) {
    // Which connection a packet belongs to; the last one is that of the answer. The first of them is a short word, the second has the welcome.
    let of = |p: &[u8]| p[2..6].to_vec();
    let mut held = t.relay.held.take().unwrap();
    let newest = of(held.last().unwrap());
    let first = held.iter().position(|p| of(p) == newest).unwrap();
    let rest = held.split_off(first + 2);
    let to = t.relay.phone.unwrap();
    let at = (1200.0 - 95.0 * t.ppp, 540.0 + 99.0 * t.ppp);
    t.relay.up = false;
    if tap {
        t.g.touch(7, TouchPhase::Down, at, 0.0);
    }
    t.step();
    if tap {
        t.g.touch(7, TouchPhase::Up, at, 0.0);
    }
    for p in &held {
        let _ = t.relay.near.send_to(p, to);
    }
    for n in 0..100 {
        if late == Some(n) {
            for p in &rest {
                let _ = t.relay.near.send_to(p, to);
            }
        }
        t.relay.up |= n > 0 && late.is_none_or(|l| n >= l);
        t.step();
    }
}

/// As before, but in the moment between being let in and being told that the game stands in a pause, a finger taps "Back to the room". The room is on the
/// screen for a moment, and then the same game again: it is still theirs. Without the tap nothing else may come of it.
#[test]
fn a_tap_on_back_to_the_room_as_the_game_comes_back_costs_nothing() {
    let (mut wrong, mut taps) = (Vec::new(), 0);
    let ways = [Some(3), Some(12), None].map(|late| [(late, false), (late, true)]);
    for (k, (late, tap)) in ways.into_iter().flatten().enumerate() {
        let mut t = Table::new(41_461 + k as u16, 11, 1, true);
        t.until(|t| t.ticks() >= 296 * TICK_HZ || t.over());
        assert!(!t.over(), "the night is lost already");
        t.host.0.pause();
        t.until(|t| t.phase() == Phase::Paused { by: 0 });
        let (seeds, played, ticks) = (t.seeds(), t.playing, t.ticks());
        assert_eq!(seeds.0, seeds.1);
        t.dt.set(0.016);
        t.relay.up = false;
        // Only what it asks last gets through.
        t.until(|t| matches!(t.phase(), Phase::Waiting { seat: 0, left } if left < 2.97));
        (t.relay.up, t.relay.held) = (true, Some(Vec::new()));
        t.until(|t| t.phase() == Phase::Interrupted);
        t.shown.clear();
        lets_go_in_the_gap(&mut t, late, tap);
        let shown = t.shown.clone();
        t.dt.set(DT);
        assert_eq!((t.phase(), t.ticks()), (Phase::Paused { by: 0 }, ticks));
        assert_eq!(shown.contains(&"Lobby".to_string()), tap, "{shown:?}");
        taps += tap as u32;
        t.host.0.resume();
        t.until(|t| matches!(t.phase(), Phase::Resuming(left) if left < 0.2));
        assert_eq!(t.seeds(), seeds, "another seed after the pause");
        t.relay.up = false;
        t.until(Table::over);
        t.relay.up = true;
        t.until(|t| t.phase() == Phase::Results);
        (0..60).for_each(|_| t.step());
        assert_eq!(t.playing, played, "it was in the running game again");
        assert_eq!(t.seeds(), seeds, "another seed at the results");
        let (won, kept) = (t.won(), t.on_disk());
        let what = format!("late {late:?}, tap {tap}, shown {shown:?}: {won:?} won, {kept:?} kept");
        println!("{what}");
        assert!(won.0 != 0);
        if kept != won {
            wrong.push(what);
        }
    }
    assert_eq!(taps, 3);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A phone that gave up just before the bell, is let in again as the others are about to go on, and has its "Back to the room" tapped in that moment. The host
/// does not hear of that before the night is over. With `no_word` the phone does not hear that either, nor anything said after it.
fn tapped_and_not_heard(port: u16, no_word: Option<&'static [u8]>) -> Table {
    let mut t = Table::new(port, 11, 1, true);
    t.until(|t| t.ticks() >= 300 * TICK_HZ - 18 || t.over());
    assert!(!t.over(), "the night is lost already");
    t.host.0.pause();
    t.until(|t| t.phase() == Phase::Paused { by: 0 });
    t.dt.set(0.016);
    t.relay.up = false;
    // The others are about to go on as this phone gives up.
    t.until(|t| matches!(t.phase(), Phase::Waiting { seat: 0, left } if left < 2.65));
    t.host.0.resume();
    t.until(|t| matches!(t.phase(), Phase::Waiting { seat: 0, left } if left < 0.6));
    (t.relay.up, t.relay.held) = (true, Some(Vec::new()));
    t.until(|t| t.phase() == Phase::Interrupted);
    assert!(!t.over());
    t.shown.clear();
    (t.relay.no_again, t.relay.no_word) = (true, no_word);
    lets_go_in_the_gap(&mut t, Some(3), true);
    t.dt.set(DT);
    t.until(Table::over);
    assert!(t.relay.dropped > 0);
    t
}

/// Now it is heard. The others want Endless there, and nobody touches this phone.
fn the_others_go_on(t: &mut Table) {
    t.relay.no_again = false;
    (t.host.1, t.others[0].1) = (None, None);
    t.idle.set(true);
    (0..60).for_each(|_| t.step());
    t.host.0.play_again();
    t.host.0.set_config(RunConfig {
        scenario: Scenario::Run,
        seed: 77,
        ..t.host.0.view().config
    });
    t.shown.clear();
    t.others[0].0.play_again();
    t.until(|t| t.host.0.view().phase == Phase::Playing);
}

/// A phone that was let in again just before the bell, and whose "Back to the room" is heard only when the night is over, is taken along into the next game
/// without a word from its player. That is Endless, and the app is behind something else for the countdown. The best they reach there is written down, as it
/// is with the countdown seen.
#[test]
fn the_best_of_the_next_game_is_kept_even_if_its_countdown_was_not_seen() {
    let mut wrong = Vec::new();
    for (k, hidden) in [false, true].into_iter().enumerate() {
        let mut t = tapped_and_not_heard(41_495 + k as u16, None);
        t.until(|t| t.phase() == Phase::Results);
        let way = ["Interrupted", "Lobby", "Resuming", "Playing", "Results"];
        assert_eq!(t.shown, way);
        assert_eq!(t.on_disk(), t.won());
        t.hidden = hidden;
        the_others_go_on(&mut t);
        if hidden {
            t.until(|t| matches!(t.phase(), Phase::Paused { by } if by != 0));
            t.hidden = false;
            t.g.foreground();
            (0..30).for_each(|_| t.step());
            t.g.run.as_mut().unwrap().resume();
        }
        t.until(|t| t.phase() == Phase::Playing);
        t.until(|t| t.over() && t.phase() == Phase::Results);
        (0..60).for_each(|_| t.step());
        assert_eq!(t.seeds(), (77, 77));
        let best = Save::load(&t.dir).best(Place::Fair);
        let won = (t.ticks() / TICK_HZ, t.won().1);
        let what = format!(
            "hidden {hidden}, shown {:?}: {won:?} reached, {:?} kept",
            t.shown,
            (best.time, best.score)
        );
        println!("{what}");
        assert!(won.1 > 0);
        if (best.time, best.score) != won {
            wrong.push(what);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same, but the word that the night goes on is held up until the next game is over, while everything else gets through. So the phone hears neither how the
/// night ended nor that another game is played, and is back for the results of that. It was never in it: nothing of it may be written down, neither as a
/// night nor as Endless.
#[test]
fn the_result_of_a_game_that_was_missed_is_not_that_of_the_night_before() {
    let mut t = tapped_and_not_heard(41_498, Some(MOVES));
    assert_eq!(t.shown, ["Interrupted", "Lobby", "Resuming"]);
    let night = t.seeds();
    assert_eq!(night.0, night.1);
    let fresh = Save::load(&t.dir);
    the_others_go_on(&mut t);
    t.until(Table::over);
    assert!(t.relay.dropped_words > 0 && t.relay.passed > 0);
    // Had the link gone meanwhile, it would have heard of the next game.
    assert_eq!(t.shown, ["Resuming"]);
    t.relay.up = false;
    (0..120).for_each(|_| t.step());
    (t.relay.up, t.relay.no_word) = (true, None);
    t.until(|t| t.phase() == Phase::Results);
    (0..90).for_each(|_| t.step());
    let shown = t.g.run.as_ref().unwrap().view().world.score;
    assert_eq!(shown, t.host.0.view().world.score);
    assert!(t.over() && t.won().1 > 0);
    assert_eq!(t.shown, ["Resuming", "Waiting", "Results"]);
    let mut now = Save::load(&t.dir);
    println!(
        "{} dropped, {} passed, seeds {night:?}, then {:?}: {} points reached, {:?} and {:?} kept",
        t.relay.dropped_words,
        t.relay.passed,
        t.seeds(),
        t.won().1,
        t.on_disk(),
        now.best(Place::Fair)
    );
    // As long as nothing has been written, every opening makes up another name.
    (now.name, now.crest) = (fresh.name.clone(), fresh.crest);
    assert_eq!(now, fresh);
    assert_eq!(t.seeds(), (77, 77));
}

/// The longest way back there is: straight after the tap the link is gone again, for nearly as long as the host keeps the seat, and then the host stays in its
/// pause for a minute more. It is the same game, and it is theirs.
#[test]
fn whoever_is_away_again_after_the_tap_keeps_the_night() {
    for (k, away) in [5.0, 9.5].into_iter().enumerate() {
        let mut t = Table::new(41_491 + k as u16, 11, 1, true);
        t.until(|t| t.ticks() >= 296 * TICK_HZ || t.over());
        assert!(!t.over(), "the night is lost already");
        t.host.0.pause();
        t.until(|t| t.phase() == Phase::Paused { by: 0 });
        let (seeds, played) = (t.seeds(), t.playing);
        t.dt.set(0.016);
        t.relay.up = false;
        t.until(|t| matches!(t.phase(), Phase::Waiting { seat: 0, left } if left < 2.97));
        (t.relay.up, t.relay.held) = (true, Some(Vec::new()));
        t.until(|t| t.phase() == Phase::Interrupted);
        t.shown.clear();
        // The word that the game stands in a pause never gets here on this link.
        lets_go_in_the_gap(&mut t, Some(u32::MAX), true);
        t.dt.set(DT);
        t.relay.up = false;
        let from = t.n;
        t.until(|t| (t.n - from) as f32 * DT >= away - 1.6);
        t.relay.up = true;
        t.until(|t| {
            assert!(t.n - from < 15 * TICK_HZ, "not let in: {:?}", t.shown);
            t.phase() == Phase::Paused { by: 0 }
        });
        let aside = (t.n - from) as f32 * DT + 1.6;
        (0..60 * TICK_HZ).for_each(|_| t.step());
        t.host.0.resume();
        t.until(|t| matches!(t.phase(), Phase::Resuming(left) if left < 0.2));
        t.relay.up = false;
        t.until(Table::over);
        t.relay.up = true;
        t.until(|t| t.phase() == Phase::Results);
        (0..60).for_each(|_| t.step());
        let (won, kept) = (t.won(), t.on_disk());
        println!(
            "away again for {away} s, {aside:.1} s in the room, shown {:?}: {won:?} won, {kept:?} kept",
            t.shown
        );
        assert_eq!((t.playing, t.seeds()), (played, seeds));
        assert!(won.0 != 0);
        assert_eq!(kept, won);
    }
}

/// The phone gives up a game and goes back to the room, is out of touch once more, and the others are in the next game when it is back: no countdown, no
/// play, only pauses and its results. The host has picked nothing, or the same place or mode again, before this phone was out of touch or after.
/// WITH A SEED FROM THE COMMAND LINE THE TWO GAMES CANNOT BE TOLD APART, and it is given the results of the second.
#[test]
fn the_next_game_is_another_one_even_if_the_same_was_picked_again() {
    let mut wrong = Vec::new();
    let place = Some(true);
    let mode = Some(false);
    for (k, (picks, unseen, fixed)) in [
        (None, false, None),
        (place, false, None),
        (mode, false, None),
        (place, true, None),
        (mode, true, None),
        (place, false, Some(11)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut t = Table::new(41_471 + k as u16, 11, 1, false);
        t.until(|t| t.ticks() >= 10 * TICK_HZ);
        let before = t.seeds();
        t.relay.up = false;
        t.until(|t| t.phase() == Phase::Interrupted);
        assert!(!t.over() && t.playing > 500);
        t.until(Table::over);
        t.relay.up = true;
        t.host.0.play_again();
        let pick = |t: &mut Table, now: bool| {
            if let (Some(by_place), true) = (picks, now) {
                let same = picks_the_same(t.host.0.view(), fixed, by_place);
                t.host.0.set_config(same);
            }
        };
        pick(&mut t, !unseen);
        t.g.run.as_mut().unwrap().play_again();
        t.until(|t| t.phase() == Phase::Lobby && t.host.0.view().seats.len() == 3);
        (t.playing, t.n) = (0, 0);
        t.shown.clear();
        t.g.run.as_mut().unwrap().set_ready(true);
        t.host.0.set_ready(true);
        (0..20).for_each(|_| t.step());
        // The last one is ready, and this phone hears nothing of what comes of it.
        t.relay.up = false;
        pick(&mut t, unseen);
        t.others[0].0.play_again();
        t.others[0].0.set_ready(true);
        t.until(|t| t.host.0.view().phase == Phase::Playing);
        t.host.0.pause();
        t.relay.up = true;
        t.until(|t| t.phase() == Phase::Paused { by: 0 });
        let aside = t.n as f32 * DT;
        t.host.0.resume();
        while t.misses(8.0) {}
        t.until(|t| t.phase() == Phase::Results);
        (0..60).for_each(|_| t.step());
        let (won, kept, seeds) = (t.won(), t.on_disk(), t.seeds());
        let what = format!(
            "picked by place {picks:?}, unseen {unseen}, fixed {fixed:?}: seed {} then {}, {aside:.1} s in the room; {won:?} won, {kept:?} kept",
            before.1, seeds.1
        );
        println!("{what}; shown {:?}", t.shown);
        assert_eq!(t.playing, 0, "it was in the next game");
        assert!(!t.shown.iter().any(|s| s == "Countdown" || s == "Playing"));
        assert!(won.1 > 0 && seeds.0 == seeds.1);
        let same = fixed.is_some();
        if (seeds.1 == before.1) != same || kept != if same { won } else { (0, 0) } {
            wrong.push(what);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What the host picks is told with a new seed, or the next game would be the last one over again. One from the command line is meant to repeat.
#[test]
fn a_choice_is_told_with_a_new_seed() {
    let mut t = Table::open(41_481, 11, 0, false);
    t.step();
    let view = t.host.0.view().clone();
    assert_eq!((view.config.seed, view.config.place), (11, Place::Fair));
    let mut seen = vec![11];
    for by_place in [true, false, true, false] {
        let told = picks_the_same(&view, None, by_place);
        println!("by place {by_place}: {} before, {} told", 11, told.seed);
        assert!(!seen.contains(&told.seed), "by place {by_place}");
        seen.push(told.seed);
        let same = RunConfig {
            seed: view.config.seed,
            ..told
        };
        assert_eq!(same, view.config, "nothing else is changed by it");
        assert_eq!(picks_the_same(&view, Some(11), by_place).seed, 11);
    }
}

/// The phone was in one game and gave it up. It goes along to the next one, misses every stretch of play there and is back for the results: having been
/// in the last game does not count for this one.
#[test]
fn a_game_that_was_given_up_does_not_count_for_the_next() {
    let mut t = Table::new(41_451, 11, 1, false);
    t.until(|t| t.ticks() >= 10 * TICK_HZ);
    t.relay.up = false;
    t.until(|t| t.phase() == Phase::Interrupted);
    assert!(!t.over() && t.playing > 500);
    t.relay.up = true;
    t.until(Table::over);
    (0..120).for_each(|_| t.step());
    assert_eq!(
        t.phase(),
        Phase::Interrupted,
        "the others went on without it"
    );
    assert_eq!(t.on_disk(), (0, 0));
    t.host.0.play_again();
    t.others[0].0.play_again();
    t.g.run.as_mut().unwrap().play_again();
    t.begin(3);
    while t.misses(8.0) {}
    t.until(|t| t.phase() == Phase::Results);
    (0..60).for_each(|_| t.step());
    println!("the next one: {:?} won, {:?} kept", t.won(), t.on_disk());
    assert_eq!(t.playing, 0, "it was in the next game");
    assert!(t.won().1 > 0);
    assert_eq!(t.on_disk(), (0, 0));
}

/// Somebody leaves in the middle of a game and joins the same room again. They get in when it is over, and its results are not shown to them or kept.
#[test]
fn whoever_joins_at_the_results_keeps_nothing() {
    let mut t = Table::new(41_452, 11, 1, false);
    t.until(|t| t.ticks() >= 10 * TICK_HZ);
    t.g.run.as_mut().unwrap().leave();
    (0..30).for_each(|_| t.step());
    t.relay = Relay::new(t.relay.host);
    let near = t.relay.near.local_addr().unwrap();
    let session = Session::join_wifi(person("Swift"), &Room::at(near));
    t.g.run = Some(Box::new(Joined {
        view: session.view().clone(),
        seat: Seat(session, None),
        lie: t.lie.clone(),
        dt: t.dt.clone(),
        idle: t.idle.clone(),
    }));
    t.until(|t| {
        assert_eq!(t.phase(), Phase::Connecting);
        t.over()
    });
    t.until(|t| {
        assert_ne!(t.phase(), Phase::Results);
        t.phase() == Phase::Lobby
    });
    for _ in 0..5 * TICK_HZ {
        t.step();
        assert_eq!(t.phase(), Phase::Lobby);
    }
    assert!(t.over() && t.won().1 > 0);
    assert_eq!(t.on_disk(), (0, 0));
}

/// The try-out is for one: no room can be opened for it, and none that is open can be turned into one.
#[test]
fn nobody_can_join_a_tryout() {
    let tryout = RunConfig {
        scenario: Scenario::Tryout,
        ..RunConfig::default()
    };
    assert!(Session::host_wifi_on(person("Heron"), tryout, 41_453).is_err());
    let mut t = Table::open(41_454, 11, 0, false);
    t.host.0.set_config(tryout);
    t.begin(2);
    t.host.0.set_config(tryout);
    t.until(|t| t.over() && t.phase() == Phase::Results);
    (0..60).for_each(|_| t.step());
    assert_eq!(
        t.g.run.as_ref().unwrap().view().config.scenario,
        Scenario::Night
    );
    assert!(t.won().1 > 0);
    assert_eq!(t.on_disk(), t.won());
    assert!(Save::load(&t.dir).tryout_best() == Save::default().tryout_best());
}

/// It loses the link just before every stretch of play, and hears of the end only from the results. Nothing here says that they have been in it, so it
/// is not for the records. The next game is.
#[test]
fn whoever_was_never_in_the_game_keeps_nothing() {
    let mut t = Table::new(41_361, 11, 1, false);
    let mut missed = 1;
    while t.misses(8.0) {
        missed += 1;
        assert!(missed < 20);
    }
    t.until(|t| t.phase() == Phase::Results);
    (0..60).for_each(|_| t.step());
    println!(
        "over after {} s, {missed} stretches missed",
        t.ticks() / TICK_HZ
    );
    assert_eq!(t.playing, 0);
    assert!(missed > 1 && t.won().1 > 0);
    assert_eq!(t.on_disk(), (0, 0));
    t.host.0.play_again();
    t.others[0].0.play_again();
    t.g.run.as_mut().unwrap().play_again();
    t.begin(3);
    t.until(|t| t.over() && t.phase() == Phase::Results);
    (0..60).for_each(|_| t.step());
    assert!(t.playing > 0 && t.won().1 > 0);
    assert_eq!(t.on_disk(), t.won());
}

/// THIS IS WHAT TRUSTING THE HOST MEANS. A moment in the game is enough for a changed host to give away a whole night with its three lanterns. Standing
/// still in between, in a pause and out of touch, makes it neither more nor less; a night's limits hold.
#[test]
fn a_changed_host_can_give_away_a_night_but_not_more() {
    let mut wrong = Vec::new();
    for (k, (seconds, waits)) in [(1, 0), (270, 0), (270, 2)].into_iter().enumerate() {
        for (n, (told, kept)) in [
            (
                Score {
                    ticks: 18_000,
                    passages: 7,
                },
                (0b111, 3280),
            ),
            (
                Score {
                    ticks: u32::MAX,
                    passages: u32::MAX,
                },
                (0b111, 3480),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            // One seed after the other until the two last as long as is asked.
            let mut t = (0..8)
                .find_map(|s| {
                    let port = 41_371 + (k * 2 + n) as u16 * 8 + s;
                    let mut t = Table::new(port, 21 + s as u64, 0, true);
                    t.until(|t| t.ticks() >= seconds * TICK_HZ || t.over());
                    (!t.over()).then_some(t)
                })
                .expect("nobody lasts so long");
            t.host.0.pause();
            t.until(|t| t.phase() == Phase::Paused { by: 0 });
            let still = t.ticks();
            for _ in 0..waits {
                t.relay.up = false;
                t.until(|t| matches!(t.phase(), Phase::Waiting { seat: 0, .. }));
                (0..8 * TICK_HZ).for_each(|_| t.step());
                assert!(matches!(t.phase(), Phase::Waiting { seat: 0, .. }));
                t.relay.up = true;
                t.until(|t| t.phase() == Phase::Paused { by: 0 });
            }
            assert_eq!(t.ticks(), still, "nobody has played meanwhile");
            t.lie.set(Some(told));
            (0..3).for_each(|_| t.step());
            let what = format!(
                "{seconds} s, {waits} waits, told {told:?}: {:?} kept",
                t.on_disk()
            );
            println!("{what}");
            if t.on_disk() != kept {
                wrong.push(what);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
