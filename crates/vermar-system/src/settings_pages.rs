//! Las páginas de Configuración de Windows (como la extensión "Windows
//! Settings" de Raycast): escribir «bluetooth», «wifi», «pantalla» o
//! «actualizaciones» abre esa página directamente.
//!
//! Windows no da una lista de sus páginas: cada una se abre con su dirección
//! `ms-settings:…` (documentadas por Microsoft). Esta es la lista, con el
//! nombre que tienen en Windows en español e inglés y la sección donde están.
//!
//! No salen en la pantalla inicial (son muchas): aparecen al escribir.

use vermar_core::{Action, ActionStyle, Icon, Provider, Query, ResultItem, score, t};

/// El ícono de la app Configuración.
const SETTINGS_APP: &str = "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// Sección de Configuración de Windows donde vive cada página.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Settings,
    System,
    Bluetooth,
    Network,
    Personalization,
    Apps,
    Accounts,
    TimeLanguage,
    Gaming,
    Accessibility,
    Privacy,
    WindowsUpdate,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Section::Settings => t("Configuración", "Settings"),
            Section::System => t("Sistema", "System"),
            Section::Bluetooth => t("Bluetooth y dispositivos", "Bluetooth & devices"),
            Section::Network => t("Red e Internet", "Network & internet"),
            Section::Personalization => t("Personalización", "Personalization"),
            Section::Apps => t("Aplicaciones", "Apps"),
            Section::Accounts => t("Cuentas", "Accounts"),
            Section::TimeLanguage => t("Hora e idioma", "Time & language"),
            Section::Gaming => t("Juegos", "Gaming"),
            Section::Accessibility => t("Accesibilidad", "Accessibility"),
            Section::Privacy => t("Privacidad y seguridad", "Privacy & security"),
            Section::WindowsUpdate => "Windows Update",
        }
    }
}

/// Página de Configuración de Windows. El `id` va en la clave
/// (`winsettings:<id>`) que guardan los atajos y el uso: no se cambia.
pub struct SettingsPage {
    pub id: &'static str,
    pub title_es: &'static str,
    pub title_en: &'static str,
    pub keywords: &'static str,
    pub section: Section,
    pub uri: &'static str,
}

const fn page(
    id: &'static str,
    title_es: &'static str,
    title_en: &'static str,
    keywords: &'static str,
    section: Section,
    uri: &'static str,
) -> SettingsPage {
    SettingsPage {
        id,
        title_es,
        title_en,
        keywords,
        section,
        uri,
    }
}

pub const PAGES: &[SettingsPage] = &[
    page(
        "home",
        "Configuración de Windows",
        "Windows Settings",
        "",
        Section::Settings,
        "ms-settings:",
    ),
    // Sistema
    page(
        "display",
        "Pantalla",
        "Display",
        "",
        Section::System,
        "ms-settings:display",
    ),
    page(
        "nightlight",
        "Luz nocturna",
        "Night Light",
        "",
        Section::System,
        "ms-settings:nightlight",
    ),
    page(
        "graphics",
        "Gráficos",
        "Graphics",
        "",
        Section::System,
        "ms-settings:display-advancedgraphics",
    ),
    page(
        "sound",
        "Sonido",
        "Sound",
        "",
        Section::System,
        "ms-settings:sound",
    ),
    page(
        "notifications",
        "Notificaciones",
        "Notifications",
        "",
        Section::System,
        "ms-settings:notifications",
    ),
    page(
        "quiethours",
        "No molestar",
        "Do Not Disturb",
        "Focus",
        Section::System,
        "ms-settings:quiethours",
    ),
    page(
        "power",
        "Energía y batería",
        "Power & Battery",
        "Sleep",
        Section::System,
        "ms-settings:powersleep",
    ),
    page(
        "batterysaver",
        "Ahorro de batería",
        "Battery Saver",
        "",
        Section::System,
        "ms-settings:batterysaver",
    ),
    page(
        "storage",
        "Almacenamiento",
        "Storage",
        "",
        Section::System,
        "ms-settings:storagesense",
    ),
    page(
        "nearby",
        "Uso compartido en proximidad",
        "Nearby Sharing",
        "",
        Section::System,
        "ms-settings:crossdevice",
    ),
    page(
        "multitasking",
        "Multitarea",
        "Multitasking",
        "Snap",
        Section::System,
        "ms-settings:multitasking",
    ),
    page(
        "activation",
        "Activación",
        "Activation",
        "",
        Section::System,
        "ms-settings:activation",
    ),
    page(
        "troubleshoot",
        "Solucionar problemas",
        "Troubleshoot",
        "",
        Section::System,
        "ms-settings:troubleshoot",
    ),
    page(
        "recovery",
        "Recuperación",
        "Recovery",
        "Reset",
        Section::System,
        "ms-settings:recovery",
    ),
    page(
        "project",
        "Proyectar en este equipo",
        "Projecting to This PC",
        "",
        Section::System,
        "ms-settings:project",
    ),
    page(
        "remotedesktop",
        "Escritorio remoto",
        "Remote Desktop",
        "",
        Section::System,
        "ms-settings:remotedesktop",
    ),
    page(
        "clipboard",
        "Portapapeles",
        "Clipboard",
        "",
        Section::System,
        "ms-settings:clipboard",
    ),
    page(
        "about",
        "Acerca de",
        "About",
        "System Info",
        Section::System,
        "ms-settings:about",
    ),
    // Bluetooth y dispositivos
    page(
        "bluetooth",
        "Bluetooth y dispositivos",
        "Bluetooth & Devices",
        "",
        Section::Bluetooth,
        "ms-settings:bluetooth",
    ),
    page(
        "devices",
        "Dispositivos",
        "Devices",
        "",
        Section::Bluetooth,
        "ms-settings:connecteddevices",
    ),
    page(
        "printers",
        "Impresoras y escáneres",
        "Printers & Scanners",
        "",
        Section::Bluetooth,
        "ms-settings:printers",
    ),
    page(
        "mouse",
        "Mouse",
        "Mouse",
        "",
        Section::Bluetooth,
        "ms-settings:mousetouchpad",
    ),
    page(
        "touchpad",
        "Panel táctil",
        "Touchpad",
        "",
        Section::Bluetooth,
        "ms-settings:devices-touchpad",
    ),
    page(
        "typing",
        "Escritura",
        "Typing",
        "",
        Section::Bluetooth,
        "ms-settings:typing",
    ),
    page(
        "pen",
        "Lápiz y Windows Ink",
        "Pen & Windows Ink",
        "",
        Section::Bluetooth,
        "ms-settings:pen",
    ),
    page(
        "autoplay",
        "Reproducción automática",
        "AutoPlay",
        "",
        Section::Bluetooth,
        "ms-settings:autoplay",
    ),
    page(
        "usb",
        "USB",
        "USB",
        "",
        Section::Bluetooth,
        "ms-settings:usb",
    ),
    page(
        "camera",
        "Cámaras",
        "Cameras",
        "",
        Section::Bluetooth,
        "ms-settings:camera",
    ),
    page(
        "mobiledevices",
        "Dispositivos móviles",
        "Mobile Devices",
        "Phone",
        Section::Bluetooth,
        "ms-settings:mobile-devices",
    ),
    // Red e Internet
    page(
        "network",
        "Red e Internet",
        "Network & Internet",
        "",
        Section::Network,
        "ms-settings:network",
    ),
    page(
        "wifi",
        "Wi-Fi",
        "Wi-Fi",
        "WiFi Wireless",
        Section::Network,
        "ms-settings:network-wifi",
    ),
    page(
        "ethernet",
        "Ethernet",
        "Ethernet",
        "",
        Section::Network,
        "ms-settings:network-ethernet",
    ),
    page(
        "vpn",
        "VPN",
        "VPN",
        "",
        Section::Network,
        "ms-settings:network-vpn",
    ),
    page(
        "hotspot",
        "Zona wifi móvil",
        "Mobile Hotspot",
        "Zona con cobertura inalámbrica móvil",
        Section::Network,
        "ms-settings:network-mobilehotspot",
    ),
    page(
        "airplane",
        "Modo avión",
        "Airplane Mode",
        "",
        Section::Network,
        "ms-settings:network-airplanemode",
    ),
    page(
        "proxy",
        "Proxy",
        "Proxy",
        "",
        Section::Network,
        "ms-settings:network-proxy",
    ),
    page(
        "networkadvanced",
        "Red avanzada",
        "Advanced Network Settings",
        "Configuración de red avanzada",
        Section::Network,
        "ms-settings:network-advancedsettings",
    ),
    page(
        "datausage",
        "Uso de datos",
        "Data Usage",
        "",
        Section::Network,
        "ms-settings:datausage",
    ),
    // Personalización
    page(
        "personalization",
        "Personalización",
        "Personalization",
        "",
        Section::Personalization,
        "ms-settings:personalization",
    ),
    page(
        "background",
        "Fondo",
        "Background",
        "Wallpaper",
        Section::Personalization,
        "ms-settings:personalization-background",
    ),
    page(
        "colors",
        "Colores",
        "Colors",
        "Dark Mode",
        Section::Personalization,
        "ms-settings:colors",
    ),
    page(
        "themes",
        "Temas",
        "Themes",
        "",
        Section::Personalization,
        "ms-settings:themes",
    ),
    page(
        "lockscreen",
        "Pantalla de bloqueo",
        "Lock Screen",
        "",
        Section::Personalization,
        "ms-settings:lockscreen",
    ),
    page(
        "start",
        "Inicio",
        "Start",
        "Start Menu",
        Section::Personalization,
        "ms-settings:personalization-start",
    ),
    page(
        "taskbar",
        "Barra de tareas",
        "Taskbar",
        "",
        Section::Personalization,
        "ms-settings:taskbar",
    ),
    page(
        "fonts",
        "Fuentes",
        "Fonts",
        "",
        Section::Personalization,
        "ms-settings:fonts",
    ),
    page(
        "textinput",
        "Entrada de texto",
        "Text Input",
        "Touch Keyboard",
        Section::Personalization,
        "ms-settings:personalization-textinput",
    ),
    page(
        "deviceusage",
        "Uso del dispositivo",
        "Device Usage",
        "",
        Section::Personalization,
        "ms-settings:deviceusage",
    ),
    // Aplicaciones
    page(
        "apps",
        "Aplicaciones instaladas",
        "Installed Apps",
        "Uninstall",
        Section::Apps,
        "ms-settings:appsfeatures",
    ),
    page(
        "defaultapps",
        "Aplicaciones predeterminadas",
        "Default Apps",
        "",
        Section::Apps,
        "ms-settings:defaultapps",
    ),
    page(
        "optionalfeatures",
        "Características opcionales",
        "Optional Features",
        "",
        Section::Apps,
        "ms-settings:optionalfeatures",
    ),
    page(
        "startupapps",
        "Aplicaciones de arranque",
        "Startup Apps",
        "",
        Section::Apps,
        "ms-settings:startupapps",
    ),
    page(
        "appsforwebsites",
        "Aplicaciones para sitios web",
        "Apps for Websites",
        "",
        Section::Apps,
        "ms-settings:appsforwebsites",
    ),
    page(
        "advancedapps",
        "Aplicaciones avanzadas",
        "Advanced App Settings",
        "Configuración avanzada de aplicaciones",
        Section::Apps,
        "ms-settings:advanced-apps",
    ),
    page(
        "videoplayback",
        "Reproducción de vídeo",
        "Video Playback",
        "",
        Section::Apps,
        "ms-settings:videoplayback",
    ),
    page(
        "maps",
        "Mapas sin conexión",
        "Offline Maps",
        "",
        Section::Apps,
        "ms-settings:maps",
    ),
    // Cuentas
    page(
        "yourinfo",
        "Tu información",
        "Your Info",
        "Account",
        Section::Accounts,
        "ms-settings:yourinfo",
    ),
    page(
        "signin",
        "Opciones de inicio de sesión",
        "Sign-in Options",
        "Password PIN",
        Section::Accounts,
        "ms-settings:signinoptions",
    ),
    page(
        "emailaccounts",
        "Correo electrónico y cuentas",
        "Email & Accounts",
        "",
        Section::Accounts,
        "ms-settings:emailandaccounts",
    ),
    page(
        "otherusers",
        "Otros usuarios",
        "Other Users",
        "",
        Section::Accounts,
        "ms-settings:otherusers",
    ),
    page(
        "family",
        "Familia",
        "Family",
        "",
        Section::Accounts,
        "ms-settings:family-group",
    ),
    page(
        "backup",
        "Copia de seguridad",
        "Windows Backup",
        "Copia de seguridad de Windows",
        Section::Accounts,
        "ms-settings:backup",
    ),
    page(
        "workplace",
        "Trabajo o escuela",
        "Access Work or School",
        "Obtener acceso a trabajo o escuela",
        Section::Accounts,
        "ms-settings:workplace",
    ),
    // Hora e idioma
    page(
        "dateandtime",
        "Fecha y hora",
        "Date & Time",
        "",
        Section::TimeLanguage,
        "ms-settings:dateandtime",
    ),
    page(
        "language",
        "Idioma y región",
        "Language & Region",
        "",
        Section::TimeLanguage,
        "ms-settings:regionlanguage",
    ),
    page(
        "keyboard",
        "Teclado",
        "Keyboard",
        "Input",
        Section::TimeLanguage,
        "ms-settings:keyboard",
    ),
    page(
        "speech",
        "Voz",
        "Speech",
        "",
        Section::TimeLanguage,
        "ms-settings:speech",
    ),
    // Juegos
    page(
        "gamebar",
        "Xbox Game Bar",
        "Xbox Game Bar",
        "",
        Section::Gaming,
        "ms-settings:gaming-gamebar",
    ),
    page(
        "captures",
        "Capturas",
        "Captures",
        "Recording",
        Section::Gaming,
        "ms-settings:gaming-gamedvr",
    ),
    page(
        "gamemode",
        "Modo de juego",
        "Game Mode",
        "",
        Section::Gaming,
        "ms-settings:gaming-gamemode",
    ),
    // Accesibilidad
    page(
        "textsize",
        "Tamaño del texto",
        "Text Size",
        "",
        Section::Accessibility,
        "ms-settings:easeofaccess-display",
    ),
    page(
        "visualeffects",
        "Efectos visuales",
        "Visual Effects",
        "Animations Transparency",
        Section::Accessibility,
        "ms-settings:easeofaccess-visualeffects",
    ),
    page(
        "mousepointer",
        "Puntero y entrada táctil",
        "Mouse Pointer & Touch",
        "Puntero del mouse y entrada táctil Cursor",
        Section::Accessibility,
        "ms-settings:easeofaccess-mousepointer",
    ),
    page(
        "magnifier",
        "Lupa",
        "Magnifier",
        "",
        Section::Accessibility,
        "ms-settings:easeofaccess-magnifier",
    ),
    page(
        "colorfilters",
        "Filtros de color",
        "Color Filters",
        "",
        Section::Accessibility,
        "ms-settings:easeofaccess-colorfilter",
    ),
    page(
        "contrast",
        "Temas de contraste",
        "Contrast Themes",
        "High Contrast",
        Section::Accessibility,
        "ms-settings:easeofaccess-highcontrast",
    ),
    page(
        "narrator",
        "Narrador",
        "Narrator",
        "",
        Section::Accessibility,
        "ms-settings:easeofaccess-narrator",
    ),
    page(
        "audioaccess",
        "Audio de accesibilidad",
        "Accessibility Audio",
        "Mono",
        Section::Accessibility,
        "ms-settings:easeofaccess-audio",
    ),
    page(
        "captions",
        "Subtítulos",
        "Captions",
        "",
        Section::Accessibility,
        "ms-settings:easeofaccess-closedcaptioning",
    ),
    page(
        "keyboardaccess",
        "Teclado de accesibilidad",
        "Accessibility Keyboard",
        "Sticky Keys",
        Section::Accessibility,
        "ms-settings:easeofaccess-keyboard",
    ),
    page(
        "mouseaccess",
        "Mouse de accesibilidad",
        "Accessibility Mouse",
        "Mouse Keys",
        Section::Accessibility,
        "ms-settings:easeofaccess-mouse",
    ),
    // Privacidad y seguridad
    page(
        "privacy",
        "Privacidad y seguridad",
        "Privacy & Security",
        "",
        Section::Privacy,
        "ms-settings:privacy",
    ),
    page(
        "security",
        "Seguridad de Windows",
        "Windows Security",
        "Defender Antivirus",
        Section::Privacy,
        "ms-settings:windowsdefender",
    ),
    page(
        "findmydevice",
        "Buscar mi dispositivo",
        "Find My Device",
        "",
        Section::Privacy,
        "ms-settings:findmydevice",
    ),
    page(
        "developers",
        "Para programadores",
        "For Developers",
        "Developer Mode",
        Section::Privacy,
        "ms-settings:developers",
    ),
    page(
        "location",
        "Ubicación",
        "Location",
        "",
        Section::Privacy,
        "ms-settings:privacy-location",
    ),
    page(
        "webcam",
        "Permisos de la cámara",
        "Camera Permissions",
        "",
        Section::Privacy,
        "ms-settings:privacy-webcam",
    ),
    page(
        "microphone",
        "Permisos del micrófono",
        "Microphone Permissions",
        "",
        Section::Privacy,
        "ms-settings:privacy-microphone",
    ),
    page(
        "diagnostics",
        "Diagnóstico y comentarios",
        "Diagnostics & Feedback",
        "",
        Section::Privacy,
        "ms-settings:privacy-feedback",
    ),
    page(
        "activityhistory",
        "Historial de actividades",
        "Activity History",
        "",
        Section::Privacy,
        "ms-settings:privacy-activityhistory",
    ),
    page(
        "searchpermissions",
        "Permisos de búsqueda",
        "Search Permissions",
        "",
        Section::Privacy,
        "ms-settings:search-permissions",
    ),
    // Windows Update
    page(
        "update",
        "Windows Update",
        "Windows Update",
        "Updates Actualizaciones",
        Section::WindowsUpdate,
        "ms-settings:windowsupdate",
    ),
    page(
        "updatehistory",
        "Historial de actualizaciones",
        "Update History",
        "",
        Section::WindowsUpdate,
        "ms-settings:windowsupdate-history",
    ),
    page(
        "updateoptions",
        "Windows Update avanzado",
        "Advanced Update Options",
        "Opciones avanzadas de Windows Update",
        Section::WindowsUpdate,
        "ms-settings:windowsupdate-options",
    ),
    page(
        "insider",
        "Programa Windows Insider",
        "Windows Insider Program",
        "",
        Section::WindowsUpdate,
        "ms-settings:windowsinsider",
    ),
    page(
        "deliveryoptimization",
        "Optimización de distribución",
        "Delivery Optimization",
        "",
        Section::WindowsUpdate,
        "ms-settings:delivery-optimization",
    ),
];

/// Las páginas de Configuración de Windows.
#[derive(Default)]
pub struct SettingsPagesProvider;

fn item(i: usize) -> ResultItem {
    let page = &PAGES[i];
    ResultItem::new(
        format!("winsettings:{}", page.id),
        t(page.title_es, page.title_en),
        Action::Open(page.uri.to_string()),
    )
    .alt_title(t(page.title_en, page.title_es))
    .subtitle(page.section.label())
    .kind(t("Configuración", "Settings"))
    .icon(Icon::Shell(SETTINGS_APP.to_string()))
    .primary_style(ActionStyle::new("sliders", 0))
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
        for (i, page) in PAGES.iter().enumerate() {
            let haystacks = [page.title_es, page.title_en, page.keywords];
            if let Some(s) = query.fuzzy.best_score(haystacks) {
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
    use vermar_core::{Lang, i18n};

    use super::*;

    #[test]
    fn paginas_bien_armadas() {
        let mut ids: Vec<&str> = PAGES.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PAGES.len(), "ids repetidos");
        for p in PAGES {
            assert!(p.uri.starts_with("ms-settings:"), "{}", p.id);
            assert!(
                !p.title_es.is_empty() && !p.title_en.is_empty(),
                "{}",
                p.id
            );
        }
        i18n::with_lang(Lang::Es, || {
            let bt = PAGES.iter().position(|p| p.id == "bluetooth").unwrap();
            let it = item(bt);
            assert_eq!(it.title, "Bluetooth y dispositivos");
            assert_eq!(it.alt_title.as_deref(), Some("Bluetooth & Devices"));
            assert_eq!(it.kind, "Configuración");
        });
        i18n::with_lang(Lang::En, || {
            let bt = PAGES.iter().position(|p| p.id == "bluetooth").unwrap();
            let it = item(bt);
            assert_eq!(it.title, "Bluetooth & Devices");
            assert_eq!(it.alt_title.as_deref(), Some("Bluetooth y dispositivos"));
            assert_eq!(it.kind, "Settings");
        });
    }
}
