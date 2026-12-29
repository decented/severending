//! Shared nights of three phones, each a whole game, over the net. A Rammer winds up at one who joined, and that one says goodbye: the run is called off,
//! or it turns to one of the two who are left. What both of them are shown, hear and are told then has to be the same as what is true.

use sev_audio::Sfx;
use sev_net::{Guest, Phase, Room, Session, View};
use sev_sim::bot::Bot;
use sev_sim::{AttackKind, Event, Mind, Piece, Place, PlayerInput, RunConfig, Scenario};
use severending::audio_glue::Audio;
use severending::cli::Options;
use severending::game::{FrameIn, Game, Insets};
use severending::net_glue::Run;
use severending::platform::Desktop;
use severending::render_glue::library;
use severending::ui::tip::Tip;
use std::time::Duration;

const DT: f32 = 1.0 / 60.0;

/// A real session. Only the thumbs are not a person's.
struct Thumbs(Session, Bot);

impl Run for Thumbs {
    fn update(&mut self, dt: f32, _: PlayerInput) {
        let view = self.0.view();
        let input = if view.phase == Phase::Playing {
            self.1.input(&view.world)
        } else {
            PlayerInput::default()
        };
        self.0.update(dt, input);
    }
    fn view(&self) -> &View {
        self.0.view()
    }
    fn drain_events(&mut self) -> Vec<Event> {
        self.0.drain_events()
    }
    fn set_ready(&mut self, ready: bool) {
        self.0.set_ready(ready);
    }
    fn start_now(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn play_again(&mut self) {}
    fn leave(&mut self) {
        self.0.leave();
    }
}

fn phone(me: usize, seed: u64, session: Session) -> Game {
    let (models, _) = library(Place::Fair);
    let opts = Options::default();
    let mut game = Game::new(opts, None, &models, Box::new(Desktop), Audio::silent());
    let bot = Bot::new(me, seed ^ me as u64, 20);
    game.run = Some(Box::new(Thumbs(session, bot)));
    game
}

fn view(g: &Game) -> &View {
    g.run.as_ref().expect("a run").view()
}

fn frame(g: &mut Game) {
    g.frame(&FrameIn {
        dt: DT,
        size_px: (2400, 1080),
        native_ppp: 2.625,
        mm_per_px: 0.06,
        insets: Insets::default(),
    });
}

fn winds(p: &Piece) -> bool {
    matches!(
        p.mind,
        Mind::WindUp {
            attack: AttackKind::Ram,
            ..
        }
    )
}

fn runs(p: &Piece) -> bool {
    let strikes = matches!(
        p.mind,
        Mind::Strike {
            attack: AttackKind::Ram,
            ..
        }
    );
    winds(p) || strikes
}

/// Whoever runs or slams: a slam is called with the same drum.
fn rams(p: &Piece) -> bool {
    let slam = |a: AttackKind| matches!(a, AttackKind::Ram | AttackKind::Slam);
    matches!(p.mind, Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } if slam(attack))
}

/// What one phone has of this Rammer in one picture.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shown {
    after: Option<u8>,
    /// How far into its wind-up it is.
    t: f32,
    /// Somebody else runs or is about to: what is said or heard may be of that one.
    others: bool,
    line: bool,
    told: bool,
    /// It stamps or calls.
    sound: bool,
}

fn shown(g: &Game, id: u32) -> Shown {
    let world = &view(g).world;
    let it = world.pieces.iter().find(|p| p.id == id);
    let warns = |s: &sev_stage::Sound| s.warns && matches!(s.sfx, Sfx::DrumHup | Sfx::Kick);
    Shown {
        after: it.filter(|p| runs(p)).map(|p| p.target),
        t: match it.map(|p| p.mind) {
            Some(Mind::WindUp { t, .. }) => t,
            _ => 0.0,
        },
        others: world.pieces.iter().any(|p| p.id != id && rams(p)),
        line: world.ways.iter().any(|w| w.piece == id),
        told: g.tips.now() == Some(Tip::Run),
        sound: g.stage.sounds().iter().any(warns),
    }
}

/// A seat, and what its phone shows, picture by picture.
type Film = (u8, Vec<Shown>);

/// How far into the wind-up they leave, in seconds: the line still turns then.
const LEAVES: f32 = 0.35;

/// Plays until a Rammer winds up at somebody who joined, with the other two near enough to be told and the host the nearer of them, and has that one
/// leave. Whom it was after, what host and joined phone show from then on, and which of them has which seat.
fn one_leaves(seed: u64, port: u16) -> Option<(u8, [Film; 2])> {
    let config = RunConfig {
        scenario: Scenario::Night,
        seed,
        ..RunConfig::default()
    };
    let person = |n: u8| Guest {
        name: format!("Crane {n}"),
        crest: n,
    };
    let host = Session::host_wifi_on(person(1), config, port).expect("a room");
    let room = Room::at(([127, 0, 0, 1], host.local_addr().expect("a port").port()).into());
    let wait = || std::thread::sleep(Duration::from_micros(50));
    let mut all = vec![phone(0, seed, host)];
    for n in 1..3 {
        let joins = Session::join_wifi(person(n as u8 + 1), &room);
        all.push(phone(n, seed, joins));
        for _ in 0..3000 {
            all.iter_mut().for_each(frame);
            wait();
            if view(&all[0]).seats.len() == n + 1 && view(&all[n]).phase == Phase::Lobby {
                break;
            }
        }
    }
    for g in &mut all {
        g.run.as_mut().expect("a run").set_ready(true);
    }
    let mut about = false;
    for _ in 0..12_000 {
        all.iter_mut().for_each(frame);
        wait();
        let world = &view(&all[0]).world;
        if view(&all[0]).phase == Phase::Results {
            return None;
        }
        let Some(p) = world.pieces.iter().find(|p| winds(p)) else {
            if std::mem::take(&mut about) {
                // Here each is the first they are told of.
                all.iter_mut().for_each(|g| g.tips = Default::default());
            }
            continue;
        };
        about = true;
        let (id, target) = (p.id, p.target as usize);
        let Mind::WindUp { t, .. } = p.mind else {
            continue;
        };
        let rest: Vec<usize> = (0..3).filter(|k| *k != target).collect();
        let ready = rest.iter().all(|k| {
            let s = shown(&all[*k], id);
            s.told && s.line && s.after == Some(target as u8)
        });
        if target == 0 || !(LEAVES..LEAVES + 0.1).contains(&t) || !ready {
            continue;
        }
        let far = |k: usize| world.players[k].pos.distance(p.pos);
        if far(0) > far(rest[1]) {
            continue;
        }
        let mut gone = all.remove(target);
        gone.run.as_mut().expect("a run").leave();
        let mut films = [(0, Vec::new()), (rest[1] as u8, Vec::new())];
        for _ in 0..90 {
            for (g, film) in all.iter_mut().zip(&mut films) {
                frame(g);
                film.1.push(shown(g, id));
            }
            wait();
        }
        return Some((target as u8, films));
    }
    None
}

/// It turns to the next if that one is in reach and there is a place free there, and that one is told on their own phone. If not it is called off: line,
/// stamping, call and what is said of it are gone in one picture, on host and joined phone. If it winds up anew at once, everything is there again with its
/// new line.
#[test]
fn called_off_or_turned_to_the_next_both_phones_have_it_right() {
    // Called off, turned to the host, turned to who joined, begun anew.
    let mut met = [0; 4];
    // The first are nights in which it was so. The others are there in case the net has it come differently.
    for (n, seed) in [8, 4, 6].into_iter().chain(1..=30).enumerate() {
        if met[..3].iter().all(|n| *n > 0) {
            break;
        }
        let Some((target, films)) = one_leaves(seed, 41_400 + n as u16) else {
            println!("seed {seed}: nobody left");
            continue;
        };
        // As the host has it once the word is through.
        let other = |s: &&Shown| s.after != Some(target);
        let end = *films[0].1.iter().find(other).expect("it goes on at nobody");
        for (seat, film) in &films {
            let who = format!("seed {seed}, seat {seat}");
            let from = film.iter().position(|s| s.after == end.after);
            let from = from.unwrap_or_else(|| panic!("{who}: {:?}", &film[..12]));
            println!("{who}: from picture {from}, {:?}", film[from]);
            assert!(from < 12, "{who}: only after {from} pictures");
            for (n, s) in film.iter().enumerate() {
                let what = format!("{who}, picture {n}: {s:?}");
                assert!(s.after.is_some() || !s.line, "{what}");
                assert!(s.line || s.others || !(s.told || s.sound), "{what}");
            }
            if end.after == Some(*seat) {
                let told = |s: &Shown| s.after == Some(*seat) && s.line && s.told;
                assert!(film[from..].iter().take(12).any(told), "{who}: not told");
            }
        }
        // Turned round it is as far on as it was. If not, it was called off, and has begun anew.
        let what = match end.after {
            None => 0,
            Some(_) if end.t < LEAVES => 3,
            Some(k) => 1 + (k > 0) as usize,
        };
        // With others who run at the same time it does not show that nothing is said or heard of this one.
        let alone = |f: &Film| !f.1[..12].iter().any(|s| s.others);
        met[what] += (what > 0 || films.iter().all(alone)) as u32;
    }
    println!("called off, turned to the host, turned to who joined, begun anew: {met:?}");
    assert!(met[..3].iter().all(|n| *n > 0), "{met:?}");
}
