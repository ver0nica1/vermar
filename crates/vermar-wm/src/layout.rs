//! Las cuentas de dónde va cada ventana, sin tocar Windows (así se prueban).
//!
//! Todo se mide en píxeles físicos de la pantalla y sobre el rectángulo
//! *visible* de la ventana (sin los bordes invisibles que Windows 10/11 le
//! pone alrededor para poder agarrarla; de eso se encarga `window.rs`).

/// Un rectángulo en píxeles: izquierda, arriba, derecha, abajo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    /// ¿Casi igual? (unos píxeles de diferencia por redondeo o por la app).
    pub fn near(&self, other: &Rect, tolerance: i32) -> bool {
        (self.left - other.left).abs() <= tolerance
            && (self.top - other.top).abs() <= tolerance
            && (self.right - other.right).abs() <= tolerance
            && (self.bottom - other.bottom).abs() <= tolerance
    }

    /// Achicado `by` píxeles por cada lado.
    pub fn inset(&self, by: i32) -> Rect {
        Rect::new(
            self.left + by,
            self.top + by,
            self.right - by,
            self.bottom - by,
        )
    }
}

/// Una zona de la pantalla en fracciones: (x0, y0, x1, y1), de 0 a 1.
/// La mitad izquierda es (0, 0, 0.5, 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region(pub f32, pub f32, pub f32, pub f32);

/// Separaciones, en píxeles físicos: entre ventanas y contra el borde de la
/// pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gaps {
    pub windows: i32,
    pub screen: i32,
}

/// El rectángulo de la zona `region` dentro del área de trabajo `work` (la
/// pantalla sin la barra de tareas). El borde de la pantalla lleva el margen
/// `gaps.screen`; los lados que dan a otra ventana, la mitad de
/// `gaps.windows` (así dos ventanas vecinas quedan a `gaps.windows`).
pub fn place(work: Rect, region: Region, gaps: Gaps) -> Rect {
    let area = work.inset(gaps.screen);
    let (w, h) = (area.width() as f32, area.height() as f32);
    let x = |f: f32| area.left + (w * f).round() as i32;
    let y = |f: f32| area.top + (h * f).round() as i32;
    let Region(x0, y0, x1, y1) = region;
    let half = gaps.windows / 2;
    // Un lado "interior" es el que no toca el borde de la pantalla.
    let inner = |f: f32| f > 0.001 && f < 0.999;
    Rect::new(
        x(x0) + if inner(x0) { half } else { 0 },
        y(y0) + if inner(y0) { half } else { 0 },
        x(x1) - if inner(x1) { gaps.windows - half } else { 0 },
        y(y1) - if inner(y1) { gaps.windows - half } else { 0 },
    )
}

/// La ventana `current`, del mismo tamaño, centrada en `work` (sin salirse).
pub fn center(work: Rect, current: Rect, gaps: Gaps) -> Rect {
    let area = work.inset(gaps.screen);
    let w = current.width().min(area.width());
    let h = current.height().min(area.height());
    let left = area.left + (area.width() - w) / 2;
    let top = area.top + (area.height() - h) / 2;
    Rect::new(left, top, left + w, top + h)
}

/// Todo el alto (o todo el ancho) sin mover la ventana del otro eje.
pub fn maximize_axis(work: Rect, current: Rect, gaps: Gaps, vertical: bool) -> Rect {
    let area = work.inset(gaps.screen);
    if vertical {
        Rect::new(current.left, area.top, current.right, area.bottom)
    } else {
        Rect::new(area.left, current.top, area.right, current.bottom)
    }
}

/// La misma posición relativa en otra pantalla (para "Mover a la siguiente
/// pantalla"): lo que ocupaba la mitad izquierda de una, ocupa la mitad
/// izquierda de la otra.
pub fn move_between(current: Rect, from: Rect, to: Rect) -> Rect {
    let fx = |v: i32| (v - from.left) as f32 / from.width().max(1) as f32;
    let fy = |v: i32| (v - from.top) as f32 / from.height().max(1) as f32;
    let tx = |f: f32| to.left + (f * to.width() as f32).round() as i32;
    let ty = |f: f32| to.top + (f * to.height() as f32).round() as i32;
    let mut r = Rect::new(
        tx(fx(current.left)),
        ty(fy(current.top)),
        tx(fx(current.right)),
        ty(fy(current.bottom)),
    );
    // Que no quede afuera si venía medio salida de la otra pantalla.
    let (w, h) = (r.width().min(to.width()), r.height().min(to.height()));
    r.left = r.left.clamp(to.left, to.right - w);
    r.top = r.top.clamp(to.top, to.bottom - h);
    r.right = r.left + w;
    r.bottom = r.top + h;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1032,
    };

    #[test]
    fn mitades_y_cuartos() {
        let none = Gaps::default();
        assert_eq!(
            place(WORK, Region(0.0, 0.0, 0.5, 1.0), none),
            Rect::new(0, 0, 960, 1032)
        );
        assert_eq!(
            place(WORK, Region(0.5, 0.5, 1.0, 1.0), none),
            Rect::new(960, 516, 1920, 1032)
        );
        // Tercios: sin huecos ni superposición entre vecinos.
        let a = place(WORK, Region(0.0, 0.0, 1.0 / 3.0, 1.0), none);
        let b = place(WORK, Region(1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0), none);
        assert_eq!(a.right, b.left);
    }

    #[test]
    fn los_espacios_quedan_parejos() {
        let gaps = Gaps {
            windows: 8,
            screen: 10,
        };
        let left = place(WORK, Region(0.0, 0.0, 0.5, 1.0), gaps);
        let right = place(WORK, Region(0.5, 0.0, 1.0, 1.0), gaps);
        // Contra el borde: el margen de la pantalla.
        assert_eq!(left.left, 10);
        assert_eq!(left.top, 10);
        assert_eq!(right.right, 1910);
        // Entre las dos: el espacio entre ventanas.
        assert_eq!(right.left - left.right, 8);
    }

    #[test]
    fn centrar_y_ejes() {
        let none = Gaps::default();
        let c = center(WORK, Rect::new(5, 5, 805, 605), none);
        assert_eq!(c, Rect::new(560, 216, 1360, 816));
        // Más grande que la pantalla: se achica a lo que cabe.
        let big = center(WORK, Rect::new(0, 0, 3000, 2000), none);
        assert_eq!(big, WORK);
        let tall = maximize_axis(WORK, Rect::new(100, 200, 900, 700), none, true);
        assert_eq!(tall, Rect::new(100, 0, 900, 1032));
    }

    #[test]
    fn a_otra_pantalla_con_la_misma_posicion() {
        let second = Rect::new(1920, 0, 1920 + 2560, 1400);
        let left_half = Rect::new(0, 0, 960, 1032);
        let moved = move_between(left_half, WORK, second);
        assert_eq!(moved, Rect::new(1920, 0, 1920 + 1280, 1400));
    }
}
