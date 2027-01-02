//! Bloquear, suspender, apagar y vaciar la papelera, con las funciones de Windows.

use std::os::windows::process::CommandExt;
use std::process::Command;

use vermar_core::t;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOSOUND, SHEmptyRecycleBinW};

/// Hace lo que pide el comando `id` de `COMMANDS`.
pub fn run(id: u32) -> Result<(), String> {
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
