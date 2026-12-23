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
    pub name_en: &'static str,
    /// Lo que hace (en su página de Ajustes).
    pub description: &'static str,
    pub description_en: &'static str,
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

impl Tool {
    pub fn title(&self) -> &'static str {
        vermar_core::t(self.name, self.name_en)
    }

    pub fn desc(&self) -> &'static str {
        vermar_core::t(self.description, self.description_en)
    }
}

/// Lo que la Tienda muestra de una herramienta que se instala desde ahí.
pub struct StoreInfo {
    /// Índice en [`store::CATEGORIES`].
    pub category: usize,
    /// Palabras extra para encontrarla en la Tienda.
    pub keywords: &'static str,
}

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "apps",
        name: "Aplicaciones",
        name_en: "Applications",
        description: "Busca y abre tus aplicaciones del menú Inicio, de la Microsoft Store y de las carpetas que elijas.",
        description_en: "Search and open apps from the Start Menu, Microsoft Store, and any folders you choose.",
        glyph: "app",
        providers: &["apps"],
        keys: &[],
        store: None,
        core: true,
    },
    Tool {
        id: "calc",
        name: "Calculadora",
        name_en: "Calculator",
        description: "Haz cuentas y convierte unidades y monedas mientras escribes; Enter copia el resultado.",
        description_en: "Calculate expressions and convert units and currencies as you type; press Enter to copy.",
        glyph: "calculator",
        providers: &["calc"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "system",
        name: "Sistema",
        name_en: "System",
        description: "Cambia el volumen del equipo, lo bloquea, suspende, apaga o reinicia, cierra sesión y vacía la papelera.",
        description_en: "Adjust system volume, lock, sleep, shut down, restart, sign out, and empty the Recycle Bin.",
        glyph: "power",
        providers: &["system"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "web",
        name: "Búsqueda web",
        name_en: "Web Search",
        description: "Busca en Google, YouTube, GitHub y otros sitios con un prefijo, o abre una dirección web.",
        description_en: "Search Google, YouTube, GitHub, and other sites using a prefix, or open a URL directly.",
        glyph: "web",
        providers: &["web"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "clipboard",
        name: "Portapapeles",
        name_en: "Clipboard",
        description: "Guarda lo que copias, texto e imágenes, para buscarlo y pegarlo de nuevo cuando lo necesites.",
        description_en: "Saves text and images you copy so you can search and paste them again whenever you need.",
        glyph: "clipboard",
        providers: &["clipboard"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "files",
        name: "Buscar archivos",
        name_en: "File Search",
        description: "Encuentra archivos por nombre en tus carpetas mientras escribes.",
        description_en: "Find files by name across your folders as you type.",
        glyph: "folder",
        providers: &["files"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "snippets",
        name: "Snippets",
        name_en: "Snippets",
        description: "Guarda textos que usas mucho y pégalos escribiendo su palabra clave.",
        description_en: "Save frequently used text and paste it by typing its keyword.",
        glyph: "text",
        providers: &["snippets"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "emoji",
        name: "Emoji",
        name_en: "Emoji",
        description: "Busca emojis por nombre, en español o en inglés, y pégalos con Enter.",
        description_en: "Search emojis by name in Spanish or English and paste them with Enter.",
        glyph: "emoji",
        providers: &["emoji"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "scripts",
        name: "Scripts propios",
        name_en: "Script Commands",
        description: "Convierte tus scripts en comandos de Vermar, con su título, descripción y palabra clave.",
        description_en: "Turn your scripts into Vermar commands with a custom title, description, and keyword.",
        glyph: "script",
        providers: &["scripts"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "processes",
        name: "Cerrar procesos",
        name_en: "Kill Process",
        description: "Mira cuánta memoria y CPU usa cada app abierta y ciérrala desde Vermar.",
        description_en: "See how much memory and CPU each running app uses and close it from Vermar.",
        glyph: "process",
        providers: &["processes"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::SYSTEM,
            keywords: "procesos kill matar cerrar tareas memoria cpu process tasks memory",
        }),
        core: false,
    },
    Tool {
        id: "winsettings",
        name: "Configuración",
        name_en: "Windows Settings",
        description: "Abre cualquier página de Configuración de Windows: wifi, bluetooth, pantalla, sonido y más.",
        description_en: "Open any Windows Settings page: Wi-Fi, Bluetooth, display, sound, and more.",
        glyph: "sliders",
        providers: &["winsettings"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "windows",
        name: "Ventanas",
        name_en: "Window Management",
        description: "Acomoda la ventana activa en mitades, tercios o cuartos, maximízala, céntrala o déjala encima.",
        description_en: "Arrange the active window into halves, thirds, or quarters, maximize, center, or keep it on top.",
        glyph: "window",
        providers: &["wm"],
        keys: &[],
        store: None,
        core: false,
    },
    Tool {
        id: "translate",
        name: "Traducir",
        name_en: "Translate",
        description: "Traduce mientras escribes o lo que tengas seleccionado.",
        description_en: "Translate as you type or translate your currently selected text.",
        glyph: "translate",
        providers: &["translate"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::INTERNET,
            keywords: "traducir traductor idiomas ingles google translate pronunciation speak languages",
        }),
        core: false,
    },
    Tool {
        id: "projects",
        name: "Proyectos",
        name_en: "Projects",
        description: "Abre tus proyectos recientes de VS Code, Cursor, Antigravity y otros editores.",
        description_en: "Open your recent projects from VS Code, Cursor, Antigravity, and other editors.",
        glyph: "code",
        providers: &["projects"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DEVELOPMENT,
            keywords: "vscode visual studio code cursor windsurf proyectos projects editor recent",
        }),
        core: false,
    },
    Tool {
        id: "colors",
        name: "Colores",
        name_en: "Colors",
        description: "Elige un color de cualquier parte de la pantalla y cópialo en HEX, RGB, HSL, OKLCH, LCH, Display P3 y más. Guarda tus colores y tus favoritos, saca los de una imagen, convierte un color escrito a todos esos formatos y busca colores por su nombre.",
        description_en: "Pick a color from anywhere on screen and copy it in HEX, RGB, HSL, OKLCH, LCH, Display P3, and more. Save colors and favorites, extract palettes from images, convert color formats, and browse named colors.",
        glyph: "eyedropper",
        providers: &["colors"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DESIGN,
            keywords: "color colores colors picker gotero eyedropper hex rgb hsl oklch lch p3 convertir convert nombre name diseño design",
        }),
        core: false,
    },
    Tool {
        id: "svgl",
        name: "SVG Logos",
        name_en: "SVG Logos",
        description: "Busca logos de marcas en svgl.app y copia su SVG, en versión clara u oscura.",
        description_en: "Search brand logos on svgl.app and copy their light or dark SVG.",
        glyph: "svgl",
        providers: &["svgl"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DESIGN,
            keywords: "logos svg marcas brands iconos icons svgl",
        }),
        core: false,
    },
    Tool {
        id: "google-fonts",
        name: "Google Fonts",
        name_en: "Google Fonts",
        description: "Explora las fuentes de Google Fonts con su vista previa y copia el código para tu página.",
        description_en: "Browse Google Fonts with live previews and copy the embed code for your site.",
        glyph: "fonts",
        providers: &["google-fonts"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DESIGN,
            keywords: "google fonts fuentes tipografia tipografías typography letras css link import web",
        }),
        core: false,
    },
    Tool {
        id: "spotify",
        name: "Spotify",
        name_en: "Spotify",
        description: "Controla la reproducción y el volumen de Spotify, busca canciones y mira tu biblioteca y la letra.",
        description_en: "Control Spotify playback and volume, search songs, browse your library, and view lyrics.",
        glyph: "music",
        providers: &["spotify"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::MEDIA,
            keywords: "spotify musica music canciones songs reproductor player lyrics",
        }),
        core: false,
    },
    Tool {
        id: "notes",
        name: "Notas",
        name_en: "Notes",
        description: "Toma notas rápidas en una ventana flotante, con formato, listas, tareas e imágenes.",
        description_en: "Take quick notes in a floating window with formatting, lists, tasks, and images.",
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
            out.push((q, tool.title()));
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
        return Some(tool.title());
    }
    if provider == "vermar" || provider == "store" {
        return Some("Vermar");
    }
    TOOLS
        .iter()
        .find(|t| t.providers.contains(&provider))
        .map(Tool::title)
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
