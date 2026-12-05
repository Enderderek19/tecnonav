//! Ícono de la aplicación en la ventana (barra de tareas y Alt+Tab).
//!
//! Se decodifica el PNG de la marca con WIC, se reduce al tamaño que pide el sistema y se
//! convierte a `HICON`. Si algo falla, la ventana conserva el ícono por defecto.

use std::ffi::c_void;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::{
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection,
                DIB_RGB_COLORS, DeleteObject, HGDIOBJ,
            },
            Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
                WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
            },
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            HiDpi::GetSystemMetricsForDpi,
            WindowsAndMessaging::{
                CreateIconIndirect, DestroyIcon, HICON, ICON_BIG, ICON_SMALL, ICONINFO, SM_CXICON,
                SM_CXSMICON, SendMessageW, WM_SETICON,
            },
        },
    },
    core::{Error, Result},
};

/// Ícono de TECNO NAV ya dibujado para cada tamaño que usa Windows (`assets/icono/windows`).
/// Hasta 32 px es el corte de trazo grueso; desde 40 px, el dibujo maestro. Ordenado por lado.
const APP_ICONS: &[(u32, &[u8])] = &[
    (
        16,
        include_bytes!("../../../assets/icono/windows/tecnonav-16.png"),
    ),
    (
        20,
        include_bytes!("../../../assets/icono/windows/tecnonav-20.png"),
    ),
    (
        24,
        include_bytes!("../../../assets/icono/windows/tecnonav-24.png"),
    ),
    (
        32,
        include_bytes!("../../../assets/icono/windows/tecnonav-32.png"),
    ),
    (
        40,
        include_bytes!("../../../assets/icono/windows/tecnonav-40.png"),
    ),
    (
        48,
        include_bytes!("../../../assets/icono/windows/tecnonav-48.png"),
    ),
    (
        64,
        include_bytes!("../../../assets/icono/windows/tecnonav-64.png"),
    ),
    (
        256,
        include_bytes!("../../../assets/icono/windows/tecnonav-256.png"),
    ),
];

/// El dibujo para `side` píxeles: el del mismo tamaño o, si no hay, el menor de los más
/// grandes (reducir se ve mejor que ampliar). Más grande que todos: el mayor.
fn source_for(side: u32) -> &'static [u8] {
    APP_ICONS
        .iter()
        .find(|(size, _)| *size >= side)
        .or(APP_ICONS.last())
        .map_or(&[], |(_, bytes)| *bytes)
}

/// Los dos íconos que se le ponen a la ventana. Se liberan con [`release`].
#[derive(Clone, Copy, Default)]
pub struct AppIcons {
    pub big: HICON,
    pub small: HICON,
}

/// Decodifica el PNG de `bytes` y lo reduce a `side` x `side` píxeles, en BGRA premultiplicado.
fn decode_square(bytes: &[u8], side: u32) -> Result<Vec<u8>> {
    // SAFETY: objetos COM de WIC; `bytes` y el búfer de salida viven durante las llamadas, y COM
    // ya está inicializado en este hilo por `Window::create`.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        // Primero a alfa premultiplicado y luego se reduce: así los bordes no sacan halo.
        let premultiplied = factory.CreateFormatConverter()?;
        premultiplied.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&premultiplied, side, side, WICBitmapInterpolationModeFant)?;
        let stride = side * 4;
        let mut pixels = vec![0u8; (stride * side) as usize];
        scaler.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
        Ok(pixels)
    }
}

/// Convierte píxeles BGRA premultiplicados de `side` x `side` en un `HICON`.
fn icon_from_pixels(pixels: &[u8], side: u32) -> Result<HICON> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: side as i32,
        // Negativo: filas de arriba abajo, como las entrega WIC.
        biHeight: -(side as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO {
        bmiHeader: header,
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` y `bits` viven durante la llamada; con `hsection` nulo, el sistema reserva
    // la memoria de la imagen y devuelve su dirección en `bits`.
    let color = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }?;
    if bits.is_null() || pixels.len() != (side * side * 4) as usize {
        // SAFETY: el mapa de bits lo creamos arriba y no se usa después.
        let _ = unsafe { DeleteObject(HGDIOBJ(color.0)) };
        return Err(Error::from(windows::Win32::Foundation::E_INVALIDARG));
    }
    // SAFETY: `bits` apunta a `side * side * 4` bytes propios del mapa de bits y `pixels` mide
    // lo mismo (comprobado arriba); las regiones no se solapan.
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len()) };
    // SAFETY: máscara monocroma vacía (sin búfer inicial); el color lleva su propio alfa.
    let mask = unsafe { CreateBitmap(side as i32, side as i32, 1, 1, None) };
    let spec = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: color,
    };
    // SAFETY: `spec` está completa y sus mapas de bits son válidos durante la llamada.
    let icon = unsafe { CreateIconIndirect(&spec) };
    // SAFETY: el sistema copia los mapas de bits al crear el ícono; los nuestros se liberan.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(color.0));
    }
    icon
}

/// Ícono de la aplicación a `side` píxeles de lado.
fn build_icon(side: u32) -> Result<HICON> {
    let pixels = decode_square(source_for(side), side)?;
    icon_from_pixels(&pixels, side)
}

/// Tamaño, en píxeles, de un ícono del sistema para el `dpi` dado: `(grande, pequeño)`.
fn system_sizes(dpi: u32) -> (u32, u32) {
    // SAFETY: consultas sin punteros.
    let (big, small) = unsafe {
        (
            GetSystemMetricsForDpi(SM_CXICON, dpi),
            GetSystemMetricsForDpi(SM_CXSMICON, dpi),
        )
    };
    (big.max(16) as u32, small.max(16) as u32)
}

/// Pone el ícono de la marca, grande y pequeño, a la ventana `hwnd`. Devuelve los íconos
/// creados para liberarlos con [`release`]. Si algo falla, deja el ícono por defecto.
pub fn apply(hwnd: HWND, dpi: u32) -> AppIcons {
    let (big_px, small_px) = system_sizes(dpi);
    let mut icons = AppIcons::default();
    match build_icon(big_px) {
        Ok(icon) => {
            icons.big = icon;
            // SAFETY: ventana propia; el ícono vive hasta `release`.
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
        Err(err) => log::warn!("no se pudo crear el ícono grande de la ventana: {err}"),
    }
    match build_icon(small_px) {
        Ok(icon) => {
            icons.small = icon;
            // SAFETY: ventana propia; el ícono vive hasta `release`.
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
        Err(err) => log::warn!("no se pudo crear el ícono pequeño de la ventana: {err}"),
    }
    icons
}

/// Los dos íconos para el `dpi` dado, sin ponérselos a ninguna ventana. El que falle queda nulo.
pub fn build(dpi: u32) -> AppIcons {
    let (big_px, small_px) = system_sizes(dpi);
    let made = |side| {
        build_icon(side).unwrap_or_else(|err| {
            log::warn!("no se pudo crear un ícono de la aplicación: {err}");
            HICON::default()
        })
    };
    AppIcons {
        big: made(big_px),
        small: made(small_px),
    }
}

/// Libera los íconos creados por [`apply`]. Los nulos se ignoran.
pub fn release(icons: AppIcons) {
    for icon in [icons.big, icons.small] {
        if !icon.0.is_null() {
            // SAFETY: el ícono lo creamos con `CreateIconIndirect` y no se usa después.
            let _ = unsafe { DestroyIcon(icon) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side_of(bytes: &[u8]) -> u32 {
        // Ancho en la cabecera IHDR del PNG.
        u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]])
    }

    #[test]
    fn every_icon_is_a_square_png_of_its_size() {
        for (size, bytes) in APP_ICONS {
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(side_of(bytes), *size);
            assert_eq!(
                u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
                *size
            );
        }
        assert!(APP_ICONS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    #[test]
    fn picks_the_exact_or_next_larger_drawing() {
        assert_eq!(side_of(source_for(16)), 16);
        assert_eq!(side_of(source_for(32)), 32);
        // 150 % de escala: 24 px para el pequeño y 48 para el grande.
        assert_eq!(side_of(source_for(24)), 24);
        assert_eq!(side_of(source_for(48)), 48);
        assert_eq!(side_of(source_for(36)), 40);
        assert_eq!(side_of(source_for(96)), 256);
        assert_eq!(side_of(source_for(512)), 256);
    }
}
