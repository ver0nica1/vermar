//! Los formularios de las extensiones: sus campos en la ventana, las listas
//! que abren, el calendario y el selector de archivos. Lo que se escribe
//! vuelve a la extensión campo por campo.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use vermar_core::{i18n, t};
use vermar_extensions::form::{Field, FieldKind, Form};
use vermar_extensions::tree;

use crate::{APP, App, CalendarDay, FormChip, FormField, ext_images, extensions_ui, win};

/// Cuánto manda lo que se acaba de escribir sobre lo que contesta la
/// extensión: si su respuesta llega tarde, no borra las últimas letras.
const TYPING: Duration = Duration::from_millis(500);
/// Lo que cabe en un renglón de etiquetas.
const CHIPS_WIDTH: f32 = 335.0;

struct Calendar {
    node: u64,
    year: i64,
    month: i64,
    chosen: Option<(i64, i64, i64)>,
    time: String,
}

#[derive(Default)]
struct State {
    fields: Vec<Field>,
    rows: Rc<VecModel<FormField>>,
    typed: HashMap<u64, (String, Instant)>,
    /// El campo con el cursor (o el último que lo tuvo).
    focused: Option<u64>,
    /// El que tiene su lista abierta, y lo escrito en el buscador de ella.
    picking: Option<u64>,
    filter: String,
    calendar: Option<Calendar>,
    /// Está abierto el selector de archivos de Windows.
    dialog: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Con el selector de archivos abierto, la ventana no se oculta.
pub fn dialog_open() -> bool {
    STATE.with_borrow(|s| s.dialog)
}

fn field_at(index: i32) -> Option<Field> {
    STATE.with_borrow(|s| s.fields.get(usize::try_from(index).ok()?).cloned())
}

fn field_of(node: u64) -> Option<(usize, Field)> {
    STATE.with_borrow(|s| {
        let index = s.fields.iter().position(|f| f.node == node)?;
        Some((index, s.fields[index].clone()))
    })
}

fn can_focus(field: &Field) -> bool {
    !matches!(field.kind, FieldKind::Description | FieldKind::Separator)
}

/// Pone el cursor en el campo `index`.
fn focus(app: &App, index: usize) {
    app.ui.set_ext_focus(index as i32);
    app.ui.set_ext_focus_tick(app.ui.get_ext_focus_tick() + 1);
}

pub fn focus_node(app: &App, node: u64) {
    if let Some((index, _)) = field_of(node) {
        focus(app, index);
    }
}

fn refocus(app: &App) {
    let (focused, first) = STATE.with_borrow(|s| {
        let at = s.focused.and_then(|node| s.fields.iter().position(|f| f.node == node));
        (at, s.fields.iter().position(can_focus))
    });
    if let Some(index) = focused.or(first) {
        focus(app, index);
    }
}

/// Ya no se ve el formulario.
pub fn clear(app: &App) {
    if STATE.with_borrow(|s| s.fields.is_empty()) {
        return;
    }
    let dialog = dialog_open();
    if STATE.with_borrow(|s| s.picking.is_some()) {
        reset_picker(app);
    }
    STATE.set(State { dialog, ..Default::default() });
    app.ui.set_calendar_open(false);
    app.ui.set_ext_open(-1);
    app.ui.set_ext_fields(ModelRc::default());
    app.ui.set_ext_link(SharedString::new());
}

/// Lo que mandó la extensión.
pub fn sync(app: &App, form: Form) {
    let scale = app.ui.window().scale_factor();
    let (text, url) = form.link.unwrap_or_default();
    app.ui.set_ext_link(text.into());
    app.ui.set_ext_link_url(url.into());
    let fields = form.fields;
    let rows: Vec<FormField> = STATE.with_borrow_mut(|s| {
        s.typed.retain(|_, (_, at)| at.elapsed() < TYPING);
        fields.iter().map(|f| row(f, s.typed.get(&f.node).map(|(text, _)| text.as_str()), scale)).collect()
    });
    let mut old: Vec<u64> = STATE.with_borrow(|s| s.fields.iter().map(|f| f.node).collect());
    let fresh = !fields.iter().any(|f| old.contains(&f.node));
    if fresh {
        clear(app);
        let wanted = fields.iter().position(|f| f.focus && can_focus(f)).or_else(|| fields.iter().position(can_focus));
        let model = Rc::new(VecModel::from(rows));
        STATE.with_borrow_mut(|s| {
            s.focused = wanted.map(|i| fields[i].node);
            s.fields = fields;
            s.rows = model.clone();
        });
        app.ui.set_ext_focus(wanted.map_or(-1, |i| i as i32));
        app.ui.set_ext_fields(ModelRc::from(model));
        // Los campos todavía se están creando: el cursor va enseguida.
        slint::Timer::single_shot(Duration::from_millis(30), || {
            if let Some(app) = APP.with(|a| a.borrow().clone())
                && app.ext_view.get()
                && !app.ui.get_actions_open()
            {
                refocus(&app);
            }
        });
        return;
    }
    // Se cambia solo lo distinto: volver a crear un campo le quita el cursor.
    let model = STATE.with_borrow(|s| s.rows.clone());
    let nodes: Vec<u64> = fields.iter().map(|f| f.node).collect();
    STATE.with_borrow_mut(|s| s.fields = fields);
    app.ui.set_ext_focus(-1);
    for (i, row) in rows.into_iter().enumerate() {
        while old.get(i).is_some_and(|n| !nodes.contains(n)) {
            old.remove(i);
            model.remove(i);
        }
        if old.get(i) == Some(&nodes[i]) {
            if model.row_data(i).as_ref() != Some(&row) {
                model.set_row_data(i, row);
            }
        } else {
            old.insert(i, nodes[i]);
            model.insert(i, row);
        }
    }
    while model.row_count() > nodes.len() {
        model.remove(model.row_count() - 1);
    }
    if STATE.with_borrow(|s| s.picking.is_some()) {
        let filter = STATE.with_borrow(|s| s.filter.clone());
        show_choices(app, &filter);
    }
}

/// Un campo, como lo dibuja la ventana.
fn row(field: &Field, typed: Option<&str>, scale: f32) -> FormField {
    let mut out = FormField {
        title: field.title.as_str().into(),
        info: field.info.as_str().into(),
        placeholder: field.placeholder.as_str().into(),
        error: field.error.as_str().into(),
        ..Default::default()
    };
    let chip = |choice: &tree::Choice| {
        let icon = ext_images::icon(&choice.icon, choice.round, 16.0, scale);
        FormChip {
            text: choice.title.as_str().into(),
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            emoji: ext_images::emoji(&choice.icon).into(),
        }
    };
    let mut chips: Vec<FormChip> = Vec::new();
    let mut help = "";
    out.kind = match &field.kind {
        FieldKind::Text | FieldKind::Password | FieldKind::Area => {
            out.text = typed.map_or_else(|| field.text(), str::to_string).into();
            match field.kind {
                FieldKind::Text => "text",
                FieldKind::Password => "password",
                _ => "area",
            }
        }
        FieldKind::Checkbox { label } => {
            out.text = label.as_str().into();
            out.checked = field.checked();
            "check"
        }
        FieldKind::Date { time } => {
            help = t("Elegir fecha", "Select date");
            if let Some(when) = local(&field.text()) {
                chips.push(FormChip { text: long_date(when, *time).into(), ..Default::default() });
            }
            "date"
        }
        FieldKind::Dropdown => {
            help = t("Elegir", "Select");
            chips.extend(field.choices.iter().find(|c| c.value == field.value).map(chip));
            "pick"
        }
        FieldKind::Tags => {
            help = t("Elegir", "Select");
            let chosen = field.list();
            chips.extend(field.choices.iter().filter(|c| chosen.contains(&c.value)).map(chip));
            "tags"
        }
        FieldKind::Files { files, .. } => {
            help = if *files { t("Elegir archivos", "Select files") } else { t("Elegir carpeta", "Select folder") };
            chips.extend(field.list().iter().filter_map(tree::text_of).map(|path| {
                let name = path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(&path);
                FormChip { text: name.into(), ..Default::default() }
            }));
            "files"
        }
        FieldKind::Description => {
            out.text = field.text().into();
            "note"
        }
        FieldKind::Separator => "line",
    }
    .into();
    if out.placeholder.is_empty() {
        out.placeholder = help.into();
    }
    // Se reparten en renglones según lo que ocupa cada una, más o menos.
    let mut lines: Vec<Vec<FormChip>> = Vec::new();
    let mut used = CHIPS_WIDTH;
    for chip in chips {
        let width = chip.text.chars().count() as f32 * 7.0 + if chip.has_icon || !chip.emoji.is_empty() { 42.0 } else { 19.0 };
        if used + width > CHIPS_WIDTH {
            lines.push(Vec::new());
            used = 0.0;
        }
        used += width;
        if let Some(line) = lines.last_mut() {
            line.push(chip);
        }
    }
    let lines: Vec<_> = lines.into_iter().map(|l| ModelRc::new(VecModel::from(l))).collect();
    if !lines.is_empty() {
        out.chips = ModelRc::new(VecModel::from(lines));
    }
    out
}

/// El campo `index` tiene otro valor: se guarda, se dibuja y se avisa.
fn change(app: &App, index: usize, value: Value) {
    let scale = app.ui.window().scale_factor();
    let changed = STATE.with_borrow_mut(|s| {
        let field = s.fields.get_mut(index)?;
        field.value = value.clone();
        Some((field.node, row(field, None, scale), s.rows.clone()))
    });
    if let Some((node, row, rows)) = changed {
        if index < rows.row_count() {
            rows.set_row_data(index, row);
        }
        app.extensions.set_field(node, value);
    }
}

// --- La lista de un selector o de las etiquetas ---

/// Las opciones del campo abierto, filtradas. `false` si no hay ninguno.
pub fn show_choices(app: &App, filter: &str) -> bool {
    let Some((_, field)) = STATE.with_borrow(|s| s.picking).and_then(field_of) else {
        return false;
    };
    STATE.with_borrow_mut(|s| s.filter = filter.to_string());
    let chosen = if field.kind == FieldKind::Tags { field.list() } else { Vec::new() };
    extensions_ui::show_choice_rows(app, &field.choices, filter, &chosen);
    true
}

/// Se eligió la opción `index`. `false` si no había un campo abierto.
pub fn picked(app: &App, index: usize) -> bool {
    let Some((at, field)) = STATE.with_borrow(|s| s.picking).and_then(field_of) else {
        return false;
    };
    let Some(choice) = field.choices.get(index) else {
        return true;
    };
    if field.kind != FieldKind::Tags {
        change(app, at, choice.value.clone());
        return true;
    }
    let mut chosen = field.list();
    match chosen.iter().position(|v| *v == choice.value) {
        Some(i) => {
            chosen.remove(i);
        }
        None => chosen.push(choice.value.clone()),
    }
    change(app, at, Value::Array(chosen));
    let filter = STATE.with_borrow(|s| s.filter.clone());
    show_choices(app, &filter);
    true
}

/// La lista desplegable vuelve a ser la de arriba a la derecha.
fn reset_picker(app: &App) {
    STATE.with_borrow_mut(|s| {
        s.picking = None;
        s.filter.clear();
    });
    app.ui.set_picker_anchored(false);
    app.ui.set_category_many(false);
    app.ui.set_category_width(extensions_ui::DROPDOWN_WIDTH);
    app.ui.set_ext_open(-1);
}

/// Se cerró la lista (de cualquier forma).
pub fn picker_closed(app: &App) {
    if STATE.with_borrow(|s| s.picking.is_none()) {
        return;
    }
    reset_picker(app);
    extensions_ui::show_filters(app, "");
    refocus(app);
}

/// Se abre lo que tiene el campo `index`: su lista, el calendario o el
/// selector de archivos.
fn open(app: &App, index: i32, x: f32, y: f32, width: f32) {
    let Some(field) = field_at(index) else {
        return;
    };
    // Al cerrarse, el cursor vuelve a este.
    STATE.with_borrow_mut(|s| s.focused = Some(field.node));
    match field.kind {
        FieldKind::Dropdown | FieldKind::Tags => {
            STATE.with_borrow_mut(|s| s.picking = Some(field.node));
            let chosen = field.choices.iter().position(|c| c.value == field.value).unwrap_or(0);
            app.ui.set_picker_x(x);
            app.ui.set_picker_y(y);
            app.ui.set_picker_anchored(true);
            app.ui.set_category_width(width);
            app.ui.set_category_many(field.kind == FieldKind::Tags);
            app.ui.set_emoji_category(chosen as i32);
            app.ui.set_ext_open(index);
            app.ui.invoke_open_picker();
        }
        FieldKind::Date { time } => {
            let now = win::local_time(None);
            let value = local(&field.text());
            let (year, month, ..) = value.unwrap_or(now);
            let clock = value.map(|(.., h, m)| format!("{h:02}:{m:02}")).unwrap_or_else(|| "00:00".into());
            STATE.with_borrow_mut(|s| {
                s.calendar = Some(Calendar {
                    node: field.node,
                    year,
                    month,
                    chosen: value.map(|(y, m, d, ..)| (y, m, d)),
                    time: clock.clone(),
                });
            });
            app.ui.set_calendar_x(x);
            app.ui.set_calendar_y(y);
            app.ui.set_calendar_with_time(time);
            app.ui.set_calendar_time(clock.into());
            show_calendar(app);
            app.ui.set_ext_open(index);
            app.ui.set_calendar_open(true);
        }
        FieldKind::Files { many, files, folders } => {
            // Después de soltar el clic: el diálogo bloquea hasta cerrarse.
            slint::Timer::single_shot(Duration::ZERO, move || {
                let Some(app) = APP.with(|a| a.borrow().clone()) else {
                    return;
                };
                STATE.with_borrow_mut(|s| s.dialog = true);
                let owner = *app.hwnd.borrow();
                let paths = win::pick_paths(owner, many, folders && !files);
                if let Some(h) = owner {
                    win::focus(h);
                }
                // Los avisos de cambio de foco de ese cierre todavía vienen en camino.
                slint::Timer::single_shot(Duration::from_millis(400), || {
                    STATE.with_borrow_mut(|s| s.dialog = false);
                });
                if !paths.is_empty()
                    && let Some((at, field)) = field_of(field.node)
                {
                    let mut list = if many { field.list() } else { Vec::new() };
                    for path in paths.into_iter().map(Value::from) {
                        if !list.contains(&path) {
                            list.push(path);
                        }
                    }
                    change(&app, at, Value::Array(list));
                }
                refocus(&app);
            });
        }
        _ => {}
    }
}

/// Borrar en un campo que no es de texto.
fn erase(app: &App, index: usize) {
    let Some(field) = field_at(index as i32) else {
        return;
    };
    match field.kind {
        FieldKind::Date { .. } => change(app, index, Value::Null),
        FieldKind::Tags | FieldKind::Files { .. } => {
            let mut list = field.list();
            if list.pop().is_some() {
                change(app, index, Value::Array(list));
            }
        }
        _ => {}
    }
}

// --- Fechas ---

/// Una fecha del puente en la hora de aquí: `(año, mes, día, hora, minuto)`.
fn local(text: &str) -> Option<(i64, i64, i64, i64, i64)> {
    Some(win::local_time(Some(tree::date(text)?)))
}

const MONTHS_ES: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre",
    "diciembre",
];
const MONTHS_EN: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

fn month_name(month: i64) -> &'static str {
    let names = if i18n::is_en() { MONTHS_EN } else { MONTHS_ES };
    names[(month - 1).clamp(0, 11) as usize]
}

/// «17 dic 2026, 11:43», para la Tienda.
pub fn short_date(unix: i64) -> String {
    let (y, m, d, hour, minute) = win::local_time(Some(unix));
    let month = &month_name(m)[..3];
    let day = if i18n::is_en() { format!("{month} {d}, {y}") } else { format!("{d} {month} {y}") };
    format!("{day}, {hour:02}:{minute:02}")
}

fn long_date((y, m, d, hour, minute): (i64, i64, i64, i64, i64), time: bool) -> String {
    let day = if i18n::is_en() { format!("{} {d}, {y}", month_name(m)) } else { format!("{d} de {} de {y}", month_name(m)) };
    // A medianoche es el día entero.
    if time && (hour, minute) != (0, 0) { format!("{day}, {hour:02}:{minute:02}") } else { day }
}

/// Días desde 1970 de una fecha, y al revés.
fn days_of(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn date_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let years = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * years + years / 4 - years / 100);
    let mp = (5 * of_year + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (years + era * 400 + i64::from(m <= 2), m, of_year - (153 * mp + 2) / 5 + 1)
}

/// El primer día que se ve en el calendario de un mes (el lunes, o el
/// domingo en inglés, de la semana del día 1).
fn first_day(year: i64, month: i64, sunday: bool) -> i64 {
    let first = days_of(year, month, 1);
    // El 1 de enero de 1970 fue jueves.
    let weekday = if sunday { (first + 4).rem_euclid(7) } else { (first + 3).rem_euclid(7) };
    first - weekday
}

fn show_calendar(app: &App) {
    let Some((year, month, chosen)) =
        STATE.with_borrow(|s| s.calendar.as_ref().map(|c| (c.year, c.month, c.chosen)))
    else {
        return;
    };
    let en = i18n::is_en();
    let (ty, tm, td, ..) = win::local_time(None);
    let start = first_day(year, month, en);
    let days: Vec<CalendarDay> = (0..42)
        .map(|i| {
            let (y, m, d) = date_of(start + i);
            CalendarDay {
                day: d as i32,
                inside: m == month,
                chosen: chosen == Some((y, m, d)),
                today: (y, m, d) == (ty, tm, td),
            }
        })
        .collect();
    let week = if en { ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] } else { ["lu", "ma", "mi", "ju", "vi", "sá", "do"] };
    let week: Vec<SharedString> = week.iter().map(|d| (*d).into()).collect();
    let name = month_name(month);
    let title = name[..1].to_uppercase() + &name[1..];
    app.ui.set_calendar_title(format!("{title} {year}").into());
    app.ui.set_calendar_days(ModelRc::new(VecModel::from(days)));
    app.ui.set_calendar_week(ModelRc::new(VecModel::from(week)));
}

/// `9:5`, `09:05`, `9` → horas y minutos.
fn clock(text: &str) -> Option<(i64, i64)> {
    let (h, m) = text.trim().split_once(':').unwrap_or((text.trim(), "0"));
    let (h, m) = (h.trim().parse::<i64>().ok()?, m.trim().parse::<i64>().unwrap_or(0));
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some((h, m))
}

/// Manda a la extensión el día y la hora elegidos (en la hora de aquí).
fn send_date(app: &App) {
    let found = STATE.with_borrow(|s| {
        let c = s.calendar.as_ref()?;
        Some((c.node, c.chosen, clock(&c.time).unwrap_or_default()))
    });
    let Some((node, chosen, (hour, minute))) = found else {
        return;
    };
    let Some((index, _)) = field_of(node) else {
        return;
    };
    let value = chosen.map_or(Value::Null, |(y, m, d)| format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:00").into());
    // Se dibuja cuando la extensión lo devuelve: ella sabe la zona horaria.
    app.extensions.set_field(node, value);
    app.ui.set_ext_open(index as i32);
}

pub fn connect(app: &Rc<App>) {
    let a = app.clone();
    app.ui.on_ext_field_edited(move |index, text| {
        let node = STATE.with_borrow_mut(|s| {
            let node = s.fields.get(usize::try_from(index).ok()?)?.node;
            s.typed.insert(node, (text.to_string(), Instant::now()));
            Some((node, s.rows.clone()))
        });
        let Some((node, rows)) = node else {
            return;
        };
        if let Some(mut row) = rows.row_data(index as usize) {
            row.text = text.clone();
            rows.set_row_data(index as usize, row);
        }
        a.extensions.set_field(node, text.as_str().into());
        // Si la extensión lo cambia (mayúsculas, un límite), se ve al parar.
        slint::Timer::single_shot(TYPING + Duration::from_millis(60), || {
            if let Some(app) = APP.with(|a| a.borrow().clone())
                && app.ext_view.get()
                && let Some(form) = app.extensions.form()
            {
                sync(&app, form);
            }
        });
    });
    let a = app.clone();
    app.ui.on_ext_field_toggled(move |index| {
        if let Some(field) = field_at(index) {
            change(&a, index as usize, (!field.checked()).into());
        }
    });
    let a = app.clone();
    app.ui.on_ext_field_pick(move |index, x, y, width| open(&a, index, x, y, width));
    let a = app.clone();
    app.ui.on_ext_field_clear(move |index| erase(&a, index.max(0) as usize));
    let a = app.clone();
    app.ui.on_ext_field_focus(move |index, inside| {
        let Some(field) = field_at(index) else {
            return;
        };
        if inside {
            STATE.with_borrow_mut(|s| s.focused = Some(field.node));
        }
        a.extensions.focus_field(field.node, inside);
    });
    let a = app.clone();
    app.ui.on_ext_refocus(move || refocus(&a));

    let a = app.clone();
    app.ui.on_calendar_move(move |by| {
        STATE.with_borrow_mut(|s| {
            if let Some(c) = &mut s.calendar {
                let months = c.year * 12 + c.month - 1 + by as i64;
                (c.year, c.month) = (months.div_euclid(12), months.rem_euclid(12) + 1);
            }
        });
        show_calendar(&a);
    });
    let a = app.clone();
    app.ui.on_calendar_pick(move |cell| {
        STATE.with_borrow_mut(|s| {
            if let Some(c) = &mut s.calendar {
                let day = date_of(first_day(c.year, c.month, i18n::is_en()) + cell as i64);
                c.chosen = Some(day);
                (c.year, c.month) = (day.0, day.1);
            }
        });
        show_calendar(&a);
        send_date(&a);
        // Sin hora que poner, con el día basta.
        if !a.ui.get_calendar_with_time() {
            a.ui.set_calendar_open(false);
            calendar_closed(&a);
        }
    });
    let a = app.clone();
    app.ui.on_calendar_clear(move || {
        STATE.with_borrow_mut(|s| {
            if let Some(c) = &mut s.calendar {
                c.chosen = None;
            }
        });
        show_calendar(&a);
        send_date(&a);
    });
    let a = app.clone();
    app.ui.on_calendar_time_edited(move |text| {
        let ready = STATE.with_borrow_mut(|s| {
            s.calendar.as_mut().is_some_and(|c| {
                c.time = text.to_string();
                c.chosen.is_some() && clock(&c.time).is_some()
            })
        });
        if ready {
            send_date(&a);
        }
    });
    let a = app.clone();
    app.ui.on_calendar_closed(move || calendar_closed(&a));
}

fn calendar_closed(app: &App) {
    STATE.with_borrow_mut(|s| s.calendar = None);
    app.ui.set_ext_open(-1);
    refocus(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fechas() {
        assert_eq!(days_of(1970, 1, 1), 0);
        for days in [-1, 0, 59, 11_016, 20_815, 40_000] {
            let (y, m, d) = date_of(days);
            assert_eq!(days_of(y, m, d), days);
        }
        assert_eq!(date_of(days_of(2024, 2, 28) + 1), (2024, 2, 29));
        // Diciembre de 2026 empieza en martes.
        assert_eq!(date_of(first_day(2026, 12, false)), (2026, 11, 30));
        assert_eq!(date_of(first_day(2026, 12, true)), (2026, 11, 29));
    }

    #[test]
    fn horas() {
        assert_eq!(clock("9:05"), Some((9, 5)));
        assert_eq!(clock("14"), Some((14, 0)));
        assert_eq!(clock("25:00"), None);
        assert_eq!(clock("hola"), None);
    }
}
