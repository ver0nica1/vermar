//! Las herramientas que vienen con Vermar (como lo que trae Raycast incluido).
//!
//! Vienen dentro del `.exe`: no se instalan ni se desinstalan, se prenden o se
//! apagan con el interruptor «Activa» de su página en Ajustes (o en la
//! bienvenida). Una apagada deja de trabajar: sus resultados y comandos
//! desaparecen y no hace nada en segundo plano (el historial del portapapeles
//! deja de guardar, el índice de archivos se libera). Las apagadas se guardan
//! en `disabled_tools` de config.toml.
//!
//! Lo que se instala aparte (las extensiones) está en la Tienda: [`crate::store`].

use std::collections::HashSet;

use crate::config::{self, Config};
use crate::{APP, App, live};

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
    /// Parte de Vermar que no se puede apagar.
    pub core: bool,
}

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "apps",
        name: "Aplicaciones",
        description: "Busca y abre tus aplicaciones del menú Inicio, de la Microsoft Store y de las carpetas que elijas.",
        glyph: "app",
        providers: &["apps"],
        keys: &[],
        core: true,
    },
    Tool {
        id: "calc",
        name: "Calculadora",
        description: "Haz cuentas y convierte unidades y monedas mientras escribes; Enter copia el resultado.",
        glyph: "calculator",
        providers: &["calc"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "system",
        name: "Sistema",
        description: "Bloquea, suspende, apaga o reinicia el equipo, cierra sesión y vacía la papelera.",
        glyph: "power",
        providers: &["system"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "web",
        name: "Búsqueda web",
        description: "Busca en Google, YouTube, GitHub y otros sitios con un prefijo, o abre una dirección web.",
        glyph: "web",
        providers: &["web"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "clipboard",
        name: "Portapapeles",
        description: "Guarda lo que copias, texto e imágenes, para buscarlo y pegarlo de nuevo cuando lo necesites.",
        glyph: "clipboard",
        providers: &["clipboard"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "files",
        name: "Buscar archivos",
        description: "Encuentra archivos por nombre en tus carpetas mientras escribes.",
        glyph: "folder",
        providers: &["files"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "snippets",
        name: "Snippets",
        description: "Guarda textos que usas mucho y pégalos escribiendo su palabra clave.",
        glyph: "text",
        providers: &["snippets"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "emoji",
        name: "Emoji",
        description: "Busca emojis por nombre, en español o en inglés, y pégalos con Enter.",
        glyph: "emoji",
        providers: &["emoji"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "scripts",
        name: "Scripts propios",
        description: "Convierte tus scripts en comandos de Vermar, con su título, descripción y palabra clave.",
        glyph: "script",
        providers: &["scripts"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "processes",
        name: "Cerrar procesos",
        description: "Mira cuánta memoria y CPU usa cada app abierta y ciérrala desde Vermar.",
        glyph: "process",
        providers: &["processes"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "winsettings",
        name: "Configuración",
        description: "Abre cualquier página de Configuración de Windows: wifi, bluetooth, pantalla, sonido y más.",
        glyph: "sliders",
        providers: &["winsettings"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "windows",
        name: "Ventanas",
        description: "Acomoda la ventana activa en mitades, tercios o cuartos, maximízala, céntrala o déjala encima.",
        glyph: "window",
        providers: &["wm"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "translate",
        name: "Traducir",
        description: "Traduce mientras escribes, del español al inglés o al idioma que elijas.",
        glyph: "translate",
        providers: &["translate"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "projects",
        name: "Proyectos",
        description: "Abre tus proyectos recientes de VS Code, Cursor, Antigravity y otros editores.",
        glyph: "code",
        providers: &["projects"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "colors",
        name: "Elegir color",
        description: "Elige un color de cualquier parte de la pantalla y copia su código HEX, RGB o HSL.",
        glyph: "eyedropper",
        providers: &["colors"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "svgl",
        name: "SVG Logos",
        description: "Busca logos de marcas en svgl.app y copia su SVG, en versión clara u oscura.",
        glyph: "svgl",
        providers: &["svgl"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "google-fonts",
        name: "Google Fonts",
        description: "Explora las fuentes de Google Fonts con su vista previa y copia el código para tu página.",
        glyph: "fonts",
        providers: &["google-fonts"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "spotify",
        name: "Spotify",
        description: "Controla la reproducción y el volumen de Spotify, busca canciones y mira tu biblioteca y la letra.",
        glyph: "music",
        providers: &["spotify"],
        keys: &[],
        core: false,
    },
    Tool {
        id: "notes",
        name: "Notas",
        description: "Toma notas rápidas en una ventana flotante, con formato, listas, tareas e imágenes.",
        glyph: "note",
        providers: &[],
        keys: &["vermar:notes", "vermar:notes-new", "vermar:notes-search"],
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

/// ¿Está prendida? Las que son parte de Vermar siempre lo están.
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

/// Prende (`on`) o apaga la herramienta `index` (el interruptor «Activa» de
/// su página en Ajustes, o el de la bienvenida). Se aplica al instante.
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
