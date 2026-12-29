//! The public state of a run. Everything here is plain data: the host steps it, the network copies it, the stage draws it.

use glam::Vec2;
use serde::{Deserialize, Serialize};

pub const TICK_HZ: u32 = 60;
pub const DT: f32 = 1.0 / TICK_HZ as f32;
pub const MAX_PLAYERS: usize = 4;
pub const MAX_STALLS: usize = 4;

pub type PieceId = u32;

/// Where a run is played. The layouts are in `assets/`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
pub enum Place {
    #[default]
    Fair,
    Bath,
    Train,
    Snow,
}

impl Place {
    pub const ALL: [Place; 4] = [Place::Fair, Place::Bath, Place::Train, Place::Snow];

    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Which body parts a piece still contains. Masks of one origin are disjoint and sum to [`Parts::ALL`], always.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
pub struct Parts(pub u16);

impl Parts {
    pub const HEAD_TORSO: Parts = Parts(1);
    pub const LEGS: Parts = Parts(1 << 1);
    /// Upper arm and forearm.
    pub const ARM_L: Parts = Parts(1 << 2);
    pub const ARM_R: Parts = Parts(1 << 3);
    pub const PALM_L: Parts = Parts(1 << 4);
    pub const PALM_R: Parts = Parts(1 << 5);
    pub const FINGERS_L: Parts = Parts(1 << 6);
    pub const FINGERS_R: Parts = Parts(1 << 7);
    /// All of a whole zombie.
    pub const ALL: Parts = Parts(0xff);
    /// One leg of a pair cut in two. A piece that has both is written as [`Parts::LEGS`], always: see [`Parts::tidy`].
    pub const LEG_L: Parts = Parts(1 << 8);
    pub const LEG_R: Parts = Parts(1 << 9);

    pub const fn has(self, p: Parts) -> bool {
        self.0 & p.0 == p.0
    }
    pub const fn any(self, p: Parts) -> bool {
        self.0 & p.0 != 0
    }
    pub const fn with(self, p: Parts) -> Parts {
        Parts(self.0 | p.0)
    }
    pub const fn without(self, p: Parts) -> Parts {
        Parts(self.0 & !p.0)
    }
    /// The same parts as they are always written: two single legs are a pair.
    pub const fn tidy(self) -> Parts {
        let both = Parts::LEG_L.with(Parts::LEG_R);
        if self.has(both) {
            self.without(both).with(Parts::LEGS)
        } else {
            self
        }
    }
    /// With a pair of legs counted as the two that it is: to compare parts, never to keep them.
    pub const fn singly(self) -> Parts {
        if self.has(Parts::LEGS) {
            self.without(Parts::LEGS).with(Parts::LEG_L).with(Parts::LEG_R)
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum ZombieKind {
    Shuffler,
    Sprinter,
    Boxer,
    Hugger,
    Drummer,
    /// The biggest there is: see `ram.rs`.
    Rammer,
    /// Named ahead of its rules: it comes in no mode, is ruled as a Shuffler and drawn with the Hugger's body.
    Stitcher,
    /// Picks up arms and hands that lie about and throws them: see `lob.rs`.
    Lobber,
}

/// What a piece currently is. Derived from its mask, stored for convenience.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum Shape {
    Whole,
    Upper,
    Legs,
    /// Upper arm, forearm and whatever remains of the hand.
    Arm,
    /// An arm with no hand.
    Sleeve,
    /// Palm with fingers. For a boxer this is the glove and never splits further.
    Hand,
    Palm,
    Fingers,
    /// One leg.
    Leg,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum Seam {
    Waist,
    Shoulder(Side),
    Wrist(Side),
    Fingers(Side),
    /// Between the two legs of a loose pair.
    Hips,
}

/// Relative to the samurai's body: Left ends at the samurai's left.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum Swing {
    Left,
    Right,
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Action {
    Slash(Swing),
    Spin {
        clockwise: bool,
    },
    Jump,
    Roll,
    /// Only does something while down.
    Ping,
}

/// One tick of intent. `action_num` rises by one per new action; a number already seen is ignored.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerInput {
    /// World-space direction on the ground (x, z), length at most 1.
    pub mv: Vec2,
    pub action: Option<Action>,
    pub action_num: u32,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Stance {
    Free,
    /// `t` seconds since the action began, `centre` the world yaw at the middle of the arc.
    Slash {
        swing: Swing,
        t: f32,
        centre: f32,
    },
    Spin {
        clockwise: bool,
        t: f32,
        start: f32,
    },
    Jump {
        t: f32,
    },
    Roll {
        t: f32,
        yaw: f32,
    },
    Stumble {
        t: f32,
    },
    Down {
        t: f32,
    },
    /// Being pulled up; harmless flourish after a rescue.
    Rising {
        t: f32,
    },
    /// Their phone is missing from a run of three or four: kneeling, out of everybody's way. `t` counts up to
    /// [`crate::tune::AWAY_TIME`], and then the seat is out.
    Away {
        t: f32,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Samurai {
    pub pos: Vec2,
    pub y: f32,
    pub vel: Vec2,
    pub vy: f32,
    /// Visible facing.
    pub yaw: f32,
    pub stance: Stance,
    pub balance: u8,
    /// Seconds of protection left.
    pub shield: f32,
    /// Rescue ring, 0 to 1, stored on the fallen player.
    pub rescue: f32,
    pub last_action_num: u32,
    pub buffered: Option<Action>,
    /// False while this player's phone is missing.
    pub connected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum Band {
    Low,
    High,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub enum AttackKind {
    Swat,
    Dash,
    Jab,
    Headbutt,
    Kick,
    LegCharge,
    ArmSwing,
    GlovePunch,
    Trip,
    AnkleGrab,
    Mousetrap,
    Spring,
    Hug,
    Thump,
    /// A single Sprinter leg's leap along a crooked line.
    Hop,
    /// A Rammer's run, or that of its legs, straight down its line and through whatever lies there.
    Ram,
    /// A Rammer's torso brings its fists down: everybody in the circle.
    Slam,
    /// A Lobber throws an arm or a hand at the circle: whoever is in it as that comes down.
    Throw,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Mind {
    /// Climbing in through a gate. Harmless and cannot be cut.
    Arrive {
        t: f32,
    },
    Roam,
    /// Harmless: thrown by a cut or a bat. `total` is how long it lasts.
    Tumble {
        t: f32,
        total: f32,
    },
    /// Tripped over but whole.
    Tripped {
        t: f32,
        total: f32,
    },
    WindUp {
        attack: AttackKind,
        t: f32,
        total: f32,
    },
    Strike {
        attack: AttackKind,
        t: f32,
        total: f32,
    },
    Recover {
        t: f32,
        total: f32,
    },
    /// Carried by a hugger or a Lobber. Harmless.
    Held {
        by: PieceId,
    },
    /// A drummer keeping time.
    Drum {
        t: f32,
    },
    /// In the water or over the side, on its way back.
    Away {
        t: f32,
        total: f32,
    },
    /// Thrown by a Lobber, on its way through the air to the middle of its circle: see `lob::arc`. Nothing touches it, and it touches nobody before it is
    /// down.
    Thrown {
        t: f32,
        total: f32,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Piece {
    pub id: PieceId,
    /// The zombie this piece belongs to: the one it came from, until a stranger takes it and gives one of the same sort in exchange. The
    /// parts of one origin always make one whole.
    pub origin: PieceId,
    pub kind: ZombieKind,
    /// The kind of its legs. Without both a torso and a leg it is `kind`: see [`Piece::settle`]. Not sent.
    pub legs: ZombieKind,
    pub shape: Shape,
    pub parts: Parts,
    pub pos: Vec2,
    pub y: f32,
    pub vel: Vec2,
    pub vy: f32,
    pub yaw: f32,
    pub mind: Mind,
    /// Locked attack heading while in WindUp or Strike.
    pub aim: f32,
    /// Player index being chased.
    pub target: u8,
    /// Per-piece random phase, 0 to 1: for animation variety.
    pub phase: f32,
    /// Id of the swing that created it (host only, not sent).
    pub born_swing: u32,
    /// Free slots for AI bookkeeping (host only, not sent).
    pub timer: f32,
    pub timer2: f32,
    /// Whether the rules have it on its way home, as of the end of the last step. Not sent.
    pub homeward: bool,
}

impl Piece {
    /// To be called when parts are taken off or joined: only a body with legs can have legs of another kind than its own.
    pub fn settle(&mut self) {
        let legs = Parts::LEGS.with(Parts::LEG_L).with(Parts::LEG_R);
        if !(self.parts.has(Parts::HEAD_TORSO) && self.parts.any(legs)) {
            self.legs = self.kind;
        }
    }
}

/// The way of a charge as it is announced on the floor.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Way {
    /// Who will run it, or is running it.
    pub piece: PieceId,
    /// Its start, its bends and its end; the first `count` are in use.
    pub points: [Vec2; 5],
    pub count: u8,
    /// Half its width.
    pub half: f32,
    /// The tick in which whoever runs it is at the start and strikes. `n` ticks later they are `n / ticks` of its length further on.
    pub from: u32,
    /// In how many ticks it is run.
    pub ticks: u16,
}

/// A circle as it is announced on the floor: where fists come down, or what a Lobber throws.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Circle {
    /// Whose it is: the torso that slams, or the arm or hand that is thrown, from the first tick of the wind-up until that is down.
    pub piece: PieceId,
    /// Its middle.
    pub at: Vec2,
    pub radius: f32,
    /// The tick in which it lands.
    pub lands: u32,
}

/// The floor shape of an attack, for telegraphs and hit tests alike: what you see is what hits.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Footprint {
    /// Sector around the piece.
    Arc {
        radius: f32,
        half_angle: f32,
    },
    /// Strip starting at the piece along `aim`.
    Lane {
        length: f32,
        half_width: f32,
    },
    Circle {
        radius: f32,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct PassageOffer {
    /// Index into `Arena::passages`.
    pub passage: u8,
    /// True when the marked entrance is the `max` end of the axis.
    pub from_max: bool,
    pub left: f32,
    /// Per player: 0 not entered, 1 inside from the entrance, 2 crossed.
    pub progress: [u8; MAX_PLAYERS],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Score {
    pub ticks: u32,
    pub passages: u32,
}

impl Score {
    pub fn seconds(self) -> u32 {
        self.ticks / TICK_HZ
    }
    pub fn total(self, passages_count: bool) -> u32 {
        // What a host tells may be any number.
        let passages = if passages_count { self.passages } else { 0 };
        passages.saturating_mul(40).saturating_add(10 * self.seconds())
    }
}

/// Who landed the last blow, for the results line.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct FinalBlow {
    pub player: u8,
    pub kind: ZombieKind,
    pub shape: Shape,
    pub attack: AttackKind,
}

/// How a run ended.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum End {
    /// Nobody left standing.
    Fell(FinalBlow),
    /// The night's bell rang with somebody still up.
    Bell,
}

/// One of the stalls in `Arena::stalls`.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Stall {
    /// Standing. It can be cut once `rest` has run down to zero.
    Up { rest: f32 },
    /// On its way down: harmless, blocks nothing yet.
    Falling { t: f32 },
    /// Across the gap for `left` more seconds.
    Down { left: f32 },
    /// The crowd is heaving it back up. It no longer blocks.
    Rising { t: f32 },
}

impl Default for Stall {
    fn default() -> Stall {
        Stall::Up { rest: 0.0 }
    }
}

impl Stall {
    /// The same stall one tick on, if nobody cuts it. A guest runs it too, so that it knows when the ground under its samurai will change.
    pub fn next(self) -> Stall {
        use crate::tune::*;
        // Every time here is a whole number of ticks: half a tick of slack makes host and guest change on the same one.
        const SLACK: f32 = DT * 0.5;
        match self {
            Stall::Up { rest } => Stall::Up { rest: if rest > DT + SLACK { rest - DT } else { 0.0 } },
            Stall::Falling { t } if t + DT >= STALL_FALL - SLACK => Stall::Down { left: STALL_DOWN },
            Stall::Falling { t } => Stall::Falling { t: t + DT },
            Stall::Down { left } if left <= DT + SLACK => Stall::Rising { t: 0.0 },
            Stall::Down { left } => Stall::Down { left: left - DT },
            Stall::Rising { t } if t + DT >= STALL_RISE - SLACK => Stall::Up { rest: STALL_REST },
            Stall::Rising { t } => Stall::Rising { t: t + DT },
        }
    }
}

/// The bell of the Snow Bell. Everywhere else it rests.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Bell {
    /// It can be rung once `rest` has run down to zero.
    Rest { rest: f32 },
    /// Its ring is running outwards.
    Ring { t: f32 },
}

impl Default for Bell {
    fn default() -> Bell {
        Bell::Rest { rest: 0.0 }
    }
}

impl Bell {
    /// The same bell one tick on, if nobody strikes it. A guest runs it too.
    pub fn next(self) -> Bell {
        use crate::tune::*;
        const SLACK: f32 = DT * 0.5;
        match self {
            Bell::Rest { rest } => Bell::Rest { rest: if rest > DT + SLACK { rest - DT } else { 0.0 } },
            Bell::Ring { t } if t + DT >= BELL_REACH / BELL_SPEED - SLACK => Bell::Rest { rest: BELL_REST },
            Bell::Ring { t } => Bell::Ring { t: t + DT },
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct World {
    pub tick: u32,
    pub players: Vec<Samurai>,
    pub pieces: Vec<Piece>,
    pub offer: Option<PassageOffer>,
    pub score: Score,
    /// In step with `Arena::stalls`; spare ones stay `Up`.
    pub stalls: [Stall; MAX_STALLS],
    /// Times anybody has been pulled up this run.
    pub rescues: u8,
    pub over: Option<End>,
    /// From the run's config. Not in snapshots: a guest fills it in.
    pub place: Place,
    pub bell: Bell,
    /// The ways of charges, hops and runs, from the first tick of the wind-up until they are over. In the order of the pieces. As long as a Rammer turns,
    /// its way turns with it.
    pub ways: Vec<Way>,
    /// The circles in which fists will come down, for as long, and those of what is thrown, until it is down.
    pub circles: Vec<Circle>,
    /// Where they announced it, of whoever winds up without either of those and has been pushed or shouldered off that place since.
    pub places: Vec<(PieceId, Vec2)>,
}

impl World {
    /// Bit per stall lying across its gap, for [`crate::arena::Ground`].
    pub fn fallen_stalls(&self) -> u8 {
        fallen(&self.stalls)
    }

    /// What is solid right now, and where and when.
    pub fn ground(&self) -> crate::Ground<'static> {
        crate::Ground { arena: crate::Arena::of(self.place), fallen: self.fallen_stalls(), place: self.place, ticks: self.score.ticks }
    }
}

/// Bit per stall lying across its gap.
pub fn fallen(stalls: &[Stall]) -> u8 {
    stalls.iter().enumerate().filter(|(_, s)| matches!(s, Stall::Down { .. })).fold(0, |m, (i, _)| m | 1 << i)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Response {
    SprinterAhead,
    BoxerAtEdge,
    LaneSprinter,
    WalkersBothWays,
    Mercy,
}

/// Things that happened this tick. Decoration only: state never depends on a guest seeing them.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Event {
    SwingStart {
        player: u8,
        action: Action,
        centre: f32,
    },
    /// `kept` keeps its id; `loose` is new. `at` is the seam in world space, `dir` where the loose part flies.
    Cut {
        player: u8,
        seam: Seam,
        kind: ZombieKind,
        kept: PieceId,
        loose: PieceId,
        #[serde(with = "hundredths")]
        at: [f32; 3],
        #[serde(with = "hundredths")]
        dir: Vec2,
    },
    Bat {
        player: u8,
        piece: PieceId,
        #[serde(with = "hundredths")]
        at: [f32; 3],
        #[serde(with = "hundredths")]
        dir: Vec2,
    },
    Whiff {
        player: u8,
    },
    Jump {
        player: u8,
    },
    Land {
        player: u8,
    },
    Roll {
        player: u8,
    },
    /// Caught their feet on a low obstacle.
    Snag {
        player: u8,
        barrier: u8,
    },
    WindUp {
        piece: PieceId,
        attack: AttackKind,
    },
    Strike {
        piece: PieceId,
        attack: AttackKind,
    },
    /// An attack that would have hit was jumped, rolled or absorbed by the shield.
    Dodge {
        player: u8,
        piece: PieceId,
    },
    Hurt {
        player: u8,
        piece: PieceId,
        balance: u8,
    },
    Tripped {
        player: u8,
        piece: PieceId,
    },
    Down {
        player: u8,
    },
    Ping {
        player: u8,
    },
    RescueStart {
        fallen: u8,
        by: u8,
    },
    RescueBroken {
        fallen: u8,
    },
    Rescued {
        fallen: u8,
        by: u8,
    },
    Arrive {
        piece: PieceId,
        kind: ZombieKind,
        spawn: u8,
    },
    OfferOpen {
        passage: u8,
        from_max: bool,
    },
    OfferEnter {
        player: u8,
    },
    OfferCross {
        player: u8,
    },
    OfferDone {
        passage: u8,
    },
    OfferClose {
        passage: u8,
    },
    Director(Response),
    /// `player` cut the stall's post. It lands `tune::STALL_FALL` later.
    StallCut {
        player: u8,
        stall: u8,
    },
    /// It hits the ground across its gap.
    StallDown {
        stall: u8,
    },
    /// The crowd starts to heave it back up.
    StallUp {
        stall: u8,
    },
    /// Act 1 or 2 of a night begins (0 is the start and says nothing). Everybody standing has one balance back.
    Act {
        act: u8,
    },
    RunOver,
    /// The train is about to go into a tunnel.
    Horn,
    TunnelIn,
    /// The tunnel's beam hit a samurai.
    Beam {
        player: u8,
        balance: u8,
    },
    /// A piece thrown over the side.
    Overboard {
        piece: PieceId,
        #[serde(with = "hundredths")]
        at: [f32; 3],
        #[serde(with = "hundredths")]
        dir: Vec2,
    },
    BellStruck {
        player: u8,
    },
    /// The bell's ring passed over a samurai.
    BellHit {
        player: u8,
    },
    Picked {
        by: PieceId,
        piece: PieceId,
    },
    /// A hugger joined two parts.
    Joined {
        piece: PieceId,
    },
    Drummed {
        piece: PieceId,
    },
    PlayerLeft {
        player: u8,
    },
    /// The floor was full, and this arm or hand had lain longest: it has gone to dust at `pos`, and its id is gone too.
    Crumbled {
        piece: PieceId,
        #[serde(with = "hundredths")]
        pos: Vec2,
    },
    /// The floor was full, and this leg, arm or hand had lain longest: it is up and off, running home to a body that lacks one like it. Told once,
    /// as it starts to run.
    Homeward {
        piece: PieceId,
        home: PieceId,
    },
    // The Rammer's. A run begins with `WindUp` and `Strike` like every attack, and so does a slam.
    /// A run is over, one way or another.
    RamOver {
        piece: PieceId,
        against: Against,
    },
    /// `piece` was in the way of a run, or in the circle of a slam, and flies or falls `dir`.
    Flung {
        by: PieceId,
        piece: PieceId,
        #[serde(with = "hundredths")]
        dir: Vec2,
    },
    /// The fists come down in the middle of the circle.
    Slammed {
        piece: PieceId,
        #[serde(with = "hundredths")]
        pos: Vec2,
    },
    /// A part that was flung has touched a samurai, and moves them `dir`. It does not hurt.
    Shoved {
        player: u8,
        piece: PieceId,
        #[serde(with = "hundredths")]
        dir: Vec2,
    },
    /// A samurai has run, rolled or jumped into somebody, or kicked a part aside, at `at` and at `hard` metres a second. It does not hurt.
    Bumped {
        player: u8,
        piece: PieceId,
        #[serde(with = "hundredths")]
        at: Vec2,
        #[serde(with = "hundredths")]
        hard: f32,
        rolled: bool,
    },
    /// A Lobber lets go of `piece`: from here on that is in the air.
    Thrown {
        by: PieceId,
        piece: PieceId,
    },
    /// What was thrown has come down in the middle of its circle.
    CameDown {
        piece: PieceId,
        #[serde(with = "hundredths")]
        pos: Vec2,
    },
}

/// Places and speeds of an [`Event`] on their way to another phone: in hundredths of a metre, which nobody sees, two or three times as small as
/// they are here. No number that comes in can be anything but finite.
mod hundredths {
    use glam::Vec2;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub trait Numbers {
        type Small: Serialize + for<'de> Deserialize<'de>;
        fn small(&self) -> Self::Small;
        fn from_small(small: Self::Small) -> Self;
    }

    fn small(v: f32) -> i16 {
        (v * 100.0).round() as i16
    }

    impl Numbers for [f32; 3] {
        type Small = [i16; 3];
        fn small(&self) -> [i16; 3] {
            self.map(small)
        }
        fn from_small(small: [i16; 3]) -> Self {
            small.map(|v| v as f32 / 100.0)
        }
    }

    impl Numbers for Vec2 {
        type Small = [i16; 2];
        fn small(&self) -> [i16; 2] {
            self.to_array().map(small)
        }
        fn from_small(small: [i16; 2]) -> Self {
            Vec2::from_array(small.map(|v| v as f32 / 100.0))
        }
    }

    impl Numbers for f32 {
        type Small = i16;
        fn small(&self) -> i16 {
            small(*self)
        }
        fn from_small(small: i16) -> Self {
            small as f32 / 100.0
        }
    }

    pub fn rounded<T: Numbers>(v: &mut T) {
        *v = T::from_small(v.small());
    }

    pub fn serialize<T: Numbers, S: Serializer>(v: &T, s: S) -> Result<S::Ok, S::Error> {
        v.small().serialize(s)
    }

    pub fn deserialize<'de, T: Numbers, D: Deserializer<'de>>(d: D) -> Result<T, D::Error> {
        T::Small::deserialize(d).map(T::from_small)
    }
}

impl Event {
    /// As the other phones hear of it: places and speeds in hundredths. The host shows the same.
    pub fn as_told(mut self) -> Event {
        match &mut self {
            Event::Cut { at, dir, .. } | Event::Bat { at, dir, .. } | Event::Overboard { at, dir, .. } => {
                hundredths::rounded(at);
                hundredths::rounded(dir);
            }
            Event::Crumbled { pos: v, .. }
            | Event::Slammed { pos: v, .. }
            | Event::CameDown { pos: v, .. }
            | Event::Flung { dir: v, .. }
            | Event::Shoved { dir: v, .. } => {
                hundredths::rounded(v);
            }
            Event::Bumped { at, hard, .. } => {
                hundredths::rounded(at);
                hundredths::rounded(hard);
            }
            _ => {}
        }
        self
    }
}

/// What ended a Rammer's run.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Against {
    /// It has run all its way.
    #[default]
    Nothing,
    /// The fence, a building or a stand, the pond's edge.
    Wall,
    Post,
    /// A stall lying across its gap, or one that has just come down across the line, or has been lifted off it.
    Stall,
    /// It was cut or thrown over on the way.
    Blow,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Scenario {
    /// The endless game: until everybody is down.
    Run,
    /// One place, five minutes, three acts, then the bell.
    Night,
    /// The brief's first minute, exactly repeatable.
    FirstMinute,
    /// Two samurai, 20 wholes, 60 pieces and a busy gate from the first tick. Nobody can be knocked down.
    Stress,
    /// An empty fair: one shuffler that comes back when it wanders off. For shots and learning the cut.
    Quiet,
    /// The Severending Try-out: endless for one player at the fair, with crooked charges and pairs of legs that can be cut in two.
    Tryout,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct RunConfig {
    pub seed: u64,
    pub players: u8,
    pub scenario: Scenario,
    pub aim_assist: bool,
    pub passages: bool,
    pub adaptive: bool,
    pub place: Place,
}

impl Default for RunConfig {
    fn default() -> Self {
        RunConfig { seed: 1, players: 1, scenario: Scenario::Run, aim_assist: true, passages: true, adaptive: true, place: Place::Fair }
    }
}
