//! Motor de búsqueda: pregunta a todos los proveedores, mezcla y ordena.
//!
//! Con la barra vacía arma la pantalla inicial en dos secciones:
//! - **Sugerencias**: lo que más usas (frecuencia y recencia, de `usage.toml`).
//! - **Comandos**: los comandos de todos los proveedores (sistema, Vermar,
//!   modos, scripts), agrupados por proveedor.

use std::collections::{BTreeMap, HashMap, HashSet};

use vermar_core::{Action, ActionStyle, Fuzzy, Outcome, Provider, Query, ResultItem, i18n, score, t};

use crate::config::ItemConfig;

use crate::actions;
use crate::usage::Usage;

/// Máximo de resultados que se muestran; más que esto nadie los mira.
const MAX_RESULTS: usize = 50;
/// Lo mismo, en las vistas con secciones propias (y la Tienda).
const MAX_VIEW: usize = 2500;
/// Cuántas sugerencias se muestran con la barra vacía.
const MAX_SUGGESTIONS: usize = 6;

/// Títulos de las secciones de la pantalla inicial.
fn suggestions_title() -> &'static str {
    t("Sugerencias", "Suggestions")
}
fn commands_title() -> &'static str {
    t("Comandos", "Commands")
}
fn apps_title() -> &'static str {
    t("Aplicaciones", "Applications")
}

pub struct Engine {
    // `Box<dyn Provider>` = "un valor de cualquier tipo que implemente Provider".
    // Así podemos tener apps, calculadora, etc. en la misma lista.
    providers: Vec<Box<dyn Provider>>,
    fuzzy: Fuzzy,
    usage: Usage,
    results: Vec<ResultItem>,
    /// Secciones de la última búsqueda: (índice donde empieza, título).
    sections: Vec<(usize, &'static str)>,
    /// Proveedor que reclamó la última búsqueda (un modo como `cb `).
    claimant: Option<usize>,
    /// Claves de resultados ocultos (`hidden = true` en `[items]`).
    hidden: HashSet<String>,
    /// Alias en minúsculas → clave del resultado.
    aliases: HashMap<String, String>,
    /// Proveedores de herramientas apagadas en Ajustes (no responden).
    off_providers: HashSet<&'static str>,
    /// Comandos sueltos de herramientas apagadas (p. ej. las notas, que
    /// viven en el proveedor de Vermar).
    off_keys: HashSet<String>,
    /// Resultado y acción que esperan respuesta en el diálogo de
    /// confirmación (`Outcome::Confirm`).
    pending_confirm: Option<(ResultItem, u32)>,
}

impl Engine {
    pub fn new(providers: Vec<Box<dyn Provider>>, usage: Usage) -> Self {
        Self {
            providers,
            fuzzy: Fuzzy::new(),
            usage,
            results: Vec::new(),
            sections: Vec::new(),
            claimant: None,
            hidden: HashSet::new(),
            aliases: HashMap::new(),
            off_providers: HashSet::new(),
            off_keys: HashSet::new(),
            pending_confirm: None,
        }
    }

    /// Lo que se apagó en Ajustes: nombres de proveedores y claves de
    /// comandos que no deben aparecer.
    pub fn set_disabled(&mut self, providers: HashSet<&'static str>, keys: HashSet<String>) {
        self.off_providers = providers;
        self.off_keys = keys;
    }

    /// ¿Hay que esconder este resultado (oculto en Ajustes o apagado)?
    fn is_hidden(&self, key: &str) -> bool {
        self.hidden.contains(key) || self.off_keys.contains(key)
    }

    /// Aplica los ajustes por resultado de config.toml (ocultos y alias).
    pub fn set_item_settings(&mut self, items: &BTreeMap<String, ItemConfig>) {
        self.hidden = items
            .iter()
            .filter(|(_, i)| i.hidden)
            .map(|(k, _)| k.clone())
            .collect();
        self.aliases = items
            .iter()
            .filter(|(_, i)| !i.alias.trim().is_empty())
            .map(|(k, i)| (i.alias.trim().to_lowercase(), k.clone()))
            .collect();
    }

    /// Reemplaza el proveedor llamado `name` (p. ej. al cambiar los buscadores
    /// web en config.toml). Si no existía, lo agrega.
    pub fn replace_provider(&mut self, provider: Box<dyn Provider>) {
        match self
            .providers
            .iter()
            .position(|p| p.name() == provider.name())
        {
            Some(i) => self.providers[i] = provider,
            None => self.providers.push(provider),
        }
    }

    /// Todos los comandos de lo instalado (para la ventana de ajustes), con el
    /// nombre de su proveedor (para agruparlos por herramienta).
    pub fn all_commands_tagged(&mut self) -> Vec<(&'static str, ResultItem)> {
        let mut out = Vec::new();
        for provider in &mut self.providers {
            if self.off_providers.contains(provider.name()) {
                continue;
            }
            let name = provider.name();
            let mut commands = Vec::new();
            provider.commands(&mut commands);
            out.extend(
                commands
                    .into_iter()
                    .filter(|c| !self.off_keys.contains(&c.key))
                    .map(|c| (name, c)),
            );
        }
        out
    }

    /// Todos los comandos reales de la herramienta `tool_index` (aunque esté
    /// desinstalada), con sus títulos e íconos propios para la Tienda.
    pub fn tool_commands(&mut self, tool_index: usize) -> Vec<ResultItem> {
        let mut out = Vec::new();
        for provider in &mut self.providers {
            let name = provider.name();
            let mut commands = Vec::new();
            provider.commands(&mut commands);
            out.extend(
                commands
                    .into_iter()
                    .filter(|c| crate::tools::tool_of(name, &c.key) == Some(tool_index)),
            );
        }
        out
    }

    /// El resultado de clave `key`, aunque su herramienta esté apagada, y el
    /// nombre de esa herramienta (para los avisos de Ajustes).
    pub fn owner_of(&mut self, key: &str) -> Option<(ResultItem, Option<&'static str>)> {
        self.providers.iter_mut().find_map(|p| {
            let item = p.resolve(key)?;
            Some((item, crate::tools::tool_name_of(p.name(), key)))
        })
    }

    /// Quién se queda con lo que empieza por `prefix` y un espacio («f » son los
    /// archivos), sin contar los buscadores web: así no se le pone a uno de
    /// ellos un prefijo que ya abre otra cosa.
    pub fn mode_of(&self, prefix: &str) -> Option<&'static str> {
        let raw = format!("{prefix} x");
        let owner = self.providers.iter().find(|p| p.name() != "web" && p.claims(&raw))?;
        let title = crate::tools::tool_name_of(owner.name(), "");
        Some(title.unwrap_or_else(|| vermar_core::t("otra parte de Vermar", "another part of Vermar")))
    }

    /// Arma el resultado de clave `key` con el proveedor que lo conozca.
    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if self.off_keys.contains(key) {
            return None;
        }
        let off = &self.off_providers;
        self.providers.iter_mut().enumerate().find_map(|(i, p)| {
            if off.contains(p.name()) {
                return None;
            }
            p.resolve(key).map(|mut item| {
                item.provider = i;
                item
            })
        })
    }

    /// Busca `text` en todos los proveedores y devuelve los resultados ordenados.
    pub fn search(&mut self, text: &str) -> &[ResultItem] {
        let raw = text.trim_start();
        let text = raw.trim_end();
        self.results.clear();
        self.sections.clear();
        self.claimant = None;
        if text.is_empty() {
            self.home();
            return &self.results;
        }
        self.fuzzy.set_query(text);

        // Si un proveedor reclama la búsqueda (un prefijo como "cb "), solo él responde.
        let off = &self.off_providers;
        self.claimant = self
            .providers
            .iter()
            .position(|p| !off.contains(p.name()) && p.claims(raw));
        for (i, provider) in self.providers.iter_mut().enumerate() {
            if self.claimant.is_some_and(|c| c != i) || off.contains(provider.name()) {
                continue;
            }
            let start = self.results.len();
            let mut query = Query {
                text,
                raw,
                fuzzy: &mut self.fuzzy,
            };
            let before = crate::boottrace::doing(provider.name());
            provider.query(&mut query, &mut self.results);
            crate::boottrace::doing(before);
            for item in &mut self.results[start..] {
                item.provider = i;
            }
        }

        // Ocultos en los ajustes (o apagados): fuera.
        if !self.hidden.is_empty() || !self.off_keys.is_empty() {
            let (hidden, off) = (&self.hidden, &self.off_keys);
            self.results
                .retain(|r| !hidden.contains(&r.key) && !off.contains(&r.key));
        }
        // Alias: si lo escrito es exactamente un alias, ese resultado va primero.
        if let Some(key) = self.aliases.get(&text.to_lowercase()).cloned()
            && !self.hidden.contains(&key)
        {
            match self.results.iter_mut().find(|r| r.key == key) {
                Some(item) => item.score = score::TOP * 2,
                None => {
                    if let Some(mut item) = self.resolve(&key) {
                        item.score = score::TOP * 2;
                        self.results.push(item);
                    }
                }
            }
        }

        // Primero cuenta cómo coincide el nombre con lo escrito ("spo" →
        // lo que empieza con "spo" va antes que "Intel Driver & Support"):
        // ver `match_bonus`. El uso solo ordena dentro de cada grupo.
        let typed = i18n::fold(text.trim());
        for item in self.results.iter_mut() {
            if item.score >= score::FUZZY_BASE && item.score < score::TOP {
                let mut bonus = match_bonus(&i18n::fold(&item.title), &typed);
                if let Some(alt) = &item.alt_title {
                    bonus = bonus.max(match_bonus(&i18n::fold(alt), &typed));
                }
                item.score += bonus;
            }
        }
        // Ranking por uso: lo que más abres (y más recientemente) sube.
        for item in self.results.iter_mut().filter(|r| r.track_usage) {
            item.score += self.usage.boost(&item.key);
        }
        // Orden descendente por puntaje. `sort_by_key` es estable: con empate
        // se respeta el orden de los proveedores.
        self.results.sort_by_key(|r| std::cmp::Reverse(r.score));
        // Una vista con sus propias secciones (la letra, tu biblioteca…) se ve
        // completa. Las extensiones y la Tienda también.
        let view = self.claimant.is_some()
            && (self.results.iter().any(|r| !r.section.is_empty())
                || matches!(self.mode(), Some("extensions" | "store")));
        self.results
            .truncate(if view { MAX_VIEW } else { MAX_RESULTS });
        &self.results
    }

    /// Pantalla inicial: "Sugerencias", "Comandos" y todas las
    /// "Aplicaciones" de la A a la Z (como en Raycast, para recorrerlas con la
    /// rueda del mouse).
    fn home(&mut self) {
        // Sugerencias: las claves más usadas que algún proveedor todavía sabe
        // armar (una app desinstalada o un archivo borrado se saltan).
        for key in self.usage.top(MAX_SUGGESTIONS * 3) {
            if self.results.len() >= MAX_SUGGESTIONS {
                break;
            }
            if self.is_hidden(&key) {
                continue;
            }
            if let Some(item) = self.resolve(&key) {
                self.results.push(item);
            }
        }
        if !self.results.is_empty() {
            self.sections.push((0, suggestions_title()));
        }

        // Comandos de todos los proveedores, sin repetir las sugerencias.
        let start = self.results.len();
        let mut order: Vec<usize> = (0..self.providers.len()).collect();
        order.sort_by_key(|&i| home_rank(self.providers[i].name()));
        for i in order {
            let provider = &mut self.providers[i];
            if self.off_providers.contains(provider.name()) || !provider.show_on_home() {
                continue;
            }
            let mut commands = Vec::new();
            provider.commands(&mut commands);
            for mut item in commands {
                if !self.hidden.contains(&item.key)
                    && !self.off_keys.contains(&item.key)
                    && !self.results[..start].iter().any(|r| r.key == item.key)
                {
                    item.provider = i;
                    self.results.push(item);
                }
            }
        }
        if self.results.len() > start {
            self.sections.push((start, commands_title()));
        }

        // Todo lo que se puede abrir (las apps), sin repetir lo de arriba.
        let start = self.results.len();
        for (i, provider) in self.providers.iter_mut().enumerate() {
            if self.off_providers.contains(provider.name()) {
                continue;
            }
            let mut items = Vec::new();
            let before = crate::boottrace::doing(provider.name());
            provider.listing(&mut items);
            crate::boottrace::doing(before);
            for mut item in items {
                if !self.hidden.contains(&item.key)
                    && !self.off_keys.contains(&item.key)
                    && !self.results[..start].iter().any(|r| r.key == item.key)
                {
                    item.provider = i;
                    self.results.push(item);
                }
            }
        }
        if self.results.len() > start {
            self.sections.push((start, apps_title()));
        }
    }

    /// Resultados de la última búsqueda.
    pub fn results(&self) -> &[ResultItem] {
        &self.results
    }

    /// Secciones de la pantalla inicial: (índice donde empieza, título). Vacío
    /// al buscar (los resultados van en una sola lista).
    pub fn sections(&self) -> &[(usize, &'static str)] {
        &self.sections
    }

    /// Nombre del proveedor que tiene la búsqueda (p. ej. "clipboard"), si hay un modo activo.
    /// Nombre del proveedor que creó un resultado (`ResultItem::provider`).
    pub fn provider_name(&self, index: usize) -> Option<&'static str> {
        self.providers.get(index).map(|p| p.name())
    }

    pub fn mode(&self) -> Option<&'static str> {
        self.claimant
            .and_then(|i| self.providers.get(i))
            .map(|p| p.name())
    }

    /// Etiquetas del panel Ctrl+K para el resultado `index`.
    pub fn action_labels(&self, index: usize) -> Vec<String> {
        let Some(item) = self.results.get(index) else {
            return Vec::new();
        };
        let mut labels = vec![label_of(item).to_string()];
        labels.extend(item.extra_actions.iter().map(|a| a.label.clone()));
        labels
    }

    /// Los atajos de las acciones del resultado `index`, en el mismo orden
    /// que [`action_labels`](Self::action_labels) ("" si no tiene).
    pub fn action_shortcuts(&self, index: usize) -> Vec<&'static str> {
        let Some(item) = self.results.get(index) else {
            return Vec::new();
        };
        let mut keys = vec![""];
        keys.extend(item.extra_actions.iter().map(|a| a.shortcut));
        keys
    }

    /// El submenú de cada acción del resultado `index`, en el mismo orden que
    /// [`action_labels`](Self::action_labels).
    pub fn action_submenus(&self, index: usize) -> Vec<Option<vermar_core::Submenu>> {
        let Some(item) = self.results.get(index) else {
            return Vec::new();
        };
        let mut menus = vec![None];
        menus.extend(item.extra_actions.iter().map(|a| a.submenu.clone()));
        menus
    }

    /// Estilos visuales (ícono, grupo, destructivo) de cada acción del
    /// resultado `index`, en el mismo orden que [`action_labels`].
    pub fn action_styles(&self, index: usize) -> Vec<ActionStyle> {
        let Some(item) = self.results.get(index) else {
            return Vec::new();
        };
        let primary = if item.primary_style.is_default() {
            default_action_style(&item.action, 0)
        } else {
            item.primary_style
        };
        let mut styles = vec![primary];
        styles.extend(item.extra_actions.iter().enumerate().map(|(i, a)| {
            if a.style.is_default() && a.submenu.as_ref().is_none_or(|s| s.style.is_default()) {
                default_action_style(&a.action, i + 1)
            } else {
                a.style
            }
        }));
        styles
    }

    /// Avisa a los proveedores que la ventana se va a mostrar.
    pub fn on_show(&mut self) {
        for p in &mut self.providers {
            if !self.off_providers.contains(p.name()) {
                let before = crate::boottrace::doing(p.name());
                p.on_show();
                crate::boottrace::doing(before);
            }
        }
    }

    /// Claves `emoji:…` más usadas para la sección de recientes de la cuadrícula.
    pub fn recent_emoji_keys(&self, n: usize) -> Vec<String> {
        self.usage.top_prefixed("emoji:", n)
    }

    /// Claves más usadas que empiezan con `prefix` (p. ej. `svgl:`).
    pub fn recent_keys(&self, prefix: &str, n: usize) -> Vec<String> {
        self.usage.top_prefixed(prefix, n)
    }

    /// Registra uso de una clave (usado por la cuadrícula de emojis al pegar/copiar).
    pub fn record_usage(&mut self, key: &str) {
        self.usage.record(key);
        self.usage.record_tool(key);
    }

    /// Las herramientas usadas, de la que más a la que menos.
    pub fn top_tools(&self) -> Vec<String> {
        self.usage.top_tools().into_iter().map(Into::into).collect()
    }

    /// ¿Existe este comando y no está oculto?
    pub fn available(&mut self, key: &str) -> bool {
        !self.is_hidden(key) && self.resolve(key).is_some()
    }

    /// Ejecuta la acción `action` (0 = principal) del resultado `index`.
    pub fn activate(&mut self, index: usize, action: usize) -> Result<Outcome, String> {
        // Clonamos el resultado para soltar el préstamo de `self.results` antes
        // de pedir `&mut` al proveedor (Rust no deja tener ambos a la vez).
        let Some(item) = self.results.get(index).cloned() else {
            return Ok(Outcome::Hide);
        };
        self.execute(item, action)
    }

    /// Ejecuta el resultado `index` con lo que se escribió en su casilla.
    pub fn activate_with(&mut self, index: usize, text: &str) -> Result<Outcome, String> {
        let Some(item) = self.results.get(index).cloned() else {
            return Ok(Outcome::Hide);
        };
        let Action::Custom(id) = item.action else {
            return self.execute(item, 0);
        };
        self.pending_confirm = None;
        let outcome = match self.providers.get_mut(item.provider) {
            Some(p) => p.run_argument(&item, id, text)?,
            None => Outcome::Hide,
        };
        self.record_if_done(&item, &outcome);
        Ok(outcome)
    }

    /// Ejecuta la acción principal del resultado de clave `key` (atajos por
    /// resultado). Error si ya no existe (p. ej. una app desinstalada).
    pub fn run_key(&mut self, key: &str) -> Result<Outcome, String> {
        let item = self.resolve(key).ok_or_else(|| {
            if i18n::is_en() {
                format!("“{key}” is no longer available")
            } else {
                format!("«{key}» ya no está disponible")
            }
        })?;
        self.execute(item, 0)
    }

    fn execute(&mut self, item: ResultItem, action: usize) -> Result<Outcome, String> {
        let chosen = if action == 0 {
            item.action.clone()
        } else {
            match item.extra_actions.get(action - 1) {
                Some(a) => a.action.clone(),
                None => return Ok(Outcome::Hide),
            }
        };

        self.pending_confirm = None;
        let outcome = match chosen {
            Action::Open(target) => actions::open(&target).map(|_| Outcome::Hide),
            Action::Copy(text) => vermar_clipboard::set_text(&text).map(|_| Outcome::Hide),
            Action::Paste(text) => vermar_clipboard::set_text(&text).map(|_| Outcome::Paste),
            Action::Custom(id) => match self.providers.get_mut(item.provider) {
                Some(p) => {
                    let outcome = p.run_custom(&item, id);
                    if matches!(outcome, Ok(Outcome::Confirm(_))) {
                        self.pending_confirm = Some((item.clone(), id));
                    }
                    outcome
                }
                None => Ok(Outcome::Hide),
            },
        }?;
        self.record_if_done(&item, &outcome);
        Ok(outcome)
    }

    /// El usuario aceptó el diálogo de confirmación: ahora sí se ejecuta.
    pub fn confirm(&mut self) -> Result<Outcome, String> {
        let Some((item, id)) = self.pending_confirm.take() else {
            return Ok(Outcome::Hide);
        };
        let outcome = match self.providers.get_mut(item.provider) {
            Some(p) => p.run_confirmed(&item, id)?,
            None => Outcome::Hide,
        };
        self.record_if_done(&item, &outcome);
        Ok(outcome)
    }

    /// El usuario canceló el diálogo de confirmación.
    pub fn cancel_confirm(&mut self) {
        self.pending_confirm = None;
    }

    /// Solo cuenta como "uso" si de verdad se ejecutó.
    /// La calculadora depende de lo escrito: no sirve como sugerencia.
    fn record_if_done(&mut self, item: &ResultItem, outcome: &Outcome) {
        if !matches!(outcome, Outcome::Confirm(_)) {
            self.usage.record_tool(&item.key);
        }
        if item.track_usage
            && !item.key.starts_with("calc")
            && matches!(outcome, Outcome::Hide | Outcome::Paste)
        {
            self.usage.record(&item.key);
        }
    }
}

/// Cuánto sube un grupo de coincidencia sobre el siguiente: más que lo que
/// puede sumar el uso (30 usos × 15 = 450) más la coincidencia difusa.
const MATCH_STEP: u32 = 2_000;

/// Qué tan bien coincide el nombre (`title`) con lo escrito (`typed`), los
/// dos en minúsculas y sin tildes:
/// - 4: es igual ("notas" → Notas);
/// - 3: empieza con lo escrito ("spo" → Spotify), o cada palabra escrita es
///   el comienzo de una palabra del nombre y la primera coincide con la
///   primera ("vis stu" → Visual Studio Code);
/// - 2: cada palabra escrita es el comienzo de alguna palabra del nombre
///   ("code" → Visual Studio Code);
/// - 1: el nombre contiene lo escrito ("tify" → Spotify);
/// - 0: solo coincide salteando letras o por sus palabras clave.
fn match_tier(title: &str, typed: &str) -> u32 {
    let typed = typed.trim();
    if typed.is_empty() {
        return 0;
    }
    if title == typed {
        return 4;
    }
    if title.starts_with(typed) {
        return 3;
    }
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let tokens: Vec<&str> = typed.split_whitespace().collect();
    let all_prefix = tokens
        .iter()
        .all(|t| words.iter().any(|w| w.starts_with(t)));
    if all_prefix {
        let first = words.first().is_some_and(|w| w.starts_with(tokens[0]));
        return if first { 3 } else { 2 };
    }
    if title.contains(typed) {
        return 1;
    }
    0
}

/// Lo que suma la coincidencia del nombre: el grupo (ver [`match_tier`]) y,
/// dentro del grupo, un poco más a los nombres cortos ("Spotify" antes que
/// "Spotify: reproducir o pausar").
fn match_bonus(title: &str, typed: &str) -> u32 {
    let tier = match_tier(title, typed);
    if tier == 0 {
        return 0;
    }
    let (t, n) = (
        typed.chars().count() as u32,
        title.chars().count().max(1) as u32,
    );
    tier * MATCH_STEP + 200 * t.min(n) / n
}

/// El lugar de cada proveedor entre los "Comandos" de la pantalla inicial (los
/// que empatan quedan en el orden en que se cargan). Los del sistema van al
/// final: sin sugerencias todavía, la primera fila es la que abre Enter, y no
/// debe ser "Bloquear" ni "Apagar".
fn home_rank(provider: &str) -> u8 {
    match provider {
        "store" => 0,
        "emoji" => 1,
        "translate" => 2,
        "vermar" => 4,
        "system" => 5,
        _ => 3,
    }
}

fn default_action_style(action: &Action, index: usize) -> ActionStyle {
    let icon = match action {
        Action::Open(_) => "app",
        Action::Copy(_) | Action::Paste(_) => "clipboard",
        Action::Custom(_) => "run",
    };
    ActionStyle::new(icon, u8::from(index > 0))
}

/// Nombre de la acción principal ("Abrir", "Copiar"...).
pub fn label_of(item: &ResultItem) -> &'static str {
    item.primary_label.unwrap_or(match item.action {
        Action::Open(_) => t("Abrir", "Open"),
        Action::Copy(_) => t("Copiar", "Copy"),
        Action::Paste(_) => t("Pegar", "Paste"),
        Action::Custom(_) => t("Ejecutar", "Run"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grupos_de_coincidencia() {
        assert_eq!(match_tier("notas", "notas"), 4);
        assert_eq!(match_tier("spotify", "spo"), 3);
        assert_eq!(match_tier("spotify: reproducir o pausar", "spo"), 3);
        assert_eq!(match_tier("visual studio code", "vis stu"), 3);
        assert_eq!(match_tier("visual studio code", "code"), 2);
        assert_eq!(match_tier("spotify", "tify"), 1);
        assert_eq!(match_tier("intel driver & support assistant", "spo"), 0);
        assert_eq!(match_tier("elegir color", "spo"), 0);
    }

    #[test]
    fn lo_que_empieza_va_primero_aunque_se_use_menos() {
        let base = score::FUZZY_BASE;
        // "Notas" muy usada (450 de uso) y coincidiendo salteado contra
        // "Spotify" sin usar: Spotify va primero.
        let notas = base + 60 + match_bonus("notas", "spo") + 450;
        let spotify = base + 40 + match_bonus("spotify", "spo");
        assert!(spotify > notas);
        // Entre dos que empiezan igual, el nombre corto gana si se usan igual.
        assert!(match_bonus("spotify", "spo") > match_bonus("spotify: reproducir o pausar", "spo"));
    }

    #[test]
    fn al_inicio_lo_util_va_primero_y_el_sistema_al_final() {
        struct Named(&'static str);
        impl Provider for Named {
            fn name(&self) -> &'static str {
                self.0
            }
            fn query(&mut self, _query: &mut Query, _out: &mut Vec<ResultItem>) {}
            fn commands(&mut self, out: &mut Vec<ResultItem>) {
                out.push(ResultItem::new(self.0, self.0, Action::Custom(0)).command());
            }
        }
        let names = ["system", "vermar", "snippets", "emoji", "translate", "colors", "store"];
        let providers = names.map(|n| Box::new(Named(n)) as Box<dyn Provider>);
        let mut engine = Engine::new(providers.into(), Usage::load(None));
        let found = engine.search("");
        let keys: Vec<&str> = found.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys,
            ["store", "emoji", "translate", "snippets", "colors", "vermar", "system"]
        );
        // Cada fila sigue apuntando al proveedor que la ejecuta.
        for item in found {
            assert_eq!(names[item.provider], item.key);
        }
    }

    #[test]
    fn alt_title_empata_el_ranking_bilingue() {
        struct Stub;
        impl Provider for Stub {
            fn name(&self) -> &'static str {
                "stub"
            }
            fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
                if let Some(s) = query.fuzzy.best_score(["Bloquear", "Lock"]) {
                    out.push(
                        ResultItem::new("stub:lock", "Bloquear", Action::Custom(0))
                            .alt_title("Lock")
                            .score(score::FUZZY_BASE + s),
                    );
                }
                if let Some(s) = query.fuzzy.best_score(["Bloqueo largo"]) {
                    out.push(
                        ResultItem::new("stub:other", "Bloqueo largo", Action::Custom(1))
                            .score(score::FUZZY_BASE + s),
                    );
                }
            }
        }
        let mut engine = Engine::new(vec![Box::new(Stub)], Usage::load(None));
        let found = engine.search("lock");
        assert_eq!(found[0].key, "stub:lock");
        // Coincidencia exacta por `alt_title` debe obtener el bono máximo (tier 4).
        assert!(found[0].score >= score::FUZZY_BASE + 4 * MATCH_STEP);
    }
}
