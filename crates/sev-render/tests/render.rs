//! GLB loading, the light map, shader validation and headless frames on both tiers.

mod common;

use common::glb::{write_glb, Colours, Geo, GlbNode};
use common::stage;
use glam::{Mat4, Vec2, Vec3};
use sev_render::*;

fn triangle(color: [f32; 4]) -> Geo {
    let mut g = Geo::default();
    g.quad(
        [Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::Y],
        color,
    );
    g
}

#[test]
fn loads_trees_in_every_colour_format() {
    let nodes = [
        GlbNode::new("root", None, Vec3::ZERO, Geo::default()),
        GlbNode::new(
            "pelvis",
            Some(0),
            Vec3::new(0.0, 0.85, 0.0),
            triangle([0.5, 0.25, 1.0, 1.0]),
        ),
        GlbNode::new(
            "thigh_l",
            Some(1),
            Vec3::new(0.1, -0.05, 0.0),
            triangle([0.5, 0.25, 1.0, 1.0]),
        ),
    ];
    for colours in [
        Colours::F32Rgba,
        Colours::F32Rgb,
        Colours::U8Rgba,
        Colours::U16Rgba,
    ] {
        let bytes = write_glb(&nodes, colours);
        let (library, store) = load_library(&[("zombie_boxer", &bytes)]).expect("load");
        let model = &library.boxer;
        assert_eq!(model.nodes.len(), 3);
        assert_eq!(model.find("thigh_l"), Some(2));
        assert_eq!(model.nodes[2].parent, Some(1));
        assert!((model.nodes[1].offset - Vec3::new(0.0, 0.85, 0.0)).length() < 1e-5);
        assert_eq!(model.nodes[0].mesh, None);
        let mesh = model.nodes[1].mesh.expect("mesh");
        assert_eq!(store.triangle_count(mesh), 2);
        assert_eq!(
            store.bounds(mesh),
            Some((Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0)))
        );
        // Files that were not given stay empty.
        assert!(library.shuffler.nodes.is_empty() && library.arena.nodes.is_empty());
    }
}

#[test]
fn rejects_rubbish_without_panicking() {
    assert!(load_library(&[("arena", b"not a model")]).is_err());
    assert!(load_library(&[("dragon", b"")]).is_err());
    let good = write_glb(
        &[GlbNode::new("a", None, Vec3::ZERO, triangle([1.0; 4]))],
        Colours::F32Rgba,
    );
    assert!(load_library(&[("arena", &good[..good.len() - 40])]).is_err());
}

fn lantern(x: f32, z: f32) -> Lantern {
    Lantern {
        pos: Vec3::new(x, 3.0, z),
        radius: 7.0,
        intensity: 1.0,
    }
}

#[test]
fn light_map_is_bright_under_lanterns_and_shadowed_behind_blockers() {
    let lanterns = [lantern(0.0, 0.0)];
    let open = bake(&lanterns, &[]);
    let wall = [(Vec2::new(1.5, -2.0), Vec2::new(2.0, 2.0), 3.0)];
    let walled = bake(&lanterns, &wall);
    let under = open.sample(Vec2::ZERO);
    let edge = open.sample(Vec2::new(5.0, 0.0));
    let outside = open.sample(Vec2::new(8.0, 0.0));
    assert!(under[0] > 0.6 && under[0] < 1.6, "{under:?}");
    assert!(under[0] > under[2] * 2.0, "warm");
    assert!(edge[0] < under[0] * 0.4 && edge[0] > 0.0);
    assert!(outside[0] < 1e-3);
    let behind = Vec2::new(3.5, 0.0);
    assert!(walled.sample(behind)[0] < open.sample(behind)[0] * 0.35);
    // The open side is untouched.
    let front = Vec2::new(-3.5, 0.0);
    assert!((walled.sample(front)[0] - open.sample(front)[0]).abs() < 0.01);
    // Contact darkening beside the wall only.
    assert!(walled.sample(Vec2::new(1.3, 0.0))[3] < 0.9);
    assert!(walled.sample(front)[3] > 0.99);
    // A low barrier lets the light over.
    let low = bake(&lanterns, &[(wall[0].0, wall[0].1, 0.5)]);
    assert!(low.sample(behind)[0] > open.sample(behind)[0] * 0.9);
}

#[test]
fn every_shader_validates() {
    for (name, source) in shader_sources() {
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    }
}

fn device(backends: wgpu::Backends, features: bool) -> Option<(wgpu::Device, wgpu::Queue)> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = match pollster::block_on(instance.request_adapter(&Default::default())) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("no {backends:?} adapter, skipping: {e}");
            return None;
        }
    };
    let required_features = if features {
        pick_adapter_features(&adapter)
    } else {
        wgpu::Features::empty()
    };
    Some(
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features,
            required_limits: pick_adapter_limits(&adapter),
            ..Default::default()
        }))
        .expect("device"),
    )
}

/// Render at 320 by 144 and read back every pixel.
fn picture(
    (device, queue): &(wgpu::Device, wgpu::Queue),
    renderer: &mut Renderer,
    scene: &Scene,
) -> Vec<[u8; 4]> {
    let size = wgpu::Extent3d {
        width: 320,
        height: 144,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 320 * 144 * 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    renderer.resize(device, 320, 144);
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(device, queue, &mut encoder, &view, scene);
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(320 * 4),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let data = buffer.slice(..).get_mapped_range();
    data.chunks_exact(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect()
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// A figure of two boxes that touch, and a wall to hide it. Both are red, so that green can only be an outline.
struct Stand {
    gpu: (wgpu::Device, wgpu::Queue),
    renderer: Renderer,
    figure: [MeshId; 2],
    wall: MeshId,
}

impl Stand {
    /// On every backend this machine has.
    fn everywhere(mut check: impl FnMut(&mut Stand, Tier)) {
        let red = [0.5, 0.02, 0.02, 0.0];
        let block = |half: Vec3| {
            let mut g = Geo::default();
            g.block(Vec3::ZERO, half, 0.02, red);
            // The block has no floor of its own.
            let (x, y, z) = (half.x, -half.y, half.z);
            g.quad(
                [
                    Vec3::new(-x, y, -z),
                    Vec3::new(x, y, -z),
                    Vec3::new(x, y, z),
                    Vec3::new(-x, y, z),
                ],
                red,
            );
            g
        };
        let at = Vec3::ZERO;
        let figure = write_glb(
            &[
                GlbNode::new("torso", None, at, block(Vec3::new(0.3, 0.5, 0.2))),
                GlbNode::new("arm", None, at, block(Vec3::new(0.5, 0.12, 0.12))),
            ],
            Colours::F32Rgba,
        );
        let wall = write_glb(
            &[GlbNode::new(
                "wall",
                None,
                at,
                block(Vec3::new(3.0, 2.0, 0.1)),
            )],
            Colours::F32Rgba,
        );
        for backends in [wgpu::Backends::all(), wgpu::Backends::GL] {
            let Some(gpu) = device(backends, true) else {
                continue;
            };
            let (library, store) =
                load_library(&[("samurai_a", &figure), ("props", &wall)]).expect("load");
            let mesh = |m: &Model, i: usize| m.nodes[i].mesh.expect("mesh");
            let mut stand = Stand {
                figure: [mesh(&library.samurai_a, 0), mesh(&library.samurai_a, 1)],
                wall: mesh(&library.props, 0),
                renderer: Renderer::new(
                    &gpu.0,
                    &gpu.1,
                    FORMAT,
                    store,
                    &library,
                    &[],
                    &[],
                    Tier::High,
                ),
                gpu,
            };
            for tier in [Tier::High, Tier::Medium, Tier::Low] {
                stand.renderer.set_tier(&stand.gpu.0, tier);
                println!("{backends:?} {tier:?}");
                check(&mut stand, tier);
            }
        }
    }

    /// Seen from the front: the torso, an arm that sticks out of it to the right, and perhaps the wall before them.
    fn shoot(&mut self, outline: Option<[f32; 4]>, figure: bool, wall: bool) -> Vec<[u8; 4]> {
        let mut scene = Scene {
            camera: Camera {
                eye: Vec3::new(0.0, 0.0, 6.0),
                target: Vec3::ZERO,
                fov_y: 0.5,
            },
            ..Scene::default()
        };
        let mut add = |mesh, at, outline: Option<[f32; 4]>| {
            let mut i = Instance::new(mesh, Mat4::from_translation(at));
            i.outline = outline.unwrap_or_default();
            scene.instances.push(i);
        };
        if figure {
            add(self.figure[0], Vec3::ZERO, outline);
            add(self.figure[1], Vec3::new(0.6, 0.1, 0.05), outline);
        }
        if wall {
            add(self.wall, Vec3::new(0.0, 0.0, 1.5), None);
        }
        picture(&self.gpu, &mut self.renderer, &scene)
    }
}

const GREEN: Option<[f32; 4]> = Some([0.0, 0.9, 0.0, 0.05]);

fn is_line(p: &[u8; 4]) -> bool {
    p[1] > 170 && p[0] < 110
}

/// Whether two colours differ by more than the noise of the dithering.
fn differs(a: &[u8; 4], b: &[u8; 4]) -> bool {
    (0..3).any(|k| a[k].abs_diff(b[k]) > 3)
}

#[test]
fn an_outlined_figure_shows_through_a_wall_and_a_plain_one_does_not() {
    Stand::everywhere(|s, _| {
        let bare = s.shoot(None, false, true);
        let plain = s.shoot(None, true, true);
        assert!(bare == plain, "a plain figure shows through the wall");
        let open = s.shoot(GREEN, true, false);
        let hidden = s.shoot(GREEN, true, true);
        // Where the line covers the whole pixel, for at its edges some of the wall comes through.
        let whole = |p: &[u8; 4]| p[1] > 215 && p[0] < 60;
        let line: Vec<usize> = (0..open.len()).filter(|&i| whole(&open[i])).collect();
        assert!(line.len() > 100, "only {} pixels of outline", line.len());
        // The whole line, as strong as in the open.
        let kept = line.iter().filter(|&&i| is_line(&hidden[i])).count();
        assert!(kept * 100 >= line.len() * 98, "{kept} of {}", line.len());
        // Inside it the body is a faint shade: neither the bare wall nor the full colour.
        let centre = 72 * 320 + 160;
        assert!(differs(&hidden[centre], &bare[centre]) && !is_line(&hidden[centre]));
        assert!(hidden[centre][1] > bare[centre][1] + 15);
    });
}

#[test]
fn touching_parts_share_one_outline() {
    Stand::everywhere(|s, _| {
        let empty = s.shoot(None, false, false);
        let body = s.shoot(None, true, false);
        let inside = |x: usize, y: usize| {
            // Two pixels in from the edge, clear of the edge smoothing and the scaling.
            (y - 2..=y + 2)
                .all(|y| (x - 2..=x + 2).all(|x| differs(&body[y * 320 + x], &empty[y * 320 + x])))
        };
        let wall = s.shoot(None, false, true);
        for hidden in [false, true] {
            let shot = s.shoot(GREEN, true, hidden);
            let (mut seen, mut least, mut most) = (0, 255, 0);
            for y in 4..140 {
                for x in 4..316 {
                    let i = y * 320 + x;
                    if inside(x, y) {
                        seen += 1;
                        assert!(!is_line(&shot[i]), "a line inside the figure at {x}, {y}");
                        let step = shot[i][1].saturating_sub(wall[i][1]);
                        least = least.min(step);
                        most = most.max(step);
                    }
                }
            }
            assert!(seen > 500, "{seen}");
            // Behind the wall the shade is even: parts that cross do not add up.
            assert!(!hidden || most - least < 25, "{least} to {most}");
        }
        // Every side has its line: the arm's far end, and above and below the torso.
        let shot = s.shoot(GREEN, true, true);
        let line = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
            ys.clone()
                .any(|y| xs.clone().any(|x| is_line(&shot[y * 320 + x])))
        };
        assert!(line(200..240, 60..75), "right");
        assert!(line(150..170, 20..60), "top");
        assert!(line(150..170, 85..125), "bottom");
        assert!(line(120..155, 65..80), "left");
    });
}

#[test]
fn a_fading_figure_is_not_flooded_with_its_colour() {
    Stand::everywhere(|s, _| {
        let mut scene = Scene {
            camera: Camera {
                eye: Vec3::new(0.0, 0.0, 6.0),
                target: Vec3::ZERO,
                fov_y: 0.5,
            },
            ..Scene::default()
        };
        scene.instances.push(Instance {
            outline: GREEN.unwrap_or_default(),
            outfit: 0,
            opacity: 0.4,
            ..Instance::new(s.figure[0], Mat4::IDENTITY)
        });
        let shot = picture(&s.gpu, &mut s.renderer, &scene);
        for y in 62..82 {
            for x in 150..170 {
                assert!(!is_line(&shot[y * 320 + x]), "{x}, {y}");
            }
        }
    });
}

#[test]
fn material_names_become_indices() {
    let colour = [0.5, 0.5, 0.5, 0.0];
    let names = [
        ("cloth", 10),
        ("skin", 20),
        ("lacquer", 30),
        ("steel", 40),
        ("wood", 50),
        ("stone", 60),
        ("paper", 70),
        ("leather", 80),
        ("wet", 90),
        ("water", 127),
        ("skin.001", 20),
        ("sev_vertex", 0),
        ("Cloth", 0),
        ("", 0),
    ];
    let mut nodes: Vec<GlbNode> = names
        .iter()
        .map(|(name, _)| {
            GlbNode::new("part", None, Vec3::ZERO, Geo::default()).with(name, triangle(colour))
        })
        .collect();
    // Several in one mesh, one of them without a name; and water by the name of its node, whatever it is made of.
    nodes.push(
        GlbNode::new("torso", None, Vec3::ZERO, triangle(colour))
            .with("steel", triangle(colour))
            .with("cloth.002", triangle(colour)),
    );
    nodes.push(
        GlbNode::new("static_water_n", None, Vec3::ZERO, Geo::default())
            .with("stone", triangle(colour)),
    );
    let bytes = write_glb(&nodes, Colours::F32Rgba);
    let (library, store) = load_library(&[("samurai_a", &bytes)]).expect("load");
    let found: Vec<Vec<i8>> = library
        .samurai_a
        .nodes
        .iter()
        .map(|n| store.materials(n.mesh.expect("mesh")))
        .collect();
    let mut want: Vec<Vec<i8>> = names.iter().map(|&(_, index)| vec![index]).collect();
    want.push(vec![0, 10, 40]);
    want.push(vec![127]);
    assert_eq!(found, want);
}

#[test]
fn dawn_is_nothing_at_zero_and_warms_everything_at_one() {
    let arena = common::arena();
    let files = common::files(&arena);
    let borrowed: Vec<(&str, &[u8])> = files.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    let Some(gpu) = device(wgpu::Backends::all(), true) else {
        return;
    };
    let (library, store) = load_library(&borrowed).expect("library");
    let mut renderer = Renderer::new(
        &gpu.0,
        &gpu.1,
        FORMAT,
        store,
        &library,
        &arena.lanterns,
        &arena.blockers,
        Tier::High,
    );
    let mut scene = stage::busy(&library, Vec3::new(0.0, 0.0, 0.5), 1.0, true);
    let night = picture(&gpu, &mut renderer, &scene);
    let mut at = |dawn: f32, camera: Option<Camera>| {
        scene.post.dawn = dawn;
        if let Some(camera) = camera {
            scene.camera = camera;
            scene.instances.clear();
        }
        picture(&gpu, &mut renderer, &scene)
    };
    let dawn = at(1.0, None);
    // Nothing of it stays behind, and there is nothing before zero.
    assert!(at(0.0, None) == night);
    assert!(at(-1.0, None) == night);
    let warmth = |shot: &[[u8; 4]]| {
        let sum = |k: usize| shot.iter().map(|p| f64::from(p[k])).sum::<f64>();
        sum(0) / sum(2)
    };
    assert!(
        warmth(&dawn) > warmth(&night) * 1.25,
        "{} {}",
        warmth(&dawn),
        warmth(&night)
    );
    // The haze over the edge of the world too.
    let away = Camera {
        eye: Vec3::new(0.0, 6.0, 0.0),
        target: Vec3::new(0.0, 40.0, -20.0),
        fov_y: 0.6,
    };
    let sky = [at(0.0, Some(away)), at(1.0, Some(away))].map(|s| s[72 * 320 + 160]);
    assert!(sky[0][2] > sky[0][0], "blue at night: {sky:?}");
    assert!(
        sky[1][0] > sky[1][2] && sky[1][0] > sky[0][0] + 40,
        "{sky:?}"
    );
}

/// Render, read back the middle of the frame and return it.
fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
    format: wgpu::TextureFormat,
    scene: &Scene,
) -> [u8; 4] {
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 320,
            height: 144,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(device, queue, &mut encoder, &view, scene);
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 160,
                y: 72,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let data = buffer.slice(..).get_mapped_range();
    [data[0], data[1], data[2], data[3]]
}

#[test]
fn headless_frames_raise_no_validation_errors() {
    let arena = common::arena();
    let files = common::files(&arena);
    let borrowed: Vec<(&str, &[u8])> = files.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    // Whatever the machine prefers, with and without the compact HDR format, and the GLES fallback.
    for (backends, features) in [
        (wgpu::Backends::all(), true),
        (wgpu::Backends::all(), false),
        (wgpu::Backends::GL, true),
    ] {
        let Some((device, queue)) = device(backends, features) else {
            continue;
        };
        println!("tested {backends:?}, features {features}");
        for format in [
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Rgba8Unorm,
        ] {
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let (library, store) = load_library(&borrowed).expect("library");
            let mut full = Renderer::new(
                &device,
                &queue,
                format,
                store,
                &library,
                &arena.lanterns,
                &arena.blockers,
                Tier::High,
            );
            let (empty_library, empty_store) = load_library(&[]).expect("empty");
            let mut empty = Renderer::new(
                &device,
                &queue,
                format,
                empty_store,
                &empty_library,
                &[],
                &[],
                Tier::Low,
            );
            full.resize(&device, 320, 144);
            empty.resize(&device, 320, 144);
            let mut busy = stage::busy(&library, Vec3::new(0.0, 0.0, 0.5), 1.0, true);
            for tier in [Tier::High, Tier::Medium, Tier::Low, Tier::High] {
                full.set_tier(&device, tier);
                empty.set_tier(&device, tier);
                let lit = draw(&device, &queue, &mut full, format, &busy);
                assert!(
                    lit[0] > 5 || lit[1] > 5 || lit[2] > 5,
                    "black frame: {lit:?}"
                );
                draw(&device, &queue, &mut empty, format, &Scene::default());
                // Growth past the initial buffers, and every post effect.
                for _ in 0..6 {
                    busy.instances.extend_from_within(..);
                    if busy.instances.len() > 4000 {
                        break;
                    }
                }
                busy.post = Post {
                    peril: 1.0,
                    flash: 0.5,
                    fade: 0.3,
                    dawn: 0.7,
                    toll: 0.5,
                };
                draw(&device, &queue, &mut full, format, &busy);
                busy.post = Post::default();
            }
            full.set_render_scale(&device, 0.5);
            full.resize(&device, 1, 1);
            full.resize(&device, 320, 144);
            busy.post.fade = 1.0;
            let dark = draw(&device, &queue, &mut full, format, &busy);
            // A full fade gives the same ink on sRGB and plain targets.
            assert!(dark[2] > dark[0] && dark[2] < 45, "ink: {dark:?}");
            let error = pollster::block_on(scope.pop());
            assert!(error.is_none(), "{error:?}");
        }
    }
}
