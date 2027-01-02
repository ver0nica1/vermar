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
    /// La extensión de Raycast que hace lo mismo: mientras esta esté
    /// instalada, la Tienda no deja instalar la otra.
    pub raycast: &'static str,
    /// El crate con su código (de ahí sale la fecha de su última actualización).
    pub source: &'static str,
}

/// Última actualización de cada crate, en segundos desde 1970 (ver build.rs).
const UPDATED: &[(&str, i64)] = include!(concat!(env!("OUT_DIR"), "/updated.rs"));

impl StoreInfo {
    /// Cuándo cambió por última vez; `None` si se compiló sin git.
    pub fn updated(&self) -> Option<i64> {
        UPDATED.iter().find(|(name, _)| *name == self.source).map(|(_, time)| *time)
    }
}

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "apps",
        name: "Aplicaciones",
        name_en: "Applications",
        description: "Abre tus aplicaciones y las de las carpetas que elijas.",
        description_en: "Open your apps, plus any in folders you choose.",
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
        description: "Haz cuentas y convierte unidades y monedas al escribir.",
        description_en: "Do math and convert units and currencies as you type.",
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
        description: "Volumen, bloqueo, suspensión, apagado y papelera.",
        description_en: "Volume, lock, sleep, shut down, and Recycle Bin.",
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
        description: "Busca en Google, YouTube y otros sitios con un prefijo.",
        description_en: "Search Google, YouTube, and other sites with a prefix.",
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
        description: "Busca y pega de nuevo lo que copiaste.",
        description_en: "Find and paste what you copied before.",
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
        description: "Encuentra tus archivos por nombre.",
        description_en: "Find your files by name.",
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
        description: "Pega textos frecuentes con una palabra clave.",
        description_en: "Paste frequent text with a keyword.",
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
        description: "Busca emojis por nombre y pégalos con Enter.",
        description_en: "Search emojis by name and paste them with Enter.",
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
        description: "Usa tus scripts como comandos de Vermar.",
        description_en: "Use your scripts as Vermar commands.",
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
        description: "Mira cuánto consume cada app y ciérrala.",
        description_en: "See what each app is using and close it.",
        glyph: "process",
        providers: &["processes"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::SYSTEM,
            keywords: "procesos kill matar cerrar tareas memoria cpu process tasks memory",
            raycast: "kill-process",
            source: "vermar-processes",
        }),
        core: false,
    },
    Tool {
        id: "winsettings",
        name: "Configuración",
        name_en: "Windows Settings",
        description: "Abre cualquier página de Configuración de Windows.",
        description_en: "Open any Windows Settings page.",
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
        description: "Acomoda la ventana activa en la pantalla.",
        description_en: "Arrange the active window on your screen.",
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
        description: "Traduce lo que escribes o lo que seleccionas.",
        description_en: "Translate what you type or select.",
        glyph: "translate",
        providers: &["translate"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::INTERNET,
            keywords: "traducir traductor idiomas ingles google translate pronunciation speak languages",
            raycast: "google-translate",
            source: "vermar-translate",
        }),
        core: false,
    },
    Tool {
        id: "projects",
        name: "Proyectos",
        name_en: "Projects",
        description: "Abre tus proyectos recientes de VS Code, Cursor y otros.",
        description_en: "Open recent projects from VS Code, Cursor, and others.",
        glyph: "code",
        providers: &["projects"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DEVELOPMENT,
            keywords: "vscode visual studio code cursor windsurf proyectos projects editor recent",
            raycast: "visual-studio-code-recent-projects",
            source: "vermar-editors",
        }),
        core: false,
    },
    Tool {
        id: "colors",
        name: "Colores",
        name_en: "Colors",
        description: "Elige, guarda y convierte colores de la pantalla.",
        description_en: "Pick, save, and convert colors from your screen.",
        glyph: "eyedropper",
        providers: &["colors"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DESIGN,
            keywords: "color colores colors picker gotero eyedropper hex rgb hsl oklch lch p3 convertir convert nombre name diseño design",
            raycast: "color-picker",
            source: "vermar-colors",
        }),
        core: false,
    },
    Tool {
        id: "svgl",
        name: "SVG Logos",
        name_en: "SVG Logos",
        description: "Busca logos de marcas y copia su SVG.",
        description_en: "Search brand logos and copy their SVG.",
        glyph: "svgl",
        providers: &["svgl"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DESIGN,
            keywords: "logos svg marcas brands iconos icons svgl",
            raycast: "svgl",
            source: "vermar-svgl",
        }),
        core: false,
    },
    Tool {
        id: "google-fonts",
        name: "Google Fonts",
        name_en: "Google Fonts",
        description: "Explora las fuentes de Google y copia su código.",
        description_en: "Browse Google Fonts and copy their code.",
        glyph: "fonts",
        providers: &["google-fonts"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::DESIGN,
            keywords: "google fonts fuentes tipografia tipografías typography letras css link import web",
            raycast: "google-fonts",
            source: "vermar-fonts",
        }),
        core: false,
    },
    Tool {
        id: "spotify",
        name: "Spotify",
        name_en: "Spotify",
        description: "Controla la música, busca canciones y mira la letra.",
        description_en: "Control music, search songs, and view lyrics.",
        glyph: "music",
        providers: &["spotify"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::MEDIA,
            keywords: "spotify musica music canciones songs reproductor player lyrics",
            raycast: "spotify-player",
            source: "vermar-media",
        }),
        core: false,
    },
    Tool {
        id: "zoom",
        name: "Zoom",
        name_en: "Zoom",
        description: "Entra a tus reuniones con el enlace o el número.",
        description_en: "Join your meetings with a link or number.",
        glyph: "zoom",
        providers: &["zoom"],
        keys: &[],
        store: Some(StoreInfo {
            category: store::INTERNET,
            keywords: "zoom reunion reuniones videollamada meeting meetings video call join",
            raycast: "zoom",
            source: "vermar-zoom",
        }),
        core: false,
    },
    Tool {
        id: "notes",
        name: "Notas",
        name_en: "Notes",
        description: "Toma notas rápidas en una ventana flotante.",
        description_en: "Take quick notes in a floating window.",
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
    quick("zoom", "zoom:open", "video", &["zoom:"]),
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
    available(id)
        && (TOOLS.iter().any(|t| t.id == id && t.core)
            || !config.disabled_tools.iter().any(|t| t == id))
}

/// Las que ya funcionan en Linux. Las demás no se muestran en ninguna parte.
#[cfg(not(windows))]
const READY: &[&str] = &[
    "apps",
    "calc",
    "web",
    "snippets",
    "emoji",
    "translate",
    "svgl",
    "google-fonts",
    "notes",
];

/// ¿Funciona en este sistema?
pub fn available(id: &str) -> bool {
    #[cfg(windows)]
    let ready = {
        let _ = id;
        true
    };
    #[cfg(not(windows))]
    let ready = READY.contains(&id);
    ready
}

/// La herramienta instalada que ya hace lo de la extensión de Raycast `slug`.
pub fn replacement_of(config: &Config, slug: &str) -> Option<usize> {
    TOOLS.iter().position(|t| {
        t.store.as_ref().is_some_and(|s| s.raycast == slug) && is_active(config, t.id)
    })
}

/// Proveedores y comandos de lo apagado, para el motor.
pub fn disabled_sets(config: &Config) -> (HashSet<&'static str>, HashSet<String>) {
    let mut providers = HashSet::new();
    let mut keys = HashSet::new();
    for tool in TOOLS.iter().filter(|t| !is_active(config, t.id)) {
        providers.extend(tool.providers.iter().copied());
        keys.extend(tool.keys.iter().map(|k| k.to_string()));
    }
    // Las extensiones y la Tienda tampoco están todavía en Linux.
    #[cfg(not(windows))]
    providers.extend(["extensions", "store"]);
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
                assert!(
                    vermar_extensions::catalog::find(info.raycast).is_some(),
                    "{} no está en el catálogo",
                    info.raycast
                );
                let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
                assert!(root.join("crates").join(info.source).is_dir(), "no existe {}", info.source);
                // Con git, todas tienen fecha.
                if root.join(".git").exists() {
                    assert!(info.updated().is_some_and(|t| t > 1_700_000_000), "{} sin fecha", tool.id);
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn la_de_vermar_reemplaza_a_la_de_raycast_solo_si_esta_instalada() {
        let mut config = config::parse("").unwrap();
        let index = replacement_of(&config, "spotify-player").unwrap();
        assert_eq!(TOOLS[index].id, "spotify");
        assert_eq!(replacement_of(&config, "ruler"), None);
        config.disabled_tools = vec!["spotify".into()];
        assert_eq!(replacement_of(&config, "spotify-player"), None);
    }

    #[cfg(windows)]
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

    #[cfg(windows)]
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
    #[cfg(not(windows))]
    #[test]
    fn en_linux_solo_estan_las_listas() {
        let config = config::parse("").unwrap();
        assert!(READY.iter().all(|id| TOOLS.iter().any(|t| t.id == *id)));
        assert!(is_active(&config, "calc"));
        assert!(!is_active(&config, "spotify"));
        let (providers, _) = disabled_sets(&config);
        assert!(["spotify", "wm", "extensions", "store"].iter().all(|p| providers.contains(p)));
        assert!(!providers.contains("translate"));
    }
}
