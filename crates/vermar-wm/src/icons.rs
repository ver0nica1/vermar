//! Los íconos de los comandos, como los de Raycast: un cuadrado azul con la
//! "pantalla" y, en blanco, la parte que ocupará la ventana. Se dibujan como
//! SVG al arrancar (en la caché de Vermar) a partir de la zona de cada
//! comando, así no hay que mantener 46 archivos a mano.

use std::path::{Path, PathBuf};

use crate::Op;
use crate::layout::Region;

/// Sube cuando cambie el dibujo (los viejos se ignoran).
const VERSION: u32 = 1;

/// La "pantalla" dentro del ícono de 64×64.
const SX: f32 = 12.0;
const SY: f32 = 15.0;
const SW: f32 = 40.0;
const SH: f32 = 34.0;

/// Ruta del ícono del comando `id` en `dir`.
pub fn path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("v{VERSION}-{id}.svg"))
}

/// Escribe los íconos que falten.
pub fn ensure(dir: &Path, commands: &[(&str, Op)]) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    for (id, op) in commands {
        let file = path(dir, id);
        if !file.exists() {
            let _ = std::fs::write(file, svg(*op));
        }
    }
}

fn svg(op: Op) -> String {
    let body = match op {
        Op::Region(r) | Op::Half(_, r) => fill(r),
        Op::Maximize => fill(Region(0.0, 0.0, 1.0, 1.0)),
        Op::AlmostMaximize => fill(Region(0.1, 0.1, 0.9, 0.9)),
        Op::MaximizeHeight => fill(Region(0.3, 0.0, 0.7, 1.0)),
        Op::MaximizeWidth => fill(Region(0.0, 0.3, 1.0, 0.7)),
        Op::Center => fill(Region(0.25, 0.22, 0.75, 0.78)),
        Op::Reasonable => fill(Region(0.2, 0.15, 0.8, 0.85)),
        Op::Restore => format!(
            "{}{}",
            outline(Region(0.12, 0.12, 0.88, 0.88)),
            fill(Region(0.3, 0.3, 0.7, 0.7))
        ),
        Op::Minimize => fill(Region(0.2, 0.8, 0.8, 0.95)),
        Op::TopMost => format!(
            "{}{}",
            outline(Region(0.08, 0.3, 0.62, 0.95)),
            fill(Region(0.38, 0.05, 0.92, 0.7))
        ),
        Op::NextScreen => arrow(true),
        Op::PreviousScreen => arrow(false),
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#4aa8ff"/><stop offset="1" stop-color="#1e6ff0"/></linearGradient></defs>
<rect width="64" height="64" rx="14" fill="url(#g)"/>
<rect x="{SX}" y="{SY}" width="{SW}" height="{SH}" rx="4" fill="#ffffff" fill-opacity="0.28"/>
{body}
</svg>"##
    )
}

/// La zona `r` de la pantalla, en blanco.
fn fill(r: Region) -> String {
    let (x, y, w, h) = area(r);
    format!(
        r##"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="2.5" fill="#ffffff"/>"##
    )
}

fn outline(r: Region) -> String {
    let (x, y, w, h) = area(r);
    format!(
        r##"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="2.5" fill="none" stroke="#ffffff" stroke-width="2.4"/>"##
    )
}

fn area(Region(x0, y0, x1, y1): Region) -> (f32, f32, f32, f32) {
    // Un poco de aire entre la zona y el borde de la "pantalla".
    let pad = 2.5;
    let (w, h) = (SW - pad * 2.0, SH - pad * 2.0);
    (
        SX + pad + x0 * w,
        SY + pad + y0 * h,
        (x1 - x0) * w,
        (y1 - y0) * h,
    )
}

/// Una flecha hacia la otra pantalla.
fn arrow(right: bool) -> String {
    let (x1, x2, tip) = if right {
        (22.0, 40.0, "33,24 42,32 33,40")
    } else {
        (42.0, 24.0, "31,24 22,32 31,40")
    };
    format!(
        r##"<path d="M{x1} 32 H{x2}" stroke="#ffffff" stroke-width="4" stroke-linecap="round"/><polyline points="{tip}" fill="none" stroke="#ffffff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>"##
    )
}
