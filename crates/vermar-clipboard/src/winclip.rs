//! Acceso al portapapeles de Windows: leer, escribir y enterarse de cambios.

use std::cell::RefCell;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
    RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

/// Lo que hay en el portapapeles, si nos interesa guardarlo.
pub enum Content {
    Text(String),
    /// Imagen en formato DIB (un .bmp sin su cabecera de archivo).
    Image(Vec<u8>),
}

/// Cambia cada vez que alguien escribe en el portapapeles.
pub fn sequence_number() -> u32 {
    // SAFETY: solo lee un contador de Windows.
    unsafe { GetClipboardSequenceNumber() }
}

/// Abre el portapapeles reintentando: otra app puede tenerlo abierto un instante.
fn open() -> Result<(), String> {
    for _ in 0..10 {
        // SAFETY: abrir el portapapeles sin ventana dueña es válido.
        if unsafe { OpenClipboard(None) }.is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Err(vermar_core::t(
        "el portapapeles está ocupado por otra aplicación",
        "the clipboard is in use by another application",
    )
    .into())
}

/// Copia texto al portapapeles.
pub fn set_text(text: &str) -> Result<(), String> {
    // El portapapeles espera UTF-16 terminado en 0.
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    set_data(CF_UNICODETEXT.0 as u32, &bytes)
}

/// Copia un archivo, como «Copiar» en el Explorador.
pub fn set_file(path: &str) -> Result<(), String> {
    // Un DROPFILES (20 bytes: dónde empieza la lista, un punto y dos
    // banderas, la última «es UTF-16») y las rutas, con dos ceros al final.
    let mut bytes: Vec<u8> = Vec::with_capacity(20 + path.len() * 2 + 4);
    for value in [20u32, 0, 0, 0, 1] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(path.replace('/', "\\").encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes));
    set_data(CF_HDROP.0 as u32, &bytes)
}

/// Copia una imagen (DIB) al portapapeles. Windows genera solo los demás
/// formatos de imagen que pidan las apps.
pub fn set_image(dib: &[u8]) -> Result<(), String> {
    set_data(CF_DIB.0 as u32, dib)
}

fn set_data(format: u32, bytes: &[u8]) -> Result<(), String> {
    open()?;
    // SAFETY: protocolo documentado del portapapeles: reservar memoria global,
    // copiar y entregársela a Windows (que pasa a ser su dueño).
    let result = unsafe {
        (|| {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.to_string())?;
            let ptr = GlobalLock(mem) as *mut u8;
            if ptr.is_null() {
                return Err(vermar_core::t(
                    "no se pudo reservar memoria",
                    "couldn't allocate memory",
                )
                .to_string());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(mem);
            SetClipboardData(format, Some(HANDLE(mem.0))).map_err(|e| e.to_string())?;
            Ok(())
        })()
    };
    // SAFETY: lo abrimos arriba.
    let _ = unsafe { CloseClipboard() };
    result
}

/// Lee el contenido actual. Devuelve `None` si está vacío, es de un tipo que
/// no guardamos, es más grande que los límites, o la app que lo copió pidió
/// que no se guarde (gestores de contraseñas).
pub fn read(max_text_bytes: usize, max_image_bytes: usize) -> Option<Content> {
    open().ok()?;
    // SAFETY: el portapapeles está abierto durante todas las lecturas.
    let content = unsafe {
        if is_private() {
            None
        } else if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            read_global(CF_UNICODETEXT.0 as u32, max_text_bytes).map(|bytes| {
                let wide: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| u16::from_le_bytes(pair))
                    .take_while(|&c| c != 0)
                    .collect();
                Content::Text(String::from_utf16_lossy(&wide))
            })
        } else if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() {
            read_global(CF_DIB.0 as u32, max_image_bytes).map(Content::Image)
        } else {
            None
        }
    };
    // SAFETY: lo abrimos arriba.
    let _ = unsafe { CloseClipboard() };
    content
}

/// Lo que se puede pegar en una nota además del texto.
pub enum Pasted {
    /// Una imagen DIB (una captura, "Copiar imagen" del navegador).
    Image(Vec<u8>),
    /// Archivos copiados en el Explorador.
    Files(Vec<String>),
}

/// Para pegar en una nota: la imagen o los archivos del portapapeles. `None`
/// si hay texto (eso lo pega el campo de texto) o nada que sirva.
pub fn read_for_paste(max_image_bytes: usize) -> Option<Pasted> {
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    open().ok()?;
    // SAFETY: el portapapeles está abierto durante todas las lecturas; el
    // HDROP pertenece a Windows y solo se lee.
    let content = unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            None
        } else if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            GetClipboardData(CF_HDROP.0 as u32).ok().map(|handle| {
                let drop = HDROP(handle.0);
                let count = DragQueryFileW(drop, u32::MAX, None);
                let files = (0..count)
                    .filter_map(|i| {
                        let len = DragQueryFileW(drop, i, None) as usize;
                        let mut buf = vec![0u16; len + 1];
                        let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                        (got > 0).then(|| String::from_utf16_lossy(&buf[..got]))
                    })
                    .collect();
                Pasted::Files(files)
            })
        } else if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() {
            read_global(CF_DIB.0 as u32, max_image_bytes).map(Pasted::Image)
        } else {
            None
        }
    };
    // SAFETY: lo abrimos arriba.
    let _ = unsafe { CloseClipboard() };
    content
}

/// Copia los bytes de un formato del portapapeles (que debe estar abierto).
unsafe fn read_global(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
    // SAFETY: el que llama garantiza que el portapapeles está abierto; el
    // bloque de memoria pertenece a Windows y solo lo leemos mientras está bloqueado.
    unsafe {
        let handle = GetClipboardData(format).ok()?;
        let mem = HGLOBAL(handle.0);
        let size = GlobalSize(mem);
        if size == 0 || size > max_bytes {
            return None;
        }
        let ptr = GlobalLock(mem) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
        let _ = GlobalUnlock(mem);
        Some(bytes)
    }
}

/// ¿La app que copió pidió que esto no quede en historiales?
///
/// Los gestores de contraseñas (KeePass, 1Password, Bitwarden...) marcan sus
/// copias con estos formatos, los mismos que respeta el historial de Windows (Win+V).
unsafe fn is_private() -> bool {
    // SAFETY: registrar o consultar formatos es inofensivo; el portapapeles
    // está abierto (lo exige read_global).
    unsafe {
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("Clipboard Viewer Ignore"),
        ] {
            let format = RegisterClipboardFormatW(name);
            if format != 0 && IsClipboardFormatAvailable(format).is_ok() {
                return true;
            }
        }
        // "CanIncludeInClipboardHistory" = 0 significa "no guardar".
        let format = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if format != 0
            && IsClipboardFormatAvailable(format).is_ok()
            && let Some(bytes) = read_global(format, 64)
            && bytes.len() >= 4
        {
            return u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0;
        }
        false
    }
}

/// Nombre del ejecutable que puso lo que hay en el portapapeles (p. ej.
/// `KeePass.exe`), si Windows lo sabe.
pub fn owner_exe() -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::DataExchange::GetClipboardOwner;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    // SAFETY: solo consultas; el handle del proceso se cierra al final.
    unsafe {
        let owner = GetClipboardOwner().ok()?;
        let mut pid = 0u32;
        GetWindowThreadProcessId(owner, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 512];
        let mut len = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        ok.ok()?;
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        path.rsplit('\\').next().map(str::to_string)
    }
}

/// Ancho y alto de una imagen DIB, leídos de su cabecera BITMAPINFOHEADER.
pub fn dib_size(dib: &[u8]) -> Option<(u32, u32)> {
    let field = |at: usize| -> Option<i32> {
        Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?))
    };
    // La altura es negativa en imágenes guardadas "de arriba hacia abajo".
    Some((field(4)?.unsigned_abs(), field(8)?.unsigned_abs()))
}

type Listener = Box<dyn Fn()>;

thread_local! {
    // La función de la ventana es una función "suelta" (sin contexto), así
    // que el aviso vive aquí, en el hilo del monitor.
    static ON_CHANGE: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

/// Arranca un hilo que llama a `on_change` (en ese hilo) cada vez que alguien
/// copia algo. Usa una ventana invisible "solo para mensajes", que es lo que
/// pide Windows para avisar de cambios en el portapapeles.
pub fn spawn_monitor(on_change: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            ON_CHANGE.with(|c| *c.borrow_mut() = Some(Box::new(on_change)));
            // SAFETY: creación normal de una ventana de mensajes en este hilo,
            // que luego atiende sus mensajes con GetMessageW.
            unsafe {
                let Ok(module) = GetModuleHandleW(None) else {
                    return;
                };
                let class = w!("VermarClipboardMonitor");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: module.into(),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    PCWSTR::null(),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(module.into()),
                    None,
                ) else {
                    return;
                };
                if AddClipboardFormatListener(hwnd).is_err() {
                    return;
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    // Entrega el mensaje a `window_proc`.
                    DispatchMessageW(&msg);
                }
            }
        });
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        ON_CHANGE.with(|c| {
            if let Some(f) = &*c.borrow() {
                f();
            }
        });
        return LRESULT(0);
    }
    // SAFETY: el resto de mensajes los atiende Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
