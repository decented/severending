//! Every tunable number in the rules. Starting values come from `docs/SPEC.md`.

use crate::types::{Place, ZombieKind, MAX_PLAYERS};
use std::f32::consts::PI;

// Samurai.
pub const RUN_SPEED: f32 = 6.2;
pub const ACCEL_TIME: f32 = 0.12;
pub const TURN_RATE: f32 = 14.0;
pub const SAMURAI_RADIUS: f32 = 0.35;
pub const BALANCE: u8 = 3;
pub const STUMBLE_TIME: f32 = 0.45;
pub const KNOCKBACK: f32 = 3.0;
pub const HIT_SHIELD: f32 = 1.25;
pub const SWING_SPEED_MUL: f32 = 0.9;
pub const BUFFER_WINDOW: f32 = 0.15;

pub const SLASH_STARTUP: f32 = 0.07;
pub const SLASH_ACTIVE: f32 = 0.15;
pub const SLASH_RECOVERY: f32 = 0.18;
pub const SLASH_ARC: f32 = 150.0 * PI / 180.0;
pub const SLASH_REACH: f32 = 3.0;
pub const SPIN_STARTUP: f32 = 0.10;
pub const SPIN_ACTIVE: f32 = 0.50;
pub const SPIN_RECOVERY: f32 = 0.45;
pub const SPIN_REACH: f32 = 3.1;
pub const AIM_ASSIST_RANGE: f32 = 3.5;

pub const JUMP_AIR: f32 = 0.62;
pub const JUMP_PEAK: f32 = 1.15;
pub const JUMP_RECOVERY: f32 = 0.08;
/// A jump is over Low attacks while higher than this.
pub const LOW_CLEAR_Y: f32 = 0.3;
/// A barrier can be crossed while higher than this.
pub const BARRIER_CLEAR_Y: f32 = 0.35;
pub const ROLL_TIME: f32 = 0.50;
pub const ROLL_RECOVERY: f32 = 0.10;
pub const ROLL_SPEED: f32 = 7.6;
pub const SNAG_INTERVAL: f32 = 0.6;

// Bodies that can be felt: see `bodies.rs`. ★ all of it.
/// The share of their speed that somebody has who pushes: against the light ones, against all others that give way, and against several behind each other.
pub const PUSH_LIGHT: f32 = 0.6;
pub const PUSH: f32 = 0.45;
pub const PUSH_CROWD: f32 = 0.25;
/// So far they are in each other as they push, that who touches still counts as touched; and in a tight place at the most.
pub const REST: f32 = 0.02;
pub const TIGHT: f32 = 0.045;
/// Nobody is pressed further than this in one tick, if there is room nearer by; and so far at once.
pub const FAR_ENOUGH: f32 = 0.4;
pub const PRESS: f32 = 0.25;
/// Further than this no samurai is moved in one tick to where there is room; and whoever was moved far for it cannot be hurt for so long after.
pub const ROOM_MOST: f32 = 1.3;
pub const ROOM_SHIELD: f32 = 0.2;
/// Nor is anybody else moved further than this for a samurai, if there is another way.
pub const OTHERS_MOST: f32 = 0.7;
/// A roll shoulders those aside that are more or less in its way, so far and so fast, and loses this share of its speed for each, down to so much.
pub const SQUARE: f32 = 0.3;
pub const SHOULDER: f32 = 0.8;
pub const SHOULDER_SPEED: f32 = 8.0;
pub const ROLL_LOSES: f32 = 0.25;
pub const ROLL_LEAST: f32 = 0.5;
/// Whoever winds up stands firm only from here on: so long it takes them to plant their feet, and until then they give way.
pub const PLANT: f32 = 0.15;
/// Somebody winding up who has been pushed or shouldered aside takes so long to step back, and in so short a time before the blow nobody shoulders them.
pub const STEP_BACK: f32 = 0.15;
/// As fast as that is for whoever has been shouldered. Whoever is further off sets out sooner instead of pushing a samurai along faster.
pub const STEP_BACK_SPEED: f32 = SHOULDER / STEP_BACK;
/// How far a foot kicks a small part aside, and as how hard a bump that counts.
pub const FOOT_KICK: f32 = 0.1;
pub const FOOT_HARD: f32 = 1.0;
/// Whoever has their middle this near a samurai can be in their way in a tick, or stand behind somebody who is.
pub const BODIES_NEAR: f32 = 2.0;
/// A bump is told from this speed on, and no more often than this for each samurai.
pub const BUMP_FROM: f32 = 1.0;
pub const BUMP_REST: f32 = 0.4;

// The Bathhouse's wet floor: a roll lasts longer and slides on, thrown things go further, and a dash that misses cannot stop.
pub const WET_ROLL_TIME: f32 = 0.72;
pub const WET_ROLL_SLIDE: f32 = 0.25;
/// How well a sliding samurai steers, against how fast they turn otherwise.
pub const WET_STEER: f32 = 0.5;
pub const WET_DECAY: f32 = 0.55;
pub const DASH_SLIDE: f32 = 2.0;
pub const DASH_SLIDE_TIME: f32 = 0.4;
/// What lands in the pool floats to the nearest edge and climbs out.
pub const FLOAT_SPEED: f32 = 1.2;
pub const CLIMB_TIME: f32 = 0.6;
/// Steam this thick or thicker hides from a dash or a charge.
pub const STEAM_HIDES: f32 = 0.5;

/// How long a roll carries its samurai in a place, before any slide.
pub const fn roll_time(place: Place) -> f32 {
    match place {
        Place::Bath => WET_ROLL_TIME,
        _ => ROLL_TIME,
    }
}

/// The slide after it. Still immune to High throughout.
pub const fn roll_slide(place: Place) -> f32 {
    match place {
        Place::Bath => WET_ROLL_SLIDE,
        _ => 0.0,
    }
}

/// How fast thrown pieces slow down.
pub const fn throw_decay(place: Place) -> f32 {
    match place {
        Place::Bath => THROW_DECAY * WET_DECAY,
        _ => THROW_DECAY,
    }
}

// Falling and rescue.
pub const CRAWL_SPEED: f32 = 0.8;
pub const RESCUE_RANGE: f32 = 3.0;
pub const RESCUE_TIME: f32 = 1.5;
pub const RESCUE_SHIELD: f32 = 2.0;
pub const RISE_TIME: f32 = 0.5;
/// A missing samurai of three or four kneels this long before they are out.
pub const AWAY_TIME: f32 = 10.0;

// Cutting.
pub const SPLIT_TUMBLE: f32 = 0.75;
pub const BAT_TUMBLE: f32 = 0.6;
pub const TRIP_TIME: f32 = 1.2;
pub const BAT_IMPULSE: f32 = 7.0;
pub const STRONG_BAT: f32 = 1.4;
pub const HIGH_BAT_VY: f32 = 6.0;
pub const BAT_VY: f32 = 2.0;
/// Vertical pop of the loose and the kept half of a cut.
pub const CUT_POP_LOOSE: f32 = 4.2;
pub const CUT_POP_KEPT: f32 = 2.4;
/// How far from the swing's centre line a cut body is thrown: half of a lane at least 2 m wide.
pub const LANE_HALF: f32 = 1.4;
/// Exponential decay rate of thrown pieces, so a push of `d` metres needs `d * THROW_DECAY` m/s.
pub const THROW_DECAY: f32 = 5.0;
pub const GRAVITY: f32 = 16.0;
pub const RESTITUTION: f32 = 0.35;
/// Half the distance between a zombie's shoulders.
pub const SHOULDER_OFFSET: f32 = 0.32;

// How many.
/// How many there may be of everything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Many {
    /// Zombies on their feet: that alone decides who may get up.
    pub wholes: usize,
    /// Zombies in the place, counted by heads: with `wholes`, that decides whether anybody comes.
    pub zombies: usize,
    /// Single legs, arms and hands that lie about, before the one that has lain longest runs home.
    pub small: usize,
    /// This many may be on their way or waiting for a home above that. Only then does an arm or a hand crumble.
    pub above: usize,
    /// Crooked charges and hops that are wound up or run at once.
    pub crooked: usize,
    /// Whole Rammers on their feet, counted by the torso.
    pub rammers: usize,
}

/// ★ All of it by the number of samurai, one to four. To be changed once, when everything is balanced.
pub const MANY: [Many; MAX_PLAYERS] = [
    Many { wholes: 12, zombies: 24, small: 40, above: 16, crooked: 2, rammers: 1 },
    Many { wholes: 16, zombies: 28, small: 40, above: 20, crooked: 2, rammers: 1 },
    Many { wholes: 20, zombies: 32, small: 40, above: 28, crooked: 3, rammers: 2 },
    Many { wholes: 20, zombies: 32, small: 40, above: 28, crooked: 3, rammers: 2 },
];

/// The row for so many samurai, those whose phones are missing left out.
pub const fn many(samurai: usize) -> Many {
    MANY[if samurai == 0 {
        0
    } else if samurai > MAX_PLAYERS {
        MAX_PLAYERS - 1
    } else {
        samurai - 1
    }]
}

/// ★ No more pieces than this at any moment, as many as the drawing was tried with: above it the arm or hand that has lain longest crumbles at once,
/// however short a time that is. Every list of pieces that has a fixed size has this one.
pub const CEILING: usize = 180;

// A night. Acts start at these seconds of play.
pub const NIGHT_LENGTH: f32 = 300.0;
pub const ACTS: [f32; 3] = [0.0, 80.0, 190.0];
/// Team score for the third lantern: five minutes and seven passages.
pub const NIGHT_SCORE: u32 = 3280;
/// Bonus passages wait until everybody has found their feet.
pub const NIGHT_OFFERS_FROM: f32 = 60.0;
/// The first walker, then the seconds from any arrival to the next single one in each act, and in the last stretch before the bell.
pub const NIGHT_FIRST: f32 = 2.0;
pub const NIGHT_GAPS: [f32; 4] = [14.3, 11.3, 10.6, 3.2];
pub const NIGHT_JITTER: f32 = 0.04;
/// Never longer than this between two arrivals from act 1 on, and never longer than this with nobody on their feet.
pub const NIGHT_QUIET: f32 = 11.8;
pub const NIGHT_BARE: f32 = 4.5;
/// With as many on their feet as there may be, somebody who is out of sight comes in again after this share of the gap.
pub const NIGHT_CHANCE: f32 = 0.4;
/// With this many on their feet, arrivals keep to the least they may be.
pub const NIGHT_BUSY: usize = 6;
/// ★ The share of Shufflers among those who come, the rest are Sprinters: three to two. The first act of a night has nobody else.
pub const SHUFFLERS: f32 = 0.6;
pub const NIGHT_WALKERS: [f32; 3] = [1.0, SHUFFLERS, SHUFFLERS];
/// Places kept by heads for the processions that have their moment: those that open an act of a night, and the one before the bell.
pub const ACT_PLACES: usize = 4;
/// The busiest stretch, at the end.
pub const NIGHT_RUSH: f32 = 25.0;
/// Just past the far corners of the picture (see the camera in sev-stage).
pub const STRAGGLER: f32 = 23.0;
/// With no room for another procession, this many of the last in a crowd turn back and go round, if nobody is this near them, and think
/// again if somebody comes this near. Looked at every so many ticks.
pub const TURN_BACK: usize = 4;
pub const TURN_FROM: f32 = 12.0;
pub const TURN_AGAIN: f32 = 8.0;
pub const TURN_LOOK: u32 = 24;
/// They make for another gate if that is this much further from everybody.
pub const TURN_BETTER: f32 = 6.0;
/// They hurry, this much faster than they walk.
pub const TURN_HASTE: f32 = 1.6;
/// Processions: when the first of each act and of the last stretch sets off. In between they come evenly, about this far apart.
pub const PARADE_FIRST: f32 = 4.0;
pub const PARADE_GAP: f32 = 27.0;
pub const PARADE_JITTER: f32 = 0.8;
/// How many walk in one, how many at least if there is no room for more, and the seconds between two of them.
pub const PARADE_SIZE: (u8, u8) = (4, 5);
pub const PARADE_LEAST: u8 = 3;
/// No place has longer ones than this.
pub const PARADE_MOST: usize = 5;
/// A long row only while there is room for this many more zombies.
pub const PARADE_SPARE: usize = 8;
/// The rest of a procession keeps to its gate until somebody is this near it.
pub const PARADE_MIN_DIST: f32 = 3.0;
pub const PARADE_STEP: f32 = 1.65;
/// This long before one is due, whoever carries a part keeps places for it.
pub const PARADE_SOON: f32 = 10.0;
/// How long singles wait for a procession: before it is due, and while it finds no room.
pub const PARADE_HOLD: (f32, f32) = (2.5, 2.5);
/// Alone: at most this many attackers at once in each act, and every gap between singles this much longer.
pub const ALONE_ATTACKERS: [u32; 3] = [2, 2, 3];
pub const ALONE_GAP: f32 = 1.25;

// Pieces finding each other again.
pub const MENDS: usize = 6;
/// Another couple is looked for every so many ticks.
pub const MEND_LOOK: u32 = 6;
/// They give up on each other after this many seconds, and turn on a samurai who comes this near.
pub const MEND_PATIENCE: f32 = 15.0;
/// Two who have given up on each other look for nobody else for this long, and for each other not for this much longer.
pub const MEND_REST: f32 = 6.0;
pub const MEND_GRUDGE: f32 = 30.0;
/// The way to a body is worked out again once it has moved this far.
pub const MEND_STRAY: f32 = 0.6;
pub const MEND_SHY: f32 = 2.5;
pub const MEND_REACH: f32 = 0.2;
pub const MEND_LYING: f32 = 0.3;
pub const MEND_TUMBLE: f32 = 0.4;

// Left alone, they put themselves together again.
/// A piece is left alone with no standing samurai this near and not hit for this long, and looks this far for another.
pub const ALONE_FROM: f32 = 9.0;
/// ★ While nobody at all is on their feet, two halves set off for each other from this far: else a place where every head is in stays bare for as long as
/// somebody stands in its middle. They break off at `REUNITE_SCARE` as ever.
pub const BARE_FROM: f32 = 6.0;
pub const UNHIT_FOR: f32 = 2.0;
pub const REUNITE_SEEK: f32 = 12.0;
/// A samurai this near breaks them up.
pub const REUNITE_SCARE: f32 = 5.0;
/// How fast walking legs turn on their way to a body.
pub const MEND_TURN: f32 = 5.0;

// Stalls.
pub const STALL_FALL: f32 = 0.45;
pub const STALL_DOWN: f32 = 9.0;
pub const STALL_RISE: f32 = 1.2;
pub const STALL_REST: f32 = 14.0;
/// How fast a piece under a landing stall is thrown clear, and how high it hops.
pub const STALL_SHOVE: f32 = 4.0;
pub const STALL_POP: f32 = 1.6;

// Coming in, and backing off to mend.
/// ★ With nobody come or got up for so long, though there is room on their feet, loose halves and legs near a samurai back off to mend, no more than so
/// many at a time.
pub const BACK_OFF_QUIET: f32 = 4.0;
pub const BACK_OFF: usize = 8;
/// They stop this far from everybody standing, a little beyond `ALONE_FROM`: nobody has to stand quite still for them to stay out of reach.
pub const BACK_OFF_TO: f32 = 10.0;
/// And not nearer than this to a wall, where there is room elsewhere.
pub const BACK_OFF_CLEAR: f32 = 1.0;
/// Who has not got on for so many seconds, at a corner or behind others, gives it up and fights on.
pub const BACK_OFF_PATIENCE: f32 = 3.0;
/// ★ So does whoever has been out of reach for so many seconds and is still in no couple. Torsos crawl.
pub const BACK_OFF_WAIT: f32 = 8.0;
pub const ARRIVE_TIME: f32 = 1.2;
pub const ARRIVE_MIN_DIST: f32 = 7.0;

// Zombies.
pub const SHUFFLER_SPEED: f32 = 1.7;
pub const SPRINTER_SPEED: f32 = 2.4;
pub const BOXER_SPEED: f32 = 2.0;
pub const HUGGER_SPEED: f32 = 1.9;
/// A hugger fetches loose pieces this near it, takes this long to pick one up, and no more than this many are at it at once. No more
/// than this many are ever on their feet, either.
pub const HUG_FETCH: f32 = 9.0;
pub const PICK_TIME: f32 = 0.5;
pub const HUGGERS: usize = 2;
/// It lets go of what it cannot catch up with, or not bring home, in this time.
pub const HUG_PATIENCE: f32 = 20.0;
/// How high an armful is held, and how far ahead.
pub const HOLD_HEIGHT: f32 = 0.9;
pub const CARRY_AHEAD: f32 = 0.5;
/// How fast it is moved there: quicker than its carrier walks and turns, or it would trail behind, and slow enough to be seen going round
/// a corner. Further off than this it slips out of its arms.
pub const CARRY_SPEED: f32 = 6.0;
pub const CARRY_REACH: f32 = 1.2;
/// It is put down on what it goes on to just as fast, and goes on once it is this near. Not there after so many seconds, for a wall in
/// between, it is let go of.
pub const CARRY_JOIN: f32 = 0.15;
pub const CARRY_DOWN: f32 = 1.0;
pub const DRAG_SPEED: f32 = 0.6;
pub const SPRINTER_DRAG_SPEED: f32 = 1.1;
pub const LEGS_SPEED: f32 = 2.0;
pub const BOXER_LEGS_SPEED: f32 = 2.6;
pub const LEGS_TURN_RATE: f32 = 1.3;
pub const ARM_HOP_SPEED: f32 = 1.6;
pub const SLEEVE_SPEED: f32 = 1.0;
pub const HAND_BURST_SPEED: f32 = 3.2;
pub const GLOVE_HOP_SPEED: f32 = 2.0;
pub const PALM_HOP_SPEED: f32 = 1.2;
pub const FINGERS_SPEED: f32 = 1.0;
pub const CLAMBER_MUL: f32 = 0.35;

pub const DASH_SPEED: f32 = 10.0;
pub const DASH_TIME: f32 = 1.2;
pub const DASH_RADIUS: f32 = 0.7;

/// Attackers per player: `TOKENS_BASE + seconds / TOKEN_PERIOD`, at most `TOKENS_MAX`.
pub const TOKENS_BASE: u32 = 2;
pub const TOKEN_PERIOD: u32 = 90;
pub const TOKENS_MAX: u32 = 4;
/// With three or four samurai, at most this many attackers in all.
pub const MOB_ATTACKERS: u32 = 10;

// Navigation.
pub const NAV_CELL: f32 = 0.5;
pub const NAV_REFRESH: u32 = 12;

// Passages and director.
pub const OFFER_PERIOD_TICKS: u32 = 20 * 60;
pub const OFFER_TIME: f32 = 10.0;
pub const OFFER_HAZARD_RADIUS: f32 = 3.0;
pub const OFFER_MAX_HAZARDS: usize = 3;
pub const DECIDE_TICKS: u32 = 15 * 60;
pub const REPEAT_BLOCK_TICKS: u32 = 30 * 60;
/// Arrival gap in seconds is `max(GAP_MIN, GAP_START - seconds / GAP_RAMP)`.
pub const GAP_START: f32 = 6.5;
pub const GAP_MIN: f32 = 2.2;
pub const GAP_RAMP: f32 = 45.0;

// Ground radius of each shape.
pub const RADIUS_BODY: f32 = 0.4;
pub const RADIUS_LEGS: f32 = 0.35;
pub const RADIUS_LEG: f32 = 0.25;
pub const RADIUS_ARM: f32 = 0.3;
pub const RADIUS_SLEEVE: f32 = 0.28;
pub const RADIUS_HAND: f32 = 0.22;
pub const RADIUS_SMALL: f32 = 0.18;

// Hops, bursts and pauses, in seconds.
pub const ARM_HOP_PERIOD: f32 = 0.8;
pub const SLEEVE_HOP_PERIOD: f32 = 1.0;
pub const GLOVE_HOP_PERIOD: f32 = 0.9;
pub const HAND_PERIOD: f32 = 1.2;
pub const HAND_BURST: f32 = 0.7;
pub const PALM_PERIOD: f32 = 2.6;
pub const PALM_BURST: f32 = 0.35;

/// Slack added round every footprint in the hit test, for the samurai's own feet.
pub const HIT_PAD: f32 = 0.2;
/// An arc attack catches anyone this close, whatever the angle.
pub const POINT_BLANK: f32 = 0.45;

// Footprints: arcs are (radius, half angle), lanes (length, half width).
pub const SWAT_ARC: (f32, f32) = (1.5, 1.3);
pub const BOXER_SWAT_ARC: (f32, f32) = (1.9, 1.3);
pub const JAB_LANE: (f32, f32) = (2.4, 0.5);
pub const HEADBUTT_LANE: (f32, f32) = (1.4, 0.45);
pub const KICK_ARC: (f32, f32) = (1.1, 1.0);
pub const CHARGE_HALF_WIDTH: f32 = 0.5;
pub const ARM_ARC: (f32, f32) = (1.2, 1.4);
pub const BOXER_ARM_LANE: (f32, f32) = (1.8, 0.45);
pub const GLOVE_LANE: (f32, f32) = (1.6, 0.4);
pub const TRIP_ARC: (f32, f32) = (0.8, 1.6);
pub const GRAB_ARC: (f32, f32) = (0.8, 1.6);
pub const MOUSETRAP_RADIUS: f32 = 1.2;
pub const SPRING_LANE: (f32, f32) = (2.5, 0.35);
pub const HUG_LANE: (f32, f32) = (1.9, 0.3);
pub const THUMP_RADIUS: f32 = 1.7;

/// Timing of one attack. `travel` is how far the piece moves while striking, `range` how near it must be to start.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub wind: f32,
    pub active: f32,
    pub recover: f32,
    pub travel: f32,
    pub range: f32,
}

const fn timing(wind: f32, active: f32, recover: f32, travel: f32, range: f32) -> Timing {
    Timing { wind, active, recover, travel, range }
}

pub const SWAT: Timing = timing(0.70, 0.15, 0.5, 0.0, 1.35);
pub const DASH: Timing = timing(0.90, DASH_TIME, 0.8, DASH_SPEED * DASH_TIME, 9.0);
pub const JAB: Timing = timing(0.80, 0.2, 0.55, 1.4, 2.2);
pub const HEADBUTT: Timing = timing(0.60, 0.25, 0.6, 1.0, 1.2);
pub const UPPER_SWAT: Timing = timing(0.65, 0.15, 0.6, 0.0, 1.35);
pub const BOXER_UPPER_SWAT: Timing = timing(0.65, 0.15, 0.6, 0.0, 1.7);
/// Sprinter legs charge from further than this and kick from nearer.
pub const LEG_CHARGE_MIN: f32 = 1.6;
pub const KICK: Timing = timing(0.50, 0.15, 0.6, 0.0, 1.0);
pub const ARM_SWING: Timing = timing(0.55, 0.15, 0.7, 0.0, 1.05);
pub const BOXER_ARM_PUNCH: Timing = timing(0.60, 0.2, 0.7, 1.2, 1.6);
pub const TRIP: Timing = timing(0.45, 0.15, 0.9, 0.0, 0.7);
pub const ANKLE_GRAB: Timing = timing(0.45, 0.15, 0.9, 0.0, 0.7);
pub const GLOVE_PUNCH: Timing = timing(0.60, 0.2, 0.8, 1.1, 1.45);
pub const MOUSETRAP: Timing = timing(0.50, 0.12, 1.2, 0.0, 1.2);
pub const SPRING: Timing = timing(0.50, 0.35, 1.0, 2.5, 2.3);
pub const HUG: Timing = timing(0.85, 0.2, 0.7, 1.0, 1.7);

/// The most ticks by which an attack will wind up longer for a player who sees it late: see `Sim::set_late`.
pub const LATE_MOST: u8 = 12;
/// ★ It counts for whoever is no further than this from where the attack will hurt.
pub const LATE_REACH: f32 = 1.5;

/// How much longer an attack winds up for whoever sees it late. See `docs/network-fairness-need.md`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pace {
    /// By as much as they see it late, whatever the attack: [`LATE_MOST`] at the most, settled in its first tick.
    Flat,
    /// The same, but up to so many for an ankle grab and a sleeve's trip. Only there to compare with.
    FlatShort(u32),
    /// Only by as much as is missing from [`NEED`].
    Needed(Patience),
}

/// What an attack waits for, and for how long. All in ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Patience {
    /// The most that is added to an attack.
    pub most: u32,
    /// The most that is added to an ankle grab or a sleeve's trip, which wind up for less time than any other.
    pub most_short: u32,
    /// Nobody is taken to see an attack later than this, whatever their phone says. An attack that leaves even them enough time is never longer.
    pub latest: u32,
    /// While somebody has not yet seen this very attack, it goes on waiting for them. Otherwise it only goes by how late they usually are.
    pub until_seen: bool,
    /// So is whoever comes within its reach only once it has begun.
    pub comers: bool,
    /// It begins with so many tenths of how much later than usual they often see things.
    pub spare: u32,
}

impl Pace {
    /// What is proposed. 17 at the most as before, and 24 for a grab and a sleeve's trip alone. Counting nobody as later than 26 costs no link its fairness
    /// and leaves a cheat less to gain; half of the unevenness to spare settles most waits before the attack is first seen.
    pub const PROPOSED: Patience = Patience { most_short: 24, latest: 26, comers: true, spare: 5, ..Pace::FIRST };
    /// What was proposed first: up to 17 for any attack, however late somebody claims to see it.
    pub const FIRST: Patience = Patience {
        most: 17,
        most_short: 17,
        latest: u32::MAX,
        until_seen: true,
        comers: false,
        spare: 0,
    };
}

/// What a run begins with.
pub const PACE: Pace = Pace::Flat;
/// Ticks from the first in which the host uses an input of somebody who has seen the attack to the strike: 19.8 are the 330 ms to answer it, 3 go by until
/// a jump is high enough, one until their screen shows it, and one because a thumb goes down between two ticks.
pub const NEED: u32 = 25;

// Pairs of legs come apart, and a Sprinter's loose legs run crooked. ★ is a first guess: it may be changed once it is measured.
/// A crooked charge is off by up to this much to either side, and never tracks anybody.
pub const CROOKED_OFF: f32 = 22.5 * PI / 180.0;
/// A pair of legs runs as fast and as far as a whole Sprinter, and sets off from as far away.
pub const CROOKED_CHARGE: Timing = timing(0.90, DASH_TIME, 0.9, DASH_SPEED * DASH_TIME, 9.0);
/// A single one crouches, leaps, tumbles and lies there. ★ all but the way it goes.
pub const HOP_LENGTH: f32 = 5.0;
pub const HOP_SPEED: f32 = 9.0;
pub const HOP_HALF_WIDTH: f32 = 0.4;
pub const HOP: Timing = timing(1.0, HOP_LENGTH / HOP_SPEED, 2.0, HOP_LENGTH, 5.0);
/// ★ Whatever a blow cannot cut is knocked this far and then lies for so long, so that a blow always clears the ground. A hard one goes further.
pub const KNOCK_AWAY: f32 = 6.2;
pub const KNOCK_LIES: f32 = 1.5;
/// Not to within this of another samurai who stands, if there is a choice.
pub const KNOCK_CLEAR: f32 = 3.0;
/// So many ways are tried for one with nothing hard in it.
pub const KNOCK_WAYS: i32 = 24;
/// ★ At least this long from the end of one leap to the beginning of the next.
pub const HOP_REST: f32 = 4.0;
/// ★ A Shuffler's single leg falls over every so many seconds, and lies for so long.
pub const LEG_FALLS: (f32, f32) = (4.0, 6.0);
pub const LEG_LIES: f32 = 1.2;
/// For somebody alone: see [`Many`].
pub const TRYOUT_WHOLES: usize = MANY[0].wholes;
pub const TRYOUT_ZOMBIES: usize = MANY[0].zombies;
pub const TRYOUT_SMALL: usize = MANY[0].small;
pub const HOME_ABOVE: usize = MANY[0].above;
/// ★ Whatever a cut has gone through stays where it is for so long: it neither leaves nor crumbles.
pub const HOME_REST: f32 = 2.0;
/// ★ How fast it runs, and how clear it keeps of the samurai where there is room.
pub const HOME_SPEED: f32 = 6.0;
pub const HOME_BERTH: f32 = 3.0;
/// Not there after so long, it looks for another home, and does not think of this one again for as long.
pub const HOME_PATIENCE: f32 = 12.0;
/// The way is worked out again once the samurai has moved this far. So many ways are tried for one that keeps clear. How soon it is at full speed.
pub const HOME_STRAY: f32 = 1.0;
pub const HOME_TURNS: i32 = 24;
pub const HOME_NIMBLE: f32 = 15.0;
/// What crumbles lies further than this from the samurai, if anything does.
pub const CRUMBLE_CLEAR: f32 = 3.0;
/// ★ Who comes first to somebody alone in endless, and from when the others come at the usual pace: this much slower until two minutes are over.
pub const GENTLE_OPENING: [(f32, ZombieKind); 4] =
    [(2.0, ZombieKind::Shuffler), (9.0, ZombieKind::Sprinter), (17.5, ZombieKind::Shuffler), (26.0, ZombieKind::Sprinter)];
pub const GENTLE_STEADY_FROM: f32 = 33.0;
pub const GENTLE: f32 = 120.0;
pub const GENTLE_GAP: f32 = 1.5;
/// ★ Whoever is whole and this near has a turn to attack kept free by loose parts.
pub const TURN_KEPT: f32 = 3.0;
/// ★ With nobody on their feet for so long in endless the next one comes at once.
pub const ENDLESS_BARE: f32 = 8.0;
/// ★ Single legs: how fast they hop about, and how a Shuffler's trips somebody up.
pub const LEG_SPEED: f32 = 1.0;
pub const SPRINTER_LEG_SPEED: f32 = 1.2;
pub const LEG_HOP_PERIOD: f32 = 0.7;
pub const LEG_TRIP: Timing = timing(0.60, 0.15, 0.9, 0.0, 1.0);

// The Rammer. ★ is a first guess: each may be changed once, when it is measured.
/// ★ How fast it walks; how fast its torso drags itself with an arm and without; and the pace of its other loose parts against a Shuffler's.
pub const RAMMER_SPEED: f32 = 1.4;
pub const RAMMER_DRAG: (f32, f32) = (0.7, 0.4);
pub const RAMMER_LOOSE: f32 = 0.8;
/// ★ The run: from how near and how far (`range`), how fast, how far (`travel`). How long it takes hangs on the way. It turns with the samurai for the
/// first part of the wind-up; from then on its line stands.
pub const RAM: Timing = timing(1.4, 0.0, 1.6, 11.0, 11.0);
pub const RAM_FROM: f32 = 4.0;
pub const RAM_SPEED: f32 = 7.0;
pub const RAM_TURNS: f32 = 0.9;
/// ★ How wide it is as it runs: with a samurai's own width, 0.9 m to either side.
pub const RAM_GIRTH: f32 = 0.55;
/// ★ How long it stands bent over after running into something hard.
pub const RAM_STUNNED: f32 = 2.2;
/// ★ The run of its pair of legs.
pub const LEG_RAM: Timing = timing(1.0, 0.0, 1.5, 6.0, 6.0);
pub const LEG_RAM_SPEED: f32 = 5.0;
pub const LEG_RAM_GIRTH: f32 = 0.45;
/// ★ What it runs into: how far loose parts fly, how far whole ones are knocked, and how many of both in one run, or in one of the legs'.
pub const RAM_FLINGS: f32 = 4.0;
pub const RAM_KNOCKS: f32 = 1.5;
pub const RAM_MOST: u8 = 12;
pub const LEG_RAM_MOST: u8 = 6;
/// Whoever it hits comes to stand so far beside its line.
pub const RAM_ASIDE: f32 = 0.15;
/// What is higher than this it passes under. How long whatever was flung is in the air and lies.
pub const RAM_HEIGHT: f32 = 1.5;
pub const FLUNG_TUMBLE: f32 = 1.0;
/// ★ The slam: from how near, the circle, and how far it throws. The 0.2 s in which the fists stay down belong to the 1.5 s of nothing.
pub const SLAM: Timing = timing(1.2, 0.2, 1.3, 0.0, 2.0);
pub const SLAM_RADIUS: f32 = 2.5;
pub const SLAM_FLINGS: f32 = 3.0;
/// ★ What flies pushes a samurai so far, so fast, and no more often than this. Slower than `FLYING` it does not fly any more.
pub const SHOVE: f32 = 0.6;
pub const SHOVE_SPEED: f32 = 4.0;
pub const SHOVE_REST: f32 = 0.5;
pub const FLYING: f32 = 1.0;
/// ★ When the first one comes, and what share of those who come are Rammers from then on, however many samurai there are.
pub const RAMMER_FIRST: (f32, f32) = (35.0, 45.0);
pub const RAMMER_SHARE: f32 = 1.0 / 7.0;

// The Lobber. ★ is a first guess: each may be changed once, when it is measured.
/// It goes for the nearest arm or hand this near, whole and as a torso with an arm. ★ How long it takes to pick one up, and how soon it has had enough of
/// going after it.
pub const LOB_FETCH: (f32, f32) = (9.0, 4.0);
pub const LOB_PICK: f32 = 0.4;
pub const LOB_PATIENCE: f32 = 12.0;
/// ★ The throw: how long it winds up, how long the arm follows through and how long it gets over that, and from how far at the most.
pub const THROW: Timing = timing(1.2, 0.2, 0.9, 0.0, 9.0);
/// ★ And from how near. Nearer than this it steps back with its load for so long, and then lets go of it and thinks of nothing but its swat for a while.
pub const THROW_FROM: f32 = 3.0;
pub const LOB_BACK: f32 = 2.0;
pub const LOB_SWATS: f32 = 3.0;
/// ★ With its load it comes no nearer than this by itself.
pub const LOB_NEAR: f32 = 6.0;
/// ★ The circle, how long the way through the air takes, how high it goes, and how long what has come down tumbles.
pub const THROW_RADIUS: f32 = 0.9;
pub const THROW_AIR: f32 = 0.7;
pub const THROW_TOP: f32 = 3.0;
pub const THROW_LIES: f32 = 0.6;
/// ★ Nobody who could hold the samurai up is this near them as it winds up, and it throws no more often than this.
pub const THROW_CLEAR: f32 = 1.5;
pub const THROW_REST: f32 = 5.0;
/// ★ By the number of samurai: so many with a load at once, so many on their feet, and so many circles, from the wind-up until what was thrown is down.
pub const LOBBERS: [usize; MAX_PLAYERS] = [1, 2, 2, 2];
pub const LOBBERS_MOST: usize = 2;
/// ★ When the first one comes, and what share of those who come are Lobbers from then on.
pub const LOBBER_FIRST: (f32, f32) = (60.0, 75.0);
pub const LOBBER_SHARE: f32 = 1.0 / 8.0;

// Director.
pub const OPENING_RUN: [f32; 4] = [2.0, 11.0, 22.0, 35.0];
pub const OPENING_FIXED: [f32; 4] = [1.0, 10.0, 22.0, 35.0];
pub const OPENING_JITTER: f32 = 0.8;
pub const STEADY_FROM_RUN: f32 = 40.0;
pub const STEADY_FROM_FIXED: f32 = 45.0;
pub const BATCHES_AFTER: f32 = 120.0;
pub const BATCH_MAX: u8 = 3;
pub const GAP_JITTER: f32 = 0.15;
/// "On the outer loop": running at least this fast, beyond `Arena::outer`.
pub const OUTER_SPEED: f32 = 4.0;
pub const OUTER_SHARE: f32 = 0.7;
pub const NARROW_SHARE: f32 = 0.5;
pub const SPLIT_UP: f32 = 16.0;
pub const INTERCEPT_AHEAD: f32 = 14.0;

// The Snow Bell's ring, and the rest after it.
pub const BELL_SPEED: f32 = 14.0;
pub const BELL_REACH: f32 = 26.0;
pub const BELL_REST: f32 = 22.0;

// Bathhouse steam, in seconds: from when, how long each quarter has it, and how long it takes to thicken.
pub const STEAM_FROM: f32 = 20.0;
pub const STEAM_HOLD: f32 = 10.0;
pub const STEAM_THICKEN: f32 = 2.0;

// Night Train tunnels: from when, how often early and late, the horn's warning and the beam's speed.
pub const TUNNEL_FROM: f32 = 30.0;
pub const TUNNEL_EVERY: (f32, f32) = (24.0, 18.0);
pub const TUNNEL_WARNING: f32 = 2.5;
pub const BEAM_SPEED: f32 = 14.0;

/// The numbers of a night that may differ by place.
#[derive(Clone, Copy, Debug)]
pub struct NightTune {
    /// Seconds between singles: the three acts, then the last stretch.
    pub gaps: [f32; 4],
    /// The share of Shufflers in each act; the rest are Sprinters.
    pub walkers: [f32; 3],
    pub parade_size: (u8, u8),
    pub parade_gap: f32,
    /// Who walks among the shufflers of a procession, with one to four samurai, in each act.
    pub parade_with: [[&'static [ZombieKind]; 3]; MAX_PLAYERS],
    /// The team score that earns the third lantern.
    pub score: u32,
    /// With three and with four samurai: the gaps between singles are multiplied by these.
    pub crowd_gap: [f32; 2],
}

pub const fn night(place: Place) -> NightTune {
    // Sprinters are what a night's difficulty hangs on more than on anything else.
    const NONE: &[ZombieKind] = &[];
    const ONE: &[ZombieKind] = &[ZombieKind::Sprinter];
    const TWO: &[ZombieKind] = &[ZombieKind::Sprinter; 2];
    const THREE: &[ZombieKind] = &[ZombieKind::Sprinter; 3];
    const FAIR: NightTune = NightTune {
        gaps: NIGHT_GAPS,
        walkers: NIGHT_WALKERS,
        parade_size: PARADE_SIZE,
        parade_gap: PARADE_GAP,
        parade_with: [[NONE, NONE, THREE], [NONE, ONE, ONE], [NONE, ONE, TWO], [NONE, ONE, THREE]],
        score: NIGHT_SCORE,
        crowd_gap: [1.0, 1.0],
    };
    const BATH: NightTune =
        NightTune { parade_with: [[NONE, NONE, THREE], [NONE, ONE, TWO], [NONE, TWO, TWO], [NONE, THREE, THREE]], ..FAIR };
    match place {
        Place::Bath => BATH,
        Place::Fair | Place::Train | Place::Snow => FAIR,
    }
}
