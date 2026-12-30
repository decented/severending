//! Headless shots at 2400x1080 and GPU frame times:
//! `cargo run --release -p sev-render --example shot [-- <output dir>]`
//! Uses the GLBs in `app/assets/models/` (or the folder in `SEV_MODELS`) where present and stand-ins otherwise.
//! `--time` as the first argument measures only, for comparing two builds in turns.

#[path = "../tests/common/mod.rs"]
mod common;

use common::stage;
use glam::{Vec2, Vec3};
use sev_render::*;
use std::path::PathBuf;

const W: u32 = 2400;
const H: u32 = 1080;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    timers: Option<(wgpu::QuerySet, wgpu::Buffer, wgpu::Buffer)>,
}

impl Gpu {
    fn frame(&self, renderer: &mut Renderer, scene: &Scene) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if let Some((set, _, _)) = &self.timers {
            encoder.write_timestamp(set, 0);
        }
        renderer.render(&self.device, &self.queue, &mut encoder, &self.view, scene);
        if let Some((set, resolve, read)) = &self.timers {
            encoder.write_timestamp(set, 1);
            encoder.resolve_query_set(set, 0..2, resolve, 0);
            encoder.copy_buffer_to_buffer(resolve, 0, read, 0, 16);
        }
        self.queue.submit([encoder.finish()]);
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
    }

    fn map(&self, buffer: &wgpu::Buffer) -> Vec<u8> {
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        let data = buffer.slice(..).get_mapped_range().to_vec();
        buffer.unmap();
        data
    }

    fn save(&self, path: &PathBuf) {
        let stride = (W * 4).next_multiple_of(256);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride * H),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let data = self.map(&buffer);
        let pixels: Vec<u8> = data
            .chunks(stride as usize)
            .flat_map(|row| &row[..(W * 4) as usize])
            .copied()
            .collect();
        let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create png"));
        let mut png = png::Encoder::new(file, W, H);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()
            .and_then(|mut w| w.write_image_data(&pixels))
            .expect("write png");
        println!("wrote {}", path.display());
    }

    /// Median and 95th percentile milliseconds.
    fn time(&self, renderer: &mut Renderer, scene: &mut Scene) -> (f32, f32, &'static str) {
        let mut times = Vec::new();
        for i in 0..150 {
            scene.time += 1.0 / 60.0;
            let start = std::time::Instant::now();
            self.frame(renderer, scene);
            let ms = match &self.timers {
                Some((_, _, read)) => {
                    let data = self.map(read);
                    let t = |k: usize| {
                        u64::from_le_bytes(data[k * 8..k * 8 + 8].try_into().expect("8 bytes"))
                    };
                    t(1).wrapping_sub(t(0)) as f32 * self.queue.get_timestamp_period() * 1e-6
                }
                None => start.elapsed().as_secs_f32() * 1000.0,
            };
            if i >= 30 {
                times.push(ms);
            }
        }
        times.sort_by(f32::total_cmp);
        let how = if self.timers.is_some() {
            "GPU timestamps"
        } else {
            "wall clock"
        };
        (times[times.len() / 2], times[times.len() * 95 / 100], how)
    }
}

/// Wet patches on whatever ground there is, near lanterns and in the open.
fn paint_puddles(library: &Library, store: &mut MeshStore) {
    let spots = [
        (-7.5, 3.0, 1.9),
        (-3.0, 4.6, 1.6),
        (3.4, -3.6, 1.8),
        (6.4, 2.6, 1.5),
        (-6.0, -4.2, 1.7),
        (0.0, 5.8, 1.4),
    ];
    for node in &library.arena.nodes {
        let Some(mesh) = node.mesh.filter(|_| node.name == "static_ground") else {
            continue;
        };
        store.paint(mesh, |p, _| {
            let p = p + node.offset;
            spots
                .iter()
                .any(|&(x, z, r)| Vec2::new(p.x - x, p.z - z).length() < r)
                .then_some("wet")
        });
    }
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let first = std::env::args().nth(1);
    let time_only = first.as_deref() == Some("--time");
    let out = first
        .filter(|_| !time_only)
        .map_or_else(|| root.join("docs/local/render"), PathBuf::from);
    let models = std::env::var_os("SEV_MODELS")
        .map_or_else(|| root.join("app/assets/models"), PathBuf::from);
    std::fs::create_dir_all(&out).expect("output dir");

    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    // `WGPU_BACKEND=gl` renders through the GLES fallback instead.
    descriptor.backends = wgpu::Backends::from_env().unwrap_or_default();
    let instance = wgpu::Instance::new(descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("adapter");
    println!(
        "adapter: {} ({:?})",
        adapter.get_info().name,
        adapter.get_info().backend
    );
    let timing = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let timed = adapter.features().contains(timing);
    let features = pick_adapter_features(&adapter)
        | if timed {
            timing
        } else {
            wgpu::Features::empty()
        };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        required_limits: pick_adapter_limits(&adapter),
        ..Default::default()
    }))
    .expect("device");
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let timers = timed.then(|| {
        let set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: None,
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolve = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        (set, resolve, read)
    });
    let gpu = Gpu {
        device,
        queue,
        target,
        view,
        timers,
    };

    // Real art where it exists, stand-ins otherwise.
    let arena = common::arena();
    let mut files = common::files(&arena);
    for (key, bytes) in &mut files {
        match std::fs::read(models.join(format!("{key}.glb"))) {
            Ok(real) => {
                println!("using real {key}.glb");
                *bytes = real;
            }
            Err(_) => println!("stand-in {key}"),
        }
    }
    let borrowed: Vec<(&str, &[u8])> = files.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    let (library, store) = load_library(&borrowed).expect("library");
    let blockers: Vec<(Vec2, Vec2, f32)> = arena.blockers.clone();
    let start = std::time::Instant::now();
    let mut renderer = Renderer::new(
        &gpu.device,
        &gpu.queue,
        FORMAT,
        store,
        &library,
        &arena.lanterns,
        &blockers,
        Tier::High,
    );
    println!("start-up {:.0} ms", start.elapsed().as_secs_f32() * 1000.0);
    renderer.resize(&gpu.device, W, H);

    let square = Vec3::new(0.0, 0.0, 0.5);
    let shots: [(&str, Vec3, bool); 4] = [
        ("busy", square, true),
        ("gate", Vec3::new(0.0, 0.0, -5.5), true),
        ("bridge", Vec3::new(12.0, 0.0, 0.0), false),
        ("lane", Vec3::new(-12.0, 0.0, 0.0), false),
    ];
    for (name, focus, crowd) in shots.into_iter().filter(|_| !time_only) {
        let mut scene = stage::busy(&library, focus, 1.3, crowd);
        gpu.frame(&mut renderer, &scene);
        gpu.frame(&mut renderer, &scene);
        gpu.save(&out.join(format!("{name}.png")));
        if name == "busy" {
            scene.post.peril = 1.0;
            gpu.frame(&mut renderer, &scene);
            gpu.save(&out.join("peril.png"));
            scene.post.peril = 0.0;
            let mut close = scene.clone();
            close.camera.eye = focus + Vec3::new(0.0, 7.0, 6.0);
            gpu.frame(&mut renderer, &close);
            gpu.save(&out.join("close.png"));
            // The place alone: what must not change when only the characters do.
            let mut empty = scene.clone();
            empty.instances.clear();
            empty.decals.clear();
            empty.trails.clear();
            empty.sprites.clear();
            empty.lights.clear();
            gpu.frame(&mut renderer, &empty);
            gpu.save(&out.join("empty.png"));
        }
    }

    if !time_only {
        for (name, focus) in [
            ("hidden", Vec3::new(-6.0, 0.0, -1.5)),
            // The roof fades for whoever the camera follows.
            ("hidden-fade", stage::HIDDEN[0]),
        ] {
            let mut scene = stage::hidden(&library, 1.3);
            scene.focus = focus;
            gpu.frame(&mut renderer, &scene);
            gpu.save(&out.join(format!("{name}.png")));
        }
        for (name, dawn) in [("dawn-half", 0.5), ("dawn", 1.0)] {
            let mut scene = stage::busy(&library, square, 1.3, false);
            scene.post.dawn = dawn;
            gpu.frame(&mut renderer, &scene);
            gpu.save(&out.join(format!("{name}.png")));
        }
        // The bell at the far end of its first swing.
        let mut scene = stage::busy(&library, Vec3::new(0.0, 0.0, -5.5), 1.3, false);
        scene.post.toll = 0.02;
        gpu.frame(&mut renderer, &scene);
        gpu.save(&out.join("bell.png"));
        let (library, mut store) = load_library(&borrowed).expect("library");
        paint_puddles(&library, &mut store);
        let mut wet = Renderer::new(
            &gpu.device,
            &gpu.queue,
            FORMAT,
            store,
            &library,
            &arena.lanterns,
            &blockers,
            Tier::High,
        );
        wet.resize(&gpu.device, W, H);
        let scene = stage::busy(&library, square, 1.3, false);
        gpu.frame(&mut wet, &scene);
        gpu.save(&out.join("wet.png"));
    }

    let mut scene = stage::busy(&library, square, 0.0, true);
    for tier in [Tier::High, Tier::Medium, Tier::Low] {
        renderer.set_tier(&gpu.device, tier);
        let (median, p95, how) = gpu.time(&mut renderer, &mut scene);
        println!(
            "{tier:?}: median {median:.2} ms, p95 {p95:.2} ms at {W}x{H} ({how}), {} instances",
            scene.instances.len()
        );
        if tier != Tier::High && !time_only {
            scene.time = 1.3;
            gpu.frame(&mut renderer, &scene);
            let name = format!("{tier:?}.png").to_lowercase();
            gpu.save(&out.join(name));
        }
    }
}
