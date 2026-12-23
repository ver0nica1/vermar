//! Comandos del sistema. Ninguno necesita permisos de administrador.
//!
//! También las páginas de Configuración de Windows (ver [`settings_pages`]).

pub mod settings_pages;
mod volume;

pub use settings_pages::SettingsPagesProvider;

use std::os::windows::process::CommandExt;
use std::process::Command;

use vermar_core::{
    Action, ActionStyle, Confirm, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOSOUND, SHEmptyRecycleBinW};

/// Cada comando: id, ícono, título, descripción, palabras clave y, si pide
/// confirmación, la pregunta del diálogo.
struct SysCommand {
    id: u32,
    icon: &'static str,
    action_icon: &'static str,
    title_es: &'static str,
    title_en: &'static str,
    subtitle_es: &'static str,
    subtitle_en: &'static str,
    keywords: &'static [&'static str],
    confirm: Option<(&'static str, &'static str)>,
}

const COMMANDS: &[SysCommand] = &[
    SysCommand {
        id: 0,
        icon: "lock",
        action_icon: "run",
        title_es: "Bloquear",
        title_en: "Lock",
        subtitle_es: "Bloquea la sesión (como Win+L)",
        subtitle_en: "Lock the session (like Win+L)",
        keywords: &["lock screen", "bloquear pantalla"],
        confirm: None,
    },
    SysCommand {
        id: 1,
        icon: "moon",
        action_icon: "run",
        title_es: "Suspender",
        title_en: "Sleep",
        subtitle_es: "Pone el equipo en suspensión",
        subtitle_en: "Put the PC to sleep",
        keywords: &["suspend", "dormir"],
        confirm: None,
    },
    SysCommand {
        id: 2,
        icon: "power",
        action_icon: "run",
        title_es: "Apagar",
        title_en: "Shut Down",
        subtitle_es: "Apaga el equipo",
        subtitle_en: "Shut down the PC",
        keywords: &["shutdown", "power off", "apagar equipo"],
        confirm: Some((
            "¿Seguro que quieres apagar el equipo?",
            "Are you sure you want to shut down the PC?",
        )),
    },
    SysCommand {
        id: 3,
        icon: "restart",
        action_icon: "restart",
        title_es: "Reiniciar",
        title_en: "Restart",
        subtitle_es: "Reinicia el equipo",
        subtitle_en: "Restart the PC",
        keywords: &["reboot"],
        confirm: Some((
            "¿Seguro que quieres reiniciar el equipo?",
            "Are you sure you want to restart the PC?",
        )),
    },
    SysCommand {
        id: 4,
        icon: "logout",
        action_icon: "logout",
        title_es: "Cerrar sesión",
        title_en: "Sign Out",
        subtitle_es: "Cierra la sesión de Windows",
        subtitle_en: "Sign out of Windows",
        keywords: &["log out", "logoff"],
        confirm: Some((
            "¿Seguro que quieres cerrar la sesión de Windows?",
            "Are you sure you want to sign out of Windows?",
        )),
    },
    SysCommand {
        id: 5,
        icon: "trash",
        action_icon: "trash",
        title_es: "Vaciar papelera",
        title_en: "Empty Recycle Bin",
        subtitle_es: "Elimina definitivamente lo que hay en la papelera",
        subtitle_en: "Permanently delete everything in the Recycle Bin",
        keywords: &["empty trash", "papelera de reciclaje"],
        confirm: Some((
            "¿Seguro que quieres vaciar la papelera? No se puede deshacer.",
            "Are you sure you want to empty the Recycle Bin? This cannot be undone.",
        )),
    },
    SysCommand {
        id: VOLUME_UP,
        icon: "vol-up",
        action_icon: "volume-up",
        title_es: "Subir volumen",
        title_en: "Volume Up",
        subtitle_es: "Sube el volumen del equipo",
        subtitle_en: "Increase system volume",
        keywords: &["mas volumen", "sonido", "sound"],
        confirm: None,
    },
    SysCommand {
        id: VOLUME_DOWN,
        icon: "vol-down",
        action_icon: "volume-down",
        title_es: "Bajar volumen",
        title_en: "Volume Down",
        subtitle_es: "Baja el volumen del equipo",
        subtitle_en: "Decrease system volume",
        keywords: &["menos volumen", "sonido", "sound"],
        confirm: None,
    },
    SysCommand {
        id: MUTE,
        icon: "vol-mute",
        action_icon: "volume",
        title_es: "Silenciar",
        title_en: "Mute",
        subtitle_es: "Silencia el equipo o lo vuelve a activar",
        subtitle_en: "Mute or unmute system audio",
        keywords: &["unmute", "silencio", "activar sonido", "volumen", "volume", "sound"],
        confirm: None,
    },
    // Sin el 0 %: para eso está "Silenciar" (y "volumen 0" también sirve).
    level_command(25, "Volumen al 25 %", "Set Volume to 25%"),
    level_command(50, "Volumen al 50 %", "Set Volume to 50%"),
    level_command(75, "Volumen al 75 %", "Set Volume to 75%"),
    level_command(100, "Volumen al 100 %", "Set Volume to 100%"),
];

const VOLUME_UP: u32 = 6;
const VOLUME_DOWN: u32 = 7;
const MUTE: u32 = 8;
/// Poner el volumen: este número más el porcentaje.
const VOLUME_SET: u32 = 100;

const fn level_command(level: u32, title_es: &'static str, title_en: &'static str) -> SysCommand {
    SysCommand {
        id: VOLUME_SET + level,
        icon: "vol",
        action_icon: "volume",
        title_es,
        title_en,
        subtitle_es: "Pone el volumen del equipo",
        subtitle_en: "Set system volume",
        keywords: &["set volume", "sonido", "sound"],
        confirm: None,
    }
}

#[derive(Default)]
pub struct SystemProvider;

fn command_item(cmd: &SysCommand) -> ResultItem {
    ResultItem::new(
        format!("system:{}", cmd.id),
        t(cmd.title_es, cmd.title_en),
        Action::Custom(cmd.id),
    )
    .alt_title(t(cmd.title_en, cmd.title_es))
    .icon(Icon::Builtin(cmd.icon))
    .kind(t("Comando", "Command"))
    .command()
    .primary_style(ActionStyle::new(cmd.action_icon, 0))
}

impl Provider for SystemProvider {
    fn name(&self) -> &'static str {
        "system"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if query.text.is_empty() {
            return; // no llenar la lista inicial con comandos
        }
        // "volumen 40": ese número, aunque no tenga comando.
        let level = volume::level_in(query.text);
        if let Some(level) = level {
            let now = match volume::get() {
                Ok((_, true)) => t("Ahora: silenciado", "Now: muted").to_string(),
                Ok((now, false)) if i18n::is_en() => format!("Now: {now}%"),
                Ok((now, false)) => format!("Ahora: {now} %"),
                Err(e) => e,
            };
            let id = VOLUME_SET + level;
            let title = if i18n::is_en() {
                format!("Set Volume to {level}%")
            } else {
                format!("Volumen al {level} %")
            };
            let item = ResultItem::new(format!("system:{id}"), title, Action::Custom(id));
            out.push(
                item.subtitle(now)
                    .icon(Icon::Builtin("vol"))
                    .kind(t("Sistema", "System"))
                    .primary_label(t("Poner", "Set"))
                    .primary_style(ActionStyle::new("volume", 0))
                    .no_usage()
                    .score(score::TOP - 1),
            );
        }
        for cmd in COMMANDS {
            if level.is_some_and(|l| cmd.id == VOLUME_SET + l) {
                continue; // ya está arriba
            }
            let haystacks = [cmd.title_es, cmd.title_en]
                .into_iter()
                .chain(cmd.keywords.iter().copied());
            if let Some(s) = query.fuzzy.best_score(haystacks) {
                out.push(
                    command_item(cmd)
                        .subtitle(t(cmd.subtitle_es, cmd.subtitle_en))
                        .score(score::FUZZY_BASE + s),
                );
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(
            COMMANDS
                .iter()
                .map(|c| command_item(c).subtitle(t("Sistema", "System"))),
        );
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        // El volumen no cierra la ventana: Enter otra vez sigue subiendo.
        let level = match id {
            VOLUME_UP => Some(volume::step(true)?),
            VOLUME_DOWN => Some(volume::step(false)?),
            MUTE => {
                let text = match volume::toggle_mute()? {
                    true => t("Sonido silenciado", "Sound muted"),
                    false => t("Sonido activado", "Sound unmuted"),
                };
                return Ok(Outcome::Message(text.into()));
            }
            VOLUME_SET.. => Some(volume::set(id - VOLUME_SET)?),
            _ => None,
        };
        if let Some(level) = level {
            // La lista se rehace: "Ahora: …" dice el nuevo.
            let msg = if i18n::is_en() {
                format!("Volume set to {level}%")
            } else {
                format!("Volumen al {level} %")
            };
            return Ok(Outcome::Refresh(msg));
        }
        let Some(cmd) = COMMANDS.iter().find(|c| c.id == id) else {
            return Ok(Outcome::Hide);
        };
        // Lo que no se puede deshacer pregunta antes, con un diálogo en medio
        // de la ventana (como "Shut Down" en Raycast).
        if let Some((msg_es, msg_en)) = cmd.confirm {
            let title = t(cmd.title_es, cmd.title_en);
            return Ok(Outcome::Confirm(Confirm {
                title: title.into(),
                message: t(msg_es, msg_en).into(),
                button: title.into(),
                icon: cmd.icon,
            }));
        }
        run(id).map(|_| Outcome::Hide)
    }

    fn run_confirmed(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        run(id).map(|_| Outcome::Hide)
    }
}

fn run(id: u32) -> Result<(), String> {
    // SAFETY: llamadas Win32 sin punteros; solo piden algo al sistema.
    unsafe {
        match id {
            0 => LockWorkStation().map_err(|e| e.to_string()),
            1 => {
                // false = suspender (no hibernar).
                if SetSuspendState(false, false, false) {
                    Ok(())
                } else {
                    Err(t("no se pudo suspender", "could not sleep").into())
                }
            }
            2 => shutdown(&["/s", "/t", "0"]),
            3 => shutdown(&["/r", "/t", "0"]),
            4 => shutdown(&["/l"]),
            5 => {
                // Ya se preguntó con el diálogo de Vermar: sin el de Windows.
                // Si la papelera ya está vacía devuelve error; lo ignoramos.
                let _ = SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOSOUND);
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Usa `shutdown.exe`, que ya maneja los privilegios necesarios.
fn shutdown(args: &[&str]) -> Result<(), String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("shutdown")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comandos_sin_repetir() {
        use vermar_core::Lang;
        let mut ids: Vec<u32> = COMMANDS.iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
        i18n::with_lang(Lang::Es, || {
            let item = command_item(&COMMANDS[0]);
            assert_eq!(item.title, "Bloquear");
            assert_eq!(item.alt_title.as_deref(), Some("Lock"));
            assert!(item.is_command);
        });
        i18n::with_lang(Lang::En, || {
            let item = command_item(&COMMANDS[0]);
            assert_eq!(item.title, "Lock");
            assert_eq!(item.alt_title.as_deref(), Some("Bloquear"));
            assert!(item.is_command);
        });
    }
}
