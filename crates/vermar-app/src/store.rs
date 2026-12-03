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
        description: "Busca y abre las aplicaciones instaladas: las del menú Inicio, las de la Microsoft Store y los .exe portables de las carpetas que agregues en Ajustes. Las que más usas suben solas. Es la base de Vermar, por eso no se puede desinstalar.",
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
        name: "Calculadora y conversiones",
        summary: "Cuentas, unidades y monedas",
        description: "Escribe una cuenta (2,5*4), una conversión de unidades (10 km a mi) o de monedas (100 usd) y el resultado aparece en una tarjeta grande arriba. Enter lo copia. Las tasas de cambio se bajan una vez al día.",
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
        name: "Comandos del sistema",
        summary: "Apagar, reiniciar, bloquear y más",
        description: "Los comandos de Windows a mano: bloquear la sesión, suspender, apagar, reiniciar, cerrar sesión y vaciar la papelera. Los que no se pueden deshacer piden confirmar.",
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
        description: "Escribe un prefijo y lo que buscas (g gatos, yt música, gh vermar) y se abre esa búsqueda en el navegador. Si escribes una dirección (ejemplo.com), la abre. Los buscadores se cambian en Ajustes.",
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
        name: "Historial del portapapeles",
        summary: "Lo que copiaste, para pegarlo otra vez",
        description: "Guarda lo que copias (texto e imágenes) y te deja buscarlo y pegarlo de nuevo en la ventana donde estabas. No guarda lo que copian los gestores de contraseñas. Al desinstalarla, deja de vigilar el portapapeles.",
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
        description: "Indexa tus carpetas (Escritorio, Documentos, Descargas, OneDrive y las que agregues) y encuentra archivos por nombre mientras escribes. Al desinstalarla, el índice se borra de la memoria.",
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
        description: "Guarda textos que usas mucho (tu correo, una firma, una respuesta) con una palabra clave; al escribirla, Enter los pega. Se crean en Ajustes.",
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
        description: "Busca emojis por nombre en español o en inglés y pégalos con Enter. Por categorías, con los que más usas arriba.",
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
        description: "Cada script de %APPDATA%\\vermar\\scripts aparece como un comando. Con comentarios @vermar le pones título, descripción, palabra clave y si muestra lo que imprime.",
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
        description: "Muestra las apps abiertas con su memoria y su CPU, de la que más memoria usa a la que menos, y la lista se actualiza sola. Enter cierra como la ✕ de la ventana; Ctrl+Enter fuerza el cierre (pide confirmar).",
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
        name: "Configuración de Windows",
        summary: "Abre cualquier página de Configuración",
        description: "Escribe lo que quieres cambiar de Windows y abre esa página de Configuración directamente: «bluetooth», «wifi», «pantalla», «sonido», «fondo», «impresoras», «aplicaciones de arranque», «windows update»… (también en inglés). Son casi 100 páginas.",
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
        description: "Acomoda la ventana en la que estabas: escribe «mitad izquierda», «tercio central», «cuarto superior derecho», «maximizar», «centrar», «minimizar» o «siempre encima» (también en inglés: «left half»). Cada comando puede tener su atajo. Al repetir una mitad, pasa a ⅔ y a ⅓.",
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
        description: "Escribe tr y el texto: la traducción aparece mientras escribes. Del español va al inglés y de otro idioma al español; >fr elige otro. Enter copia, Ctrl+Enter pega.",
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
        name: "Proyectos recientes",
        summary: "Abre tus proyectos recientes",
        description: "Los proyectos que abriste en VS Code, Cursor, Antigravity, Windsurf, VSCodium o Trae, del más reciente al más viejo. Enter lo abre en el editor donde lo usaste por última vez.",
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
        description: "Una lupa sobre la pantalla para elegir un píxel: copia su HEX y lo guarda en el historial, donde también ves su RGB y HSL.",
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
        description: "Los logos de svgl.app en una cuadrícula por categoría, con fijados y recientes. Enter copia el SVG; Ctrl+K da la variante clara u oscura, guardarlo y más.",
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
        description: "Las fuentes de Google Fonts en una cuadrícula por categoría, cada una con su vista previa, y con fijadas y recientes. Enter copia el <link> para tu página; Ctrl+K da el @import, el font-family, bajar los .ttf y abrirla en Google Fonts.",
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
        description: "Una tarjeta con la carátula, la canción y el progreso de lo que suena en Spotify, con pausar, siguiente, anterior, aleatorio, repetir, volver a empezar, adelantar y atrasar 15 segundos, y el volumen de Spotify (sp vol 40). Solo controla a Spotify (no pausa un video del navegador). Con tu cuenta conectada en Ajustes: buscar aquí mismo (sp texto), tu biblioteca, la cola, elegir el dispositivo, me gusta y agregar o quitar la canción de una playlist; reproducir algo de una lista, la cola y los dispositivos piden Premium. La letra (sp letra) viene de LRCLIB.",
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
        description: "Una ventana flotante para apuntar rápido, con formato mientras escribes (títulos, listas, tareas, código), imágenes pegadas, barra de formato, Ctrl+P para buscar notas y Ctrl+K para acciones. Las notas son archivos .md.",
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
