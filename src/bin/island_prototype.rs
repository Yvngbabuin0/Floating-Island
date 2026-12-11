//! Prototipo interactivo de la animación de la isla.
//!
//! ```text
//! cargo run --bin island-prototype                 # ventana interactiva
//! cargo run --bin island-prototype -- --snapshots out/   # PNG sin ventana
//! ```
//!
//! Controles: acerca el cursor a la isla (hover), clic para expandir, clic en
//! un elemento para que bote, clic fuera o Esc para cerrar. `S` activa la
//! cámara lenta (x0.2) para ajustar las curvas y `D` pinta la zona de hover.
//!
//! Pinta en CPU (tiny-skia + softbuffer) sobre una ventana normal que simula
//! la pantalla: la isla va arriba al centro de esa ventana. Ver
//! `docs/animacion-isla.md` para el paso a una ventana flotante real.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use floating_island::anim::{Island, IslandConfig, IslandFrame, Mode, Rect};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Shader,
    SpreadMode, Stroke, Transform,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

const WINDOW_SIZE: (f64, f64) = (960.0, 540.0);
/// Paso máximo por frame: si la app se congela, mejor ralentizar que saltar.
const MAX_FRAME_DT: f32 = 1.0 / 30.0;

const ITEM_COLORS: [(u8, u8, u8); 6] = [
    (255, 94, 87),
    (255, 189, 46),
    (52, 199, 89),
    (10, 132, 255),
    (191, 90, 242),
    (255, 55, 95),
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--snapshots") {
        let dir = args
            .get(i + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| "snapshots".into());
        if let Err(e) = write_snapshots(&dir) {
            eprintln!("error escribiendo capturas: {e}");
            std::process::exit(1);
        }
        return;
    }

    let event_loop = EventLoop::new().expect("no se pudo crear el bucle de eventos");
    let mut app = App::default();
    event_loop
        .run_app(&mut app)
        .expect("error en el bucle de eventos");
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    pixmap: Pixmap,
}

#[derive(Default)]
struct App {
    gfx: Option<Gfx>,
    island: Option<Island>,
    last_tick: Option<Instant>,
    cursor_logical: Option<(f32, f32)>,
    slow_motion: bool,
    debug: bool,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Floating Island · prototipo de animación")
            .with_inner_size(LogicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1));
        let window = Rc::new(
            event_loop
                .create_window(attrs)
                .expect("no se pudo crear la ventana"),
        );
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer: contexto");
        let surface =
            softbuffer::Surface::new(&context, window.clone()).expect("softbuffer: superficie");

        let size = window.inner_size();
        let sf = window.scale_factor() as f32;
        self.island = Some(Island::new(IslandConfig::default(), size.width as f32 / sf));
        self.gfx = Some(Gfx {
            pixmap: Pixmap::new(size.width.max(1), size.height.max(1)).unwrap(),
            window,
            surface,
        });
        self.last_tick = Some(Instant::now());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (Some(gfx), Some(island)) = (self.gfx.as_mut(), self.island.as_mut()) else {
            return;
        };
        let sf = gfx.window.scale_factor() as f32;
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                island.set_screen_width(size.width as f32 / sf);
                gfx.window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_logical = Some((position.x as f32 / sf, position.y as f32 / sf));
                island.pointer_moved(self.cursor_logical);
                gfx.window.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_logical = None;
                island.pointer_moved(None);
                gfx.window.request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some((x, y)) = self.cursor_logical {
                    island.click(x, y);
                    gfx.window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match event.logical_key.as_ref() {
                    Key::Named(NamedKey::Escape) => island.collapse(),
                    Key::Character(c) if c.eq_ignore_ascii_case("s") => {
                        self.slow_motion = !self.slow_motion
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("d") => self.debug = !self.debug,
                    _ => {}
                }
                gfx.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let real_dt = self
                    .last_tick
                    .replace(now)
                    .map_or(0.0, |t| (now - t).as_secs_f32())
                    .min(MAX_FRAME_DT);
                let dt = if self.slow_motion {
                    real_dt * 0.2
                } else {
                    real_dt
                };
                island.update(dt);
                Self::present(gfx, island, sf, self.debug);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(gfx), Some(island)) = (self.gfx.as_ref(), self.island.as_ref()) else {
            return;
        };
        if island.is_animating() {
            gfx.window.request_redraw();
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + std::time::Duration::from_millis(8),
            ));
        } else {
            // En reposo no se gasta CPU: solo se despierta con eventos.
            self.last_tick = None;
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

impl App {
    fn present(gfx: &mut Gfx, island: &Island, sf: f32, debug: bool) {
        let size = gfx.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if gfx.pixmap.width() != size.width || gfx.pixmap.height() != size.height {
            gfx.pixmap = Pixmap::new(size.width, size.height).unwrap();
        }
        gfx.surface.resize(w, h).expect("softbuffer: resize");

        render(&mut gfx.pixmap, island, sf, debug);

        let mut buffer = gfx.surface.buffer_mut().expect("softbuffer: buffer");
        for (dst, px) in buffer.iter_mut().zip(gfx.pixmap.pixels()) {
            // El fondo es opaco, así que el color premultiplicado es el final.
            *dst = (px.red() as u32) << 16 | (px.green() as u32) << 8 | px.blue() as u32;
        }
        buffer.present().expect("softbuffer: present");
    }
}

// ---------------------------------------------------------------------------
// Pintado
// ---------------------------------------------------------------------------

fn render(pixmap: &mut Pixmap, island: &Island, sf: f32, debug: bool) {
    let ts = Transform::from_scale(sf, sf);
    let logical_w = pixmap.width() as f32 / sf;
    let logical_h = pixmap.height() as f32 / sf;

    // "Escritorio": degradado y barra de menús para dar contexto.
    let bg = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(logical_w, logical_h),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(38, 56, 110, 255)),
            GradientStop::new(1.0, Color::from_rgba8(120, 64, 120, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    let mut paint = Paint {
        shader: bg,
        ..Paint::default()
    };
    let full = tiny_skia::Rect::from_xywh(0.0, 0.0, logical_w, logical_h).unwrap();
    pixmap.fill_rect(full, &paint, ts, None);

    paint.shader = Shader::SolidColor(Color::from_rgba8(255, 255, 255, 40));
    let bar = tiny_skia::Rect::from_xywh(0.0, 0.0, logical_w, 26.0).unwrap();
    pixmap.fill_rect(bar, &paint, ts, None);

    if debug {
        draw_hover_zone(pixmap, island, ts);
    }

    let frame = island.frame();
    draw_island(pixmap, &frame, island.mode(), ts);
}

fn draw_island(pixmap: &mut Pixmap, frame: &IslandFrame, mode: Mode, ts: Transform) {
    let r = frame.rect;
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };

    // Sombra difusa barata: varias capas translúcidas crecientes.
    for i in 1..=4 {
        let grow = i as f32 * 3.0;
        let shadow = Rect {
            x: r.x - grow,
            y: r.y - grow + 4.0,
            w: r.w + 2.0 * grow,
            h: r.h + 2.0 * grow,
        };
        paint.set_color_rgba8(0, 0, 0, 18);
        fill_rounded(pixmap, shadow, frame.radius + grow, &paint, ts);
    }

    paint.set_color_rgba8(0, 0, 0, 255);
    fill_rounded(pixmap, r, frame.radius, &paint, ts);

    // Indicador de la píldora: se desvanece al expandir.
    let pill_alpha = (1.0 - frame.expansion * 3.0).clamp(0.0, 1.0);
    if pill_alpha > 0.0 && mode == Mode::Collapsed {
        let dot = r.h * 0.28;
        paint.set_color_rgba8(52, 199, 89, (255.0 * pill_alpha) as u8);
        fill_rounded(
            pixmap,
            Rect {
                x: r.x + r.w - r.h / 2.0 - dot,
                y: r.y + (r.h - dot) / 2.0,
                w: dot,
                h: dot,
            },
            dot / 2.0,
            &paint,
            ts,
        );
    }

    if frame.content_alpha <= 0.0 {
        return;
    }
    let a = frame.content_alpha;

    // Cabecera de relleno (en la app real: título, notificación, etc.).
    paint.set_color_rgba8(255, 255, 255, (200.0 * a) as u8);
    fill_rounded(
        pixmap,
        Rect {
            x: r.x + 28.0,
            y: r.y + 24.0,
            w: 150.0,
            h: 12.0,
        },
        6.0,
        &paint,
        ts,
    );
    paint.set_color_rgba8(255, 255, 255, (90.0 * a) as u8);
    fill_rounded(
        pixmap,
        Rect {
            x: r.x + 28.0,
            y: r.y + 44.0,
            w: 96.0,
            h: 9.0,
        },
        4.5,
        &paint,
        ts,
    );

    for item in &frame.items {
        let (cr, cg, cb) = ITEM_COLORS[item.index % ITEM_COLORS.len()];
        paint.set_color_rgba8(cr, cg, cb, (255.0 * a) as u8);
        // Radio proporcional, como los iconos de macOS.
        fill_rounded(pixmap, item.rect, item.rect.w * 0.23, &paint, ts);
    }
}

fn draw_hover_zone(pixmap: &mut Pixmap, island: &Island, ts: Transform) {
    let r = island.resting_rect();
    let range = island.config().hover_range;
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color_rgba8(255, 255, 255, 90);
    let zone = Rect {
        x: r.x - range,
        y: r.y - range,
        w: r.w + 2.0 * range,
        h: r.h + 2.0 * range,
    };
    if let Some(path) = rounded_path(zone, range + r.h / 2.0) {
        let stroke = Stroke {
            width: 1.0,
            dash: tiny_skia::StrokeDash::new(vec![6.0, 6.0], 0.0),
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, ts, None);
    }
}

fn fill_rounded(pixmap: &mut Pixmap, r: Rect, radius: f32, paint: &Paint, ts: Transform) {
    if let Some(path) = rounded_path(r, radius) {
        pixmap.fill_path(&path, paint, FillRule::Winding, ts, None);
    }
}

/// Rectángulo redondeado con curvas de Bézier cúbicas. macOS usa esquinas de
/// curvatura continua ("squircle"); para el prototipo basta con esto.
fn rounded_path(r: Rect, radius: f32) -> Option<tiny_skia::Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let rad = radius.clamp(0.0, r.w.min(r.h) / 2.0);
    let k = rad * 0.552_284_8;
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

// ---------------------------------------------------------------------------
// Capturas sin ventana
// ---------------------------------------------------------------------------

/// Reproduce un guion fijo (hover, clic, rebote, aumento, cierre) y guarda
/// PNG de los momentos clave. Sirve para revisar la animación en CI o en una
/// máquina sin pantalla.
fn write_snapshots(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let (w, h) = (WINDOW_SIZE.0 as f32, 260.0);
    let sf = 2.0;
    let mut island = Island::new(IslandConfig::default(), w);
    let mut pixmap = Pixmap::new((w * sf) as u32, (h * sf) as u32).ok_or("pixmap")?;
    let dt = 1.0 / 120.0;
    let cx = w / 2.0;

    let run = |island: &mut Island, secs: f32| {
        for _ in 0..(secs / dt) as usize {
            island.update(dt);
        }
    };
    let mut shot = |island: &Island, name: &str| -> Result<(), Box<dyn std::error::Error>> {
        render(&mut pixmap, island, sf, false);
        let path = dir.join(format!("{name}.png"));
        pixmap.save_png(&path)?;
        println!("{}", path.display());
        Ok(())
    };

    shot(&island, "01-reposo")?;
    island.pointer_moved(Some((cx + 60.0, 110.0)));
    run(&mut island, 1.0);
    shot(&island, "02-hover-cerca")?;
    island.pointer_moved(Some((cx, 24.0)));
    run(&mut island, 1.0);
    shot(&island, "03-hover-encima")?;

    island.click(cx, 24.0);
    island.pointer_moved(Some((cx + 300.0, 240.0)));
    run(&mut island, 0.12);
    shot(&island, "04-expandiendo")?;
    // Busca el punto de máximo rebote.
    let mut best = 0.0;
    for _ in 0..120 {
        run(&mut island, dt);
        let w_now = island.frame().rect.w;
        if w_now < best {
            break;
        }
        best = w_now;
    }
    shot(&island, "05-rebote")?;
    run(&mut island, 2.0);
    shot(&island, "06-expandida")?;

    let item = island.frame().items[2].rect;
    island.pointer_moved(Some((item.x + item.w / 2.0 + 8.0, item.y + 12.0)));
    run(&mut island, 1.0);
    shot(&island, "07-aumento-dock")?;
    let item = island.frame().items[2].rect;
    island.click(item.x + item.w / 2.0, item.y + item.h / 2.0);
    run(&mut island, 0.09);
    shot(&island, "08-bote")?;

    run(&mut island, 2.0);
    island.click(60.0, 240.0);
    island.pointer_moved(None);
    run(&mut island, 0.1);
    shot(&island, "09-cerrando")?;
    run(&mut island, 2.0);
    shot(&island, "10-cerrada")?;
    Ok(())
}
