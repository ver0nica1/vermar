//! Tipos comunes para Vermar.
//!
//! Cada función del launcher (apps, calculadora, comandos del sistema, búsqueda
//! web...) es un **proveedor**: un tipo que implementa el trait [`Provider`].
//! Un trait en Rust es parecido a una `interface` de Java: define qué métodos
//! debe tener un tipo, y el motor de búsqueda puede tratar a todos los
//! proveedores igual sin saber qué hay dentro de cada uno.

use std::borrow::Cow;

mod fuzzy;
pub mod i18n;
pub mod os;

pub use fuzzy::Fuzzy;
pub use i18n::{Lang, t};

/// Lo que pasa al presionar Enter (o elegir una acción con Ctrl+K) sobre un resultado.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Abre una ruta, URL, o destino `shell:` con el programa asociado de Windows.
    Open(String),
    /// Copia el texto al portapapeles.
    Copy(String),
    /// Copia el texto y lo pega en la ventana que estaba activa antes de abrir
    /// Vermar (portapapeles, snippets, emoji).
    Paste(String),
    /// Acción propia del proveedor; él sabe interpretar el número en `activate`.
    Custom(u32),
}

/// Ícono de un resultado.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Icon {
    #[default]
    None,
    /// El ícono que da Windows para un ítem del shell (p. ej. una app:
    /// `shell:AppsFolder\<id>`).
    Shell(String),
    /// El ícono de un archivo o carpeta. Los archivos comunes comparten el
    /// ícono de su tipo (todos los .pdf iguales), así la caché es pequeña.
    File { path: String, folder: bool },
    /// Ícono propio de Vermar por nombre (ver `crates/vermar-app/ui/icons`).
    Builtin(&'static str),
    /// Un texto como ícono (un emoji).
    Text(String),
    /// Una muestra de color: `0xRRGGBB`.
    Color(u32),
    /// Una imagen en disco (SVG o PNG) que se muestra tal cual, p. ej. un logo
    /// descargado. Si todavía no existe, se ve un ícono genérico.
    Image(String),
}

/// Estilo visual de una acción en el panel Ctrl+K (ícono, grupo de
/// separadores y si es destructiva/roja). Declararlo aquí evita adivinarlo
/// buscando palabras en el texto visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActionStyle {
    /// Nombre del ícono de `ActionIcon` en `common.slint` (vacío = se deduce de `Action`).
    pub icon: &'static str,
    /// Grupo para dibujar separadores entre bloques de acciones.
    pub group: u8,
    /// Se pinta en rojo (borrar, forzar cierre, desinstalar, cerrar/salir).
    pub destructive: bool,
    /// El tÃ­tulo de su grupo, encima de la primera acciÃ³n (vacÃ­o: solo la lÃ­nea).
    pub title: &'static str,
}

/// Un dato a la derecha de la fila, como los accesorios de Raycast: un Ã­cono,
/// un texto (o los dos), o una etiqueta de color.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Accessory {
    pub icon: Icon,
    pub round: bool,
    pub text: String,
    pub color: Option<u32>,
    /// Va dentro de una etiqueta.
    pub tag: bool,
    /// Lo que se lee al pasar el mouse.
    pub tooltip: String,
}

impl ActionStyle {
    pub const fn new(icon: &'static str, group: u8) -> Self {
        Self {
            icon,
            group,
            destructive: false,
            title: "",
        }
    }

    pub const fn icon(icon: &'static str) -> Self {
        Self {
            icon,
            group: 0,
            destructive: false,
            title: "",
        }
    }

    pub const fn danger(icon: &'static str, group: u8) -> Self {
        Self {
            icon,
            group,
            destructive: true,
            title: "",
        }
    }

    pub const fn is_default(self) -> bool {
        self.icon.is_empty() && self.group == 0 && !self.destructive
    }
}

/// Una acción secundaria con nombre (se ven en el panel de Ctrl+K).
#[derive(Debug, Clone)]
pub struct NamedAction {
    pub label: String,
    pub action: Action,
    /// Atajo de teclado ("Ctrl+Shift+L", "Ctrl+Right"…), o vacío.
    pub shortcut: &'static str,
    /// El submenú donde va ("Copiar como"), si va en uno.
    pub submenu: Option<Submenu>,
    /// Ícono, grupo y tono destructivo en el panel Ctrl+K.
    pub style: ActionStyle,
}

/// Un submenú del panel de Ctrl+K, como los de Raycast: se ve como una fila
/// más y al elegirlo se abre con sus acciones.
#[derive(Debug, Clone, PartialEq)]
pub struct Submenu {
    pub title: String,
    /// El atajo que lo abre, o vacío.
    pub shortcut: &'static str,
    /// Ícono y grupo del submenú (y por defecto de sus acciones).
    pub style: ActionStyle,
}

/// Un resultado que se muestra en la lista.
///
/// Usamos `String` (texto con dueño) en vez de `&str` (texto prestado) a
/// propósito: así el resultado no depende de que el proveedor siga vivo
/// ("ownership") y nos evitamos anotar lifetimes. Copiar unos pocos textos
/// cortos por búsqueda cuesta microsegundos.
#[derive(Debug, Clone)]
pub struct ResultItem {
    /// Identificador estable, usado para el ranking por uso (p. ej. `apps:Chrome`).
    pub key: String,
    pub title: String,
    pub subtitle: String,
    /// Etiqueta corta a la derecha ("App", "Comando", "Web"...).
    pub kind: &'static str,
    /// Relevancia: más alto = más arriba. Los proveedores usan la misma escala
    /// (ver las constantes `score::*`).
    pub score: u32,
    /// Acción principal (Enter).
    pub action: Action,
    /// Acciones adicionales (Ctrl+K).
    pub extra_actions: Vec<NamedAction>,
    /// Nombre de la acción principal en el panel Ctrl+K. Si es `None` se
    /// deduce de `action` ("Abrir", "Copiar", "Pegar"...).
    pub primary_label: Option<&'static str>,
    /// Estilo de la acción principal en el panel Ctrl+K.
    pub primary_style: ActionStyle,
    /// Título alternativo (el otro idioma) para el ranking de coincidencia
    /// exacta en búsquedas bilingües.
    pub alt_title: Option<Cow<'static, str>>,
    /// Es un comando de herramienta (sin depender del texto visible de `kind`).
    pub is_command: bool,
    /// Si cuenta para el ranking por uso. Se apaga en resultados efímeros
    /// (entradas del portapapeles, archivos) para no llenar `usage.toml`.
    pub track_usage: bool,
    pub icon: Icon,
    /// Índice del proveedor que lo creó; lo rellena el motor, no el proveedor.
    pub provider: usize,
    /// Título de la sección donde va ("Artistas", "Canciones"…). Si los
    /// resultados lo traen, la lista se parte en esas secciones.
    pub section: Cow<'static, str>,
    /// Texto gris a la derecha (p. ej. la duración de una canción).
    pub accessory: String,
    /// Píldora accesoria a la derecha (RAM/CPU, editor, estado…).
    pub badge: Option<Cow<'static, str>>,
    /// Tono de la píldora (`""`, `"accent"`, `"warn"`, `"green"`).
    pub badge_tone: &'static str,
    /// Ícono redondo (fotos de artistas, como en Raycast).
    pub round_icon: bool,
    /// Etiqueta a la derecha pintada de un color (`0xRRGGBB`), como las de
    /// Raycast (p. ej. el código en "Nombres de colores").
    pub tag: Option<(String, u32)>,
    /// Varios datos a la derecha (extensiones). Si hay, reemplazan a
    /// `accessory`, `tag` y al nÃºmero del atajo.
    pub accessories: Vec<Accessory>,
    /// Lo que va al lado del tÃ­tulo de la secciÃ³n, mÃ¡s claro.
    pub section_note: String,
    /// Texto atenuado (los renglones de la letra que ya pasaron).
    pub dim: bool,
    /// Un dato que se escribe antes de ejecutarlo, como los argumentos de
    /// Raycast: al elegirlo sale una casilla al lado de la búsqueda con este
    /// texto de ayuda («Volumen»). Enter lo ejecuta con
    /// [`Provider::run_argument`].
    pub argument: Option<&'static str>,
    /// Si `argument` acepta solo un porcentaje numérico (0–100, como Volumen).
    pub arg_numeric: bool,
    /// Varios datos antes de ejecutarlo (los comandos de extensiones). Llegan
    /// a [`Provider::run_argument`] en orden, separados por [`INPUT_BREAK`].
    pub inputs: Vec<Input>,
}

/// Lo que separa los datos de [`ResultItem::inputs`].
pub const INPUT_BREAK: char = '\u{1f}';

/// Un dato que se pide al lado de la búsqueda.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Input {
    /// El texto de ayuda de su casilla.
    pub hint: String,
    pub required: bool,
    pub secret: bool,
    /// Si solo se puede elegir de una lista, sus opciones.
    pub options: Vec<String>,
}

impl ResultItem {
    /// Crea un resultado con los campos mínimos; el resto con valores por defecto.
    pub fn new(key: impl Into<String>, title: impl Into<String>, action: Action) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            subtitle: String::new(),
            kind: "",
            score: 0,
            action,
            extra_actions: Vec::new(),
            primary_label: None,
            primary_style: ActionStyle::default(),
            alt_title: None,
            is_command: false,
            track_usage: true,
            icon: Icon::None,
            provider: 0,
            section: Cow::Borrowed(""),
            accessory: String::new(),
            badge: None,
            badge_tone: "",
            round_icon: false,
            dim: false,
            tag: None,
            accessories: Vec::new(),
            section_note: String::new(),
            argument: None,
            arg_numeric: false,
            inputs: Vec::new(),
        }
    }

    pub fn argument(mut self, hint: &'static str) -> Self {
        self.argument = Some(hint);
        self
    }

    /// Argumento numérico 0–100 (p. ej. el volumen de Spotify).
    pub fn numeric_argument(mut self, hint: &'static str) -> Self {
        self.argument = Some(hint);
        self.arg_numeric = true;
        self
    }

    pub fn alt_title(mut self, title: impl Into<Cow<'static, str>>) -> Self {
        self.alt_title = Some(title.into());
        self
    }

    /// Marca el resultado como comando y pone su etiqueta según el idioma activo.
    pub fn command(mut self) -> Self {
        self.is_command = true;
        self.kind = crate::i18n::t("Comando", "Command");
        self
    }

    pub fn primary_icon(mut self, icon: &'static str) -> Self {
        self.primary_style = ActionStyle::icon(icon);
        self
    }

    pub fn primary_style(mut self, style: ActionStyle) -> Self {
        self.primary_style = style;
        self
    }

    pub fn badge(mut self, text: impl Into<Cow<'static, str>>, tone: &'static str) -> Self {
        self.badge = Some(text.into());
        self.badge_tone = tone;
        self
    }

    pub fn section(mut self, section: impl Into<Cow<'static, str>>) -> Self {
        self.section = section.into();
        self
    }

    pub fn accessory(mut self, text: impl Into<String>) -> Self {
        self.accessory = text.into();
        self
    }

    pub fn tag(mut self, text: impl Into<String>, rgb: u32) -> Self {
        self.tag = Some((text.into(), rgb));
        self
    }

    pub fn dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    pub fn round_icon(mut self, round: bool) -> Self {
        self.round_icon = round;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }

    pub fn primary_label(mut self, label: &'static str) -> Self {
        self.primary_label = Some(label);
        self
    }

    /// No contar este resultado en el ranking por uso.
    pub fn no_usage(mut self) -> Self {
        self.track_usage = false;
        self
    }

    pub fn subtitle(mut self, s: impl Into<String>) -> Self {
        self.subtitle = s.into();
        self
    }

    pub fn kind(mut self, k: &'static str) -> Self {
        self.kind = k;
        self
    }

    pub fn score(mut self, s: u32) -> Self {
        self.score = s;
        self
    }

    pub fn extra_styled(
        mut self,
        label: impl Into<String>,
        action: Action,
        style: ActionStyle,
    ) -> Self {
        self.extra_actions.push(NamedAction {
            label: label.into(),
            action,
            shortcut: "",
            submenu: None,
            style,
        });
        self
    }

    /// Un submenú ("Copiar como" ›) con su estilo y sus acciones en orden
    /// (cada acción interna puede declarar su propio estilo o dejarlo vacío
    /// para heredar el del submenú).
    pub fn submenu_styled(
        mut self,
        title: impl Into<String>,
        shortcut: &'static str,
        submenu_style: ActionStyle,
        actions: impl IntoIterator<Item = (String, Action, ActionStyle)>,
    ) -> Self {
        let submenu = Submenu {
            title: title.into(),
            shortcut,
            style: submenu_style,
        };
        self.extra_actions.extend(
            actions
                .into_iter()
                .map(|(label, action, style)| NamedAction {
                    label,
                    action,
                    shortcut: "",
                    submenu: Some(submenu.clone()),
                    style,
                }),
        );
        self
    }

    pub fn extra_key_styled(
        mut self,
        label: impl Into<String>,
        action: Action,
        shortcut: &'static str,
        style: ActionStyle,
    ) -> Self {
        self.extra_actions.push(NamedAction {
            label: label.into(),
            action,
            shortcut,
            submenu: None,
            style,
        });
        self
    }
}

/// Modo con prefijo: si `raw` empieza con `prefix` y un espacio (`"cb "`,
/// `"cb hola"`), devuelve lo que va después, sin espacios (`""`, `"hola"`).
/// Ignora mayúsculas en el prefijo. Se le pasa [`Query::raw`], que conserva
/// el espacio final; sin el espacio no hay modo, así `s` sola sigue
/// buscando apps como "Spotify".
///
/// ```
/// assert_eq!(vermar_core::strip_prefix("cb hola", "cb"), Some("hola"));
/// assert_eq!(vermar_core::strip_prefix("cb", "cb"), None);
/// ```
pub fn strip_prefix<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    let head = raw.get(..prefix.len())?;
    let rest = raw.get(prefix.len()..)?;
    (head.eq_ignore_ascii_case(prefix) && rest.starts_with(' ')).then(|| rest.trim())
}

/// Escala común de relevancia para mezclar resultados de distintos proveedores.
pub mod score {
    /// Resultados "exactos" que deben ir primero (p. ej. el resultado de la calculadora).
    pub const TOP: u32 = 1_000_000;
    /// Base para coincidencias difusas; se le suma el puntaje del matcher.
    pub const FUZZY_BASE: u32 = 10_000;
    /// Sugerencias de relleno al final (p. ej. "Buscar en Google").
    pub const FALLBACK: u32 = 1;
}

/// Qué hacer con la ventana después de ejecutar una acción.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Listo: ocultar la ventana (lo normal).
    Hide,
    /// Dejar la ventana abierta mostrando un mensaje (p. ej. "Enter otra vez
    /// para confirmar").
    Message(String),
    /// Como `Message`, pero además vuelve a buscar (p. ej. después de cerrar
    /// una app, para que salga de la lista).
    Refresh(String),
    /// Como `Message`, pero de atención: no se hizo, o falta confirmar ("Enter
    /// otra vez para forzar el cierre"). Sale en amarillo.
    Warn(String),
    /// `Warn`, y además vuelve a buscar.
    WarnRefresh(String),
    /// Va en camino ("Agregando a…"): gira hasta que el proveedor avise cómo
    /// salió.
    Working(String),
    /// Ocultar la ventana y pegar (Ctrl+V) en la ventana anterior. El
    /// proveedor ya dejó lo que hay que pegar en el portapapeles.
    Paste,
    /// Reemplazar el texto de la barra de búsqueda (p. ej. el comando
    /// "Historial del portapapeles" escribe `cb `).
    SetQuery(String),
    /// Algo que hace la app y no el proveedor, por su nombre (p. ej. leer lo
    /// seleccionado en la ventana de antes, o abrir un formulario).
    App(&'static str),
    /// Preguntar antes de seguir con un diálogo en medio de la ventana (como
    /// "Apagar" en Raycast). Si se acepta, se llama a
    /// [`Provider::run_confirmed`] con el mismo resultado y acción.
    Confirm(Confirm),
}

/// El diálogo de [`Outcome::Confirm`].
#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    /// Título en negrita ("Apagar").
    pub title: String,
    /// La pregunta ("¿Seguro que quieres apagar el equipo?").
    pub message: String,
    /// Texto del botón que confirma ("Apagar"). Se pinta en rojo.
    pub button: String,
    /// Ícono propio de arriba (nombre de [`Icon::Builtin`]).
    pub icon: &'static str,
}

/// Lo que recibe cada proveedor al buscar.
///
/// El `'a` es un *lifetime*: le dice al compilador que `text` y `fuzzy` son
/// préstamos que solo valen durante la llamada a `query`. El proveedor puede
/// leerlos, pero no guardarlos para después (si necesita guardar el texto,
/// lo copia con `to_string()`).
pub struct Query<'a> {
    /// Texto tal como lo escribió el usuario (sin espacios al inicio/fin).
    pub text: &'a str,
    /// Igual que `text` pero conservando los espacios del final, para
    /// distinguir `"cb"` de `"cb "` (ver [`strip_prefix`]).
    pub raw: &'a str,
    /// Matcher difuso compartido, ya preparado con `text`.
    pub fuzzy: &'a mut Fuzzy,
}

/// La interfaz que implementa cada fuente de resultados.
///
/// `Send` significa "se puede mover a otro hilo"; lo pedimos para poder cargar
/// proveedores en segundo plano sin bloquear la ventana.
pub trait Provider: Send {
    /// Nombre corto para logs y configuración.
    fn name(&self) -> &'static str;

    /// Agrega a `out` los resultados para la consulta. Debe ser rápido (< 1 ms
    /// idealmente): se llama en cada tecla.
    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>);

    /// ¿Este proveedor se queda con la búsqueda? Si devuelve `true` (p. ej.
    /// la búsqueda empieza con su prefijo, como `cb `), solo se muestran sus
    /// resultados. Recibe [`Query::raw`].
    fn claims(&self, _raw: &str) -> bool {
        false
    }

    /// Comandos para la sección "Comandos" de la pantalla inicial (sistema,
    /// configuración, modos, scripts…), con su categoría como subtítulo
    /// ("Sistema", "Vermar"…).
    fn commands(&mut self, _out: &mut Vec<ResultItem>) {}

    /// ¿Sus comandos van en la sección "Comandos" de la pantalla inicial?
    /// Los que tienen muchos (p. ej. los 46 de Ventanas) dicen que no: se
    /// encuentran escribiendo, y siguen en Ajustes y con sus atajos.
    fn show_on_home(&self) -> bool {
        true
    }

    /// Todo lo que el proveedor sabe abrir, ya ordenado, para la lista
    /// completa de la pantalla inicial (p. ej. todas las apps, de la A a la
    /// Z). Por defecto, nada.
    fn listing(&mut self, _out: &mut Vec<ResultItem>) {}

    /// Vuelve a armar el resultado con la clave `key` (la que se guarda en el
    /// ranking por uso), para la sección "Sugerencias". `None` si no es de
    /// este proveedor o ya no existe. Por defecto lo busca entre sus comandos.
    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        let mut items = Vec::new();
        self.commands(&mut items);
        items.into_iter().find(|i| i.key == key)
    }

    /// Ejecuta una acción `Action::Custom` de este proveedor. Las acciones
    /// `Open` y `Copy` las ejecuta el motor, así que la mayoría de proveedores
    /// no necesita implementar esto.
    fn run_custom(&mut self, _item: &ResultItem, _id: u32) -> Result<Outcome, String> {
        Ok(Outcome::Hide)
    }

    /// Ejecuta un resultado que pide un dato ([`ResultItem::argument`]) con lo
    /// que se escribió en su casilla.
    fn run_argument(&mut self, item: &ResultItem, id: u32, _text: &str) -> Result<Outcome, String> {
        self.run_custom(item, id)
    }

    /// Se llama cuando el usuario acepta el diálogo de un
    /// [`Outcome::Confirm`] que devolvió [`Provider::run_custom`]: aquí se
    /// hace de verdad lo que se preguntó.
    fn run_confirmed(&mut self, _item: &ResultItem, _id: u32) -> Result<Outcome, String> {
        Ok(Outcome::Hide)
    }

    /// Se llama cada vez que se muestra la ventana. Útil para refrescar datos
    /// en segundo plano (p. ej. apps recién instaladas). Debe volver de inmediato.
    fn on_show(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefijos() {
        assert_eq!(strip_prefix("cb", "cb"), None);
        assert_eq!(strip_prefix("cb ", "cb"), Some(""));
        assert_eq!(strip_prefix("CB  hola ", "cb"), Some("hola"));
        assert_eq!(strip_prefix("cbx", "cb"), None);
        assert_eq!(strip_prefix("c", "cb"), None);
        assert_eq!(strip_prefix("añb", "cb"), None);
    }
}
