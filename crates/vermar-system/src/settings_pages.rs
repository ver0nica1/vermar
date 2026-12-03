//! Las páginas de Configuración de Windows (como la extensión "Windows
//! Settings" de Raycast): escribir «bluetooth», «wifi», «pantalla» o
//! «actualizaciones» abre esa página directamente.
//!
//! Windows no da una lista de sus páginas: cada una se abre con su dirección
//! `ms-settings:…` (documentadas por Microsoft). Esta es la lista, con el
//! nombre que tienen en Windows en español, su nombre en inglés (para
//! encontrarlas igual) y la sección donde están.
//!
//! No salen en la pantalla inicial (son muchas): aparecen al escribir.

use vermar_core::{Action, Icon, Provider, Query, ResultItem, score};

/// El ícono de la app Configuración.
const SETTINGS_APP: &str = "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// (id, nombre, nombre en inglés, sección, dirección). El id va en la clave
/// (`winsettings:<id>`) que guardan los atajos y el uso: no se cambia.
pub const PAGES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "home",
        "Configuración de Windows",
        "Windows Settings",
        "Configuración",
        "ms-settings:",
    ),
    // Sistema
    (
        "display",
        "Pantalla",
        "Display",
        "Sistema",
        "ms-settings:display",
    ),
    (
        "nightlight",
        "Luz nocturna",
        "Night Light",
        "Sistema",
        "ms-settings:nightlight",
    ),
    (
        "graphics",
        "Gráficos",
        "Graphics",
        "Sistema",
        "ms-settings:display-advancedgraphics",
    ),
    ("sound", "Sonido", "Sound", "Sistema", "ms-settings:sound"),
    (
        "notifications",
        "Notificaciones",
        "Notifications",
        "Sistema",
        "ms-settings:notifications",
    ),
    (
        "quiethours",
        "No molestar",
        "Do Not Disturb Focus",
        "Sistema",
        "ms-settings:quiethours",
    ),
    (
        "power",
        "Energía y batería",
        "Power & Battery Sleep",
        "Sistema",
        "ms-settings:powersleep",
    ),
    (
        "batterysaver",
        "Ahorro de batería",
        "Battery Saver",
        "Sistema",
        "ms-settings:batterysaver",
    ),
    (
        "storage",
        "Almacenamiento",
        "Storage",
        "Sistema",
        "ms-settings:storagesense",
    ),
    (
        "nearby",
        "Uso compartido en proximidad",
        "Nearby Sharing",
        "Sistema",
        "ms-settings:crossdevice",
    ),
    (
        "multitasking",
        "Multitarea",
        "Multitasking Snap",
        "Sistema",
        "ms-settings:multitasking",
    ),
    (
        "activation",
        "Activación",
        "Activation",
        "Sistema",
        "ms-settings:activation",
    ),
    (
        "troubleshoot",
        "Solucionar problemas",
        "Troubleshoot",
        "Sistema",
        "ms-settings:troubleshoot",
    ),
    (
        "recovery",
        "Recuperación",
        "Recovery Reset",
        "Sistema",
        "ms-settings:recovery",
    ),
    (
        "project",
        "Proyectar en este equipo",
        "Projecting to This PC",
        "Sistema",
        "ms-settings:project",
    ),
    (
        "remotedesktop",
        "Escritorio remoto",
        "Remote Desktop",
        "Sistema",
        "ms-settings:remotedesktop",
    ),
    (
        "clipboard",
        "Portapapeles",
        "Clipboard",
        "Sistema",
        "ms-settings:clipboard",
    ),
    (
        "about",
        "Acerca de",
        "About System Info",
        "Sistema",
        "ms-settings:about",
    ),
    // Bluetooth y dispositivos
    (
        "bluetooth",
        "Bluetooth y dispositivos",
        "Bluetooth & Devices",
        "Bluetooth y dispositivos",
        "ms-settings:bluetooth",
    ),
    (
        "devices",
        "Dispositivos",
        "Devices",
        "Bluetooth y dispositivos",
        "ms-settings:connecteddevices",
    ),
    (
        "printers",
        "Impresoras y escáneres",
        "Printers & Scanners",
        "Bluetooth y dispositivos",
        "ms-settings:printers",
    ),
    (
        "mouse",
        "Mouse",
        "Mouse",
        "Bluetooth y dispositivos",
        "ms-settings:mousetouchpad",
    ),
    (
        "touchpad",
        "Panel táctil",
        "Touchpad",
        "Bluetooth y dispositivos",
        "ms-settings:devices-touchpad",
    ),
    (
        "typing",
        "Escritura",
        "Typing",
        "Bluetooth y dispositivos",
        "ms-settings:typing",
    ),
    (
        "pen",
        "Lápiz y Windows Ink",
        "Pen & Windows Ink",
        "Bluetooth y dispositivos",
        "ms-settings:pen",
    ),
    (
        "autoplay",
        "Reproducción automática",
        "AutoPlay",
        "Bluetooth y dispositivos",
        "ms-settings:autoplay",
    ),
    (
        "usb",
        "USB",
        "USB",
        "Bluetooth y dispositivos",
        "ms-settings:usb",
    ),
    (
        "camera",
        "Cámaras",
        "Cameras",
        "Bluetooth y dispositivos",
        "ms-settings:camera",
    ),
    (
        "mobiledevices",
        "Dispositivos móviles",
        "Mobile Devices Phone",
        "Bluetooth y dispositivos",
        "ms-settings:mobile-devices",
    ),
    // Red e Internet
    (
        "network",
        "Red e Internet",
        "Network & Internet",
        "Red e Internet",
        "ms-settings:network",
    ),
    (
        "wifi",
        "Wi-Fi",
        "WiFi Wireless",
        "Red e Internet",
        "ms-settings:network-wifi",
    ),
    (
        "ethernet",
        "Ethernet",
        "Ethernet",
        "Red e Internet",
        "ms-settings:network-ethernet",
    ),
    (
        "vpn",
        "VPN",
        "VPN",
        "Red e Internet",
        "ms-settings:network-vpn",
    ),
    (
        "hotspot",
        "Zona con cobertura inalámbrica móvil",
        "Mobile Hotspot",
        "Red e Internet",
        "ms-settings:network-mobilehotspot",
    ),
    (
        "airplane",
        "Modo avión",
        "Airplane Mode",
        "Red e Internet",
        "ms-settings:network-airplanemode",
    ),
    (
        "proxy",
        "Proxy",
        "Proxy",
        "Red e Internet",
        "ms-settings:network-proxy",
    ),
    (
        "networkadvanced",
        "Configuración de red avanzada",
        "Advanced Network Settings",
        "Red e Internet",
        "ms-settings:network-advancedsettings",
    ),
    (
        "datausage",
        "Uso de datos",
        "Data Usage",
        "Red e Internet",
        "ms-settings:datausage",
    ),
    // Personalización
    (
        "personalization",
        "Personalización",
        "Personalization",
        "Personalización",
        "ms-settings:personalization",
    ),
    (
        "background",
        "Fondo",
        "Background Wallpaper",
        "Personalización",
        "ms-settings:personalization-background",
    ),
    (
        "colors",
        "Colores",
        "Colors Dark Mode",
        "Personalización",
        "ms-settings:colors",
    ),
    (
        "themes",
        "Temas",
        "Themes",
        "Personalización",
        "ms-settings:themes",
    ),
    (
        "lockscreen",
        "Pantalla de bloqueo",
        "Lock Screen",
        "Personalización",
        "ms-settings:lockscreen",
    ),
    (
        "start",
        "Inicio",
        "Start Menu",
        "Personalización",
        "ms-settings:personalization-start",
    ),
    (
        "taskbar",
        "Barra de tareas",
        "Taskbar",
        "Personalización",
        "ms-settings:taskbar",
    ),
    (
        "fonts",
        "Fuentes",
        "Fonts",
        "Personalización",
        "ms-settings:fonts",
    ),
    (
        "textinput",
        "Entrada de texto",
        "Text Input Touch Keyboard",
        "Personalización",
        "ms-settings:personalization-textinput",
    ),
    (
        "deviceusage",
        "Uso del dispositivo",
        "Device Usage",
        "Personalización",
        "ms-settings:deviceusage",
    ),
    // Aplicaciones
    (
        "apps",
        "Aplicaciones instaladas",
        "Installed Apps Uninstall",
        "Aplicaciones",
        "ms-settings:appsfeatures",
    ),
    (
        "defaultapps",
        "Aplicaciones predeterminadas",
        "Default Apps",
        "Aplicaciones",
        "ms-settings:defaultapps",
    ),
    (
        "optionalfeatures",
        "Características opcionales",
        "Optional Features",
        "Aplicaciones",
        "ms-settings:optionalfeatures",
    ),
    (
        "startupapps",
        "Aplicaciones de arranque",
        "Startup Apps",
        "Aplicaciones",
        "ms-settings:startupapps",
    ),
    (
        "appsforwebsites",
        "Aplicaciones para sitios web",
        "Apps for Websites",
        "Aplicaciones",
        "ms-settings:appsforwebsites",
    ),
    (
        "advancedapps",
        "Configuración avanzada de aplicaciones",
        "Advanced App Settings",
        "Aplicaciones",
        "ms-settings:advanced-apps",
    ),
    (
        "videoplayback",
        "Reproducción de vídeo",
        "Video Playback",
        "Aplicaciones",
        "ms-settings:videoplayback",
    ),
    (
        "maps",
        "Mapas sin conexión",
        "Offline Maps",
        "Aplicaciones",
        "ms-settings:maps",
    ),
    // Cuentas
    (
        "yourinfo",
        "Tu información",
        "Your Info Account",
        "Cuentas",
        "ms-settings:yourinfo",
    ),
    (
        "signin",
        "Opciones de inicio de sesión",
        "Sign-in Options Password PIN",
        "Cuentas",
        "ms-settings:signinoptions",
    ),
    (
        "emailaccounts",
        "Correo electrónico y cuentas",
        "Email & Accounts",
        "Cuentas",
        "ms-settings:emailandaccounts",
    ),
    (
        "otherusers",
        "Otros usuarios",
        "Other Users",
        "Cuentas",
        "ms-settings:otherusers",
    ),
    (
        "family",
        "Familia",
        "Family",
        "Cuentas",
        "ms-settings:family-group",
    ),
    (
        "backup",
        "Copia de seguridad de Windows",
        "Windows Backup",
        "Cuentas",
        "ms-settings:backup",
    ),
    (
        "workplace",
        "Obtener acceso a trabajo o escuela",
        "Access Work or School",
        "Cuentas",
        "ms-settings:workplace",
    ),
    // Hora e idioma
    (
        "dateandtime",
        "Fecha y hora",
        "Date & Time",
        "Hora e idioma",
        "ms-settings:dateandtime",
    ),
    (
        "language",
        "Idioma y región",
        "Language & Region",
        "Hora e idioma",
        "ms-settings:regionlanguage",
    ),
    (
        "keyboard",
        "Teclado",
        "Keyboard Input",
        "Hora e idioma",
        "ms-settings:keyboard",
    ),
    (
        "speech",
        "Voz",
        "Speech",
        "Hora e idioma",
        "ms-settings:speech",
    ),
    // Juegos
    (
        "gamebar",
        "Xbox Game Bar",
        "Xbox Game Bar",
        "Juegos",
        "ms-settings:gaming-gamebar",
    ),
    (
        "captures",
        "Capturas",
        "Captures Recording",
        "Juegos",
        "ms-settings:gaming-gamedvr",
    ),
    (
        "gamemode",
        "Modo de juego",
        "Game Mode",
        "Juegos",
        "ms-settings:gaming-gamemode",
    ),
    // Accesibilidad
    (
        "textsize",
        "Tamaño del texto",
        "Text Size",
        "Accesibilidad",
        "ms-settings:easeofaccess-display",
    ),
    (
        "visualeffects",
        "Efectos visuales",
        "Visual Effects Animations Transparency",
        "Accesibilidad",
        "ms-settings:easeofaccess-visualeffects",
    ),
    (
        "mousepointer",
        "Puntero del mouse y entrada táctil",
        "Mouse Pointer Cursor",
        "Accesibilidad",
        "ms-settings:easeofaccess-mousepointer",
    ),
    (
        "magnifier",
        "Lupa",
        "Magnifier",
        "Accesibilidad",
        "ms-settings:easeofaccess-magnifier",
    ),
    (
        "colorfilters",
        "Filtros de color",
        "Color Filters",
        "Accesibilidad",
        "ms-settings:easeofaccess-colorfilter",
    ),
    (
        "contrast",
        "Temas de contraste",
        "Contrast Themes High Contrast",
        "Accesibilidad",
        "ms-settings:easeofaccess-highcontrast",
    ),
    (
        "narrator",
        "Narrador",
        "Narrator",
        "Accesibilidad",
        "ms-settings:easeofaccess-narrator",
    ),
    (
        "audioaccess",
        "Audio de accesibilidad",
        "Accessibility Audio Mono",
        "Accesibilidad",
        "ms-settings:easeofaccess-audio",
    ),
    (
        "captions",
        "Subtítulos",
        "Captions",
        "Accesibilidad",
        "ms-settings:easeofaccess-closedcaptioning",
    ),
    (
        "keyboardaccess",
        "Teclado de accesibilidad",
        "Accessibility Keyboard Sticky Keys",
        "Accesibilidad",
        "ms-settings:easeofaccess-keyboard",
    ),
    (
        "mouseaccess",
        "Mouse de accesibilidad",
        "Accessibility Mouse Keys",
        "Accesibilidad",
        "ms-settings:easeofaccess-mouse",
    ),
    // Privacidad y seguridad
    (
        "privacy",
        "Privacidad y seguridad",
        "Privacy & Security",
        "Privacidad y seguridad",
        "ms-settings:privacy",
    ),
    (
        "security",
        "Seguridad de Windows",
        "Windows Security Defender Antivirus",
        "Privacidad y seguridad",
        "ms-settings:windowsdefender",
    ),
    (
        "findmydevice",
        "Buscar mi dispositivo",
        "Find My Device",
        "Privacidad y seguridad",
        "ms-settings:findmydevice",
    ),
    (
        "developers",
        "Para programadores",
        "For Developers Developer Mode",
        "Privacidad y seguridad",
        "ms-settings:developers",
    ),
    (
        "location",
        "Ubicación",
        "Location",
        "Privacidad y seguridad",
        "ms-settings:privacy-location",
    ),
    (
        "webcam",
        "Permisos de la cámara",
        "Camera Permissions",
        "Privacidad y seguridad",
        "ms-settings:privacy-webcam",
    ),
    (
        "microphone",
        "Permisos del micrófono",
        "Microphone Permissions",
        "Privacidad y seguridad",
        "ms-settings:privacy-microphone",
    ),
    (
        "diagnostics",
        "Diagnóstico y comentarios",
        "Diagnostics & Feedback",
        "Privacidad y seguridad",
        "ms-settings:privacy-feedback",
    ),
    (
        "activityhistory",
        "Historial de actividades",
        "Activity History",
        "Privacidad y seguridad",
        "ms-settings:privacy-activityhistory",
    ),
    (
        "searchpermissions",
        "Permisos de búsqueda",
        "Search Permissions",
        "Privacidad y seguridad",
        "ms-settings:search-permissions",
    ),
    // Windows Update
    (
        "update",
        "Windows Update",
        "Windows Update Updates Actualizaciones",
        "Windows Update",
        "ms-settings:windowsupdate",
    ),
    (
        "updatehistory",
        "Historial de actualizaciones",
        "Update History",
        "Windows Update",
        "ms-settings:windowsupdate-history",
    ),
    (
        "updateoptions",
        "Opciones avanzadas de Windows Update",
        "Advanced Update Options",
        "Windows Update",
        "ms-settings:windowsupdate-options",
    ),
    (
        "insider",
        "Programa Windows Insider",
        "Windows Insider Program",
        "Windows Update",
        "ms-settings:windowsinsider",
    ),
    (
        "deliveryoptimization",
        "Optimización de distribución",
        "Delivery Optimization",
        "Windows Update",
        "ms-settings:delivery-optimization",
    ),
];

/// Las páginas de Configuración de Windows.
#[derive(Default)]
pub struct SettingsPagesProvider;

fn item(i: usize) -> ResultItem {
    let (id, title, _, section, uri) = PAGES[i];
    ResultItem::new(
        format!("winsettings:{id}"),
        title,
        Action::Open(uri.to_string()),
    )
    .subtitle(section)
    .kind("Configuración")
    .icon(Icon::Shell(SETTINGS_APP.to_string()))
}

impl Provider for SettingsPagesProvider {
    fn name(&self) -> &'static str {
        "winsettings"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        // Con una sola letra saldrían casi todas: desde dos.
        if query.text.chars().count() < 2 {
            return;
        }
        for (i, (_, title, english, _, _)) in PAGES.iter().enumerate() {
            if let Some(s) = query.fuzzy.best_score([*title, *english]) {
                out.push(item(i).score(score::FUZZY_BASE + s));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend((0..PAGES.len()).map(item));
    }

    fn show_on_home(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paginas_bien_armadas() {
        let mut ids: Vec<&str> = PAGES.iter().map(|p| p.0).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PAGES.len(), "ids repetidos");
        for (id, title, english, section, uri) in PAGES {
            assert!(uri.starts_with("ms-settings:"), "{id}");
            assert!(
                !title.is_empty() && !english.is_empty() && !section.is_empty(),
                "{id}"
            );
        }
        assert!(PAGES.iter().any(|p| p.1 == "Bluetooth y dispositivos"));
    }
}
