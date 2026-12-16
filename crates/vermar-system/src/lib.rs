//! Comandos del sistema. Ninguno necesita permisos de administrador.
//!
//! También las páginas de Configuración de Windows (ver [`settings_pages`]).

pub mod settings_pages;
mod volume;

pub use settings_pages::SettingsPagesProvider;

use std::os::windows::process::CommandExt;
use std::process::Command;

use vermar_core::{Action, Confirm, Icon, Outcome, Provider, Query, ResultItem, score};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOSOUND, SHEmptyRecycleBinW};

/// Cada comando: id, ícono, título, descripción, palabras clave y, si pide
/// confirmación, la pregunta del diálogo.
struct SysCommand {
    id: u32,
    icon: &'static str,
    title: &'static str,
    subtitle: &'static str,
    keywords: &'static [&'static str],
    confirm: Option<&'static str>,
}

const COMMANDS: &[SysCommand] = &[
    SysCommand {
        id: 0,
        icon: "lock",
        title: "Bloquear",
        subtitle: "Bloquea la sesión (como Win+L)",
        keywords: &["lock", "bloquear pantalla"],
        confirm: None,
    },
    SysCommand {
        id: 1,
        icon: "moon",
        title: "Suspender",
        subtitle: "Pone el equipo en suspensión",
        keywords: &["sleep", "dormir"],
        confirm: None,
    },
    SysCommand {
        id: 2,
        icon: "power",
        title: "Apagar",
        subtitle: "Apaga el equipo",
        keywords: &["shutdown", "apagar equipo"],
        confirm: Some("¿Seguro que quieres apagar el equipo?"),
    },
    SysCommand {
        id: 3,
        icon: "restart",
        title: "Reiniciar",
        subtitle: "Reinicia el equipo",
        keywords: &["restart", "reboot"],
        confirm: Some("¿Seguro que quieres reiniciar el equipo?"),
    },
    SysCommand {
        id: 4,
        icon: "logout",
        title: "Cerrar sesión",
        subtitle: "Cierra la sesión de Windows",
        keywords: &["log out", "sign out", "logoff"],
        confirm: Some("¿Seguro que quieres cerrar la sesión de Windows?"),
    },
    SysCommand {
        id: 5,
        icon: "trash",
        title: "Vaciar papelera",
        subtitle: "Elimina definitivamente lo que hay en la papelera",
        keywords: &["empty trash", "empty recycle bin", "papelera de reciclaje"],
        confirm: Some("¿Seguro que quieres vaciar la papelera? No se puede deshacer."),
    },
    SysCommand {
        id: VOLUME_UP,
        icon: "vol-up",
        title: "Subir volumen",
        subtitle: "Sube el volumen del equipo",
        keywords: &["volume up", "mas volumen", "sonido"],
        confirm: None,
    },
    SysCommand {
        id: VOLUME_DOWN,
        icon: "vol-down",
        title: "Bajar volumen",
        subtitle: "Baja el volumen del equipo",
        keywords: &["volume down", "menos volumen", "sonido"],
        confirm: None,
    },
    SysCommand {
        id: MUTE,
        icon: "vol-mute",
        title: "Silenciar",
        subtitle: "Silencia el equipo o lo vuelve a activar",
        keywords: &["mute", "unmute", "silencio", "activar sonido", "volumen"],
        confirm: None,
    },
    // Sin el 0 %: para eso está "Silenciar" (y "volumen 0" también sirve).
    level_command(25, "Volumen al 25 %"),
    level_command(50, "Volumen al 50 %"),
    level_command(75, "Volumen al 75 %"),
    level_command(100, "Volumen al 100 %"),
];

const VOLUME_UP: u32 = 6;
const VOLUME_DOWN: u32 = 7;
const MUTE: u32 = 8;
/// Poner el volumen: este número más el porcentaje.
const VOLUME_SET: u32 = 100;

const fn level_command(level: u32, title: &'static str) -> SysCommand {
    SysCommand {
        id: VOLUME_SET + level,
        icon: "vol",
        title,
        subtitle: "Pone el volumen del equipo",
        keywords: &["set volume", "sonido"],
        confirm: None,
    }
}

#[derive(Default)]
pub struct SystemProvider;

fn command_item(cmd: &SysCommand) -> ResultItem {
    ResultItem::new(
        format!("system:{}", cmd.id),
        cmd.title,
        Action::Custom(cmd.id),
    )
    .icon(Icon::Builtin(cmd.icon))
    .kind("Comando")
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
                Ok((_, true)) => "Ahora: silenciado".to_string(),
                Ok((now, false)) => format!("Ahora: {now} %"),
                Err(e) => e,
            };
            let id = VOLUME_SET + level;
            let title = format!("Volumen al {level} %");
            let item = ResultItem::new(format!("system:{id}"), title, Action::Custom(id));
            out.push(
                item.subtitle(now)
                    .icon(Icon::Builtin("vol"))
                    .kind("Sistema")
                    .primary_label("Poner")
                    .no_usage()
                    .score(score::TOP - 1),
            );
        }
        for cmd in COMMANDS {
            if level.is_some_and(|l| cmd.id == VOLUME_SET + l) {
                continue; // ya está arriba
            }
            let haystacks = std::iter::once(cmd.title).chain(cmd.keywords.iter().copied());
            if let Some(s) = query.fuzzy.best_score(haystacks) {
                out.push(
                    command_item(cmd)
                        .subtitle(cmd.subtitle)
                        .score(score::FUZZY_BASE + s),
                );
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(COMMANDS.iter().map(|c| command_item(c).subtitle("Sistema")));
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        // El volumen no cierra la ventana: Enter otra vez sigue subiendo.
        let level = match id {
            VOLUME_UP => Some(volume::step(true)?),
            VOLUME_DOWN => Some(volume::step(false)?),
            MUTE => {
                let text = match volume::toggle_mute()? {
                    true => "Sonido silenciado",
                    false => "Sonido activado",
                };
                return Ok(Outcome::Message(text.into()));
            }
            VOLUME_SET.. => Some(volume::set(id - VOLUME_SET)?),
            _ => None,
        };
        if let Some(level) = level {
            // La lista se rehace: "Ahora: …" dice el nuevo.
            return Ok(Outcome::Refresh(format!("Volumen al {level} %")));
        }
        let Some(cmd) = COMMANDS.iter().find(|c| c.id == id) else {
            return Ok(Outcome::Hide);
        };
        // Lo que no se puede deshacer pregunta antes, con un diálogo en medio
        // de la ventana (como "Shut Down" en Raycast).
        if let Some(message) = cmd.confirm {
            return Ok(Outcome::Confirm(Confirm {
                title: cmd.title.into(),
                message: message.into(),
                button: cmd.title.into(),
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
                    Err("no se pudo suspender".into())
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
        let mut ids: Vec<u32> = COMMANDS.iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
    }
}
