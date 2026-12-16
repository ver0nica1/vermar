//! Modelo virtualizado de la cuadrícula (estilo Raycast): emojis (`e `),
//! logos de SVGL (`svgl `) y fuentes de Google Fonts (`gf `).
//!
//! La cuadrícula se entrega a un `ListView` por filas (8 emojis o 6 logos por
//! fila, llevando el encabezado de sección en la primera fila de cada bloque),
//! de modo que Slint solo instancia las filas visibles y todo se libera al
//! salir del modo o cerrar la ventana. Los SVG de los logos (y las vistas
//! previas de las fuentes) se piden recién cuando su fila se dibuja.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use slint::{Image, Model, ModelNotify, ModelRc, ModelTracker, VecModel};
use vermar_fonts::{FontCell, FontSection, FontsControl};
use vermar_snippets::{EmojiEntry, EmojiSection};
use vermar_svgl::{LogoCell, LogoSection, SvglControl};

use crate::icons::EmojiCache;
use crate::{EmojiCell, EmojiGridRow};

pub const EMOJI_COLS: usize = 8;
pub const LOGO_COLS: usize = 6;
/// Las fuentes van como en Raycast: 5 fichas grandes con el nombre adentro.
pub const FONT_COLS: usize = 5;
/// Alturas lógicas de encabezado y fila (deben coincidir con launcher.slint).
/// Las fichas se reparten el ancho de la ventana (750 px menos 16 de margen
/// a cada lado): los emojis miden 81 px con 10 de separación, más 8 de aire.
pub const EMOJI_HEADER_H: f32 = 32.0;
pub const EMOJI_ROW_H: f32 = 89.0;
/// Las fichas de logos y fuentes son más grandes (113 px, con 8 de
/// separación) y llevan el nombre debajo (26 px), más 4 de aire.
pub const LOGO_ROW_H: f32 = 143.0;
/// Fichas de fuentes: (718 − 4 × 8) / 5 = 137,2 px, sin nombre debajo, más 8 de aire.
pub const FONT_ROW_H: f32 = 145.2;
/// Lo que va debajo de cada muestra de color: el código y la fecha, o solo
/// el código (`swatch-label` en launcher.slint).
pub const SWATCH_LABEL: f32 = 42.0;
pub const SWATCH_LABEL_SHORT: f32 = 26.0;

/// Las portadas de Spotify, cinco por fila como en Raycast.
pub const COVER_COLS: usize = 5;
/// El radio de las esquinas (igual que la ficha en launcher.slint).
const COVER_RADIUS: f32 = 10.0;
/// Portadas que se guardan en memoria (unos 150 KB cada una).
const MAX_COVERS: usize = 60;

/// El lado de la ficha de una muestra o portada.
fn swatch_side(cols: usize) -> f32 {
    let cols = cols.max(1) as f32;
    (718.0 - (cols - 1.0) * 8.0) / cols
}

/// Alto de una fila de muestras: se reparten el ancho (718 px, con 8 de
/// separación) y son cuadradas; debajo el texto y 4 de aire.
fn swatch_row_h(cols: usize, label: f32) -> f32 {
    swatch_side(cols) + label + 4.0
}

/// Recuadro lógico del nombre dentro de la ficha (debe coincidir con launcher.slint:
/// ancho de la ficha − 24 y la mitad de su alto).
const FONT_IMAGE_W: f32 = 113.2;
const FONT_IMAGE_H: f32 = 68.6;

/// Capitaliza la primera letra del nombre del emoji para mostrarlo limpio (estilo Raycast).
pub fn capitalize_name(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::with_capacity(name.len());
            for c in first.to_uppercase() {
                out.push(c);
            }
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

#[derive(PartialEq)]
struct GridRow {
    header: String,
    count: i32,
    start: usize,
    len: usize,
}

/// Una muestra de color (Organizar colores, como en Raycast): es un
/// resultado del motor, así que Enter y Ctrl+K usan sus acciones.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    /// Índice del resultado en el motor.
    pub index: usize,
    pub key: String,
    pub rgb: u32,
    pub title: String,
    pub subtitle: String,
    /// En las portadas (Spotify): la imagen en lugar del color, y si ya llegó.
    pub cover: Option<Option<PathBuf>>,
}

/// Una ficha: un emoji, un logo, una fuente o un color.
#[derive(Clone)]
enum Item {
    Emoji(EmojiEntry),
    Logo(LogoCell),
    Font(FontCell),
    Swatch(Swatch),
}

/// Tamaño lógico del logo en la cuadrícula (debe coincidir con `grid-image` en launcher.slint).
const LOGO_LOGICAL: f32 = 50.0;

fn logo_px(scale: f32) -> u32 {
    (LOGO_LOGICAL * scale.clamp(0.5, 4.0)).round().max(16.0) as u32
}

pub struct EmojiGridModel {
    items: RefCell<Vec<Item>>,
    rows: RefCell<Vec<GridRow>>,
    /// Para cada emoji (`flat_index`): `(índice_de_fila, columna)`.
    cell_pos: RefCell<Vec<(usize, usize)>>,
    emojis: Rc<EmojiCache>,
    /// Para pedir los SVG de los logos que se dibujan.
    svgl: RefCell<Option<SvglControl>>,
    /// Para pedir las vistas previas de las fuentes que se dibujan.
    fonts: RefCell<Option<FontsControl>>,
    /// Logos ya rasterizados al tamaño físico exacto (se liberan al salir del modo).
    logo_images: RefCell<HashMap<PathBuf, Image>>,
    /// Lado físico en píxeles de los logos SVG para la escala activa.
    logo_px: Cell<u32>,
    /// Escala de la pantalla (para el recuadro de las fuentes).
    scale: Cell<f32>,
    /// Columnas de la cuadrícula actual (8 emojis o 6 logos).
    cols: Cell<usize>,
    notify: ModelNotify,
}

impl EmojiGridModel {
    pub fn new(emojis: Rc<EmojiCache>, scale: f32) -> Self {
        Self {
            items: RefCell::new(Vec::new()),
            rows: RefCell::new(Vec::new()),
            cell_pos: RefCell::new(Vec::new()),
            emojis,
            svgl: RefCell::new(None),
            fonts: RefCell::new(None),
            logo_images: RefCell::new(HashMap::new()),
            logo_px: Cell::new(logo_px(scale)),
            scale: Cell::new(scale),
            cols: Cell::new(EMOJI_COLS),
            notify: ModelNotify::default(),
        }
    }

    pub fn set_svgl(&self, svgl: SvglControl) {
        *self.svgl.borrow_mut() = Some(svgl);
    }

    pub fn set_fonts(&self, fonts: FontsControl) {
        *self.fonts.borrow_mut() = Some(fonts);
    }

    pub fn set_scale(&self, scale: f32) {
        let emoji_changed = self.emojis.set_scale(scale);
        let px = logo_px(scale);
        let logo_changed = px != self.logo_px.get() || scale != self.scale.get();
        if logo_changed {
            self.logo_px.set(px);
            self.scale.set(scale);
            self.logo_images.borrow_mut().clear();
        }
        if emoji_changed || logo_changed {
            self.notify.reset();
        }
    }

    pub fn emoji_ready(&self, emoji: &str) {
        let items = self.items.borrow();
        let pos = self.cell_pos.borrow();
        let mut last_row = usize::MAX;
        for (idx, item) in items.iter().enumerate() {
            if matches!(item, Item::Emoji(e) if e.emoji == emoji)
                && let Some(&(row, _)) = pos.get(idx)
                && row != last_row
            {
                last_row = row;
                self.notify.row_changed(row);
            }
        }
    }

    /// Reemplaza las secciones de emojis y devuelve `(row_tops, total_emojis)`.
    pub fn set_sections(&self, sections: Vec<EmojiSection>) -> (Vec<f32>, usize) {
        let sections = sections
            .into_iter()
            .map(|s| {
                let items = s.items.into_iter().map(Item::Emoji).collect();
                (s.title.to_string(), items)
            })
            .collect();
        self.set_items(sections, EMOJI_COLS, EMOJI_ROW_H)
    }

    /// Reemplaza las secciones de logos y devuelve `(row_tops, total_logos)`.
    pub fn set_logo_sections(&self, sections: Vec<LogoSection>) -> (Vec<f32>, usize) {
        let sections = sections
            .into_iter()
            .map(|s| (s.title, s.cells.into_iter().map(Item::Logo).collect()))
            .collect();
        self.set_items(sections, LOGO_COLS, LOGO_ROW_H)
    }

    /// Reemplaza las secciones de fuentes (fichas como las de los logos) y
    /// devuelve `(row_tops, total_fuentes)`.
    pub fn set_font_sections(&self, sections: Vec<FontSection>) -> (Vec<f32>, usize) {
        let sections = sections
            .into_iter()
            .map(|s| (s.title, s.cells.into_iter().map(Item::Font).collect()))
            .collect();
        self.set_items(sections, FONT_COLS, FONT_ROW_H)
    }

    /// Reemplaza las secciones de colores (`cols` por fila, con `label` de
    /// alto para el texto de abajo) y devuelve `(row_tops, total)`.
    pub fn set_swatch_sections(
        &self,
        sections: Vec<(String, Vec<Swatch>)>,
        cols: usize,
        label: f32,
    ) -> (Vec<f32>, usize) {
        let sections = sections
            .into_iter()
            .map(|(title, items)| (title, items.into_iter().map(Item::Swatch).collect()))
            .collect();
        self.set_items(sections, cols, swatch_row_h(cols, label))
    }

    /// Vuelve a dibujar las filas (llegaron logos nuevos), sin cambiar nada más.
    pub fn refresh_images(&self) {
        self.notify.reset();
    }

    fn set_items(
        &self,
        sections: Vec<(String, Vec<Item>)>,
        cols: usize,
        row_h: f32,
    ) -> (Vec<f32>, usize) {
        let mut items = Vec::new();
        let mut rows = Vec::new();
        let mut cell_pos = Vec::new();
        let mut tops = Vec::new();
        let mut y = 0.0f32;

        for (title, section) in sections {
            if section.is_empty() {
                continue;
            }
            let total_in_section = section.len() as i32;
            for (chunk_idx, chunk) in section.chunks(cols).enumerate() {
                let row_idx = rows.len();
                let start = items.len();
                // Sin título (p. ej. Extraer colores), sin encabezado.
                let (header, count, head_h) = if chunk_idx == 0 && !title.is_empty() {
                    (title.clone(), total_in_section, EMOJI_HEADER_H)
                } else {
                    (String::new(), 0, 0.0)
                };
                tops.push(y);
                for (col, entry) in chunk.iter().enumerate() {
                    items.push(entry.clone());
                    cell_pos.push((row_idx, col));
                }
                rows.push(GridRow {
                    header,
                    count,
                    start,
                    len: chunk.len(),
                });
                y += head_h + row_h;
            }
        }
        let total = items.len();
        // Las mismas filas (p. ej. llegaron portadas): solo se redibujan las
        // que cambiaron, sin mover la lista.
        if self.cols.replace(cols) == cols && *self.rows.borrow() == rows {
            let old = self.items.replace(items);
            let changed: Vec<usize> = {
                let items = self.items.borrow();
                let same = |i: usize| match (&old[i], &items[i]) {
                    (Item::Swatch(a), Item::Swatch(b)) => a == b,
                    _ => false,
                };
                let rows = rows.iter().enumerate();
                rows.filter(|(_, r)| !(r.start..r.start + r.len).all(same))
                    .map(|(row, _)| row)
                    .collect()
            };
            for row in changed {
                self.notify.row_changed(row);
            }
            return (tops, total);
        }

        *self.items.borrow_mut() = items;
        *self.rows.borrow_mut() = rows;
        *self.cell_pos.borrow_mut() = cell_pos;
        self.notify.reset();
        (tops, total)
    }

    /// Vacía la cuadrícula para no retener memoria fuera del modo Emoji.
    pub fn clear(&self) {
        self.emojis.clear_memory();
        self.logo_images.borrow_mut().clear();
        if self.items.borrow().is_empty() && self.rows.borrow().is_empty() {
            return;
        }
        self.items.borrow_mut().clear();
        self.items.borrow_mut().shrink_to_fit();
        self.rows.borrow_mut().clear();
        self.rows.borrow_mut().shrink_to_fit();
        self.cell_pos.borrow_mut().clear();
        self.cell_pos.borrow_mut().shrink_to_fit();
        self.notify.reset();
    }

    pub fn entry(&self, index: usize) -> Option<EmojiEntry> {
        match self.items.borrow().get(index)? {
            Item::Emoji(e) => Some(*e),
            Item::Logo(_) | Item::Font(_) | Item::Swatch(_) => None,
        }
    }

    pub fn logo(&self, index: usize) -> Option<LogoCell> {
        match self.items.borrow().get(index)? {
            Item::Logo(l) => Some(l.clone()),
            Item::Emoji(_) | Item::Font(_) | Item::Swatch(_) => None,
        }
    }

    pub fn font(&self, index: usize) -> Option<FontCell> {
        match self.items.borrow().get(index)? {
            Item::Font(f) => Some(f.clone()),
            Item::Emoji(_) | Item::Logo(_) | Item::Swatch(_) => None,
        }
    }

    pub fn swatch(&self, index: usize) -> Option<Swatch> {
        match self.items.borrow().get(index)? {
            Item::Swatch(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// Dónde quedó la muestra de clave `key` (para no perderla al refrescar).
    pub fn swatch_with_key(&self, key: &str) -> Option<usize> {
        self.items
            .borrow()
            .iter()
            .position(|item| matches!(item, Item::Swatch(s) if s.key == key))
    }

    /// Nombre de la ficha `index` (para la barra de abajo).
    pub fn name_of(&self, index: usize) -> Option<String> {
        Some(match self.items.borrow().get(index)? {
            Item::Emoji(e) => capitalize_name(e.name),
            Item::Logo(l) => l.title.clone(),
            Item::Swatch(s) => s.title.clone(),
            Item::Font(f) => match &*self.fonts.borrow() {
                Some(fonts) => fonts
                    .describe(&f.family)
                    .unwrap_or_else(|| f.family.clone()),
                None => f.family.clone(),
            },
        })
    }

    /// La imagen de un logo, si ya está en la caché; si no, la pide.
    fn logo_image(&self, cell: &LogoCell) -> Option<Image> {
        let side = self.logo_px.get();
        self.cached_svg(cell.path.as_ref()?, (side, side), || {
            if let Some(svgl) = &*self.svgl.borrow() {
                svgl.request(cell);
            }
        })
    }

    /// La vista previa de una fuente, si ya está en la caché; si no, la pide.
    fn font_image(&self, cell: &FontCell) -> Option<Image> {
        let scale = self.scale.get().clamp(0.5, 4.0);
        let size = (
            (FONT_IMAGE_W * scale).round() as u32,
            (FONT_IMAGE_H * scale).round() as u32,
        );
        self.cached_svg(cell.path.as_ref()?, size, || {
            if let Some(fonts) = &*self.fonts.borrow() {
                fonts.request(cell);
            }
        })
    }

    /// Una portada del tamaño exacto de la ficha, con sus esquinas.
    fn cover_image(&self, path: &PathBuf) -> Option<Image> {
        if let Some(img) = self.logo_images.borrow().get(path) {
            return Some(img.clone());
        }
        let scale = self.scale.get().clamp(0.5, 4.0);
        let side = (swatch_side(self.cols.get()) * scale).round() as u32;
        let img = Image::load_from_path(path).ok()?;
        let img = crate::imgscale::thumb(&img, side, COVER_RADIUS * scale);
        let mut images = self.logo_images.borrow_mut();
        if images.len() >= MAX_COVERS {
            images.clear();
        }
        images.insert(path.clone(), img.clone());
        Some(img)
    }

    /// Un SVG de la caché rasterizado a `(ancho, alto)` físicos; si todavía
    /// no está en disco, llama a `request` para pedirlo.
    fn cached_svg(
        &self,
        path: &PathBuf,
        size: (u32, u32),
        request: impl FnOnce(),
    ) -> Option<Image> {
        if let Some(img) = self.logo_images.borrow().get(path) {
            return Some(img.clone());
        }
        if !path.exists() {
            request();
            return None;
        }
        let img = crate::imgscale::render_svg_rect(path, size.0, size.1)
            .or_else(|| Image::load_from_path(path).ok())?;
        self.logo_images
            .borrow_mut()
            .insert(path.clone(), img.clone());
        Some(img)
    }

    pub fn row_of(&self, index: usize) -> Option<usize> {
        self.cell_pos.borrow().get(index).map(|&(r, _)| r)
    }

    /// Mueve la selección en 2D (`dx` horizontal, `dy` en filas).
    pub fn move_selection(&self, current: usize, dx: i32, dy: i32) -> usize {
        let total = self.items.borrow().len();
        if total == 0 {
            return 0;
        }
        let current = current.min(total - 1);
        if dx != 0 {
            return (current as isize + dx as isize).clamp(0, total as isize - 1) as usize;
        }
        if dy == 0 {
            return current;
        }

        let pos = self.cell_pos.borrow();
        let rows = self.rows.borrow();
        let Some(&(cur_row, col)) = pos.get(current) else {
            return 0;
        };
        let target_row =
            (cur_row as isize + dy as isize).clamp(0, rows.len() as isize - 1) as usize;
        let row = &rows[target_row];
        row.start + col.min(row.len.saturating_sub(1))
    }
}

impl Model for EmojiGridModel {
    type Data = EmojiGridRow;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<EmojiGridRow> {
        let rows = self.rows.borrow();
        let items = self.items.borrow();
        let r = rows.get(row)?;
        let cells: Vec<EmojiCell> = items[r.start..r.start + r.len]
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let index = (r.start + i) as i32;
                match item {
                    Item::Emoji(e) => {
                        let (image, has_image) = match self.emojis.get(e.emoji) {
                            Some(img) => (img, true),
                            None => (Image::default(), false),
                        };
                        EmojiCell {
                            emoji: e.emoji.into(),
                            name: capitalize_name(e.name).into(),
                            image,
                            has_image,
                            index,
                            ..Default::default()
                        }
                    }
                    Item::Font(f) => {
                        let image = self.font_image(f);
                        // Mientras baja (o si no se puede dibujar), el nombre en letra normal.
                        EmojiCell {
                            emoji: f.family.as_str().into(),
                            name: f.family.as_str().into(),
                            has_image: image.is_some(),
                            image: image.unwrap_or_default(),
                            index,
                            ..Default::default()
                        }
                    }
                    Item::Swatch(s) if s.cover.is_some() => {
                        let image = s.cover.iter().flatten().find_map(|p| self.cover_image(p));
                        EmojiCell {
                            name: s.title.as_str().into(),
                            subtitle: s.subtitle.as_str().into(),
                            swatch: true,
                            cover: true,
                            has_image: image.is_some(),
                            image: image.unwrap_or_default(),
                            index,
                            ..Default::default()
                        }
                    }
                    Item::Swatch(s) => EmojiCell {
                        name: s.title.as_str().into(),
                        subtitle: s.subtitle.as_str().into(),
                        swatch: true,
                        color: slint::Color::from_rgb_u8(
                            (s.rgb >> 16) as u8,
                            (s.rgb >> 8) as u8,
                            s.rgb as u8,
                        ),
                        index,
                        ..Default::default()
                    },
                    Item::Logo(l) => {
                        let image = self.logo_image(l);
                        // Mientras baja, la inicial de la marca.
                        let initial: String = l.title.chars().take(1).collect();
                        EmojiCell {
                            emoji: initial.into(),
                            name: l.title.as_str().into(),
                            has_image: image.is_some(),
                            image: image.unwrap_or_default(),
                            index,
                            ..Default::default()
                        }
                    }
                }
            })
            .collect();
        Some(EmojiGridRow {
            header: r.header.as_str().into(),
            count: r.count,
            cells: ModelRc::new(VecModel::from(cells)),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_sections() -> Vec<EmojiSection> {
        let make = |ch| EmojiEntry {
            emoji: ch,
            name: "test",
            english: "test",
            shortcode: None,
        };
        vec![
            EmojiSection {
                title: "Recientes",
                items: vec![make("😀"), make("😢")],
            },
            EmojiSection {
                title: "Caras",
                items: vec![
                    make("😃"),
                    make("😄"),
                    make("😁"),
                    make("😆"),
                    make("😅"),
                    make("🤣"),
                    make("😂"),
                    make("🙂"),
                    make("🙃"),
                    make("🫠"),
                ],
            },
        ]
    }

    #[test]
    fn navegacion_2d_salta_encabezados_y_ajusta_columna() {
        let cache = Rc::new(EmojiCache::new(None, 1.0, |_| {}));
        let model = EmojiGridModel::new(cache, 1.0);
        let (tops, total) = model.set_sections(sample_sections());
        assert_eq!(total, 12);
        // Fila 0: 2 emojis (+header); Fila 1: 8 emojis (+header); Fila 2: 2 emojis.
        assert_eq!(model.row_count(), 3);
        assert_eq!(tops, vec![0.0, 121.0, 242.0]);

        // Derecha e izquierda cruzan secciones.
        assert_eq!(model.move_selection(1, 1, 0), 2);
        assert_eq!(model.move_selection(2, -1, 0), 1);

        // Bajar desde (fila 0, col 1) va a (fila 1, col 1).
        assert_eq!(model.move_selection(1, 0, 1), 3);
        // Bajar desde col 6 en fila 1 hacia fila 2 (que solo tiene 2) ajusta a col 1 (índice 11).
        assert_eq!(model.move_selection(8, 0, 1), 11);
        // Subir desde col 1 en fila 2 vuelve a col 1 en fila 1 (índice 3).
        assert_eq!(model.move_selection(11, 0, -1), 3);

        model.clear();
        assert_eq!(model.row_count(), 0);
    }
}
