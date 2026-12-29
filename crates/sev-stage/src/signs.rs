//! Lines and circles as they were announced: from the points, sizes and ticks in the world, and from nothing else.

use crate::actor::Actor;
use crate::fx;
use crate::math::*;
use glam::Vec2;
use sev_render::Decal;
use sev_render::DecalShape;
use sev_sim::{attack_shape, ram_of, tune, AttackKind, Band, Circle, Footprint, Mind, Piece, PieceId, Shape, Way, World};

/// So many ticks before it is run or lands, a line or circle begins to fill: the same filling is the same time left, whatever it is.
pub const FILLS: u32 = 72;

/// How far along a line it is run, in metres. `None` before and after.
pub fn run(w: &Way, tick: u32) -> Option<f32> {
    let gone = tick.checked_sub(w.from).filter(|t| *t < w.ticks as u32)?;
    Some(length(points(w)) * gone as f32 / w.ticks as f32)
}

pub fn points(w: &Way) -> &[Vec2] {
    &w.points[..(w.count as usize).min(w.points.len())]
}

fn length(points: &[Vec2]) -> f32 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Whether the line or the circle under a piece's attack is among those announced: then nothing else is drawn for it.
pub fn is_announced(world: &World, p: &Piece) -> bool {
    let (Mind::WindUp { attack, .. } | Mind::Strike { attack, .. }) = p.mind else { return false };
    // Its circle lies where the throw comes down, and is that of the part that is thrown.
    if attack == AttackKind::Throw {
        return true;
    }
    match attack_shape(attack, p.kind).1 {
        Footprint::Lane { .. } => world.ways.iter().any(|w| w.piece == p.id),
        Footprint::Circle { .. } => world.circles.iter().any(|c| c.piece == p.id),
        Footprint::Arc { .. } => false,
    }
}

/// How one gets past it, by the attack its piece is at. As long as that is not known: only out of the way, which is right whatever it is.
fn band(world: &World, piece: PieceId, round: bool) -> Band {
    let of = |p: &Piece| match p.mind {
        Mind::WindUp { attack, .. } | Mind::Strike { attack, .. } => Some(attack_shape(attack, p.kind)),
        _ => None,
    };
    let shape = world.pieces.iter().find(|p| p.id == piece).and_then(of);
    shape.filter(|s| matches!(s.1, Footprint::Circle { .. }) == round).map_or(Band::All, |s| s.0)
}

/// Full strength where it matters, fainter beyond, nothing far away.
fn strength(far: f32) -> Option<f32> {
    (far <= 24.0).then(|| lerp(1.0, 0.32, span(9.0, 13.0, far)))
}

/// As it was asked for in the settings: the second pair of colours, and no flashes.
#[derive(Clone, Copy)]
pub struct How {
    pub second: bool,
    pub calm: bool,
}

/// The heads on a line that no longer turns: half their width, and how far apart they are, in metres.
const HEAD: f32 = 0.50;
const HEADS_APART: f32 = 1.6;
/// How long the line flashes as it stops turning, in seconds.
const FLASH: f32 = 0.18;

/// For how long the line of a Rammer's run has stood, in seconds. `None` as long as it turns, and for every other line.
fn stood(world: &World, piece: PieceId) -> Option<f32> {
    let p = world.pieces.iter().find(|p| p.id == piece)?;
    ram_of(p, world.ground()).filter(|r| r.stands)?;
    match p.mind {
        Mind::WindUp { attack: AttackKind::Ram, t, .. } => Some(if p.shape == Shape::Whole { t - tune::RAM_TURNS } else { t }),
        _ => Some(f32::MAX),
    }
}

/// Solid heads along a line, pointing the way it will be run and lying still: it stands. They are used up with it. Pale, so that they are seen on either
/// pair of colours; the shape says it without any.
fn heads(w: &Way, gone: f32, near: f32, out: &mut Vec<Decal>) {
    let p = points(w);
    let (dir, long) = ((p[1] - p[0]).normalize_or_zero(), p[0].distance(p[1]));
    let half = HEAD.min(w.half * 0.8);
    let count = ((long - 2.0 * half) / HEADS_APART).max(0.0) as usize + 1;
    // From the end of the line backwards: there the last one always is.
    for k in 0..count {
        let at = long - half - 0.02 - k as f32 * HEADS_APART;
        if at - half > gone {
            let pos = p[0] + dir * at;
            let color = [1.0, 0.93, 0.78, 0.95 * near];
            out.push(Decal {
                shape: DecalShape::Arrow,
                pos: flat(pos),
                yaw: dir.x.atan2(dir.y),
                size: Vec2::splat(half),
                color,
                fill: 1.0,
                dashed: false,
            });
        }
    }
}

/// Everything announced, and whose it is. `focus` is where the player is.
pub fn draw(world: &World, focus: Vec2, how: How, out: &mut Vec<Decal>, whose: &mut Vec<(PieceId, std::ops::Range<usize>)>) {
    let second = how.second;
    let fill = |at: u32| (1.0 - at.saturating_sub(world.tick) as f32 / FILLS as f32).clamp(0.01, 1.0);
    for w in &world.ways {
        let points = points(w);
        if points.len() < 2 || world.tick >= w.from.saturating_add(w.ticks as u32) {
            continue;
        }
        let Some(near) = strength(distance_to(points, focus)) else { continue };
        let first = out.len();
        let band = band(world, w.piece, false);
        let gone = run(w, world.tick);
        let stood = stood(world, w.piece);
        // One that no longer turns is stronger as well.
        let strong = if stood.is_some() { 1.0 } else { 0.85 };
        match gone {
            Some(gone) => fx::way(points, gone, w.half, band, 1.0, 0.75 * near, second, out),
            None => fx::way(points, 0.0, w.half, band, fill(w.from), strong * near, second, out),
        }
        if let Some(since) = stood {
            if gone.is_none() && since < FLASH && !how.calm {
                let (at, to) = (points[0], points[1]);
                let color = [1.0, 0.97, 0.90, 0.8 * near * (1.0 - since.max(0.0) / FLASH)];
                let (yaw, size) = ((to.x - at.x).atan2(to.y - at.y), Vec2::new(w.half, at.distance(to)));
                out.push(Decal { shape: DecalShape::Lane, pos: flat(at), yaw, size, color, fill: 1.0, dashed: false });
            }
            heads(w, gone.unwrap_or(0.0), near, out);
        }
        whose.push((w.piece, first..out.len()));
    }
    for c in world.circles.iter().filter(|c| world.tick < c.lands) {
        let Some(near) = strength((c.at.distance(focus) - c.radius).max(0.0)) else { continue };
        let first = out.len();
        circle(c, band(world, c.piece, true), fill(c.lands), 0.85 * near, second, out);
        whose.push((c.piece, first..out.len()));
    }
}

fn circle(c: &Circle, band: Band, fill: f32, alpha: f32, second: bool, out: &mut Vec<Decal>) {
    if band != Band::All {
        return fx::telegraph(band, Footprint::Circle { radius: c.radius }, c.at, 0.0, fill, alpha, second, out);
    }
    // One half as what can be jumped, the other as what can be rolled under: neither helps.
    let half = Footprint::Arc { radius: c.radius, half_angle: std::f32::consts::FRAC_PI_2 };
    fx::telegraph(Band::Low, half, c.at, std::f32::consts::FRAC_PI_2, fill, alpha, second, out);
    fx::telegraph(Band::High, half, c.at, -std::f32::consts::FRAC_PI_2, fill, alpha, second, out);
}

/// How near a line of points comes to a place.
pub fn distance_to(points: &[Vec2], to: Vec2) -> f32 {
    let near = |w: &[Vec2]| {
        let d = w[1] - w[0];
        let k = ((to - w[0]).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
        to.distance(w[0] + d * k)
    };
    points.windows(2).map(near).fold(f32::MAX, f32::min)
}

/// Where whoever runs an announced line has just come off a bend, and which way it was going into that.
pub fn bounced(a: &mut Actor, world: &World) -> Option<Option<(Vec2, Vec2)>> {
    let w = world.ways.iter().find(|w| w.piece == a.id)?;
    Some(a.bounced(Some((points(w), run(w, world.tick).unwrap_or(0.0)))))
}
