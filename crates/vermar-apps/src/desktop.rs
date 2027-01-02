//! Las apps en Linux: los accesos `.desktop` del menú del escritorio, cómo se
//! abren y dónde está su ícono.

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vermar_core::{os, t};

use crate::{App, Kind};

pub fn lower_priority() {}

/// En Linux no hay "abrir como administrador".
pub fn run_as_admin(_target: &str) -> bool {
    false
}

/// Las apps del menú, con su nombre en el idioma del sistema.
pub fn enumerate_apps() -> Result<Vec<App>, String> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let locale = locale();
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in data_dirs() {
        for (id, path) in entries(&dir.join("applications")) {
            // El mismo acceso en una carpeta anterior manda sobre este, aunque
            // esté escondido (así se quitan apps del menú).
            if !seen.insert(id) {
                continue;
            }
            let Some(entry) = std::fs::read_to_string(&path).ok().and_then(|t| Entry::parse(&t, &locale))
            else {
                continue;
            };
            if entry.visible(&desktops) && !is_own(&entry) {
                apps.push(App {
                    name: entry.name,
                    id: path.to_string_lossy().into_owned(),
                    kind: Kind::Start,
                });
            }
        }
    }
    Ok(apps)
}

/// El acceso del propio Vermar no hace falta en su lista.
fn is_own(entry: &Entry) -> bool {
    entry.name == "Vermar"
}

/// Los `.desktop` de una carpeta y de sus subcarpetas, con su identificador
/// (`kde/a.desktop` es `kde-a.desktop`).
fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new(), 0)];
    while let Some((dir, prefix, depth)) = stack.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let id = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if id.ends_with(".desktop") {
                out.push((id, path));
            } else if depth < 3 && path.is_dir() {
                stack.push((path, format!("{id}-"), depth + 1));
            }
        }
    }
    out.sort();
    out
}

/// Dónde se instalan las apps y sus íconos, de más a menos importante.
fn data_dirs() -> Vec<PathBuf> {
    let home = os::data_dir().and_then(|d| d.parent().map(Path::to_path_buf));
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut dirs: Vec<PathBuf> = home.iter().cloned().collect();
    dirs.extend(system.split(':').map(PathBuf::from).filter(|p| p.is_absolute()));
    // Las de Flatpak y Snap suelen estar ya; si no, se agregan.
    dirs.extend(home.iter().map(|h| h.join("flatpak/exports/share")));
    dirs.push("/var/lib/flatpak/exports/share".into());
    dirs.push("/var/lib/snapd/desktop".into());
    let mut seen = HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// El idioma de los nombres ("es_CO"), sin lo que no se usa.
fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default()
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Lo que interesa de un acceso `.desktop`.
#[derive(Debug, Default, PartialEq)]
struct Entry {
    name: String,
    exec: String,
    icon: String,
    path: String,
    try_exec: String,
    hidden: bool,
    terminal: bool,
    only_in: String,
    not_in: String,
}

impl Entry {
    /// `None` si no es una app.
    fn parse(text: &str, locale: &str) -> Option<Self> {
        let lang = locale.split('_').next().unwrap_or_default();
        let mut entry = Entry::default();
        let (mut app, mut inside, mut name_rank) = (false, false, 0);
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line == "[Desktop Entry]";
                continue;
            }
            let Some((key, value)) = line.split_once('=').filter(|_| inside) else {
                continue;
            };
            let (key, value) = (key.trim_end(), value.trim_start());
            let text = || unescape(value);
            match key {
                "Type" => app = value == "Application",
                "Exec" => entry.exec = text(),
                "Icon" => entry.icon = text(),
                "Path" => entry.path = text(),
                "TryExec" => entry.try_exec = text(),
                "NoDisplay" | "Hidden" => entry.hidden |= value == "true",
                "Terminal" => entry.terminal = value == "true",
                "OnlyShowIn" => entry.only_in = text(),
                "NotShowIn" => entry.not_in = text(),
                _ => {
                    // El nombre más parecido al idioma: es_CO, es, el normal.
                    let rank = match key.strip_prefix("Name") {
                        Some("") => 1,
                        Some(l) if !lang.is_empty() && l == format!("[{lang}]") => 2,
                        Some(l) if !lang.is_empty() && l == format!("[{locale}]") => 3,
                        _ => 0,
                    };
                    if rank > name_rank {
                        name_rank = rank;
                        entry.name = text();
                    }
                }
            }
        }
        (app && !entry.name.is_empty() && !entry.exec.is_empty()).then_some(entry)
    }

    /// ¿Va en el menú de este escritorio (`desktops`: "ubuntu:GNOME")?
    fn visible(&self, desktops: &str) -> bool {
        let here = |list: &str| {
            list.split(';').filter(|d| !d.is_empty()).any(|d| desktops.split(':').any(|x| x == d))
        };
        !self.hidden
            && (self.only_in.is_empty() || here(&self.only_in))
            && !here(&self.not_in)
            && (self.try_exec.is_empty() || find_program(&self.try_exec).is_some())
    }
}

/// Los `\\s`, `\\n`… del formato.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

fn find_program(name: &str) -> Option<PathBuf> {
    let runs = |p: &Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if name.contains('/') {
        return Some(PathBuf::from(name)).filter(|p| runs(p));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| runs(p))
}

/// El programa y sus argumentos, a partir de la línea `Exec`. Los códigos
/// `%f`, `%u`… son para abrir archivos: aquí sobran.
fn arguments(entry: &Entry, file: &str) -> Vec<String> {
    let mut args = Vec::new();
    for (word, quoted) in split_words(&entry.exec) {
        if !quoted && word == "%i" {
            if !entry.icon.is_empty() {
                args.extend(["--icon".to_string(), entry.icon.clone()]);
            }
            continue;
        }
        let mut out = String::new();
        let mut chars = word.chars();
        let mut only_codes = !word.is_empty();
        while let Some(c) = chars.next() {
            if c != '%' {
                only_codes = false;
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => {
                    only_codes = false;
                    out.push('%');
                }
                Some('c') => out.push_str(&entry.name),
                Some('k') => out.push_str(file),
                _ => {}
            }
        }
        if !(out.is_empty() && only_codes) {
            args.push(out);
        }
    }
    args
}

/// Separa por espacios, respetando las comillas. Dice si la palabra las tenía.
fn split_words(line: &str) -> Vec<(String, bool)> {
    let mut words = Vec::new();
    let (mut word, mut started, mut quoted, mut inside) = (String::new(), false, false, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                inside = !inside;
                started = true;
                quoted = true;
            }
            '\\' if inside => word.extend(chars.next()),
            ' ' | '\t' if !inside => {
                if started {
                    words.push((std::mem::take(&mut word), quoted));
                }
                (started, quoted) = (false, false);
            }
            _ => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push((word, quoted));
    }
    words
}

/// Abre una app: un acceso `.desktop` o un `.AppImage`. `None` si `target` no
/// es ninguno de los dos (un enlace, un archivo…).
pub fn launch(target: &str) -> Option<Result<(), String>> {
    let path = Path::new(target);
    if !path.is_absolute() {
        return None;
    }
    if is_appimage(path) {
        return Some(spawn(vec![target.to_string()], ""));
    }
    if path.extension()? != "desktop" {
        return None;
    }
    let entry = std::fs::read_to_string(path).ok().and_then(|t| Entry::parse(&t, &locale()));
    let Some(entry) = entry else {
        return Some(Err(t(
            "esa app ya no está instalada",
            "that app is no longer installed",
        )
        .into()));
    };
    let mut args = arguments(&entry, target);
    if entry.terminal {
        // El programa de terminal que eligió la persona, o el que haya.
        let terminal = [
            ("xdg-terminal-exec", None),
            ("x-terminal-emulator", Some("-e")),
            ("gnome-terminal", Some("--")),
            ("konsole", Some("-e")),
            ("xterm", Some("-e")),
        ]
        .into_iter()
        .find(|(name, _)| find_program(name).is_some());
        let Some((name, flag)) = terminal else {
            return Some(Err(t("no se encontró una terminal", "no terminal found").into()));
        };
        let mut with_terminal = vec![name.to_string()];
        with_terminal.extend(flag.map(String::from));
        with_terminal.append(&mut args);
        args = with_terminal;
    }
    Some(spawn(args, &entry.path))
}

/// Abre el programa suelto: no se cierra al cerrar Vermar.
fn spawn(args: Vec<String>, dir: &str) -> Result<(), String> {
    let (program, rest) = args.split_first().ok_or("Exec vacío")?;
    let mut command = Command::new(program);
    command
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let dir = Some(PathBuf::from(dir)).filter(|d| d.is_dir()).or_else(os::home);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    // Alguien tiene que esperarlo, o queda como proceso "zombi".
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// ¿Es una app portable de Linux que se puede ejecutar?
pub fn is_appimage(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("appimage"))
        && find_program(&path.to_string_lossy()).is_some()
}

/// El archivo (SVG o PNG) con el ícono de un acceso `.desktop`, para
/// mostrarlo a `px` píxeles.
pub fn icon_file(target: &str, px: u32) -> Option<PathBuf> {
    let entry = Entry::parse(&std::fs::read_to_string(target).ok()?, "")?;
    let icon = Path::new(&entry.icon);
    if icon.is_absolute() {
        return Some(icon.to_path_buf()).filter(|p| p.is_file());
    }
    let dirs = data_dirs();
    let mut roots: Vec<PathBuf> = dirs.iter().map(|d| d.join("icons")).collect();
    roots.extend(os::home().map(|h| h.join(".icons")));
    themes(&roots)
        .iter()
        .find_map(|theme| icon_in_theme(&roots, theme, &entry.icon, px))
        .or_else(|| {
            dirs.iter().find_map(|d| {
                ["svg", "png"]
                    .iter()
                    .map(|ext| d.join("pixmaps").join(format!("{}.{ext}", entry.icon)))
                    .find(|p| p.is_file())
            })
        })
}

/// Los temas de íconos donde buscar: el elegido, los que hereda y el común.
fn themes(roots: &[PathBuf]) -> Vec<String> {
    let chosen = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'').to_string())
        .unwrap_or_default();
    let mut found: Vec<String> = Vec::new();
    let mut pending = vec![chosen];
    while let Some(theme) = pending.pop() {
        if theme.is_empty() || theme == "hicolor" || found.contains(&theme) || found.len() > 8 {
            continue;
        }
        let index = roots
            .iter()
            .find_map(|r| std::fs::read_to_string(r.join(&theme).join("index.theme")).ok())
            .unwrap_or_default();
        let parents = index.lines().find_map(|l| l.strip_prefix("Inherits=")).unwrap_or_default();
        pending.extend(parents.split(',').rev().map(|p| p.trim().to_string()));
        found.push(theme);
    }
    // `hicolor` es donde cada app deja el suyo.
    found.push("hicolor".into());
    found.push("Adwaita".into());
    found
}

/// El ícono en un tema: los de varios tamaños están en `48x48/apps` (o, en
/// algunos temas, en `apps/48`).
fn icon_in_theme(roots: &[PathBuf], theme: &str, name: &str, px: u32) -> Option<PathBuf> {
    let mut best: Option<(u32, PathBuf)> = None;
    for root in roots.iter().map(|r| r.join(theme)) {
        let by_size = std::fs::read_dir(&root).into_iter().flatten().flatten();
        let by_kind = std::fs::read_dir(root.join("apps")).into_iter().flatten().flatten();
        let folders = by_size
            .map(|d| (d.file_name(), d.path().join("apps")))
            .chain(by_kind.map(|d| (d.file_name(), d.path())));
        for (size, folder) in folders {
            let Some(size) = folder_size(&size.to_string_lossy()) else {
                continue;
            };
            for ext in ["svg", "png"] {
                // Un SVG sirve a cualquier tamaño; de los PNG, el más chico de
                // los que alcanzan (y si ninguno, el más grande).
                let cost = match (ext, size) {
                    ("svg", 0) => 0,
                    ("svg", _) => 1,
                    (_, s) if s >= px => 2 + s - px,
                    (_, s) => 100_000 - s,
                };
                let file = folder.join(format!("{name}.{ext}"));
                if best.as_ref().is_none_or(|(c, _)| cost < *c) && file.is_file() {
                    best = Some((cost, file));
                }
            }
        }
    }
    best.map(|(_, file)| file)
}

/// "48x48" → 48, "256x256@2x" → 512, "scalable" → 0.
fn folder_size(name: &str) -> Option<u32> {
    if name == "scalable" {
        return Some(0);
    }
    let (size, factor) = name.split_once('@').unwrap_or((name, "1x"));
    let size: u32 = size.split('x').next()?.parse().ok()?;
    let factor: u32 = factor.trim_end_matches('x').parse().ok()?;
    Some(size * factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: &str = "[Desktop Entry]\nType=Application\nName=Files\nName[es]=Archivos\n\
        Name[es_MX]=Archivos MX\nExec=nautilus --new-window %U\nIcon=org.gnome.Nautilus\n\
        NotShowIn=KDE;\n[Desktop Action new]\nName=Otra\nExec=otra\n";

    #[test]
    fn lee_un_acceso_en_el_idioma_del_sistema() {
        let name = |locale| Entry::parse(FILES, locale).unwrap().name;
        assert_eq!(name("es_CO"), "Archivos");
        assert_eq!(name("es_MX"), "Archivos MX");
        assert_eq!(name("fr_FR"), "Files");
        assert_eq!(name("C"), "Files");
        let entry = Entry::parse(FILES, "es_CO").unwrap();
        assert!(entry.visible("ubuntu:GNOME"));
        assert!(!entry.visible("KDE"));
        assert_eq!(arguments(&entry, "x"), ["nautilus", "--new-window"]);
        assert!(Entry::parse("[Desktop Entry]\nType=Link\nName=a\nExec=b", "").is_none());
        let only = Entry::parse(&FILES.replace("NotShowIn", "OnlyShowIn"), "").unwrap();
        assert!(only.visible("KDE") && !only.visible("GNOME"));
        let hidden = Entry::parse(&FILES.replace("Icon=", "NoDisplay=true\nIcon="), "").unwrap();
        assert!(!hidden.visible("GNOME"));
    }

    #[test]
    fn separa_los_argumentos() {
        let entry = |exec: &str| Entry {
            name: "Mi App".into(),
            exec: exec.into(),
            icon: "mi".into(),
            ..Default::default()
        };
        let args = |exec: &str| arguments(&entry(exec), "/a.desktop");
        assert_eq!(args("app %f"), ["app"]);
        assert_eq!(
            args(r#"env A=1 "/opt/mi app/x" --t="50%%" "" %i %c %k"#),
            ["env", "A=1", "/opt/mi app/x", "--t=50%", "", "--icon", "mi", "Mi App", "/a.desktop"]
        );
        assert_eq!(args(r#"sh -c "echo \"\$HOME\"""#), ["sh", "-c", "echo \"$HOME\""]);
        assert_eq!(unescape(r"a\sb\\c"), r"a b\c");
    }

    #[test]
    fn elige_el_icono_del_mejor_tamano() {
        assert_eq!(folder_size("48x48"), Some(48));
        assert_eq!(folder_size("256x256@2x"), Some(512));
        assert_eq!(folder_size("24"), Some(24));
        assert_eq!(folder_size("scalable"), Some(0));
        assert_eq!(folder_size("symbolic"), None);
        let root = std::env::temp_dir().join(format!("vermar-iconos-{}", std::process::id()));
        for file in ["48x48/apps/a.png", "128x128/apps/a.png", "256x256/apps/a.png", "apps/32/b.svg"] {
            let file = root.join("tema").join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        let find = |name, px| {
            let found = icon_in_theme(std::slice::from_ref(&root), "tema", name, px)?;
            Some(found.strip_prefix(root.join("tema")).unwrap().to_string_lossy().into_owned())
        };
        assert_eq!(find("a", 96).as_deref(), Some("128x128/apps/a.png"));
        assert_eq!(find("a", 512).as_deref(), Some("256x256/apps/a.png"));
        assert_eq!(find("b", 96).as_deref(), Some("apps/32/b.svg"));
        assert_eq!(find("c", 96), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn encuentra_los_appimage_que_se_pueden_ejecutar() {
        let dir = std::env::temp_dir().join(format!("vermar-appimage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, mode) in [("Mi-App.AppImage", 0o755), ("otra.AppImage", 0o644), ("x.sh", 0o755)] {
            std::fs::write(dir.join(name), "").unwrap();
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(dir.join(name), mode).unwrap();
        }
        let names: Vec<String> =
            crate::portable_apps(std::slice::from_ref(&dir)).into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["Mi App"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Muestra la lista real con sus íconos: `cargo test -p vermar-apps -- --ignored`.
    #[test]
    #[ignore]
    fn lista_las_de_este_equipo() {
        for app in enumerate_apps().unwrap() {
            println!("{} · {} · {:?}", app.name, app.id, icon_file(&app.id, 96));
        }
    }
}
