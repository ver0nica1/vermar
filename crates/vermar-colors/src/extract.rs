//! "Extraer colores de una imagen" (como "Extract Color from Selected Image"
//! de Raycast): los colores de la imagen elegida en el Explorador.
//!
//! La imagen elegida se le pregunta al Explorador (o al escritorio) y se lee
//! con WIC, el lector de imágenes de Windows: abre PNG, JPG, WebP, HEIC, GIF,
//! BMP, TIFF… sin sumar nada a Vermar. El cálculo es el de Raycast: los
//! colores se redondean de a 5 %, se cuentan, y se dejan los más usados que
//! no se parezcan entre sí.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IDispatch, IServiceProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IFolderView, IShellBrowser, IShellItemArray, IShellWindows, IWebBrowserApp,
    SID_STopLevelBrowser, SIGDN_FILESYSPATH, SVGIO_SELECTION, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClassNameW, GetForegroundWindow, IsIconic, IsWindowVisible,
};
use windows::core::{BOOL, HSTRING, Interface, w};

/// Cuántos colores se muestran como mucho (los mismos que Raycast).
const MAX_COLORS: usize = 40;
/// Qué tan distintos deben ser dos colores (0 a 1) para mostrar los dos.
const MIN_DISTANCE: f64 = 0.2;
/// Desde cuántos píxeles se achica la imagen antes de contar.
const BIG_IMAGE: u64 = 1_000_000;

/// En qué va la extracción.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Progress {
    /// Todavía no se pidió.
    #[default]
    Idle,
    Working,
    /// Los colores, del más usado al menos usado, y el nombre del archivo.
    Done {
        file: String,
        colors: Vec<u32>,
    },
    /// No hay ningún archivo elegido en el Explorador.
    NoSelection,
    /// El archivo elegido no es una imagen que Windows sepa abrir.
    NotAnImage {
        file: String,
    },
}

/// La extracción en curso, compartida con el hilo que la hace.
#[derive(Clone, Default)]
pub(crate) struct Extraction(Arc<Mutex<(u64, Progress)>>);

impl Extraction {
    pub fn get(&self) -> Progress {
        self.0.lock().map(|p| p.1.clone()).unwrap_or_default()
    }

    /// Olvida lo anterior: la próxima vez se vuelve a mirar el Explorador.
    pub fn reset(&self) {
        if let Ok(mut p) = self.0.lock() {
            *p = (p.0 + 1, Progress::Idle);
        }
    }

    /// Empieza, si no había empezado. `desktop`: la última ventana usada era
    /// el escritorio. `done` se llama (en otro hilo) al terminar.
    pub fn start(&self, desktop: bool, done: impl FnOnce() + Send + 'static) {
        let Ok(mut p) = self.0.lock() else { return };
        if p.1 != Progress::Idle {
            return;
        }
        p.1 = Progress::Working;
        let turn = p.0;
        drop(p);
        let shared = self.clone();
        let spawned = std::thread::Builder::new()
            .name("color-extract".into())
            .spawn(move || {
                let result = run(desktop);
                // Si mientras tanto se pidió otra, esta ya no sirve.
                if let Ok(mut p) = shared.0.lock()
                    && p.0 == turn
                {
                    p.1 = result;
                }
                done();
            });
        if spawned.is_err() {
            self.reset();
        }
    }
}

/// ¿La ventana de adelante es el escritorio? Se pregunta justo antes de que
/// el launcher tome el foco.
pub(crate) fn desktop_in_front() -> bool {
    // SAFETY: solo consulta la ventana de adelante.
    let class = class_of(unsafe { GetForegroundWindow() });
    class == "Progman" || class == "WorkerW"
}

fn class_of(hwnd: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: escribe en nuestro arreglo, que lleva su tamaño.
    let n = unsafe { GetClassNameW(hwnd, &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn run(desktop: bool) -> Progress {
    // SAFETY: COM se prende y se apaga en este mismo hilo, y los objetos que
    // se piden se sueltan dentro de cada función, antes de apagarlo.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result = match selected_files(desktop) {
        files if files.is_empty() => Progress::NoSelection,
        files => files
            .iter()
            .find_map(|f| {
                Some(Progress::Done {
                    file: file_name(f),
                    colors: colors_of(f)?,
                })
            })
            .unwrap_or_else(|| Progress::NotAnImage {
                file: file_name(&files[0]),
            }),
    };
    if com.is_ok() {
        // SAFETY: hace pareja con el CoInitializeEx de arriba.
        unsafe { CoUninitialize() };
    }
    result
}

/// Los archivos elegidos en la ventana del Explorador que está más adelante
/// (o en el escritorio, si se venía de ahí).
fn selected_files(desktop: bool) -> Vec<PathBuf> {
    // SAFETY: objetos COM del propio Explorador, usados y soltados aquí.
    unsafe {
        let Ok(shell) = CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_ALL)
        else {
            return Vec::new();
        };
        let from_desktop = || {
            let mut hwnd = 0;
            shell
                .FindWindowSW(
                    &VARIANT::from(0), // CSIDL_DESKTOP
                    &VARIANT::default(),
                    SWC_DESKTOP,
                    &mut hwnd,
                    SWFO_NEEDDISPATCH,
                )
                .ok()
                .and_then(|window| selection_of(&browser_of(&window)?))
                .unwrap_or_default()
        };
        if desktop {
            let files = from_desktop();
            if !files.is_empty() {
                return files;
            }
        }
        for front in explorer_windows() {
            // Con pestañas, todas comparten la ventana: vale la que se ve,
            // que es la primera de este tipo.
            let tab = FindWindowExW(Some(front), None, w!("ShellTabWindowClass"), None).ok();
            for i in 0..shell.Count().unwrap_or(0) {
                let Ok(window) = shell.Item(&VARIANT::from(i)) else {
                    continue;
                };
                let same = window
                    .cast::<IWebBrowserApp>()
                    .and_then(|b| b.HWND())
                    .is_ok_and(|h| h.0 == front.0 as isize);
                if !same {
                    continue;
                }
                let Some(browser) = browser_of(&window) else {
                    continue;
                };
                if tab.is_some() && browser.GetWindow().ok() != tab {
                    continue;
                }
                let files = selection_of(&browser).unwrap_or_default();
                if !files.is_empty() {
                    return files;
                }
            }
        }
        if desktop { Vec::new() } else { from_desktop() }
    }
}

/// Las ventanas del Explorador a la vista, de adelante hacia atrás.
fn explorer_windows() -> Vec<HWND> {
    /// Windows la llama con cada ventana, en ese orden.
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` es el Vec de abajo, vivo durante todo el recorrido;
        // lo demás solo consulta la ventana.
        unsafe {
            if IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
                && class_of(hwnd) == "CabinetWClass"
            {
                // Las de otro escritorio virtual existen, pero "tapadas".
                let mut cloaked = 0u32;
                let _ = DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED,
                    (&raw mut cloaked).cast(),
                    size_of::<u32>() as u32,
                );
                if cloaked == 0 {
                    (*(found.0 as *mut Vec<HWND>)).push(hwnd);
                }
            }
        }
        true.into()
    }
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: `found` vive más que la llamada, que es síncrona. No se usa
    // GetWindow: si una ventana se cierra mientras tanto, corta el recorrido.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
    found
}

unsafe fn browser_of(window: &IDispatch) -> Option<IShellBrowser> {
    // SAFETY: pregunta al objeto del Explorador por su navegador.
    unsafe {
        window
            .cast::<IServiceProvider>()
            .ok()?
            .QueryService(&SID_STopLevelBrowser)
            .ok()
    }
}

unsafe fn selection_of(browser: &IShellBrowser) -> Option<Vec<PathBuf>> {
    // SAFETY: consulta la vista activa; cada ruta la libera quien la pidió.
    unsafe {
        let view: IFolderView = browser.QueryActiveShellView().ok()?.cast().ok()?;
        let items: IShellItemArray = view.Items(SVGIO_SELECTION).ok()?;
        let mut files = Vec::new();
        for i in 0..items.GetCount().ok()? {
            // Sin ruta: no es un archivo (p. ej. "Este equipo").
            let Ok(path) = items
                .GetItemAt(i)
                .and_then(|f| f.GetDisplayName(SIGDN_FILESYSPATH))
            else {
                continue;
            };
            if let Ok(text) = path.to_string() {
                files.push(PathBuf::from(text));
            }
            CoTaskMemFree(Some(path.0.cast()));
        }
        Some(files)
    }
}

/// Los colores de una imagen, o `None` si no se puede abrir.
fn colors_of(path: &Path) -> Option<Vec<u32>> {
    if !path.is_file() {
        return None;
    }
    // SAFETY: WIC lee el archivo y copia los píxeles en nuestro arreglo, que
    // tiene justo el tamaño pedido.
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = wic
            .CreateDecoderFromFilename(
                &HSTRING::from(path),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?
            .GetFrame(0)
            .ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let mut source: IWICBitmapSource = frame.cast().ok()?;
        if u64::from(w) * u64::from(h) > BIG_IMAGE {
            let scale = (1000.0 / f64::from(w)).min(1000.0 / f64::from(h));
            if scale < 1.0 {
                w = ((f64::from(w) * scale) as u32).max(1);
                h = ((f64::from(h) * scale) as u32).max(1);
                let small = wic.CreateBitmapScaler().ok()?;
                small
                    .Initialize(&source, w, h, WICBitmapInterpolationModeFant)
                    .ok()?;
                source = small.cast().ok()?;
            }
        }
        let bgra = wic.CreateFormatConverter().ok()?;
        bgra.Initialize(
            &source,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        bgra.CopyPixels(std::ptr::null(), w * 4, &mut pixels).ok()?;
        Some(main_colors(&pixels, w as usize, h as usize))
    }
}

/// Los colores más usados que no se parecen entre sí, de una imagen BGRA.
fn main_colors(bgra: &[u8], w: usize, h: usize) -> Vec<u32> {
    // Con unas 100 muestras en el lado corto alcanza.
    let step = (w.min(h) / 100).max(1);
    let round = |v: u8| ((f64::from(v) / 255.0 * 20.0).round() / 20.0 * 255.0).round() as u32;
    let mut counts: HashMap<u32, u32> = HashMap::new();
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            let Some(&[b, g, r, a]) = bgra.get(i..i + 4) else {
                continue;
            };
            // El fondo transparente de un logo no es un color de la imagen.
            if a < 128 {
                continue;
            }
            *counts
                .entry(round(r) << 16 | round(g) << 8 | round(b))
                .or_default() += 1;
        }
    }
    let mut sorted: Vec<(u32, u32)> = counts.into_iter().collect();
    // Los empates, siempre en el mismo orden.
    sorted.sort_by_key(|&(rgb, n)| (std::cmp::Reverse(n), rgb));
    let mut chosen: Vec<u32> = Vec::new();
    for (rgb, _) in sorted {
        if chosen.len() == MAX_COLORS {
            break;
        }
        if chosen.iter().all(|c| distance(*c, rgb) >= MIN_DISTANCE) {
            chosen.push(rgb);
        }
    }
    chosen
}

/// Distancia entre dos colores, con cada canal de 0 a 1.
fn distance(a: u32, b: u32) -> f64 {
    [16, 8, 0]
        .map(|s| (f64::from(a >> s & 0xFF) - f64::from(b >> s & 0xFF)) / 255.0)
        .iter()
        .map(|d| d * d)
        .sum::<f64>()
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una imagen BGRA a partir de sus colores (`0xAARRGGBB`).
    fn image(pixels: &[u32]) -> Vec<u8> {
        pixels.iter().flat_map(|p| p.to_le_bytes()).collect()
    }

    #[test]
    fn los_mas_usados_primero_y_sin_parecidos() {
        // Tres rojos, dos azules, un rojo casi igual y un píxel transparente.
        let px = [
            0xFFFF0000, 0xFFFF0000, 0xFFFF0000, 0xFF0000FF, 0xFF0000FF, 0xFFF20000, 0x0000FF00,
            0xFF0000FF,
        ];
        assert_eq!(main_colors(&image(&px), 4, 2), [0x0000FF, 0xFF0000]);
    }

    #[test]
    fn lee_un_bmp_de_verdad() {
        // Un BMP de 2 × 1 (24 bits): un píxel rojo y uno verde.
        let mut bmp = Vec::new();
        bmp.extend(b"BM");
        bmp.extend(62u32.to_le_bytes());
        bmp.extend([0; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(2i32.to_le_bytes());
        bmp.extend(1i32.to_le_bytes());
        bmp.extend(1u16.to_le_bytes());
        bmp.extend(24u16.to_le_bytes());
        bmp.extend([0; 24]);
        bmp.extend([0, 0, 255, 0, 255, 0, 0, 0]);
        let dir = std::env::temp_dir().join(format!("vermar-extraer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("dos.bmp");
        std::fs::write(&file, bmp).unwrap();
        let text = dir.join("nota.txt");
        std::fs::write(&text, "hola").unwrap();
        // SAFETY: COM para este hilo de prueba.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        assert_eq!(colors_of(&file), Some(vec![0x00FF00, 0xFF0000]));
        assert_eq!(colors_of(&text), None);
        assert_eq!(colors_of(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Para probar a mano con algo elegido en el Explorador:
    /// `cargo test -p vermar-colors explorador -- --ignored --nocapture`
    #[test]
    #[ignore = "necesita el Explorador abierto con una imagen elegida"]
    fn explorador() {
        println!("{:?}", run(false));
    }
}
