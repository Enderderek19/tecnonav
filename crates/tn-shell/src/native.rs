//! Piezas nativas de Windows para las descargas y la impresión: lista de impresoras, abrir un
//! archivo descargado, mostrarlo en su carpeta y el diálogo de guardar un PDF.
//!
//! Todo corre solo por una acción de la persona (un clic o un atajo): nada se ejecuta por sí solo.
//! Abrir un archivo, mostrarlo o abrir su carpeta puede tardar segundos (Windows arranca el
//! programa o el Explorador): se llama fuera del hilo de la interfaz. Lo demás corre en él. Ninguna función registra rutas, nombres de archivo ni nombres de
//! impresora (regla 6).

use std::path::{Component, Path, PathBuf};

use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Printing::{
            EnumPrintersW, GetDefaultPrinterW, PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL,
            PRINTER_INFO_4W,
        },
        Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::{
            Shell::{
                Common::{COMDLG_FILTERSPEC, ITEMIDLIST},
                FOLDERID_Documents, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT,
                FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FOS_STRICTFILETYPES, FileOpenDialog,
                FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
                KF_FLAG_DEFAULT, PathIsNetworkPathW, SEE_MASK_NOASYNC, SHCreateItemFromParsingName,
                SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES,
                SHGetFileInfoW, SHGetKnownFolderPath, SHOpenFolderAndSelectItems,
                SHParseDisplayName, SIGDN_FILESYSPATH, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

// ---- Impresoras ---------------------------------------------------------------------------------

/// Impresoras instaladas (locales y conectadas) y la predeterminada del sistema.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Printers {
    pub names: Vec<String>,
    pub default: Option<String>,
}

/// Lista las impresoras. No explora la red: solo las locales y las ya conectadas, para no
/// esperar en el hilo de la interfaz. Sin impresoras (o si Windows falla) devuelve la lista
/// vacía; la pantalla de impresión sigue ofreciendo "Guardar como PDF".
pub fn list_printers() -> Printers {
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let (mut needed, mut count) = (0u32, 0u32);
    // SAFETY: primera llamada sin búfer: solo pide el tamaño; los destinos viven durante la
    // llamada. Falla con "búfer insuficiente" cuando hay impresoras, y eso es lo esperado.
    let _ = unsafe { EnumPrintersW(flags, PCWSTR::null(), 4, None, &mut needed, &mut count) };
    let mut names = Vec::new();
    if needed > 0 {
        let mut buffer = vec![0u8; needed as usize];
        // SAFETY: el búfer tiene el tamaño que Windows pidió y vive durante la llamada.
        let listed = unsafe {
            EnumPrintersW(
                flags,
                PCWSTR::null(),
                4,
                Some(&mut buffer),
                &mut needed,
                &mut count,
            )
        };
        if listed.is_ok() {
            let size = size_of::<PRINTER_INFO_4W>();
            for i in 0..count as usize {
                if (i + 1) * size > buffer.len() {
                    break;
                }
                // SAFETY: el índice está dentro del búfer (revisado arriba); se lee sin suponer
                // alineación. `pPrinterName` apunta a texto dentro del mismo búfer, vivo aquí.
                let name = unsafe {
                    let info = std::ptr::read_unaligned(
                        buffer.as_ptr().add(i * size).cast::<PRINTER_INFO_4W>(),
                    );
                    info.pPrinterName.to_string().ok()
                };
                if let Some(name) = name.filter(|n| !n.is_empty()) {
                    names.push(name);
                }
            }
        }
    }
    Printers {
        names,
        default: default_printer(),
    }
}

fn default_printer() -> Option<String> {
    let mut len = 0u32;
    // SAFETY: primera llamada sin búfer: solo pide el largo.
    let _ = unsafe { GetDefaultPrinterW(None, &mut len) };
    if len == 0 {
        return None;
    }
    let mut buffer = vec![0u16; len as usize];
    // SAFETY: el búfer tiene el largo pedido y vive durante la llamada.
    let ok = unsafe { GetDefaultPrinterW(Some(PWSTR(buffer.as_mut_ptr())), &mut len) };
    if !ok.as_bool() {
        return None;
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    let name = String::from_utf16_lossy(&buffer[..end]);
    (!name.is_empty()).then_some(name)
}

// ---- Abrir lo descargado ------------------------------------------------------------------------

/// Extensiones que ejecutan código o cambian el sistema. Un archivo descargado con una de ellas
/// no se abre desde TECNO NAV: se muestra en su carpeta para que la persona decida allí.
const RISKY_EXTENSIONS: &[&str] = &[
    "exe",
    "com",
    "scr",
    "pif",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "ps1xml",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "ws",
    "wsc",
    "sct",
    "msi",
    "msp",
    "mst",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "appinstaller",
    "hta",
    "cpl",
    "msc",
    "jar",
    "lnk",
    "url",
    "reg",
    "dll",
    "sys",
    "inf",
    "application",
    "gadget",
    "scf",
    "settingcontent-ms",
    "library-ms",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "docm",
    "xlsm",
    "pptm",
    "dotm",
    "xlam",
    "ppam",
    "xll",
    "wll",
    // Más tipos que Windows ejecuta o abre con un intérprete (de la lista de tipos peligrosos de
    // Chromium para Windows): sin ellos, el motor retendría la descarga sin preguntar.
    "ade",
    "adp",
    "appref-ms",
    "bas",
    "chm",
    "cil",
    "crt",
    "csh",
    "der",
    "diagcab",
    "drv",
    "hlp",
    "ins",
    "isp",
    "jnlp",
    "ksh",
    "mda",
    "mdb",
    "mde",
    "mdt",
    "mdw",
    "mdz",
    "mht",
    "mhtml",
    "msh",
    "msh1",
    "msh2",
    "mshxml",
    "msh1xml",
    "msh2xml",
    "ocx",
    "pl",
    "ps2",
    "ps2xml",
    "psc1",
    "psc2",
    "py",
    "pyc",
    "pyo",
    "pyw",
    "rb",
    "search-ms",
    "vb",
    "vsmacros",
    "website",
    "xbap",
];

/// ¿Es de un tipo que ejecuta código o lo trae (programas, guiones, accesos directos, imágenes de
/// disco, documentos con macros)? `extension` con o sin el punto y en cualquier caja. Esos no se
/// abren desde TECNO NAV y, al descargarse, se pregunta antes de conservarlos. Lógica pura.
pub fn is_risky_kind(extension: &str) -> bool {
    let extension = extension.strip_prefix('.').unwrap_or(extension);
    RISKY_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
}

/// Qué se hace con un archivo descargado cuando la persona pulsa "Abrir".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenVerdict {
    /// Se abre con su programa predeterminado (Windows aplica además su marca de origen).
    Open,
    /// Ejecuta código o no se sabe qué es: solo se muestra en su carpeta.
    RevealOnly,
    /// La ruta no sirve (no es absoluta, sube con `..`, es de red o no existe).
    Refuse,
}

/// Decide qué hacer con `path`. La parte del nombre y la ruta es lógica pura
/// ([`verdict_for_name`]); aquí solo se añade mirar que el archivo exista.
pub fn open_verdict(path: &Path) -> OpenVerdict {
    match verdict_for_name(path) {
        OpenVerdict::Refuse => OpenVerdict::Refuse,
        other if path.is_file() => other,
        _ => OpenVerdict::Refuse,
    }
}

/// Veredicto por la ruta y la extensión, sin tocar el disco. Lógica pura.
pub fn verdict_for_name(path: &Path) -> OpenVerdict {
    let text = path.to_string_lossy();
    // Rutas de red (`\\servidor\...`) y de dispositivos (`\\.\`, `\\?\`) no se abren desde aquí:
    // abrirlas puede entregar las credenciales de Windows a otro equipo.
    if text.starts_with(r"\\") || text.starts_with("//") {
        return OpenVerdict::Refuse;
    }
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return OpenVerdict::Refuse;
    }
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return OpenVerdict::Refuse;
    };
    // Un `:` en el nombre es un flujo alterno de NTFS (`a.pdf:otro`): no es un archivo normal.
    if name.contains(':') {
        return OpenVerdict::Refuse;
    }
    // Windows ignora los puntos y espacios al final del nombre (`a.exe.` es `a.exe`): la
    // extensión se mira sin ellos.
    let trimmed = name.trim_end_matches(['.', ' ']);
    let Some(extension) = Path::new(trimmed).extension().and_then(|e| e.to_str()) else {
        // Sin extensión no se sabe qué es.
        return OpenVerdict::RevealOnly;
    };
    if is_risky_kind(extension) {
        OpenVerdict::RevealOnly
    } else {
        OpenVerdict::Open
    }
}

/// Resultado de "Abrir" sobre un archivo descargado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenResult {
    /// Se abrió con su programa predeterminado.
    Opened,
    /// Por seguridad solo se mostró en su carpeta (ejecuta código o no se sabe qué es).
    Revealed,
    /// No se pudo (el archivo ya no está, la ruta no sirve o no hay programa asociado).
    Failed,
}

/// COM del hilo que llama mientras viva: el shell de Windows lo necesita y el hilo puede no
/// haberlo iniciado.
struct Com(bool);

impl Com {
    fn enter() -> Self {
        // SAFETY: sin punteros; si tuvo éxito se empareja con `CoUninitialize` al soltarlo.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: empareja el `CoInitializeEx` de este mismo hilo.
            unsafe { CoUninitialize() };
        }
    }
}

/// "Abrir" un archivo descargado. Solo se llama por un clic de la persona, y fuera del hilo de la
/// interfaz.
pub fn open_file(path: &Path) -> OpenResult {
    let _com = Com::enter();
    match open_verdict(path) {
        OpenVerdict::Refuse => OpenResult::Failed,
        OpenVerdict::RevealOnly => {
            if show_in_folder(path) {
                OpenResult::Revealed
            } else {
                OpenResult::Failed
            }
        }
        OpenVerdict::Open => {
            if shell_open(path) {
                OpenResult::Opened
            } else {
                OpenResult::Failed
            }
        }
    }
}

/// Verbo "open" sin parámetros. Devuelve si Windows lo aceptó. Termina cuando la orden está
/// entregada (`SEE_MASK_NOASYNC`): el hilo que llama se acaba después.
fn shell_open(path: &Path) -> bool {
    let file = HSTRING::from(path.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` está completa y `file` vive durante la llamada; sin ventana dueña.
    unsafe { ShellExecuteExW(&mut info) }.is_ok()
}

/// Abre una dirección del sistema (`ms-settings:`); ninguna otra. `false` si no se pudo.
pub(crate) fn open_system_uri(uri: &str) -> bool {
    if !uri.starts_with("ms-settings:") {
        return false;
    }
    let _com = Com::enter();
    shell_open(Path::new(uri))
}

/// Abre el Explorador con `path` seleccionado. `false` si no se pudo.
pub fn show_in_folder(path: &Path) -> bool {
    if verdict_for_name(path) == OpenVerdict::Refuse {
        return false;
    }
    let _com = Com::enter();
    let wide = HSTRING::from(path.as_os_str());
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `pidl` es un destino válido; la cadena vive durante la llamada.
    if unsafe { SHParseDisplayName(&wide, None, &mut pidl, 0, None) }.is_err() || pidl.is_null() {
        return false;
    }
    // SAFETY: `pidl` lo acaba de crear Windows. Sin elementos hijos, selecciona el propio
    // elemento en su carpeta.
    let shown = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) }.is_ok();
    // SAFETY: `pidl` se reservó con el asignador de COM y no se usa después.
    unsafe { CoTaskMemFree(Some(pidl.cast_const().cast())) };
    shown
}

/// ¿La ruta está en otro equipo? (`\\\\servidor\\…` o una unidad de red). No toca la red: mirar
/// después si existe sí puede tardar segundos.
pub fn is_network_path(path: &Path) -> bool {
    let wide = HSTRING::from(path.as_os_str());
    // SAFETY: la cadena vive durante la llamada.
    unsafe { PathIsNetworkPathW(&wide) }.as_bool()
}

/// Abre una carpeta en el Explorador. `false` si la ruta no es una carpeta local.
pub fn open_folder(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.starts_with(r"\\") || !path.is_absolute() || !path.is_dir() {
        return false;
    }
    let _com = Com::enter();
    shell_open(path)
}

// ---- Guardar como PDF ---------------------------------------------------------------------------

/// Carpeta Documentos de la persona, si Windows la sabe.
pub fn documents_folder() -> Option<PathBuf> {
    // SAFETY: devuelve texto reservado con el asignador de COM, que se libera abajo.
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: `raw` es texto terminado en cero válido hasta liberarlo.
    let path = unsafe { raw.to_string() }.ok();
    // SAFETY: se reservó con el asignador de COM y no se usa después.
    unsafe { CoTaskMemFree(Some(raw.0.cast_const().cast())) };
    path.map(PathBuf::from)
}

/// Diálogo de Windows para elegir dónde guardar un PDF: filtro `.pdf`, carpeta Documentos y
/// `suggested` como nombre (sin extensión). `None` si la persona cancela o Windows falla.
pub fn choose_pdf_path(owner: HWND, suggested: &str) -> Option<PathBuf> {
    // SAFETY: crea el diálogo común de Windows en el hilo de la interfaz (apartamento COM ya
    // iniciado).
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let name = HSTRING::from("Documento PDF");
    let spec = HSTRING::from("*.pdf");
    let filter = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(name.as_ptr()),
        pszSpec: PCWSTR(spec.as_ptr()),
    }];
    // SAFETY: todos los argumentos viven durante cada llamada; `dialog` es válido.
    unsafe {
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(
                options
                    | FOS_FORCEFILESYSTEM
                    | FOS_OVERWRITEPROMPT
                    | FOS_PATHMUSTEXIST
                    | FOS_NOCHANGEDIR
                    | FOS_STRICTFILETYPES,
            )
            .ok()?;
        dialog.SetFileTypes(&filter).ok()?;
        dialog.SetFileTypeIndex(1).ok()?;
        dialog.SetDefaultExtension(w!("pdf")).ok()?;
        dialog.SetFileName(&HSTRING::from(suggested)).ok()?;
        dialog.SetTitle(w!("Guardar como PDF")).ok()?;
    }
    show_dialog(&dialog, owner, documents_folder().as_deref())
}

/// Nombre que Windows da al tipo de archivo con esa extensión («Hoja de cálculo de Microsoft
/// Excel»). `SHGFI_USEFILEATTRIBUTES`: responde por el tipo sin tocar ningún archivo del disco.
/// `None` si Windows no lo sabe.
fn type_name(extension: &str) -> Option<String> {
    let name = HSTRING::from(format!("archivo.{extension}"));
    let mut info = SHFILEINFOW::default();
    // SAFETY: `name` e `info` viven durante la llamada e `info` va con su tamaño.
    let found = unsafe {
        SHGetFileInfoW(
            &name,
            FILE_ATTRIBUTE_NORMAL,
            Some(&raw mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if found == 0 {
        return None;
    }
    let end = info
        .szTypeName
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(info.szTypeName.len());
    let text = String::from_utf16_lossy(&info.szTypeName[..end]);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Texto del tipo en el diálogo de guardar, como en Chrome: el nombre que Windows da al tipo y
/// su patrón («Hoja de cálculo de Microsoft Excel (*.xlsx)»). Lógica pura.
pub(crate) fn save_type_label(kind: Option<&str>, extension: &str) -> String {
    let kind = kind
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map_or_else(
            || format!("Archivo {}", extension.to_uppercase()),
            str::to_owned,
        );
    format!("{kind} (*.{extension})")
}

/// Diálogo de Windows para elegir dónde guardar un archivo descargado: carpeta `folder` y nombre
/// `name` (con su extensión). `None` si la persona cancela o Windows falla.
pub(crate) fn choose_save_path(owner: HWND, folder: Option<&Path>, name: &str) -> Option<PathBuf> {
    // SAFETY: crea el diálogo común de Windows en el hilo de la interfaz.
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let extension = Path::new(name)
        .extension()
        .map(|ext| ext.to_string_lossy().into_owned())
        .filter(|ext| !ext.is_empty());
    // «Tipo» dice qué se guarda (el tipo del archivo y «Todos los archivos»), como en Chrome:
    // vacío, la persona no veía la extensión cuando Windows oculta las conocidas.
    let typed = extension.as_deref().map(|ext| {
        (
            HSTRING::from(save_type_label(type_name(ext).as_deref(), ext)),
            HSTRING::from(format!("*.{ext}")),
        )
    });
    let (all_name, all_spec) = (
        HSTRING::from("Todos los archivos (*.*)"),
        HSTRING::from("*.*"),
    );
    let filter: Vec<COMDLG_FILTERSPEC> = typed
        .iter()
        .map(|(label, spec)| (label, spec))
        .chain(std::iter::once((&all_name, &all_spec)))
        .map(|(label, spec)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(label.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
    // SAFETY: todos los argumentos viven durante cada llamada; `dialog` es válido.
    unsafe {
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(
                options
                    | FOS_FORCEFILESYSTEM
                    | FOS_OVERWRITEPROMPT
                    | FOS_PATHMUSTEXIST
                    | FOS_NOCHANGEDIR,
            )
            .ok()?;
        dialog.SetFileTypes(&filter).ok()?;
        dialog.SetFileTypeIndex(1).ok()?;
        // La extensión que traía el archivo se conserva aunque la persona escriba otro nombre.
        if let Some(extension) = &extension {
            let _ = dialog.SetDefaultExtension(&HSTRING::from(extension.as_str()));
        }
        dialog.SetFileName(&HSTRING::from(name)).ok()?;
        dialog.SetTitle(w!("Guardar archivo")).ok()?;
    }
    show_dialog(&dialog, owner, folder)
}

/// Diálogo de Windows para elegir una carpeta, que empieza en `current`. `None` si la persona
/// cancela o Windows falla.
pub(crate) fn choose_folder(owner: HWND, title: &str, current: Option<&Path>) -> Option<PathBuf> {
    // SAFETY: crea el diálogo común de Windows en el hilo de la interfaz.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    // SAFETY: todos los argumentos viven durante cada llamada; `dialog` es válido.
    unsafe {
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(
                options
                    | FOS_FORCEFILESYSTEM
                    | FOS_PICKFOLDERS
                    | FOS_PATHMUSTEXIST
                    | FOS_NOCHANGEDIR,
            )
            .ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
    }
    show_dialog(&dialog, owner, current)
}

/// Muestra el diálogo con la carpeta de partida y devuelve lo elegido.
fn show_dialog(dialog: &IFileDialog, owner: HWND, folder: Option<&Path>) -> Option<PathBuf> {
    // SAFETY: todos los argumentos viven durante cada llamada; `dialog` es válido y el texto que
    // reserva Windows se libera una sola vez.
    unsafe {
        if let Some(folder) = folder {
            let item: Option<IShellItem> =
                SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None).ok();
            if let Some(item) = item {
                let _ = dialog.SetFolder(&item);
            }
        }
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        path.map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_tipo_del_dialogo_de_guardar_lleva_su_extension() {
        assert_eq!(
            save_type_label(Some("Hoja de cálculo de Microsoft Excel"), "xlsx"),
            "Hoja de cálculo de Microsoft Excel (*.xlsx)"
        );
        // Sin nombre de Windows para el tipo, se dice con la extensión.
        assert_eq!(save_type_label(None, "pdf"), "Archivo PDF (*.pdf)");
        assert_eq!(save_type_label(Some("  "), "zip"), "Archivo ZIP (*.zip)");
    }

    #[test]
    fn el_tipo_peligroso_se_reconoce_con_o_sin_punto() {
        for kind in ["exe", ".EXE", ".Msi", "lnk", "py", "mhtml"] {
            assert!(is_risky_kind(kind), "{kind}");
        }
        for kind in ["pdf", ".docx", "", ".", "exe2", "zip"] {
            assert!(!is_risky_kind(kind), "{kind}");
        }
        // Sin repetidos y todo en minúsculas (se compara así).
        for (i, kind) in RISKY_EXTENSIONS.iter().enumerate() {
            assert_eq!(kind.to_ascii_lowercase(), *kind);
            assert!(!RISKY_EXTENSIONS[i + 1..].contains(kind), "{kind} repetido");
        }
    }

    fn verdict(path: &str) -> OpenVerdict {
        verdict_for_name(Path::new(path))
    }

    #[test]
    fn una_ruta_de_red_se_reconoce_sin_tocar_la_red() {
        assert!(is_network_path(Path::new(
            r"\\equipo-que-no-existe\compartida"
        )));
        assert!(!is_network_path(&std::env::temp_dir()));
    }

    #[test]
    fn los_documentos_y_las_imagenes_se_abren() {
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\informe.pdf"),
            OpenVerdict::Open
        );
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\foto.JPG"),
            OpenVerdict::Open
        );
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\datos.xlsx"),
            OpenVerdict::Open
        );
        assert_eq!(verdict(r"C:\Users\ana\Downloads\a.zip"), OpenVerdict::Open);
    }

    #[test]
    fn los_programas_y_guiones_solo_se_muestran_en_su_carpeta() {
        for name in [
            "instalar.exe",
            "INSTALAR.EXE",
            "paquete.msi",
            "tarea.bat",
            "tarea.cmd",
            "guion.ps1",
            "guion.vbs",
            "guion.js",
            "acceso.lnk",
            "web.url",
            "cambios.reg",
            "salvapantallas.scr",
            "app.msix",
            "macro.docm",
            "disco.iso",
        ] {
            assert_eq!(
                verdict(&format!(r"C:\Users\ana\Downloads\{name}")),
                OpenVerdict::RevealOnly,
                "{name}"
            );
        }
    }

    #[test]
    fn sin_extension_o_con_extension_doble_enganosa_no_se_ejecuta() {
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\archivo"),
            OpenVerdict::RevealOnly
        );
        // La extensión que cuenta es la última.
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\factura.pdf.exe"),
            OpenVerdict::RevealOnly
        );
        // Puntos y espacios al final se ignoran para decidir.
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\factura.exe."),
            OpenVerdict::RevealOnly
        );
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\factura.exe "),
            OpenVerdict::RevealOnly
        );
    }

    #[test]
    fn rutas_de_red_relativas_o_con_subida_se_rechazan() {
        assert_eq!(verdict(r"\\servidor\recurso\a.pdf"), OpenVerdict::Refuse);
        assert_eq!(verdict(r"\\?\C:\a.pdf"), OpenVerdict::Refuse);
        assert_eq!(verdict(r"\\.\pipe\algo"), OpenVerdict::Refuse);
        assert_eq!(verdict("descargas/a.pdf"), OpenVerdict::Refuse);
        assert_eq!(verdict("a.pdf"), OpenVerdict::Refuse);
        assert_eq!(
            verdict(r"C:\Users\ana\..\..\Windows\notepad.exe"),
            OpenVerdict::Refuse
        );
    }

    #[test]
    fn un_flujo_alterno_no_se_abre() {
        assert_eq!(
            verdict(r"C:\Users\ana\Downloads\a.pdf:secreto"),
            OpenVerdict::Refuse
        );
    }

    #[test]
    fn un_archivo_que_no_existe_no_se_abre() {
        assert_eq!(
            open_verdict(Path::new(r"C:\esta-carpeta-no-existe-tn\a.pdf")),
            OpenVerdict::Refuse
        );
    }

    #[test]
    fn mostrar_en_la_carpeta_rechaza_rutas_de_red() {
        assert!(!show_in_folder(Path::new(r"\\servidor\recurso\a.pdf")));
        assert!(!open_folder(Path::new(r"\\servidor\recurso")));
        assert!(!open_folder(Path::new("relativa")));
    }
}
