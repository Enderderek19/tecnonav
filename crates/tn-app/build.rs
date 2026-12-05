//! Incrusta en tecnonav.exe el ícono de TECNO NAV (Explorador, accesos directos y barra de
//! tareas con el programa anclado) y sus datos de versión: nombre, producto y empresa. Con
//! ellos el Administrador de tareas y las propiedades del archivo dicen "TECNO NAV" y no el
//! nombre del ejecutable.
//!
//! Usa el compilador de recursos `rc.exe` del Windows SDK, que ya viene con las herramientas
//! de compilación de MSVC: no hace falta ninguna dependencia. Si no lo encuentra, el ejecutable
//! se compila igual, sin ícono propio, y Cargo muestra un aviso.

#![forbid(unsafe_code)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let icon = manifest.join("../../assets/icono/windows/tecnonav.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RC");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    if let Err(reason) = embed_resources(&icon) {
        println!("cargo:warning=tecnonav.exe queda sin ícono ni datos de versión: {reason}");
    }
}

/// Datos de versión del ejecutable (`VERSIONINFO`). El guion se escribe en UTF-16 con BOM, que
/// `rc.exe` lee sin depender de la página de códigos del sistema (por eso puede llevar «©»).
/// Bloque 240A04B0: español de Colombia, Unicode.
fn version_info() -> String {
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_owned());
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|part| part.parse::<u16>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    let (major, minor, patch) = (next(), next(), next());
    format!(
        r#"1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3F
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "240A04B0"
    BEGIN
      VALUE "CompanyName", "TECNOSOFTT"
      VALUE "FileDescription", "TECNO NAV"
      VALUE "FileVersion", "{major}.{minor}.{patch}.0"
      VALUE "InternalName", "tecnonav"
      VALUE "LegalCopyright", "© 2026 TECNOSOFTT. Todos los derechos reservados."
      VALUE "OriginalFilename", "tecnonav.exe"
      VALUE "ProductName", "TECNO NAV"
      VALUE "ProductVersion", "{major}.{minor}.{patch}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x240A, 1200
  END
END
"#
    )
}

/// Manifiesto mínimo: solo pide el montón segmentado de Windows (desde Windows 10 2004), que
/// devuelve mejor la memoria que se libera. Sin controles comunes ni nivel de ejecución: todo lo
/// demás queda igual que sin manifiesto.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
    </windowsSettings>
  </application>
</assembly>
"#;

fn embed_resources(icon: &Path) -> Result<(), String> {
    if !icon.is_file() {
        return Err(format!("no se encontró {}", icon.display()));
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("falta OUT_DIR")?);
    let script = out.join("tecnonav.rc");
    let resource = out.join("tecnonav.res");

    // El identificador 1 es el que Windows toma como ícono principal del ejecutable. En el
    // guion de recursos la barra invertida se escribe doble.
    let icon_path = icon.display().to_string().replace('\\', "\\\\");
    let manifest = out.join("tecnonav.manifest");
    fs::write(&manifest, MANIFEST)
        .map_err(|err| format!("no se pudo escribir {}: {err}", manifest.display()))?;
    let manifest_path = manifest.display().to_string().replace('\\', "\\\\");
    // 24 es RT_MANIFEST y 1 el identificador que Windows lee al crear el proceso.
    let content = format!(
        "1 ICON \"{icon_path}\"\n1 24 \"{manifest_path}\"\n\n{}",
        version_info()
    );
    let utf16: Vec<u8> = std::iter::once(0xFEFF_u16)
        .chain(content.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(&script, utf16)
        .map_err(|err| format!("no se pudo escribir {}: {err}", script.display()))?;

    let rc = find_rc().ok_or("no se encontró rc.exe del Windows SDK")?;
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&resource)
        .arg(&script)
        .status()
        .map_err(|err| format!("no se pudo ejecutar {}: {err}", rc.display()))?;
    if !status.success() {
        return Err(format!("rc.exe terminó con {status}"));
    }
    // El enlazador de MSVC acepta el .res como una entrada más.
    println!("cargo:rustc-link-arg-bins={}", resource.display());
    Ok(())
}

/// `RC` del entorno, o el `rc.exe` x64 de la versión más nueva del Windows SDK 10.
fn find_rc() -> Option<PathBuf> {
    if let Some(rc) = env::var_os("RC").map(PathBuf::from)
        && rc.is_file()
    {
        return Some(rc);
    }
    let program_files = env::var_os("ProgramFiles(x86)")?;
    let bin = Path::new(&program_files).join(r"Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = fs::read_dir(&bin)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("10."))
        })
        .collect();
    // Las carpetas se llaman como la versión (10.0.26100.0): el orden de texto basta para
    // versiones con el mismo número de cifras, y se compara por partes para el resto.
    versions.sort_by_key(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(|name| {
                name.split('.')
                    .map(|part| part.parse::<u32>().unwrap_or(0))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    versions
        .into_iter()
        .rev()
        .map(|version| version.join(r"x64\rc.exe"))
        .find(|rc| rc.is_file())
}
