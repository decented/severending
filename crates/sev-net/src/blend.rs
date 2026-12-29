//! In-between states: the world between two ticks (host) or two snapshots (guest).

use glam::Vec2;
use sev_sim::tune::{STALL_DOWN, STALL_FALL, STALL_REST, STALL_RISE};
use sev_sim::{Mind, Piece, Samurai, Stall, Stance, World, DT};
use std::f32::consts::{PI, TAU};

/// The shortest turn from `a` to `b`.
pub fn turn(a: f32, b: f32) -> f32 {
    (b - a + PI).rem_euclid(TAU) - PI
}

fn mix(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}

fn mix_angle(a: f32, b: f32, f: f32) -> f32 {
    let turned = a + turn(a, b) * f;
    turn(0.0, turned)
}

/// Seconds since this state of mind began.
pub fn mind_time(mind: &Mind) -> Option<f32> {
    match *mind {
        Mind::Roam | Mind::Held { .. } => None,
        Mind::Drum { t }
        | Mind::Away { t, .. }
        | Mind::Thrown { t, .. }
        | Mind::Arrive { t }
        | Mind::Tumble { t, .. }
        | Mind::Tripped { t, .. }
        | Mind::WindUp { t, .. }
        | Mind::Strike { t, .. }
        | Mind::Recover { t, .. } => Some(t),
    }
}

fn mind_at(mind: Mind, now: f32) -> Mind {
    let mut mind = mind;
    match &mut mind {
        Mind::Roam | Mind::Held { .. } => {}
        Mind::Arrive { t } | Mind::Drum { t } => *t = now.max(0.0),
        Mind::Tumble { t, total }
        | Mind::Tripped { t, total }
        | Mind::WindUp { t, total, .. }
        | Mind::Strike { t, total, .. }
        | Mind::Recover { t, total }
        | Mind::Away { t, total }
        | Mind::Thrown { t, total } => *t = now.clamp(0.0, total.max(0.0)),
    }
    mind
}

fn stance_time(stance: &Stance) -> Option<f32> {
    match *stance {
        Stance::Free => None,
        Stance::Slash { t, .. }
        | Stance::Spin { t, .. }
        | Stance::Jump { t }
        | Stance::Roll { t, .. }
        | Stance::Stumble { t }
        | Stance::Down { t }
        | Stance::Rising { t }
        | Stance::Away { t } => Some(t),
    }
}

fn stance_at(stance: Stance, now: f32) -> Stance {
    let mut stance = stance;
    match &mut stance {
        Stance::Free => {}
        Stance::Slash { t, .. }
        | Stance::Spin { t, .. }
        | Stance::Jump { t }
        | Stance::Roll { t, .. }
        | Stance::Stumble { t }
        | Stance::Down { t }
        | Stance::Rising { t }
        | Stance::Away { t } => *t = now.max(0.0),
    }
    stance
}

/// Where a timed state stands at `after` seconds past `a`, `gap` seconds before which `b` holds. A state that began in between tells when by its
/// own clock, so the change shows on the right frame however far apart the two are. `true` means already in `b`'s state.
fn switched(a: Option<f32>, b: Option<f32>, same: bool, after: f32, gap: f32) -> (bool, f32) {
    let left = gap - after;
    match (a, b) {
        (Some(a), Some(b)) if same && b >= a => (
            after >= gap,
            mix(a, b, if gap > 0.0 { after / gap } else { 1.0 }),
        ),
        (a, Some(b)) if b < gap => {
            if b >= left {
                (true, b - left)
            } else {
                (false, a.unwrap_or(0.0) + after)
            }
        }
        (a, b) if after >= gap => (true, b.or(a).unwrap_or(0.0)),
        (a, _) => (false, a.unwrap_or(0.0) + after),
    }
}

/// Too far to have walked: moved by the rules, not by its feet.
fn jumped(a: Vec2, b: Vec2, gap: f32) -> bool {
    a.distance(b) > 2.0 + 20.0 * gap
}

/// A piece `after` seconds past `a` on its way to `b`, which holds `gap` seconds past `a`. Its parts and shape are `a`'s.
pub fn piece(a: &Piece, b: &Piece, after: f32, gap: f32) -> Piece {
    let f = if gap > 0.0 {
        (after / gap).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let same = std::mem::discriminant(&a.mind) == std::mem::discriminant(&b.mind);
    let (over, t) = switched(mind_time(&a.mind), mind_time(&b.mind), same, after, gap);
    let lead = if over { b } else { a };
    let mut out = a.clone();
    out.mind = mind_at(lead.mind, t);
    out.target = lead.target;
    out.homeward = lead.homeward;
    out.vel = lead.vel;
    out.vy = lead.vy;
    if jumped(a.pos, b.pos, gap) {
        (out.pos, out.y, out.yaw, out.aim) = (lead.pos, lead.y, lead.yaw, lead.aim);
        return out;
    }
    out.pos = a.pos.lerp(b.pos, f);
    out.y = mix(a.y, b.y, f);
    out.yaw = mix_angle(a.yaw, b.yaw, f);
    out.aim = if same {
        mix_angle(a.aim, b.aim, f)
    } else {
        lead.aim
    };
    out
}

/// A piece carried on (or back, for negative `after`) from one known state.
pub fn piece_onward(a: &Piece, after: f32) -> Piece {
    let mut out = a.clone();
    if let Some(t) = mind_time(&a.mind) {
        out.mind = mind_at(a.mind, t + after);
    }
    out.pos += a.vel * after;
    out.y = (a.y + a.vy * after).max(0.0);
    out
}

pub fn samurai(a: &Samurai, b: &Samurai, after: f32, gap: f32) -> Samurai {
    let f = if gap > 0.0 {
        (after / gap).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let same = std::mem::discriminant(&a.stance) == std::mem::discriminant(&b.stance);
    let (over, t) = switched(
        stance_time(&a.stance),
        stance_time(&b.stance),
        same,
        after,
        gap,
    );
    let lead = if over { b } else { a };
    let mut out = lead.clone();
    out.stance = stance_at(lead.stance, t);
    if jumped(a.pos, b.pos, gap) {
        return out;
    }
    out.pos = a.pos.lerp(b.pos, f);
    out.y = mix(a.y, b.y, f);
    out.yaw = mix_angle(a.yaw, b.yaw, f);
    out.rescue = if b.rescue >= a.rescue {
        mix(a.rescue, b.rescue, f)
    } else {
        lead.rescue
    };
    out
}

/// Seconds since the cut that set a stall going. None for one that stands ready.
fn stall_age(stall: Stall) -> Option<f32> {
    match stall {
        Stall::Up { rest } if rest <= 0.0 => None,
        Stall::Up { rest } => Some(STALL_FALL + STALL_DOWN + STALL_RISE + STALL_REST - rest),
        Stall::Falling { t } => Some(t),
        Stall::Down { left } => Some(STALL_FALL + STALL_DOWN - left),
        Stall::Rising { t } => Some(STALL_FALL + STALL_DOWN + t),
    }
}

fn stall_aged(age: f32) -> Stall {
    // Rounding must not hold back a change that is due on this very tick.
    let age = age + 1e-4;
    let (down, up) = (
        STALL_FALL + STALL_DOWN,
        STALL_FALL + STALL_DOWN + STALL_RISE,
    );
    match age {
        t if t < 0.0 => Stall::default(),
        t if t < STALL_FALL => Stall::Falling { t },
        t if t < down => Stall::Down { left: down - t },
        t if t < up => Stall::Rising { t: t - down },
        t => Stall::Up {
            rest: (up + STALL_REST - t).max(0.0),
        },
    }
}

/// A stall `after` seconds past `a`, given what is known of it later, and how much later than `a` that is. Only a cut comes as news: everything
/// else it does runs like clockwork.
pub fn stall(a: Stall, later: Option<(Stall, f32)>, after: f32) -> Stall {
    match (
        stall_age(a),
        later.and_then(|(b, gap)| Some((stall_age(b)?, gap))),
    ) {
        (Some(age), _) => stall_aged(age + after),
        (None, Some((age, gap))) => stall_aged(age - (gap - after)),
        (None, None) => a,
    }
}

/// The host's own view: `f` of the way from the last tick to this one. Whatever changed this tick has already changed.
pub fn world(prev: &World, cur: &World, f: f32, out: &mut World) {
    out.clone_from(cur);
    let ease = |x: f32, y: f32| mix_angle(x, y, f);
    for (o, p) in out.players.iter_mut().zip(&prev.players) {
        if !jumped(p.pos, o.pos, DT) {
            (o.pos, o.y, o.yaw) = (p.pos.lerp(o.pos, f), mix(p.y, o.y, f), ease(p.yaw, o.yaw));
        }
    }
    for (i, o) in out.pieces.iter_mut().enumerate() {
        // Pieces keep their places in the list, so the first guess is nearly always right.
        let known = prev
            .pieces
            .get(i)
            .filter(|p| p.id == o.id)
            .or_else(|| prev.pieces.iter().find(|p| p.id == o.id));
        if let Some(p) = known.filter(|p| !jumped(p.pos, o.pos, DT)) {
            (o.pos, o.y, o.yaw) = (p.pos.lerp(o.pos, f), mix(p.y, o.y, f), ease(p.yaw, o.yaw));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_that_began_in_between_shows_from_its_own_start() {
        // Roaming at 0, and at 0.1 s a wind-up already 0.04 s old: it began at 0.06.
        assert_eq!(switched(None, Some(0.04), false, 0.05, 0.1), (false, 0.05));
        let (over, t) = switched(None, Some(0.04), false, 0.07, 0.1);
        assert!(over && (t - 0.01).abs() < 1e-6);
        // The same state simply carries on.
        let (over, t) = switched(Some(0.2), Some(0.3), true, 0.05, 0.1);
        assert!(!over && (t - 0.25).abs() < 1e-6);
        // Began again: the second one's clock is behind the first's.
        assert!(!switched(Some(0.5), Some(0.02), true, 0.03, 0.1).0);
        assert!(switched(Some(0.5), Some(0.02), true, 0.09, 0.1).0);
    }

    #[test]
    fn a_stall_runs_like_clockwork_between_two_snapshots() {
        // Every tick of a stall's life, seen from snapshots further apart than any link needs.
        let mut life = vec![Stall::default(), Stall::Falling { t: 0.0 }];
        while *life.last().unwrap() != Stall::default() {
            life.push(life.last().unwrap().next());
        }
        assert!((1470..1490).contains(&life.len()), "{} ticks", life.len());
        let last = life.len() - 1;
        for gap in [1, 2, 4, 12, 30] {
            for from in 0..last {
                let to = (from + gap).min(last);
                for at in from..to {
                    let secs = |ticks: usize| ticks as f32 * DT;
                    let shown = stall(
                        life[from],
                        Some((life[to], secs(to - from))),
                        secs(at - from),
                    );
                    let same = std::mem::discriminant(&shown) == std::mem::discriminant(&life[at]);
                    assert!(same, "{shown:?} for {:?} at {at}, {gap} apart", life[at]);
                    if from > 0 {
                        assert_eq!(
                            std::mem::discriminant(&stall(life[from], None, secs(at - from))),
                            std::mem::discriminant(&life[at])
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn angles_take_the_short_way() {
        assert!((mix_angle(3.0, -3.0, 0.5).abs() - PI).abs() < 1e-5);
        assert!((turn(-3.0, 3.0) + (TAU - 6.0)).abs() < 1e-5);
    }
}
