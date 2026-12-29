//! The window: winit's event loop, the wgpu surface and the frame loop, on desktop and Android.
//!
//! The window and surface are made on `resumed` and dropped on `suspended` (Android destroys the surface in
//! the background); the device, pipelines and egui's textures live on. The surface is Fifo, so presenting
//! paces the loop.

use crate::game::{FrameIn, Game, Insets, Key, TouchPhase};
use crate::gfx::{self, Gpu, Painter, Quality};
use crate::net_glue;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, NamedKey, PhysicalKey};
use winit::window::{Window, WindowId};

struct Surface {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

struct Device {
    gpu: Gpu,
    painter: Painter,
    quality: Quality,
}

const MOUSE: u64 = u64::MAX;

pub struct Shell {
    game: Game,
    device: Option<Device>,
    surface: Option<Surface>,
    last: Instant,
    cursor: (f32, f32),
    mouse_down: bool,
    focused: bool,
    started: Instant,
    perf: Option<std::fs::File>,
    /// Once a second beside the frame log: what the connection is doing.
    net_log: Option<(std::fs::File, Instant)>,
    fps: (Instant, u32, f32),
}

impl Shell {
    pub fn new(mut game: Game) -> Shell {
        game.stages_come = true;
        let perf = game.opts.log_perf.as_ref().and_then(|p| {
            let mut f = std::fs::File::create(p)
                .map_err(|e| log::warn!("--log-perf {}: {e}", p.display()))
                .ok()?;
            let _ = writeln!(
                f,
                "seconds,interval_ms,cpu_ms,tier,scale,wait_ms,game_ms,present_ms"
            );
            Some(f)
        });
        let net_log = game.opts.log_perf.as_ref().and_then(|p| {
            let mut f = std::fs::File::create(p.with_extension("net.csv")).ok()?;
            let _ = writeln!(f, "{}", net_glue::LOG);
            Some((f, Instant::now()))
        });
        Shell {
            game,
            device: None,
            surface: None,
            last: Instant::now(),
            cursor: (0.0, 0.0),
            mouse_down: false,
            focused: true,
            started: Instant::now(),
            perf,
            net_log,
            fps: (Instant::now(), 0, 0.0),
        }
    }

    fn open(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes().with_title(self.game.name());
        #[cfg(not(target_os = "android"))]
        {
            attrs = attrs.with_inner_size(winit::dpi::LogicalSize::new(1280.0, 576.0));
        }
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let surface = match &self.device {
            Some(d) => d
                .gpu
                .instance
                .create_surface(window.clone())
                .map_err(|e| e.to_string())?,
            None => {
                let instance = gfx::instance();
                let surface = instance
                    .create_surface(window.clone())
                    .map_err(|e| e.to_string())?;
                let gpu = pollster::block_on(Gpu::new(instance, Some(&surface)))?;
                let quality = Quality::new(&gpu.adapter);
                let format = gfx::pick_format(&surface.get_capabilities(&gpu.adapter).formats);
                let painter = Painter::first(&gpu, format, quality.tier, &mut self.game);
                self.device = Some(Device {
                    gpu,
                    painter,
                    quality,
                });
                surface
            }
        };
        let Some(d) = self.device.as_mut() else {
            return Err("no graphics device".into());
        };
        let caps = surface.get_capabilities(&d.gpu.adapter);
        if caps.formats.is_empty() {
            return Err("the new window cannot be drawn to".into());
        }
        let format = gfx::pick_format(&caps.formats);
        if format != d.painter.format {
            d.painter.reformat(&d.gpu, format);
        }
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
                wgpu::PresentMode::Fifo
            } else {
                caps.present_modes[0]
            },
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&d.gpu.device, &config);
        window.request_redraw();
        self.surface = Some(Surface {
            window,
            surface,
            config,
        });
        Ok(())
    }

    fn mm_per_px(&self, size: (u32, u32), native_ppp: f32) -> f32 {
        #[cfg(target_os = "android")]
        if let Some(mm) = crate::platform::android::mm_per_px() {
            return mm;
        }
        // A desktop window stands in for a phone: one point is one Android dp.
        0.15875 / crate::game::ui_ppp(size, native_ppp)
    }

    fn insets(&self, _ppp: f32) -> Insets {
        #[cfg(target_os = "android")]
        {
            crate::platform::android::insets(_ppp)
        }
        #[cfg(not(target_os = "android"))]
        {
            Insets::default()
        }
    }

    fn redraw(&mut self, el: &ActiveEventLoop) {
        let Some(s) = &mut self.surface else { return };
        let size = s.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        if (size.width, size.height) != (s.config.width, s.config.height) {
            let Some(d) = &self.device else { return };
            (s.config.width, s.config.height) = (size.width, size.height);
            s.surface.configure(&d.gpu.device, &s.config);
        }
        let native = s.window.scale_factor() as f32;
        let now = Instant::now();
        let interval = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        let px = (size.width, size.height);
        let mm_per_px = self.mm_per_px(px, native);
        let insets = self.insets(crate::game::ui_ppp(px, native));
        if let Some(d) = &mut self.device {
            let (wanted, now) = (self.game.place(), self.game.is_under_way());
            if let Some((place, stage)) = d.painter.stand_in(&d.gpu, wanted, now) {
                self.game.take_stage(place, stage);
            }
            self.game.no_place = d.painter.given_up();
        }
        let (out, ppp) = self.game.frame(&FrameIn {
            dt: interval,
            size_px: px,
            native_ppp: native,
            mm_per_px,
            insets,
        });
        if self.game.quit {
            el.exit();
            return;
        }
        let (Some(s), Some(d)) = (&self.surface, &mut self.device) else {
            return;
        };
        let game_done = now.elapsed().as_secs_f32();
        let waiting = Instant::now();
        let frame = match s.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            other => {
                // Lost or outdated: configure again and try next frame. egui's texture changes must not be lost.
                log::debug!("surface: {other:?}");
                s.surface.configure(&d.gpu.device, &s.config);
                d.painter.upload_only(&d.gpu, out);
                return;
            }
        };
        // Waiting for the screen is not work.
        let waited = waiting.elapsed().as_secs_f32();
        let view = frame.texture.create_view(&Default::default());
        d.quality.update(self.game.graphics(), interval);
        if let Some((tier, scale)) = self.game.opts.quality {
            (d.quality.tier, d.quality.scale) = (tier, scale);
        }
        d.painter.paint(
            &d.gpu,
            &view,
            (s.config.width, s.config.height),
            &d.quality,
            self.game.scene(),
            &self.game.egui,
            out,
            ppp,
        );
        let cpu = now.elapsed().as_secs_f32() - waited;
        let presenting = Instant::now();
        frame.present();
        let present = presenting.elapsed().as_secs_f32();

        if let Some(f) = &mut self.perf {
            let _ = writeln!(
                f,
                "{:.3},{:.2},{:.2},{:?},{:.2},{:.2},{:.2},{:.2}",
                self.started.elapsed().as_secs_f32(),
                interval * 1000.0,
                cpu * 1000.0,
                d.quality.tier,
                d.quality.scale,
                waited * 1000.0,
                game_done * 1000.0,
                present * 1000.0
            );
        }
        self.fps.1 += 1;
        self.fps.2 = self.fps.2.max(interval);
        let window = self.fps.0.elapsed().as_secs_f32();
        if window >= 1.0 {
            self.game.fps_line = format!(
                "{:.0} fps · worst {:.0} ms · {:?} {:.0}%",
                self.fps.1 as f32 / window,
                self.fps.2 * 1000.0,
                d.quality.tier,
                d.quality.scale * 100.0
            );
            self.fps = (Instant::now(), 0, 0.0);
        }
        self.log_net();
        if self
            .game
            .opts
            .quit_after
            .is_some_and(|q| self.started.elapsed().as_secs_f32() >= q)
        {
            el.exit();
        }
    }

    fn log_net(&mut self) {
        let Some((f, at)) = &mut self.net_log else {
            return;
        };
        if at.elapsed().as_secs_f32() < 1.0 {
            return;
        }
        *at = Instant::now();
        let Some(run) = &self.game.run else {
            return;
        };
        if let Some(row) = net_glue::log_row(self.started.elapsed().as_secs_f32(), &**run) {
            let _ = writeln!(f, "{row}");
        }
    }

    fn touch(&mut self, id: u64, phase: TouchPhase, at: (f32, f32)) {
        let after = self.last.elapsed().as_secs_f32();
        self.game.touch(id, phase, at, after);
    }

    fn key(&mut self, code: KeyCode, down: bool) {
        use sev_sim::{Action, Swing};
        let key = match code {
            KeyCode::KeyW | KeyCode::ArrowUp => Key::Up,
            KeyCode::KeyS | KeyCode::ArrowDown => Key::Down,
            KeyCode::KeyA | KeyCode::ArrowLeft => Key::Left,
            KeyCode::KeyD | KeyCode::ArrowRight => Key::Right,
            KeyCode::KeyJ => Key::Act(Action::Slash(Swing::Left)),
            KeyCode::KeyL => Key::Act(Action::Slash(Swing::Right)),
            KeyCode::KeyU => Key::Act(Action::Slash(Swing::UpLeft)),
            KeyCode::KeyO => Key::Act(Action::Slash(Swing::UpRight)),
            KeyCode::KeyN => Key::Act(Action::Slash(Swing::DownLeft)),
            KeyCode::Period => Key::Act(Action::Slash(Swing::DownRight)),
            KeyCode::KeyI => Key::Act(Action::Jump),
            KeyCode::KeyK => Key::Act(Action::Roll),
            KeyCode::KeyQ => Key::Act(Action::Spin { clockwise: false }),
            KeyCode::KeyE => Key::Act(Action::Spin { clockwise: true }),
            _ => return,
        };
        self.game.key(key, down);
    }
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        crate::platform::android::on_resume();
        self.focused = true;
        self.game.foreground();
        self.game.was_stopped(self.last.elapsed().as_secs_f32());
        self.last = Instant::now();
        if self.surface.is_none() {
            if let Err(e) = self.open(el) {
                log::error!("could not start graphics: {e}");
                eprintln!("Severending could not start graphics: {e}");
                el.exit();
            }
        }
    }

    fn suspended(&mut self, _el: &ActiveEventLoop) {
        self.focused = false;
        self.game.background();
        self.game.hidden();
        self.surface = None;
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        self.game.background();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if focused {
                    #[cfg(target_os = "android")]
                    crate::platform::android::on_resume();
                    self.game.foreground();
                    self.game.was_stopped(self.last.elapsed().as_secs_f32());
                    self.last = Instant::now();
                } else {
                    self.game.background();
                }
            }
            WindowEvent::Resized(_) => {
                #[cfg(target_os = "android")]
                crate::platform::android::on_resize();
            }
            WindowEvent::Touch(t) => {
                let phase = match t.phase {
                    winit::event::TouchPhase::Started => TouchPhase::Down,
                    winit::event::TouchPhase::Moved => TouchPhase::Move,
                    winit::event::TouchPhase::Ended => TouchPhase::Up,
                    winit::event::TouchPhase::Cancelled => TouchPhase::Cancel,
                };
                self.touch(t.id, phase, (t.location.x as f32, t.location.y as f32));
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                if self.mouse_down {
                    self.touch(MOUSE, TouchPhase::Move, self.cursor);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.mouse_down = state == ElementState::Pressed;
                let phase = if self.mouse_down {
                    TouchPhase::Down
                } else {
                    TouchPhase::Up
                };
                self.touch(MOUSE, phase, self.cursor);
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        physical_key,
                        state,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                let down = state == ElementState::Pressed;
                // Android's Back arrives as BrowserBack; Escape is Back on desktop.
                if matches!(
                    logical_key,
                    winit::keyboard::Key::Named(NamedKey::BrowserBack | NamedKey::Escape)
                ) {
                    if down {
                        self.game.back();
                    }
                } else if let PhysicalKey::Code(code) = physical_key {
                    self.key(code, down);
                }
            }
            WindowEvent::RedrawRequested => self.redraw(el),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // winit drops Android's onDestroy, which waits for android_main to return.
        #[cfg(target_os = "android")]
        if crate::platform::android::activity_destroyed() {
            el.exit();
            return;
        }
        if cfg!(target_os = "android") && (self.surface.is_none() || !self.focused) {
            // Draw nothing. A session is still driven a while so the other phone hears from us.
            let now = Instant::now();
            if self.game.has_session()
                && self
                    .game
                    .background_tick(now.duration_since(self.last).as_secs_f32())
            {
                self.last = now;
                el.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(33)));
            } else {
                el.set_control_flow(ControlFlow::Wait);
            }
            return;
        }
        el.set_control_flow(ControlFlow::Poll);
        if let Some(s) = &self.surface {
            s.window.request_redraw();
        }
    }
}
