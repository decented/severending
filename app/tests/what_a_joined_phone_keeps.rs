//! What a phone that joined has in its records afterwards, over the real session, with the save read again from the disk: what somebody honest has
//! played counts even if they missed the beginning, a game they were never in counts for nothing, and for the rest the host is believed.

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

/// Between one phone and the host: passes everything on, or nothing.
struct Relay {
    near: UdpSocket,
    far: UdpSocket,
    phone: Option<SocketAddr>,
    host: SocketAddr,
    up: bool,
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
            if let (true, Some(to)) = (self.up, self.phone) {
                let _ = self.near.send_to(&b[..n], to);
            }
        }
    }
}

/// Somebody at a phone: a capable player, or nobody.
struct Seat(Session, Option<Bot>);

impl Seat {
    fn step(&mut self) {
        let input = self.1.as_mut().map(|b| b.input(self.0.view(), DT));
        self.0.update(DT, input.unwrap_or_default());
    }
}

/// The session of the phone that is looked at. If there is something in `lie`, a changed host says that the game is over and that this was it.
struct Joined {
    seat: Seat,
    view: View,
    lie: Rc<Cell<Option<Score>>>,
}

impl Run for Joined {
    fn update(&mut self, _: f32, _: PlayerInput) {
        self.seat.step();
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
    /// Pictures in which the phone was in the running game.
    playing: u32,
    n: u32,
}

impl Table {
    /// Everybody is in the room and ready: a host, `others` and the phone that is looked at, behind the relay.
    fn new(port: u16, seed: u64, others: usize, able: bool) -> Table {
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
        let lie = Rc::new(Cell::new(None));
        g.run = Some(Box::new(Joined {
            view: session.view().clone(),
            seat: Seat(session, bot()),
            lie: lie.clone(),
        }));
        let join = |_| Seat(Session::join_wifi(person("Otter"), &Room::at(addr)), bot());
        let mut t = Table {
            host: Seat(host, bot()),
            others: (0..others).map(join).collect(),
            relay,
            g,
            dir,
            lie,
            playing: 0,
            n: 0,
        };
        t.begin(2 + others);
        t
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
            s.step();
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
