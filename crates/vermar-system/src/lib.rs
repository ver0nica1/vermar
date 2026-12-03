//! Comandos del sistema. Ninguno necesita permisos de administrador.
//!
//! También las páginas de Configuración de Windows (ver [`settings_pages`]).

pub mod settings_pages;

pub use settings_pages::SettingsPagesProvider;

use std::os::windows::process::CommandExt;
use std::process::Command;

use vermar_core::{Action, Confirm, Icon, Outcome, Provider, Query, ResultItem, score};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOSOUND, SHEmptyRecycleBinW};

/// Cada comando: id, título, descripción, palabras clave y, si pide
/// confirmación, la pregunta del diálogo.
struct SysCommand {
    id: u32,
    title: &'static str,
    subtitle: &'static str,
    keywords: &'static [&'static str],
    confirm: Option<&'static str>,
}

const COMMANDS: &[SysCommand] = &[
    SysCommand {
        id: 0,
        title: "Bloquear",
        subtitle: "Bloquea la sesión (como Win+L)",
        keywords: &["lock", "bloquear pantalla"],
        confirm: None,
    },
    SysCommand {
        id: 1,
        title: "Suspender",
        subtitle: "Pone el equipo en suspensión",
        keywords: &["sleep", "dormir"],
        confirm: None,
    },
    SysCommand {
        id: 2,
        title: "Apagar",
        subtitle: "Apaga el equipo",
        keywords: &["shutdown", "apagar equipo"],
        confirm: Some("¿Seguro que quieres apagar el equipo?"),
    },
    SysCommand {
        id: 3,
        title: "Reiniciar",
        subtitle: "Reinicia el equipo",
        keywords: &["restart", "reboot"],
        confirm: Some("¿Seguro que quieres reiniciar el equipo?"),
    },
    SysCommand {
        id: 4,
        title: "Cerrar sesión",
        subtitle: "Cierra la sesión de Windows",
        keywords: &["log out", "sign out", "logoff"],
        confirm: Some("¿Seguro que quieres cerrar la sesión de Windows?"),
    },
    SysCommand {
        id: 5,
        title: "Vaciar papelera",
        subtitle: "Elimina definitivamente lo que hay en la papelera",
        keywords: &["empty trash", "empty recycle bin", "papelera de reciclaje"],
        confirm: Some("¿Seguro que quieres vaciar la papelera? No se puede deshacer."),
    },
];

#[derive(Default)]
pub struct SystemProvider;

/// El ícono propio de cada comando.
fn command_icon(cmd: &SysCommand) -> &'static str {
    ["lock", "moon", "power", "restart", "logout", "trash"]
        .get(cmd.id as usize)
        .copied()
        .unwrap_or("power")
}

fn command_item(cmd: &SysCommand) -> ResultItem {
    ResultItem::new(
        format!("system:{}", cmd.id),
        cmd.title,
        Action::Custom(cmd.id),
    )
    .icon(Icon::Builtin(command_icon(cmd)))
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
        for cmd in COMMANDS {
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
                icon: command_icon(cmd),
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
