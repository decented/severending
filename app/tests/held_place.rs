//! From one run to the next with the real network and the real loading: nobody is held up, nobody is taken for lost, and what was won is kept
//! where it was won. The window is left out: [`redraw`] does what `Shell::redraw` does, in the same order.

use sev_net::{Guest, Phase, Room, Session, View};
use sev_render::Tier;
use sev_sim::{End, Event, Place, PlayerInput, RunConfig, Scenario};
use severending::audio_glue::Audio;
use severending::cli::Options;
use severending::demo::{self, Demo};
use severending::game::{FrameIn, Game, Insets};
use severending::gfx::{Gpu, Painter, SHOT_FORMAT};
use severending::net_glue::Run;
use severending::platform::Desktop;
use severending::render_glue::library;
use severending::settings::place_key;
use severending::ui::menus::Cmd;
use std::time::{Duration, Instant};

const DT: f32 = 1.0 / 60.0;

fn game() -> Game {
    let opts = Options {
        seed: Some(5),
        ..Options::default()
    };
    let (models, _) = library(Place::Fair);
    let mut g = Game::new(opts, None, &models, Box::new(Desktop), Audio::silent());
    g.stages_come = true;
    g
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

/// How long the picture and the connection stood still for the place in this frame.
fn redraw(g: &mut Game, painter: &mut Painter, gpu: &Gpu) -> Duration {
    let start = Instant::now();
    if let Some((place, stage)) = painter.stand_in(gpu, g.place(), g.is_under_way()) {
        g.take_stage(place, stage);
    }
    g.no_place = painter.given_up();
    let stood = start.elapsed();
    frame(g);
    stood
}

fn person(name: &str) -> Guest {
    Guest {
        name: name.into(),
        crest: 1,
    }
}

fn step(s: &mut Session) {
    s.update(DT, PlayerInput::default());
    s.drain_events();
}

fn phase(g: &Game) -> Phase {
    g.run.as_ref().unwrap().view().phase
}

/// A session whose nights always end with the bell, whatever became of the two who only stood about.
struct Won {
    session: Session,
    view: View,
}

impl Run for Won {
    fn update(&mut self, dt: f32, input: PlayerInput) {
        self.session.update(dt, input);
        self.view = self.session.view().clone();
        if self.view.phase == Phase::Results {
            self.view.world.over = Some(End::Bell);
        }
    }
    fn view(&self) -> &View {
        &self.view
    }
    fn drain_events(&mut self) -> Vec<Event> {
        self.session.drain_events()
    }
    fn set_ready(&mut self, ready: bool) {
        self.session.set_ready(ready);
    }
    fn start_now(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn play_again(&mut self) {
        self.session.play_again();
    }
    fn leave(&mut self) {
        self.session.leave();
    }
}

struct Two {
    host: Session,
    guest: Game,
    painter: Painter,
    gpu: Gpu,
    /// The longest the guest's phone stood still for a place.
    stood: Duration,
    /// Frames in which one took the other for lost.
    lost: u32,
}

impl Two {
    fn start(scenario: Scenario, port: u16) -> Option<Two> {
        let Ok(gpu) = Gpu::headless() else {
            eprintln!("no graphics here: not tested");
            return None;
        };
        let config = RunConfig {
            scenario,
            ..RunConfig::default()
        };
        let host = Session::host_wifi_on(person("Heron"), config, port).unwrap();
        let at = Room::at(([127, 0, 0, 1], host.local_addr().unwrap().port()).into());
        let session = Session::join_wifi(person("Otter"), &at);
        let mut guest = game();
        let painter = Painter::first(&gpu, SHOT_FORMAT, Tier::Low, &mut guest);
        let view = session.view().clone();
        guest.run = Some(Box::new(Won { session, view }));
        let mut two = Two {
            host,
            guest,
            painter,
            gpu,
            stood: Duration::ZERO,
            lost: 0,
        };
        two.until(Phase::Lobby, Phase::Lobby);
        two.host.set_ready(true);
        two.guest.perform(Cmd::Ready(true));
        two.until(Phase::Playing, Phase::Playing);
        Some(two)
    }

    fn step(&mut self) {
        step(&mut self.host);
        let stood = redraw(&mut self.guest, &mut self.painter, &self.gpu);
        self.stood = self.stood.max(stood);
        std::thread::sleep(Duration::from_micros(300));
    }

    fn pass(&mut self, seconds: f32) {
        for _ in 0..(seconds / DT) as u32 {
            self.step();
            let other = |v: &View, seat: usize| v.seats.get(seat).is_some_and(|s| s.connected);
            let theirs = self.guest.run.as_ref().unwrap().view();
            self.lost += u32::from(!other(self.host.view(), 1) || !other(theirs, 0));
        }
    }

    fn until(&mut self, host: Phase, guest: Phase) {
        for _ in 0..12_000 {
            if self.host.view().phase == host && phase(&self.guest) == guest {
                return;
            }
            self.step();
        }
        panic!("{:?} {:?}", self.host.view().phase, phase(&self.guest));
    }

    fn choose(&mut self, place: Place) {
        let config = self.host.view().config;
        self.host.set_config(RunConfig { place, ..config });
    }

    /// The host is in the room and has picked the Bathhouse while the guest takes its time on the last screen; then on to the next run.
    fn on_to_the_bathhouse(&mut self) {
        let last = phase(&self.guest);
        self.host.play_again();
        assert_eq!(self.host.view().phase, Phase::Lobby);
        self.choose(Place::Bath);
        self.pass(3.0);
        assert_eq!(phase(&self.guest), last);
        let view = self.guest.run.as_ref().unwrap().view();
        assert_eq!(
            (view.config.place, view.world.place),
            (Place::Fair, Place::Fair)
        );
        assert_eq!(
            (self.guest.place(), self.guest.stage_place()),
            (Place::Fair, Place::Fair)
        );
        self.guest.perform(Cmd::PlayAgain);
        self.pass(0.1);
        assert_eq!(self.guest.place(), Place::Bath);
    }

    fn arrives(&mut self) {
        let at = Instant::now();
        while self.guest.stage_place() != Place::Bath && at.elapsed() < Duration::from_secs(20) {
            self.pass(DT);
        }
        assert_eq!(self.guest.stage_place(), Place::Bath);
        assert_eq!(self.lost, 0, "taken for lost");
        assert!(
            self.stood < Duration::from_millis(100),
            "stood still for {:?}",
            self.stood
        );
    }
}

#[test]
fn from_the_end_of_a_night_to_the_next_place_with_one_who_is_slow() {
    let Some(mut two) = Two::start(Scenario::Night, 41_207) else {
        return;
    };
    two.until(Phase::Results, Phase::Results);
    two.pass(1.0);
    let night = |two: &Two, place| {
        let save = &two.guest.save;
        (save.lanterns_at(place_key(place)), save.best(place))
    };
    let (won, nothing) = (night(&two, Place::Fair), night(&two, Place::Bath));
    assert!(
        won.1.night != 0 && nothing.1.night == 0 && nothing.0 == 0,
        "{won:?} {nothing:?}"
    );
    two.on_to_the_bathhouse();
    two.until(Phase::Playing, Phase::Playing);
    two.pass(1.0);
    assert_eq!(two.guest.place(), Place::Bath);
    assert_eq!(
        (night(&two, Place::Fair), night(&two, Place::Bath)),
        (won, nothing)
    );
    two.arrives();
}

/// Both lose each other for too long, meet again, and go back to the room: that is where they get, in either order.
#[test]
fn back_to_the_room_leads_to_the_room() {
    let Some(mut two) = Two::start(Scenario::Quiet, 41_208) else {
        return;
    };
    let gap = |two: &mut Two| {
        (0..720).for_each(|_| step(&mut two.host));
        two.until(Phase::Interrupted, Phase::Interrupted);
        (0..400).for_each(|_| two.step());
        (two.stood, two.lost) = (Duration::ZERO, 0);
    };
    gap(&mut two);
    two.on_to_the_bathhouse();
    two.pass(5.0);
    assert_eq!(
        (two.host.view().phase, phase(&two.guest)),
        (Phase::Lobby, Phase::Lobby)
    );
    assert!(two
        .host
        .view()
        .seats
        .iter()
        .all(|s| !s.ready && s.connected));
    two.arrives();
    two.host.set_ready(true);
    two.guest.perform(Cmd::Ready(true));
    two.until(Phase::Playing, Phase::Playing);

    gap(&mut two);
    two.guest.perform(Cmd::PlayAgain);
    two.pass(0.5);
    two.host.play_again();
    two.pass(5.0);
    assert_eq!(
        (two.host.view().phase, phase(&two.guest)),
        (Phase::Lobby, Phase::Lobby)
    );
    assert_eq!(two.lost, 0);
}

#[test]
fn whoever_was_last_at_the_bathhouse_starts_there() {
    let Ok(gpu) = Gpu::headless() else {
        eprintln!("no graphics here: not tested");
        return;
    };
    let mut g = game();
    g.save.record_night(place_key(Place::Fair), 1, 100);
    g.to_host = false;
    g.perform(Cmd::ChoosePlace(Place::Bath));
    g.perform(Cmd::Leave);
    assert_eq!((g.place(), g.stage_place()), (Place::Bath, Place::Fair));
    let mut painter = Painter::first(&gpu, SHOT_FORMAT, Tier::Low, &mut g);
    assert_eq!(g.stage_place(), Place::Bath);
    redraw(&mut g, &mut painter, &gpu);
    assert!(
        !g.scene().instances.is_empty(),
        "somebody is there from the first frame"
    );
}

/// A place that cannot be got ready: here because nothing can be drawn in that format, on a phone because the memory is gone.
#[test]
fn a_place_that_cannot_be_loaded_is_given_up() {
    let Ok(gpu) = Gpu::headless() else {
        eprintln!("no graphics here: not tested");
        return;
    };
    let mut p = Painter::new(&gpu, SHOT_FORMAT, Tier::Low, Place::Fair);
    let good = std::mem::replace(&mut p.format, wgpu::TextureFormat::Rgb9e5Ufloat);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let start = Instant::now();
    while p.given_up().is_none() && start.elapsed() < Duration::from_secs(20) {
        assert!(p.stand_in(&gpu, Place::Bath, false).is_none());
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(p.given_up(), Some(Place::Bath));
    // Not on the main thread either, and at once: nothing is tried any more.
    let start = Instant::now();
    assert!((0..100).all(|_| p.stand_in(&gpu, Place::Bath, true).is_none()));
    assert!(start.elapsed() < Duration::from_millis(50));
    std::panic::set_hook(before);
    // Back where it was, and then once more: a fresh start.
    assert!(p.stand_in(&gpu, Place::Fair, false).is_none());
    assert_eq!(p.given_up(), None);
    p.format = good;
    assert!(p.stand_in(&gpu, Place::Bath, true).is_some());
}

/// Places changed at random moments, in all phases: the stage is always for the place the painter holds, never for another while somebody
/// alone is playing, and in the end both are where the game is.
#[test]
fn painter_and_stage_do_not_drift_apart() {
    let Ok(gpu) = Gpu::headless() else {
        eprintln!("no graphics here: not tested");
        return;
    };
    let mut painter = Painter::new(&gpu, SHOT_FORMAT, Tier::Low, Place::Fair);
    let mut g = game();
    let mut dice = 0x9e37_79b9_u32;
    let mut roll = |n: u32| {
        dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (dice >> 16) % n
    };
    let mut held = Place::Fair;
    for _ in 0..40 {
        let mut view = demo::view(["lobby", "countdown", "hud"][roll(3) as usize]).unwrap();
        view.config.place = Place::ALL[roll(3) as usize];
        g.run = Some(Box::new(Demo(view)));
        g.practice = roll(2) == 0;
        for _ in 0..roll(60) {
            if let Some((place, stage)) = painter.stand_in(&gpu, g.place(), g.is_under_way()) {
                held = place;
                g.take_stage(place, stage);
            }
            assert_eq!(g.stage_place(), held);
            assert!(!g.is_under_way() || g.place() == held);
            frame(&mut g);
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    let start = Instant::now();
    while g.stage_place() != g.place() && start.elapsed() < Duration::from_secs(20) {
        redraw(&mut g, &mut painter, &gpu);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(g.stage_place(), g.place());
}
