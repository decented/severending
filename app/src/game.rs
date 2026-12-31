//! The whole app minus the window: screens, the run, input, sound and settings. The window (`shell`) and
//! the screenshot mode (`shot`) both drive this.

use crate::audio_glue::{Audio, SoundPlace};
use crate::bot::Bot;
use crate::cli::Options;
use crate::control::{ground_forward, Control};
use crate::gesture::{Layout, Touches};
use crate::net_glue::{self, Run, WifiBrowser};
use crate::platform::bt::{self, RadioState};
use crate::platform::haptics::Pulse;
use crate::platform::Platform;
use crate::settings::{
    place_key, random_guest, Best, Graphics, Save, Settings, NEEDED, TEXT_SCALES,
};
use crate::stage_glue::{Rumble, Stage, StageOptions};
use crate::ui::captions::Captions;
use crate::ui::hud::{hud, pause_rect, HudIn, HudState};
use crate::ui::menus::{self, Cmd};
use crate::ui::night::{self, Known};
use crate::ui::tip::Tips;
use crate::ui::where_to::{self, Stills, FINISHED};
use crate::ui::{self, credits, room, tryout, Input, Scroll, Ui};
use egui::{pos2, vec2, Pos2, Rect};
use glam::Vec2;
use sev_audio::{Mood, Sfx};
use sev_net::{Carrier, Phase, Room, View};
use sev_render::{Library, Scene};
use sev_sim::{lanterns, tune, Event, Place, PlayerInput, RunConfig, Scenario, Score, Sim, Stance};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Title,
    Nearby,
    Join,
    Practice,
    Settings,
    Credits,
    /// The four places.
    Where,
    Licences,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// The desktop's test keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Act(sev_sim::Action),
}

/// Safe-area insets in points: left, top, right, bottom.
#[derive(Clone, Copy, Default, Debug)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub struct FrameIn {
    pub dt: f32,
    pub size_px: (u32, u32),
    /// The window's own pixels per point.
    pub native_ppp: f32,
    pub mm_per_px: f32,
    pub insets: Insets,
}

/// The UI's pixels per point: the short side is kept between 360 and 412 points, as on phones.
pub fn ui_ppp(size_px: (u32, u32), native: f32) -> f32 {
    let native = if native.is_finite() && native > 0.0 {
        native
    } else {
        1.0
    };
    let short = size_px.0.min(size_px.1).max(1) as f32;
    short / (short / native).clamp(360.0, 412.0)
}

/// How long somebody counts as having just joined.
const JOINED_SECS: f64 = 4.0;
/// How long Remove waits after the question has appeared, in seconds.
const ASK_PAUSE: f64 = 0.4;
/// A co-op session is kept going this long with the app in the background, then left.
const AWAY_LIMIT: f32 = 60.0;
/// How often a Bluetooth host asks the radio whether it is still advertising.
const HOST_CHECK: f32 = 0.5;

/// What to do once Bluetooth is allowed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Host,
    Search,
}

pub struct Game {
    pub opts: Options,
    data_dir: Option<PathBuf>,
    pub save: Save,
    pub screen: Screen,
    /// Settings shown over a paused run.
    settings_over: bool,
    pub run: Option<Box<dyn Run>>,
    pub practice: bool,
    pub carrier: Carrier,
    pending: Option<Pending>,
    /// Seconds since the last frame, uncapped.
    real_dt: f32,
    browser: Option<WifiBrowser>,
    pub rooms: Vec<Room>,
    /// A room of another version is near, over Wi-Fi. It is not among the rooms.
    pub other_version: bool,
    pub searching: f32,
    pub note: Option<String>,
    touches: Touches,
    control: Control,
    ui_input: Input,
    pub hud: HudState,
    pub stage: Stage,
    /// A world with nobody doing anything, to stand the fair up behind the menus.
    idle: View,
    stills: Stills,
    /// The places are up to host after choosing, rather than to practise.
    pub to_host: bool,
    /// The places shown over an open room.
    pub choosing: bool,
    /// How many the room last asked to join holds.
    pub room_max: u8,
    pub captions: Captions,
    /// What has been explained since the app was started. Not in the save.
    pub tips: Tips,
    licences: Scroll,
    settings_scroll: Scroll,
    /// Since when a knock has gone unanswered.
    pub connecting_since: Option<f64>,
    /// The host has answered that knock: they are playing, and we get in at the next break.
    pub told_to_wait: bool,
    /// Who is in the room, and when each came in.
    arrived: Vec<(String, f64)>,
    /// The seat the host is being asked about, and whose it was when asked: seats move.
    removing: Option<(u8, String, f64)>,
    /// A setting has changed under a finger that is still down.
    unsaved: bool,
    /// The place the stage was built for.
    stage_place: Place,
    /// A place that could not be loaded, and is given up.
    pub no_place: Option<Place>,
    /// Whoever draws loads the places, and hands their stages over. Otherwise the game does it itself, at once.
    pub stages_come: bool,
    pub egui: egui::Context,
    pub audio: Audio,
    platform: Box<dyn Platform>,
    pub time: f64,
    screen_key: String,
    screen_since: f64,
    ended: Option<Ended>,
    /// Only while somebody else is the host.
    shared: Option<Shared>,
    /// Lanterns that have had their turn on this results screen.
    lanterns_sounded: usize,
    credits: Scroll,
    bot: Bot,
    keys: [bool; 4],
    pt_per_mm: f32,
    mm_per_px: f32,
    ppp: f32,
    safe: Rect,
    pub quit: bool,
    awake: bool,
    /// Seconds spent in the background with a session.
    away: f32,
    /// A pause has been asked for on the way to the background and the run has not stopped yet.
    pause_sent: bool,
    /// Scanning and the multicast lock were given up in the background.
    released: bool,
    /// Seconds to the next look at the hosting radio, and whether the note on screen is its complaint.
    host_check: f32,
    host_trouble: bool,
    /// Text of the frame counter, written by whoever times the frames.
    pub fps_line: String,
}

/// The records as they stood when a run finished.
#[derive(Clone, Copy, Default)]
struct Ended {
    /// When the results began, or when it was heard how it ended if that came later.
    at: f64,
    known: Known,
    best: Best,
    /// Lantern bits by place.
    lanterns: [u8; 4],
}

impl Ended {
    /// Word of the end may come after the results have begun. Its pause and its lanterns count from then on. But results that are up stay up.
    fn hears(&mut self, known: Known, now: f64) {
        if known == self.known || known.is_open() && !self.known.is_open() {
            return;
        }
        let up = (now - self.at) as f32 >= self.known.hold();
        if !known.is_open() {
            self.at = if up {
                now - (known.hold() + night::FADE) as f64
            } else {
                now
            };
        }
        self.known = known;
    }
}

/// Seconds for which a game that was given up may still come back: as long as it takes to notice that the link is gone once more and to look for the host,
/// and a little to spare.
const LET_IN: f32 = 15.0;

/// What this phone knows by itself of a game somebody else runs: that it was in it, where, and what it was told at the end. The host is believed. How
/// long this phone was in the game is not held against it, as whoever was out of touch would lose what they have won: so a host that is not honest can give
/// its guests a whole night after a moment, and in Endless anything.
struct Shared {
    /// Where and how it is played, and its seed, as it was told when the game began.
    config: RunConfig,
    /// Where this phone sits. Nobody moves during a game.
    seat: u8,
    /// Seconds in the room, or on the way there, since this phone has given up the game. `None`: it has not.
    given_up: Option<f32>,
    /// What may be kept of the host's figures. They count as they are when the game is over; whatever is said after that changes nothing.
    end: Option<Score>,
    /// It is in the records.
    kept: bool,
}

impl Shared {
    fn new(view: &View) -> Shared {
        Shared {
            config: view.config,
            seat: view.me,
            given_up: None,
            end: None,
            kept: false,
        }
    }

    /// Whether this can still be that game. Players come and go, so their number says nothing.
    fn is_that(&self, view: &View) -> bool {
        let of = |c: &RunConfig| (c.seed, c.place, c.scenario);
        self.seat == view.me && of(&self.config) == of(&view.config)
    }
}

fn bits(save: &Save) -> [u8; 4] {
    Place::ALL.map(|p| save.lanterns_at(place_key(p)))
}

/// What the lanterns won since `before` have opened.
fn opened(before: [u8; 4], save: &Save) -> Vec<String> {
    let after = bits(save);
    let count = |b: [u8; 4]| b.iter().map(|b| b.count_ones()).sum::<u32>();
    let mut said = Vec::new();
    for p in Place::ALL {
        let need = NEEDED[p.index()];
        if FINISHED.contains(&p) && count(before) < need && count(after) >= need {
            said.push(format!("The {} is open", where_to::name(p)));
        }
    }
    for p in Place::ALL {
        if before[p.index()] & 1 == 0 && after[p.index()] & 1 != 0 {
            said.push(format!("Endless is open: {}", where_to::name(p)));
        }
    }
    said
}

fn apply_volumes(audio: &Audio, s: &Settings) {
    audio.set_volumes(s.music, s.effects, s.background);
}

fn idle_view(save: &Save, place: Place) -> View {
    let config = RunConfig {
        scenario: Scenario::Quiet,
        place,
        ..RunConfig::default()
    };
    View {
        world: Sim::new(config).world().clone(),
        config,
        seats: vec![sev_net::Seat {
            guest: save.guest(),
            ready: false,
            connected: true,
            gone: false,
        }],
        me: 0,
        phase: Phase::Lobby,
        rtt_ms: None,
        partner_left: false,
    }
}

fn save_file(opts: &Options) -> &'static str {
    if opts.bot || opts.test_save {
        Save::TEST_FILE
    } else {
        Save::FILE
    }
}

/// The place last chosen, or the fair if that one cannot be chosen any more.
fn chosen(save: &Save) -> Place {
    let p = Place::ALL[save.last_place as usize % Place::ALL.len()];
    if where_to::shut(save, p).is_none() {
        p
    } else {
        Place::Fair
    }
}

fn sound_place(p: Place) -> SoundPlace {
    SoundPlace::ALL[p.index()]
}

impl Game {
    pub fn new(
        opts: Options,
        data_dir: Option<PathBuf>,
        library: &Library,
        platform: Box<dyn Platform>,
        audio: Audio,
    ) -> Game {
        let file = save_file(&opts);
        let load = |dir: &std::path::Path| Save::load_from(dir, file);
        let mut save = data_dir.as_deref().map(load).unwrap_or_else(|| {
            // Screenshots are repeatable: no clock, no disk.
            let mut save = Save::default();
            (save.name, save.crest) = (crate::settings::guest_name(2, 0), 1);
            save
        });
        save.settings.swap_hands |= opts.swap_hands;
        let egui = egui::Context::default();
        ui::install_fonts(&egui);
        apply_volumes(&audio, &save.settings);
        let idle = idle_view(&save, opts.place.unwrap_or_else(|| chosen(&save)));
        let stage_place = opts.place.unwrap_or_default();
        let stills = Stills::load(&egui);
        let mut game = Game {
            data_dir,
            screen: Screen::Title,
            settings_over: false,
            run: None,
            practice: false,
            carrier: if opts.bluetooth {
                Carrier::Bluetooth
            } else {
                Carrier::Wifi
            },
            pending: None,
            real_dt: 0.0,
            browser: None,
            rooms: Vec::new(),
            other_version: false,
            searching: 0.0,
            note: None,
            touches: Touches::default(),
            control: Control::default(),
            ui_input: Input::default(),
            hud: HudState::new(),
            stage: Stage::new(library),
            idle,
            stills,
            to_host: false,
            choosing: false,
            room_max: 2,
            captions: Captions::default(),
            tips: Tips::default(),
            licences: Scroll::default(),
            settings_scroll: Scroll::default(),
            connecting_since: None,
            told_to_wait: false,
            arrived: Vec::new(),
            removing: None,
            unsaved: false,
            stage_place,
            no_place: None,
            stages_come: false,
            egui,
            audio,
            platform,
            time: 0.0,
            screen_key: String::new(),
            screen_since: 0.0,
            ended: None,
            shared: None,
            lanterns_sounded: 0,
            credits: Default::default(),
            bot: Bot::default(),
            keys: [false; 4],
            pt_per_mm: 6.3,
            mm_per_px: 0.06,
            ppp: 2.625,
            safe: Rect::from_min_size(Pos2::ZERO, vec2(914.0, 411.0)),
            quit: false,
            awake: false,
            away: 0.0,
            pause_sent: false,
            released: false,
            host_check: 0.0,
            host_trouble: false,
            fps_line: String::new(),
            save,
            opts,
        };
        game.start_from_options();
        game
    }

    /// `--host`, `--join-first` and `--scenario` go straight into a run or a room, and so does the scripted player.
    fn start_from_options(&mut self) {
        if self.opts.host {
            self.perform(Cmd::Host);
        } else if self.opts.join_first {
            self.perform(Cmd::Search);
        } else if self.opts.scenario.is_some()
            || (self.opts.bot && (self.opts.shot.is_none() || self.opts.tryout))
        {
            self.perform(Cmd::StartPractice);
        }
    }

    /// A new one each time, unless the command line has fixed it.
    fn seed(&self) -> u64 {
        self.opts.seed.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1)
        })
    }

    pub fn config(&self, players: u8) -> RunConfig {
        let seed = self.seed();
        let s = &self.save.settings;
        let place = self.chosen();
        let scenario = if self.opts.tryout {
            Scenario::Tryout
        } else {
            self.opts
                .scenario
                .unwrap_or_else(|| self.save.scenario(place))
        };
        RunConfig {
            seed,
            players,
            scenario,
            aim_assist: s.aim_help,
            passages: s.passages,
            adaptive: s.adaptive,
            place,
        }
    }

    /// Where the next run will be.
    pub fn chosen(&self) -> Place {
        if self.opts.tryout {
            return Place::Fair;
        }
        self.opts.place.unwrap_or_else(|| chosen(&self.save))
    }

    /// What this app is called.
    pub fn name(&self) -> &'static str {
        if self.opts.tryout {
            tryout::NAME
        } else {
            "Severending"
        }
    }

    pub fn store(&self) {
        if let Some(d) = &self.data_dir {
            self.save.store_to(d, save_file(&self.opts));
        }
    }

    fn phase(&self) -> Option<Phase> {
        self.run.as_ref().map(|r| r.view().phase)
    }

    /// True while fingers are thumbs on the game rather than presses on controls.
    fn playing(&self) -> bool {
        self.phase() == Some(Phase::Playing) && !self.settings_over
    }

    /// `after` is the seconds between the last frame and this touch, for stroke speeds.
    pub fn touch(&mut self, id: u64, phase: TouchPhase, px: (f32, f32), after: f32) {
        let pt = pos2(px.0 / self.ppp, px.1 / self.ppp);
        let mm = Vec2::new(px.0, px.1) * self.mm_per_px;
        let t = (self.time + after.clamp(0.0, 0.1) as f64) as f32;
        let game_finger = self.playing();
        match phase {
            TouchPhase::Down => {
                self.ui_input.down(id, pt, self.time);
                if game_finger && !pause_rect(self.safe).expand(4.0).contains(pt) {
                    self.touches.down(id, mm, t);
                }
            }
            TouchPhase::Move => {
                self.ui_input.moved(id, pt);
                self.touches.moved(id, mm, t);
            }
            TouchPhase::Up => {
                self.ui_input.up(id, pt);
                self.touches.up(id, mm, t);
            }
            TouchPhase::Cancel => {
                self.ui_input.cancel(id);
                self.touches.cancel(id);
            }
        }
        for a in self.touches.take_actions() {
            self.control.draw(a);
        }
    }

    pub fn key(&mut self, key: Key, down: bool) {
        match key {
            Key::Up => self.keys[0] = down,
            Key::Down => self.keys[1] = down,
            Key::Left => self.keys[2] = down,
            Key::Right => self.keys[3] = down,
            Key::Act(a) => {
                if down && self.playing() {
                    self.control.draw(a);
                }
            }
        }
    }

    /// Android's Back, or Escape.
    pub fn back(&mut self) {
        self.sound(Sfx::UiBack);
        if self.settings_over || self.choosing {
            (self.settings_over, self.choosing) = (false, false);
            return;
        }
        if self.removing.take().is_some() {
            return;
        }
        match self.phase() {
            Some(Phase::Playing) => self.pause(),
            Some(Phase::Paused { .. }) => self.resume(),
            Some(Phase::Lobby) => self.perform(Cmd::Back),
            Some(Phase::Connecting) => self.perform(Cmd::Rooms),
            Some(Phase::Closed(sev_net::Closed::Removed)) => self.perform(Cmd::Rooms),
            Some(Phase::Results | Phase::Interrupted | Phase::Closed(_)) => {
                self.perform(Cmd::Leave)
            }
            // A countdown or a wait is left alone: one press must not throw a run away.
            Some(_) => {}
            None => match self.screen {
                Screen::Title => self.quit = true,
                Screen::Join => self.perform(Cmd::ChangeConnection),
                _ => self.perform(Cmd::Back),
            },
        }
    }

    fn pause(&mut self) {
        if let Some(r) = &mut self.run {
            r.pause();
        }
        self.touches.clear();
        self.control.clear();
    }

    fn resume(&mut self) {
        if let Some(r) = &mut self.run {
            r.resume();
        }
    }

    /// The app is going behind something else.
    pub fn background(&mut self) {
        // Practice stops ticking altogether, so a count back into the run is stopped too.
        if self.practice && matches!(self.phase(), Some(Phase::Resuming(_))) {
            self.pause();
        }
        self.pause_if_playing();
        self.touches.clear();
        self.ui_input.spend_all();
        self.keys = [false; 4];
        self.audio.suspend();
        self.platform.keep_screen_on(false);
        self.awake = false;
        self.store();
    }

    /// The app is out of sight altogether. Outside a session there is no reason to keep the radios busy.
    pub fn hidden(&mut self) {
        if self.run.is_some() || self.released {
            return;
        }
        self.released = true;
        if self.opts.tryout {
            return;
        }
        if let Some(radio) = self.platform.bluetooth() {
            radio.stop_scan();
        }
        self.platform.nearby(false);
    }

    pub fn foreground(&mut self) {
        self.audio.resume();
        self.away = 0.0;
        self.pause_sent = false;
        if !std::mem::take(&mut self.released) || self.run.is_some() || self.screen != Screen::Join
        {
            return;
        }
        match self.carrier {
            Carrier::Wifi => self.platform.nearby(true),
            // Still waiting for permission: the search starts when that is given.
            Carrier::Bluetooth if self.pending.is_none() => {
                if let Some(radio) = self.platform.bluetooth() {
                    self.note = radio.start_scan().err();
                }
            }
            Carrier::Bluetooth => {}
        }
    }

    /// Ask once for a pause each time the run is found going.
    fn pause_if_playing(&mut self) {
        if self.phase() != Some(Phase::Playing) {
            self.pause_sent = false;
        } else if !self.pause_sent {
            self.pause();
            self.pause_sent = true;
        }
    }

    /// Keep a session alive while there is no window. False when there is nothing left to keep ticking.
    pub fn background_tick(&mut self, dt: f32) -> bool {
        if self.run.is_none() || self.practice {
            return false;
        }
        self.away += dt;
        if self.away >= AWAY_LIMIT {
            self.leave();
            return false;
        }
        // The countdown may end, or the partner may resume, while nobody is looking.
        self.pause_if_playing();
        if let Some(r) = &mut self.run {
            r.update(dt, PlayerInput::default());
            r.drain_events();
        }
        self.follow_shared(dt);
        self.pause_if_playing();
        self.poll_host(dt);
        true
    }

    /// The radio answers late: an advert that never started, or stopped, must not leave the host waiting for ever.
    fn poll_host(&mut self, dt: f32) {
        self.host_check -= dt;
        let hosting = self.carrier == Carrier::Bluetooth
            && !self.practice
            && self.run.as_ref().is_some_and(|r| r.view().me == 0);
        if !hosting || self.host_check > 0.0 {
            return;
        }
        self.host_check = HOST_CHECK;
        match self.platform.bluetooth().and_then(|r| r.host_error()) {
            Some(e) => (self.note, self.host_trouble) = (Some(e), true),
            None if std::mem::take(&mut self.host_trouble) => self.note = None,
            None => {}
        }
    }

    pub fn has_session(&self) -> bool {
        self.run.is_some()
    }

    fn sound(&mut self, sfx: Sfx) {
        self.audio.play(sfx, 0.7, 0.0, 1.0);
    }

    fn vibrate(&mut self, p: Pulse) {
        if self.save.settings.vibration {
            let (ms, a) = p.shape();
            self.platform.vibrate(ms, a);
        }
    }

    fn radio_state(&mut self) -> RadioState {
        self.platform
            .bluetooth()
            .map(|b| b.state())
            .unwrap_or(RadioState::Unsupported)
    }

    /// Bluetooth permissions are asked for here and nowhere else.
    fn want_bluetooth(&mut self, then: Pending) -> bool {
        let state = self.radio_state();
        self.note = bt::explain(state).map(str::to_string);
        if state == RadioState::Ready {
            return true;
        }
        self.pending = Some(then);
        if let Some(radio) = self.platform.bluetooth() {
            match state {
                RadioState::NeedsPermission => radio.request_permission(),
                RadioState::Off => radio.request_enable(),
                // Refused before: only the system settings can undo that.
                RadioState::Denied => radio.open_settings(),
                _ => {}
            }
        }
        false
    }

    fn host(&mut self) {
        let guest = self.save.guest();
        let config = self.config(2);
        match self.carrier {
            Carrier::Wifi => {
                self.platform.nearby(true);
                match net_glue::host_wifi(guest, config) {
                    Ok(r) => self.run = Some(r),
                    Err(e) => {
                        log::warn!("host: {e}");
                        self.note = Some("Couldn't open a room. Check that Wi-Fi is on.".into());
                        self.screen = Screen::Nearby;
                    }
                }
            }
            Carrier::Bluetooth => {
                if !self.want_bluetooth(Pending::Host) {
                    self.screen = Screen::Nearby;
                    return;
                }
                let room = config.seed as u16 ^ (config.seed >> 16) as u16;
                let Some(radio) = self.platform.bluetooth() else {
                    return;
                };
                match radio.start_host(&guest, room) {
                    Ok(l) => self.run = Some(net_glue::host_link(guest, config, l)),
                    Err(e) => {
                        self.note = Some(e);
                        self.screen = Screen::Nearby;
                    }
                }
            }
        }
        self.practice = false;
    }

    fn search(&mut self) {
        self.stop_search();
        self.screen = Screen::Join;
        self.searching = 0.0;
        self.note = None;
        match self.carrier {
            Carrier::Wifi => {
                self.platform.nearby(true);
                match WifiBrowser::new() {
                    Ok(b) => self.browser = Some(b),
                    Err(e) => {
                        log::warn!("search: {e}");
                        self.note =
                            Some("Couldn't search the network. Check that Wi-Fi is on.".into());
                    }
                }
            }
            Carrier::Bluetooth => {
                if !self.want_bluetooth(Pending::Search) {
                    return;
                }
                if let Some(radio) = self.platform.bluetooth() {
                    self.note = radio.start_scan().err();
                }
            }
        }
    }

    fn stop_search(&mut self) {
        self.browser = None;
        self.rooms.clear();
        self.other_version = false;
        if let Some(radio) = self.platform.bluetooth() {
            radio.stop_scan();
        }
    }

    fn join(&mut self, room: Room) {
        let guest = self.save.guest();
        (self.room_max, self.carrier) = (room.max_players, room.carrier);
        let run = match room.carrier {
            Carrier::Wifi => net_glue::join_wifi(guest, &room),
            Carrier::Bluetooth => {
                let Some(radio) = self.platform.bluetooth() else {
                    return;
                };
                let connect = radio.connector(&room.id);
                radio.stop_scan();
                net_glue::join_link(guest, connect)
            }
        };
        self.browser = None;
        self.practice = false;
        self.shared = None;
        self.run = Some(run);
    }

    fn leave(&mut self) {
        if let Some(mut r) = self.run.take() {
            r.leave();
        }
        // The Try-out has no radio to put down, and may not touch one.
        if !self.opts.tryout {
            if let Some(radio) = self.platform.bluetooth() {
                radio.stop_host();
            }
            self.platform.nearby(false);
            self.stop_search();
        }
        self.screen = Screen::Title;
        (self.settings_over, self.choosing) = (false, false);
        self.captions.clear();
        self.arrived.clear();
        self.connecting_since = None;
        self.ended = None;
        self.shared = None;
        self.note = None;
        self.pending = None;
        self.host_trouble = false;
        self.away = 0.0;
        self.control.clear();
        self.touches.clear();
    }

    /// The open room's place, or the one chosen for the next run.
    fn place_for_next(&self) -> Place {
        self.run
            .as_ref()
            .map_or_else(|| self.chosen(), |r| r.view().config.place)
    }

    /// Note who has come in. Those found there on walking in are not news.
    fn note_arrivals(&mut self) {
        let Some(view) = self.run.as_ref().map(|r| r.view()) else {
            return;
        };
        if !matches!(view.phase, Phase::Lobby | Phase::Results) {
            return;
        }
        let at = if self.arrived.is_empty() {
            f64::NEG_INFINITY
        } else {
            self.time
        };
        self.arrived
            .retain(|(n, _)| view.seats.iter().any(|s| s.guest.name == *n));
        for s in &view.seats {
            if !self.arrived.iter().any(|(n, _)| *n == s.guest.name) {
                self.arrived.push((s.guest.name.clone(), at));
            }
        }
    }

    /// The seat still being asked about: not if it has changed hands or the screen has moved on.
    fn asking(&self) -> Option<u8> {
        let (i, name, _) = self.removing.as_ref()?;
        let view = self.run.as_ref()?.view();
        let there = matches!(view.phase, Phase::Lobby | Phase::Results)
            && view
                .seats
                .get(*i as usize)
                .is_some_and(|s| !s.gone && s.guest.name == *name);
        there.then_some(*i)
    }

    fn step_back(&mut self) {
        if self.removing.take().is_some() {
        } else if self.settings_over || self.choosing {
            (self.settings_over, self.choosing) = (false, false);
        } else if matches!(self.phase(), Some(Phase::Lobby | Phase::Connecting)) {
            let nearby = !self.practice;
            self.leave();
            if nearby {
                self.screen = Screen::Nearby;
            }
        } else if self.run.is_some() {
            self.leave();
        } else {
            match self.screen {
                Screen::Where if self.to_host => self.screen = Screen::Nearby,
                Screen::Practice => (self.screen, self.to_host) = (Screen::Where, false),
                Screen::Licences => self.screen = Screen::Credits,
                _ => self.leave(),
            }
        }
    }

    /// A place has been picked: for the open room, to host in, or to practise in.
    fn choose(&mut self, place: Place) {
        if where_to::shut(&self.save, place).is_some() {
            return;
        }
        self.save.last_place = place.index() as u8;
        self.store();
        self.idle = idle_view(&self.save, self.chosen());
        if std::mem::take(&mut self.choosing) {
            let scenario = self
                .opts
                .scenario
                .unwrap_or_else(|| self.save.scenario(place));
            // Whatever is picked, and be it the same again: the next game is another one, for those who join as well.
            let seed = self.seed();
            if let Some(r) = &mut self.run {
                let config = RunConfig {
                    seed,
                    place,
                    scenario,
                    ..r.view().config
                };
                r.set_config(config);
            }
        } else if self.to_host {
            self.screen = Screen::Nearby;
            self.host();
        } else {
            self.screen = Screen::Practice;
        }
    }

    pub fn perform(&mut self, cmd: Cmd) {
        if self.opts.tryout && !tryout::has(&cmd) {
            return;
        }
        match cmd {
            Cmd::Nearby => {
                self.screen = Screen::Nearby;
                self.note = None;
            }
            Cmd::Practice => {
                (self.screen, self.to_host) = (Screen::Where, false);
            }
            Cmd::HostWhere => {
                (self.screen, self.to_host) = (Screen::Where, true);
                self.note = None;
            }
            Cmd::WhereTo => self.choosing = true,
            Cmd::ChoosePlace(place) => self.choose(place),
            Cmd::Licences => {
                self.licences = Scroll::default();
                self.screen = Screen::Licences;
            }
            Cmd::Settings => {
                self.settings_scroll = Scroll::default();
                if self.run.is_some() {
                    self.settings_over = true;
                } else {
                    self.screen = Screen::Settings;
                }
            }
            Cmd::AskRemove(seat) => {
                self.removing = self.run.as_ref().and_then(|r| {
                    let s = r.view().seats.get(seat as usize)?;
                    Some((seat, s.guest.name.clone(), self.time))
                });
            }
            Cmd::Keep => self.removing = None,
            Cmd::Rooms => {
                self.leave();
                self.search();
            }
            Cmd::Remove(seat) => {
                // A double tap on a card must not answer the question it has only just raised.
                let asked = self.removing.as_ref().map_or(self.time, |r| r.2);
                if self.time - asked < ASK_PAUSE {
                    return;
                }
                // Only the seat that was asked about, and only while it is still theirs.
                if self.asking() == Some(seat) {
                    if let Some(r) = &mut self.run {
                        r.remove(seat);
                    }
                }
                self.removing = None;
            }
            Cmd::Back => {
                self.step_back();
                self.store();
            }
            Cmd::Host => self.host(),
            Cmd::Search | Cmd::Retry => self.search(),
            Cmd::ChangeConnection => {
                self.stop_search();
                self.pending = None;
                self.note = None;
                self.screen = Screen::Nearby;
            }
            Cmd::Carrier(c) => {
                self.carrier = c;
                self.note = None;
                self.pending = None;
            }
            Cmd::Join(room) => self.join(room),
            Cmd::Reroll => {
                let seed = self.time.to_bits() ^ self.config(1).seed;
                let g = random_guest(seed);
                self.save.name = g.name;
                self.save.crest = g.crest;
                self.idle = idle_view(&self.save, self.chosen());
                self.store();
            }
            Cmd::Ready(v) => {
                self.sound(Sfx::UiReady);
                if let Some(r) = &mut self.run {
                    r.set_ready(v);
                }
            }
            Cmd::StartPractice => {
                let mut run = net_glue::practice(self.save.guest(), self.config(1));
                run.start_now();
                self.run = Some(run);
                self.practice = true;
                self.ended = None;
                self.lanterns_sounded = 0;
                self.hud = HudState::new();
                self.captions.clear();
                self.screen = Screen::Practice;
            }
            Cmd::Resume => self.resume(),
            Cmd::Credits => {
                self.credits = Default::default();
                self.screen = Screen::Credits;
            }
            Cmd::Mode(endless) => {
                let place = self.place_for_next();
                self.save.endless = endless && self.save.endless_open(place);
                self.store();
                // A room that is already open is told; a test scene from the command line stays.
                let scenario = self
                    .opts
                    .scenario
                    .unwrap_or_else(|| self.save.scenario(place));
                let seed = self.seed();
                if let Some(r) = &mut self.run {
                    let config = RunConfig {
                        seed,
                        scenario,
                        ..r.view().config
                    };
                    r.set_config(config);
                }
            }
            Cmd::PlayAgain => {
                self.ended = None;
                self.lanterns_sounded = 0;
                self.hud = HudState::new();
                self.control.clear();
                if let Some(r) = &mut self.run {
                    r.play_again();
                }
            }
            Cmd::Leave => self.leave(),
            Cmd::Changed => {
                apply_volumes(&self.audio, &self.save.settings);
                // A slider changes every frame of a drag: written once, when the finger lifts.
                self.unsaved = true;
                self.store_when_let_go();
            }
        }
    }

    fn store_when_let_go(&mut self) {
        if self.unsaved && self.ui_input.pointers.iter().all(|p| p.released) {
            self.unsaved = false;
            self.store();
        }
    }

    fn poll_nearby(&mut self, dt: f32) {
        if let Some(p) = self.pending {
            if self.radio_state() == RadioState::Ready {
                self.pending = None;
                self.note = None;
                match p {
                    Pending::Host => self.host(),
                    Pending::Search => self.search(),
                }
            } else if let Some(line) = bt::explain(self.radio_state()) {
                self.note = Some(line.to_string());
            }
        }
        self.poll_host(dt);
        if self.screen == Screen::Join && self.run.is_none() {
            self.searching += dt;
            if let Some(b) = &mut self.browser {
                self.rooms = b.poll();
                self.other_version = b.another_version_is_near();
            } else if self.carrier == Carrier::Bluetooth && self.pending.is_none() {
                if let Some(radio) = self.platform.bluetooth() {
                    self.rooms = radio.rooms();
                    if let Some(e) = radio.scan_error() {
                        self.note = Some(e);
                    }
                }
            }
            if self.opts.join_first {
                if let Some(room) = self.rooms.first().cloned() {
                    self.join(room);
                }
            }
        }
    }

    fn name_of(&self, seat: u8) -> String {
        self.run
            .as_ref()
            .and_then(|r| r.view().seats.get(seat as usize))
            .map_or_else(|| "Your partner".into(), |s| s.guest.name.clone())
    }

    /// Names are only needed once "your partner" could be more than one.
    fn name_in_a_crowd(&self, seat: u8) -> Option<String> {
        let many = self.run.as_ref().is_some_and(|r| r.view().seats.len() > 2);
        many.then(|| self.name_of(seat))
    }

    /// `before` is your own balance ahead of this step.
    fn events(&mut self, events: &[Event], me: u8, before: Option<u8>) {
        for e in events {
            match *e {
                Event::Cut { player, .. } if player == me => self.vibrate(Pulse::Cut),
                Event::Land { player } if player == me => self.vibrate(Pulse::Land),
                Event::Bat { player, .. } if player == me => self.vibrate(Pulse::Land),
                Event::Hurt { player, .. } => {
                    self.hud.hurt[(player as usize).min(3)] = 0.0;
                    if player == me {
                        self.vibrate(Pulse::Hit);
                    }
                }
                Event::Down { player } => {
                    if player == me {
                        self.vibrate(Pulse::Down);
                    } else {
                        let line = match self.name_in_a_crowd(player) {
                            Some(n) => format!("{n} is down!"),
                            None => "Your partner is down!".into(),
                        };
                        self.hud.banner = Some((line, 0.0));
                        self.hud.ping[(player as usize).min(3)] = 0.0;
                    }
                }
                Event::Ping { player } if player != me => {
                    self.hud.ping[(player as usize).min(3)] = 0.0
                }
                Event::PlayerLeft { player } if player != me => {
                    let name = self.name_of(player);
                    self.hud.banner = Some((format!("{name} has left"), 0.0));
                }
                Event::Rescued { fallen, .. } => {
                    self.vibrate(Pulse::Rescued);
                    self.hud.banner = Some((
                        if fallen == me {
                            "Back on your feet"
                        } else {
                            "Rescued!"
                        }
                        .into(),
                        0.0,
                    ));
                }
                Event::Snag { player, .. } if player == me => self.hud.snag(),
                Event::Act { act } if act > 0 => {
                    // Balance can reach a guest a moment before the event does, so look back a little too.
                    let mine = self
                        .run
                        .as_ref()
                        .and_then(|r| r.view().world.players.get(me as usize));
                    let steadied = mine.is_some_and(|s| {
                        !matches!(s.stance, Stance::Down { .. })
                            && (before.is_some_and(|b| s.balance > b) || self.hud.short < 0.5)
                    });
                    self.hud.act = Some((act, steadied, 0.0));
                }
                Event::OfferDone { .. } => {
                    self.hud.banner = Some(("Everybody across: +40".into(), 0.0))
                }
                _ => {}
            }
        }
    }

    /// Step the run (if any) and the stage.
    fn advance(&mut self, dt: f32) {
        let mut events = Vec::new();
        let own = |run: &dyn Run| {
            let view = run.view();
            view.world.players.get(view.me as usize).map(|s| s.balance)
        };
        let balance_before = self.run.as_deref().and_then(own);
        if balance_before.is_some_and(|b| b < tune::BALANCE) {
            self.hud.short = 0.0;
        }
        if let Some(run) = &mut self.run {
            let camera = self.stage.scene().camera;
            let forward = ground_forward(camera.eye, camera.target);
            let me = run.view().me;
            if let Some(s) = run.view().world.players.get(me as usize) {
                self.control.observe(s.yaw, forward);
            }
            let input = if self.opts.bot {
                self.bot.input(run.view(), dt)
            } else {
                let thumb = self.touches.stick().map(|s| s.value).unwrap_or_else(|| {
                    let k = |b: bool| b as u8 as f32;
                    Vec2::new(
                        k(self.keys[3]) - k(self.keys[2]),
                        k(self.keys[1]) - k(self.keys[0]),
                    )
                    .normalize_or_zero()
                });
                self.control.input(thumb, forward)
            };
            run.update(self.real_dt, input);
            events = run.drain_events();
            self.told_to_wait = run.waits_for_a_break().unwrap_or(self.told_to_wait);
            if self.opts.bot {
                match run.view().phase {
                    Phase::Lobby
                        if !run
                            .view()
                            .seats
                            .get(run.view().me as usize)
                            .is_some_and(|s| s.ready) =>
                    {
                        run.set_ready(true)
                    }
                    Phase::Results
                        if self.ended.is_some_and(|e| {
                            self.time - e.at > 4.0_f64.max(e.known.hold() as f64 + 0.8)
                        }) =>
                    {
                        run.play_again();
                        self.ended = None;
                    }
                    _ => {}
                }
            }
        }
        let opts = StageOptions {
            tryout: self.opts.tryout,
            second_palette: self.save.settings.blue_orange,
            gesture_active: self.touches.gesturing(),
            reduced_motion: self.save.settings.reduced_motion,
            reduced_shake: self.save.settings.reduced_shake,
            menu: self.run.as_ref().is_none_or(|r| {
                matches!(
                    r.view().phase,
                    Phase::Lobby | Phase::Connecting | Phase::Closed(_)
                )
            }),
        };
        let place = self.place();
        self.audio.set_place(sound_place(place));
        if place != self.stage_place && !self.stages_come {
            let stage = Stage::new(&crate::render_glue::library(place).0);
            self.take_stage(place, stage);
        }
        let (view, me) = match &self.run {
            Some(r) => (r.view(), r.view().me),
            None => (&self.idle, 0),
        };
        // A stopped run holds its last picture.
        let frozen = matches!(view.phase, Phase::Paused { .. } | Phase::Waiting { .. });
        // Until the new place is there the old one holds its last picture, behind the menu.
        let shown = place == self.stage_place;
        let mut felt = None;
        if shown {
            self.stage
                .frame(view, &events, if frozen { 0.0 } else { dt }, &opts);
            for s in self.stage.sounds() {
                if s.warns {
                    self.audio.warn(s.sfx, s.gain, s.pan, s.pitch, s.due);
                } else {
                    self.audio.play(s.sfx, s.gain, s.pan, s.pitch);
                }
            }
            // The stage knows which of them are to be felt: whose, into what, and not one after the other.
            felt = match self.stage.rumble() {
                Some(Rumble::Bump) => Some(Pulse::Bump),
                Some(Rumble::Shoulder) => Some(Pulse::Shoulder),
                _ => None,
            };
        }
        self.captions.tick(dt);
        if shown && self.save.settings.captions && view.phase == Phase::Playing {
            let sounds: Vec<Sfx> = self.stage.sounds().iter().map(|s| s.sfx).collect();
            self.captions.hear(view, &events, &sounds);
        } else {
            self.captions.clear();
        }
        if shown {
            self.tips.follow(view, dt);
        }
        // Before those of cuts and hurts, which are stronger and take its place.
        if let Some(pulse) = felt {
            self.vibrate(pulse);
        }
        self.follow_shared(self.real_dt);
        self.mood_and_records();
        self.light_lanterns();
        self.events(&events, me, balance_before);
    }

    fn follow_shared(&mut self, dt: f32) {
        let Some(view) = self.run.as_ref().map(|r| r.view()).filter(|v| v.me != 0) else {
            self.shared = None;
            return;
        };
        // Whatever else is said of the game here, even for a moment: it is another one, or the host has chosen for the next.
        self.shared = self.shared.take().filter(|s| s.is_that(view));
        match view.phase {
            Phase::Playing => {
                // Another game than the last: its results are still to come, even if its countdown was never seen here.
                if self.shared.is_none() {
                    self.ended = None;
                }
                // Nothing else begins a game.
                let on = self.shared.take().filter(|s| s.end.is_none());
                let s = self.shared.insert(on.unwrap_or(Shared::new(view)));
                s.given_up = None;
            }
            // Still the same game, after an interruption as well: this phone may have given up just before it was let in again.
            Phase::Waiting { .. } | Phase::Paused { .. } | Phase::Resuming(_) => {
                if let Some(s) = &mut self.shared {
                    s.given_up = None;
                }
            }
            Phase::Interrupted => {
                if let Some(s) = &mut self.shared {
                    s.given_up = Some(0.0);
                }
            }
            Phase::Results => {
                if let Some(s) = &mut self.shared {
                    s.end
                        .get_or_insert(view.world.score.possible(s.config.scenario));
                    s.given_up = None;
                }
            }
            // Whoever has given up may be let in again and tap "Back to the room" before they are told that the game goes on. So it is only put aside,
            // and not for long.
            Phase::Lobby | Phase::Connecting => {
                self.shared = self.shared.take().and_then(|mut s| {
                    let aside = s.given_up? + dt;
                    s.given_up = Some(aside);
                    (aside <= LET_IN).then_some(s)
                });
            }
            Phase::Countdown(_) | Phase::Closed(_) => self.shared = None,
        }
    }

    /// The game and the figures that may go into the records. Whoever is the host, or alone, has counted them. For the others there is nothing if they
    /// have not been in the game, or if it has been written down.
    fn to_keep(&self, view: &View) -> Option<(RunConfig, Score)> {
        if view.me == 0 {
            return Some((view.config, view.world.score));
        }
        let shared = self.shared.as_ref().filter(|s| !s.kept)?;
        Some((shared.config, shared.end?))
    }

    fn mood_and_records(&mut self) {
        let Some(run) = &self.run else {
            self.audio.set_mood(Mood::Menu);
            return;
        };
        let view = run.view();
        let mood = match view.phase {
            Phase::Playing => {
                // Alone, the last balance pip is the edge that a fallen partner is for two.
                match (self.stage.mood(), view.world.players.as_slice()) {
                    (Mood::Run { pressure }, [only]) if only.balance <= 1 => {
                        Mood::Peril { pressure }
                    }
                    (mood, _) => mood,
                }
            }
            Phase::Results => Mood::Results,
            Phase::Lobby | Phase::Connecting | Phase::Closed(_) => Mood::Menu,
            _ => Mood::Silent,
        };
        self.audio.set_mood(mood);
        match view.phase {
            Phase::Results if self.ended.is_none() => {
                let kept = self.to_keep(view);
                self.ended = Some(Ended {
                    at: self.time,
                    known: Known::of(view),
                    best: if view.config.scenario == Scenario::Tryout {
                        self.save.tryout_best()
                    } else {
                        self.save.best(view.config.place)
                    },
                    lanterns: bits(&self.save),
                });
                self.lanterns_sounded = 0;
                // Attract runs and stress scenes are not records.
                let alone = view.me == 0;
                if let Some((config, score)) = kept.filter(|_| !self.opts.bot) {
                    let total = score.total(config.passages);
                    match config.scenario {
                        Scenario::Run => {
                            self.save.record(config.place, score.seconds(), total);
                            self.store();
                        }
                        Scenario::Tryout if alone => {
                            self.save.record_tryout(score.seconds(), total);
                            self.store();
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        if let (Phase::Results, Some(ended)) = (view.phase, &mut self.ended) {
            ended.hears(Known::of(view), self.time);
        }
        // A guest can reach the results a moment before the snapshot that says how the night ended, so a
        // night is looked at for as long as its results are up. Lanterns are only ever added.
        let kept = self
            .to_keep(view)
            .filter(|k| k.0.scenario == Scenario::Night);
        if let (Phase::Results, Some((config, score)), false) = (view.phase, kept, self.opts.bot) {
            let bits = if view.me == 0 {
                lanterns(&view.world, &config)
            } else if score.ticks < (tune::NIGHT_LENGTH * sev_sim::TICK_HZ as f32) as u32 {
                // There is no bell before the night has been as long as a night is.
                0
            } else {
                let mut world = view.world.clone();
                world.score = score;
                lanterns(&world, &config)
            };
            let mut next = self.save.clone();
            next.record_night(place_key(config.place), bits, score.total(config.passages));
            // Until it is known how it ended the lanterns are still to come.
            if let (Some(s), Some(_)) = (&mut self.shared, view.world.over) {
                s.kept = true;
            }
            if next != self.save {
                self.save = next;
                self.store();
            }
        }
        if matches!(view.phase, Phase::Countdown(_)) {
            self.ended = None;
        }
    }

    /// One sound as each earned lantern catches, each higher than the last.
    fn light_lanterns(&mut self) {
        let (Some(run), Some(ended)) = (&self.run, self.ended) else {
            return;
        };
        let view = run.view();
        if view.phase != Phase::Results || ended.known != Known::Bell {
            return;
        }
        let bits = lanterns(&view.world, &view.config);
        let since = (self.time - ended.at) as f32;
        while self.lanterns_sounded < 3 && since >= night::lantern_at(self.lanterns_sounded) {
            let i = self.lanterns_sounded;
            if bits & (1 << i) != 0 {
                let earned_before = (bits & ((1 << i) - 1)).count_ones();
                self.audio
                    .play(Sfx::LanternLit, 0.9, 0.0, 1.0 + 0.12 * earned_before as f32);
            }
            self.lanterns_sounded += 1;
        }
    }

    /// One frame of everything. The returned output holds the UI; [`Stage::scene`] holds the world.
    pub fn frame(&mut self, f: &FrameIn) -> (egui::FullOutput, f32) {
        // Animation takes capped steps; the session gets the real gap, or it could not tell a dropout from a slow frame.
        let dt = f.dt.clamp(0.0, 0.1);
        self.real_dt = f.dt.max(0.0);
        self.time += dt as f64;
        self.ppp = ui_ppp(f.size_px, f.native_ppp);
        self.mm_per_px = f.mm_per_px;
        self.pt_per_mm = 1.0 / (f.mm_per_px * self.ppp);
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            vec2(f.size_px.0 as f32, f.size_px.1 as f32) / self.ppp,
        );
        let i = f.insets;
        self.safe = Rect::from_min_max(
            pos2(i.left, i.top),
            pos2(screen.right() - i.right, screen.bottom() - i.bottom),
        );
        let layout = Layout {
            width_mm: f.size_px.0 as f32 * f.mm_per_px,
            swap_hands: self.save.settings.swap_hands,
            stick_radius_mm: self.save.settings.stick_mm,
        };
        self.touches.layout = layout;

        ui::set_text_scale(TEXT_SCALES[self.save.settings.text_size as usize % 3]);
        self.poll_nearby(dt);
        self.advance(dt);
        if self.phase() != Some(Phase::Lobby) {
            self.choosing = false;
        }
        if !self.playing() {
            self.touches.clear();
        }
        self.hud.follow(&self.touches, dt);

        let awake = matches!(
            self.phase(),
            Some(Phase::Playing | Phase::Countdown(_) | Phase::Resuming(_) | Phase::Waiting { .. })
        );
        if awake != self.awake {
            self.awake = awake;
            self.platform.keep_screen_on(awake);
        }

        let mut raw = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            predicted_dt: dt.max(1.0 / 120.0),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(self.ppp);

        let key = match (&self.run, self.settings_over) {
            (_, true) => "settings".to_string(),
            _ if self.choosing => "choosing".to_string(),
            // The results arrive after a hold: fingers resting through it must not press them.
            (Some(r), _) if r.view().phase == Phase::Results => {
                let since = |e: Ended| (self.time - e.at) as f32;
                let shown = self.ended.is_some_and(|e| since(e) >= e.known.hold());
                // Nor the way out that there is while the end is waited for.
                let waits = self
                    .ended
                    .is_some_and(|e| e.known.is_open() && since(e) >= night::FELL_HOLD);
                format!("results {shown} {}", waits && !shown)
            }
            (Some(r), _) => format!("{:?}", std::mem::discriminant(&r.view().phase)),
            (None, _) => format!("{:?}", self.screen),
        };
        if key != self.screen_key {
            self.screen_key = key;
            self.screen_since = self.time;
            self.ui_input.spend_all();
        }
        let enter = ((self.time - self.screen_since) as f32 / 0.28).min(1.0);

        let (chosen_place, shown_place) = (self.chosen(), self.place());
        let ctx = self.egui.clone();
        let mut cmds = Vec::new();
        let mut clicked = false;
        let mut wants_pause = false;
        ctx.begin_pass(raw);
        self.ui_input.hits.clear();
        {
            if self.phase() != Some(Phase::Connecting) {
                self.connecting_since = None;
            } else if self.connecting_since.is_none() {
                self.connecting_since = Some(self.time);
            }
            let waited = self.time - self.connecting_since.unwrap_or(self.time);
            self.note_arrivals();
            let joined = self
                .arrived
                .iter()
                .filter(|(_, at)| self.time - at < JOINED_SECS)
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(n, _)| n.clone());
            let asking = self.asking();
            let mut ui = Ui {
                p: ctx.layer_painter(egui::LayerId::background()),
                input: &mut self.ui_input,
                screen,
                safe: self.safe,
                time: self.time,
                dt,
                enter,
                clicked: false,
                clip: None,
            };
            if asking.is_none() {
                self.removing = None;
            }
            let version = if self.opts.tryout {
                concat!("Severending Try-out ", env!("CARGO_PKG_VERSION"))
            } else {
                concat!("Severending ", env!("CARGO_PKG_VERSION"))
            };
            let vibrator = self.platform.has_vibrator();
            if self.settings_over {
                cmds = menus::settings(
                    &mut ui,
                    &mut self.save,
                    &mut self.settings_scroll,
                    version,
                    vibrator,
                    self.opts.tryout,
                );
            } else if self.choosing {
                cmds = where_to::where_to(&mut ui, &self.save, &self.stills, shown_place);
            } else if let Some(run) = &self.run {
                let view = run.view();
                let camera = self.stage.scene().camera;
                let hud_in = HudIn {
                    view,
                    camera,
                    touches: &self.touches,
                    state: &self.hud,
                    pt_per_mm: self.pt_per_mm,
                    carrier: self.carrier,
                    practice: self.practice,
                    captions: &self.captions,
                    tips: &self.tips,
                };
                match view.phase {
                    phase if on(phase) && self.no_place == Some(view.config.place) => {
                        cmds = menus::no_place(&mut ui, view.config.place)
                    }
                    Phase::Connecting => {
                        let been_in = !self.arrived.is_empty();
                        cmds = menus::connecting(
                            &mut ui,
                            self.carrier,
                            waited,
                            been_in,
                            self.told_to_wait,
                        );
                    }
                    Phase::Lobby => {
                        cmds = room::lobby(
                            &mut ui,
                            &room::RoomIn {
                                view,
                                carrier: self.carrier,
                                note: self.note.as_deref(),
                                endless_open: self.save.endless_open(view.config.place),
                                can_remove: view.me == 0 && run.can_remove(),
                                asking,
                                joined: joined.as_deref(),
                            },
                        )
                    }
                    Phase::Countdown(left) => {
                        let night = view.config.scenario == Scenario::Night;
                        menus::countdown(&mut ui, left, false, night, view.config.place)
                    }
                    Phase::Resuming(left) => {
                        hud(&mut ui, &hud_in);
                        menus::countdown(&mut ui, left, true, false, view.config.place);
                    }
                    Phase::Playing if view.config.place != self.stage_place => {
                        menus::getting_ready(&mut ui, view.config.place)
                    }
                    Phase::Playing => wants_pause = hud(&mut ui, &hud_in),
                    Phase::Paused { by } => {
                        let who = (by != view.me).then(|| {
                            if view.seats.len() > 2 {
                                view.seats.get(by as usize).map_or_else(
                                    || "Your partner".to_string(),
                                    |s| s.guest.name.clone(),
                                )
                            } else {
                                "Your partner".to_string()
                            }
                        });
                        cmds = menus::pause(&mut ui, who, self.save.settings.swap_hands)
                    }
                    Phase::Waiting { left, .. } => cmds = menus::waiting(&mut ui, view, left),
                    Phase::Results => {
                        let ended = self.ended.unwrap_or(Ended {
                            at: self.time,
                            known: Known::of(view),
                            lanterns: bits(&self.save),
                            ..Ended::default()
                        });
                        let o = menus::Outcome {
                            view,
                            previous: ended.best,
                            opened: opened(ended.lanterns, &self.save),
                            known: ended.known,
                            since: (self.time - ended.at) as f32,
                            can_remove: view.me == 0 && run.can_remove(),
                            asking,
                        };
                        cmds = menus::results(&mut ui, &o);
                    }
                    Phase::Interrupted => cmds = menus::interrupted(&mut ui, view),
                    Phase::Closed(why) => cmds = menus::closed(&mut ui, why, self.room_max),
                }
            } else {
                cmds = match self.screen {
                    Screen::Title if self.opts.tryout => {
                        tryout::first_screen(&mut ui, self.save.tryout_best(), version)
                    }
                    Screen::Title => {
                        menus::title_screen(&mut ui, &self.save, chosen_place, version)
                    }
                    Screen::Where => {
                        where_to::where_to(&mut ui, &self.save, &self.stills, chosen_place)
                    }
                    Screen::Licences => credits::licences(&mut ui, &mut self.licences),
                    Screen::Nearby => menus::nearby(&mut ui, self.carrier, self.note.as_deref()),
                    Screen::Join => menus::join(
                        &mut ui,
                        self.carrier,
                        &self.rooms,
                        self.other_version,
                        self.searching,
                        self.note.as_deref(),
                    ),
                    Screen::Practice => {
                        menus::practice(&mut ui, &mut self.save, chosen_place, self.opts.scenario)
                    }
                    Screen::Credits => credits::credits(&mut ui, &mut self.credits),
                    Screen::Settings => menus::settings(
                        &mut ui,
                        &mut self.save,
                        &mut self.settings_scroll,
                        version,
                        vibrator,
                        self.opts.tryout,
                    ),
                };
            }
            clicked |= ui.clicked;
            if (self.save.settings.show_fps || self.opts.fps) && !self.fps_line.is_empty() {
                let at = pos2(self.safe.left() + 8.0, self.safe.bottom() - 6.0);
                ui::text(
                    &ui.p,
                    at,
                    egui::Align2::LEFT_BOTTOM,
                    &self.fps_line,
                    ui::bold(12.0),
                    ui::Palette::CREAM,
                );
            }
        }
        let out = ctx.end_pass();
        self.ui_input.end_frame();
        self.store_when_let_go();
        if wants_pause {
            self.pause();
        }
        if clicked {
            self.sound(Sfx::UiTap);
            self.vibrate(Pulse::Tap);
        }
        for c in cmds {
            self.perform(c);
        }
        (out, self.ppp)
    }

    pub fn graphics(&self) -> Graphics {
        self.save.settings.graphics
    }

    /// Where the game is now: the run's place, or the one behind the menus.
    pub fn place(&self) -> Place {
        self.run
            .as_ref()
            .map_or(&self.idle, |r| r.view())
            .config
            .place
    }

    /// The place that is drawn. It lags behind [`Game::place`] while that is being loaded.
    pub fn stage_place(&self) -> Place {
        self.stage_place
    }

    /// A place that has been loaded.
    pub fn take_stage(&mut self, place: Place, stage: Stage) {
        (self.stage_place, self.stage) = (place, stage);
    }

    /// Whether the place has to be there this instant: a run is on, and nobody else is in it who would take this phone for lost. With others
    /// the run goes on behind [`menus::getting_ready`] for the moment it still takes.
    pub fn is_under_way(&self) -> bool {
        self.practice && self.phase().is_some_and(on)
    }

    pub fn scene(&self) -> &Scene {
        self.stage.scene()
    }

    pub fn safe(&self) -> Rect {
        self.safe
    }

    /// The colours of what is drawn flat on the floor, for the tests.
    #[cfg(test)]
    pub fn scene_decals(&self) -> Vec<[f32; 4]> {
        self.stage.scene().decals.iter().map(|d| d.color).collect()
    }

    pub fn caption_pills(&self) -> Vec<Rect> {
        self.captions.drawn.borrow().clone()
    }

    pub fn tip_plate(&self) -> Option<Rect> {
        self.tips.drawn.get()
    }

    /// The buttons of the last frame, for the layout tests.
    pub fn hits(&self) -> &[Rect] {
        &self.ui_input.hits
    }
}

/// Whether samurai are out there, moving or stopped for a moment.
fn on(phase: Phase) -> bool {
    use Phase::*;
    matches!(
        phase,
        Playing | Paused { .. } | Waiting { .. } | Resuming(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PLACE;
    use crate::text;
    use crate::ui::hud::{marker_radius, project};
    use crate::ui::Palette;
    use sev_sim::End;
    use std::cell::RefCell;
    use std::rc::Rc;

    const SIZE: (u32, u32) = (2400, 1080);

    fn game(data_dir: Option<PathBuf>) -> Game {
        let opts = Options {
            seed: Some(5),
            ..Options::default()
        };
        Game::new(
            opts,
            data_dir,
            &Library::default(),
            Box::new(crate::platform::Desktop),
            Audio::silent(),
        )
    }

    fn run(g: &mut Game, frames: u32) {
        for _ in 0..frames {
            g.frame(&FrameIn {
                dt: 1.0 / 60.0,
                size_px: SIZE,
                native_ppp: 2.625,
                mm_per_px: 0.06,
                insets: Insets::default(),
            });
        }
    }

    /// Tap at a fraction of the screen.
    fn tap(g: &mut Game, x: f32, y: f32) {
        let at = (x * SIZE.0 as f32, y * SIZE.1 as f32);
        g.touch(7, TouchPhase::Down, at, 0.0);
        run(g, 1);
        g.touch(7, TouchPhase::Up, at, 0.0);
        run(g, 2);
    }

    #[test]
    fn menus_answer_taps_and_back() {
        let mut g = game(None);
        run(&mut g, 30);
        tap(&mut g, 0.5, 0.86);
        assert_eq!(g.screen, Screen::Nearby);
        g.back();
        assert_eq!(g.screen, Screen::Title);
        assert!(!g.quit);
        g.back();
        assert!(g.quit);
    }

    #[test]
    fn a_practice_run_counts_down_pauses_and_leaves() {
        let mut g = game(None);
        g.perform(Cmd::StartPractice);
        run(&mut g, 240);
        assert_eq!(g.phase(), Some(Phase::Playing));
        // Steer with the left thumb and draw a cut with the right.
        g.touch(1, TouchPhase::Down, (300.0, 800.0), 0.0);
        g.touch(1, TouchPhase::Move, (300.0, 600.0), 0.01);
        g.touch(2, TouchPhase::Down, (1700.0, 700.0), 0.0);
        g.touch(2, TouchPhase::Up, (2000.0, 700.0), 0.08);
        let before = g.run.as_ref().unwrap().view().world.players[0].pos;
        run(&mut g, 60);
        let player = g.run.as_ref().unwrap().view().world.players[0].clone();
        assert!(
            player.pos.y < before.y - 1.0,
            "up on the stick is north: {before} to {}",
            player.pos
        );
        assert!(player.last_action_num > 0, "the swipe reached the run");
        g.back();
        run(&mut g, 2);
        assert!(matches!(g.phase(), Some(Phase::Paused { .. })));
        g.back();
        run(&mut g, 300);
        assert_eq!(g.phase(), Some(Phase::Playing));
        g.background();
        run(&mut g, 2);
        assert!(
            matches!(g.phase(), Some(Phase::Paused { .. })),
            "backgrounding pauses"
        );
        g.perform(Cmd::Leave);
        assert_eq!(g.screen, Screen::Title);
        assert!(g.run.is_none());
    }

    /// A co-op session that does as it is told and no more.
    #[derive(Default)]
    struct Seen {
        ticks: u32,
        pauses: u32,
        left: bool,
        phase: Option<Phase>,
        told: Option<(Score, Option<End>)>,
        again: u32,
        config: Option<RunConfig>,
    }

    struct Fake {
        view: View,
        seen: Rc<RefCell<Seen>>,
    }

    impl Run for Fake {
        fn update(&mut self, _: f32, _: PlayerInput) {
            let mut seen = self.seen.borrow_mut();
            seen.ticks += 1;
            if let Some(phase) = seen.phase {
                self.view.phase = phase;
            }
            if let Some(told) = seen.told {
                (self.view.world.score, self.view.world.over) = told;
            }
        }
        fn view(&self) -> &View {
            &self.view
        }
        fn drain_events(&mut self) -> Vec<Event> {
            Vec::new()
        }
        fn set_ready(&mut self, _: bool) {}
        fn start_now(&mut self) {}
        fn pause(&mut self) {
            self.seen.borrow_mut().pauses += 1;
        }
        fn resume(&mut self) {}
        fn play_again(&mut self) {
            self.seen.borrow_mut().again += 1;
        }
        fn set_config(&mut self, config: RunConfig) {
            self.seen.borrow_mut().config = Some(config);
            self.view.config = config;
        }
        fn leave(&mut self) {
            self.seen.borrow_mut().left = true;
        }
    }

    fn co_op(phase: Phase) -> (Game, Rc<RefCell<Seen>>) {
        let mut g = game(None);
        let seen = Rc::new(RefCell::new(Seen::default()));
        let mut view = idle_view(&g.save, Place::Fair);
        view.phase = phase;
        g.run = Some(Box::new(Fake {
            view,
            seen: seen.clone(),
        }));
        (g, seen)
    }

    /// A game somebody else runs, seen by one who joined it.
    struct Joined {
        g: Game,
        seen: Rc<RefCell<Seen>>,
    }

    const NIGHT: u32 = 18_000;
    const FELL: End = End::Fell(sev_sim::FinalBlow {
        player: 1,
        kind: sev_sim::ZombieKind::Shuffler,
        shape: sev_sim::Shape::Whole,
        attack: sev_sim::AttackKind::Swat,
    });

    impl Joined {
        fn new(scenario: Scenario) -> Joined {
            let (mut g, seen) = co_op(Phase::Lobby);
            let mut view = idle_view(&g.save, Place::Fair);
            (view.phase, view.me) = (Phase::Lobby, 1);
            view.config = RunConfig {
                scenario,
                players: 2,
                ..RunConfig::default()
            };
            let own = view.world.players[0].clone();
            view.world.players.push(own);
            g.run = Some(Box::new(Fake {
                view,
                seen: seen.clone(),
            }));
            Joined { g, seen }
        }
        /// `frames` pictures, each `dt` seconds after the last.
        fn pass(&mut self, phase: Phase, frames: u32, dt: f32) {
            self.seen.borrow_mut().phase = Some(phase);
            for _ in 0..frames {
                self.g.frame(&FrameIn {
                    dt,
                    size_px: SIZE,
                    native_ppp: 2.625,
                    mm_per_px: 0.06,
                    insets: Insets::default(),
                });
            }
        }
        /// The same without a picture being drawn, for those who need many.
        fn hears(&mut self, phase: Phase, dt: f32) {
            self.seen.borrow_mut().phase = Some(phase);
            let run = self.g.run.as_mut().unwrap();
            run.update(dt, PlayerInput::default());
            self.g.follow_shared(dt);
            self.g.mood_and_records();
        }
        fn starts(&mut self) {
            self.pass(Phase::Lobby, 2, 0.1);
            self.pass(Phase::Countdown(1.0), 3, 1.0);
        }
        fn says(&mut self, ticks: u32, passages: u32, over: Option<End>) {
            self.seen.borrow_mut().told = Some((Score { ticks, passages }, over));
        }
        fn ends(&mut self, ticks: u32, passages: u32, over: End) {
            self.says(ticks, passages, Some(over));
            self.pass(Phase::Results, 3, 0.1);
        }
        /// A whole night, and results that nobody has said the end of.
        fn untold(ticks: u32) -> Joined {
            let mut j = Joined::new(Scenario::Night);
            j.starts();
            j.pass(Phase::Playing, 300, 1.0);
            j.says(ticks, 7, None);
            j.seen.borrow_mut().phase = Some(Phase::Results);
            j
        }
        /// What is written in each of the next pictures, a sixtieth of a second apart.
        fn reads(&mut self, frames: u32) -> Vec<String> {
            (0..frames)
                .map(|_| {
                    let (out, _) = self.g.frame(&FrameIn {
                        dt: 1.0 / 60.0,
                        size_px: SIZE,
                        native_ppp: 2.625,
                        mm_per_px: 0.06,
                        insets: Insets::default(),
                    });
                    let mut all = Vec::new();
                    out.shapes.iter().for_each(|s| words(&s.shape, &mut all));
                    all.into_iter().map(|w| w.0 + "\n").collect()
                })
                .collect()
        }
        /// Lanterns, the best night, and the longest Endless with its score.
        fn kept(&self) -> (u8, u32, u32, u32) {
            let best = self.g.save.best(Place::Fair);
            (
                self.g.save.lanterns_at(PLACE),
                best.night,
                best.time,
                best.score,
            )
        }
    }

    /// Everything written in a shape, and where.
    fn words(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().to_string(), shape.visual_bounding_rect()))
            }
            egui::Shape::Vec(all) => all.iter().for_each(|s| words(s, out)),
            _ => {}
        }
    }

    /// What is only said of a night that was lost.
    const LOST: [&str; 3] = ["from dawn", "So close to morning", text::NO_BLOW];
    const LASTED: &str = "You lasted the night";
    const LEAVE: (f32, f32) = (0.696, 0.845);
    const AGAIN: (f32, f32) = (0.402, 0.82);

    /// The end is heard of 1.2 or 3.3 seconds after the results have begun: until then nothing is said of how it went, and after that it has all its time.
    #[test]
    fn a_night_that_was_lasted_is_never_shown_as_lost() {
        for late in [72, 198] {
            let mut j = Joined::untold(NIGHT);
            for (n, said) in j.reads(late).iter().enumerate() {
                let who = format!("{late} late, picture {n}: {said}");
                assert!(!LOST.iter().any(|s| said.contains(s)), "{who}");
                assert!(
                    !said.contains(LASTED) && !said.contains("Play again"),
                    "{who}"
                );
                let waits = said.contains(night::IT_IS_OVER) && said.contains("Leave");
                assert!(n < 57 || waits, "{who}");
                assert!(n > 51 || !waits, "{who}");
            }
            assert_eq!((j.g.lanterns_sounded, j.kept().0), (0, 0));
            j.says(NIGHT, 7, Some(End::Bell));
            for (n, said) in j.reads(260).iter().enumerate() {
                let who = format!("{late} late, {n} after the bell: {said}");
                assert!(!LOST.iter().any(|s| said.contains(s)), "{who}");
                assert!(!said.contains(night::NOT_ALL_HEARD), "{who}");
                let up = said.contains(LASTED) && said.contains("Play again");
                assert!(n < 195 || up, "{who}");
                assert!(n > 189 || !said.contains(LASTED), "{who}");
            }
            assert_eq!((j.g.lanterns_sounded, j.kept().0), (3, 0b111));
        }
    }

    /// One tick short of a whole night is a loss, whether or not anybody says so, and that does not wait. Nor does word of it put it off.
    #[test]
    fn a_night_that_was_lost_is_shown_as_soon_as_ever() {
        for (ticks, told) in [
            (NIGHT - 1, false),
            (NIGHT - 1, true),
            (NIGHT - 600, false),
            (NIGHT - 600, true),
        ] {
            let mut j = Joined::untold(ticks);
            let mut seen = j.reads(20);
            if told {
                j.says(ticks, 7, Some(FELL));
            }
            seen.extend(j.reads(50));
            for (n, said) in seen.iter().enumerate() {
                let who = format!("{ticks}, told: {told}, picture {n}: {said}");
                assert!(
                    !said.contains(night::IT_IS_OVER) && !said.contains(LASTED),
                    "{who}"
                );
                assert!(n < 57 || said.contains("from dawn"), "{who}");
                assert!(n > 51 || !said.contains("from dawn"), "{who}");
            }
            assert_eq!(j.kept().0, 0);
        }
        // Told to be lost, it is, however long it was.
        let mut j = Joined::untold(NIGHT);
        j.reads(20);
        j.says(NIGHT, 7, Some(FELL));
        let seen = j.reads(60);
        assert!(seen[59].contains("from dawn") && !seen[59].contains(LASTED));
    }

    /// Whoever never hears of it is not kept waiting for ever, and is told no more than is known.
    #[test]
    fn an_end_that_is_never_heard_of_has_results_all_the_same() {
        for (ticks, lasted) in [(NIGHT, true), (NIGHT + 1, false)] {
            let mut j = Joined::untold(ticks);
            for (n, said) in j.reads(330).iter().enumerate() {
                let who = format!("{ticks}, picture {n}: {said}");
                assert!(!LOST.iter().any(|s| said.contains(s)), "{who}");
                let up = said.contains(night::NOT_ALL_HEARD) && said.contains("Play again");
                assert!(n < 303 || up && said.contains(" points"), "{who}");
                assert!(n > 297 || !up, "{who}");
                assert!(n < 303 || said.contains(LASTED) == lasted, "{who}");
            }
            assert_eq!((j.g.lanterns_sounded, j.kept().0), (0, 0), "{ticks}");
            tap(&mut j.g, AGAIN.0, AGAIN.1);
            assert_eq!(j.seen.borrow().again, 1, "{ticks}");
        }
    }

    /// Word that comes when the results are up lights the lanterns, once, and takes nothing away for it.
    #[test]
    fn late_word_lights_the_lanterns_on_results_that_are_up() {
        let mut j = Joined::untold(NIGHT);
        assert!(j.reads(360)[359].contains(night::NOT_ALL_HEARD));
        j.says(NIGHT, 7, Some(End::Bell));
        let mut sounded = 0;
        for n in 0..240 {
            let said = j.reads(1).remove(0);
            let all = ["Play again", "Leave", LASTED];
            assert!(all.iter().all(|s| said.contains(s)), "picture {n}: {said}");
            assert!(!said.contains(night::NOT_ALL_HEARD), "picture {n}: {said}");
            assert!(j.g.lanterns_sounded >= sounded, "picture {n}: again");
            sounded = j.g.lanterns_sounded;
        }
        assert_eq!((sounded, j.kept().0), (3, 0b111));
        tap(&mut j.g, AGAIN.0, AGAIN.1);
        assert_eq!(j.seen.borrow().again, 1);
    }

    /// While the end is waited for there is a way out, by the button and by the phone's own; by that as well while the sun comes up after a late bell.
    #[test]
    fn nobody_has_to_wait_for_the_end() {
        for wait in [70, 200] {
            let mut j = Joined::untold(NIGHT);
            j.reads(wait);
            tap(&mut j.g, LEAVE.0, LEAVE.1);
            assert!(j.seen.borrow().left && j.g.run.is_none(), "after {wait}");
        }
        for wait in [5, 200] {
            let mut j = Joined::untold(NIGHT);
            j.reads(wait);
            j.g.back();
            assert!(j.seen.borrow().left && j.g.run.is_none(), "after {wait}");
        }
        let mut j = Joined::untold(NIGHT);
        j.reads(70);
        j.says(NIGHT, 7, Some(End::Bell));
        assert!(!j.reads(60)[59].contains("Leave"));
        j.g.back();
        assert!(j.seen.borrow().left && j.g.run.is_none(), "after the bell");
    }

    /// The app is put aside while the end is waited for, and it is heard of there: whoever comes back sees all of it.
    #[test]
    fn an_end_heard_of_in_the_background_is_shown_afterwards() {
        let mut j = Joined::untold(NIGHT);
        j.reads(30);
        j.g.background();
        assert!((0..4).all(|_| j.g.background_tick(1.0)));
        j.says(NIGHT, 7, Some(End::Bell));
        assert!((0..4).all(|_| j.g.background_tick(1.0)));
        j.g.foreground();
        for (n, said) in j.reads(260).iter().enumerate() {
            let who = format!("{n} after coming back: {said}");
            assert!(!LOST.iter().any(|s| said.contains(s)), "{who}");
            assert!(n < 195 || said.contains(LASTED), "{who}");
            assert!(n > 189 || !said.contains(LASTED), "{who}");
        }
        assert_eq!((j.g.lanterns_sounded, j.kept().0), (3, 0b111));
    }

    /// The arrow to the first zombie, if all of it can be seen: shaft and head one after the other, both amber and of some size, inside `safe`, and nothing
    /// painted over them later but its own distance, a number of metres in its place below, once dark and once light. That alone is no arrow: a partner out
    /// of view has it as well. `r` is how big the arrow is.
    fn arrow_seen(shapes: &[egui::epaint::ClippedShape], safe: Rect, r: f32) -> Result<(), String> {
        let amber = |s: &egui::epaint::ClippedShape, corners: usize| match &s.shape {
            egui::Shape::Path(p) if p.fill == Palette::AMBER && p.points.len() == corners => {
                let next = p.points.iter().cycle().skip(1);
                let twice: f32 = p
                    .points
                    .iter()
                    .zip(next)
                    .map(|(a, b)| a.x * b.y - b.x * a.y)
                    .sum();
                let all = Rect::from_points(&p.points);
                (twice.abs() > 100.0 && s.clip_rect.contains_rect(all)).then_some(all)
            }
            _ => None,
        };
        let pairs = shapes.windows(2).enumerate();
        let arrows: Vec<(usize, Rect)> = pairs
            .filter_map(|(i, s)| Some((i + 2, amber(&s[0], 4)?.union(amber(&s[1], 3)?))))
            .collect();
        let [(after, arrow)] = arrows[..] else {
            return Err(format!("{} arrows", arrows.len()));
        };
        if !safe.contains_rect(arrow) {
            return Err(format!("{arrow:?} is not inside {safe:?}"));
        }
        let egui::Shape::Path(head) = &shapes[after - 1].shape else {
            unreachable!("found above")
        };
        // The arrow turns about the middle of its head's back edge, and its distance stands so far below that.
        let place = head.points[1].lerp(head.points[2], 0.5) + vec2(0.0, r + 13.0);
        let own = |s: &&egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Text(t) => {
                let off = t.pos + t.galley.size() * 0.5 - place;
                let number = t.galley.text().strip_suffix(" m");
                number.is_some_and(|n| n.parse::<u32>().is_ok())
                    && off.x.abs() < 1.0
                    && (-1.0..2.5).contains(&off.y)
            }
            _ => false,
        };
        let own = shapes[after..].iter().take(2).take_while(own).count();
        for s in &shapes[after + own..] {
            let over = s.shape.visual_bounding_rect().intersect(s.clip_rect);
            if over.is_positive() && over.intersect(arrow).is_positive() {
                return Err(format!("{over:?} covers the arrow at {arrow:?}"));
            }
        }
        Ok(())
    }

    /// Whoever plays, whatever the screen, and with a notch: as long as the first of them is off the screen, all of the arrow to it can be seen.
    #[test]
    fn nothing_covers_the_arrow_to_the_first_zombie() {
        let mut shown = 0;
        for place in [Place::Fair, Place::Bath, Place::Train, Place::Snow] {
            for (players, seed) in (1..=4u8).flat_map(|n| (0..3u64).map(move |s| (n, s))) {
                let config = RunConfig {
                    seed,
                    players,
                    place,
                    scenario: Scenario::Night,
                    ..RunConfig::default()
                };
                for (size_px, notch) in [
                    ((2400, 1080), 0.0),
                    ((2400, 1080), 40.0),
                    ((1680, 945), 0.0),
                    ((2688, 2016), 0.0),
                ] {
                    for me in 0..players {
                        let mut g = game(None);
                        g.take_stage(place, Stage::new(&Library::default()));
                        let mut sim = Sim::new(config);
                        let mut view = idle_view(&g.save, place);
                        (view.config, view.me, view.phase) = (config, me, Phase::Playing);
                        view.seats = vec![view.seats[0].clone(); players as usize];
                        // The moment they can move, and a second later.
                        for ticks in [1, 60] {
                            while sim.world().tick < ticks {
                                sim.step(&[]);
                            }
                            view.world = sim.world().clone();
                            g.run = Some(Box::new(Fake {
                                view: view.clone(),
                                seen: Rc::default(),
                            }));
                            let (out, _) = g.frame(&FrameIn {
                                dt: 1.0 / 60.0,
                                size_px,
                                native_ppp: 2.625,
                                mm_per_px: 0.06,
                                insets: Insets {
                                    left: notch,
                                    ..Insets::default()
                                },
                            });
                            let who = format!(
                                "{place:?}, {players} players, seat {me}, seed {seed}, {size_px:?}, notch {notch}, tick {ticks}"
                            );
                            let size =
                                vec2(size_px.0 as f32, size_px.1 as f32) / out.pixels_per_point;
                            let screen = Rect::from_min_size(Pos2::ZERO, size);
                            let camera = g.stage.scene().camera;
                            let pieces = &view.world.pieces;
                            assert!(!pieces.is_empty(), "{who}: nobody has come");
                            let off = pieces.iter().all(|p| {
                                let at = glam::Vec3::new(p.pos.x, 1.0, p.pos.y);
                                let (at, front) = project(&camera, screen, at);
                                !front || !screen.shrink(12.0).contains(at)
                            });
                            let r = marker_radius(g.pt_per_mm, false);
                            let seen = arrow_seen(&out.shapes, g.safe(), r);
                            if !off {
                                assert_eq!(
                                    seen,
                                    Err("0 arrows".to_string()),
                                    "{who}: it is on the screen"
                                );
                                continue;
                            }
                            assert_eq!(seen, Ok(()), "{who}");
                            shown += 1;
                            if shown > 1 {
                                continue;
                            }
                            // The same picture with the distance alone, without the head, without the shaft, and with something over it.
                            let without = |corners: &[usize]| {
                                let mut left = out.shapes.clone();
                                left.retain(|s| {
                                    !matches!(&s.shape, egui::Shape::Path(p)
                                        if p.fill == Palette::AMBER && corners.contains(&p.points.len()))
                                });
                                arrow_seen(&left, g.safe(), r)
                            };
                            for gone in [&[3, 4][..], &[3], &[4]] {
                                assert_eq!(without(gone), Err("0 arrows".to_string()), "{gone:?}");
                            }
                            let mut covered = out.shapes.clone();
                            covered.push(egui::epaint::ClippedShape {
                                clip_rect: screen,
                                shape: egui::Shape::rect_filled(screen, 0.0, Palette::INK),
                            });
                            assert!(arrow_seen(&covered, g.safe(), r).is_err());
                            assert!(arrow_seen(&out.shapes, Rect::NOTHING, r).is_err());
                            // Some other distance on the arrow itself, painted before its own, between the two of that, and after them.
                            let head = out.shapes.iter().position(|s| {
                                matches!(&s.shape, egui::Shape::Path(p)
                                    if p.fill == Palette::AMBER && p.points.len() == 3)
                            });
                            let after = head.expect("just seen") + 1;
                            let mut other = out.shapes[after].clone();
                            assert!(
                                matches!(&other.shape, egui::Shape::Text(t) if t.galley.text().ends_with(" m"))
                            );
                            other.shape.translate(vec2(0.0, -r - 13.0));
                            for at in after..=after + 2 {
                                let mut covered = out.shapes.clone();
                                covered.insert(at, other.clone());
                                let seen = arrow_seen(&covered, g.safe(), r);
                                assert!(seen.is_err_and(|e| e.contains("covers")), "{at}");
                            }
                        }
                    }
                }
            }
        }
        println!("the arrow was there {shown} times");
        assert!(shown > 50, "{shown}");
    }

    /// Whatever happens to somebody honest, they keep all they have won.
    #[test]
    fn whoever_joined_keeps_what_they_have_won() {
        let whole = (0b111, 3280, 0, 0);
        let away = |left| Phase::Waiting { seat: 0, left };
        type Night = fn(&mut Joined);
        let nights: [(&str, Night); 5] = [
            ("nothing happens", |j| j.pass(Phase::Playing, 300, 1.0)),
            ("a pause", |j| {
                j.pass(Phase::Playing, 100, 1.0);
                j.pass(Phase::Paused { by: 0 }, 500, 1.0);
                j.pass(Phase::Resuming(1.0), 3, 1.0);
                j.pass(Phase::Playing, 200, 1.0);
            }),
            ("a slow phone", |j| j.pass(Phase::Playing, 600, 0.5)),
            ("the first ten seconds and some more are missed", |j| {
                j.pass(Phase::Connecting, 10, 1.0);
                j.pass(Phase::Playing, 288, 1.0);
            }),
            ("a clock that is a little slow", |j| {
                j.pass(Phase::Playing, 299, 0.99)
            }),
        ];
        for (what, night) in nights {
            let mut j = Joined::new(Scenario::Night);
            j.starts();
            night(&mut j);
            // The results may be there a moment before it is told how it ended.
            j.says(NIGHT, 7, None);
            j.pass(Phase::Results, 3, 0.1);
            j.ends(NIGHT, 7, End::Bell);
            assert_eq!(j.kept(), whole, "{what}");
        }
        // Out of touch three times, and at the end as well.
        let mut j = Joined::new(Scenario::Night);
        j.starts();
        for _ in 0..3 {
            j.pass(Phase::Playing, 90, 1.0);
            j.pass(away(5.0), 9, 1.0);
        }
        j.ends(NIGHT, 7, End::Bell);
        assert_eq!(j.kept(), whole, "out of touch");
        // In the background, where nothing is drawn.
        let mut j = Joined::new(Scenario::Night);
        j.starts();
        j.pass(Phase::Playing, 250, 1.0);
        j.g.background();
        (0..50).for_each(|_| assert!(j.g.background_tick(1.0)));
        j.g.foreground();
        j.ends(NIGHT, 7, End::Bell);
        assert_eq!(j.kept(), whole, "in the background");
        // Stopped by the phone twice for eleven seconds, while two others play on: nothing at all happens here then.
        let mut j = Joined::new(Scenario::Night);
        j.starts();
        j.pass(Phase::Playing, 2 * 139, 1.0);
        j.ends(NIGHT, 7, End::Bell);
        assert_eq!(j.kept(), whole, "stopped by the phone");
        // Endless, and one game after another.
        let mut j = Joined::new(Scenario::Run);
        for (seconds, passages) in [(400, 19), (700, 30), (100, 2)] {
            j.starts();
            j.pass(Phase::Playing, seconds, 1.0);
            j.ends(seconds * 60, passages, FELL);
        }
        assert_eq!(j.kept(), (0, 0, 700, 7000 + 30 * 40));
    }

    /// A moment in the game, and whatever the host says of it is kept: a night as good as one can be, and in Endless there is no such limit. But there is no bell before the night has been as long as a night is, and the Try-out is nobody else's business.
    #[test]
    fn the_host_is_believed_but_no_night_is_better_than_one_can_be() {
        // More than two years of Endless, with a crossing every twenty seconds.
        let seconds = u32::MAX / 60;
        for (scenario, kept) in [
            (Scenario::Night, (0b111, 3480, 0, 0)),
            (
                Scenario::Run,
                (0, 0, seconds, seconds * 10 + seconds / 20 * 40),
            ),
        ] {
            let mut j = Joined::new(scenario);
            j.starts();
            j.pass(Phase::Playing, 1, 0.1);
            j.ends(u32::MAX, u32::MAX, End::Bell);
            assert_eq!(j.kept(), kept, "{scenario:?}");
        }
        let mut j = Joined::new(Scenario::Night);
        j.starts();
        j.pass(Phase::Playing, 20, 1.0);
        j.ends(20 * 60, 0, End::Bell);
        assert_eq!(j.kept(), (0, 200, 0, 0));
        let mut j = Joined::new(Scenario::Tryout);
        j.starts();
        j.pass(Phase::Playing, 60, 1.0);
        j.ends(3600, 2, FELL);
        assert_eq!(j.g.save, game(None).save);
    }

    /// Results are only taken from a game this phone was in, once, and as they were first told.
    #[test]
    fn results_count_once_and_only_after_a_game() {
        let fresh = game(None).save;
        // From the room or the countdown straight to the results.
        for scenario in [Scenario::Night, Scenario::Run] {
            let mut j = Joined::new(scenario);
            j.pass(Phase::Lobby, 100, 1.0);
            j.ends(NIGHT, 7, End::Bell);
            assert_eq!(j.g.save, fresh);
            j.starts();
            j.ends(NIGHT, 7, End::Bell);
            assert_eq!(j.g.save, fresh, "before it began");
            // A game that was broken off leaves nothing for the next one either.
            j.starts();
            j.pass(Phase::Playing, 300, 1.0);
            j.pass(Phase::Interrupted, 3, 1.0);
            j.starts();
            j.ends(NIGHT, 7, End::Bell);
            assert_eq!(j.g.save, fresh);
            // Nor does one that was left.
            j.starts();
            j.pass(Phase::Playing, 300, 1.0);
            j.g.leave();
            assert!(j.g.shared.is_none() && j.g.run.is_none());
            j.pass(Phase::Results, 3, 1.0);
            assert_eq!(j.g.save, fresh, "after leaving");
        }
        // Second thoughts, before and after it is told how it ended.
        for (scenario, once) in [
            (Scenario::Night, (0b011, 3000, 0, 0)),
            (Scenario::Run, (0, 0, 300, 3000)),
        ] {
            let mut j = Joined::new(scenario);
            j.starts();
            j.pass(Phase::Playing, 300, 1.0);
            j.says(NIGHT, 0, None);
            j.pass(Phase::Results, 2, 0.1);
            j.ends(NIGHT + 600, 9, End::Bell);
            assert_eq!(j.kept(), once);
            j.g.save = fresh.clone();
            j.ends(NIGHT + 900, 12, End::Bell);
            assert_eq!(j.g.save, fresh, "{scenario:?} is written down once");
        }
        // Another place or another way to play, named in the middle of it: from then on it is that game, and there is nothing for the one before.
        let mut j = Joined::new(Scenario::Night);
        j.starts();
        j.pass(Phase::Playing, 200, 1.0);
        let other = RunConfig {
            place: Place::Bath,
            scenario: Scenario::Run,
            ..RunConfig::default()
        };
        j.g.run.as_mut().unwrap().set_config(other);
        j.pass(Phase::Playing, 100, 1.0);
        j.ends(NIGHT, 7, End::Bell);
        assert_eq!(j.kept(), (0, 0, 0, 0));
        assert_eq!(j.g.save.best(Place::Bath).time, 300);
    }

    /// Whatever is on the way: any number of nights with somebody honest in them, and not one lantern is lost. The host pauses, its messages come late, the
    /// phone is out of touch, is stopped by the system, comes late to the beginning or gives up just before the bell and hears of it after all. Of those who
    /// give up every other one is let in once more before that.
    #[test]
    fn no_lantern_is_lost_whatever_is_on_the_way() {
        const STEP: f64 = 0.1;
        let (mut stops, mut gave_up, mut pauses, mut let_in) = (0, 0, 0, 0);
        // The last four once lost theirs: there a phone hears again and again only seconds later that it goes on.
        let known = [315, 18_613, 20_525, 29_226].map(|seed| (seed, 9.0));
        for (seed, latest) in (0..3000).map(|seed| (seed, 5.0)).chain(known) {
            let mut dice = sev_sim::rng::Rng::new(seed);
            // How rough it is: messages take up to this long, and pauses are this frequent. The last is far more
            // than is likely while the link still carries anything: without a word for a second and a half it counts as lost.
            let late: f32 = [0.1, 1.0, 1.4, latest][dice.below(4)];
            let often = [0.0, 0.01, 0.05][dice.below(3)];
            // Often only the word to go on is late, never the one to stop: what is lost then is not made up for.
            let uneven = dice.below(2) == 0;
            let mut j = Joined::new(Scenario::Night);
            j.hears(Phase::Lobby, 0.1);
            j.hears(Phase::Countdown(1.0), 0.1);
            // What the host is at, for how much longer, and what of it is still on the way: when it gets here, and what it says.
            let (mut now, mut played, mut host, mut left) = (0.0f64, 0.0f64, Phase::Playing, 0.0);
            let mut way = std::collections::VecDeque::new();
            // Out of touch from the start for up to ten seconds: the others begin without this phone.
            let mut cut = dice.range(0.0, 10.0) as f64 * dice.below(2) as f64;
            let (mut since, mut heard, mut stopped, mut out) =
                (0.0, Phase::Connecting, 0.0f64, false);
            way.push_back((dice.range(0.0, late.min(4.0)) as f64, Phase::Playing));
            // Never for longer than that before the bell: for whoever is, the night is over by the rules.
            let last = 300.0 - dice.range(0.5, 9.0) as f64;
            let at_the_end = dice.below(3) == 0;
            while !matches!(heard, Phase::Results) {
                now += STEP;
                let before = host;
                match host {
                    Phase::Playing => {
                        played += STEP;
                        if played >= 300.0 {
                            host = Phase::Results;
                        } else if dice.f32() < often && played < last - 10.0 {
                            (host, left) = (Phase::Paused { by: 0 }, dice.range(0.1, 40.0) as f64);
                            pauses += 1;
                        }
                    }
                    Phase::Paused { .. } | Phase::Resuming(_) => {
                        left -= STEP;
                        if left <= 0.0 {
                            let on = matches!(host, Phase::Paused { .. });
                            (host, left) = if on {
                                (Phase::Resuming(3.0), 3.0)
                            } else {
                                (Phase::Playing, 0.0)
                            };
                        }
                    }
                    _ => {}
                }
                if host != before {
                    let prompt = uneven && matches!(host, Phase::Paused { .. });
                    let after = if prompt { 0.0 } else { dice.range(0.0, late) };
                    way.push_back((now + after as f64, host));
                }
                let quiet = now >= since + cut;
                if quiet && stopped == 0.0 && heard != Phase::Connecting && !out {
                    if at_the_end && played >= last && before == Phase::Playing {
                        // Longer than anybody waits, and then the link is there again.
                        (since, cut, out) = (now, dice.range(12.0, 50.0) as f64, true);
                    } else if dice.f32() < 0.004 && played < last {
                        (since, cut) = (now, dice.range(0.5, 9.0) as f64);
                        if dice.below(2) == 0 {
                            // Nothing at all happens in the app for that long.
                            stopped = cut;
                            stops += 1;
                        }
                    }
                }
                let away = now < since + cut;
                if stopped > 0.0 {
                    if !away {
                        stopped = 0.0;
                    }
                    continue;
                }
                while !away && way.front().is_some_and(|w| w.0 <= now) {
                    heard = way.pop_front().unwrap().1;
                }
                let shown = match heard {
                    Phase::Connecting => heard,
                    Phase::Results if !away => heard,
                    // Having given up, it hears nothing more of the game but its results, or an answer that was long on its way.
                    _ if out && seed % 2 == 0 && (11.7..11.9).contains(&(now - since)) => {
                        let_in += 1;
                        Phase::Paused { by: 0 }
                    }
                    _ if out && now - since > 11.5 => Phase::Interrupted,
                    _ if away && now - since > 1.5 => Phase::Waiting { seat: 0, left: 1.0 },
                    _ => heard,
                };
                gave_up += (shown == Phase::Interrupted && now - since < 11.65) as u32;
                if shown == Phase::Results {
                    // It may take a moment longer to hear how it ended.
                    j.says(NIGHT, 7, None);
                    j.hears(shown, STEP as f32);
                    j.says(NIGHT, 7, Some(End::Bell));
                } else if !away && heard == Phase::Playing {
                    // What is on the screen is a moment old.
                    j.says(((played - 0.2).max(0.0) * 60.0) as u32, 0, None);
                }
                j.hears(shown, STEP as f32);
            }
            assert_eq!(j.kept(), (0b111, 3280, 0, 0), "seed {seed}, {played} s");
        }
        println!("{pauses} pauses, stopped {stops} times, {gave_up} gave up before the bell, {let_in} pictures of being let in");
        assert!(stops > 1000 && gave_up > 500 && pauses > 1000 && let_in > 500);
    }

    /// Eighteen pauses, and each time the word to go on comes a second late.
    #[test]
    fn a_word_that_comes_late_again_and_again_costs_no_lantern() {
        let mut j = Joined::new(Scenario::Night);
        j.starts();
        let mut played = 0;
        for _ in 0..18 {
            j.pass(Phase::Playing, 14, 1.0);
            j.pass(Phase::Paused { by: 0 }, 5, 1.0);
            j.pass(Phase::Resuming(1.0), 3, 1.0);
            // The host plays already.
            j.pass(Phase::Resuming(0.0), 1, 1.0);
            played += 15;
            j.says(played * 60, 0, None);
        }
        j.pass(Phase::Playing, 30, 1.0);
        j.ends(NIGHT, 7, End::Bell);
        assert_eq!(j.kept(), (0b111, 3280, 0, 0));
    }

    fn resting() -> [Phase; 6] {
        [
            Phase::Paused { by: 0 },
            Phase::Paused { by: 1 },
            Phase::Resuming(1.0),
            Phase::Resuming(0.0),
            Phase::Waiting { seat: 1, left: 5.0 },
            Phase::Waiting { seat: 2, left: 0.0 },
        ]
    }

    /// From the room to the results by way of all that is not play.
    #[test]
    fn nothing_but_play_begins_a_game() {
        let nothing = game(None).save;
        let away = Phase::Waiting { seat: 0, left: 5.0 };
        for scenario in [Scenario::Night, Scenario::Run] {
            for phase in resting().into_iter().chain([away, Phase::Interrupted]) {
                let mut j = Joined::new(scenario);
                j.starts();
                j.pass(phase, 300, 1.0);
                j.ends(NIGHT, 12, End::Bell);
                assert_eq!(j.g.save, nothing, "{scenario:?}, {phase:?}");
            }
        }
    }

    /// A phone that has waited as long as it may gives up by itself. The bell may ring for it all the same, and it may be let in again after all: that is
    /// still the game it was in, even if the room was on the screen for a moment. It is not after a countdown or too long in the room, or once anything else
    /// was said of the game, though it be taken back.
    #[test]
    fn a_game_that_was_given_up_and_goes_on_is_still_the_same() {
        let nothing = game(None).save;
        let kept = |scenario, phases: &[Phase]| {
            let mut j = Joined::new(scenario);
            j.starts();
            j.pass(Phase::Playing, 299, 1.0);
            j.pass(Phase::Interrupted, 3, 1.0);
            for &phase in phases {
                j.pass(phase, 3, 1.0);
            }
            j.ends(NIGHT, 7, End::Bell);
            j
        };
        let away = Phase::Waiting { seat: 0, left: 5.0 };
        for (scenario, all) in [
            (Scenario::Night, (0b111, 3280, 0, 0)),
            (Scenario::Run, (0, 0, 300, 3280)),
        ] {
            assert_eq!(kept(scenario, &[]).kept(), all);
            for phase in resting().into_iter().chain([Phase::Playing]) {
                assert_eq!(kept(scenario, &[phase]).kept(), all, "{phase:?}");
                let more = [phase, away, Phase::Interrupted, phase, away];
                assert_eq!(kept(scenario, &more).kept(), all, "{phase:?}");
            }
            for phase in resting().into_iter().chain([away, Phase::Interrupted]) {
                for between in [Phase::Lobby, Phase::Connecting] {
                    // Three seconds each time, and never more than fifteen at once.
                    for more in [
                        &[between, phase][..],
                        &[between, Phase::Connecting, Phase::Lobby, phase],
                        &[between, phase, Phase::Interrupted, between, phase],
                    ] {
                        assert_eq!(kept(scenario, more).kept(), all, "{more:?}");
                    }
                    let j = kept(scenario, &[between, Phase::Countdown(1.0), phase]);
                    assert_eq!(j.g.save, nothing, "{between:?}, {phase:?}");
                    let long = [&[between; 6][..], &[phase]].concat();
                    assert_eq!(kept(scenario, &long).g.save, nothing, "{long:?}");
                    // The room without having given up is the end of it.
                    let j = kept(scenario, &[phase, between, phase]);
                    let gave_up = phase == Phase::Interrupted;
                    assert_eq!(j.g.save != nothing, gave_up, "{between:?}, {phase:?}");
                }
                let j = kept(scenario, &[Phase::Countdown(1.0), phase]);
                assert_eq!(j.g.save, nothing, "{phase:?}");
            }
        }
    }

    /// Fifteen seconds in the room after giving up, by the clock and not by the picture, with the save read again. They are counted nowhere else: neither how
    /// long the phone was in the game nor how long a pause or an interruption lasts.
    #[test]
    fn a_game_that_was_given_up_is_kept_aside_for_fifteen_seconds() {
        for (k, (seconds, dt, kept)) in [
            (14.0, 0.016, true),
            (16.0, 0.016, false),
            (14.0, 0.5, true),
            (16.0, 0.5, false),
        ]
        .into_iter()
        .enumerate()
        {
            for between in [Phase::Lobby, Phase::Connecting] {
                let name = format!("severending-aside-{}-{k}", std::process::id());
                let dir = std::env::temp_dir().join(name);
                std::fs::create_dir_all(&dir).unwrap();
                let mut j = Joined::new(Scenario::Night);
                j.g.save = Save::load(&dir);
                j.g.data_dir = Some(dir.clone());
                j.starts();
                // One second in the game, and an hour of all that is not the room.
                j.pass(Phase::Playing, 1, 1.0);
                j.pass(Phase::Paused { by: 0 }, 1200, 1.0);
                j.pass(Phase::Waiting { seat: 0, left: 5.0 }, 1200, 1.0);
                j.pass(Phase::Interrupted, 1200, 1.0);
                j.pass(between, (seconds / dt) as u32, dt);
                j.pass(Phase::Paused { by: 0 }, 1200, 1.0);
                j.ends(NIGHT, 7, End::Bell);
                let save = Save::load(&dir);
                let found = (save.lanterns_at(PLACE), save.best(Place::Fair).night);
                std::fs::remove_dir_all(&dir).unwrap();
                println!("{seconds} s of {between:?} in pictures of {dt} s: {found:?} on the disk");
                let all = if kept { (0b111, 3280) } else { (0, 0) };
                assert_eq!(found, all, "{seconds} s, {dt}, {between:?}");
            }
        }
    }

    /// Whatever is changed of the game, before the room, in it or after it, it is another one. For a single picture is enough.
    #[test]
    fn a_game_that_is_said_to_be_another_is_another() {
        type Change = fn(&mut View);
        let changes: [(&str, Change, bool); 5] = [
            ("the seed", |v| v.config.seed ^= 1, false),
            ("the place", |v| v.config.place = Place::Bath, false),
            ("the kind", |v| v.config.scenario = Scenario::Run, false),
            ("the seat", |v| v.me = 2, false),
            ("how many there are", |v| v.config.players = 4, true),
        ];
        let paused = Phase::Paused { by: 0 };
        let way = [Phase::Interrupted, Phase::Lobby, Phase::Connecting, paused];
        for (what, change, same) in changes {
            for at in 0..way.len() {
                for back in [false, true] {
                    let mut j = Joined::new(Scenario::Night);
                    j.starts();
                    j.pass(Phase::Playing, 299, 1.0);
                    let before = j.seen.clone();
                    for (n, &phase) in way.iter().enumerate() {
                        j.pass(phase, 1, 0.016);
                        if n == at {
                            let seen = before.clone();
                            let old = j.g.run.as_ref().unwrap().view().clone();
                            let mut view = old.clone();
                            change(&mut view);
                            j.g.run = Some(Box::new(Fake {
                                view,
                                seen: seen.clone(),
                            }));
                            j.pass(phase, 1, 0.016);
                            if back {
                                j.g.run = Some(Box::new(Fake { view: old, seen }));
                            }
                        }
                    }
                    j.ends(NIGHT, 7, End::Bell);
                    let kept = j.g.save != game(None).save;
                    assert_eq!(kept, same, "{what}, {:?}, taken back {back}", way[at]);
                }
            }
        }
    }

    /// The host picks a place or a mode, the same as before or another: the session is told a new seed each time. One from the command line stays.
    #[test]
    fn every_choice_of_the_host_makes_the_next_game_another_one() {
        for fixed in [None, Some(5)] {
            let (mut g, seen) = co_op(Phase::Lobby);
            g.opts.seed = fixed;
            let mut seeds = vec![g.run.as_ref().unwrap().view().config.seed];
            for _ in 0..3 {
                for cmd in [Cmd::ChoosePlace(Place::Fair), Cmd::Mode(false)] {
                    g.choosing = matches!(cmd, Cmd::ChoosePlace(_));
                    g.perform(cmd.clone());
                    let told = seen.borrow_mut().config.take().expect("the room was told");
                    assert_eq!((told.place, told.scenario), (Place::Fair, Scenario::Night));
                    match fixed {
                        Some(seed) => assert_eq!(told.seed, seed),
                        None => assert!(!seeds.contains(&told.seed), "{cmd:?}"),
                    }
                    seeds.push(told.seed);
                }
            }
        }
    }

    /// The results of a game that was broken off are written down once, and not again when they are told again, or after the app has been closed and opened.
    #[test]
    fn what_was_won_is_written_down_once() {
        let mut j = Joined::new(Scenario::Night);
        j.starts();
        j.pass(Phase::Playing, 299, 1.0);
        j.pass(Phase::Interrupted, 3, 1.0);
        j.ends(NIGHT, 2, End::Bell);
        let kept = (0b011, 3080, 0, 0);
        assert_eq!(j.kept(), kept);
        // Better ones for the same game, straight away and by way of another interruption.
        j.ends(NIGHT, 12, End::Bell);
        j.pass(Phase::Interrupted, 3, 1.0);
        j.ends(NIGHT, 12, End::Bell);
        assert_eq!(j.kept(), kept);
        // The app is opened again, finds what was written down, and is told of that game once more.
        let mut again = Joined::new(Scenario::Night);
        again.g.save = j.g.save.clone();
        again.pass(Phase::Connecting, 3, 1.0);
        again.ends(NIGHT, 12, End::Bell);
        again.pass(Phase::Interrupted, 3, 1.0);
        again.ends(NIGHT, 12, End::Bell);
        assert_eq!(again.kept(), kept);
        assert_eq!(again.g.save, j.g.save);
    }

    /// Whoever has the results of one game on the screen is taken along into the next, and the app is behind something else until that is being played:
    /// what they reach there is written down like any other, and read again from the disk. With the countdown seen, or missed altogether, it is the same.
    #[test]
    fn the_next_best_is_written_down_even_if_its_countdown_was_not_seen() {
        for first in [Scenario::Night, Scenario::Run] {
            for (k, way) in ["seen", "hidden", "missed"].into_iter().enumerate() {
                let name = format!("severending-next-{}-{k}", std::process::id());
                let dir = std::env::temp_dir().join(name);
                std::fs::create_dir_all(&dir).unwrap();
                let mut j = Joined::new(first);
                j.g.save = Save::load(&dir);
                j.g.data_dir = Some(dir.clone());
                j.starts();
                j.pass(Phase::Playing, 100, 1.0);
                j.ends(6_000, 0, FELL);
                let a = Save::load(&dir).best(Place::Fair);
                let mut view = j.g.run.as_ref().unwrap().view().clone();
                (view.config.scenario, view.config.seed) = (Scenario::Run, 77);
                let seen = j.seen.clone();
                j.g.run = Some(Box::new(Fake { view, seen }));
                let hidden = |j: &mut Joined, phase| {
                    j.seen.borrow_mut().phase = Some(phase);
                    assert!(j.g.background_tick(0.1));
                };
                let counts = Phase::Countdown(0.5);
                match way {
                    "seen" => j.pass(counts, 5, 0.1),
                    "hidden" => (0..5).for_each(|_| hidden(&mut j, counts)),
                    _ => {}
                }
                if way != "seen" {
                    hidden(&mut j, Phase::Playing);
                    hidden(&mut j, Phase::Paused { by: 1 });
                    j.g.foreground();
                    j.pass(Phase::Paused { by: 1 }, 5, 0.1);
                    j.pass(Phase::Resuming(1.0), 5, 0.1);
                }
                j.pass(Phase::Playing, 200, 1.0);
                j.ends(12_000, 0, FELL);
                let b = Save::load(&dir).best(Place::Fair);
                std::fs::remove_dir_all(&dir).unwrap();
                println!("{first:?}, then Endless with its countdown {way}: {a:?}, then {b:?}");
                assert_eq!((b.time, b.score), (200, 2000), "{first:?}, {way}");
                assert_eq!(b.night, a.night, "{first:?}, {way}");
            }
        }
    }

    /// Endless is written down once: not again if the same game is said to go on after its results, by way of a pause or not, and then to have ended better.
    #[test]
    fn endless_is_written_down_once_even_if_it_is_said_to_go_on() {
        let paused = Phase::Paused { by: 0 };
        for way in [&[][..], &[paused], &[paused, Phase::Resuming(1.0)]] {
            let mut j = Joined::new(Scenario::Run);
            j.starts();
            j.pass(Phase::Playing, 100, 1.0);
            j.ends(6_000, 3, FELL);
            let kept = (0, 0, 100, 1120);
            assert_eq!(j.kept(), kept);
            for told in [6_000, 9_000] {
                way.iter().for_each(|&phase| j.pass(phase, 3, 0.1));
                j.pass(Phase::Playing, 50, 1.0);
                j.ends(told, 3, FELL);
                assert_eq!(j.kept(), kept, "{way:?}, {told}");
            }
        }
    }

    /// No night has more than twelve crossings or is longer than a night, however long it is said to have been.
    #[test]
    fn no_night_is_better_than_a_night_can_be() {
        for (seconds, told) in [(300, NIGHT), (900, 54_000), (900, u32::MAX)] {
            for passages in [12, 13, 16, u32::MAX] {
                let mut j = Joined::new(Scenario::Night);
                j.starts();
                j.pass(Phase::Playing, seconds, 1.0);
                j.ends(told, passages, End::Bell);
                assert_eq!(
                    j.kept(),
                    (0b111, 3000 + 12 * 40, 0, 0),
                    "{told}, {passages}"
                );
            }
        }
    }

    /// A host may say what it likes in whatever order: where no game has begun nothing is kept, and no night is better than one can be.
    #[test]
    fn no_order_of_messages_makes_a_record_without_a_game() {
        let nothing = game(None).save;
        let (mut with, mut without) = (0, 0);
        for seed in 0..2000 {
            let mut dice = sev_sim::rng::Rng::new(seed);
            let scenario = [Scenario::Night, Scenario::Run][dice.below(2)];
            let mut j = Joined::new(scenario);
            // Whether this phone is in a game, whether it has had the results of one, and for how long it has been in the room since it gave up.
            let (mut game, mut counts, mut aside) = (false, false, None);
            for _ in 0..12 {
                if dice.below(6) == 0 {
                    // The host has chosen for the next one.
                    let run = j.g.run.as_mut().unwrap();
                    let config = RunConfig {
                        seed: dice.below(1 << 30) as u64 + 100,
                        ..run.view().config
                    };
                    run.set_config(config);
                    game = false;
                }
                let phase = match dice.below(11) {
                    0 | 1 => Phase::Lobby,
                    2 | 3 => Phase::Countdown(1.0),
                    4 => Phase::Interrupted,
                    5 | 6 => Phase::Results,
                    7 => Phase::Playing,
                    8 => Phase::Waiting { seat: 0, left: 5.0 },
                    _ => resting()[dice.below(6)],
                };
                let say =
                    |d: &mut sev_sim::rng::Rng| [0, 700, NIGHT, 100_000, u32::MAX][d.below(5)];
                j.says(
                    say(&mut dice),
                    say(&mut dice),
                    [None, Some(End::Bell)][dice.below(2)],
                );
                (0..3).for_each(|_| j.hears(phase, 1.0));
                match phase {
                    Phase::Playing => game = true,
                    Phase::Results => counts |= game,
                    Phase::Lobby => {
                        aside = aside.map(|s| s + 3).filter(|s| *s <= 15);
                        game &= aside.is_some();
                    }
                    Phase::Countdown(_) => game = false,
                    _ => {}
                }
                match phase {
                    Phase::Interrupted => aside = Some(0),
                    Phase::Lobby => {}
                    _ => aside = None,
                }
            }
            if !counts {
                assert_eq!(j.g.save, nothing, "seed {seed}");
            }
            assert!(j.kept().1 <= 3480, "seed {seed}: {:?}", j.kept());
            *(if counts { &mut with } else { &mut without }) += 1;
        }
        assert!(with > 200 && without > 200, "{with} {without}");
    }

    #[test]
    fn a_run_that_starts_in_the_background_is_paused_at_once() {
        let (mut g, seen) = co_op(Phase::Countdown(0.1));
        g.background();
        g.background();
        assert!(g.background_tick(0.03));
        assert_eq!(seen.borrow().pauses, 0);
        // The countdown ends; the pause takes a moment to be answered.
        seen.borrow_mut().phase = Some(Phase::Playing);
        for _ in 0..5 {
            g.background_tick(0.03);
        }
        assert_eq!(seen.borrow().pauses, 1, "asked once, in the same tick");
        // Stopped, then the partner resumes.
        for phase in [
            Phase::Paused { by: 0 },
            Phase::Resuming(1.0),
            Phase::Playing,
        ] {
            seen.borrow_mut().phase = Some(phase);
            g.background_tick(0.03);
        }
        assert_eq!(seen.borrow().pauses, 2);
    }

    /// Reading a place takes seconds on a phone, and after a second and a half without a word the others take us for lost.
    #[test]
    fn the_game_goes_on_while_the_next_place_is_read() {
        let (mut g, seen) = co_op(Phase::Lobby);
        g.stages_come = true;
        run(&mut g, 5);
        let config = RunConfig {
            place: Place::Bath,
            ..RunConfig::default()
        };
        g.run.as_mut().unwrap().set_config(config);
        run(&mut g, 30);
        assert_eq!((g.place(), g.stage_place()), (Place::Bath, Place::Fair));
        assert_eq!(
            seen.borrow().ticks,
            35,
            "the connection is served all along"
        );
        // Nor is it waited for when the run is on and somebody else is in it. Alone it is.
        for phase in [
            Phase::Countdown(1.0),
            Phase::Playing,
            Phase::Paused { by: 0 },
            Phase::Results,
            Phase::Interrupted,
        ] {
            seen.borrow_mut().phase = Some(phase);
            for practice in [false, true] {
                g.practice = practice;
                run(&mut g, 1);
                assert_eq!(g.is_under_way(), practice && on(phase), "{phase:?}");
            }
        }
        g.practice = false;
        g.take_stage(Place::Bath, Stage::new(&Library::default()));
        run(&mut g, 2);
        assert_eq!(g.stage_place(), Place::Bath);
    }

    #[test]
    fn a_minute_in_the_background_leaves_the_session() {
        let (mut g, seen) = co_op(Phase::Lobby);
        g.background();
        for _ in 0..59 {
            assert!(g.background_tick(1.0));
        }
        g.foreground();
        g.background();
        for _ in 0..59 {
            assert!(g.background_tick(1.0), "the minute starts afresh");
        }
        assert!(!seen.borrow().left);
        assert!(!g.background_tick(1.0));
        assert!(seen.borrow().left && g.run.is_none());
        assert_eq!(seen.borrow().ticks, 118);
    }

    #[test]
    fn practice_stops_in_the_background() {
        let mut g = game(None);
        g.perform(Cmd::StartPractice);
        run(&mut g, 240);
        g.background();
        assert!(matches!(g.phase(), Some(Phase::Paused { .. })));
        let ticks = g.run.as_ref().unwrap().view().world.tick;
        assert!(!g.background_tick(120.0));
        assert!(g.has_session());
        assert_eq!(g.run.as_ref().unwrap().view().world.tick, ticks);
    }

    #[derive(Default)]
    struct Locks(Rc<RefCell<Vec<bool>>>);

    impl crate::platform::Platform for Locks {
        fn nearby(&mut self, on: bool) {
            self.0.borrow_mut().push(on);
        }
    }

    #[test]
    fn the_radios_rest_while_the_join_screen_is_hidden() {
        let locks = Locks::default();
        let calls = locks.0.clone();
        let mut g = game(None);
        g.platform = Box::new(locks);
        g.perform(Cmd::Search);
        g.background();
        g.hidden();
        g.hidden();
        g.foreground();
        g.foreground();
        assert_eq!(*calls.borrow(), [true, false, true]);
        g.perform(Cmd::Back);
        calls.borrow_mut().clear();
        g.hidden();
        g.foreground();
        assert_eq!(*calls.borrow(), [false], "not wanted on the title screen");
    }

    #[test]
    fn settings_and_identity_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("severending-game-{}", std::process::id()));
        let mut g = game(Some(dir.clone()));
        g.save.settings.swap_hands = true;
        g.perform(Cmd::Changed);
        g.perform(Cmd::Reroll);
        let name = g.save.name.clone();
        let again = game(Some(dir.clone()));
        assert!(again.save.settings.swap_hands);
        assert_eq!(again.save.name, name);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Once since the app was started: a new run does not bring it back, and the save knows nothing of it.
    #[test]
    fn a_rammer_is_explained_once_and_not_written_down() {
        let dir = std::env::temp_dir().join(format!("sev-tip-{}", std::process::id()));
        let file = dir.join(Save::FILE);
        let mut g = game(Some(dir.clone()));
        g.store();
        let before = std::fs::read(&file).expect("a save");
        let (_, seen) = co_op(Phase::Playing);
        let begin = |g: &mut Game| {
            let mut view = crate::demo::view("night-ram").expect("a posed view");
            view.phase = Phase::Playing;
            g.run = Some(Box::new(Fake {
                view,
                seen: seen.clone(),
            }));
            run(g, 2);
            g.tips.now()
        };
        assert_eq!(begin(&mut g), Some(crate::ui::tip::Tip::Run));
        run(&mut g, 200);
        assert_eq!(g.tips.now(), None);
        g.perform(Cmd::PlayAgain);
        assert_eq!(begin(&mut g), None);
        g.store();
        assert_eq!(std::fs::read(&file).expect("a save"), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A night that has just ended for one samurai.
    fn night_over(end: End, balance: u8) -> (Game, Rc<RefCell<Seen>>) {
        let (mut g, seen) = co_op(Phase::Results);
        let mut view = idle_view(&g.save, Place::Fair);
        view.phase = Phase::Results;
        view.config.scenario = Scenario::Night;
        view.world.over = Some(end);
        view.world.players[0].balance = balance;
        g.run = Some(Box::new(Fake {
            view,
            seen: seen.clone(),
        }));
        (g, seen)
    }

    fn fell() -> End {
        End::Fell(sev_sim::FinalBlow {
            player: 0,
            kind: sev_sim::ZombieKind::Shuffler,
            shape: sev_sim::Shape::Hand,
            attack: sev_sim::AttackKind::Jab,
        })
    }

    #[test]
    fn a_night_is_the_default_and_lasting_one_opens_endless() {
        let mut g = game(None);
        assert_eq!(g.config(1).scenario, Scenario::Night);
        g.perform(Cmd::Mode(true));
        assert_eq!(g.config(1).scenario, Scenario::Night, "still closed");

        let (mut lost, _) = night_over(fell(), 0);
        run(&mut lost, 2);
        assert!(
            !lost.save.endless_open(Place::Fair),
            "falling opens nothing"
        );

        let (mut g, _) = night_over(End::Bell, 3);
        run(&mut g, 2);
        assert!(g.save.endless_open(Place::Fair));
        assert_eq!(g.save.lanterns_at(PLACE), 0b011);
        assert_eq!(
            g.save.best(Place::Fair).score,
            0,
            "a night is not an Endless record"
        );
        assert_eq!(g.config(1).scenario, Scenario::Night);
        g.perform(Cmd::Leave);
        g.perform(Cmd::Mode(true));
        assert_eq!(g.config(1).scenario, Scenario::Run);
        g.perform(Cmd::Mode(false));
        assert_eq!(g.config(2).scenario, Scenario::Night);
    }

    #[test]
    fn the_command_line_picks_the_mode_whatever_is_open() {
        let mut g = game(None);
        g.opts.scenario = Some(Scenario::Run);
        assert_eq!(g.config(1).scenario, Scenario::Run);
    }

    #[test]
    fn the_hosts_choice_reaches_the_room() {
        let (mut g, seen) = co_op(Phase::Lobby);
        g.save.record_night(PLACE, 1, 0);
        g.perform(Cmd::Mode(true));
        let seed = g.run.as_ref().unwrap().view().config.seed;
        let told = seen.borrow().config.expect("the room was told");
        assert_eq!((told.scenario, told.seed), (Scenario::Run, seed));
    }

    #[test]
    fn a_practice_night_starts_a_night() {
        let mut g = game(None);
        g.perform(Cmd::StartPractice);
        run(&mut g, 2);
        let view = g.run.as_ref().unwrap().view();
        assert_eq!(view.config.scenario, Scenario::Night);
    }

    #[test]
    fn the_bell_is_held_and_then_play_again_answers() {
        let (mut g, seen) = night_over(End::Bell, 3);
        run(&mut g, 60);
        tap(&mut g, 0.402, 0.82);
        assert_eq!(seen.borrow().again, 0, "nothing to press yet");
        assert_eq!(g.lanterns_sounded, 0);
        run(&mut g, 148);
        assert_eq!(g.lanterns_sounded, 1, "one at a time");
        run(&mut g, 60);
        assert_eq!(g.lanterns_sounded, 3);
        tap(&mut g, 0.402, 0.82);
        assert_eq!(seen.borrow().again, 1);
    }

    #[test]
    fn a_loss_can_be_tried_again_inside_two_seconds() {
        let (mut g, seen) = night_over(fell(), 0);
        run(&mut g, 90);
        tap(&mut g, 0.402, 0.82);
        assert_eq!(seen.borrow().again, 1);
    }

    #[test]
    fn credits_are_reached_from_the_title_and_left_again() {
        let mut g = game(None);
        run(&mut g, 30);
        tap(&mut g, 0.694, 0.092);
        assert_eq!(g.screen, Screen::Credits);
        run(&mut g, 30);
        // A drag scrolls and presses nothing.
        g.touch(3, TouchPhase::Down, (1200.0, 900.0), 0.0);
        g.touch(3, TouchPhase::Move, (1200.0, 300.0), 0.0);
        run(&mut g, 2);
        g.touch(3, TouchPhase::Up, (1200.0, 300.0), 0.0);
        run(&mut g, 2);
        assert_eq!(g.screen, Screen::Credits);
        assert!(g.credits.offset() > 100.0, "the list moved and stayed");
        tap(&mut g, 0.046, 0.088);
        assert_eq!(g.screen, Screen::Title);
        g.perform(Cmd::Credits);
        g.back();
        assert_eq!(g.screen, Screen::Title);
        assert!(!g.quit);
    }

    #[test]
    fn an_act_is_announced_with_balance_only_if_some_came_back() {
        let (mut g, _) = co_op(Phase::Playing);
        g.events(&[Event::Act { act: 0 }], 0, Some(3));
        assert!(g.hud.act.is_none(), "the start says nothing");
        g.events(&[Event::Act { act: 1 }], 0, Some(3));
        assert_eq!(g.hud.act, Some((1, false, 0.0)));
        g.events(&[Event::Act { act: 2 }], 0, Some(2));
        assert_eq!(g.hud.act, Some((2, true, 0.0)));
    }

    #[test]
    fn a_guest_told_late_that_the_bell_rang_still_gets_the_lanterns() {
        let (mut g, seen) = co_op(Phase::Results);
        let untold = |g: &Game| {
            let mut view = idle_view(&g.save, Place::Fair);
            view.phase = Phase::Results;
            view.config.scenario = Scenario::Night;
            view
        };
        let view = untold(&g);
        g.run = Some(Box::new(Fake {
            view,
            seen: seen.clone(),
        }));
        run(&mut g, 2);
        assert!(!g.save.endless_open(Place::Fair));
        let mut view = untold(&g);
        view.world.over = Some(End::Bell);
        g.run = Some(Box::new(Fake { view, seen }));
        run(&mut g, 2);
        assert!(g.save.endless_open(Place::Fair));
    }

    #[test]
    fn a_guest_keeps_lanterns_won_where_they_have_never_been() {
        let (mut g, seen) = co_op(Phase::Playing);
        assert!(!g.save.open(Place::Bath));
        let mut view = idle_view(&g.save, Place::Bath);
        view.phase = Phase::Playing;
        view.config.scenario = Scenario::Night;
        view.seats.push(view.seats[0].clone());
        view.world.players.push(view.world.players[0].clone());
        view.me = 1;
        let night = Score {
            ticks: NIGHT,
            passages: 0,
        };
        g.run = Some(Box::new(Fake {
            view,
            seen: seen.clone(),
        }));
        // They have been in it from beginning to end.
        for _ in 0..300 {
            g.frame(&FrameIn {
                dt: 1.0,
                size_px: SIZE,
                native_ppp: 2.625,
                mm_per_px: 0.06,
                insets: Insets::default(),
            });
        }
        seen.borrow_mut().phase = Some(Phase::Results);
        seen.borrow_mut().told = Some((night, Some(End::Bell)));
        run(&mut g, 2);
        assert_eq!(g.save.lanterns_at(place_key(Place::Bath)) & 1, 1);
        assert_eq!(g.save.lantern_count(), 2);
        assert!(g.save.open(Place::Bath) && g.save.endless_open(Place::Bath));
        let said = opened(g.ended.expect("over").lanterns, &g.save);
        assert_eq!(
            said,
            ["The Bathhouse is open", "Endless is open: Bathhouse"]
        );
    }

    #[test]
    fn a_dragged_slider_is_written_once_let_go() {
        let dir = std::env::temp_dir().join(format!("severending-drag-{}", std::process::id()));
        let mut g = game(Some(dir.clone()));
        g.touch(4, TouchPhase::Down, (10.0, 1000.0), 0.0);
        g.save.settings.music = 0.25;
        g.perform(Cmd::Changed);
        assert!(!Save::path(&dir).exists());
        g.touch(4, TouchPhase::Up, (10.0, 1000.0), 0.0);
        run(&mut g, 1);
        assert_eq!(Save::load(&dir).settings.music, 0.25);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scripted_player_keeps_a_save_of_its_own() {
        let dir = std::env::temp_dir().join(format!("severending-bot-{}", std::process::id()));
        let opts = Options {
            bot: true,
            ..Options::default()
        };
        let game = Game::new(
            opts,
            Some(dir.clone()),
            &Library::default(),
            Box::new(crate::platform::Desktop),
            Audio::silent(),
        );
        game.store();
        let kept = (
            dir.join(Save::TEST_FILE).exists(),
            Save::path(&dir).exists(),
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept, (true, false));
    }

    /// A phone on which nobody may touch a radio.
    struct NoRadio;

    impl Platform for NoRadio {
        fn nearby(&mut self, _: bool) {
            panic!("the Try-out has no business with the network");
        }
        fn bluetooth(&mut self) -> Option<&mut dyn bt::Radio> {
            panic!("the Try-out has no business with Bluetooth");
        }
    }

    fn tryout_game(data_dir: Option<PathBuf>) -> Game {
        let opts = Options {
            seed: Some(5),
            tryout: true,
            ..Options::default()
        };
        Game::new(
            opts,
            data_dir,
            &Library::default(),
            Box::new(NoRadio),
            Audio::silent(),
        )
    }

    /// A phone with 0.2.0 has opened a room on this Wi-Fi: the list knows of it for as long as it is heard, and no longer once nobody searches.
    #[test]
    fn a_room_of_another_version_is_heard_of() {
        let port = 21_000 + (std::process::id() % 9_000) as u16;
        let mut g = crate::layout_tests::game("join", 1);
        g.rooms.clear();
        g.browser = Some(WifiBrowser::on_port(port).unwrap());
        run(&mut g, 2);
        assert!(!g.other_version);
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let older = [&b"SEVB\x09"[..], &[0; 40]].concat();
        socket.send_to(&older, ("127.0.0.1", port)).unwrap();
        for _ in 0..500 {
            run(&mut g, 1);
            if g.other_version {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(g.other_version && g.rooms.is_empty());
        g.stop_search();
        assert!(!g.other_version);
    }

    #[test]
    fn the_tryout_touches_no_radio_and_knows_no_rooms() {
        let mut g = tryout_game(None);
        run(&mut g, 5);
        for cmd in [
            Cmd::Nearby,
            Cmd::Practice,
            Cmd::Host,
            Cmd::HostWhere,
            Cmd::WhereTo,
            Cmd::ChoosePlace(Place::Bath),
            Cmd::Search,
            Cmd::Retry,
            Cmd::Rooms,
            Cmd::ChangeConnection,
            Cmd::Carrier(Carrier::Bluetooth),
            Cmd::Mode(false),
        ] {
            g.perform(cmd);
            run(&mut g, 1);
            assert_eq!(g.screen, Screen::Title);
            assert!(g.run.is_none() && !g.choosing);
        }
        g.perform(Cmd::StartPractice);
        run(&mut g, 240);
        assert_eq!(g.phase(), Some(Phase::Playing));
        assert_eq!(g.place(), Place::Fair);
        g.background();
        assert!(!g.background_tick(1.0), "alone it simply stops");
        g.hidden();
        g.foreground();
        g.back();
        g.perform(Cmd::Leave);
        assert_eq!(g.screen, Screen::Title);
        g.background();
        g.hidden();
        g.foreground();
        run(&mut g, 5);
        assert_eq!(g.screen, Screen::Title);
    }

    #[test]
    fn a_tryout_run_is_kept_and_tried_again_inside_two_seconds() {
        let dir = std::env::temp_dir().join(format!("severending-tryout-{}", std::process::id()));
        let over = |g: &mut Game| {
            let mut view = idle_view(&g.save, Place::Fair);
            view.phase = Phase::Results;
            view.config.scenario = Scenario::Tryout;
            view.world.score.ticks = 95 * sev_sim::TICK_HZ;
            view.world.over = Some(fell());
            let seen = Rc::new(RefCell::new(Seen::default()));
            g.run = Some(Box::new(Fake {
                view,
                seen: seen.clone(),
            }));
            seen
        };
        let mut g = tryout_game(Some(dir.clone()));
        let seen = over(&mut g);
        run(&mut g, 90);
        assert_eq!(g.save.tryout_best().time, 95);
        assert!(g.save.tryout_best().score >= 950);
        assert_eq!(g.save.best(Place::Fair), Best::default(), "apart from it");
        tap(&mut g, 0.402, 0.82);
        assert_eq!(seen.borrow().again, 1);
        let kept = tryout_game(Some(dir.clone())).save.tryout_best().time;
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept, 95, "it is still there the next day");
    }
}
