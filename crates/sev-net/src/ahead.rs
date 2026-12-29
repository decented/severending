//! Announced attacks, shown when they will count.
//!
//! The picture of everybody else is a moment old. For whoever winds up that is too late: this phone's own samurai is ahead of the host, and what it
//! does counts in the tick that its own clock says. So an attack is shown as soon as there is word of it, and from then on by that clock: the wind-up
//! runs evenly to the tick in which it strikes, the strike is where the host will have it in that tick, and while the attacker gets over it, it
//! falls back to the picture of the others. Where there is no snapshot yet, what is shown is worked out from what was announced. If the host then says
//! something else, the picture gives way.

use crate::blend::{self, turn};
use crate::record::{Attack, Record};
use crate::replica::{piece_at, Track};
use glam::Vec2;
use sev_sim::bodies::{is_here, step_back};
use sev_sim::cut::radius_of;
use sev_sim::geom::{collide_on, dir, turn_towards, yaw_of};
use sev_sim::mind::ticks_left;
use sev_sim::tune::{self, Timing, GRAVITY};
use sev_sim::{
    air_ticks, arc, AttackKind, Event, Ground, Mind, Piece, PieceId, Samurai, Shape, Way, World,
    ZombieKind, DT,
};
use std::collections::{BTreeMap, VecDeque};

/// Ticks in which the picture gives way when it was wrong: a tenth of a second.
const GIVE_WAY: f64 = 6.0;
/// Whoever is drawn elsewhere than they are gets there by no more than this in a picture, their own way included: further is a jump.
const MOST_A_PICTURE: f32 = 0.22;
/// Pictures after the first of a blow in which what is still hidden then is made up.
pub(crate) const MAKES_UP: f64 = 2.0;
/// Ticks in which whoever was still walking comes to where it winds up.
const SET_OUT: f64 = 12.0;
/// Ticks in which it falls back to the others once its blow is over. Nobody gets over one sooner than in thirty.
const SETTLE: f64 = 24.0;
/// Ticks for which a blow that was missed is drawn.
const REPLAY: f64 = 12.0;
/// Further than this it was not walking: it is put there.
const TOO_FAR: f32 = 3.0;
/// Ticks that a wind-up or a strike may take to be shown ahead: more than any in the rules. Whatever claims to take longer is shown like the others.
const LONGEST: u32 = 240;
/// Steps in which a lunge or a run without a way is worked out, at most, so that nobody can make this phone reckon for ever. In the rules none without
/// a way takes longer than 21 ticks, and those are worked out a tick at a time.
const STEPS: f64 = 24.0;
/// Metres a second, more than anybody runs: what is announced may be nonsense.
pub(crate) const FASTEST: f32 = 12.0;
/// Radians a second at which an attacker turns to where it aims.
const TURNING: f32 = 10.0;
const MOST_GIVEN: usize = 64;
/// Attacks shown ahead at once, as many as there are zombies in the rules. Each is worked out twice a frame. Any more are shown like the others.
const MOST_AHEAD: usize = 32;
/// And parts that are thrown or about to be, more than there are circles in the rules.
const MOST_THROWN: usize = 8;
/// No place further off than this can be told, in metres, and nothing thrown is shown there either.
const FURTHEST: f32 = 64.0;

/// Ticks for which whoever walks is taken to go on as they did when there was last word of them. Then they stand.
const WALKS_ON: f64 = 20.0;

/// Ticks to seconds.
fn secs(ticks: f64) -> f32 {
    ticks as f32 * DT
}

/// All samurai by the host's newest word of them, and the own one as this phone has it: whoever steps back asks whether one of them is in between.
#[derive(Clone, Copy, Default)]
pub struct Samurais<'a> {
    pub tick: u32,
    pub told: &'a [Samurai],
    pub own: Option<(u8, Vec2)>,
}

impl Samurais<'_> {
    /// Where they are at this moment, if they have gone on as they went.
    pub fn at(&self, moment: f64) -> impl Iterator<Item = Vec2> + '_ {
        let on = secs((moment - self.tick as f64).clamp(0.0, WALKS_ON));
        let me = self.own.map(|(me, _)| me as usize);
        let others = self
            .told
            .iter()
            .enumerate()
            .filter(move |s| Some(s.0) != me);
        let others = others.filter(|(_, s)| is_here(s));
        let others = others.map(move |(_, s)| s.pos + s.vel * on);
        others.chain(self.own.map(|(_, at)| at))
    }
}

struct Lead {
    attack: AttackKind,
    since: f64,
    /// The tick in which it strikes, and the one in which that is over.
    strikes: f64,
    over: f64,
    way: Option<Way>,
    /// The own clock when it began to be shown ahead, and the moment of it that was shown then.
    began: (f64, f64),
    /// The host's word that it came to nothing is of this tick.
    broken: Option<f64>,
    /// The moment it was last shown at, and how it was then.
    last: Option<(f64, Vec2, f32)>,
    /// What is still to be hidden of what turned out different, and for how many ticks out of how many.
    off: (Vec2, f32),
    fades: (f64, f64),
    struck: bool,
}

/// What an attack is like in the rules. Every one is listed on purpose: a new one has to be thought about here.
fn timing_of(attack: AttackKind, p: &Piece) -> Timing {
    let boxer = p.kind == ZombieKind::Boxer;
    match attack {
        AttackKind::Swat if p.shape == Shape::Upper => tune::UPPER_SWAT,
        AttackKind::Swat => tune::SWAT,
        AttackKind::Dash => tune::DASH,
        AttackKind::Jab => tune::JAB,
        AttackKind::Headbutt => tune::HEADBUTT,
        AttackKind::Kick => tune::KICK,
        AttackKind::LegCharge => tune::CROOKED_CHARGE,
        AttackKind::ArmSwing if boxer => tune::BOXER_ARM_PUNCH,
        AttackKind::ArmSwing => tune::ARM_SWING,
        AttackKind::GlovePunch => tune::GLOVE_PUNCH,
        AttackKind::Trip if p.shape == Shape::Leg => tune::LEG_TRIP,
        AttackKind::Trip => tune::TRIP,
        AttackKind::AnkleGrab => tune::ANKLE_GRAB,
        AttackKind::Mousetrap => tune::MOUSETRAP,
        AttackKind::Spring => tune::SPRING,
        AttackKind::Hug => tune::HUG,
        AttackKind::Hop => tune::HOP,
        AttackKind::Slam => tune::SLAM,
        AttackKind::Throw => tune::THROW,
        // Neither goes anywhere that is not announced.
        AttackKind::Thump | AttackKind::Ram => tune::SWAT,
    }
}

/// What is still hidden of somebody who is at `now` in this picture and was drawn at `seen` in the last one, `ticks` ago: as near to `to` as can be on
/// the way there from what was hidden, `from`, without a jump.
pub(crate) fn hidden(now: Vec2, seen: Vec2, (from, to): (Vec2, Vec2), ticks: f64) -> Vec2 {
    let most = MOST_A_PICTURE * ticks.clamp(0.0, 1.0) as f32;
    let (stays, way) = (now + from - seen, to - from);
    if way.length() < 1e-5 || (stays + way).length() <= most {
        return to;
    }
    // The furthest on that way that is no further than that from where it was drawn; the nearest to that if all of it is.
    let (a, b) = (way.length_squared(), stays.dot(way));
    let c = stays.length_squared() - most * most;
    let share = ((b * b - a * c).max(0.0).sqrt() - b) / a;
    from + way * share.clamp(0.0, 1.0)
}

/// Where on its way it is at this share of it, and which way it faces there.
fn along(way: &Way, share: f64) -> (Vec2, Option<f32>) {
    let points = &way.points[..(way.count as usize).clamp(1, way.points.len())];
    let length: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = length * share.clamp(0.0, 1.0) as f32;
    let mut heading = None;
    for w in points.windows(2) {
        let leg = w[0].distance(w[1]);
        if leg < 1e-3 {
            continue;
        }
        heading = Some(yaw_of(w[1] - w[0]));
        if left <= leg {
            return (w[0].lerp(w[1], left / leg), heading);
        }
        left -= leg;
    }
    (points[points.len() - 1], heading)
}

/// One that has not begun by the tick `n` it is told in, or takes for ever, is none.
fn is_one(a: &Attack, n: u32) -> bool {
    a.since <= n && a.ends.wrapping_sub(a.since) <= LONGEST
}

#[cfg(test)]
thread_local! {
    /// How often somebody has been foretold, for whoever counts what a frame costs.
    pub(crate) static FORETOLD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where somebody is at this moment by the host's newest word of them, whether it is from before then or after: an announced attack as the rules go on
/// with it, and anybody else as they were going. Whoever was shouldered aside as they wound up is left there: beside it is where they announced it.
pub(crate) fn foretold(
    track: &Track,
    moment: f64,
    ground: Ground,
) -> Option<(Piece, Option<Vec2>)> {
    #[cfg(test)]
    FORETOLD.with(|n| n.set(n.get() + 1));
    let (n, last) = track.samples.back()?;
    let told = track.last.as_ref().filter(|(n, _)| moment >= *n as f64);
    let attack = told.and_then(|(n, r)| Some((r.attack().filter(|a| is_one(a, *n))?, r)));
    if let Some((attack, record)) = attack {
        let lead = Lead::new(moment, moment, &attack, last, record.way());
        let place = lead.place(track).filter(|_| moment < lead.strikes);
        return Some((lead.piece_from(track, moment, ground, Vec2::ZERO)?, place));
    }
    let gone = moment - *n as f64;
    if gone <= 0.0 {
        return Some((piece_at(&track.samples, moment)?, None));
    }
    let gone = secs(gone);
    let mut p = blend::piece_onward(last, gone);
    let on = match last.mind {
        // Slowing evenly to a stop.
        Mind::Recover { t, .. } => {
            let left = (tune::DASH_SLIDE_TIME - t).max(0.0);
            let gone = gone.min(left);
            gone * (1.0 - gone / (2.0 * left.max(DT)))
        }
        Mind::Tumble { t, total } | Mind::Tripped { t, total } => {
            let slows = tune::throw_decay(ground.place);
            let gone = gone.min((total - t).max(0.0));
            (1.0 - (-slows * gone).exp()) / slows
        }
        _ => gone.min(secs(WALKS_ON)),
    };
    p.pos = last.pos + last.vel * on;
    if matches!(p.mind, Mind::Arrive { t } if t >= tune::ARRIVE_TIME) {
        p.mind = Mind::Roam;
    }
    Some((p, None))
}

impl Lead {
    fn new(own: f64, at: f64, attack: &Attack, p: &Piece, way: Option<Way>) -> Lead {
        let mut lead = Lead {
            attack: attack.kind,
            since: attack.since as f64,
            strikes: attack.ends as f64,
            over: 0.0,
            way,
            began: (own, at),
            broken: None,
            last: None,
            off: (Vec2::ZERO, 0.0),
            fades: (0.0, SET_OUT),
            struck: false,
        };
        lead.learn(attack, p, way);
        lead.began.1 = at.max(attack.since as f64).min(lead.strikes);
        lead
    }

    /// The newest word of the attack it is about.
    fn learn(&mut self, attack: &Attack, p: &Piece, way: Option<Way>) {
        self.way = way;
        if attack.strikes {
            (self.strikes, self.over) = (attack.since as f64, attack.ends as f64);
            return;
        }
        self.strikes = attack.ends as f64;
        // Whatever runs down a line does it in the ticks that go with that.
        let line = way.map(|w| w.ticks as f32 * DT);
        let blow = Mind::Strike {
            attack: self.attack,
            t: 0.0,
            total: line.unwrap_or(timing_of(self.attack, p).active),
        };
        self.over = self.strikes + ticks_left(&blow).unwrap_or(9) as f64;
    }

    /// Whether the host's newest word, of tick `n`, is of this attack or of what comes after it.
    fn is_so(&mut self, n: f64, attack: Option<&Attack>, p: &Piece, way: Option<Way>) -> bool {
        if let Some(a) = attack.filter(|a| a.kind == self.attack) {
            let same = if a.strikes {
                (a.since as f64 - self.strikes).abs() < 1.5
            } else {
                a.since as f64 == self.since
            };
            if same {
                self.learn(a, p, way);
                return true;
            }
        }
        n > self.over - 0.5 && matches!(p.mind, Mind::Recover { .. } | Mind::Roam)
    }

    /// The moment of it to show: never one before that of the others, nor before the one shown last.
    fn clock(&self, own: f64, at: f64) -> f64 {
        if let Some(n) = self.broken {
            return at.max(n);
        }
        let now = if own < self.strikes {
            let (from, was) = self.began;
            let whole = self.strikes - from;
            let done = if whole > 0.0 {
                (own - from) / whole
            } else {
                1.0
            };
            was + (self.strikes - was) * done.clamp(0.0, 1.0)
        } else if own < self.over {
            own
        } else {
            own - (own - at) * ((own - self.over) / SETTLE).min(1.0)
        };
        now.max(at).max(self.last.map_or(at, |l| l.0))
    }

    /// Nothing of it is left to show.
    fn is_done(&self, own: f64, at: f64) -> bool {
        let level = match self.broken {
            Some(n) => at >= n,
            None => own >= self.over + SETTLE,
        };
        level && self.fades.0 <= 0.0
    }

    /// Where it announced what it winds up to, by the newest word of that. Nobody gets further off it than so far.
    fn place(&self, track: &Track) -> Option<Vec2> {
        let (_, last) = track.samples.back()?;
        let (_, record) = track.last.as_ref()?;
        let is_so = |a: Attack| !a.strikes && a.since as f64 == self.since;
        let place = record
            .place()
            .filter(|_| record.attack().is_some_and(is_so));
        place.filter(|p| p.distance(last.pos) <= TOO_FAR)
    }

    /// How far whoever was shouldered aside as they wound up has got back by this moment to where they announced it, from where they were last seen, at
    /// tick `n`: a tick at a time, as the rules have it.
    fn steps_back(
        &self,
        track: &Track,
        (n, last): (f64, &Piece),
        moment: f64,
        ground: Ground,
        samurai: Samurais,
    ) -> Vec2 {
        let place = self.place(track).unwrap_or(last.pos);
        let off = place.distance(last.pos);
        let Mind::WindUp { attack, total, .. } = last.mind else {
            return Vec2::ZERO;
        };
        if off < 2e-3 || n >= self.strikes || moment <= n {
            return Vec2::ZERO;
        }
        // Until they have to set out they stay, so nobody can make this phone reckon for longer than the way back takes.
        let ticks = (off / tune::STEP_BACK_SPEED).max(tune::STEP_BACK) / DT + 3.0;
        let mut tick = n.max((self.strikes - ticks as f64).floor());
        let mut p = last.clone();
        while tick < moment.min(self.strikes) {
            let was = p.pos;
            p.mind = Mind::WindUp {
                attack,
                t: secs(tick - self.since).min(total),
                total,
            };
            if p.pos.distance(place) >= 2e-3 {
                p.pos = step_back(ground, &p, place, samurai.at(tick)).unwrap_or(was);
            }
            tick += 1.0;
            if tick > moment {
                p.pos = p.pos.lerp(was, (tick - moment) as f32);
            }
        }
        p.pos - last.pos
    }

    /// The attacker at this moment, from the snapshots there are or, past the newest, from what is known to come.
    fn piece(
        &self,
        track: &Track,
        moment: f64,
        ground: Ground,
        samurai: Samurais,
    ) -> Option<Piece> {
        let (n, last) = track.samples.back()?;
        let back = self.steps_back(track, (*n as f64, last), moment, ground, samurai);
        self.piece_from(track, moment, ground, back)
    }

    /// The same, for somebody who is that far from where they were last seen before they strike.
    fn piece_from(&self, track: &Track, moment: f64, ground: Ground, back: Vec2) -> Option<Piece> {
        let (n, last) = track.samples.back()?;
        let n = *n as f64;
        if moment <= n {
            let mut p = piece_at(&track.samples, moment)?;
            // Between two snapshots it still does what it did in the first of them.
            let winds = matches!(p.mind, Mind::WindUp { .. });
            let (attack, broken) = (self.attack, self.broken.is_some());
            if !broken && (self.since..self.strikes).contains(&moment) && !winds {
                let next = track.samples.iter().find(|s| s.0 as f64 >= moment);
                p.aim = next.map_or(p.aim, |s| s.1.aim);
                p.homeward = false;
                p.mind = Mind::WindUp {
                    attack,
                    t: secs(moment - self.since),
                    total: secs(self.strikes - self.since),
                };
            }
            return Some(p);
        }
        if self.broken.is_some() || n >= self.over {
            return Some(blend::piece_onward(last, secs(moment - n)));
        }
        let timing = timing_of(self.attack, last);
        let mut p = last.clone();
        p.pos += back;
        let after = secs(moment - n);
        if p.y > 0.0 || p.vy != 0.0 {
            p.y = (last.y + last.vy * after - GRAVITY * after * after / 2.0).max(0.0);
        }
        p.vel = Vec2::ZERO;
        if moment < self.strikes {
            let t = secs(moment - self.since);
            if let Mind::WindUp { t: now, total, .. } = &mut p.mind {
                *now = t.clamp(0.0, *total);
            }
            p.yaw = turn_towards(last.yaw, last.aim, TURNING * after);
            return Some(p);
        }
        let from = n.max(self.strikes);
        let until = moment.min(self.over);
        let lasts = (self.over - self.strikes).max(1.0);
        p.yaw = if n >= self.strikes {
            last.yaw
        } else {
            last.aim
        };
        let speed = if let Some(way) = &self.way {
            let share = |tick: f64| (tick - way.from as f64) / way.ticks.max(1) as f64;
            let (place, heading) = along(way, share(until));
            // Wherever it has been seen on its way, it is as far off it as it was then.
            let off = Some(last.pos - along(way, share(n)).0);
            let off = off.filter(|o| n >= self.strikes && o.length() < TOO_FAR);
            let off = off.unwrap_or(Vec2::ZERO);
            p.pos = place + off;
            p.yaw = heading.unwrap_or(p.yaw);
            let points = way.points.windows(2).take(way.count.max(1) as usize - 1);
            let length: f32 = points.map(|w| w[0].distance(w[1])).sum();
            length / secs(lasts)
        } else {
            let speed = timing.travel / secs(lasts);
            // A tick at a time, as the rules do it.
            let steps = (until - from).ceil().clamp(0.0, STEPS);
            for _ in 0..if speed > 0.0 { steps as u32 } else { 0 } {
                let step = dir(p.yaw) * speed * secs((until - from) / steps);
                p.pos = collide_on(ground, p.pos + step, radius_of(p.shape), false, true);
            }
            speed
        };
        p.aim = p.yaw;
        p.mind = if moment < self.over {
            p.vel = dir(p.yaw) * speed.min(FASTEST);
            Mind::Strike {
                attack: self.attack,
                t: secs(moment - self.strikes),
                total: secs(lasts),
            }
        } else {
            Mind::Recover {
                t: secs(moment - self.over).min(timing.recover),
                total: timing.recover,
            }
        };
        Some(p)
    }

    /// Ticks in which a correction is to be over: so many, but as the blow begins if that is sooner, and in the first pictures of it if it is too late
    /// for that.
    fn within(&self, own: f64, ticks: f64, most: f64) -> f64 {
        let blow = self.strikes - own;
        let left = [blow, blow + MAKES_UP * ticks.max(1.0)];
        let left = left.into_iter().find(|l| *l > 0.0);
        let left = left.filter(|_| self.broken.is_none());
        most.min(left.unwrap_or(most))
    }

    /// What is hidden now.
    fn hidden(&self) -> Vec2 {
        self.off.0 * (self.fades.0 / self.fades.1).max(0.0) as f32
    }

    /// From `was`, as it was shown, to what is right: the difference fades within so many ticks.
    fn hide(&mut self, was: (Vec2, f32), is: &Piece, within: f64) {
        let (place, yaw) = (was.0 - is.pos, turn(is.yaw, was.1));
        if place.length() < 1e-3 && yaw.abs() < 1e-2 {
            return;
        }
        let share = (self.fades.0 / self.fades.1).max(0.0) as f32;
        self.off = (self.off.0 * share + place, self.off.1 * share + yaw);
        self.fades = (within, within);
        if self.off.0.length() > TOO_FAR {
            self.fades.0 = 0.0;
        }
    }
}

/// An arm or a hand with a circle: somebody is about to throw it, or has. It is let go of, flies and comes down by the own clock, as the circle fills by
/// that. Until then it is in the hand that is shown, not in the one of a moment ago.
struct Toss {
    spot: Vec2,
    lands: f64,
    by: PieceId,
    /// Where it was as it was let go of.
    from: Vec2,
    /// The host's word that nothing comes of it is of this tick.
    broken: Option<f64>,
    /// The moment it was last shown at, and where it was then.
    last: Option<(f64, Vec2, f32)>,
    /// What is still to be hidden of what turned out different, over the ground and in height, and for how many ticks out of how many.
    off: (Vec2, f32),
    fades: (f64, f64),
    let_go: bool,
    down: bool,
}

/// The circle under what is thrown or about to be, by the newest word of it, and that word's tick.
fn thrown_ring(track: &Track) -> Option<(u32, &Record, sev_sim::Circle)> {
    let (n, record) = track.last.as_ref()?;
    let ring = record.circle().filter(|_| record.attack().is_none())?;
    Some((*n, record, ring))
}

/// Whoever was to throw it does not, by newer word than there is of it itself: the two may come in different packets.
fn is_called_off(tracks: &BTreeMap<PieceId, Track>, (n, lands): (u32, u32), by: PieceId) -> bool {
    let holder = tracks.get(&by).and_then(|t| t.last.as_ref());
    holder.is_some_and(|(told, record)| {
        let throws = record.attack().is_some_and(|a| a.kind == AttackKind::Throw);
        *told > n && told.saturating_add(air_ticks()) < lands && !throws
    })
}

fn holder(p: &Piece) -> Option<PieceId> {
    match p.mind {
        Mind::Held { by } => Some(by),
        _ => None,
    }
}

impl Toss {
    fn release(&self) -> f64 {
        self.lands - air_ticks() as f64
    }

    /// How it is at a moment from which it has been let go of, by all that is known now.
    fn piece(&self, track: &Track, moment: f64) -> Option<Piece> {
        let (n, last) = track.samples.back()?;
        if self.broken.is_some() || *n as f64 >= self.lands && moment >= self.lands {
            return if moment <= *n as f64 {
                piece_at(&track.samples, moment)
            } else {
                Some(blend::piece_onward(last, secs(moment - *n as f64)))
            };
        }
        let mut p = last.clone();
        p.homeward = false;
        if moment >= self.lands {
            let t = secs(moment - self.lands);
            let up = tune::STALL_POP * t - GRAVITY * t * t / 2.0;
            (p.pos, p.y) = (self.spot, up.max(0.0));
            (p.vel, p.vy) = (Vec2::ZERO, 0.0);
            let total = tune::THROW_LIES;
            p.mind = Mind::Tumble {
                t: t.min(total),
                total,
            };
            return Some(p);
        }
        // It flies evenly: wherever it has been seen in the air says where it came from.
        let seen = track
            .samples
            .iter()
            .find(|s| matches!(s.1.mind, Mind::Thrown { .. }) && (s.0 as f64) < self.lands - 1.0);
        let all = air_ticks() as f64;
        let share = |at: f64| ((at - self.release()) / all) as f32;
        let from = seen.map_or(self.from, |(n, p)| {
            self.spot + (p.pos - self.spot) / (1.0 - share(*n as f64))
        });
        (p.pos, p.y) = arc(from, self.spot, share(moment));
        p.vel = ((self.spot - from) / tune::THROW_AIR).clamp_length_max(2.0 * FASTEST);
        p.vy = 0.0;
        p.mind = Mind::Thrown {
            t: secs(moment - self.release()).max(0.0),
            total: secs(all),
        };
        Some(p)
    }

    fn hidden(&self) -> (Vec2, f32) {
        let share = (self.fades.0 / self.fades.1).max(0.0) as f32;
        (self.off.0 * share, self.off.1 * share)
    }

    /// What was shown there and is here now goes over in so many ticks, and before it comes down.
    fn hide(&mut self, was: (Vec2, f32), is: (Vec2, f32), own: f64, most: f64) {
        let by = (was.0 - is.0, was.1 - is.1);
        if by.0.length() + by.1.abs() < 2e-3 {
            return;
        }
        let held = self.hidden();
        self.off = (held.0 + by.0, held.1 + by.1);
        let left = self.lands - own;
        let within = if self.broken.is_none() && left > 0.0 {
            most.min(left)
        } else {
            most
        };
        self.fades = (within, within);
    }
}

/// A blow that has hurt this phone's own samurai and was never drawn: it is drawn as soon as there is word of it.
struct Replay {
    piece: PieceId,
    attack: AttackKind,
    left: f64,
    lasts: f64,
}

type Given = VecDeque<(PieceId, AttackKind, f64)>;

fn is_among(given: &Given, who: PieceId, what: AttackKind, at: f64) -> bool {
    let mut same = given.iter().filter(|g| (g.0, g.1) == (who, what));
    same.any(|g| (g.2 - at).abs() < 4.0)
}

fn note(given: &mut Given, blow: (PieceId, AttackKind, f64)) {
    given.push_back(blow);
    if given.len() > MOST_GIVEN {
        given.pop_front();
    }
}

/// What is shown ahead of the others, and the events that go with it.
#[derive(Default)]
pub struct Ahead {
    leads: BTreeMap<PieceId, Lead>,
    tosses: BTreeMap<PieceId, Toss>,
    /// The last blows the host has told of, and the last that were drawn, each with its tick.
    told: VecDeque<(PieceId, AttackKind, u32)>,
    drawn: BTreeMap<PieceId, f64>,
    replays: Vec<Replay>,
    /// Blows given here on the own clock, by who strikes, with what and when: the host's word of the same is old news.
    given: Given,
    /// Blows given here at the host's word: the own clock does not give them again.
    given_late: Given,
    /// Those of them whose attack the host then said had come to nothing, or ended early.
    #[cfg(test)]
    pub taken_back: Vec<(PieceId, AttackKind, f64)>,
    /// Every blow the host has told of.
    #[cfg(test)]
    pub heard: Vec<(PieceId, AttackKind, u32)>,
}

impl Ahead {
    /// How much of a correction of this attack is still hidden, in metres.
    #[cfg(test)]
    pub fn hides(&self, piece: PieceId) -> f32 {
        self.leads.get(&piece).map_or(0.0, |l| l.hidden().length())
    }

    /// The moment at which this attack was shown last.
    #[cfg(test)]
    pub fn moment(&self, piece: PieceId) -> Option<f64> {
        self.leads.get(&piece)?.last.map(|l| l.0)
    }

    pub fn is_shown(&self, piece: PieceId) -> bool {
        self.leads.contains_key(&piece)
    }

    /// The host's word of a blow, as it comes in.
    pub fn hear(&mut self, tick: u32, event: &Event) {
        if let Event::Strike { piece, attack } = *event {
            #[cfg(test)]
            self.heard.push((piece, attack, tick));
            self.told.push_back((piece, attack, tick));
            if self.told.len() > MOST_GIVEN {
                self.told.pop_front();
            }
        }
    }

    /// `piece` has hurt this phone's own samurai in this tick. Whoever is hurt sees by whom.
    pub fn has_hurt(&mut self, tick: u32, piece: PieceId, own: f64) {
        // Each new one looks through all that wait.
        if self.replays.len() >= MOST_GIVEN {
            return;
        }
        let blow = self.told.iter().rev();
        let Some(&(_, attack, at)) = blow.into_iter().find(|t| t.0 == piece && t.2 <= tick) else {
            return;
        };
        let seen = self
            .drawn
            .get(&piece)
            .is_some_and(|d| *d >= at as f64 - 1.0);
        // It may be about to be: its own clock has not got there yet.
        let comes = self
            .leads
            .get(&piece)
            .is_some_and(|l| l.broken.is_none() && own < l.over);
        if seen || comes || self.replays.iter().any(|r| r.piece == piece) {
            return;
        }
        self.replays.push(Replay {
            piece,
            attack,
            left: REPLAY,
            lasts: REPLAY,
        });
    }

    /// This event of the host's has been given here already.
    pub fn is_known(&self, tick: u32, event: &Event) -> bool {
        match *event {
            Event::Strike { piece, attack } => is_among(&self.given, piece, attack, tick as f64),
            Event::Slammed { piece, .. } => {
                is_among(&self.given, piece, AttackKind::Slam, tick as f64)
            }
            Event::Thrown { piece, .. } | Event::CameDown { piece, .. } => {
                is_among(&self.given, piece, AttackKind::Throw, tick as f64)
            }
            _ => false,
        }
    }

    /// This event of the host's is given now. If the game stands still in the middle of an attack, that is before the own clock comes to it.
    pub fn is_given(&mut self, tick: u32, event: &Event) {
        if let Event::Strike { piece, attack } = *event {
            note(&mut self.given_late, (piece, attack, tick as f64));
        }
        if let Event::Thrown { piece, .. } | Event::CameDown { piece, .. } = *event {
            note(
                &mut self.given_late,
                (piece, AttackKind::Throw, tick as f64),
            );
        }
    }

    /// Put every announced attack where it belongs by the `own` clock, in a world that shows everybody at the moment `at`. `ticks` have gone by since
    /// the last time, and `samurai` are who could be in the way of an attacker. Without an own clock, as while the game stands still, everybody falls
    /// back to the others.
    pub fn show(
        &mut self,
        tracks: &BTreeMap<PieceId, Track>,
        (at, own): (f64, Option<f64>),
        samurai: Samurais,
        ticks: f64,
        world: &mut World,
        out: &mut Vec<Event>,
    ) {
        self.show_marks(tracks, own.unwrap_or(at), world);
        let ground = world.ground();
        for p in &mut world.pieces {
            let track = tracks.get(&p.id);
            let newest = track.and_then(|t| Some((t, t.last.as_ref()?)));
            let attack = newest.and_then(|(_, (_, r))| r.attack());
            let attack = attack.filter(|a| newest.is_some_and(|(_, (n, _))| is_one(a, *n)));
            let mut fresh = false;
            let is_new = self.leads.len() < MOST_AHEAD && !self.leads.contains_key(&p.id);
            if let (true, Some((_, (_, r))), Some(a), Some(own)) = (is_new, newest, &attack, own) {
                let lead = Lead::new(own, at, a, p, r.way());
                if own < lead.over && at < lead.over {
                    self.leads.insert(p.id, lead);
                    fresh = true;
                }
            }
            let Some(lead) = self.leads.get_mut(&p.id) else {
                continue;
            };
            let (held, drawn) = (lead.hidden(), lead.last.map(|l| l.1 + lead.hidden()));
            lead.fades.0 = (lead.fades.0 - ticks).max(0.0);
            let fades = lead.hidden();
            let mut breaks = false;
            if lead.broken.is_none() {
                let said = newest.map(|(t, (n, r))| {
                    let now = t.samples.back().map_or(&*p, |s| &s.1);
                    (
                        *n as f64,
                        lead.is_so(*n as f64, attack.as_ref(), now, r.way()),
                    )
                });
                breaks = own.is_none() || said.is_none_or(|s| !s.1);
                #[cfg(test)]
                if breaks && lead.struck {
                    self.taken_back.push((p.id, lead.attack, lead.strikes));
                }
                if breaks {
                    lead.broken = Some(said.map_or(at, |s| s.0));
                }
            }
            let clock = own.unwrap_or(at);
            let moment = lead.clock(clock, at);
            let show = |lead: &Lead, moment: f64| {
                // Level with the others it is what they are.
                let there = track.filter(|_| moment > at);
                let ahead = there.and_then(|t| lead.piece(t, moment, ground, samurai));
                ahead.unwrap_or_else(|| p.clone())
            };
            let now = show(lead, moment);
            let within = |lead: &Lead, most: f64| lead.within(clock, ticks, most);
            match lead.last {
                _ if fresh => lead.hide((p.pos, p.yaw), &now, within(lead, SET_OUT)),
                Some((_, place, yaw)) if breaks => {
                    lead.hide((place, yaw), &now, within(lead, GIVE_WAY))
                }
                // The same moment as before looks different by what is known now.
                Some((before, place, yaw)) => {
                    let then = show(lead, before.max(at));
                    if before > at {
                        lead.hide((place, yaw), &then, within(lead, GIVE_WAY));
                    }
                }
                None => {}
            }
            lead.last = Some((moment, now.pos, now.yaw));
            let share = (lead.fades.0 / lead.fades.1) as f32;
            p.yaw = turn(0.0, now.yaw + lead.off.1 * share);
            let mut hides = lead.hidden();
            // What has come to nothing gives way in a tenth of a second, however far that is.
            let goes_on = lead.broken.is_none() && lead.off.0.length() <= TOO_FAR;
            if let Some(drawn) = drawn.filter(|_| goes_on) {
                // What a word has put elsewhere in this picture is hidden whole.
                let all = held + (hides - fades);
                let some = hidden(now.pos, drawn, (all, hides), ticks);
                if some != hides {
                    hides = some;
                    lead.off = (some, lead.off.1 * share);
                    lead.fades = (1.0, 1.0);
                    let left = within(lead, GIVE_WAY);
                    // Later than that it goes on as fast as may be.
                    let left = if clock < lead.strikes + GIVE_WAY {
                        left
                    } else {
                        1.0
                    };
                    lead.fades = (left, left);
                }
            }
            p.pos = now.pos + hides;
            (p.y, p.vel, p.vy) = (now.y, now.vel, now.vy);
            (p.aim, p.mind, p.homeward) = (now.aim, now.mind, now.homeward);
            if lead.broken.is_none() && !lead.struck && clock >= lead.strikes {
                lead.struck = true;
                let attack = lead.attack;
                // The same attack is shown ahead twice if the game stood still in the middle of it.
                let is_in = |given: &Given| is_among(given, p.id, attack, lead.strikes);
                let is_new = !is_in(&self.given) && !is_in(&self.given_late);
                if is_new {
                    let piece = p.id;
                    out.push(Event::Strike { piece, attack });
                    note(&mut self.given, (piece, attack, lead.strikes));
                }
                if is_new && attack == AttackKind::Slam {
                    let ring = newest.and_then(|(_, (_, r))| r.circle());
                    out.push(Event::Slammed {
                        piece: p.id,
                        pos: ring.map_or(p.pos, |c| c.at),
                    });
                }
            }
            if lead.is_done(clock, at) {
                self.leads.remove(&p.id);
            }
        }
        self.show_thrown(tracks, (at, own), ticks, world, out);
        for r in &mut self.replays {
            if let Ok(i) = world.pieces.binary_search_by_key(&r.piece, |p| p.id) {
                world.pieces[i].mind = Mind::Strike {
                    attack: r.attack,
                    t: secs((r.lasts - r.left).max(0.0)),
                    total: secs(r.lasts),
                };
            }
            r.left -= ticks.max(0.01);
        }
        self.replays.retain(|r| r.left > 0.0);
        for p in &world.pieces {
            if matches!(p.mind, Mind::Strike { .. }) {
                let moment = match self.leads.get(&p.id) {
                    Some(Lead {
                        last: Some((m, ..)),
                        ..
                    }) => *m,
                    _ => at,
                };
                self.drawn.insert(p.id, moment);
            }
        }
        let here = |id: &PieceId| world.pieces.binary_search_by_key(id, |p| p.id).is_ok();
        self.drawn.retain(|id, _| here(id));
        self.leads.retain(|id, _| here(id));
    }

    /// What is about to be thrown, what flies and what has just come down. Whoever throws it is shown already.
    fn show_thrown(
        &mut self,
        tracks: &BTreeMap<PieceId, Track>,
        (at, own): (f64, Option<f64>),
        ticks: f64,
        world: &mut World,
        out: &mut Vec<Event>,
    ) {
        for i in 0..world.pieces.len() {
            let id = world.pieces[i].id;
            let Some(track) = tracks.get(&id) else {
                continue;
            };
            let ring = thrown_ring(track);
            let (shown, y) = (world.pieces[i].pos, world.pieces[i].y);
            let mut fresh = false;
            if let (Some((_, _, c)), Some(own)) = (&ring, own) {
                let lands = c.lands as f64;
                let is_new = !self.tosses.contains_key(&id) && self.tosses.len() < MOST_THROWN;
                if is_new && at < lands && own < lands + SETTLE {
                    fresh = true;
                    self.tosses.insert(
                        id,
                        Toss {
                            spot: c.at,
                            lands,
                            by: 0,
                            from: shown,
                            broken: None,
                            last: None,
                            off: (Vec2::ZERO, 0.0),
                            fades: (0.0, GIVE_WAY),
                            let_go: false,
                            down: false,
                        },
                    );
                }
            }
            let Some(toss) = self.tosses.get_mut(&id) else {
                continue;
            };
            let clock = own.unwrap_or(at);
            toss.fades.0 = (toss.fades.0 - ticks).max(0.0);
            let was = toss.last.map(|l| (l.1, l.2));
            let newest = track.last.as_ref().map_or(at, |l| l.0 as f64);
            let mut breaks = false;
            if toss.broken.is_none() {
                let same = |c: &sev_sim::Circle| c.lands as f64 == toss.lands;
                match ring.filter(|r| same(&r.2)) {
                    Some((n, record, c)) => {
                        toss.spot = c.at;
                        toss.by = holder(&record.piece(n)).unwrap_or(toss.by);
                        breaks = is_called_off(tracks, (n, c.lands), toss.by);
                    }
                    None => breaks = newest < toss.lands - 0.5,
                }
                breaks |= own.is_none();
                if breaks {
                    toss.broken = Some(if own.is_none() { at } else { newest });
                }
            }
            let mut now = world.pieces[i].clone();
            let moment = match toss.broken {
                Some(n) => at.max(n),
                None if clock < toss.lands => clock.max(at),
                None => {
                    let level = ((clock - toss.lands) / SETTLE).min(1.0);
                    let moment = clock - (clock - at) * level;
                    moment.max(at).max(toss.last.map_or(at, |l| l.0))
                }
            };
            if toss.broken.is_none() && clock < toss.release() {
                // In the hand of whoever is about to throw it, as that is shown.
                let there = holder(&now).filter(|by| self.leads.contains_key(by));
                let there = there.and_then(|by| {
                    let k = world.pieces.binary_search_by_key(&by, |p| p.id).ok()?;
                    let then = piece_at(&tracks.get(&by)?.samples, at)?;
                    let turned = Vec2::from_angle(-turn(then.yaw, world.pieces[k].yaw));
                    Some(world.pieces[k].pos + turned.rotate(now.pos - then.pos))
                });
                now.pos = there.unwrap_or(now.pos);
                toss.from = now.pos;
            } else if moment > at {
                now = toss.piece(track, moment).unwrap_or(now);
                if fresh {
                    toss.hide((shown, y), (now.pos, now.y), clock, SET_OUT);
                }
            }
            if let (true, Some(was)) = (breaks, was) {
                toss.hide(was, (now.pos, now.y), clock, GIVE_WAY);
            } else if let Some((before, pos, y)) =
                toss.last.filter(|l| l.0 >= toss.release() && l.0 > at)
            {
                // The same moment as before looks different by what is known now.
                if let Some(then) = toss.piece(track, before) {
                    toss.hide((pos, y), (then.pos, then.y), clock, GIVE_WAY);
                }
            }
            toss.last = Some((moment, now.pos, now.y));
            let off = toss.hidden();
            now.pos += off.0;
            now.y = Some(now.y + off.1)
                .filter(|y| y.is_finite())
                .map_or(0.0, |y| y.clamp(0.0, FURTHEST));
            // Where it came from is worked out from where it was seen, and what turned out different is hidden bit by bit. For a real throw that is a
            // hand's breadth, for words that contradict each other it could be hundreds of metres.
            now.pos = if now.pos.is_finite() {
                now.pos.clamp(Vec2::splat(-FURTHEST), Vec2::splat(FURTHEST))
            } else {
                toss.spot
            };
            world.pieces[i] = now;
            if toss.broken.is_none() {
                let (by, piece, pos) = (toss.by, id, toss.spot);
                let moments = [
                    (
                        toss.release(),
                        &mut toss.let_go,
                        Event::Thrown { by, piece },
                    ),
                    (toss.lands, &mut toss.down, Event::CameDown { piece, pos }),
                ];
                for (when, told, event) in moments {
                    if *told || clock < when {
                        continue;
                    }
                    *told = true;
                    let is_in = |given: &Given| is_among(given, id, AttackKind::Throw, when);
                    if !is_in(&self.given) && !is_in(&self.given_late) {
                        out.push(event);
                        note(&mut self.given, (id, AttackKind::Throw, when));
                    }
                }
            }
            let level = match toss.broken {
                Some(n) => at >= n,
                None => clock >= toss.lands + SETTLE,
            };
            if level && toss.fades.0 <= 0.0 {
                self.tosses.remove(&id);
            }
        }
        let here = |id: &PieceId| world.pieces.binary_search_by_key(id, |p| p.id).is_ok();
        self.tosses.retain(|id, _| here(id));
    }

    /// The lines and circles on the floor, as soon as there is word of them and until the blow is over. Their ticks are told so that what is left
    /// until then is right by the clock of the world they are put in.
    fn show_marks(&self, tracks: &BTreeMap<PieceId, Track>, own: f64, world: &mut World) {
        (world.ways, world.circles) = Default::default();
        let tick = world.tick;
        let told = |when: u32| {
            let left = (when as f64 - own).round() as i64;
            (tick as i64 + left).clamp(0, u32::MAX as i64) as u32
        };
        for p in &world.pieces {
            let Some((_, record)) = tracks.get(&p.id).and_then(|t| t.last.as_ref()) else {
                continue;
            };
            if self.leads.get(&p.id).is_some_and(|l| l.broken.is_some()) {
                continue;
            }
            if let Some(way) = record.way() {
                if own < way.from as f64 + way.ticks as f64 {
                    world.ways.push(Way {
                        from: told(way.from),
                        ..way
                    });
                }
            }
            let track = tracks.get(&p.id);
            let thrown = track.and_then(thrown_ring);
            let off = thrown.as_ref().is_some_and(|(n, r, c)| {
                holder(&r.piece(*n)).is_some_and(|by| is_called_off(tracks, (*n, c.lands), by))
            });
            // Fists are down in the tick after the last of theirs, what is thrown is so in its own.
            let over = if thrown.is_some() { 0.0 } else { 1.0 };
            if let Some(circle) = record.circle().filter(|_| !off) {
                if own < circle.lands as f64 + over {
                    world.circles.push(sev_sim::Circle {
                        lands: told(circle.lands),
                        ..circle
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::numbers::attack_of;
    use crate::record::records;
    use glam::vec2;
    use sev_sim::cut::shape_of;
    use sev_sim::tune::LATE_MOST;
    use sev_sim::{Parts, RunConfig, Scenario, Sim};

    /// Whatever goes somewhere as it strikes and has no line on the floor is worked out a tick at a time, to its end.
    #[test]
    fn no_lunge_without_a_way_takes_longer_than_is_worked_out() {
        use AttackKind::*;
        let every: Vec<AttackKind> = (0..32).filter_map(attack_of).collect();
        let world = Sim::new(RunConfig::default()).world().clone();
        let mut longest = (0.0, Swat);
        for (kind, parts, _) in attackers() {
            let mut sim = Sim::new(RunConfig::default());
            sim.world_mut().clone_from(&world);
            sim.spawn_zombie(kind, vec2(0.0, 3.0), 0.0);
            let mut p = sim.world().pieces[0].clone();
            (p.parts, p.shape) = (parts, shape_of(parts));
            // These four are told with the way they run: see `World::ways`.
            let has_none = |a: &AttackKind| !matches!(a, Dash | LegCharge | Hop | Ram);
            for attack in every.iter().copied().filter(has_none) {
                let timing = timing_of(attack, &p);
                let ticks = (timing.active / DT).round() as f64;
                if timing.travel > 0.0 && ticks > longest.0 {
                    longest = (ticks, attack);
                }
            }
        }
        println!("the longest: {longest:?}, worked out {STEPS}");
        assert!(longest.0 >= 20.0 && longest.0 <= STEPS, "{longest:?}");
    }

    /// Everybody who attacks, whole and in parts, and from how far.
    fn attackers() -> [(ZombieKind, Parts, f32); 22] {
        use ZombieKind::*;
        let (all, torso, bare) = (
            Parts::ALL,
            Parts::ALL.without(Parts::LEGS),
            Parts::HEAD_TORSO,
        );
        let hand = Parts::PALM_L.with(Parts::FINGERS_L);
        let arm = Parts::ARM_L.with(hand);
        [
            (Shuffler, all, 1.2),
            (Shuffler, torso, 1.1),
            (Shuffler, bare, 1.0),
            (Shuffler, Parts::LEGS, 0.9),
            (Shuffler, Parts::LEG_L, 0.9),
            (Shuffler, arm, 0.9),
            (Shuffler, Parts::ARM_L, 0.66),
            (Shuffler, hand, 0.66),
            (Shuffler, Parts::PALM_L, 0.8),
            (Shuffler, Parts::FINGERS_L, 1.5),
            (Hugger, all, 1.4),
            (Sprinter, all, 6.0),
            (Sprinter, Parts::LEGS, 6.0),
            (Sprinter, Parts::LEG_L, 3.0),
            (Boxer, all, 1.6),
            (Boxer, torso, 1.4),
            (Boxer, arm, 1.3),
            (Boxer, hand, 1.2),
            (Rammer, all, 6.0),
            (Rammer, Parts::LEGS, 5.0),
            (Rammer, torso, 1.6),
            (Lobber, all, 6.0),
        ]
    }

    /// The tick in which each attack strikes, and the one in which that is over, are known from its first moment on, to the tick, however much longer it
    /// winds up for somebody who sees it late: told of the real rules, which do not count in whole ticks.
    #[test]
    fn the_end_of_every_attack_is_known_to_the_tick() {
        let mut seen = Vec::new();
        for (kind, parts, dist) in attackers() {
            for late in 0..=LATE_MOST {
                let mut sim = Sim::new(RunConfig {
                    seed: 4,
                    scenario: Scenario::Quiet,
                    ..RunConfig::default()
                });
                sim.set_late(0, late);
                let me = vec2(0.0, 6.0);
                if kind == ZombieKind::Lobber {
                    // It needs something to throw.
                    sim.spawn_zombie(ZombieKind::Shuffler, me - vec2(1.0, dist), 0.0);
                    let p = sim.world_mut().pieces.last_mut().unwrap();
                    let arm = Parts::ARM_L.with(Parts::PALM_L).with(Parts::FINGERS_L);
                    (p.parts, p.shape, p.mind) = (arm, shape_of(arm), Mind::Roam);
                }
                let id = sim.spawn_zombie(kind, me - vec2(0.0, dist), 0.0);
                let p = sim.world_mut().pieces.last_mut().unwrap();
                (p.parts, p.shape) = (parts, shape_of(parts));
                let who = format!("{kind:?} {parts:?}, {late} ticks late");
                // What was told of its wind-up and then of its strike, and when the strike it winds up to would be over.
                let mut told: Vec<Attack> = Vec::new();
                let (mut overs, mut ended) = (Vec::new(), 0);
                while ended < 2 {
                    assert!(sim.world().tick < 400, "{who}: it never struck");
                    let s = &mut sim.world_mut().players[0];
                    (s.pos, s.vel, s.balance, s.shield) = (me, Vec2::ZERO, 3, 1.0);
                    sim.step(&[]);
                    let now = sim.world().tick;
                    let all = records(sim.world());
                    let record = all.iter().find(|r| r.id == id).expect("it is there");
                    let attack = record.attack();
                    if let Some(last) = told.last().copied() {
                        if attack.is_none_or(|a| a.strikes != last.strikes) {
                            let ends: Vec<u32> = told.drain(..).map(|a| a.ends).collect();
                            let right = ends.iter().all(|end| *end == now);
                            assert!(right, "{:?} of a {who}: {now}, {ends:?}", last.kind);
                            ended += 1;
                        }
                    }
                    let Some(attack) = attack else { continue };
                    if !attack.strikes {
                        let lead = Lead::new(
                            now as f64,
                            now as f64,
                            &attack,
                            &record.piece(now),
                            record.way(),
                        );
                        overs.push(lead.over);
                    }
                    seen.push(attack.kind);
                    told.push(attack);
                }
                let over = sim.world().tick as f64;
                assert!(overs.iter().all(|o| *o == over), "{who}: {over}, {overs:?}");
            }
        }
        // Nobody drums on the ground yet.
        let mut every = (0..).map_while(attack_of);
        assert!(every.all(|a| a == AttackKind::Thump || seen.contains(&a)));
    }

    /// The last ticks there can be: a word from there is reckoned with like any other.
    #[test]
    fn a_throw_told_of_in_the_last_tick_there_is() {
        let mut sim = Sim::new(RunConfig {
            scenario: Scenario::Quiet,
            ..RunConfig::default()
        });
        sim.spawn_zombie(sev_sim::ZombieKind::Lobber, vec2(0.0, 3.0), 0.0);
        let mut world = sim.world().clone();
        world.pieces.drain(..world.pieces.len() - 1);
        (world.pieces[0].id, world.pieces[0].mind) = (7, Mind::Roam);
        for (told, lands, off) in [
            (100, 200, true),
            (100, 100 + air_ticks(), false),
            (u32::MAX, u32::MAX, false),
            (u32::MAX - 1, u32::MAX, false),
        ] {
            let mut tracks = BTreeMap::new();
            world.tick = told;
            let record = records(&world).remove(0);
            tracks.insert(
                7,
                Track {
                    last: Some((told, record)),
                    ..Default::default()
                },
            );
            assert_eq!(
                is_called_off(&tracks, (told - 1, lands), 7),
                off,
                "{told} {lands}"
            );
        }
    }
}
