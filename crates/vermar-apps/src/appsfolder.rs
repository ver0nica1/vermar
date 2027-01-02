//! Lo que se le pide a Windows: la lista "Todas las apps", lo del sistema que
//! no está en ella, y abrir algo como administrador.

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

use crate::{App, Kind, is_useful};

/// Baja la prioridad de CPU y disco de este hilo, para no competir con la
/// interfaz ni con el gancho del teclado al arrancar el PC.
pub fn lower_priority() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    // SAFETY: solo cambia la prioridad de este mismo hilo.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

/// Abre `target` como administrador. `false` si no se pudo (o se canceló).
pub fn run_as_admin(target: &str) -> bool {
    // SAFETY: ShellExecuteW copia los textos. "runas" muestra el aviso UAC.
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

/// Recorre `shell:AppsFolder`. Corre en su propio hilo (COM se inicializa por hilo).
pub fn enumerate_apps() -> windows::core::Result<Vec<App>> {
    // SAFETY: protocolo COM estándar: inicializar, usar las interfaces y
    // liberar. Las interfaces de `windows` se liberan solas al salir de ámbito.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let folder: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut apps = Vec::new();
            loop {
                let mut batch = [None];
                let mut fetched = 0;
                if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                    break;
                }
                let Some(item) = batch[0].take() else { break };
                let (Some(name), Some(id)) = (
                    display_name(&item, SIGDN_NORMALDISPLAY),
                    display_name(&item, SIGDN_PARENTRELATIVEPARSING),
                ) else {
                    continue;
                };
                if is_useful(&name, &id) {
                    apps.push(App {
                        name,
                        id,
                        kind: Kind::Start,
                    });
                }
            }
            // Lo del sistema que no está en "Todas las apps" (si algo ya
            // está, como el Panel de control mismo, queda el de arriba).
            let mut system = system_items(
                "shell:::{21EC2020-3AEA-1069-A2DD-08002B30309D}",
                Kind::ControlPanel,
            );
            system.extend(system_items(
                "shell:Common Administrative Tools",
                Kind::Tool,
            ));
            system.extend(system_items("shell:Administrative Tools", Kind::Tool));
            for item in system {
                if !apps.iter().any(|a| a.name.eq_ignore_ascii_case(&item.name)) {
                    apps.push(item);
                }
            }
            Ok(apps)
        })();
        CoUninitialize();
        result
    }
}

/// Los elementos de una carpeta del shell (`source`, p. ej. `shell:…`), con
/// su nombre en el idioma de Windows y su ruta de shell completa para abrirlos.
/// Necesita COM iniciado en el hilo.
fn system_items(source: &str, kind: Kind) -> Vec<App> {
    let mut out = Vec::new();
    // SAFETY: COM ya está iniciado por quien llama; las interfaces se liberan
    // solas al salir de ámbito.
    unsafe {
        let Ok(folder) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(source), None)
        else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        loop {
            let mut batch = [None];
            let mut fetched = 0;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else { break };
            let (Some(name), Some(id)) = (
                display_name(&item, SIGDN_NORMALDISPLAY),
                display_name(&item, SIGDN_DESKTOPABSOLUTEPARSING),
            ) else {
                continue;
            };
            // Alguno viene sin nombre (solo su código `::{…}`).
            if name.starts_with("::") || name.trim().is_empty() || !is_useful(&name, &id) {
                continue;
            }
            out.push(App { name, id, kind });
        }
    }
    out
}

unsafe fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: GetDisplayName reserva el texto con CoTaskMemAlloc; lo copiamos
    // a un String y liberamos el original.
    unsafe {
        let p = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}
