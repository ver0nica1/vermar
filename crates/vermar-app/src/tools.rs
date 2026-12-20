//! Las herramientas de Vermar. Todas vienen dentro del `.exe`, pero hay dos
//! clases, como en Raycast:
//!
//! - **Incluidas** (Calculadora, Portapapeles…): son parte de la app. No están
//!   en la Tienda; se prenden o se apagan con el interruptor «Activa» de su
//!   página en Ajustes.
//! - **De la Tienda** (Spotify, Colores…; las que tienen [`StoreInfo`]): son
//!   como extensiones. Se instalan y desinstalan en la Tienda
//!   ([`crate::store`]), y en Ajustes solo se ven las instaladas.
//!
//! Una apagada o desinstalada deja de trabajar: sus resultados y comandos
//! desaparecen y no hace nada en segundo plano (el historial del portapapeles
//! deja de guardar, el índice de archivos se libera). Se guardan en
//! `disabled_tools` de config.toml (para la bienvenida son lo mismo: el
//! interruptor de cada herramienta).

use std::collections::HashSet;

use crate::config::{self, Config};
use crate::{APP, App, live, store};

/// Una herramienta de Vermar.
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    /// Lo que hace (en su página de Ajustes).
    pub description: &'static str,
    /// Ícono propio (ver `GlyphTile` en `ui/common.slint`).
    pub glyph: &'static str,
    /// Proveedores del motor que son de esta herramienta.
    pub providers: &'static [&'static str],
    /// Comandos sueltos de otro proveedor (p. ej. las notas, en el de Vermar).
    pub keys: &'static [&'static str],
    /// Si se instala desde la Tienda: lo que muestra ahí. `None`: incluida.
    pub store: Option<StoreInfo>,
    /// Parte de Vermar que no se puede apagar.
    pub core: bool,
}

/// Lo que la Tienda muestra de una herramienta que se instala desde ahí.
pub struct StoreInfo {
    /// Una línea (debajo del nombre en la lista).
    pub summary: &'static str,
    /// Índice en [`store::CATEGORIES`].
    pub category: usize,
    /// (comando, cómo se usa) para la página de detalle.
    pub commands: &'static [(&'static str, &'static str)],
    /// Palabras extra para encontrarla en la Tienda.
    pub keywords: &'static str,
}

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "apps",
        name: "Aplicaciones",
        description: "Busca y abre tus aplicaciones del menú Inicio, de la Microsoft Store y de las carpetas que elijas.",
        glyph: "app",
        providers: &["apps"],
        keys: &[],
        store: None,
        core: true,
    },
    Tool {
        id: "calc",
        name: "Calculadora",
        description: "Haz cuentas y convierte unidades y monedas mientras escribes; Enter copia el resultado.",
        glyph: "calculator",
        providers: &["calc"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "system",
        name: "Sistema",
        description: "Cambia el volumen del equipo, lo bloquea, suspende, apaga o reinicia, cierra sesión y vacía la papelera.",
        glyph: "power",
        providers: &["system"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "web",
        name: "Búsqueda web",
        description: "Busca en Google, YouTube, GitHub y otros sitios con un prefijo, o abre una dirección web.",
        glyph: "web",
        providers: &["web"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "clipboard",
        name: "Portapapeles",
        description: "Guarda lo que copias, texto e imágenes, para buscarlo y pegarlo de nuevo cuando lo necesites.",
        glyph: "clipboard",
        providers: &["clipboard"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "files",
        name: "Buscar archivos",
        description: "Encuentra archivos por nombre en tus carpetas mientras escribes.",
        glyph: "folder",
        providers: &["files"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "snippets",
        name: "Snippets",
        description: "Guarda textos que usas mucho y pégalos escribiendo su palabra clave.",
        glyph: "text",
        providers: &["snippets"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "emoji",
        name: "Emoji",
        description: "Busca emojis por nombre, en español o en inglés, y pégalos con Enter.",
        glyph: "emoji",
        providers: &["emoji"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "scripts",
        name: "Scripts propios",
        description: "Convierte tus scripts en comandos de Vermar, con su título, descripción y palabra clave.",
        glyph: "script",
        providers: &["scripts"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "processes",
        name: "Cerrar procesos",
        description: "Mira cuánta memoria y CPU usa cada app abierta y ciérrala desde Vermar.",
        glyph: "process",
        providers: &["processes"],
        keys: &[],
        store: Some(StoreInfo {
            summary: "Cierra apps abiertas",
            category: store::SYSTEM,
            commands: &[("Cerrar procesos", "k")],
            keywords: "procesos kill matar cerrar tareas memoria cpu",
        }),
        core: false,
    },
    Tool {
        id: "winsettings",
        name: "Configuración",
        description: "Abre cualquier página de Configuración de Windows: wifi, bluetooth, pantalla, sonido y más.",
        glyph: "sliders",
        providers: &["winsettings"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "windows",
        name: "Ventanas",
        description: "Acomoda la ventana activa en mitades, tercios o cuartos, maximízala, céntrala o déjala encima.",
        glyph: "window",
        providers: &["wm"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "translate",
        name: "Traducir",
        description: "Traduce mientras escribes o lo que tengas seleccionado.",
        glyph: "translate",
        providers: &["translate"],
        keys: &[],
        store: Some(StoreInfo {
            summary: "Traduce mientras escribes",
            category: store::INTERNET,
            commands: &[
                ("Traducir", "tr"),
                ("Traducir en formulario", "Comando"),
                ("Traducción rápida", "Comando"),
                ("Traducir y copiar", "Comando"),
                ("Traducir y pegar", "Comando"),
                ("Traducir y ver", "Comando"),
            ],
            keywords: "traducir traductor idiomas ingles google translate pronunciacion escuchar",
        }),
        core: false,
    },
    Tool {
        id: "projects",
        name: "Proyectos",
        description: "Abre tus proyectos recientes de VS Code, Cursor, Antigravity y otros editores.",
        glyph: "code",
        providers: &["projects"],
        keys: &[],
        store: Some(StoreInfo {
            summary: "Abre tus proyectos recientes",
            category: store::DEVELOPMENT,
            commands: &[("Proyectos recientes", "code")],
            keywords: "vscode visual studio code cursor windsurf proyectos editor",
        }),
        core: false,
    },
    Tool {
        id: "colors",
        name: "Colores",
        description: "Elige un color de cualquier parte de la pantalla y cópialo en HEX, RGB, HSL, OKLCH, LCH, Display P3 y más. Guarda tus colores y tus favoritos, saca los de una imagen, convierte un color escrito a todos esos formatos y busca colores por su nombre.",
        glyph: "eyedropper",
        providers: &["colors"],
        keys: &[],
        store: Some(StoreInfo {
            summary: "Toma un color de la pantalla",
            category: store::DESIGN,
            commands: &[
                ("Elegir color", "Comando"),
                ("Extraer colores de una imagen", "color extraer"),
                ("Organizar colores", "color"),
                ("Colores favoritos", "color favoritos"),
                ("Convertir color", "color convertir"),
                ("Nombres de colores", "color nombres"),
                ("Rueda de colores", "color rueda"),
            ],
            keywords: "color colores picker gotero hex rgb hsl oklch lch p3 convertir nombre diseño",
        }),
        core: false,
    },
    Tool {
        id: "svgl",
        name: "SVG Logos",
        description: "Busca logos de marcas en svgl.app y copia su SVG, en versión clara u oscura.",
        glyph: "svgl",
        providers: &["svgl"],
        keys: &[],
        store: Some(StoreInfo {
            summary: "Logos de marcas en SVG",
            category: store::DESIGN,
            commands: &[("SVG Logos", "svgl")],
            keywords: "logos svg marcas iconos svgl",
        }),
        core: false,
    },
    Tool {
        id: "google-fonts",
        name: "Google Fonts",
        description: "Explora las fuentes de Google Fonts con su vista previa y copia el código para tu página.",
        glyph: "fonts",
        providers: &["google-fonts"],
        keys: &[],
        store: Some(StoreInfo {
            summary: "Fuentes de Google Fonts con vista previa",
            category: store::DESIGN,
            commands: &[("Buscar fuentes", "gf")],
            keywords: "google fonts fuentes tipografia tipografías letras css link import web",
        }),
        core: false,
    },
    Tool {
        id: "spotify",
        name: "Spotify",
        description: "Controla la reproducción y el volumen de Spotify, busca canciones y mira tu biblioteca y la letra.",
        glyph: "music",
        providers: &["spotify"],
        keys: &[],
        store: Some(StoreInfo {
            summary: "Lo que suena y sus controles",
            category: store::MEDIA,
            commands: &[
                ("Ahora suena", "sp"),
                ("Canción actual", "Comando"),
                ("Solo reproducir", "sp tocar"),
                ("Empezar DJ", "Comando"),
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
                (
                    "Copiar enlace, artista y título o código para insertar",
                    "Comando",
                ),
                ("Iniciar radio de la canción", "Comando"),
            ],
            keywords: "spotify musica canciones reproductor player",
        }),
        core: false,
    },
    Tool {
        id: "notes",
        name: "Notas",
        description: "Toma notas rápidas en una ventana flotante, con formato, listas, tareas e imágenes.",
        glyph: "note",
        providers: &[],
        keys: &["vermar:notes", "vermar:notes-new", "vermar:notes-search"],
        store: None,
        core: false,
    },
];

/// Una herramienta que puede salir en el menú junto al reloj.
pub struct Quick {
    pub id: &'static str,
    /// El comando que la abre. Vacío: tiene su propio submenú.
    pub open: &'static str,
    /// Su ícono en el menú (ver `MenuIcon` en `ui/traymenu.slint`).
    pub icon: &'static str,
    /// Cómo empiezan las claves de sus resultados (para contar su uso).
    keys: &'static [&'static str],
}

const fn quick(
    id: &'static str,
    open: &'static str,
    icon: &'static str,
    keys: &'static [&'static str],
) -> Quick {
    Quick {
        id,
        open,
        icon,
        keys,
    }
}

/// Las que se abren solas. No están las que necesitan que escribas algo en el
/// buscador (Calculadora, Búsqueda web…). Las tres primeras son las que salen
/// mientras todavía no se sabe qué usas.
const QUICK: &[Quick] = &[
    quick(
        "clipboard",
        "clipboard:open",
        "clipboard",
        &["clip:", "clipboard:"],
    ),
    quick("notes", "vermar:notes", "note", &["vermar:notes"]),
    quick("emoji", "emoji:open", "emoji", &["emoji:"]),
    quick("spotify", "", "music", &["spotify:"]),
    quick("colors", "", "eyedropper", &["color:", "colors:"]),
    quick("files", "files:open", "search", &["file:", "files:"]),
    quick(
        "snippets",
        "snippets:open",
        "text",
        &["snippet:", "snippets:"],
    ),
    quick("translate", "translate:open", "web", &["translate:"]),
    quick(
        "processes",
        "processes:open",
        "close",
        &["proc:", "processes:"],
    ),
    quick(
        "projects",
        "projects:open",
        "code",
        &["project:", "projects:"],
    ),
    quick("svgl", "svgl:open", "layers", &["svgl:"]),
    quick("google-fonts", "gfonts:open", "fonts", &["gfonts:"]),
];

/// A qué herramienta de [`QUICK`] pertenece un resultado.
pub fn quick_of(key: &str) -> Option<&'static str> {
    QUICK
        .iter()
        .find(|q| q.keys.iter().any(|k| key.starts_with(k)))
        .map(|q| q.id)
}

/// Las tres que más usas, de las que están prendidas. Si todavía no has usado
/// tres, se completan con las primeras de [`QUICK`].
pub fn most_used(app: &App) -> Vec<(&'static Quick, &'static str)> {
    let config = app.config.borrow();
    let mut engine = app.engine.borrow_mut();
    let used: Vec<String> = engine.top_tools();
    let used = used
        .iter()
        .filter_map(|id| QUICK.iter().find(|q| q.id == id));
    let mut out: Vec<(&Quick, &str)> = Vec::new();
    for q in used.chain(QUICK) {
        if out.len() < 3
            && !out.iter().any(|(o, _)| o.id == q.id)
            && is_active(&config, q.id)
            && (q.open.is_empty() || engine.available(q.open))
            && let Some(tool) = TOOLS.iter().find(|t| t.id == q.id)
        {
            out.push((q, tool.name));
        }
    }
    out
}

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
/// por el proveedor `provider`), para mostrarlo al lado de sus comandos. Los
/// comandos propios de Vermar dicen "Vermar".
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

/// ¿Está prendida (o instalada, si es de la Tienda)? Las que son parte de
/// Vermar siempre lo están.
pub fn is_active(config: &Config, id: &str) -> bool {
    TOOLS.iter().any(|t| t.id == id && t.core) || !config.disabled_tools.iter().any(|t| t == id)
}

/// Proveedores y comandos de lo apagado, para el motor.
pub fn disabled_sets(config: &Config) -> (HashSet<&'static str>, HashSet<String>) {
    let mut providers = HashSet::new();
    let mut keys = HashSet::new();
    for tool in TOOLS.iter().filter(|t| !is_active(config, t.id)) {
        providers.extend(tool.providers.iter().copied());
        keys.extend(tool.keys.iter().map(|k| k.to_string()));
    }
    (providers, keys)
}

/// Aplica lo prendido y apagado (al arrancar y cuando cambia).
pub fn apply(app: &App) {
    let config = app.config.borrow().clone();
    let (providers, keys) = disabled_sets(&config);
    app.engine.borrow_mut().set_disabled(providers, keys);
    if !is_active(&config, "notes") {
        crate::notes::close();
    }
}

/// Prende (`on`) o apaga la herramienta `index`: el interruptor «Activa» de
/// su página en Ajustes, el de la bienvenida, o instalar y desinstalar en la
/// Tienda. Se aplica al instante.
pub fn set_active(index: usize, on: bool) -> Result<(), String> {
    let Some(tool) = TOOLS.get(index).filter(|t| !t.core) else {
        return Ok(());
    };
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return Ok(());
    };
    let mut disabled = app.config.borrow().disabled_tools.clone();
    disabled.retain(|t| t != tool.id);
    if !on {
        disabled.push(tool.id.to_string());
        disabled.sort();
    }
    live::save(|doc| {
        config::set(
            doc,
            None,
            "disabled_tools",
            config::string_array(disabled.iter().map(String::as_str)),
        );
        // Antes había dos listas (desinstaladas y desactivadas): al leer el
        // archivo se juntan en `disabled_tools`, y aquí se borra la vieja.
        doc.as_table_mut().remove("paused_tools");
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lista_coherente() {
        let mut ids = HashSet::new();
        for tool in TOOLS {
            assert!(ids.insert(tool.id), "id repetido: {}", tool.id);
            assert!(tool.core || !tool.providers.is_empty() || !tool.keys.is_empty());
            if let Some(info) = &tool.store {
                assert!(
                    !tool.core,
                    "{} es parte de Vermar y está en la Tienda",
                    tool.id
                );
                assert!(info.category < store::CATEGORIES.len());
                assert!(!info.commands.is_empty(), "{} sin comandos", tool.id);
            }
        }
    }

    #[test]
    fn apagar_quita_proveedores_y_comandos() {
        let mut config =
            config::parse("disabled_tools = [\"Spotify\", \"notes\", \"apps\"]").unwrap();
        assert_eq!(config.disabled_tools, ["apps", "notes", "spotify"]);
        assert!(!is_active(&config, "spotify"));
        let (providers, keys) = disabled_sets(&config);
        assert!(providers.contains("spotify"));
        // Lo básico no se puede apagar.
        assert!(is_active(&config, "apps"));
        assert!(!providers.contains("apps"));
        assert!(keys.contains("vermar:notes"));
        config.disabled_tools.clear();
        assert!(disabled_sets(&config).0.is_empty());
    }

    #[test]
    fn las_desactivadas_de_antes_quedan_apagadas() {
        // `paused_tools` era la lista de las desactivadas sin desinstalar.
        let config =
            config::parse("disabled_tools = [\"svgl\"]\npaused_tools = [\"wm\", \"windows\"]")
                .unwrap();
        assert_eq!(config.disabled_tools, ["svgl", "windows", "wm"]);
        assert!(!is_active(&config, "windows"));
        assert!(disabled_sets(&config).0.contains("wm"));
        assert!(is_active(&config, "spotify"));
    }
}
