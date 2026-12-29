//! Severending's rules. See `docs/SPEC.md`. No clocks, no I/O, no threads: the same inputs give the same run.

pub mod arena;
pub mod bodies;
pub mod bot;
pub mod cut;
mod director;
pub mod geom;
mod home;
mod hug;
mod jam;
mod lob;
mod mend;
pub mod mind;
pub mod nav;
mod night;
mod passage;
pub mod place;
mod ram;
pub mod rng;
pub mod samurai;
mod scenario;
mod stalls;
mod tryout;
pub mod tune;
pub mod types;
mod way;

pub use arena::{Arena, Ground};
pub use bodies::{Body, Weight};
pub use lob::{air_ticks, arc};
pub use ram::{ram_clear, ram_of, slam_of, Ram, SlamRing};
pub use types::*;
pub use way::{charge_of, charge_path, Charge, ChargePath, WAY_POINTS};

use glam::Vec2;

/// Host-only bookkeeping for one piece, kept in step with `World::pieces`.
#[derive(Clone, Copy, Debug, Default)]
struct Extra {
    cooldown: f32,
    active: f32,
    recover: f32,
    travel: f32,
    /// Bit per player already dealt with by the current strike.
    struck: u8,
    /// Speed that legs carry along `aim` while tumbling.
    drive: f32,
    /// Sliding on after a dash that missed.
    slide: bool,
    /// The tick a blow last landed, 0 if none has.
    hit_at: u32,
    /// The tick it was cut off, or, small, was last cut or stopped being on its way home: since when it has lain there. 0: it never was.
    loose_at: u32,
    /// It could not get together with this one, and until this tick it looks for no other half at all.
    gave_up_on: PieceId,
    tired_till: u32,
    /// Has had enough of running after somebody, and is off to come in by another gate.
    off: bool,
    /// A loose leg: when it next falls over, and when it may next leap.
    fall_at: u32,
    hop_at: u32,
    /// Backing off in a jam, to mend out of reach, and with whom.
    aside: Option<PieceId>,
    /// Has run to this one in vain, and does not again until this tick.
    shuns: (PieceId, u32),
    /// A Rammer's run: when it began, how many it has flung since, and what stopped it.
    ran_at: u32,
    flung: u8,
    against: Against,
    /// The last run that it was in the way of, by whom and when it began; and when it was last flung.
    flung_by: (PieceId, u32),
    flung_at: u32,
    /// When a Lobber last threw something, 0 if it never has.
    threw_at: u32,
    /// How far it has yet to go aside for somebody who has rolled into it, or kicked it; and how far they push it in this tick.
    goes_aside: Vec2,
    sent_aside: Vec2,
    /// Where it stood and announced its blow, if it has been shouldered from there since.
    place: Option<Vec2>,
    pushed: [Vec2; 2],
    /// Where it last got on with that, and when; or, and then it says so, since when it has been out of reach.
    aside_at: (Vec2, u32, bool),
    /// The wind-up, for whoever sees it late.
    wound: Wound,
}

#[derive(Clone, Copy, Debug, Default)]
struct Wound {
    /// Its first tick, how many it takes as a rule, and by how many it is longer now.
    at: u32,
    wind: u32,
    more: u32,
    /// An ankle grab or a sleeve's trip.
    short: bool,
    /// A bit per player whom it could reach as it began and who sees it late.
    unseen: u8,
    /// How many ticks after its first each of them had seen it. 0: not yet.
    saw: [u32; MAX_PLAYERS],
}

/// What the host knows of how a guest sees its world: see [`Sim::set_sight`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sight {
    /// The newest tick that they had seen when they made the input used now.
    pub seen: u32,
    /// How many ticks go by, as a rule, from the first tick of something to the first in which an input of somebody who has seen it is used.
    pub late: u8,
    /// How much later than that it often is.
    pub uneven: u8,
}

#[derive(Clone, Debug, Default)]
struct SwingLog {
    id: u32,
    hit: Vec<PieceId>,
    landed: bool,
}

/// A run in progress. Only the host has one.
pub struct Sim {
    world: World,
    config: RunConfig,
    events: Vec<Event>,
    arena: &'static Arena,
    rng: rng::Rng,
    extra: Vec<Extra>,
    next_id: PieceId,
    swing_counter: u32,
    swings: [SwingLog; MAX_PLAYERS],
    candidates: Vec<(f32, usize)>,
    nav: nav::Grid,
    fields: [nav::Field; MAX_PLAYERS],
    /// What big pieces go by while any stall is down: the bits it was made for, and its own grid and fields. Unused while that is 0.
    wide_for: u8,
    wide: nav::Grid,
    wide_fields: [nav::Field; MAX_PLAYERS],
    /// Pieces on their way back to each other.
    mends: mend::Mends,
    /// How many crooked charges and hops are being wound up or run.
    crooked: usize,
    /// Somebody whole stands close by and has no turn to attack.
    turn_kept: [bool; MAX_PLAYERS],
    /// Small parts on their way to a body that lacks them.
    homes: home::Homes,
    /// Rammers: who is running, and which samurai are being pushed by what they have flung.
    rams: Vec<PieceId>,
    shoved: [ram::Shoved; MAX_PLAYERS],
    /// Nobody new or up for too long, and the way out of it.
    jam: jam::Jam,
    /// Huggers and what they are fetching or carrying.
    hugs: hug::Hugs,
    /// Lobbers, what they are after or hold, and what is in the air.
    lobs: lob::Lobs,
    hash: nav::Hash,
    snag_wait: [f32; MAX_PLAYERS],
    /// Until the next bump into somebody is told, and the next kick of something small.
    bump_wait: [[f32; 2]; MAX_PLAYERS],
    /// Who is near a samurai, and where among the pieces.
    near: Vec<(Body, usize)>,
    bodies: Vec<Body>,
    /// How many ticks later than the host each player sees things: see [`Sim::set_late`].
    late: [u8; MAX_PLAYERS],
    /// The same without a limit, and what is known of what they have seen: see [`Sim::set_sight`].
    all_late: [u8; MAX_PLAYERS],
    sight: [Option<Sight>; MAX_PLAYERS],
    pace: tune::Pace,
    director: director::Director,
    knockdown_tick: Option<u32>,
    last_blow: Option<FinalBlow>,
    /// What has crumbled, and of which zombie.
    missing: Vec<(PieceId, Parts)>,
    /// See [`Sim::made_room`].
    made_room: [f32; MAX_PLAYERS],
    /// Where somebody strikes or is about to, while room is looked for.
    marks: Vec<bodies::Mark>,
}

impl Sim {
    pub fn new(config: RunConfig) -> Sim {
        // One player, at the fair: otherwise it is endless for one.
        let tryout = config.scenario == Scenario::Tryout;
        let config = if tryout { RunConfig { players: 1, place: Place::Fair, ..config } } else { config };
        let arena = Arena::of(config.place);
        let count = (config.players as usize).clamp(1, MAX_PLAYERS);
        let players = arena.player_starts.iter().take(count).map(|&p| Samurai::at(p)).collect();
        let world = World {
            tick: 0,
            players,
            pieces: Vec::with_capacity(tune::CEILING + 1),
            offer: None,
            score: Score::default(),
            stalls: Default::default(),
            rescues: 0,
            over: None,
            place: config.place,
            bell: Bell::default(),
            // One for each who attacks.
            ways: Vec::with_capacity(MAX_PLAYERS * tune::TOKENS_MAX as usize),
            circles: Vec::with_capacity(MAX_PLAYERS * tune::TOKENS_MAX as usize),
            places: Vec::with_capacity(MAX_PLAYERS * tune::TOKENS_MAX as usize),
        };
        let grid = nav::Grid::new(arena);
        // Every list and every field gets its room now, so that nothing allocates in the middle of a run.
        let wide_fields: [nav::Field; MAX_PLAYERS] = std::array::from_fn(|_| grid.field());
        let mends = mend::Mends { fields: std::array::from_fn(|_| grid.field()), ..Default::default() };
        let mut jam = jam::Jam::default();
        jam.way = grid.field();
        let mut hugs = hug::Hugs::default();
        hugs.fields.iter_mut().for_each(|f| *f = grid.field());
        let mut lobs = lob::Lobs::default();
        lobs.fields.iter_mut().for_each(|f| *f = grid.field());
        let mut director = director::Director::default();
        director.round_way = grid.field();
        let swing = || SwingLog { hit: Vec::with_capacity(tune::CEILING + 1), ..Default::default() };
        let mut sim = Sim {
            world,
            config,
            events: Vec::with_capacity(2 * tune::CEILING),
            arena,
            rng: rng::Rng::new(config.seed),
            extra: Vec::with_capacity(tune::CEILING + 1),
            next_id: 1,
            swing_counter: 0,
            swings: std::array::from_fn(|_| swing()),
            candidates: Vec::with_capacity(tune::CEILING + 1),
            wide_for: 0,
            wide: grid.clone(),
            wide_fields,
            mends,
            crooked: 0,
            turn_kept: [false; MAX_PLAYERS],
            homes: Default::default(),
            rams: Vec::with_capacity(4),
            shoved: Default::default(),
            jam,
            hugs,
            lobs,
            fields: std::array::from_fn(|_| grid.field()),
            nav: grid,
            hash: nav::Hash::for_so_many(tune::CEILING + 1),
            snag_wait: [0.0; MAX_PLAYERS],
            bump_wait: [[0.0; 2]; MAX_PLAYERS],
            near: Vec::with_capacity(tune::CEILING + 1),
            bodies: Vec::with_capacity(tune::CEILING + 1),
            late: [0; MAX_PLAYERS],
            all_late: [0; MAX_PLAYERS],
            sight: [None; MAX_PLAYERS],
            pace: tune::PACE,
            director,
            knockdown_tick: None,
            last_blow: None,
            // A zombie each: as many as a long run brings in.
            missing: Vec::with_capacity(256),
            made_room: [0.0; MAX_PLAYERS],
            marks: Vec::with_capacity(tune::CEILING + 1),
        };
        sim.set_up();
        sim.lay_out_homes();
        sim
    }
    pub fn world(&self) -> &World {
        &self.world
    }
    /// For tools and tests that stage a situation. Pieces may be changed but not removed or added.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }
    pub fn config(&self) -> &RunConfig {
        &self.config
    }
    /// Events of the last `step`.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// For tools and tests: how far each samurai was moved in the last `step` so that nobody is left in anybody, their own step and every push apart.
    pub fn made_room(&self) -> &[f32; MAX_PLAYERS] {
        &self.made_room
    }

    /// For the network, in a run that began with three or four: `player`'s phone has gone missing, or is back. A missing samurai
    /// kneels for [`tune::AWAY_TIME`] and is then out for the rest of the run.
    pub fn set_here(&mut self, player: u8, here: bool) {
        let Some(s) = self.world.players.get_mut(player as usize) else { return };
        let away = match s.stance {
            Stance::Away { t } => Some(t),
            _ => None,
        };
        if !here {
            if away.is_none() {
                s.connected = false;
                s.stance = Stance::Away { t: 0.0 };
                s.vel = Vec2::ZERO;
                (s.y, s.vy) = (0.0, 0.0);
                s.buffered = None;
                // A rescue of theirs under way breaks off in the next step; one they were doing does so by itself.
            }
        } else if away.is_some_and(|t| t < tune::AWAY_TIME) {
            s.connected = true;
            if s.balance == 0 {
                s.stance = Stance::Down { t: 0.0 };
            } else {
                s.stance = Stance::Rising { t: 0.0 };
                s.shield = tune::RESCUE_SHIELD;
            }
        }
    }

    /// For the network: how much later than the host `player` sees things, in ticks, at most [`tune::LATE_MOST`]. By so much an attack that
    /// can reach them winds up longer: settled in the first tick of it. Like the sticks it is part of what a run is made of.
    pub fn set_late(&mut self, player: usize, ticks: u8) {
        if let Some(late) = self.late.get_mut(player) {
            *late = ticks.min(tune::LATE_MOST);
        }
    }

    /// For the network: `late` as in [`Sim::set_late`], but without a limit, and what `player` had seen when they made the input used in the coming tick.
    /// `None` for whoever plays on the host, and for a phone that has said nothing new for so long that no wait would help it. To be called before
    /// every tick. It changes nothing with [`tune::Pace::Flat`].
    pub fn set_sight(&mut self, player: usize, late: u8, sight: Option<Sight>) {
        if player < MAX_PLAYERS {
            (self.all_late[player], self.sight[player]) = (late, sight);
        }
    }

    pub fn set_pace(&mut self, pace: tune::Pace) {
        self.pace = pace;
    }

    /// Advance one tick. `inputs[i]` is player `i`; missing entries mean no input.
    pub fn step(&mut self, inputs: &[PlayerInput]) {
        self.advance(inputs);
        self.rub_out_circles();
        self.mark_homeward();
        self.announce();
    }

    fn advance(&mut self, inputs: &[PlayerInput]) {
        self.events.clear();
        self.made_room = [0.0; MAX_PLAYERS];
        if self.world.over.is_some() {
            return;
        }
        self.world.tick += 1;
        let mut before = [Vec2::ZERO; MAX_PLAYERS];
        for (was, s) in before.iter_mut().zip(&self.world.players) {
            *was = s.pos;
        }
        self.step_players(inputs);
        self.step_shoves();
        self.count_the_missing();
        self.step_stalls();
        self.limit_snags();
        self.assist_aim();
        self.sweep();
        self.keep_under_the_ceiling();
        self.step_homes();
        self.step_mends();
        self.step_hugs();
        self.step_lobs();
        self.step_jam();
        self.think();
        self.separate();
        // While it still flies: a torso stops where it meets somebody.
        self.feel_what_flies();
        // Before the blows, so that nobody is hurt by what does not touch them where they end up.
        self.stand_apart();
        let mut hurt = [false; MAX_PLAYERS];
        self.resolve_hits(&mut hurt);
        self.come_down(&mut hurt);
        self.shield_the_moved(&hurt);
        self.rescue(&hurt);
        if self.check_over() {
            return;
        }
        self.world.score.ticks += 1;
        if self.config.scenario == Scenario::Night && self.keep_time() {
            return;
        }
        self.step_offer(&before);
        let offers = self.config.passages
            && match self.config.scenario {
                Scenario::Run | Scenario::FirstMinute | Scenario::Tryout => true,
                Scenario::Night => self.world.score.seconds() as f32 >= tune::NIGHT_OFFERS_FROM,
                Scenario::Stress | Scenario::Quiet => false,
            };
        if offers && self.world.tick.is_multiple_of(tune::OFFER_PERIOD_TICKS) {
            self.open_offer();
        }
        self.direct();
        self.keep_under_the_ceiling();
    }

    /// Runs on the clocks of the samurai who are [`Stance::Away`].
    fn count_the_missing(&mut self) {
        for (k, s) in self.world.players.iter_mut().enumerate() {
            let Stance::Away { t } = s.stance else { continue };
            // Nobody rescues somebody who is not there.
            if s.rescue > 0.0 {
                s.rescue = 0.0;
                self.events.push(Event::RescueBroken { fallen: k as u8 });
            }
            if t >= tune::AWAY_TIME {
                continue;
            }
            let mut t = t + DT;
            if t >= tune::AWAY_TIME - DT * 0.5 {
                t = tune::AWAY_TIME;
                self.events.push(Event::PlayerLeft { player: k as u8 });
            }
            s.stance = Stance::Away { t };
        }
    }

    fn limit_snags(&mut self) {
        for w in self.snag_wait.iter_mut().chain(self.bump_wait.iter_mut().flatten()) {
            *w = (*w - DT).max(0.0);
        }
        let (wait, bumps, pieces) = (&mut self.snag_wait, &mut self.bump_wait, &self.world.pieces);
        self.events.retain(|e| match e {
            Event::Snag { player, .. } => {
                let w = &mut wait[*player as usize];
                let ok = *w <= 0.0;
                if ok {
                    *w = tune::SNAG_INTERVAL;
                }
                ok
            }
            Event::Bumped { player, piece, .. } => {
                // A hand that is kicked aside takes nothing from the next bump into somebody.
                let there = pieces.iter().find(|p| p.id == *piece);
                let small = there.is_some_and(|p| !matches!(p.shape, Shape::Whole | Shape::Upper | Shape::Legs));
                let wait = &mut bumps[*player as usize];
                let ready = |w: f32| w <= DT * 0.5;
                let ok = ready(wait[0]) && (!small || ready(wait[1]));
                if ok {
                    wait[small as usize] = tune::BUMP_REST;
                }
                ok
            }
            _ => true,
        });
    }

    /// On the tick a slash starts with nothing in its arc, turns it to a nearby attacker winding up.
    fn assist_aim(&mut self) {
        if !self.config.aim_assist {
            return;
        }
        for k in 0..self.world.players.len() {
            let s = &self.world.players[k];
            let Stance::Slash { swing, t, centre } = s.stance else { continue };
            if t != 0.0 {
                continue;
            }
            let pos = s.pos;
            let in_arc = self.world.pieces.iter().any(|p| {
                let d = p.pos - pos;
                !matches!(p.mind, Mind::Arrive { .. })
                    && d.length() <= tune::SLASH_REACH
                    && geom::wrap(geom::yaw_of(d) - centre).abs() <= tune::SLASH_ARC * 0.5
            });
            // A post they could cut is as good a thing to be aiming at as any piece.
            let post = self.arena.stalls.iter().zip(&self.world.stalls).any(|(spot, stall)| {
                let d = spot.post - pos;
                *stall == Stall::default()
                    && d.length() <= tune::SLASH_REACH
                    && geom::wrap(geom::yaw_of(d) - centre).abs() <= tune::SLASH_ARC * 0.5
            });
            if in_arc || post {
                continue;
            }
            let attacker = self
                .world
                .pieces
                .iter()
                .filter(|p| matches!(p.mind, Mind::WindUp { .. }) && p.pos.distance(pos) <= tune::AIM_ASSIST_RANGE)
                .min_by(|a, b| a.pos.distance_squared(pos).total_cmp(&b.pos.distance_squared(pos)));
            if let Some(p) = attacker {
                let turned = geom::yaw_of(p.pos - pos);
                self.world.players[k].stance = Stance::Slash { swing, t, centre: turned };
                for e in &mut self.events {
                    if let Event::SwingStart { player, centre, .. } = e {
                        if *player as usize == k {
                            *centre = turned;
                        }
                    }
                }
            }
        }
    }

    fn rescue(&mut self, hurt: &[bool; MAX_PLAYERS]) {
        for f in 0..self.world.players.len() {
            let fallen = &self.world.players[f];
            if !matches!(fallen.stance, Stance::Down { .. }) {
                continue;
            }
            let pos = fallen.pos;
            let helper = self.world.players.iter().enumerate().position(|(k, s)| {
                k != f
                    && s.connected
                    && !hurt[k]
                    && !hurt[f]
                    && !matches!(s.stance, Stance::Down { .. } | Stance::Stumble { .. })
                    && s.pos.distance(pos) <= tune::RESCUE_RANGE
            });
            let s = &mut self.world.players[f];
            match helper {
                Some(by) => {
                    if s.rescue == 0.0 {
                        self.events.push(Event::RescueStart { fallen: f as u8, by: by as u8 });
                    }
                    s.rescue += DT / tune::RESCUE_TIME;
                    if s.rescue >= 1.0 - 1e-4 {
                        s.rescue = 0.0;
                        s.balance = 1;
                        s.shield = tune::RESCUE_SHIELD;
                        s.stance = Stance::Rising { t: 0.0 };
                        self.world.rescues = self.world.rescues.saturating_add(1);
                        self.events.push(Event::Rescued { fallen: f as u8, by: by as u8 });
                    }
                }
                None => {
                    if s.rescue > 0.0 {
                        s.rescue = 0.0;
                        self.events.push(Event::RescueBroken { fallen: f as u8 });
                    }
                }
            }
        }
    }

    /// The run ends the tick nobody who is present is standing.
    fn check_over(&mut self) -> bool {
        let Some(blow) = self.last_blow else { return false };
        let players = &self.world.players;
        let any_down = players.iter().any(|s| matches!(s.stance, Stance::Down { .. }));
        let standing = players.iter().any(|s| s.connected && !matches!(s.stance, Stance::Down { .. }));
        if any_down && !standing {
            self.world.over = Some(End::Fell(blow));
            self.events.push(Event::RunOver);
            return true;
        }
        false
    }
}

impl Samurai {
    pub fn at(pos: glam::Vec2) -> Samurai {
        Samurai {
            pos,
            y: 0.0,
            vel: glam::Vec2::ZERO,
            vy: 0.0,
            yaw: std::f32::consts::PI,
            stance: Stance::Free,
            balance: tune::BALANCE,
            shield: 0.0,
            rescue: 0.0,
            last_action_num: 0,
            buffered: None,
            connected: true,
        }
    }
}

/// Step one samurai's movement and stance alone (no enemies, no hits). The host uses it inside `Sim::step`; a guest uses the very same
/// function to predict itself, so the two can only disagree about being hit.
pub fn step_samurai(s: &mut Samurai, input: &PlayerInput, ground: Ground, events: &mut Vec<Event>, player: u8) {
    samurai::step(s, input, ground, &mut [], events, player);
}

/// The same among others: whoever is in the way holds them up, gives way or is shouldered aside. `bodies` are those near them as they are at the
/// beginning of the tick, everybody within [`tune::BODIES_NEAR`], in any order. How far each is pushed is in `push`, and whether it is to go further
/// aside in the ticks to come in `aside`: see [`bodies::go_aside`]. Nobody else is needed, no world and no chance. After everybody has moved,
/// [`bodies::make_room`] sees to it that nobody is left in anybody.
pub fn step_among(s: &mut Samurai, input: &PlayerInput, ground: Ground, bodies: &mut [Body], events: &mut Vec<Event>, player: u8) {
    // So that it comes to the same however they are listed.
    bodies.sort_unstable_by_key(|b| b.id);
    samurai::step(s, input, ground, bodies, events, player);
}

/// Which act of a night `ticks` of play falls in: 0, 1 or 2.
pub fn act_at(ticks: u32) -> u8 {
    let t = ticks as f32 * DT;
    tune::ACTS.iter().rposition(|&a| t >= a).unwrap_or(0) as u8
}

/// The lanterns a finished night earns, one bit each: 0 lasted it, 1 without anybody being pulled up (alone: with two balance left),
/// 2 the team score. None unless the bell rang.
pub fn lanterns(world: &World, config: &RunConfig) -> u8 {
    if config.scenario != Scenario::Night || world.over != Some(End::Bell) {
        return 0;
    }
    let clean = match world.players.as_slice() {
        [only] => only.balance >= 2,
        _ => world.rescues == 0,
    };
    1 | (clean as u8) << 1 | ((world.score.total(config.passages) >= tune::night(config.place).score) as u8) << 2
}

pub use mind::is_charge;

/// The band and floor shape of an attack made by a piece of this kind and shape.
pub fn attack_shape(attack: AttackKind, kind: ZombieKind) -> (Band, Footprint) {
    mind::attack_shape(attack, kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lateness_is_capped() {
        let mut sim = Sim::new(RunConfig { players: 2, ..RunConfig::default() });
        sim.set_late(0, 5);
        sim.set_late(1, 200);
        sim.set_late(MAX_PLAYERS, 3);
        assert_eq!(sim.late, [5, tune::LATE_MOST, 0, 0]);
    }
}
