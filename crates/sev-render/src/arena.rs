//! Prepares the arena model for drawing: static scenery is baked to world space in a few spatial chunks,
//! and the pieces that sway or fade are kept apart.

use crate::library::{MeshRange, MeshStore, Vertex};
use crate::lod;
use crate::scene::{MeshId, Model};
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

const CHUNK: f32 = 14.0;
/// A fading group wider than this (strings of flags) is split, so only the part in the way fades.
const SPLIT_OVER: f32 = 16.0;
const SPLIT_CELL: f32 = 6.0;

pub(crate) struct Chunk {
    pub mesh: MeshId,
    /// The tall parts again, coarse, for the shadow map of the tiers that save.
    pub shade: MeshRange,
    /// The leading indices are everything that stands above the ground: drawn first, and the only shadow casters.
    pub tall: u32,
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Bell,
    Lantern,
    Fade,
}

/// A node with a special prefix, together with its descendants.
pub(crate) struct Group {
    pub kind: Kind,
    pub pivot: Vec3,
    /// Meshes and their offsets from the pivot.
    pub parts: Vec<(MeshId, Vec3)>,
    pub min: Vec3,
    pub max: Vec3,
    /// Tighter world boxes around a fading group, so that open space under it does not count.
    pub boxes: Vec<(Vec3, Vec3)>,
    /// Current opacity of a fading group.
    pub opacity: f32,
    /// A gateway or a length of wall: in the way it goes altogether, with no window cut in it, so that no scraps of it
    /// are left floating.
    pub whole: bool,
    /// One of the ways in.
    pub gate: bool,
    /// The great painting, by the z of its wall: it has no back worth seeing, so from behind it is not there at all.
    pub front_of: Option<f32>,
}

/// Fainter than this is not drawn.
const GONE: f32 = 0.02;

/// How far the great bell swings beyond its idle sway, radians: hard as soon as `rung` leaves 0, and still again at 1.
fn toll(rung: f32) -> f32 {
    const WIDEST: f32 = 0.6;
    // One and a half by the second stroke, 2.1 s after the first, so that both fall at the same point of a swing.
    const SWINGS: f32 = 1.5 * 4.0 / 2.1;
    if rung > 0.0 && rung < 1.0 {
        // That eases in and out. Undone here, or the first swing would crawl.
        let along = 0.5 - ((1.0 - 2.0 * rung).asin() / 3.0).sin();
        WIDEST * (1.0 - along) * (std::f32::consts::TAU * SWINGS * along).sin()
    } else {
        0.0
    }
}

impl Group {
    pub fn sway(&self, time: f32, rung: f32) -> Mat4 {
        let phase = self.pivot.x * 1.7 + self.pivot.z * 0.9;
        let (x, z) = match self.kind {
            Kind::Bell => (0.0, (time * 1.35).sin() * 0.07 + toll(rung)),
            Kind::Lantern => (
                (time * 1.3 + phase).sin() * 0.05,
                (time * 1.9 + phase * 1.3).sin() * 0.07,
            ),
            Kind::Fade => (0.0, 0.0),
        };
        Mat4::from_translation(self.pivot) * Mat4::from_rotation_z(z) * Mat4::from_rotation_x(x)
    }

    /// Whether the eye is behind something that has only a front.
    pub fn behind(&self, eye: Vec3) -> bool {
        self.front_of.is_some_and(|z| eye.z < z - 0.1)
    }

    /// How solid the group should be, seen from `eye` with the hero at `focus`.
    pub fn wanted(&self, eye: Vec3, focus: Vec3) -> f32 {
        if self.behind(eye) {
            0.0
        } else if !self.covers(eye, focus) {
            1.0
        } else if self.whole {
            0.0
        } else {
            0.16
        }
    }

    pub fn drawn(&self) -> bool {
        self.opacity > GONE
    }

    /// Whether the group stands between the eye and the hero.
    pub fn covers(&self, eye: Vec3, focus: Vec3) -> bool {
        let pad = Vec3::splat(0.35);
        // The hero is wider than a point: test a few spots around the middle of the body.
        [Vec3::ZERO, Vec3::X * 1.2, Vec3::NEG_X * 1.2]
            .iter()
            .any(|&side| {
                let to = focus + Vec3::Y * 0.9 + side;
                crosses(eye, to, self.min - pad, self.max + pad)
                    && self
                        .boxes
                        .iter()
                        .any(|&(min, max)| crosses(eye, to, min - pad, max + pad))
            })
    }
}

/// Whether the segment passes through the box.
fn crosses(from: Vec3, to: Vec3, min: Vec3, max: Vec3) -> bool {
    let d = to - from;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for a in 0..3 {
        if d[a].abs() < 1e-6 {
            if from[a] < min[a] || from[a] > max[a] {
                return false;
            }
        } else {
            let x = (min[a] - from[a]) / d[a];
            let y = (max[a] - from[a]) / d[a];
            t0 = t0.max(x.min(y));
            t1 = t1.min(x.max(y));
        }
    }
    t0 <= t1
}

/// Triangles of `mesh` moved by `by`, sorted into square cells of the ground plane.
fn bucket(store: &MeshStore, mesh: MeshId, by: Vec3, cell: f32, out: &mut Buckets) {
    let (vertices, indices) = store.mesh_data(mesh);
    // Remap per cell so shared vertices stay shared.
    let mut remap: BTreeMap<((i32, i32), u32), u32> = BTreeMap::new();
    for tri in indices.chunks_exact(3) {
        let centre = tri
            .iter()
            .map(|&i| Vec3::from_array(vertices[i as usize].pos))
            .sum::<Vec3>()
            / 3.0
            + by;
        let key = (
            (centre.x / cell).floor() as i32,
            (centre.z / cell).floor() as i32,
        );
        let (bv, bi) = out.entry(key).or_default();
        for &i in tri {
            let at = *remap.entry((key, i)).or_insert_with(|| {
                let mut v = vertices[i as usize];
                v.pos = (Vec3::from_array(v.pos) + by).to_array();
                bv.push(v);
                bv.len() as u32 - 1
            });
            bi.push(at);
        }
    }
}

type Buckets = BTreeMap<(i32, i32), (Vec<Vertex>, Vec<u32>)>;

/// Coverage boxes for the groups that fade, splitting the sprawling ones first.
fn finish_fades(groups: &mut Vec<Group>, store: &mut MeshStore) {
    let mut split = Vec::new();
    for group in groups
        .iter_mut()
        .filter(|g| g.kind == Kind::Fade && !g.parts.is_empty())
    {
        let size = group.max - group.min;
        if size.x.max(size.z) > SPLIT_OVER {
            let mut cells = Buckets::new();
            for &(mesh, offset) in &group.parts {
                bucket(store, mesh, group.pivot + offset, SPLIT_CELL, &mut cells);
            }
            group.parts.clear();
            for (vertices, indices) in cells.into_values() {
                let mesh = store.push(&vertices, &indices);
                let range = store.meshes[mesh.0 as usize];
                split.push(Group {
                    kind: Kind::Fade,
                    pivot: Vec3::ZERO,
                    parts: vec![(mesh, Vec3::ZERO)],
                    min: range.min,
                    max: range.max,
                    boxes: Vec::new(),
                    opacity: 1.0,
                    whole: group.whole,
                    gate: group.gate,
                    front_of: group.front_of,
                });
            }
        }
    }
    groups.append(&mut split);
    groups.retain(|g| !g.parts.is_empty());
    for group in groups.iter_mut().filter(|g| g.kind != Kind::Bell) {
        let mut boxes: BTreeMap<(i32, i32), (Vec3, Vec3)> = BTreeMap::new();
        for &(mesh, offset) in &group.parts {
            let (vertices, indices) = store.mesh_data(mesh);
            for tri in indices.chunks_exact(3) {
                let p = [tri[0], tri[1], tri[2]]
                    .map(|i| Vec3::from_array(vertices[i as usize].pos) + group.pivot + offset);
                let c = (p[0] + p[1] + p[2]) / 3.0;
                let b = boxes
                    .entry(((c.x / 1.5).floor() as i32, (c.z / 1.5).floor() as i32))
                    .or_insert((p[0], p[0]));
                for v in p {
                    b.0 = b.0.min(v);
                    b.1 = b.1.max(v);
                }
            }
        }
        group.boxes = boxes.into_values().collect();
    }
}

#[derive(Default)]
pub(crate) struct ArenaDraw {
    pub chunks: Vec<Chunk>,
    pub groups: Vec<Group>,
}

fn kind_of(name: &str) -> Option<Option<Kind>> {
    if name.starts_with("static_") {
        Some(None)
    } else if name.starts_with("fade_") {
        Some(Some(Kind::Fade))
    } else if name.starts_with("lantern_") {
        Some(Some(Kind::Lantern))
    } else if name.starts_with("bell") {
        Some(Some(Kind::Bell))
    } else {
        None
    }
}

/// Split the arena into static chunks (appended to `store`) and moving or fading groups. A `stall_*` node and all that
/// hangs on it belong to neither: they fall and rise, so the stage draws them, whatever their names.
pub(crate) fn prepare(model: &Model, store: &mut MeshStore) -> ArenaDraw {
    let mut out = ArenaDraw::default();
    let mut world = Vec::with_capacity(model.nodes.len());
    // Which group each node belongs to.
    let mut member: Vec<Option<usize>> = Vec::with_capacity(model.nodes.len());
    let mut left_out: Vec<bool> = Vec::with_capacity(model.nodes.len());
    let mut buckets = Buckets::new();
    for node in &model.nodes {
        let pos = node.parent.map_or(Vec3::ZERO, |p| world[p]) + node.offset;
        world.push(pos);
        let skip = node.name.starts_with("stall_") || node.parent.is_some_and(|p| left_out[p]);
        left_out.push(skip);
        if skip {
            member.push(None);
            continue;
        }
        let inherited = node.parent.and_then(|p| member[p]);
        let group = match kind_of(&node.name) {
            Some(None) => None,
            Some(Some(kind)) if inherited.is_none_or(|g| out.groups[g].kind != kind) => {
                out.groups.push(Group {
                    kind,
                    pivot: pos,
                    parts: Vec::new(),
                    min: Vec3::splat(f32::MAX),
                    max: Vec3::splat(f32::MIN),
                    boxes: Vec::new(),
                    opacity: 1.0,
                    whole: node.name.starts_with("fade_door_")
                        || node.name.starts_with("fade_wall_"),
                    gate: node.name.starts_with("fade_door_"),
                    front_of: node.name.starts_with("fade_painting").then_some(pos.z),
                });
                Some(out.groups.len() - 1)
            }
            _ => inherited,
        };
        member.push(group);
        let Some(mesh) = node.mesh else { continue };
        if mesh.0 as usize >= store.meshes.len() {
            continue;
        }
        if let Some(g) = group {
            let range = store.meshes[mesh.0 as usize];
            let g = &mut out.groups[g];
            g.parts.push((mesh, pos - g.pivot));
            g.min = g.min.min(range.min + pos);
            g.max = g.max.max(range.max + pos);
            continue;
        }
        bucket(store, mesh, pos, CHUNK, &mut buckets);
    }
    for (vertices, indices) in buckets.into_values() {
        let (mut tall, low): (Vec<&[u32]>, Vec<&[u32]>) = indices
            .chunks_exact(3)
            .partition(|tri| tri.iter().any(|&i| vertices[i as usize].pos[1] > 0.25));
        let count = tall.len() as u32 * 3;
        let (v, i) = lod::cluster(&vertices, &tall.concat(), lod::SHADOW_CELL);
        let shade = store.append(&v, &i);
        tall.extend(low);
        let mesh = store.push(&vertices, &tall.concat());
        let range = store.meshes[mesh.0 as usize];
        out.chunks.push(Chunk {
            mesh,
            shade,
            tall: count,
            min: range.min,
            max: range.max,
        });
    }
    finish_fades(&mut out.groups, store);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Node;

    /// A little triangle standing at the origin of its node.
    fn triangle(store: &mut MeshStore) -> MeshId {
        let v = [Vec3::ZERO, Vec3::X * 0.1, Vec3::Y * 0.1]
            .map(|p| Vertex::new(p, Vec3::Z, 0, [1.0, 1.0, 1.0, 0.0]));
        store.push(&v, &[0, 1, 2])
    }

    #[test]
    fn stalls_are_left_to_the_stage_and_their_stumps_stay() {
        let mut store = MeshStore::default();
        // Each node stands two metres further along x than the one before.
        let nodes = [
            ("root", None),
            ("static_ground", Some(0)),
            ("stall_fan_stall", Some(0)),
            ("canopy", Some(2)),
            ("lantern_of_the_stall", Some(2)),
            ("static_stump_fan_stall", Some(0)),
            ("static_counter", Some(2)),
            ("lantern_1", Some(0)),
            ("fade_roof", Some(0)),
        ];
        let mut model = Model::default();
        for (i, (name, parent)) in nodes.into_iter().enumerate() {
            let at = |i: usize| Vec3::X * (i as f32 * 2.0);
            model.nodes.push(Node {
                name: name.into(),
                parent,
                offset: at(i) - parent.map_or(Vec3::ZERO, at),
                mesh: (i > 0).then(|| triangle(&mut store)),
            });
        }
        let draw = prepare(&model, &mut store);
        let mut found: Vec<i32> = Vec::new();
        for chunk in &draw.chunks {
            let (vertices, indices) = store.mesh_data(chunk.mesh);
            for tri in indices.chunks_exact(3) {
                found.push((vertices[tri[0] as usize].pos[0] / 2.0).round() as i32);
            }
        }
        found.sort_unstable();
        // The ground and the stump. The counter hangs on the stall, so the stage draws it too.
        assert_eq!(found, [1, 5]);
        let kinds: Vec<Kind> = draw.groups.iter().map(|g| g.kind).collect();
        assert_eq!(kinds, [Kind::Lantern, Kind::Fade]);
    }

    #[test]
    fn a_faded_gate_leaves_nothing_behind() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../app/assets/models/bath.glb");
        let bytes = std::fs::read(path).expect("bath.glb");
        let (library, mut store) =
            crate::load_library(&[("arena", bytes.as_slice())]).expect("the bathhouse");
        let draw = prepare(&library.arena, &mut store);
        let gates: Vec<&Group> = draw.groups.iter().filter(|g| g.gate).collect();
        assert_eq!(gates.len(), 6, "a group for every way in");
        for gate in gates {
            let middle = (gate.min + gate.max) * 0.5;
            // The hero just inside, the eye just outside and above: the gate is in the way.
            let inward = Vec3::new(-middle.x, 0.0, -middle.z)
                * Vec3::new(
                    f32::from(middle.x.abs() > 20.0),
                    0.0,
                    f32::from(middle.x.abs() <= 20.0),
                );
            let inward = inward.normalize();
            let focus = Vec3::new(middle.x, 0.0, middle.z) + inward * 1.5;
            let eye = Vec3::new(middle.x, 6.0, middle.z) - inward * 5.0;
            assert_eq!(gate.wanted(eye, focus), 0.0, "{middle}");
            let faded = Group {
                opacity: gate.wanted(eye, focus),
                parts: Vec::new(),
                boxes: Vec::new(),
                ..*gate
            };
            assert!(!faded.drawn(), "nothing of a faded gate is drawn");
            // Out in the hall and looked down on, it is in nobody's way.
            let out = focus + inward * 9.0;
            assert_eq!(
                gate.wanted(out + Vec3::new(0.0, 14.0, 0.5), out),
                1.0,
                "{middle}"
            );
        }
        // The painting is there from the hall and gone from behind.
        let painting = draw
            .groups
            .iter()
            .find(|g| g.front_of.is_some())
            .expect("the painting");
        assert_eq!(
            painting.wanted(Vec3::new(9.0, 12.0, -24.0), Vec3::new(9.0, 0.0, -14.0)),
            0.0
        );
        assert_eq!(
            painting.wanted(Vec3::new(9.0, 12.0, -3.0), Vec3::new(9.0, 0.0, -14.0)),
            1.0
        );
    }

    #[test]
    fn the_bell_swings_hard_at_first_light_and_comes_to_rest() {
        // By night, and once it is day, there is only the idle sway.
        for still in [0.0, -1.0, 1.0, 2.0, f32::NAN] {
            assert_eq!(toll(still), 0.0);
        }
        // Along the four seconds the stage takes, eased as it eases them.
        let at = |i: usize| {
            let x = i as f32 / 240.0;
            toll(x * x * (3.0 - 2.0 * x))
        };
        let all: Vec<f32> = (0..=240).map(at).collect();
        let widest = |r: std::ops::Range<usize>| all[r].iter().fold(0.0f32, |m, a| m.max(a.abs()));
        assert!(widest(0..40) > 0.45, "{}", widest(0..40));
        assert!(widest(0..80) > widest(80..160) && widest(80..160) > widest(160..240));
        assert!(widest(225..240) < 0.05, "{}", widest(225..240));
        let turns = all.windows(2).filter(|w| w[0] * w[1] < 0.0).count();
        assert!((4..=6).contains(&turns), "{turns}");
        // No jerk between two frames, the first included.
        assert!(all.windows(2).all(|w| (w[1] - w[0]).abs() < 0.06));
    }
}
