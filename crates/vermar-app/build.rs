// Antes de compilar la app: convierte ui/launcher.slint en código Rust e
// incrusta en el .exe el ícono y los datos de versión.
use std::path::{Path, PathBuf};

fn main() {
    // Estilo "fluent": el de Windows 11, con tema claro/oscuro automático.
    // VERMAR_STYLE permite forzar "fluent-dark" o "fluent-light" para probar.
    println!("cargo:rerun-if-env-changed=VERMAR_STYLE");
    let style = std::env::var("VERMAR_STYLE").unwrap_or_else(|_| "fluent".into());
    // Los íconos .svg van dentro del .exe y se dibujan al tamaño real de la
    // pantalla (el decodificador SVG ya viene con el backend de ventanas).
    // No usamos EmbedForSoftwareRenderer: incrustaría también la fuente, pero
    // solo con las letras que aparecen en el .slint (y "·", "«" o "™" de los
    // resultados no se verían).
    let config = slint_build::CompilerConfiguration::new()
        .with_style(style)
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/launcher.slint", config).expect("error en launcher.slint");

    write_updated();
    // El ícono y la versión van dentro del .exe; solo Windows los usa.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resources();
    }
}

/// Cuándo cambió por última vez el código de cada crate, según git: es la
/// «Última actualización» de las herramientas de la Tienda. Queda en
/// `updated.rs` (sin git, vacío: la Tienda no muestra la fecha).
fn write_updated() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    // Cambia con cada commit.
    let log = root.join(".git/logs/HEAD");
    if log.exists() {
        println!("cargo:rerun-if-changed={}", log.display());
    }
    let mut rows = String::new();
    let mut crates: Vec<_> = std::fs::read_dir(root.join("crates")).into_iter().flatten().flatten().collect();
    crates.sort_by_key(|dir| dir.file_name());
    for dir in crates {
        let name = dir.file_name().to_string_lossy().into_owned();
        // La app cambia casi siempre y no es una herramienta.
        if name == "vermar-app" {
            continue;
        }
        println!("cargo:rerun-if-changed={}", dir.path().display());
        let path = format!("crates/{name}");
        let commit = git(&root, &["log", "-1", "--format=%ct", "--", &path]).trim().parse().unwrap_or(0);
        // Lo que todavía no está en un commit también cuenta.
        let pending = git(&root, &["ls-files", "-m", "-o", "--exclude-standard", "--", &path])
            .lines()
            .filter_map(|file| {
                let time = std::fs::metadata(root.join(file)).ok()?.modified().ok()?;
                Some(time.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
            })
            .max();
        let updated: i64 = pending.unwrap_or(0).max(commit);
        if updated > 0 {
            rows.push_str(&format!("({name:?}, {updated}), "));
        }
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("updated.rs");
    std::fs::write(&out, format!("&[{rows}]")).expect("no se pudo escribir updated.rs");
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git").arg("-C").arg(root).args(args).output();
    output.ok().filter(|o| o.status.success()).map_or_else(String::new, |o| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Genera un .rc con la versión de Cargo.toml y lo compila con rc.exe (del
/// Windows SDK, que viene con las Build Tools de Visual Studio).
fn embed_resources() {
    println!("cargo:rerun-if-changed=assets/vermar.ico");
    println!("cargo:rerun-if-changed=assets/vermar-tray.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut nums: Vec<u32> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|n| n.parse().unwrap_or(0))
        .collect();
    nums.resize(4, 0);
    let numeric = nums
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    // rc.exe necesita las barras dobladas dentro de las comillas.
    let icon = manifest_dir
        .join("assets")
        .join("vermar.ico")
        .display()
        .to_string()
        .replace('\\', "\\\\");
    let tray_icon = manifest_dir
        .join("assets")
        .join("vermar-tray.ico")
        .display()
        .to_string()
        .replace('\\', "\\\\");

    // Recurso 1: ícono del .exe (Explorador, menú Inicio, barra de tareas).
    // Recurso 2: ícono de la bandeja del sistema (solo la V, sin fondo).
    // VERSIONINFO es lo que muestran el Administrador de tareas y las Propiedades.
    let rc = format!(
        r#"1 ICON "{icon}"
2 ICON "{tray_icon}"

1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "000004B0"
    BEGIN
      VALUE "FileDescription", "Vermar"
      VALUE "ProductName", "Vermar"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "vermar.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0, 1200
  END
END
"#
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("vermar.rc");
    std::fs::write(&out, rc).expect("no se pudo escribir vermar.rc");
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_optional()
        .expect("no se pudo incrustar el ícono");
}
