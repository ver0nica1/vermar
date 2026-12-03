// Antes de compilar la app: convierte ui/launcher.slint en código Rust e
// incrusta en el .exe el ícono y los datos de versión.
use std::path::PathBuf;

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

    embed_resources();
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
