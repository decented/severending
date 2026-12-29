//! What the picture sounds and feels like: effects placed left and right, the mood of the music, taps for the hand.

use crate::math::*;
use glam::Vec3;
use sev_audio::{Mood, Sfx};
use sev_net::{Phase, View};
use sev_sim::{ram_of, tune, Action, AttackKind, Mind, Piece, PieceId, Seam, Shape, Stance, Swing, World, ZombieKind, DT};

/// A sound the last frame asked for.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    pub sfx: Sfx,
    pub gain: f32,
    /// -1 left to 1 right, as seen on screen.
    pub pan: f32,
    pub pitch: f32,
    /// It says that a blow is coming: see `Audio::warn`.
    pub warns: bool,
    /// Seconds until that blow. Nothing if it does not warn.
    pub due: f32,
}

/// A request to the phone's motor on behalf of the local player.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rumble {
    /// Into somebody: as short and as faint as can be felt.
    Bump,
    /// The same in a roll.
    Shoulder,
    Light,
    Medium,
    Heavy,
}

/// Who was bumped into, and how.
pub struct Bump {
    pub hard: f32,
    pub rolled: bool,
    pub kind: ZombieKind,
    pub shape: Shape,
    /// By the player of this phone.
    pub own: bool,
}

const MAX_A_FRAME: usize = 10;
/// How much is kept for later. Warnings may have as many again.
const MOST_LATER: usize = 16;
/// The pitch of what a pair of legs warns with before it kicks.
const KICK_TAP: f32 = 1.2;

/// Seconds until the blow of somebody who is said to wind up and is not drawn at it, as can be for a picture on a joining phone. Soon, so that it is not
/// the first to give way, and not at once, so that it does not go before those of which it is known.
pub const NOT_KNOWN: f32 = 0.3;

/// What a sound gives way to.
#[derive(Clone, Copy, PartialEq)]
enum Rank {
    /// To the same sound just before, and to a full frame.
    Usual,
    /// To warnings only: what the own samurai does with their body.
    Own,
    /// To nothing: a blow is coming, in so many seconds.
    Warns(f32),
}

pub struct Cues {
    pub sounds: Vec<Sound>,
    pub rumble: Option<Rumble>,
    pub mood: Mood,
    pressure: f32,
    /// Where the ears are, and which way right is.
    ear: Vec3,
    right: Vec3,
    /// Seconds until each sound may be asked for again.
    wait: Vec<(Sfx, f32)>,
    later: Vec<(f32, Sfx, f32, Vec3, f32, Rank)>,
    /// Where somebody has just set out for home, and how long ago.
    patter: Option<(Vec3, f32)>,
    /// Who winds up a run, and how much of it has been told.
    runs: Vec<Told>,
    /// And who a throw.
    throws: Vec<Told>,
    /// The game has ended: nothing is warned of any more, not even what was still to come. What is heard already dies away by itself.
    pub over: bool,
    n: u32,
}

/// How much of a wind-up to a run or a throw has been told.
struct Told {
    piece: PieceId,
    /// How many of its stamps are behind it, and whether it has called.
    stamps: usize,
    called: bool,
    /// How far on it was in the last picture, in seconds, and the tick of that.
    t: f32,
    tick: u32,
}

/// What has been told of this one's wind-up, which is `t` seconds in. Another one than in the last picture begins from nothing: see `runs`.
fn told_of(all: &mut Vec<Told>, piece: PieceId, t: f32, tick: u32) -> &mut Told {
    let gone = |r: &Told| tick.saturating_sub(r.tick) as f32;
    let again = |r: &Told| t < r.t - 0.5 * DT && t / DT <= gone(r) + WORD;
    all.retain(|r| r.piece != piece || !again(r));
    let known = all.iter().position(|r| r.piece == piece).unwrap_or_else(|| {
        all.push(Told { piece, stamps: 0, called: false, t, tick });
        all.len() - 1
    });
    &mut all[known]
}

/// Ticks by which a wind-up may be further on than it can be by the last picture and still be a new one: there is not word of everybody in every tick.
const WORD: f32 = 6.0;

/// The stamps of a Rammer about to run, each a little louder: seconds into the wind-up, gain.
const STAMPS: [(f32, f32); 3] = [(0.0, 1.20), (0.30, 1.23), (0.60, 1.26)];
/// How loud it calls as its line stops turning.
const CALL: f32 = 1.7;
/// And how high: between the drummer's and that of a slam, by which the mixer tells whose it is.
const CALL_AT: f32 = 1.12;

/// A Lobber's call as it winds up: something wound tight, and tighter. Nobody else is heard to do that. Seconds into the wind-up, gain, pitch.
pub const WINDS: [(f32, f32, f32); 2] = [(0.0, 1.5, 0.92), (0.42, 1.6, 1.22)];

/// Four quick soft steps, each fainter and higher than the one before: seconds after setting out, gain, pitch.
const PATTER: [(f32, f32, f32); 4] = [(0.0, 0.24, 1.50), (0.07, 0.20, 1.62), (0.14, 0.17, 1.74), (0.20, 0.13, 1.86)];
/// Seconds before anybody else is heard to set out.
const PATTER_AGAIN: f32 = 0.5;

impl Default for Cues {
    fn default() -> Cues {
        Cues {
            sounds: Vec::with_capacity(MAX_A_FRAME),
            rumble: None,
            mood: Mood::Menu,
            pressure: 0.0,
            ear: Vec3::ZERO,
            right: Vec3::X,
            wait: Vec::with_capacity(33),
            later: Vec::with_capacity(2 * MOST_LATER),
            patter: None,
            runs: Vec::with_capacity(8),
            throws: Vec::with_capacity(tune::LOBBERS_MOST),
            over: false,
            n: 0,
        }
    }
}

/// How soon the same sound may come again: a crowd is a texture, not a drill.
fn gap(sfx: Sfx) -> f32 {
    match sfx {
        Sfx::StepSoft => 0.045,
        Sfx::Groan => 0.35,
        Sfx::Scuttle => 0.30,
        Sfx::Squeak => 0.12,
        Sfx::Arrive => 0.25,
        Sfx::Land => 0.05,
        Sfx::Moan => 0.9,
        Sfx::Yelp => 0.7,
        _ => 0.02,
    }
}

/// What a stroke adds to the sound of what it hits: falling cuts are heavy, rising ones bright, and the hits of one swing climb.
fn force(stroke: Option<Action>, nth: u32) -> (f32, f32) {
    let (gain, pitch) = match stroke {
        Some(Action::Slash(Swing::DownLeft | Swing::DownRight)) => (1.0, 0.88),
        Some(Action::Slash(Swing::UpLeft | Swing::UpRight)) => (0.86, 1.10),
        Some(Action::Spin { .. }) => (0.78, 1.0),
        _ => (0.92, 1.0),
    };
    let nth = nth.min(6) as f32;
    (gain * (1.0 - 0.05 * nth), pitch * (1.0 + 0.045 * nth))
}

impl Cues {
    pub fn begin(&mut self, ear: Vec3, yaw: f32, dt: f32) {
        self.sounds.clear();
        self.rumble = None;
        self.ear = ear;
        self.right = v3(-yaw.cos(), 0.0, yaw.sin());
        for w in &mut self.wait {
            w.1 -= dt;
        }
        self.wait.retain(|w| w.1 > 0.0);
        let mut i = 0;
        while i < self.later.len() {
            self.later[i].0 -= dt;
            if self.later[i].0 <= 0.0 {
                let (_, sfx, gain, at, pitch, rank) = self.later.swap_remove(i);
                self.put(sfx, gain, at, pitch, rank);
            } else {
                i += 1;
            }
        }
        if let Some((at, before)) = self.patter {
            let now = before + dt;
            for (when, gain, pitch) in PATTER {
                if before < when && when <= now {
                    self.softly(gain, at, pitch);
                }
            }
            self.patter = Some((at, now)).filter(|p| p.1 < PATTER_AGAIN - 1e-4);
        }
    }

    /// A small part sets out for home: light quick steps, none of them as loud as one of the samurai's. Not while the last one is still fresh.
    pub fn patter(&mut self, at: Vec3) {
        if self.patter.is_none() {
            self.softly(PATTER[0].1, at, PATTER[0].2);
            self.patter = Some((at, 0.0));
        }
    }

    /// A soft step that takes nothing from anybody else's: it does not keep the next one waiting, and in a full frame it is not heard.
    fn softly(&mut self, gain: f32, at: Vec3, pitch: f32) {
        let waiting = self.wait.len();
        if self.sounds.len() + 2 < MAX_A_FRAME {
            self.play(Sfx::StepSoft, gain, at, pitch);
        }
        self.wait.truncate(waiting);
    }

    pub fn play(&mut self, sfx: Sfx, gain: f32, at: Vec3, pitch: f32) {
        self.put(sfx, gain, at, pitch, Rank::Usual);
    }

    /// Heard before a blow lands. It is never lost among the rest: nobody's usual groan or squeak just before keeps it waiting, and it keeps none waiting.
    /// `due` is how many seconds it is until then: by that the mixer tells which goes before which.
    pub fn warn(&mut self, sfx: Sfx, gain: f32, at: Vec3, pitch: f32, due: f32) {
        self.put(sfx, gain, at, pitch, Rank::Warns(due.max(0.0)));
    }

    fn put(&mut self, sfx: Sfx, gain: f32, at: Vec3, pitch: f32, rank: Rank) {
        let d = at - self.ear;
        let far = d.length();
        // Full at arm's length, gone somewhere past the edge of the picture.
        let near = 1.0 / (1.0 + (far / 9.0).powi(2)) * (1.0 - span(18.0, 30.0, far));
        let gain = gain * near;
        if self.over && rank != Rank::Usual {
            return;
        }
        if gain < 0.02 || (rank == Rank::Usual && self.wait.iter().any(|w| w.0 == sfx)) {
            return;
        }
        // A full frame still makes room for a warning, at the cost of the faintest thing that is none.
        if self.sounds.len() >= MAX_A_FRAME {
            if rank == Rank::Usual {
                return;
            }
            let faintest = self.sounds.iter().enumerate().filter(|(_, s)| !s.warns).min_by(|a, b| a.1.gain.total_cmp(&b.1.gain));
            let Some((i, _)) = faintest else { return };
            self.sounds.swap_remove(i);
        }
        let due = if let Rank::Warns(due) = rank { Some(due) } else { None };
        if due.is_none() {
            self.wait.push((sfx, gap(sfx)));
        }
        self.n = self.n.wrapping_add(1);
        let wobble = 1.0 + (hash(self.n) - 0.5) * 0.10;
        let pan = (d.dot(self.right) / 9.0).clamp(-0.85, 0.85);
        self.sounds.push(Sound { sfx, gain, pan, pitch: pitch * wobble, warns: due.is_some(), due: due.unwrap_or(0.0) });
    }
    /// The same, `after` seconds from now.
    pub fn soon(&mut self, after: f32, sfx: Sfx, gain: f32, at: Vec3, pitch: f32) {
        if self.later.len() < MOST_LATER {
            self.later.push((after, sfx, gain, at, pitch, Rank::Usual));
        }
    }
    /// A warning `after` seconds from now, of a blow in `left` seconds from now.
    fn warn_soon(&mut self, after: f32, sfx: Sfx, gain: f32, at: Vec3, pitch: f32, left: f32) {
        if self.later.len() < 2 * MOST_LATER {
            self.later.push((after, sfx, gain, at, pitch, Rank::Warns((left - after).max(0.0))));
        }
    }
    /// Nothing that was still to come.
    pub fn hush(&mut self) {
        self.later.clear();
        self.patter = None;
        self.runs.clear();
        self.throws.clear();
    }
    pub fn feel(&mut self, r: Rumble) {
        self.rumble = self.rumble.max(Some(r));
    }

    pub fn swing(&mut self, action: Action, at: Vec3) {
        match action {
            Action::Slash(Swing::DownLeft | Swing::DownRight) => self.play(Sfx::SwingHeavy, 0.9, at, 1.0),
            Action::Slash(Swing::UpLeft | Swing::UpRight) => self.play(Sfx::Swing, 0.85, at, 1.12),
            Action::Slash(_) => self.play(Sfx::Swing, 0.85, at, 1.0),
            Action::Spin { .. } => self.play(Sfx::Spin, 1.0, at, 1.0),
            _ => {}
        }
    }

    /// Through a seam: a slice at the waist, a clack at the shoulder, a snick at the wrist or the fingers.
    pub fn cut(&mut self, seam: Seam, kind: ZombieKind, stroke: Option<Action>, nth: u32, at: Vec3) {
        let (gain, pitch) = force(stroke, nth);
        let build = match kind {
            ZombieKind::Shuffler | ZombieKind::Hugger | ZombieKind::Drummer | ZombieKind::Stitcher | ZombieKind::Lobber => 0.96,
            ZombieKind::Sprinter => 1.07,
            ZombieKind::Boxer | ZombieKind::Rammer => 0.88,
        };
        match seam {
            Seam::Waist => {
                self.play(Sfx::Slice, gain, at, pitch * build);
                // Not every time, or it would stop being funny.
                self.n = self.n.wrapping_add(1);
                let (chance, r) = (hash(self.n), hash(self.n ^ 0x3a7));
                if chance < 0.55 {
                    self.soon(0.12 + 0.12 * r, Sfx::Yelp, 0.75, at, build * lerp(0.92, 1.14, r));
                }
            }
            Seam::Shoulder(_) => self.play(Sfx::Clack, gain * 0.95, at, pitch * build),
            Seam::Wrist(_) => self.play(Sfx::Snick, gain * 0.85, at, pitch),
            Seam::Fingers(_) => self.play(Sfx::Snick, gain * 0.7, at, pitch * 1.22),
            // A clack, and the trousers.
            Seam::Hips => {
                self.play(Sfx::Clack, gain * 0.95, at, pitch * build);
                self.play(Sfx::Snag, gain * 0.6, at, 1.15);
            }
        }
    }

    /// Knocked away with the flat of it: the smaller, the higher and lighter.
    pub fn bat(&mut self, shape: Shape, stroke: Option<Action>, nth: u32, at: Vec3) {
        let (gain, pitch) = force(stroke, nth);
        let (size, tone) = match shape {
            Shape::Whole => (1.0, 0.80),
            Shape::Upper | Shape::Legs => (0.95, 0.90),
            Shape::Leg => (0.85, 1.0),
            Shape::Arm | Shape::Sleeve => (0.85, 1.06),
            Shape::Hand => (0.75, 1.20),
            Shape::Palm | Shape::Fingers => (0.65, 1.36),
        };
        self.play(Sfx::Bat, gain * size, at, pitch * tone);
    }

    /// The same for a wind-up of which nothing is known but what it is.
    #[cfg(test)]
    pub fn wind_up(&mut self, attack: AttackKind, at: Vec3) {
        self.winds_up(attack, at, NOT_KNOWN);
    }

    /// Somebody winds up, and strikes in `left` seconds.
    pub fn winds_up(&mut self, attack: AttackKind, at: Vec3, left: f32) {
        match attack {
            AttackKind::Dash => {
                self.warn(Sfx::Squeak, 0.9, at, 1.0, left);
                self.warn_soon(0.45, Sfx::Squeak, 0.9, at, 1.15, left);
            }
            AttackKind::LegCharge => self.warn(Sfx::Squeak, 0.8, at, 1.2, left),
            // See `runs` and `throws`.
            AttackKind::Ram | AttackKind::Throw => {}
            // A spring being wound: higher every time.
            AttackKind::Hop => {
                self.warn(Sfx::Squeak, 0.7, at, 0.75, left);
                self.warn_soon(0.33, Sfx::Squeak, 0.8, at, 1.0, left);
                self.warn_soon(0.66, Sfx::Squeak, 0.9, at, 1.35, left);
            }
            AttackKind::Jab => {
                self.warn(Sfx::GloveTap, 0.9, at, 1.0, left);
                self.warn_soon(0.26, Sfx::GloveTap, 1.0, at, 1.08, left);
            }
            AttackKind::GlovePunch => self.warn(Sfx::GloveTap, 0.7, at, 0.85, left),
            AttackKind::Swat => self.warn(Sfx::Groan, 0.8, at, 1.0, left),
            AttackKind::Headbutt => self.warn(Sfx::Groan, 0.7, at, 1.2, left),
            AttackKind::ArmSwing | AttackKind::Trip => self.warn(Sfx::Scuttle, 0.6, at, 0.7, left),
            AttackKind::AnkleGrab => self.warn(Sfx::Scuttle, 0.8, at, 1.1, left),
            AttackKind::Mousetrap => self.warn(Sfx::Tick, 0.7, at, 1.4, left),
            AttackKind::Spring => self.warn(Sfx::Tick, 0.6, at, 0.8, left),
            // A shoe that taps twice, and never like a step: steps are everywhere.
            AttackKind::Kick => {
                self.warn(Sfx::GloveTap, 0.85, at, KICK_TAP, left);
                self.warn_soon(0.2, Sfx::GloveTap, 1.0, at, KICK_TAP * 1.12, left);
            }
            AttackKind::Hug => self.warn(Sfx::HugAww, 0.9, at, 1.0, left),
            AttackKind::Thump => self.warn(Sfx::DrumHup, 0.9, at, 1.0, left),
            // Higher than the drummer's and twice: as it was recorded, half of them are too low for a phone's speaker.
            AttackKind::Slam => {
                self.warn(Sfx::DrumHup, 0.9, at, 1.35, left);
                self.warn_soon(0.55, Sfx::DrumHup, 1.0, at, 1.5, left);
            }
        }
    }

    /// Whoever winds up a run stamps, and calls in the picture in which its line stops turning. Told by what the pieces are at and not by the clock: who
    /// is cut or put off is silent from then on, and on every phone the call comes with the line it has. One warning a picture: what was missed is not
    /// made up for.
    ///
    /// Who is put off may wind up again in the next tick, and no picture need fall in between. Such a one is less far on than it was, and has begun since
    /// the last picture. Less far on by itself says nothing: what a joining phone shows ahead falls back a little when the game stands still.
    pub fn runs(&mut self, world: &World) {
        let winds = |p: &Piece| matches!(p.mind, Mind::WindUp { attack: AttackKind::Ram, .. });
        self.runs.retain(|r| world.pieces.iter().any(|p| p.id == r.piece && winds(p)));
        for p in world.pieces.iter().filter(|p| winds(p)) {
            let (Mind::WindUp { t, total, .. }, Some(ram)) = (p.mind, ram_of(p, world.ground())) else { continue };
            let due = STAMPS.iter().filter(|s| t > s.0 - 0.5 * DT).count();
            let told = told_of(&mut self.runs, p.id, t, world.tick);
            let (stamp, call) = (due > told.stamps, ram.stands && !told.called);
            (told.stamps, told.called) = (due.max(told.stamps), told.called || call);
            (told.t, told.tick) = (t, world.tick);
            let at = flat(p.pos) + Vec3::Y * 0.4;
            if call {
                self.warn(Sfx::DrumHup, CALL, at, CALL_AT, total - t);
            } else if stamp {
                self.warn(Sfx::Kick, STAMPS[due - 1].1, at, 1.0, total - t);
            }
        }
    }

    /// Whoever winds up a throw calls as it begins and once more, told like a run. The blow lands when what it throws is down.
    pub fn throws(&mut self, world: &World) {
        let winds = |p: &Piece| matches!(p.mind, Mind::WindUp { attack: AttackKind::Throw, .. });
        self.throws.retain(|r| world.pieces.iter().any(|p| p.id == r.piece && winds(p)));
        for p in world.pieces.iter().filter(|p| winds(p)) {
            let Mind::WindUp { t, total, .. } = p.mind else { continue };
            let due = WINDS.iter().filter(|s| t > s.0 - 0.5 * DT).count();
            let told = told_of(&mut self.throws, p.id, t, world.tick);
            let calls = due > told.stamps;
            (told.stamps, told.t, told.tick) = (due.max(told.stamps), t, world.tick);
            if calls {
                let load = world.pieces.iter().find(|q| matches!(q.mind, Mind::Held { by } if by == p.id));
                let circle = load.and_then(|q| world.circles.iter().find(|c| c.piece == q.id));
                let left = circle.map_or(total - t + tune::THROW_AIR, |c| c.lands.saturating_sub(world.tick) as f32 * DT);
                let (_, gain, pitch) = WINDS[due - 1];
                self.warn(Sfx::Boing, gain, flat(p.pos) + Vec3::Y * 0.8, pitch, left);
            }
        }
    }

    /// Something that is thrown goes through the air: longer and lower than a samurai getting out of the way.
    pub fn whoosh(&mut self, at: Vec3) {
        self.play(Sfx::Dodge, 0.9, at, 0.6);
    }

    /// And is down: a heavy flop, with something hard in it.
    pub fn comes_down(&mut self, at: Vec3) {
        self.play(Sfx::Land, 1.0, at, 0.72);
        self.play(Sfx::Kick, 0.6, at, 0.80);
    }

    pub fn strike(&mut self, attack: AttackKind, at: Vec3) {
        match attack {
            AttackKind::Jab | AttackKind::GlovePunch => self.play(Sfx::Punch, 0.9, at, 1.0),
            AttackKind::Kick => self.play(Sfx::Kick, 0.9, at, 1.0),
            AttackKind::Mousetrap | AttackKind::AnkleGrab => self.play(Sfx::Snap, 0.9, at, 1.0),
            AttackKind::Spring => self.play(Sfx::Boing, 0.9, at, 1.0),
            AttackKind::Dash | AttackKind::LegCharge => self.play(Sfx::Squeak, 1.0, at, 0.85),
            // Heavy, and higher than a slam.
            AttackKind::Ram => self.play(Sfx::Thump, 0.8, at, 1.2),
            AttackKind::Hop => {
                self.play(Sfx::Jump, 0.9, at, 0.85);
                self.play(Sfx::Whiff, 0.7, at, 0.8);
            }
            AttackKind::Swat | AttackKind::ArmSwing => self.play(Sfx::Whiff, 0.9, at, 0.75),
            AttackKind::Headbutt | AttackKind::Trip => self.play(Sfx::Bat, 0.6, at, 0.7),
            AttackKind::Hug => self.play(Sfx::Whiff, 0.9, at, 0.6),
            // See `whoosh`.
            AttackKind::Throw => {}
            AttackKind::Thump | AttackKind::Slam => self.play(Sfx::Thump, 0.9, at, 1.0),
        }
    }

    /// The `nth` thing of one moment to go to dust: something small and dry for the first two, nothing for the rest.
    pub fn crumble(&mut self, nth: usize, at: Vec3) {
        match nth {
            0 => self.play(Sfx::Snag, 0.35, at, 1.4),
            1 => self.soon(0.07, Sfx::Snag, 0.28, at, 1.6),
            _ => {}
        }
    }

    /// A samurai's shoulder into somebody, as hard as `hard` metres in a second. Soft, and nothing like a blow, a cut or a hurt.
    pub fn thud(&mut self, bump: &Bump, at: Vec3) {
        let own = if bump.own { 1.0 } else { 0.6 };
        let force = span(tune::BUMP_FROM, 6.0, bump.hard);
        let build = match (bump.shape, bump.kind) {
            (Shape::Legs, _) => 1.10,
            (Shape::Upper, _) => 1.02,
            (_, ZombieKind::Rammer) => 0.68,
            (_, ZombieKind::Sprinter) => 0.98,
            _ => 0.84,
        };
        let rank = if bump.own { Rank::Own } else { Rank::Usual };
        let gain = lerp(0.42, 0.72, force) + if bump.rolled { 0.22 } else { 0.0 };
        self.put(Sfx::Land, gain * own, at, build * if bump.rolled { 0.9 } else { 1.0 }, rank);
        if bump.rolled {
            self.put(Sfx::Kick, 0.40 * own, at, 0.58, rank);
        }
        if bump.own {
            self.feel(if bump.rolled { Rumble::Shoulder } else { Rumble::Bump });
        }
    }

    /// Something small kicked aside by a foot.
    pub fn tap(&mut self, at: Vec3, own: bool) {
        self.put(Sfx::Land, if own { 0.24 } else { 0.16 }, at, 1.55, Rank::Usual);
    }

    /// A body against something that does not give: a dull knock.
    pub fn bounce(&mut self, at: Vec3) {
        self.play(Sfx::Kick, 0.6, at, 0.62);
        self.play(Sfx::Land, 0.9, at, 0.7);
    }

    /// Music follows how many hazards are near anybody, and how late it is.
    pub fn feel_mood(&mut self, view: &View, menu: bool, dt: f32) {
        let w = &view.world;
        let near = w
            .pieces
            .iter()
            .filter(|p| w.players.iter().any(|s| s.pos.distance_squared(p.pos) < 64.0))
            .map(|p| if matches!(p.mind, sev_sim::Mind::WindUp { .. } | sev_sim::Mind::Strike { .. }) { 1.6 } else { 1.0 })
            .sum::<f32>();
        let goal = (near / 13.0 * 0.75 + w.score.seconds() as f32 / 240.0 * 0.35).clamp(0.0, 1.0);
        // Quick to worry, slow to relax.
        self.pressure += (goal - self.pressure) * chase(if goal > self.pressure { 1.2 } else { 0.35 }, dt);
        let pressure = self.pressure;
        let down = w.players.iter().any(|s| matches!(s.stance, Stance::Down { .. }));
        self.mood = match view.phase {
            _ if menu => Mood::Menu,
            Phase::Lobby | Phase::Connecting | Phase::Closed(_) => Mood::Menu,
            Phase::Results | Phase::Interrupted => Mood::Results,
            Phase::Playing if w.over.is_some() => Mood::Results,
            Phase::Playing if down => Mood::Peril { pressure },
            Phase::Playing => Mood::Run { pressure },
            _ => Mood::Silent,
        };
    }
}
