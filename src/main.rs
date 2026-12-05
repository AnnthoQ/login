//! ΔTH // ACCESS — pantalla de acceso ASCII (versión de prueba, monocromática).
//!
//! Ventana sin marco, centrada y con esquinas redondeadas. Arriba el logo ΔTH
//! dibujado con campos de distancia (SDF); abajo un panel para iniciar sesión
//! o crear una cuenta con Google Authenticator (TOTP). Las cuentas se guardan
//! en Supabase (proyecto DBL, tabla ath_users); ver src/supabase.rs.
//!
//! Controles: escribir en los campos · [CTRL+V] pegar · [TAB]/[↑↓] cambiar campo
//!            [ENTER] enviar (el código se envía solo al completar 6 dígitos)
//!            [F1] paleta · arrastrar fuera del panel = mover ventana
//!            [ESC] volver al login desde el registro / salir desde el login

// Aplicación de ventana: sin consola negra detrás al abrir el .exe.
#![windows_subsystem = "windows"]

mod supabase;

use font8x8::{UnicodeFonts, BASIC_FONTS};
use minifb::{InputCallback, Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};
use std::{cell::RefCell, rc::Rc, time::Instant};

// ---------------------------------------------------------------- cuadrícula
const COLS: usize = 45;
const ROWS: usize = 44;
const CW: usize = 8; // ancho de celda en píxeles
const CH: usize = 10; // alto de celda en píxeles
const W: usize = COLS * CW; // 360 (debe ser múltiplo de 40: celdas de 8 y de 5)
const H: usize = ROWS * CH; // 440 (múltiplo de 40: celdas de 10 y de 8)

// Cuadrícula fina para el logo y el fondo: celdas de 5x8 px = el doble de caracteres.
// El panel de login sigue usando la cuadrícula normal de 8x10 para que se lea bien.
// (FW debe dividir a W y FH a H; GW x GH es el tamaño de la letra dentro de la celda.)
const FW: usize = 5;
const FH: usize = 8;
const GW: usize = 4;
const GH: usize = 6;
const FCOLS: usize = W / FW; // 72
const FROWS: usize = H / FH; // 55
const DENS_X: f32 = FW as f32 / CW as f32; // celda fina -> unidades de la cuadrícula normal
const DENS_Y: f32 = FH as f32 / CH as f32;

const RADIUS: i32 = 26; // radio de las esquinas redondeadas

const RAMP: &[u8] = b" .:-=+*#%&$@";
const DENSE: &[u8] = b"$@B%8&WM#SZ0";
const NOISE: &[u8] = b"01SZ3C8BW&$#%@?/\\|<>";
const BG_COLOR: u32 = 0x00_06_06_08;

// ---------------------------------------------------------------- panel (en celdas)
const PX0: usize = 3;
const PX1: usize = 42; // exclusivo
const PY0: usize = 19;
const PY1: usize = 39; // exclusivo
const FX0: usize = PX0 + 3; // campos de texto (33 celdas: 32 letras + cursor)
const FX1: usize = PX1 - 3;
const MAX_LEN: usize = 32;

const WHITE: [f32; 3] = [236.0, 236.0, 240.0];
const GRAY: [f32; 3] = [130.0, 130.0, 138.0];
const DIM: [f32; 3] = [78.0, 78.0, 84.0];

// ---------------------------------------------------------------- paletas (blancos, grises, plomos)
struct Palette {
    name: &'static str,
    a: [f32; 3],
}

const PALETTES: [Palette; 3] = [
    Palette { name: "SILVER", a: [200.0, 200.0, 205.0] },
    Palette { name: "PLOMO", a: [150.0, 156.0, 166.0] },
    Palette { name: "CARBON", a: [110.0, 110.0, 110.0] },
];

// ---------------------------------------------------------------- utilidades
fn rgb(r: u32, g: u32, b: u32) -> u32 {
    (r << 16) | (g << 8) | b
}

fn hash2(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0x00ff_ffff) as f32 / 16_777_216.0
}

fn hash3(x: i32, y: i32, z: i32) -> f32 {
    hash2(x.wrapping_add(z.wrapping_mul(7919)), y.wrapping_sub(z.wrapping_mul(104_729)))
}

fn vnoise(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (xf, yf) = (x - xi, y - yi);
    let (ix, iy) = (xi as i32, yi as i32);
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = yf * yf * (3.0 - 2.0 * yf);
    let a = hash2(ix, iy);
    let b = hash2(ix + 1, iy);
    let c = hash2(ix, iy + 1);
    let d = hash2(ix + 1, iy + 1);
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

type V2 = (f32, f32);
fn sub(a: V2, b: V2) -> V2 { (a.0 - b.0, a.1 - b.1) }
fn dot(a: V2, b: V2) -> f32 { a.0 * b.0 + a.1 * b.1 }

// ---------------------------------------------------------------- SDF
fn sd_box(p: V2, c: V2, half: V2) -> f32 {
    let dx = (p.0 - c.0).abs() - half.0;
    let dy = (p.1 - c.1).abs() - half.1;
    let (ox, oy) = (dx.max(0.0), dy.max(0.0));
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0)
}

/// Distancia con signo a un triángulo (fórmula de Inigo Quilez).
fn sd_tri(p: V2, p0: V2, p1: V2, p2: V2) -> f32 {
    let (e0, e1, e2) = (sub(p1, p0), sub(p2, p1), sub(p0, p2));
    let (v0, v1, v2) = (sub(p, p0), sub(p, p1), sub(p, p2));
    let pq = |v: V2, e: V2| {
        let h = (dot(v, e) / dot(e, e)).clamp(0.0, 1.0);
        (v.0 - e.0 * h, v.1 - e.1 * h)
    };
    let (pq0, pq1, pq2) = (pq(v0, e0), pq(v1, e1), pq(v2, e2));
    let s = (e0.0 * e2.1 - e0.1 * e2.0).signum();
    let d0 = (dot(pq0, pq0), s * (v0.0 * e0.1 - v0.1 * e0.0));
    let d1 = (dot(pq1, pq1), s * (v1.0 * e1.1 - v1.1 * e1.0));
    let d2 = (dot(pq2, pq2), s * (v2.0 * e2.1 - v2.1 * e2.0));
    let dx = d0.0.min(d1.0).min(d2.0);
    let dy = d0.1.min(d1.1).min(d2.1);
    -dx.sqrt() * dy.signum()
}

/// Logo ΔTH en coordenadas de la imagen original (493x409 px). Negativo = dentro.
fn logo_sdf(p: V2) -> f32 {
    let outer = sd_tri(p, (107.0, 148.0), (43.0, 266.0), (172.0, 266.0));
    let inner = sd_tri(p, (107.0, 196.0), (80.0, 243.0), (134.0, 243.0));
    let delta = outer.max(-inner);
    let t = sd_box(p, (233.5, 160.0), (58.5, 12.0)).min(sd_box(p, (234.0, 219.0), (16.0, 47.0)));
    let h = sd_box(p, (315.0, 207.0), (15.0, 59.0))
        .min(sd_box(p, (403.0, 207.0), (15.0, 59.0)))
        .min(sd_box(p, (359.0, 208.0), (44.0, 12.0)));
    delta.min(t).min(h)
}

/// Distancia con signo a un rectángulo redondeado [x0,x1] x [y0,y1] de radio r (píxeles).
fn sd_rbox(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let qx = (px - cx).abs() - (x1 - x0) / 2.0 + r;
    let qy = (py - cy).abs() - (y1 - y0) / 2.0 + r;
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

/// Rectángulo redondeado del borde de la ventana (en píxeles).
fn sd_round_rect(px: f32, py: f32) -> f32 {
    sd_rbox(px, py, 0.0, 0.0, W as f32, H as f32, RADIUS as f32)
}

// ---------------------------------------------------------------- lluvia de fondo
/// `c` = columna (fina), `y` = fila en unidades de la cuadrícula normal.
fn rain_val(c: i32, y: f32, t: f32) -> f32 {
    if hash2(c, 4) > 0.5 {
        return 0.0;
    }
    let speed = 5.0 + hash2(c, 1) * 16.0;
    let len = 6.0 + hash2(c, 2) * 22.0;
    let phase = hash2(c, 3) * 200.0;
    let period = ROWS as f32 + len;
    let head = (t * speed + phase) % period;
    let dist = head - y;
    if (0.0..len).contains(&dist) {
        let v = 1.0 - dist / len;
        v * v * 0.55 + if dist < 1.0 { 0.35 } else { 0.0 }
    } else {
        0.0
    }
}

// ---------------------------------------------------------------- capas
/// Capa fina (logo + fondo): FCOLS x FROWS caracteres pequeños.
struct Layer {
    chars: Vec<u8>,
    colors: Vec<[f32; 3]>,
}

/// Código QR ya calculado: n x n módulos, cada uno de `scale` píxeles.
#[derive(Clone)]
struct QrDraw {
    n: usize,
    dark: Vec<bool>,
    scale: usize,
}

impl QrDraw {
    fn new(data: &str) -> Option<QrDraw> {
        let code = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::L).ok()?;
        let dark = code.to_colors().iter().map(|c| *c == qrcode::Color::Dark).collect();
        Some(QrDraw { n: code.width(), dark, scale: 4 })
    }
    /// Lado total en píxeles, con 2 módulos de margen blanco a cada lado.
    fn size_px(&self) -> usize {
        (self.n + 4) * self.scale
    }
}

/// Fondo transparente para una celda de texto (se ve la forma de debajo).
const T: u32 = u32::MAX;

/// Rectángulo redondeado suavizado (antialiasing) que se dibuja bajo el texto.
struct Shape {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
    fill: Option<u32>,
    stroke: Option<u32>,
    alpha: f32,               // opacidad del relleno (vidrio: < 1)
    gap: Option<(f32, f32)>, // tramo x sin línea en el borde superior (título)
}

/// Capa del panel: cuadrícula normal; solo se dibujan las celdas usadas.
struct Frame {
    chars: Vec<u8>,
    colors: Vec<[f32; 3]>,
    bgs: Vec<u32>,
    used: Vec<bool>,
    clip: usize, // las filas >= clip no se escriben (animación de aparición del panel)
    clip_px: usize,
    shadow: bool,
    top: usize,    // fila superior del panel (crece hacia arriba al mostrar el QR)
    bottom: usize, // fila inferior (exclusiva): el panel se ajusta a su contenido
    shapes: Vec<Shape>,
    qr: Option<(QrDraw, usize, usize)>, // QR y su esquina superior izquierda en píxeles
    big: Vec<(usize, usize, u8, usize, u32)>, // dígitos grandes: centro x, y (px), carácter, escala, color
    cache: RefCell<Option<PanelCache>>,       // sombra y vidrio precalculados
}

impl Frame {
    fn new() -> Self {
        Frame {
            chars: vec![b' '; COLS * ROWS],
            colors: vec![[0.0; 3]; COLS * ROWS],
            bgs: vec![BG_COLOR; COLS * ROWS],
            used: vec![false; COLS * ROWS],
            clip: ROWS,
            clip_px: H,
            shadow: false,
            top: PY0,
            bottom: PY1,
            shapes: Vec::new(),
            qr: None,
            big: Vec::new(),
            cache: RefCell::new(None),
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn shape(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, fill: Option<u32>, stroke: Option<u32>) {
        self.shapes.push(Shape { x0, y0, x1, y1, r, fill, stroke, alpha: 1.0, gap: None });
    }
    /// Opacidad del relleno de la última forma añadida.
    fn alpha(&mut self, a: f32) {
        if let Some(s) = self.shapes.last_mut() {
            s.alpha = a;
        }
    }
    /// Texto centrado sobre la línea del marco; devuelve el tramo x que la corta.
    fn label_on_border(&mut self, row: usize, s: &str, col: [f32; 3]) -> (f32, f32) {
        let x = PX0 + (PX1 - PX0).saturating_sub(s.len()) / 2;
        self.text(x, row, s, col, T);
        ((x * CW) as f32 - 2.0, ((x + s.len()) * CW) as f32 + 2.0)
    }
    fn put(&mut self, x: usize, y: usize, ch: u8, col: [f32; 3], bg: u32) {
        if x < COLS && y < ROWS && y < self.clip {
            let i = y * COLS + x;
            self.chars[i] = ch;
            self.colors[i] = col;
            self.bgs[i] = bg;
            self.used[i] = true;
        }
    }
    fn text(&mut self, x: usize, y: usize, s: &str, col: [f32; 3], bg: u32) {
        for (i, b) in s.bytes().enumerate() {
            self.put(x + i, y, b, col, bg);
        }
    }
    fn text_center(&mut self, x0: usize, x1: usize, y: usize, s: &str, col: [f32; 3], bg: u32) {
        let s = &s[..s.len().min(x1 - x0)]; // recorta si no cabe
        let x = x0 + (x1 - x0).saturating_sub(s.len()) / 2;
        self.text(x, y, s, col, bg);
    }
}

// ---------------------------------------------------------------- escena de fondo + logo
/// logo_k: visibilidad del logo (0 = oculto; se desvanece en la pantalla del QR).
fn render_scene(f: &mut Layer, t: f32, glitch: f32, mouse: Option<V2>, pal: &Palette, logo_k: f32) {
    let a = pal.a;
    let b = [255.0 - a[0], 255.0 - a[1], 255.0 - a[2]];

    let breathe = 1.0 + 0.012 * (t * 1.7).sin();
    // LOGO_WIDTH: fracción del ancho de la ventana que ocupa el logo
    // (escala uniforme: el logo mantiene sus proporciones originales).
    const LOGO_WIDTH: f32 = 0.62;
    let scale = 375.0 / (LOGO_WIDTH * W as f32) / breathe;
    let (lcx, lcy) = (W as f32 / 2.0, (PY0 as f32 / 2.0) * CH as f32); // centrado sobre el panel
    let ph = (t % 1.4) / 1.4;
    let beat = (-ph * 9.0).exp() + if ph > 0.18 { 0.6 * (-(ph - 0.18) * 9.0).exp() } else { 0.0 };
    let intro = ((t - 0.2) / 2.8).clamp(0.0, 1.0);
    let split = 1.5 + glitch * 14.0;
    let tq = (t * 24.0).floor() as i32;

    let to_logo = |x: f32, y: f32| -> V2 { (230.5 + (x - lcx) * scale, 207.0 + (y - lcy) * scale) };

    for cy in 0..FROWS {
        let band = (cy as i32 + (hash2(tq, 5) * 8.0) as i32) / 4;
        let shift = if hash2(band, tq) < glitch * 0.45 {
            (hash2(band, tq + 999) - 0.5) * glitch * 120.0
        } else {
            0.0
        };

        for cx in 0..FCOLS {
            let idx = cy * FCOLS + cx;
            // fx, fy en unidades de la cuadrícula normal (así ruido y lluvia conservan su escala)
            let (fx, fy) = (cx as f32 * DENS_X, cy as f32 * DENS_Y);
            let mut px = (cx as f32 + 0.5) * FW as f32 + shift;
            let mut py = (cy as f32 + 0.5) * FH as f32;

            let mut mglow = 0.0;
            if let Some((mx, my)) = mouse {
                let (dx, dy) = (px - mx, py - my);
                let d2 = dx * dx + dy * dy;
                let r = 70.0;
                if d2 < r * r {
                    let k = d2.sqrt() / r;
                    let fk = 0.55 + 0.45 * k * k;
                    px = mx + dx * fk;
                    py = my + dy * fk;
                }
                mglow = (-d2 / (2.0 * 50.0 * 50.0)).exp();
            }

            let lp = to_logo(px, py);
            let d = if logo_k > 0.001 { logo_sdf(lp) } else { 1e4 };
            // lejos del logo los canales desplazados tampoco lo tocan: no hace falta calcularlos
            let (dr, dc) = if d < 45.0 {
                (logo_sdf(to_logo(px + split, py)), logo_sdf(to_logo(px - split, py)))
            } else {
                (d, d)
            };

            let n = vnoise(fx * 0.18, fy * 0.3);
            let reveal = smoothstep(n - 0.08, n + 0.08, intro * 1.15);
            let scan = 0.82 + 0.18 * (lp.1 * 0.22 - t * 5.0).sin();
            let fill = |dd: f32| smoothstep(1.6, -1.6, dd) * scan * reveal * logo_k;
            let lr = fill(dr);
            let lc = fill(dc);
            let edge = (-d.abs() / 7.0).exp() * (0.35 + 0.65 * beat) * reveal.max(0.15) * logo_k;

            let fog = vnoise(fx * 0.05 + t * 0.25, fy * 0.09 - t * 0.15) * 0.6
                + vnoise(fx * 0.13 - t * 0.4, fy * 0.22 + t * 0.3) * 0.4;
            let fogv = (fog - 0.35).max(0.0) * 0.55;
            let rain = rain_val(cx as i32, fy, t);
            let halo = smoothstep(30.0, 2.0, d) * logo_k;
            let bg = ((fogv * 0.7 + rain * 0.9) * (1.0 - 0.75 * halo) + mglow * 0.18).max(0.06);

            let logo = lr.max(lc);
            let lum = logo.max(edge * 0.55).max(bg);

            let hq = hash3(cx as i32, cy as i32, (t * 6.0 + hash2(cx as i32, cy as i32) * 6.0).floor() as i32);
            let mut ch = if logo > 0.5 {
                DENSE[(hq * DENSE.len() as f32) as usize % DENSE.len()]
            } else if rain > fogv && rain > 0.05 && edge < 0.3 {
                NOISE[(hq * NOISE.len() as f32) as usize % NOISE.len()]
            } else {
                RAMP[((lum * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1)]
            };

            let mut c = [0.0f32; 3];
            for k in 0..3 {
                c[k] = lr * a[k] + lc * b[k] + edge * a[k] * 0.9 + bg * a[k];
            }
            if rain > 0.85 && logo < 0.1 {
                c = [c[0].max(230.0), c[1].max(230.0), c[2].max(235.0)];
            }
            if hash3(cx as i32, cy as i32, tq) < glitch * 0.06 {
                ch = NOISE[(hq * 97.0) as usize % NOISE.len()];
                c = WHITE;
            }

            let vx = fx / COLS as f32 - 0.5;
            let vy = fy / ROWS as f32 - 0.5;
            let vig = (1.0 - (vx * vx + vy * vy) * 1.1).max(0.0);
            for v in c.iter_mut() {
                *v = (*v * vig).clamp(0.0, 255.0);
            }

            f.chars[idx] = ch;
            f.colors[idx] = c;
        }
    }
}

// ---------------------------------------------------------------- login / crear cuenta (Google Authenticator)
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Login,
    Register,
}

/// Registro en curso: el usuario ya existe (sin confirmar) y hay que escanear el QR.
struct Enroll {
    user: String,
    secret: String,
    qr: QrDraw,
}

struct Ui {
    mode: Mode,
    enroll: Option<Enroll>,
    focus: usize,        // índice dentro de layout()
    fields: [String; 2], // 0 = usuario, 1 = código de 6 dígitos
    msg: String,
    msg_ok: bool,
    msg_t: f32,
    busy: bool, // esperando respuesta de Supabase
}

#[derive(PartialEq)]
enum Hit {
    Link, // enlace pequeño "crear cuenta" (solo en el login)
    Field(usize),
    Button,
    Panel,
    Outside,
}

fn group4(s: &str) -> String {
    s.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

impl Ui {
    fn new() -> Self {
        Ui {
            mode: Mode::Login,
            enroll: None,
            focus: 0,
            fields: Default::default(),
            msg: String::new(),
            msg_ok: true,
            msg_t: 0.0,
            busy: false,
        }
    }

    fn top(&self) -> usize {
        if self.enroll.is_some() {
            // la pantalla del QR va centrada verticalmente en la ventana
            (ROWS - (self.qr_rows() + 15)) / 2
        } else {
            PY0
        }
    }

    fn qr_rows(&self) -> usize {
        self.enroll.as_ref().map(|e| e.qr.size_px().div_ceil(CH)).unwrap_or(0)
    }

    /// Primera fila libre debajo del QR.
    fn base(&self) -> usize {
        self.top() + 2 + self.qr_rows() + 1
    }

    fn qr_pos(&self) -> Option<(usize, usize)> {
        self.enroll.as_ref().map(|e| ((W - e.qr.size_px()) / 2, (self.top() + 2) * CH))
    }

    /// (etiqueta, fila de la etiqueta, campo). El usuario ocupa la fila siguiente;
    /// el código (campo 1) son 6 casillas grandes en las 5 filas siguientes.
    fn layout(&self) -> Vec<(&'static str, usize, usize)> {
        let top = self.top();
        match (self.mode, &self.enroll) {
            (Mode::Login, _) => vec![("USUARIO", top + 3, 0), ("CODIGO", top + 7, 1)],
            (Mode::Register, None) => vec![("USUARIO", top + 3, 0)],
            (Mode::Register, Some(_)) => vec![("CODIGO", self.base() + 3, 1)],
        }
    }

    /// El código se envía solo al completar los 6 dígitos: la pantalla del QR no tiene botón.
    fn button_row(&self) -> Option<usize> {
        match (self.mode, &self.enroll) {
            (Mode::Login, _) => Some(self.top() + 14),
            (Mode::Register, None) => Some(self.top() + 7),
            (Mode::Register, Some(_)) => None,
        }
    }

    fn msg_row(&self) -> usize {
        match (self.mode, &self.enroll) {
            (Mode::Login, _) => self.top() + 16,
            (Mode::Register, None) => self.top() + 9,
            (Mode::Register, Some(_)) => self.base() + 10,
        }
    }

    /// Enlace pequeño "crear cuenta" (solo en el login; Esc vuelve desde el registro).
    fn link_row(&self) -> Option<usize> {
        if self.mode == Mode::Login { Some(self.top() + 18) } else { None }
    }

    /// Fila inferior (exclusiva) del panel: se ajusta al contenido de cada pantalla.
    fn bottom(&self) -> usize {
        let b = match (self.mode, &self.enroll) {
            (Mode::Login, _) => self.top() + 20,
            (Mode::Register, None) => self.top() + 11,
            (Mode::Register, Some(_)) => self.base() + 12,
        };
        b.min(ROWS - 1)
    }

    fn button_label(&self) -> &'static str {
        if self.mode == Mode::Login { "ENTRAR" } else { "GENERAR QR" }
    }

    fn focused_field(&self) -> usize {
        self.layout().get(self.focus).map(|l| l.2).unwrap_or(0)
    }

    fn set_mode(&mut self, m: Mode) {
        if self.busy {
            return;
        }
        if self.mode != m || self.enroll.is_some() {
            self.mode = m;
            self.enroll = None;
            self.fields = Default::default();
            self.focus = 0;
            self.msg.clear();
        }
    }

    /// Añade un carácter al campo activo si es válido. Devuelve true si con él
    /// el código queda completo (6 dígitos).
    fn push_char(&mut self, c: char) -> bool {
        let fid = self.focused_field();
        let field = &mut self.fields[fid];
        if fid == 0 {
            let c = c.to_ascii_lowercase();
            if (c.is_ascii_alphanumeric() || "._-".contains(c)) && field.len() < MAX_LEN {
                field.push(c);
            }
            false
        } else if c.is_ascii_digit() && field.len() < 6 {
            field.push(c);
            field.len() == 6
        } else {
            false
        }
    }

    fn say(&mut self, msg: &str, ok: bool, t: f32) {
        self.msg = msg.to_string();
        self.msg_ok = ok;
        self.msg_t = t;
    }

    /// Valida y envía el formulario a Supabase. Devuelve la intensidad del glitch.
    fn submit(&mut self, client: &supabase::Client, t: f32) -> f32 {
        if self.busy {
            return 0.0;
        }
        let user = self.fields[0].clone();
        let code = self.fields[1].clone();
        match (self.mode, &self.enroll) {
            (Mode::Login, _) => {
                if user.is_empty() {
                    // el código se conserva: tras escribir el usuario basta con ENTER
                    self.focus = 0;
                    self.say("ESCRIBE TU USUARIO Y PULSA ENTER", false, t);
                    return 0.5;
                }
                if code.len() != 6 {
                    self.say("EL CODIGO TIENE 6 DIGITOS", false, t);
                    return 0.5;
                }
                client.send(supabase::Req::Login(user, code));
            }
            (Mode::Register, None) => {
                if user.len() < 3 {
                    self.say("USUARIO: MINIMO 3 CARACTERES", false, t);
                    return 0.5;
                }
                client.send(supabase::Req::Register(user));
            }
            (Mode::Register, Some(e)) => {
                if code.len() != 6 {
                    self.say("ESCRIBE EL CODIGO DE 6 DIGITOS", false, t);
                    return 0.5;
                }
                client.send(supabase::Req::Confirm(e.user.clone(), code));
            }
        }
        self.busy = true;
        self.msg.clear();
        0.0
    }

    /// Procesa la respuesta de Supabase. Devuelve la intensidad del glitch.
    fn handle(&mut self, r: supabase::Resp, t: f32) -> f32 {
        use supabase::Kind;
        self.busy = false;
        let v = match r.result {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[SUPABASE] {e}");
                self.say("SIN CONEXION CON EL SERVIDOR", false, t);
                return 0.8;
            }
        };
        let ok = v["ok"].as_bool() == Some(true);
        let err = v["error"].as_str().unwrap_or("");
        match r.kind {
            Kind::Register => {
                if ok {
                    let user = v["username"].as_str().unwrap_or_default().to_string();
                    let secret = v["secret"].as_str().unwrap_or_default().to_string();
                    let uri = v["uri"].as_str().unwrap_or_default();
                    match QrDraw::new(uri) {
                        Some(qr) => {
                            self.enroll = Some(Enroll { user, secret, qr });
                            self.fields[1].clear();
                            self.focus = 0;
                            self.msg.clear();
                            0.4
                        }
                        None => {
                            self.say("NO SE PUDO GENERAR EL QR", false, t);
                            0.8
                        }
                    }
                } else {
                    let m = match err {
                        "exists" => "ESE USUARIO YA EXISTE",
                        "pending" => "USUARIO EN USO // PRUEBA EN 10 MIN",
                        "bad_username" => "USUARIO: 3-32 DE a-z 0-9 . _ -",
                        _ => "NO SE PUDO REGISTRAR",
                    };
                    self.say(m, false, t);
                    0.8
                }
            }
            Kind::Confirm => {
                if ok {
                    let user = self.enroll.take().map(|e| e.user).unwrap_or_default();
                    self.mode = Mode::Login;
                    self.fields = [user, String::new()];
                    self.focus = 1;
                    self.say("CUENTA ACTIVA // YA PUEDES ENTRAR", true, t);
                    0.4
                } else if err == "bad_code" {
                    self.fields[1].clear();
                    self.say("CODIGO INCORRECTO // REINTENTA", false, t);
                    0.8
                } else {
                    self.enroll = None;
                    self.say("REGISTRO CADUCADO // REPITELO", false, t);
                    0.8
                }
            }
            Kind::Login => {
                self.fields[1].clear();
                if ok {
                    let user = v["username"].as_str().unwrap_or_default().to_uppercase();
                    self.say(&format!("ACCESO OK // HOLA {user}"), true, t);
                    0.6
                } else if err == "locked" {
                    let mins = (v["seconds"].as_i64().unwrap_or(300).max(1) + 59) / 60;
                    let wait = if mins >= 60 { format!("{} H", (mins + 59) / 60) } else { format!("{mins} MIN") };
                    self.say(&format!("BLOQUEADO // ESPERA {wait}"), false, t);
                    1.0
                } else {
                    self.focus = 1;
                    self.say("USUARIO O CODIGO INCORRECTO", false, t);
                    1.0
                }
            }
        }
    }

    /// Qué hay bajo una celda.
    fn hit(&self, cx: usize, cy: usize) -> Hit {
        let top = self.top();
        let half = LINK.len() / 2 + 1;
        let mid = (PX0 + PX1) / 2;
        if Some(cy) == self.link_row() && (mid - half..mid + half).contains(&cx) {
            return Hit::Link;
        }
        for (i, (_, row, fid)) in self.layout().iter().enumerate() {
            if *fid == 1 {
                // casillas del código: ocupan unas 5 filas bajo la etiqueta
                let (x0, x1) = (otp_x0() / CW, (otp_x0() + OTP_TOTAL) / CW + 1);
                if (x0..x1).contains(&cx) && (*row..=row + 5).contains(&cy) {
                    return Hit::Field(i);
                }
            } else if (FX0..FX1).contains(&cx) && (cy == *row || cy == row + 1) {
                return Hit::Field(i);
            }
        }
        if (FX0..FX1).contains(&cx) && Some(cy) == self.button_row() {
            return Hit::Button;
        }
        if (PX0..PX1).contains(&cx) && (top..self.bottom()).contains(&cy) {
            Hit::Panel
        } else {
            Hit::Outside
        }
    }
}

const LINK: &str = "crear cuenta";
// casillas del código de 6 dígitos (en píxeles)
const OTP_BW: usize = 34;
const OTP_BH: usize = 40;
const OTP_GAP: usize = 7;
const OTP_TOTAL: usize = 6 * OTP_BW + 5 * OTP_GAP;
const fn otp_x0() -> usize {
    (W - OTP_TOTAL) / 2
}

/// Campo del código: 6 casillas grandes centradas, con la activa resaltada.
fn draw_code(f: &mut Frame, ui: &Ui, row: usize, focused: bool, t: f32) {
    f.text_center(PX0 + 1, PX1 - 1, row, "CODIGO", if focused { WHITE } else { GRAY }, T);
    let code = ui.fields[1].as_bytes();
    let y0 = (row + 1) * CH + 2;
    let active = if focused && !ui.busy && code.len() < 6 { Some(code.len()) } else { None };
    for i in 0..6 {
        let x0 = otp_x0() + i * (OTP_BW + OTP_GAP);
        let (fill, stroke) = if active == Some(i) {
            (rgb(26, 26, 31), rgb(170, 170, 180))
        } else if i < code.len() {
            (rgb(20, 20, 24), rgb(80, 80, 90))
        } else {
            (rgb(17, 17, 21), rgb(44, 44, 50))
        };
        let (fx, fy) = (x0 as f32, y0 as f32);
        f.shape(fx, fy, fx + OTP_BW as f32, fy + OTP_BH as f32, 6.0, Some(fill), Some(stroke));
        f.alpha(0.6);
        if let Some(&d) = code.get(i) {
            let sc = 3;
            let col = if ui.busy { rgb(110, 110, 118) } else { rgb(232, 232, 238) };
            f.big.push((x0 + OTP_BW / 2, y0 + OTP_BH / 2, d, sc, col));
        } else if active == Some(i) && (t * 2.0) as i32 % 2 == 0 {
            // cursor: barra corta abajo de la casilla activa
            let (cx0, cy0) = (fx + 11.0, fy + OTP_BH as f32 - 10.0);
            f.shape(cx0, cy0, cx0 + 14.0, cy0 + 2.0, 1.0, Some(rgb(200, 200, 206)), None);
        }
    }
}

fn draw_ui(f: &mut Frame, ui: &Ui, t: f32, hover: &Hit, _pal_name: &str) {
    let top = ui.top();
    let bottom = ui.bottom();

    f.used.fill(false);
    f.shapes.clear();
    f.qr = None;
    f.big.clear();
    f.shadow = t > 1.0; // la sombra y el panel aparecen tras la intro
    f.top = top;
    f.bottom = bottom;

    // el panel aparece de arriba abajo después de la intro
    let shown = ((t - 1.0) * 45.0).max(0.0) as usize;
    f.clip = (top + shown).min(ROWS);
    f.clip_px = if t > 1.0 { f.clip * CH } else { 0 };

    // panel: rectángulo redondeado con línea fina
    // el relleno es el vidrio (blit); aquí solo va el contorno, cortado bajo el título
    let (px0, py0, px1, py1) = panel_rect(top, bottom);
    let title = if ui.mode == Mode::Login { " LOGIN " } else { " CREAR CUENTA " };
    let gap = f.label_on_border(top, title, WHITE);
    f.shape(px0, py0, px1, py1, 10.0, None, Some(rgb(92, 92, 104)));
    if let Some(s) = f.shapes.last_mut() {
        s.gap = Some(gap);
    }

    // QR (con fondo claro redondeado) + clave manual en dos líneas
    if let (Some(e), Some((qx, qy))) = (&ui.enroll, ui.qr_pos()) {
        let size = e.qr.size_px();
        if qy + size <= f.clip_px {
            let (x0, y0) = (qx as f32, qy as f32);
            f.shape(x0, y0, x0 + size as f32, y0 + size as f32, 6.0, Some(rgb(236, 236, 240)), None);
            f.qr = Some((e.qr.clone(), qx, qy));
        }
        let b = ui.base();
        let half = e.secret.len() / 2;
        f.text_center(PX0 + 1, PX1 - 1, b, &group4(&e.secret[..half]), WHITE, T);
        f.text_center(PX0 + 1, PX1 - 1, b + 1, &group4(&e.secret[half..]), WHITE, T);
    }

    // campos: caja redondeada; la activa se resalta con su borde
    for (i, (label, row, fid)) in ui.layout().iter().enumerate() {
        let focused = ui.focus == i;
        if *fid == 1 {
            draw_code(f, ui, *row, focused, t);
            continue;
        }
        f.text(FX0, *row, label, if focused { WHITE } else { GRAY }, T);
        let (fill, stroke) = if focused {
            (rgb(26, 26, 31), rgb(150, 150, 160))
        } else {
            (rgb(17, 17, 21), rgb(44, 44, 50))
        };
        let y0 = ((row + 1) * CH) as f32 - 1.0;
        f.shape((FX0 * CW) as f32 - 5.0, y0, (FX1 * CW) as f32 + 5.0, y0 + 13.0, 4.0, Some(fill), Some(stroke));
        f.alpha(0.6);
        let s = &ui.fields[*fid];
        f.text(FX0, row + 1, s, [225.0, 225.0, 230.0], T);
        if focused && !ui.busy && (t * 2.0) as i32 % 2 == 0 {
            f.put(FX0 + s.len(), row + 1, b'_', WHITE, T);
        }
    }

    // botón redondeado
    if let Some(brow) = ui.button_row() {
        let hot = *hover == Hit::Button && !ui.busy;
        let (fill, stroke) = if hot { (rgb(62, 62, 70), rgb(120, 120, 130)) } else { (rgb(32, 32, 38), rgb(58, 58, 66)) };
        let y0 = (brow * CH) as f32 - 3.0;
        f.shape((FX0 * CW) as f32 - 5.0, y0, (FX1 * CW) as f32 + 5.0, y0 + 16.0, 5.0, Some(fill), Some(stroke));
        f.alpha(0.75);
        f.text_center(FX0, FX1, brow, ui.button_label(), if ui.busy { GRAY } else { WHITE }, T);
    }

    // mensaje
    let mrow = ui.msg_row();
    if ui.busy {
        let dots = ".".repeat((t * 3.0) as usize % 4);
        f.text_center(PX0 + 1, PX1 - 1, mrow, &format!("CONECTANDO{dots:<3}"), GRAY, T);
    } else if !ui.msg.is_empty() {
        let age = t - ui.msg_t;
        let col = if ui.msg_ok {
            WHITE
        } else if age < 0.6 && (age * 16.0) as i32 % 2 == 0 {
            [90.0, 90.0, 96.0]
        } else {
            [200.0, 200.0, 206.0]
        };
        let prefix = if ui.msg_ok { ">> " } else { "!! " };
        f.text_center(PX0 + 1, PX1 - 1, mrow, &format!("{}{}", prefix, ui.msg), col, T);
    }

    // enlace pequeño abajo (solo en el login; Esc vuelve desde el registro)
    if let Some(lrow) = ui.link_row() {
        let hot = *hover == Hit::Link && !ui.busy;
        f.text_center(PX0, PX1, lrow, LINK, if hot { WHITE } else { DIM }, T);
        if hot {
            let x = PX0 + (PX1 - PX0 - LINK.len()) / 2;
            let y = ((lrow + 1) * CH) as f32;
            f.shape((x * CW) as f32, y, ((x + LINK.len()) * CW) as f32, y + 1.0, 0.0, Some(rgb(200, 200, 206)), None);
        }
    }

    f.clip = ROWS;
}

// ---------------------------------------------------------------- blit
fn build_glyphs() -> Vec<[u8; 8]> {
    (0u8..128).map(|c| BASIC_FONTS.get(c as char).unwrap_or([0; 8])).collect()
}

fn to_u32(c: [f32; 3], k: f32) -> u32 {
    rgb((c[0] * k) as u32, (c[1] * k) as u32, (c[2] * k) as u32)
}

/// Mezcla `src` sobre `dst` con opacidad `a` (0..1).
fn mix(dst: u32, src: u32, a: f32) -> u32 {
    if a <= 0.0 {
        return dst;
    }
    if a >= 1.0 {
        return src;
    }
    let ch = |s: u32| ((dst >> s) & 255) as f32 * (1.0 - a) + ((src >> s) & 255) as f32 * a;
    rgb(ch(16) as u32, ch(8) as u32, ch(0) as u32)
}

/// Borde de la ventana, precalculado: opacidad de cada píxel (esquinas suavizadas)
/// y la línea fina del contorno, también suavizada.
struct WindowEdge {
    alpha: Vec<u8>,
    stroke: Vec<(usize, f32)>,
}

fn build_edge() -> WindowEdge {
    let mut alpha = vec![255u8; W * H];
    let mut stroke = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let d = sd_round_rect(x as f32 + 0.5, y as f32 + 0.5);
            alpha[y * W + x] = ((0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
            let s = (1.0 - (d + 1.3).abs()).clamp(0.0, 1.0);
            if s > 0.0 {
                stroke.push((y * W + x, s * 0.9));
            }
        }
    }
    WindowEdge { alpha, stroke }
}

/// Versión GW x GH de cada letra: reduce la fuente 8x8 (un píxel destino se enciende
/// si alguno de los píxeles de origen que cubre está encendido).
fn build_small_glyphs(glyphs: &[[u8; 8]]) -> Vec<[u8; 8]> {
    glyphs
        .iter()
        .map(|g| {
            let mut s = [0u8; 8];
            for r in 0..GH {
                let (y0, y1) = (r * 8 / GH, ((r + 1) * 8).div_ceil(GH));
                for c in 0..GW {
                    let (x0, x1) = (c * 8 / GW, ((c + 1) * 8).div_ceil(GW));
                    let on = (y0..y1).any(|y| (x0..x1).any(|x| (g[y] >> x) & 1 == 1));
                    if on {
                        s[r] |= 1 << c;
                    }
                }
            }
            s
        })
        .collect()
}

/// Dibuja una forma con bordes suavizados, sin pasar de la fila `clip_px`.
fn draw_shape(buf: &mut [u32], s: &Shape, clip_px: usize) {
    let xa = (s.x0.floor() as isize - 1).max(0) as usize;
    let xb = ((s.x1.ceil() as usize) + 1).min(W);
    let ya = (s.y0.floor() as isize - 1).max(0) as usize;
    let yb = ((s.y1.ceil() as usize) + 1).min(H).min(clip_px);
    // interior (lejos del borde y de las esquinas): relleno directo, sin calcular distancias
    let (ix0, ix1) = ((s.x0 + 2.0).ceil() as usize, (s.x1 - 2.0).floor().max(0.0) as usize);
    for y in ya..yb {
        let mid = y as f32 > s.y0 + s.r + 1.0 && ((y + 1) as f32) < s.y1 - s.r - 1.0;
        for x in xa..xb {
            let i = y * W + x;
            if mid && x >= ix0 && x < ix1 {
                if let Some(fill) = s.fill {
                    buf[i] = if s.alpha >= 1.0 { fill } else { mix(buf[i], fill, s.alpha) };
                }
                continue;
            }
            let d = sd_rbox(x as f32 + 0.5, y as f32 + 0.5, s.x0, s.y0, s.x1, s.y1, s.r);
            if let Some(fill) = s.fill {
                buf[i] = mix(buf[i], fill, (0.5 - d).clamp(0.0, 1.0) * s.alpha);
            }
            if let Some(stroke) = s.stroke {
                let mut a = (1.0 - (d + 0.5).abs()).clamp(0.0, 1.0);
                if let Some((g0, g1)) = s.gap {
                    let px = x as f32 + 0.5;
                    if (y as f32) < s.y0 + s.r && px > g0 && px < g1 {
                        a = 0.0;
                    }
                }
                buf[i] = mix(buf[i], stroke, a);
            }
        }
    }
}

/// Rectángulo del panel en píxeles (el mismo que dibuja draw_ui).
fn panel_rect(top: usize, bottom: usize) -> (f32, f32, f32, f32) {
    ((PX0 * CW) as f32 + 2.0, (top * CH) as f32 + 4.0, (PX1 * CW) as f32 - 2.0, (bottom * CH) as f32 - 4.0)
}

/// Desenfoque de caja en una dirección sobre `src` (w x h), radio `r`, bordes repetidos.
fn box_pass(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: usize, horiz: bool) {
    let (len, lines) = if horiz { (w, h) } else { (h, w) };
    let at = |line: usize, k: usize| if horiz { line * w + k } else { k * w + line };
    let norm = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let mut acc = [0.0f32; 3];
        for k in 0..=2 * r {
            let s = src[at(line, k.saturating_sub(r).min(len - 1))];
            for c in 0..3 {
                acc[c] += s[c];
            }
        }
        for k in 0..len {
            let o = &mut dst[at(line, k)];
            for c in 0..3 {
                o[c] = acc[c] * norm;
            }
            let add = src[at(line, (k + r + 1).min(len - 1))];
            let sub = src[at(line, k.saturating_sub(r))];
            for c in 0..3 {
                acc[c] += add[c] - sub[c];
            }
        }
    }
}

/// Lo que no cambia mientras el panel no cambie de tamaño: la sombra y, para el
/// vidrio, la cobertura del borde redondeado y el brillo + grano de cada píxel.
struct PanelCache {
    key: (usize, usize),
    shadow: Vec<(u32, u32)>,    // (índice, oscurecimiento 0..256)
    glass: Vec<(u32, u32, f32)>, // (índice, cobertura 0..256, brillo + grano)
    region: (usize, usize, usize, usize), // zona que se desenfoca: xa, ya, w, h
}

fn build_panel_cache(top: usize, bottom: usize) -> PanelCache {
    let (px0, py0, px1, py1) = panel_rect(top, bottom);

    let mut shadow = Vec::new();
    let reach = 24.0;
    let ya = (py0 - reach).max(0.0) as usize;
    let yb = ((py1 + reach) as usize).min(H);
    for y in ya..yb {
        for x in 0..W {
            let d = sd_rbox(x as f32 + 0.5, y as f32 + 0.5, px0, py0 + 3.0, px1, py1 + 3.0, 12.0);
            if d > -2.0 && d < reach {
                let k = (1.0 - d.max(0.0) / reach).powi(2) * 0.8;
                shadow.push(((y * W + x) as u32, (k * 256.0) as u32));
            }
        }
    }

    let mut glass = Vec::new();
    for y in py0 as usize..(py1.ceil() as usize + 1).min(H) {
        // brillo suave que baja desde el borde superior
        let sheen = (1.0 - (y as f32 - py0) / 70.0).clamp(0.0, 1.0).powi(2) * 16.0;
        for x in px0 as usize..(px1.ceil() as usize + 1).min(W) {
            let cov = (0.5 - sd_rbox(x as f32 + 0.5, y as f32 + 0.5, px0, py0, px1, py1, 10.0)).clamp(0.0, 1.0);
            if cov > 0.0 {
                let grain = (hash2(x as i32, y as i32) - 0.5) * 5.0;
                glass.push(((y * W + x) as u32, (cov * 256.0) as u32, sheen + grain));
            }
        }
    }

    let ex = 16;
    let xa = (px0 as usize).saturating_sub(ex);
    let xb = (px1 as usize + ex + 1).min(W);
    let ya = (py0 as usize).saturating_sub(ex);
    let yb = (py1 as usize + ex + 1).min(H);
    PanelCache { key: (top, bottom), shadow, glass, region: (xa, ya, xb - xa, yb - ya) }
}

/// Oscurece hacia negro: p * (256 - k) / 256 por canal.
fn darken(p: u32, k: u32) -> u32 {
    let m = 256 - k.min(256);
    ((((p >> 16) & 255) * m >> 8) << 16) | ((((p >> 8) & 255) * m >> 8) << 8) | ((p & 255) * m >> 8)
}

/// Panel de vidrio: fondo desenfocado (a media resolución) + tinte oscuro
/// translúcido + brillo arriba + grano.
fn glass(buf: &mut [u32], f: &Frame, pc: &PanelCache) {
    let (xa, ya, w, h) = pc.region;
    let (w2, h2) = (w.div_ceil(2), h.div_ceil(2));
    // reducir a la mitad (media de 2x2)
    let mut a = vec![[0.0f32; 3]; w2 * h2];
    for y in 0..h {
        let row = (ya + y) * W + xa;
        let arow = (y / 2) * w2;
        for x in 0..w {
            let p = buf[row + x];
            let o = &mut a[arow + x / 2];
            o[0] += ((p >> 16) & 255) as f32 * 0.25;
            o[1] += ((p >> 8) & 255) as f32 * 0.25;
            o[2] += (p & 255) as f32 * 0.25;
        }
    }
    let mut b = vec![[0.0f32; 3]; w2 * h2];
    for _ in 0..2 {
        box_pass(&a, &mut b, w2, h2, 4, true);
        box_pass(&b, &mut a, w2, h2, 4, false);
    }
    let tint = [14.0 * 0.55, 14.0 * 0.55, 18.0 * 0.55];
    let limit = (f.clip_px * W) as u32;
    for &(i, cov, add) in &pc.glass {
        if i >= limit {
            break; // la lista va por filas: lo demás está bajo el recorte
        }
        let (x, y) = (i as usize % W, i as usize / W);
        let s = a[((y - ya) / 2) * w2 + (x - xa) / 2];
        let ch = |c: usize| (s[c] * 0.6075 + tint[c] + add).clamp(0.0, 255.0) as u32;
        let g = rgb(ch(0), ch(1), ch(2));
        let p = &mut buf[i as usize];
        *p = if cov >= 256 { g } else { mix(*p, g, cov as f32 / 256.0) };
    }
}

fn blit(layer: &Layer, f: &Frame, glyphs: &[[u8; 8]], small: &[[u8; 8]], edge: &WindowEdge, buf: &mut [u32]) {
    // 1) capa fina: logo + fondo
    buf.fill(BG_COLOR);
    for cy in 0..FROWS {
        for cx in 0..FCOLS {
            let idx = cy * FCOLS + cx;
            let ch = layer.chars[idx];
            if ch == b' ' {
                continue;
            }
            let glyph = small[(ch & 0x7f) as usize];
            let col = layer.colors[idx];
            let bright = to_u32(col, 1.0);
            let dim = to_u32(col, 0.68); // scanlines
            for (gy, bits) in glyph.iter().take(GH).enumerate() {
                let y = cy * FH + 1 + gy;
                let c = if y & 1 == 1 { dim } else { bright };
                let row = y * W + cx * FW;
                for gx in 0..GW {
                    if (bits >> gx) & 1 == 1 {
                        buf[row + gx] = c;
                    }
                }
            }
        }
    }

    // 2) sombra difusa alrededor del panel (se desvanece en ~24 px)
    // 2b) vidrio esmerilado: desenfoca lo que hay detrás del panel y lo tiñe
    if f.shadow {
        let mut cache = f.cache.borrow_mut();
        if cache.as_ref().map(|c| c.key) != Some((f.top, f.bottom)) {
            *cache = Some(build_panel_cache(f.top, f.bottom));
        }
        let pc = cache.as_ref().unwrap();
        let limit = ((f.clip_px + 24) * W) as u32;
        for &(i, k) in &pc.shadow {
            if i >= limit {
                break;
            }
            buf[i as usize] = darken(buf[i as usize], k);
        }
        glass(buf, f, pc);
    }

    // 3) formas del panel (fondo, campos, botón, subrayados, fondo del QR)
    for s in &f.shapes {
        draw_shape(buf, s, f.clip_px);
    }

    // 4) módulos oscuros del QR
    if let Some((qr, qx, qy)) = &f.qr {
        let dark = rgb(8, 8, 10);
        for my in 0..qr.n {
            for mx in 0..qr.n {
                if !qr.dark[my * qr.n + mx] {
                    continue;
                }
                for y in 0..qr.scale {
                    let py = qy + (my + 2) * qr.scale + y;
                    let row = py * W + qx + (mx + 2) * qr.scale;
                    buf[row..row + qr.scale].fill(dark);
                }
            }
        }
    }

    // 4b) dígitos grandes del código (fuente 8x8 ampliada)
    for &(cx, cy, ch, sc, col) in &f.big {
        let glyph = glyphs[(ch & 0x7f) as usize];
        // caja real del glifo (font8x8 no centra los dígitos en su celda)
        let cols = glyph.iter().fold(0u8, |a, b| a | b);
        if cols == 0 {
            continue;
        }
        let (gx0, gx1) = (cols.trailing_zeros() as usize, 8 - cols.leading_zeros() as usize);
        let gy0 = glyph.iter().position(|b| *b != 0).unwrap_or(0);
        let gy1 = 8 - glyph.iter().rev().position(|b| *b != 0).unwrap_or(0);
        let x0 = cx - (gx0 + gx1) * sc / 2;
        let y0 = cy - (gy0 + gy1) * sc / 2;
        if y0 + 8 * sc > f.clip_px {
            continue;
        }
        for (gy, bits) in glyph.iter().enumerate() {
            for gx in 0..8 {
                if (bits >> gx) & 1 == 1 {
                    for y in 0..sc {
                        let row = (y0 + gy * sc + y) * W + x0 + gx * sc;
                        buf[row..row + sc].fill(col);
                    }
                }
            }
        }
    }

    // 5) texto del panel con la fuente normal
    for cy in 0..ROWS {
        for cx in 0..COLS {
            let idx = cy * COLS + cx;
            if !f.used[idx] {
                continue;
            }
            let bg = f.bgs[idx];
            if bg != T {
                for py in 0..CH {
                    let row = (cy * CH + py) * W + cx * CW;
                    buf[row..row + CW].fill(bg);
                }
            }
            let ch = f.chars[idx];
            if ch == b' ' {
                continue;
            }
            let glyph = glyphs[(ch & 0x7f) as usize];
            let col = f.colors[idx];
            let bright = to_u32(col, 1.0);
            let dim = to_u32(col, 0.82); // scanlines suaves para el texto del panel
            for (gy, bits) in glyph.iter().enumerate() {
                let y = cy * CH + 1 + gy;
                let c = if y & 1 == 1 { dim } else { bright };
                let row = y * W + cx * CW;
                for gx in 0..8 {
                    if (bits >> gx) & 1 == 1 {
                        buf[row + gx] = c;
                    }
                }
            }
        }
    }

    // 6) contorno fino de la ventana (suavizado)
    let line = rgb(84, 84, 94);
    for &(i, a) in &edge.stroke {
        buf[i] = mix(buf[i], line, a);
    }
}

// ---------------------------------------------------------------- Windows: centrar + redondear
fn screen_size() -> (i32, i32) {
    use winapi::um::winuser::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

fn cursor_pos() -> (i32, i32) {
    let mut p = winapi::shared::windef::POINT { x: 0, y: 0 };
    unsafe { winapi::um::winuser::GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Ventana "por capas" de Windows: cada píxel lleva su propia opacidad, así las
/// esquinas redondeadas se suavizan de verdad contra el escritorio (en Windows 10
/// un recorte normal de la ventana deja escalones).
struct Layered {
    hwnd: winapi::shared::windef::HWND,
    mem_dc: winapi::shared::windef::HDC,
    bits: *mut u32,
}

impl Layered {
    fn new(window: &Window) -> Option<Layered> {
        use std::ptr::null_mut;
        use winapi::shared::windef::HWND;
        use winapi::um::wingdi::*;
        use winapi::um::winuser::*;
        unsafe {
            let hwnd = window.get_window_handle() as HWND;
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as isize);

            let screen = GetDC(null_mut());
            let mem_dc = CreateCompatibleDC(screen);
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = W as i32;
            bmi.bmiHeader.biHeight = -(H as i32); // de arriba hacia abajo
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut winapi::ctypes::c_void = null_mut();
            let dib = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            ReleaseDC(null_mut(), screen);
            if dib.is_null() || bits.is_null() {
                return None;
            }
            SelectObject(mem_dc, dib as _);
            Some(Layered { hwnd, mem_dc, bits: bits as *mut u32 })
        }
    }

    /// Envía el fotograma a la ventana con la opacidad por píxel (premultiplicada).
    fn present(&self, buf: &[u32], alpha: &[u8]) {
        use std::ptr::null_mut;
        use winapi::shared::windef::{POINT, SIZE};
        use winapi::um::wingdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
        use winapi::um::winuser::{UpdateLayeredWindow, ULW_ALPHA};
        unsafe {
            let dst = std::slice::from_raw_parts_mut(self.bits, W * H);
            for i in 0..W * H {
                let a = alpha[i] as u32;
                let p = buf[i];
                dst[i] = if a == 255 {
                    0xFF00_0000 | p
                } else {
                    let pm = |s: u32| (((p >> s) & 255) * a + 127) / 255;
                    (a << 24) | (pm(16) << 16) | (pm(8) << 8) | pm(0)
                };
            }
            let mut size = SIZE { cx: W as i32, cy: H as i32 };
            let mut src = POINT { x: 0, y: 0 };
            let mut blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA,
            };
            UpdateLayeredWindow(self.hwnd, null_mut(), null_mut(), &mut size, self.mem_dc, &mut src, 0, &mut blend, ULW_ALPHA);
        }
    }
}

/// Texto del portapapeles de Windows (vacío si no hay texto).
fn clipboard_text() -> String {
    use winapi::um::winbase::{GlobalLock, GlobalUnlock};
    use winapi::um::winuser::{CloseClipboard, GetClipboardData, OpenClipboard, CF_UNICODETEXT};
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return String::new();
        }
        let mut out = String::new();
        let h = GetClipboardData(CF_UNICODETEXT);
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let mut len = 0;
                while *p.add(len) != 0 && len < 4096 {
                    len += 1;
                }
                out = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

// ---------------------------------------------------------------- entrada de texto
struct TypedChars(Rc<RefCell<Vec<char>>>);

impl InputCallback for TypedChars {
    fn add_char(&mut self, c: u32) {
        if (32..127).contains(&c) {
            self.0.borrow_mut().push(c as u8 as char);
        }
    }
}

// ---------------------------------------------------------------- main
fn main() {
    let glyphs = build_glyphs();
    let small = build_small_glyphs(&glyphs);
    let edge = build_edge();
    let mut buf = vec![0u32; W * H];
    let mut layer = Layer { chars: vec![b' '; FCOLS * FROWS], colors: vec![[0.0; 3]; FCOLS * FROWS] };
    let mut frame = Frame::new();
    let mut ui = Ui::new();

    // Modo captura (sin red): ath_signal --shot <segundos> <glitch 0..1> <archivo.ppm> [registro|qr]
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        // modos de prueba: usar la consola desde la que se lanzó (la app no tiene la suya)
        unsafe { winapi::um::wincon::AttachConsole(u32::MAX) };
    }
    if args.len() >= 5 && args[1] == "--shot" {
        let t: f32 = args[2].parse().unwrap_or(4.0);
        let g: f32 = args[3].parse().unwrap_or(0.0);
        match args.get(5).map(|s| s.as_str()) {
            Some("registro") => {
                ui.set_mode(Mode::Register);
                ui.fields[0] = "usuario_demo".into();
            }
            Some("qr") => {
                ui.set_mode(Mode::Register);
                let secret = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP".to_string();
                let uri = format!("otpauth://totp/ATH:usuario_demo?secret={secret}&issuer=ATH&digits=6&period=30");
                let qr = QrDraw::new(&uri).expect("qr");
                ui.enroll = Some(Enroll { user: "usuario_demo".into(), secret, qr });
                ui.fields[1] = "1234".into();
            }
            _ => {
                ui.fields[0] = "usuario_demo".into();
                ui.fields[1] = "123456".into();
                ui.focus = 1;
                ui.say("USUARIO O CODIGO INCORRECTO", false, t - 1.0);
            }
        }
        let logo_k = if ui.enroll.is_some() { 0.0 } else { 1.0 };
        render_scene(&mut layer, t, g, None, &PALETTES[0], logo_k);
        draw_ui(&mut frame, &ui, t, &Hit::Button, PALETTES[0].name);
        blit(&layer, &frame, &glyphs, &small, &edge, &mut buf);
        // en la captura, las esquinas transparentes se ven sobre un "escritorio" gris azulado
        for (p, a) in buf.iter_mut().zip(&edge.alpha) {
            *p = mix(rgb(58, 66, 82), *p, *a as f32 / 255.0);
        }
        let mut out = format!("P6\n{} {}\n255\n", W, H).into_bytes();
        for p in &buf {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        std::fs::write(&args[4], out).expect("no se pudo guardar la captura");
        return;
    }

    let client = supabase::Client::start();

    // Prueba de conexión: ath_signal --ping (login de un usuario inexistente; no crea nada)
    if args.get(1).map(|s| s.as_str()) == Some("--ping") {
        client.send(supabase::Req::Login("zz_ping_inexistente".into(), "000000".into()));
        match client.rx.recv() {
            Ok(r) => println!("[PING] {:?} -> {:?}", r.kind, r.result),
            Err(e) => println!("[PING] error: {e}"),
        }
        return;
    }

    // Ventana sin marco (sin barra de título ni botones), centrada y redondeada.
    let opts = WindowOptions { none: true, ..WindowOptions::default() };
    let mut window = Window::new("ΔTH - Access", W, H, opts).expect("no se pudo crear la ventana");
    let (sw, sh) = screen_size();
    window.set_position(((sw - W as i32) / 2) as isize, ((sh - H as i32) / 2) as isize);
    let layered = Layered::new(&window);
    window.set_target_fps(60);

    let typed = Rc::new(RefCell::new(Vec::new()));
    window.set_input_callback(Box::new(TypedChars(typed.clone())));

    let start = Instant::now();
    let mut last = Instant::now();
    let mut pal_idx = 0usize;
    let mut kick = 0.0f32;
    let mut logo_k = 1.0f32; // el logo se desvanece en la pantalla del QR
    let mut idle = 0.0f32; // segundos sin teclado ni ratón
    let mut last_mouse: Option<(f32, f32)> = None;
    let mut fps = 60usize;
    let mut was_down = false;
    let mut drag: Option<((i32, i32), (isize, isize))> = None;

    while window.is_open() {
        let now = Instant::now();
        let dt = (now - last).as_secs_f32().max(1e-4);
        last = now;
        let t = (now - start).as_secs_f32();

        // --- respuestas de Supabase
        while let Ok(resp) = client.rx.try_recv() {
            kick = kick.max(ui.handle(resp, t));
        }

        // --- teclado
        let mut input: Vec<char> = typed.borrow_mut().drain(..).collect();
        let ctrl = window.is_key_down(Key::LeftCtrl) || window.is_key_down(Key::RightCtrl);
        if ctrl && window.is_key_pressed(Key::V, KeyRepeat::No) {
            // pegar: se filtra igual que lo tecleado (el código ignora espacios y guiones)
            input.extend(clipboard_text().chars().take(64));
        }
        if !input.is_empty() {
            idle = 0.0;
        }
        for c in input {
            if !ui.busy && ui.push_char(c) {
                // al completar los 6 dígitos se envía solo
                kick = kick.max(ui.submit(&client, t));
            }
        }
        if window.is_key_pressed(Key::Escape, KeyRepeat::No) {
            if ui.mode == Mode::Register {
                ui.set_mode(Mode::Login);
            } else {
                break;
            }
        }
        if window.is_key_pressed(Key::Backspace, KeyRepeat::Yes) && !ui.busy {
            let fid = ui.focused_field();
            ui.fields[fid].pop();
        }
        let shift = window.is_key_down(Key::LeftShift) || window.is_key_down(Key::RightShift);
        let n = ui.layout().len();
        if window.is_key_pressed(Key::Tab, KeyRepeat::No) {
            ui.focus = if shift { (ui.focus + n - 1) % n } else { (ui.focus + 1) % n };
        }
        if window.is_key_pressed(Key::Down, KeyRepeat::No) {
            ui.focus = (ui.focus + 1) % n;
        }
        if window.is_key_pressed(Key::Up, KeyRepeat::No) {
            ui.focus = (ui.focus + n - 1) % n;
        }
        if window.is_key_pressed(Key::Enter, KeyRepeat::No) || window.is_key_pressed(Key::NumPadEnter, KeyRepeat::No) {
            kick = kick.max(ui.submit(&client, t));
        }
        if window.is_key_pressed(Key::F1, KeyRepeat::No) {
            pal_idx = (pal_idx + 1) % PALETTES.len();
        }

        // --- ratón
        let mouse = window.get_mouse_pos(MouseMode::Discard);
        let hover = match mouse {
            Some((mx, my)) => ui.hit(mx as usize / CW, my as usize / CH),
            None => Hit::Outside,
        };
        let down = window.get_mouse_down(MouseButton::Left);
        if mouse != last_mouse || down || window.get_keys().len() > 0 {
            idle = 0.0;
        }
        last_mouse = mouse;
        if down && !was_down {
            match hover {
                Hit::Link => {
                    let other = if ui.mode == Mode::Login { Mode::Register } else { Mode::Login };
                    ui.set_mode(other);
                }
                Hit::Field(i) => ui.focus = i,
                Hit::Button => kick = kick.max(ui.submit(&client, t)),
                Hit::Panel => {}
                Hit::Outside => drag = Some((cursor_pos(), window.get_position())),
            }
        }
        if !down {
            drag = None;
        }
        if let Some(((sx, sy), (wx, wy))) = drag {
            let (cx, cy) = cursor_pos();
            window.set_position(wx + (cx - sx) as isize, wy + (cy - sy) as isize);
        }
        was_down = down;

        // --- glitch
        kick = (kick - dt * 2.2).max(0.0);
        let slot = (t * 4.0).floor() as i32;
        let auto = if hash2(slot, 77) < 0.08 { 0.25 + 0.35 * hash2(slot, 78) } else { 0.0 };
        let intro_glitch = (1.0 - t / 2.5).clamp(0.0, 1.0) * 0.6;
        let glitch = kick.max(auto).max(intro_glitch);

        // --- dibujar
        let lens = if hover == Hit::Outside { mouse } else { None };
        let target = if ui.enroll.is_some() { 0.0 } else { 1.0 };
        logo_k += (target - logo_k) * (dt * 5.0).min(1.0);

        // 60 fps al interactuar o durante transiciones; 30 fps en reposo (gasta la mitad)
        idle += dt;
        let lively = idle < 2.0 || kick > 0.0 || ui.busy || t < 4.0 || (target - logo_k).abs() > 0.01;
        let want = if lively { 60 } else { 30 };
        if want != fps {
            fps = want;
            window.set_target_fps(fps);
        }
        render_scene(&mut layer, t, glitch, lens, &PALETTES[pal_idx], logo_k);
        draw_ui(&mut frame, &ui, t, &hover, PALETTES[pal_idx].name);
        blit(&layer, &frame, &glyphs, &small, &edge, &mut buf);
        match &layered {
            Some(l) => {
                l.present(&buf, &edge.alpha);
                window.update(); // eventos de teclado/ratón y límite de 60 fps
            }
            None => window.update_with_buffer(&buf, W, H).expect("error al actualizar la ventana"),
        }
    }
}
