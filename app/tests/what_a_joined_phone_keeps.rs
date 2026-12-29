//! What a phone that joined has in its records afterwards, over the real session, with the save read again from the disk: what somebody honest has
//! played counts even if they missed the beginning or had given up in between, a game they were never in counts for nothing, and for the rest the host is
//! believed.

use sev_net::{Guest, Phase, Room, Session, View};
use sev_sim::{lanterns, End, Event, PlayerInput, RunConfig, Scenario, Score, TICK_HZ};
use severending::audio_glue::Audio;
use severending::bot::Bot;
use severending::cli::Options;
use severending::game::{FrameIn, Game, Insets};
use severending::net_glue::Run;
use severending::platform::Desktop;
use severending::render_glue::library;
use severending::settings::{Save, PLACE};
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
        }
    }
    fn pump(&mut self) {
        let mut b = [0; 2048];
        while let Ok((n, from)) = self.near.recv_from(&mut b) {
            self.phone = Some(from);
            if self.up {
                let _ = self.far.send_to(&b[..n], self.host);
            }
        }
        while let Ok((n, _)) = self.far.recv_from(&mut b) {
            if let Some(held) = &mut self.held {
                held.push(b[..n].to_vec());
            } else if let (true, Some(to)) = (self.up, self.phone) {
                let _ = self.near.send_to(&b[..n], to);
            }
        }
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
}

impl Run for Joined {
    fn update(&mut self, _: f32, _: PlayerInput) {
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
    fn pause(&mut self) {}
    fn resume(&mut self) {}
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
    /// Pictures in which the phone was in the running game.
    playing: u32,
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
        g.run = Some(Box::new(Joined {
            view: session.view().clone(),
            seat: Seat(session, bot()),
            lie: lie.clone(),
            dt: dt.clone(),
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
            playing: 0,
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
        self.g.frame(&FrameIn {
            dt: DT,
            size_px: (2400, 1080),
            native_ppp: 2.625,
            mm_per_px: 0.06,
            insets: Insets::default(),
        });
        self.relay.pump();
        std::thread::sleep(Duration::from_micros(200));
        self.playing += (self.phase() == Phase::Playing) as u32;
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
