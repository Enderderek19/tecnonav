//! Icono que Windows tiene para cada tipo de archivo (el mismo que se ve en el Explorador).
//!
//! Se pregunta por un nombre inventado con la extensión («archivo.pdf») y
//! `SHGFI_USEFILEATTRIBUTES`: Windows responde por el tipo sin tocar ningún archivo del disco.

use std::{fmt, sync::Arc};

use windows::{
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
            WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
        },
        Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            CoCreateInstance, CoInitializeEx, CoUninitialize,
        },
        UI::{
            Controls::{IImageList, ILD_TRANSPARENT},
            Shell::{
                SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
                SHGetImageList, SHIL_LARGE,
            },
            WindowsAndMessaging::{DestroyIcon, HICON},
        },
    },
    core::{Error, HSTRING, Result},
};

/// Extensión más larga que se pregunta; las demás llevan el icono general.
const MAX_KIND: usize = 12;
/// Lado máximo del icono, en píxeles (32 a escala 100 %, 128 a 400 %).
const MAX_SIDE: u32 = 256;

/// Icono de un tipo de archivo: cuadrado, en BGRA premultiplicado. Copiarlo no copia la imagen.
#[derive(Clone)]
pub struct FileIcon {
    side: u32,
    pixels: Arc<[u8]>,
}

impl PartialEq for FileIcon {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pixels, &other.pixels)
    }
}

impl Eq for FileIcon {}

impl fmt::Debug for FileIcon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileIcon({} px)", self.side)
    }
}

impl FileIcon {
    /// `None` si los píxeles no cuadran con el lado.
    pub(crate) fn new(side: u32, pixels: Vec<u8>) -> Option<Self> {
        let whole = (1..=MAX_SIDE).contains(&side) && pixels.len() == (side * side * 4) as usize;
        whole.then(|| Self {
            side,
            pixels: pixels.into(),
        })
    }

    /// Lado, en píxeles.
    pub fn side(&self) -> u32 {
        self.side
    }

    /// Píxeles en BGRA premultiplicado, de arriba abajo.
    pub(crate) fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Píxeles en RGBA sin premultiplicar (como los pide un `canvas`), de arriba abajo.
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len());
        for pixel in self.pixels.as_chunks::<4>().0 {
            let alpha = u32::from(pixel[3]);
            for channel in [pixel[2], pixel[1], pixel[0]] {
                let value = (u32::from(channel) * 255 + alpha / 2)
                    .checked_div(alpha)
                    .unwrap_or(0);
                out.push(value.min(255) as u8);
            }
            out.push(pixel[3]);
        }
        out
    }
}

/// Tipo de un archivo por su nombre: la extensión en minúsculas, o vacío si no tiene o no es
/// simple (para esos vale el icono general).
pub fn file_kind(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, kind))
            if !stem.is_empty()
                && (1..=MAX_KIND).contains(&kind.len())
                && kind.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            kind.to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

/// Iconos de Windows de esos tipos, en el mismo orden. Puede tardar (lee el registro y los
/// programas de cada tipo): nunca en el hilo de interfaz.
pub fn file_icons(kinds: &[String]) -> Vec<Option<FileIcon>> {
    let Some(_com) = Com::start() else {
        return vec![None; kinds.len()];
    };
    kinds.iter().map(|kind| load(kind).ok()).collect()
}

/// COM encendido en este hilo mientras exista.
struct Com(());

impl Com {
    fn start() -> Option<Self> {
        // SAFETY: llamada sin punteros; se empareja con `CoUninitialize` al soltarlo.
        let started =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        started.is_ok().then_some(Self(()))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: cierra el `CoInitializeEx` de `Com::start`, en el mismo hilo.
        unsafe { CoUninitialize() };
    }
}

/// Icono de un tipo. Necesita COM encendido en el hilo.
fn load(kind: &str) -> Result<FileIcon> {
    let name = if kind.is_empty() {
        HSTRING::from("archivo")
    } else {
        HSTRING::from(format!("archivo.{kind}"))
    };
    let mut info = SHFILEINFOW::default();
    // SAFETY: `name` e `info` viven durante la llamada e `info` va con su tamaño.
    let found = unsafe {
        SHGetFileInfoW(
            &name,
            FILE_ATTRIBUTE_NORMAL,
            Some(&raw mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if found == 0 {
        return Err(Error::from_thread());
    }
    // SAFETY: objeto COM válido en este hilo; el icono se destruye una sola vez, abajo.
    let icon = unsafe {
        let list: IImageList = SHGetImageList(SHIL_LARGE as i32)?;
        list.GetIcon(info.iIcon, ILD_TRANSPARENT.0)?
    };
    let pixels = icon_pixels(icon);
    // SAFETY: el icono es propio y nadie más lo usa.
    let _ = unsafe { DestroyIcon(icon) };
    let (side, pixels) = pixels?;
    FileIcon::new(side, pixels).ok_or_else(Error::empty)
}

/// Lado y píxeles (BGRA premultiplicado) de un icono cuadrado.
fn icon_pixels(icon: HICON) -> Result<(u32, Vec<u8>)> {
    // SAFETY: objetos COM de WIC; `icon` es válido, los destinos viven durante las llamadas y el
    // búfer tiene el tamaño que pide `CopyPixels`.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = factory.CreateBitmapFromHICON(icon)?;
        let premultiplied = factory.CreateFormatConverter()?;
        premultiplied.Initialize(
            &bitmap,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let (mut width, mut height) = (0u32, 0u32);
        premultiplied.GetSize(&mut width, &mut height)?;
        if width != height || !(1..=MAX_SIDE).contains(&width) {
            return Err(Error::empty());
        }
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        premultiplied.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
        Ok((width, pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_tipo_es_la_extension_si_es_simple() {
        for (name, kind) in [
            ("informe.pdf", "pdf"),
            ("Foto.JPG.JPEG", "jpeg"),
            ("copia.7z", "7z"),
            ("a.backup", "backup"),
            ("sin extension", ""),
            (".env", ""),
            ("raro.ñ", ""),
            ("punto.", ""),
            ("a.b c", ""),
            ("a.muylargaextension", ""),
            ("a.b/c", ""),
        ] {
            assert_eq!(file_kind(name), kind, "{name}");
        }
    }

    #[test]
    fn los_pixeles_salen_sin_premultiplicar() {
        // BGRA premultiplicado: azul opaco, rojo a medias, transparente y uno cualquiera.
        let icon = FileIcon::new(
            2,
            vec![255, 0, 0, 255, 0, 0, 128, 128, 0, 0, 0, 0, 10, 20, 30, 255],
        )
        .unwrap();
        assert_eq!(
            icon.rgba(),
            vec![0, 0, 255, 255, 255, 0, 0, 128, 0, 0, 0, 0, 30, 20, 10, 255]
        );
        assert!(FileIcon::new(2, vec![0; 15]).is_none());
        assert!(FileIcon::new(0, Vec::new()).is_none());
        assert!(FileIcon::new(257, vec![0; 257 * 257 * 4]).is_none());
    }

    #[test]
    fn windows_da_un_icono_por_tipo() {
        let kinds: Vec<String> = ["txt", "", "tiponuncavis"].map(str::to_owned).into();
        let found = std::thread::spawn(move || file_icons(&kinds))
            .join()
            .unwrap();
        assert_eq!(found.len(), 3);
        for icon in &found {
            let icon = icon.as_ref().expect("Windows siempre tiene uno general");
            assert!(icon.side() >= 16);
            // Con algo dibujado.
            assert!(icon.pixels().as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        }
        // El de texto no es el general.
        let (text, general) = (found[0].as_ref().unwrap(), found[1].as_ref().unwrap());
        assert_ne!(text.pixels(), general.pixels());
    }
}
