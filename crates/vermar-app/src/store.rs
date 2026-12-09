//! La Tienda (como la Store de Raycast): todas las herramientas de Vermar,
//! con su información, para instalar o desinstalar las que quieras.
//!
//! Las herramientas vienen dentro del `.exe`; "desinstalar" una la apaga: sus
//! resultados y comandos desaparecen y deja de trabajar en segundo plano (el
//! historial del portapapeles deja de guardar, el índice de archivos se
//! libera). Lo desinstalado se guarda en `disabled_tools` de config.toml y
//! deja de verse en Ajustes. Desactivar una (el interruptor «Activa» de su
//! página en Ajustes) la apaga igual pero la deja ahí: `paused_tools`.
//!
//! `store ` (o `tienda `) muestra la lista con un filtro de categorías arriba
//! a la derecha (como en Raycast). Enter abre la página de detalle; ahí
//! Enter instala o desinstala.

use std::cell::Cell;
use std::collections::HashSet;
use std::time::Duration;

use slint::{ModelRc, SharedString, VecModel};
use vermar_core::{Action, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, score, strip_prefix};

use crate::config::{self, Config};
use crate::{APP, App, CategoryRow, StoreDetail, StoreLine, live};

/// Una herramienta de la Tienda.
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    /// Una línea (debajo del nombre en la lista).
    pub summary: &'static str,
    /// La descripción de la página de detalle.
    pub description: &'static str,
    /// Índice en [`CATEGORIES`].
    pub category: usize,
    /// Ícono propio (ver `GlyphTile` en `ui/common.slint`).
    pub glyph: &'static str,
    /// Proveedores del motor que son de esta herramienta.
    pub providers: &'static [&'static str],
    /// Comandos sueltos de otro proveedor (p. ej. las notas, en el de Vermar).
    pub keys: &'static [&'static str],
    /// (comando, cómo se usa) para la página de detalle.
    pub commands: &'static [(&'static str, &'static str)],
    /// Palabras extra para encontrarla en la Tienda.
    pub keywords: &'static str,
    /// Parte de Vermar que no se puede desinstalar.
    pub core: bool,
}

/// Marcas de `kind` que la fila de la tienda dibuja como ícono en vez de
/// texto (deben coincidir con launcher.slint).
const STORE_INSTALLED: &str = "@installed";
const STORE_INSTALL: &str = "@install";

/// Categorías: (nombre, ícono del filtro).
pub const CATEGORIES: [(&str, &str); 6] = [
    ("Productividad", "productivity"),
    ("Sistema", "system"),
    ("Desarrollo", "development"),
    ("Diseño", "design"),
    ("Multimedia", "media"),
    ("Internet", "internet"),
];
const PRODUCTIVITY: usize = 0;
const SYSTEM: usize = 1;
const DEVELOPMENT: usize = 2;
const DESIGN: usize = 3;
const MEDIA: usize = 4;
const INTERNET: usize = 5;

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "apps",
        name: "Aplicaciones",
        summary: "Abre tus aplicaciones",
        description: "Busca y abre tus aplicaciones del menú Inicio, de la Microsoft Store y de las carpetas que elijas.",
        category: SYSTEM,
        glyph: "app",
        providers: &["apps"],
        keys: &[],
        commands: &[("Escribe el nombre de la app", "Sin prefijo")],
        keywords: "apps programas abrir lanzar",
        core: true,
    },
    Tool {
        id: "calc",
        name: "Calculadora",
        summary: "Cuentas, unidades y monedas",
        description: "Haz cuentas y convierte unidades y monedas mientras escribes; Enter copia el resultado.",
        category: PRODUCTIVITY,
        glyph: "calculator",
        providers: &["calc"],
        keys: &[],
        commands: &[("Escribe la cuenta o la conversión", "Sin prefijo")],
        keywords: "calculadora cuentas matematicas unidades monedas divisas",
        core: false,
    },
    Tool {
        id: "system",
        name: "Sistema",
        summary: "Apagar, reiniciar, bloquear y más",
        description: "Bloquea, suspende, apaga o reinicia el equipo, cierra sesión y vacía la papelera.",
        category: SYSTEM,
        glyph: "power",
        providers: &["system"],
        keys: &[],
        commands: &[
            ("Bloquear, Suspender, Apagar, Reiniciar…", "Comando"),
            ("Vaciar la papelera", "Comando"),
        ],
        keywords: "apagar reiniciar bloquear suspender papelera sesion",
        core: false,
    },
    Tool {
        id: "web",
        name: "Búsqueda web",
        summary: "Busca en Google, YouTube y más",
        description: "Busca en Google, YouTube, GitHub y otros sitios con un prefijo, o abre una dirección web.",
        category: INTERNET,
        glyph: "web",
        providers: &["web"],
        keys: &[],
        commands: &[
            ("g, yt, gh, w, maps + texto", "Prefijos"),
            ("Una dirección web", "Sin prefijo"),
        ],
        keywords: "google youtube github wikipedia maps buscar navegador",
        core: false,
    },
    Tool {
        id: "clipboard",
        name: "Portapapeles",
        summary: "Lo que copiaste, para pegarlo otra vez",
        description: "Guarda lo que copias, texto e imágenes, para buscarlo y pegarlo de nuevo cuando lo necesites.",
        category: PRODUCTIVITY,
        glyph: "clipboard",
        providers: &["clipboard"],
        keys: &[],
        commands: &[("Historial del portapapeles", "cb")],
        keywords: "portapapeles clipboard copiar pegar historial",
        core: false,
    },
    Tool {
        id: "files",
        name: "Buscar archivos",
        summary: "Busca archivos y carpetas",
        description: "Encuentra archivos por nombre en tus carpetas mientras escribes.",
        category: PRODUCTIVITY,
        glyph: "folder",
        providers: &["files"],
        keys: &[],
        commands: &[
            ("Buscar archivos", "f"),
            ("Desde 3 letras también sin prefijo", "Sin prefijo"),
        ],
        keywords: "archivos carpetas documentos buscar explorador",
        core: false,
    },
    Tool {
        id: "snippets",
        name: "Snippets",
        summary: "Textos que usas seguido",
        description: "Guarda textos que usas mucho y pégalos escribiendo su palabra clave.",
        category: PRODUCTIVITY,
        glyph: "text",
        providers: &["snippets"],
        keys: &[],
        commands: &[
            ("Todos los snippets", "s"),
            ("Su palabra clave", "Sin prefijo"),
        ],
        keywords: "snippets textos plantillas firma",
        core: false,
    },
    Tool {
        id: "emoji",
        name: "Emoji",
        summary: "Busca y pega emojis",
        description: "Busca emojis por nombre, en español o en inglés, y pégalos con Enter.",
        category: PRODUCTIVITY,
        glyph: "emoji",
        providers: &["emoji"],
        keys: &[],
        commands: &[("Buscar emoji", "e")],
        keywords: "emoji emojis caritas iconos",
        core: false,
    },
    Tool {
        id: "scripts",
        name: "Scripts propios",
        summary: "Tus scripts como comandos",
        description: "Convierte tus scripts en comandos de Vermar, con su título, descripción y palabra clave.",
        category: DEVELOPMENT,
        glyph: "script",
        providers: &["scripts"],
        keys: &[],
        commands: &[
            ("Carpeta de scripts", "Comando"),
            ("Cada script", "Comando"),
        ],
        keywords: "scripts powershell bat python comandos automatizar",
        core: false,
    },
    Tool {
        id: "processes",
        name: "Cerrar procesos",
        summary: "Cierra apps abiertas",
        description: "Mira cuánta memoria y CPU usa cada app abierta y ciérrala desde Vermar.",
        category: SYSTEM,
        glyph: "process",
        providers: &["processes"],
        keys: &[],
        commands: &[("Cerrar procesos", "k")],
        keywords: "procesos kill matar cerrar tareas memoria cpu",
        core: false,
    },
    Tool {
        id: "winsettings",
        name: "Configuración",
        summary: "Abre cualquier página de Configuración",
        description: "Abre cualquier página de Configuración de Windows: wifi, bluetooth, pantalla, sonido y más.",
        category: SYSTEM,
        glyph: "sliders",
        providers: &["winsettings"],
        keys: &[],
        commands: &[
            ("Bluetooth, Wi-Fi, Pantalla, Sonido…", "Comando"),
            (
                "Aplicaciones, Cuentas, Privacidad, Windows Update…",
                "Comando",
            ),
        ],
        keywords: "configuracion ajustes windows settings bluetooth wifi pantalla sonido actualizaciones",
        core: false,
    },
    Tool {
        id: "windows",
        name: "Ventanas",
        summary: "Acomoda ventanas escribiendo dónde",
        description: "Acomoda la ventana activa en mitades, tercios o cuartos, maximízala, céntrala o déjala encima.",
        category: SYSTEM,
        glyph: "window",
        providers: &["wm"],
        keys: &[],
        commands: &[
            ("Mitades, tercios, cuartos y sextos", "Comando"),
            ("Maximizar, Centrar, Minimizar, Restaurar", "Comando"),
            ("Siempre encima · A otra pantalla", "Comando"),
        ],
        keywords: "ventanas window management mover redimensionar mitad tercio cuarto maximizar minimizar centrar pantalla",
        core: false,
    },
    Tool {
        id: "translate",
        name: "Traducir",
        summary: "Traduce mientras escribes",
        description: "Traduce mientras escribes, del español al inglés o al idioma que elijas.",
        category: INTERNET,
        glyph: "translate",
        providers: &["translate"],
        keys: &[],
        commands: &[("Traducir", "tr")],
        keywords: "traducir traductor idiomas ingles google translate",
        core: false,
    },
    Tool {
        id: "projects",
        name: "Proyectos",
        summary: "Abre tus proyectos recientes",
        description: "Abre tus proyectos recientes de VS Code, Cursor, Antigravity y otros editores.",
        category: DEVELOPMENT,
        glyph: "code",
        providers: &["projects"],
        keys: &[],
        commands: &[("Proyectos recientes", "code")],
        keywords: "vscode visual studio code cursor windsurf proyectos editor",
        core: false,
    },
    Tool {
        id: "colors",
        name: "Elegir color",
        summary: "Toma un color de la pantalla",
        description: "Elige un color de cualquier parte de la pantalla y copia su código HEX, RGB o HSL.",
        category: DESIGN,
        glyph: "eyedropper",
        providers: &["colors"],
        keys: &[],
        commands: &[("Elegir color", "Comando"), ("Colores guardados", "color")],
        keywords: "color colores picker gotero hex rgb diseño",
        core: false,
    },
    Tool {
        id: "svgl",
        name: "SVG Logos",
        summary: "Logos de marcas en SVG",
        description: "Busca logos de marcas en svgl.app y copia su SVG, en versión clara u oscura.",
        category: DESIGN,
        glyph: "svgl",
        providers: &["svgl"],
        keys: &[],
        commands: &[("SVG Logos", "svgl")],
        keywords: "logos svg marcas iconos svgl",
        core: false,
    },
    Tool {
        id: "google-fonts",
        name: "Google Fonts",
        summary: "Fuentes de Google Fonts con vista previa",
        description: "Explora las fuentes de Google Fonts con su vista previa y copia el código para tu página.",
        category: DESIGN,
        glyph: "fonts",
        providers: &["google-fonts"],
        keys: &[],
        commands: &[("Buscar fuentes", "gf")],
        keywords: "google fonts fuentes tipografia tipografías letras css link import web",
        core: false,
    },
    Tool {
        id: "spotify",
        name: "Spotify",
        summary: "Lo que suena y sus controles",
        description: "Controla la reproducción y el volumen de Spotify, busca canciones y mira tu biblioteca y la letra.",
        category: MEDIA,
        glyph: "music",
        providers: &["spotify"],
        keys: &[],
        commands: &[
            ("Ahora suena", "sp"),
            ("Buscar canciones, artistas y álbumes", "sp texto"),
            ("Tu biblioteca", "sp biblioteca"),
            ("Cola de reproducción", "sp cola"),
            ("Elegir dispositivo", "sp dispositivos"),
            ("Letra de la canción", "sp letra"),
            (
                "Agregar / quitar la canción de una playlist",
                "sp agregar · sp quitar",
            ),
            ("Volumen", "sp vol 40"),
            ("Reproducir o pausar, siguiente, anterior", "Comando"),
            ("Aleatorio, repetir, volver a empezar", "Comando"),
            ("Adelantar / atrasar 15 segundos", "Comando"),
            ("Subir / bajar volumen, volumen 0–100 %", "Comando"),
            ("Me gusta / ya no me gusta", "Comando"),
            ("Copiar enlace / artista y título", "Comando"),
            ("Iniciar radio de la canción", "Comando"),
        ],
        keywords: "spotify musica canciones reproductor player",
        core: false,
    },
    Tool {
        id: "notes",
        name: "Notas",
        summary: "Notas flotantes en Markdown",
        description: "Toma notas rápidas en una ventana flotante, con formato, listas, tareas e imágenes.",
        category: PRODUCTIVITY,
        glyph: "note",
        providers: &[],
        keys: &["vermar:notes", "vermar:notes-new", "vermar:notes-search"],
        commands: &[
            ("Notas", "Comando"),
            ("Nueva nota", "Comando"),
            ("Buscar notas", "Comando"),
        ],
        keywords: "notas apuntes markdown raycast notes",
        core: false,
    },
];

/// La página de Ajustes de la herramienta `id` (10 + su índice).
pub fn page_of(id: &str) -> i32 {
    TOOLS
        .iter()
        .position(|t| t.id == id)
        .map_or(0, |i| 10 + i as i32)
}

/// La herramienta de un comando: por su proveedor o por su clave.
pub fn tool_of(provider: &str, key: &str) -> Option<usize> {
    TOOLS
        .iter()
        .position(|t| t.keys.contains(&key))
        .or_else(|| TOOLS.iter().position(|t| t.providers.contains(&provider)))
}

/// El nombre de la herramienta a la que pertenece un comando (por su clave o
/// por el proveedor `provider`)
/// (para mostrarlo al lado de sus comandos). Los comandos propios de
/// Vermar dicen "Vermar".
/// Ícono de la categoría de una fila de la Tienda (`store:<id>`), o vacío.
pub fn category_icon_of(key: &str) -> &'static str {
    key.strip_prefix("store:")
        .and_then(|id| TOOLS.iter().find(|t| t.id == id))
        .and_then(|t| CATEGORIES.get(t.category))
        .map_or("", |(_, icon)| icon)
}

pub fn tool_name_of(provider: &str, key: &str) -> Option<&'static str> {
    // Comandos propios de una herramienta (p. ej. los de Notas, que vienen
    // del proveedor de Vermar).
    if let Some(tool) = TOOLS.iter().find(|t| t.keys.contains(&key)) {
        return Some(tool.name);
    }
    if provider == "vermar" || provider == "store" {
        return Some("Vermar");
    }
    TOOLS
        .iter()
        .find(|t| t.providers.contains(&provider))
        .map(|t| t.name)
}

/// ¿Está instalada (no desinstalada en la Tienda)?
pub fn is_installed(config: &Config, id: &str) -> bool {
    !config.disabled_tools.iter().any(|t| t == id)
}

/// ¿Está trabajando? Instalada y sin desactivar en Ajustes.
pub fn is_active(config: &Config, id: &str) -> bool {
    is_installed(config, id) && !config.paused_tools.iter().any(|t| t == id)
}

/// Proveedores y comandos de lo desinstalado o desactivado, para el motor.
pub fn disabled_sets(config: &Config) -> (HashSet<&'static str>, HashSet<String>) {
    let mut providers = HashSet::new();
    let mut keys = HashSet::new();
    for tool in TOOLS.iter().filter(|t| !t.core && !is_active(config, t.id)) {
        providers.extend(tool.providers.iter().copied());
        keys.extend(tool.keys.iter().map(|k| k.to_string()));
    }
    (providers, keys)
}

/// Aplica lo instalado y desinstalado (al arrancar y cuando cambia).
pub fn apply(app: &App) {
    let config = app.config.borrow().clone();
    let (providers, keys) = disabled_sets(&config);
    app.engine.borrow_mut().set_disabled(providers, keys);
    if !is_active(&config, "notes") {
        crate::notes::close();
    }
}

// ---------------------------------------------------------------------------
// Filtro de categorías
// ---------------------------------------------------------------------------

thread_local! {
    /// Filtro elegido: 0 = todas, 1 = instaladas, 2.. = cada categoría.
    static FILTER: Cell<usize> = const { Cell::new(0) };
}

/// Los filtros del selector: (texto, ícono).
pub fn filters() -> Vec<(String, &'static str)> {
    let mut list = vec![
        ("Todas las categorías".to_string(), "store-all"),
        ("Instaladas".to_string(), "installed"),
    ];
    // Sin contadores, como en Raycast: la lista queda más limpia.
    for (name, icon) in CATEGORIES.iter() {
        list.push((name.to_string(), *icon));
    }
    list
}

pub fn filter() -> usize {
    FILTER.with(Cell::get)
}

pub fn set_filter(index: usize) {
    FILTER.with(|f| f.set(index.min(CATEGORIES.len() + 1)));
}

/// El selector de filtros con los que coinciden con `text` (para la UI).
pub fn filter_rows(text: &str) -> ModelRc<CategoryRow> {
    let text = text.trim();
    let mut fuzzy = Fuzzy::new();
    fuzzy.set_query(text);
    let mut rows: Vec<CategoryRow> = filters()
        .into_iter()
        .enumerate()
        .filter(|(_, (label, _))| text.is_empty() || fuzzy.score(label).is_some())
        .map(|(i, (label, icon))| CategoryRow {
            label: label.into(),
            icon: icon.into(),
            index: i as i32,
        })
        .collect();
    // Como en Raycast: "Instaladas" va primero, sola, y luego "Todas" y las
    // categorías.
    rows.sort_by_key(|r| r.index != 1);
    ModelRc::new(VecModel::from(rows))
}

// ---------------------------------------------------------------------------
// El proveedor (la lista)
// ---------------------------------------------------------------------------

pub const PREFIX: &str = "store";
const LONG_PREFIX: &str = "tienda";
/// Acciones: `DETAILS + i` y `TOGGLE + i` para la herramienta `i`.
const DETAILS: u32 = 0;
const TOGGLE: u32 = 1000;
const OPEN: u32 = 9999;

pub fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

fn open_item() -> ResultItem {
    ResultItem::new("store:open", "Tienda", Action::Custom(OPEN))
        .subtitle("Instala o quita herramientas")
        .kind("Comando")
        .primary_label("Abrir")
        .icon(Icon::Builtin("store"))
}

pub struct StoreProvider;

impl Provider for StoreProvider {
    fn name(&self) -> &'static str {
        "store"
    }

    fn claims(&self, raw: &str) -> bool {
        filter_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some(text) = filter_of(query.raw) else {
            if !query.text.is_empty()
                && let Some(s) = query.fuzzy.best_score([
                    "Tienda",
                    "store tienda extensiones herramientas instalar desinstalar",
                ])
            {
                out.push(open_item().score(score::FUZZY_BASE + s));
            }
            return;
        };
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        let config = app.config.borrow().clone();
        let filter = filter();
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);
        for (i, tool) in TOOLS.iter().enumerate() {
            let installed = is_installed(&config, tool.id);
            let shown = match filter {
                0 => true,
                1 => installed,
                f => tool.category == f - 2,
            };
            if !shown {
                continue;
            }
            let s = if text.is_empty() {
                0
            } else {
                match fuzzy.best_score([tool.name, tool.summary, tool.keywords]) {
                    Some(s) => s,
                    None => continue,
                }
            };
            let mut item = ResultItem::new(
                format!("store:{}", tool.id),
                tool.name,
                Action::Custom(DETAILS + i as u32),
            )
            .subtitle(tool.summary)
            // Sin texto: la fila muestra un ícono (launcher.slint): un chulo
            // en un círculo verde si está instalada (o viene incluida) y una
            // flecha gris hacia abajo si se puede instalar.
            .kind(if tool.core || installed {
                STORE_INSTALLED
            } else {
                STORE_INSTALL
            })
            .primary_label("Ver detalles")
            .no_usage()
            .icon(Icon::Builtin(tool.glyph))
            // El orden del catálogo (o el de la búsqueda, si escribiste algo).
            .score(score::TOP + s * 100 + (100 - i as u32));
            if !tool.core {
                item = item.extra(
                    if installed { "Desinstalar" } else { "Instalar" },
                    Action::Custom(TOGGLE + i as u32),
                );
            }
            out.push(item);
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(open_item().subtitle("Vermar"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "store:open").then(|| open_item().subtitle("Vermar"))
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id == OPEN {
            return Ok(Outcome::SetQuery(format!("{PREFIX} ")));
        }
        // Lo demás toca la interfaz y config.toml: después de soltar el motor
        // (que está ejecutando esta acción).
        let (toggle, index) = if id >= TOGGLE {
            (true, (id - TOGGLE) as usize)
        } else {
            (false, (id - DETAILS) as usize)
        };
        slint::Timer::single_shot(Duration::ZERO, move || {
            if toggle {
                toggle_tool(index);
            } else {
                show_details(index);
            }
        });
        Ok(Outcome::Message(String::new()))
    }
}

// ---------------------------------------------------------------------------
// Página de detalle e instalar
// ---------------------------------------------------------------------------

thread_local! {
    /// Herramienta de la página de detalle abierta.
    static DETAIL: Cell<Option<usize>> = const { Cell::new(None) };
}

fn detail_of(config: &Config, index: usize) -> Option<StoreDetail> {
    let tool = TOOLS.get(index)?;
    let installed = is_installed(config, tool.id);
    let lines = |list: &[(&str, &str)]| {
        let rows: Vec<StoreLine> = list
            .iter()
            .map(|(title, how)| StoreLine {
                title: (*title).into(),
                how: (*how).into(),
            })
            .collect();
        ModelRc::new(VecModel::from(rows))
    };
    Some(StoreDetail {
        name: tool.name.into(),
        summary: tool.summary.into(),
        description: tool.description.into(),
        category: CATEGORIES[tool.category].0.into(),
        glyph: tool.glyph.into(),
        installed,
        core: tool.core,
        commands: lines(tool.commands),
        action: if tool.core {
            "".into()
        } else if installed {
            "Desinstalar".into()
        } else {
            "Instalar".into()
        },
    })
}

/// Abre la página de detalle de la herramienta `index`.
pub fn show_details(index: usize) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(detail) = detail_of(&app.config.borrow(), index) else {
        return;
    };
    DETAIL.with(|d| d.set(Some(index)));
    app.ui.set_detail(detail);
    app.ui.set_detail_open(true);
    app.ui.set_hint(SharedString::new());
}

/// Se cerró la página de detalle (Esc o la flecha).
pub fn detail_closed() {
    DETAIL.with(|d| d.set(None));
}

/// Enter en la página de detalle: instalar o desinstalar.
pub fn detail_activate() {
    if let Some(index) = DETAIL.with(Cell::get) {
        toggle_tool(index);
    }
}

/// Instala o desinstala la herramienta `index` (guarda config.toml y se
/// aplica al instante).
fn toggle_tool(index: usize) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(tool) = TOOLS.get(index) else {
        return;
    };
    let installed = is_installed(&app.config.borrow(), tool.id);
    set_installed(index, !installed);
}

/// Deja la herramienta `index` instalada (`on`) o no. Muestra el resultado
/// abajo en el launcher (y en Ajustes, si están abiertos, se ve el cambio).
pub fn set_installed(index: usize, on: bool) {
    let Some(tool) = TOOLS.get(index).filter(|t| !t.core) else {
        return;
    };
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let mut disabled = app.config.borrow().disabled_tools.clone();
    let installing = disabled.iter().any(|t| t == tool.id);
    if installing != on {
        return;
    }
    if installing {
        disabled.retain(|t| t != tool.id);
    } else {
        disabled.push(tool.id.to_string());
        disabled.sort();
    }
    // Al instalarla de nuevo vuelve activa (aunque se hubiera desactivado).
    let mut paused = app.config.borrow().paused_tools.clone();
    paused.retain(|t| !(installing && t == tool.id));
    // La lista se vuelve a armar: que quede elegida la misma fila.
    let selected = app.ui.get_selected();
    let result = live::save(|doc| {
        config::set(
            doc,
            None,
            "disabled_tools",
            config::string_array(disabled.iter().map(String::as_str)),
        );
        config::set(
            doc,
            None,
            "paused_tools",
            config::string_array(paused.iter().map(String::as_str)),
        );
    });
    let message = match result {
        Ok(()) if installing => format!("{} instalada", tool.name),
        Ok(()) => format!("{} desinstalada", tool.name),
        Err(e) => format!("No se pudo guardar: {e}"),
    };
    // La página de detalle (si está abierta) muestra el estado nuevo.
    if DETAIL.with(Cell::get) == Some(index)
        && let Some(detail) = detail_of(&app.config.borrow(), index)
    {
        app.ui.set_detail(detail);
    }
    let rows = slint::Model::row_count(&app.ui.get_results()) as i32;
    app.ui.set_selected(selected.min(rows - 1).max(0));
    app.ui.set_hint(message.into());
}

/// Activa o desactiva la herramienta `index` sin desinstalarla (el
/// interruptor «Activa» de su página en Ajustes).
pub fn set_active(index: usize, on: bool) -> Result<(), String> {
    let Some(tool) = TOOLS.get(index).filter(|t| !t.core) else {
        return Ok(());
    };
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return Ok(());
    };
    let mut paused = app.config.borrow().paused_tools.clone();
    paused.retain(|t| t != tool.id);
    if !on {
        paused.push(tool.id.to_string());
        paused.sort();
    }
    live::save(|doc| {
        config::set(
            doc,
            None,
            "paused_tools",
            config::string_array(paused.iter().map(String::as_str)),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogo_coherente() {
        let mut ids = HashSet::new();
        for tool in TOOLS {
            assert!(ids.insert(tool.id), "id repetido: {}", tool.id);
            assert!(tool.category < CATEGORIES.len());
            assert!(!tool.commands.is_empty(), "{} sin comandos", tool.id);
            assert!(tool.core || !tool.providers.is_empty() || !tool.keys.is_empty());
        }
    }

    #[test]
    fn desinstalar_apaga_proveedores_y_comandos() {
        let mut config =
            config::parse("disabled_tools = [\"Spotify\", \"notes\", \"apps\"]").unwrap();
        assert_eq!(config.disabled_tools, ["apps", "notes", "spotify"]);
        let (providers, keys) = disabled_sets(&config);
        assert!(providers.contains("spotify"));
        // Lo básico no se puede apagar.
        assert!(!providers.contains("apps"));
        assert!(keys.contains("vermar:notes"));
        config.disabled_tools.clear();
        assert!(disabled_sets(&config).0.is_empty());
    }

    #[test]
    fn desactivar_apaga_pero_sigue_instalada() {
        let config = config::parse("paused_tools = [\"wm\", \"windows\"]").unwrap();
        assert!(is_installed(&config, "windows"));
        assert!(!is_active(&config, "windows"));
        assert!(disabled_sets(&config).0.contains("wm"));
        assert!(is_active(&config, "spotify"));
    }
}
