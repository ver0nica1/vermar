//! Iniciar con Windows, como Raycast: una tarea programada que se dispara al
//! iniciar sesión (Programador de tareas → carpeta «Vermar»).
//!
//! Antes se usaba la lista `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`,
//! pero Windows la retrasa a propósito al encender el PC: espera a que el
//! escritorio termine de cargar y abre esos programas de a uno, con prioridad
//! baja, detrás de OneDrive, Steam, Teams… Vermar tardaba más de un minuto en
//! aparecer. La tarea al iniciar sesión no hace esa fila: arranca enseguida.
//!
//! No necesita permisos de administrador (la tarea es del propio usuario).
//! Si por algo no se puede crear la tarea, se usa la lista `Run` de antes.

use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, w};

const RUN_KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: windows::core::PCWSTR = w!("Vermar");

/// Carpeta y nombre de la tarea en el Programador de tareas.
const FOLDER: &str = "\\Vermar";
const TASK: &str = "Iniciar Vermar al iniciar sesión";

/// Último estado conocido (0 = desconocido, 1 = apagado, 2 = prendido).
/// Permite leerlo al instante desde la interfaz sin llamar al Programador de
/// tareas (COM/RPC) en cada tecla ni al abrir Vermar.
static CACHED: AtomicU8 = AtomicU8::new(0);

fn remember(on: bool) {
    CACHED.store(if on { 2 } else { 1 }, Ordering::Relaxed);
}

/// Estado inicial tomado de `config.toml` al arrancar, antes de consultar a
/// Windows en segundo plano.
pub fn seed_cache(wanted: Option<bool>) {
    if let Some(on) = wanted
        && CACHED.load(Ordering::Relaxed) == 0
    {
        remember(on);
    }
}

/// Estado en memoria (nunca toca COM ni el registro). Si todavía no se sabe,
/// supone `false` hasta que `sync` termine en segundo plano.
pub fn cached_enabled() -> bool {
    CACHED.load(Ordering::Relaxed) == 2
}

pub fn is_enabled() -> bool {
    let on = with_scheduler(|root| Ok(task(root).is_some())).unwrap_or(false) || run_value_exists();
    remember(on);
    on
}

/// Registra el ejecutable actual para que arranque al iniciar sesión.
pub fn enable() -> Result<(), String> {
    let exe = current_exe()?;
    let res = match with_scheduler(|root| register(root, &exe)) {
        Ok(()) => {
            // Ya no hace falta la entrada de antes (que es la lenta).
            delete_run_value();
            Ok(())
        }
        // Sin Programador de tareas (raro): la forma de antes, que funciona
        // igual, solo que más tarde.
        Err(_) => set_run_value(&exe),
    };
    if res.is_ok() {
        remember(true);
    }
    res
}

pub fn disable() -> Result<(), String> {
    let task_result = with_scheduler(|root| {
        let folder = folder(root, false).ok_or("no hay carpeta")?;
        // SAFETY: borra nuestra tarea; si no existe, solo devuelve un error.
        unsafe { folder.DeleteTask(&BSTR::from(TASK), 0) }.map_err(|e| e.to_string())
    });
    delete_run_value();
    if is_enabled() {
        return Err(task_result
            .err()
            .unwrap_or_else(|| "no se pudo quitar".into()));
    }
    remember(false);
    Ok(())
}

/// Al abrir Vermar: si "Iniciar con Windows" está activado, deja la tarea al
/// día. Pasa a la tarea a quien lo tenía con la lista `Run` (lo de antes) y,
/// si el `.exe` cambió de lugar, la apunta al nuevo (como hace Raycast).
/// Con `wanted` (lo que dice config.toml), además lo prende o lo apaga.
///
/// Habla con el Programador de tareas, que al encender el PC tarda: se llama
/// cuando Vermar ya está listo y fuera del hilo de la interfaz.
pub fn sync(wanted: Option<bool>) {
    update_task();
    let current = is_enabled();
    if let Some(on) = wanted
        && current != on
    {
        let _ = if on { enable() } else { disable() };
    }
}

fn update_task() {
    let Ok(exe) = current_exe() else {
        return;
    };
    let legacy = run_value_exists();
    let up_to_date = with_scheduler(|root| {
        let Some(task) = task(root) else {
            return Ok(None);
        };
        // SAFETY: lee la definición de nuestra propia tarea.
        let xml = unsafe { task.Xml() }.map_err(|e| e.to_string())?;
        Ok(Some(xml.to_string().contains(&escape(&exe))))
    });
    match up_to_date {
        // Activado con la tarea y apuntando a este .exe: nada que hacer
        // (salvo borrar una entrada vieja, si quedó).
        Ok(Some(true)) => {
            if legacy {
                delete_run_value();
            }
        }
        // La tarea apunta a otro lugar, o todavía se usa la lista `Run`.
        Ok(Some(false)) => {
            let _ = enable();
        }
        Ok(None) if legacy => {
            let _ = enable();
        }
        _ => {}
    }
}

fn current_exe() -> Result<String, String> {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

/// La definición de la tarea, como la de Raycast: al iniciar sesión este
/// usuario, sin límite de tiempo, aunque el portátil esté con batería, una
/// sola copia y con prioridad normal (la de las tareas por defecto es baja).
fn task_xml(exe: &str) -> String {
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(name)) => format!("{domain}\\{name}"),
        (_, Ok(name)) => name,
        _ => String::new(),
    };
    let user = escape(&user);
    let exe = escape(exe);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>Vermar</Author>
    <Description>Abre Vermar al iniciar sesión en Windows. Vermar la crea y la quita según «Iniciar con Windows» (en Configuración o en el ícono de la bandeja).</Description>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
    </Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <Priority>4</Priority>
  </Settings>
  <Triggers>
    <LogonTrigger>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Actions Context="Author">
    <Exec>
      <Command>"{exe}"</Command>
    </Exec>
  </Actions>
</Task>"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Abre el Programador de tareas (COM) y le pasa la carpeta raíz a `f`.
fn with_scheduler<T>(f: impl FnOnce(&ITaskFolder) -> Result<T, String>) -> Result<T, String> {
    // SAFETY: COM se inicia y se cierra en este mismo hilo. Si el hilo ya
    // tenía COM con otro modelo, se usa ese y no se cierra.
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            let empty = VARIANT::default();
            service
                .Connect(&empty, &empty, &empty, &empty)
                .map_err(|e| e.to_string())?;
            let root = service
                .GetFolder(&BSTR::from("\\"))
                .map_err(|e| e.to_string())?;
            f(&root)
        })();
        if initialized {
            CoUninitialize();
        }
        result
    }
}

/// La carpeta «Vermar» (con `create`, la crea si no existe).
fn folder(root: &ITaskFolder, create: bool) -> Option<ITaskFolder> {
    // SAFETY: consultas y creación de una carpeta nuestra.
    unsafe {
        root.GetFolder(&BSTR::from(FOLDER)).ok().or_else(|| {
            create
                .then(|| {
                    root.CreateFolder(&BSTR::from(FOLDER), &VARIANT::default())
                        .ok()
                })
                .flatten()
        })
    }
}

fn task(root: &ITaskFolder) -> Option<windows::Win32::System::TaskScheduler::IRegisteredTask> {
    let folder = folder(root, false)?;
    // SAFETY: busca nuestra tarea por nombre.
    unsafe { folder.GetTask(&BSTR::from(TASK)) }.ok()
}

fn register(root: &ITaskFolder, exe: &str) -> Result<(), String> {
    let folder = folder(root, true).ok_or("no se pudo crear la carpeta de la tarea")?;
    let empty = VARIANT::default();
    // SAFETY: registra (o reemplaza) nuestra tarea con la definición de arriba.
    unsafe {
        folder.RegisterTask(
            &BSTR::from(TASK),
            &BSTR::from(task_xml(exe)),
            TASK_CREATE_OR_UPDATE.0,
            &empty,
            &empty,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &empty,
        )
    }
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn run_value_exists() -> bool {
    // SAFETY: solo pregunta si el valor existe (sin leer su contenido).
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

fn set_run_value(exe: &str) -> Result<(), String> {
    let command = format!("\"{exe}\"");
    let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` vive durante la llamada y le pasamos su tamaño en bytes.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        )
    }
    .ok()
    .map_err(|e| e.to_string())
}

fn delete_run_value() {
    // SAFETY: borrar un valor que no existe solo devuelve un error.
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE) };
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_tarea_apunta_al_exe_y_escapa_la_ruta() {
        let xml = task_xml(r"C:\Apps & Cosas\vermar.exe");
        assert!(xml.contains(r#"<Command>"C:\Apps &amp; Cosas\vermar.exe"</Command>"#));
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<Priority>4</Priority>"));
        assert!(xml.contains(&escape(r"C:\Apps & Cosas\vermar.exe")));
    }

    #[test]
    fn la_cache_se_siembra_una_sola_vez() {
        CACHED.store(0, Ordering::Relaxed);
        assert!(!cached_enabled());
        seed_cache(Some(true));
        assert!(cached_enabled());
        // No pisa un estado ya conocido.
        seed_cache(Some(false));
        assert!(cached_enabled());
        remember(false);
        assert!(!cached_enabled());
    }
}
