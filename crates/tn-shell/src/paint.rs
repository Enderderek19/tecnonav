//! Dibujo de la interfaz con Direct2D y DirectWrite. Solo colores planos de la marca.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, HWND, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject,
        },
        Graphics::{
            Direct2D::{
                Common::{
                    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
                },
                D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS,
                D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory,
                ID2D1HwndRenderTarget, ID2D1RenderTarget, ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
                DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
                WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
            },
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::WindowsAndMessaging::GetClientRect,
    },
    core::{Error, Result, w},
};

use crate::{
    ConnectionMark, ShieldState, TabAudio, Theme,
    anim::{self, Anim},
    avatar::{self, AvatarArt},
    curtain,
    icons::{Glyph, Icon, IconSet},
    layout::{self, DropSlot, Layout, RectF, Target},
    theme::{CLOSE_HOVER, CLOSE_HOVER_ICON, danger_ink, lerp_color},
};

/// Color a partir de `0xRRGGBB` y opacidad.
const fn rgb(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

const DISABLED_OPACITY: f32 = 0.40;
/// Diámetro del avatar del selector de contexto (círculo de su color con la inicial).
const CONTEXT_DOT: f32 = 20.0;
/// Cuánto se acerca al blanco el color de un contexto en el tema nocturno.
const CONTEXT_DARK_LIFT: f32 = 0.4;
/// Contador del escudo: alto de la píldora.
const BADGE_HEIGHT: f32 = 16.0;
/// Texto del contador sobre el teal: navy profundo de la marca.
const BADGE_INK: u32 = crate::theme::NAVY_DEEP;
const CLOSE_RADIUS: f32 = 6.0;
/// Radio del campo de dirección y de los botones circulares: la mitad de su alto.
const PILL_RADIUS: f32 = 18.0;
/// Mayor lado, en píxeles, de un ícono de sitio que se acepta decodificar.
const MAX_ICON_SIDE: u32 = 512;
/// Mayor tamaño, en bytes, de un ícono de sitio que se acepta decodificar.
const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;

// El símbolo de la marca reducido a 528 px de ancho: lo más grande que se dibuja (132 DIP en la
// cortina, a escala 400 %). El original de 1343 px pesaba 116 KB en el ejecutable.
const SYMBOL_WHITE: &[u8] = include_bytes!("../../../assets/brand/interfaz/simbolo_blanco_528.png");
const SYMBOL_COLOR: &[u8] = include_bytes!("../../../assets/brand/interfaz/simbolo_color_528.png");

/// Color de un contexto tal como se pinta: en el tema nocturno se aclara para que un color
/// oscuro (el navy de la marca) se vea sobre la barra oscura.
pub(crate) fn context_ink(color: u32, theme: Theme) -> u32 {
    match theme {
        Theme::Light => color,
        Theme::Dark => lerp_color(color, 0xFFFFFF, CONTEXT_DARK_LIFT),
    }
}

/// Texto sobre un avatar de color `hex`: navy profundo si el fondo es claro, blanco si no.
pub(crate) fn avatar_ink(hex: u32) -> u32 {
    let ch = |s: u32| ((hex >> s) & 0xFF) as f32 / 255.0;
    let luma = 0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0);
    if luma > 0.6 { BADGE_INK } else { 0xFFFFFF }
}

/// Clave, en la memoria de títulos dispuestos, del nombre de un grupo: no choca con los
/// identificadores de pestaña, que crecen desde cero.
fn group_title_key(group: u64) -> u64 {
    u64::MAX - group
}

/// Claves de los rótulos fijos de la barra en la misma memoria.
const CONNECTION_TITLE_KEY: u64 = u64::MAX / 2;
const PROFILE_TITLE_KEY: u64 = u64::MAX / 2 - 1;

/// Una pestaña lista para dibujar.
pub struct TabView<'a> {
    pub id: u64,
    pub title: &'a str,
    /// Bytes del ícono del sitio.
    pub icon: Option<&'a Rc<[u8]>>,
    pub loading: bool,
    pub active: bool,
    /// Crecimiento del indicador de la pestaña activa, de 0 a 1.
    pub indicator: f32,
    /// Bocina de la pestaña.
    pub audio: TabAudio,
    /// Fijada: solo el ícono (o el globo si el sitio no tiene).
    pub pinned: bool,
}

/// Etiqueta de un grupo lista para dibujar; va en el mismo orden que `Layout::labels`.
pub struct GroupView<'a> {
    pub id: u64,
    /// Lo que dice la etiqueta: el nombre o, sin nombre, cuántas pestañas tiene.
    pub label: &'a str,
    /// Color ya resuelto para el tema (`0xRRGGBB`).
    pub rgb: u32,
    /// El texto sobre el color debe ser oscuro; si no, claro.
    pub dark_text: bool,
}

/// Pestaña que se arrastra: la que sigue al puntero y el lugar al que caería.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabDragView {
    /// Índice de la pestaña arrastrada (o de la etiqueta del grupo, si `group`).
    pub src: usize,
    /// Se arrastra un grupo entero: etiqueta y pestañas siguen al puntero.
    pub group: bool,
    /// Borde de la marca de inserción (DIP); con ella las demás piezas no se corren.
    pub indicator: Option<f32>,
    /// Lugar donde quedaría; las demás pestañas se corren para dejárselo.
    pub slot: usize,
    /// Borde izquierdo de la pestaña arrastrada, en DIP de pantalla.
    pub left: f32,
}

/// Todo lo necesario para pintar un cuadro de la interfaz.
pub struct Scene<'a> {
    pub layout: &'a Layout,
    pub tabs: &'a [TabView<'a>],
    /// Grupos de pestañas, uno por etiqueta de la disposición.
    pub groups: &'a [GroupView<'a>],
    pub theme: Theme,
    pub hover: Target,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub loading: bool,
    /// Botón del escudo de la pestaña activa.
    pub shield: ShieldState,
    /// Color `0xRRGGBB` del contexto de la pestaña activa (selector de contexto).
    pub context_color: u32,
    /// Dibujo del avatar de ese contexto.
    pub context_art: Rc<AvatarArt>,
    pub anim: &'a Anim,
    /// Instante del cuadro, en milisegundos.
    pub now: u64,
    /// Las animaciones del sistema están activas.
    pub animate: bool,
    /// La ventana está maximizada: el botón del medio muestra "restaurar".
    pub maximized: bool,
    /// Selector de persona visible: la franja solo lleva la zona de arrastre, el símbolo y los
    /// botones de ventana (sin pestañas, botón + ni barra de herramientas).
    pub gate: bool,
    /// Marcadores de la barra de marcadores, en el mismo orden que `layout.bookmarks`.
    pub bookmarks: &'a [BookmarkView<'a>],
    /// La barra tiene un botón de desborde (hay marcadores que no caben).
    pub bookmarks_overflow: bool,
    /// Arrastre de un marcador de la barra: el que se arrastra y dónde caería.
    pub bk_drag: Option<(usize, Option<DropSlot>)>,
    /// Arrastre de una pestaña de la franja.
    pub tab_drag: Option<TabDragView>,
    /// Estrella del campo de dirección: `None` oculta (página interna), `Some(true)` llena (la
    /// página ya está guardada).
    pub star: Option<bool>,
    /// Señal de conexión sin cifrar.
    pub connection: ConnectionMark,
    /// Nombre del perfil junto a su círculo; vacío si no se escribe.
    pub profile: &'a str,
    /// Muestra la llave del gestor de contraseñas (la página tiene campo de contraseña).
    pub key: bool,
    /// Zoom de la página activa en por ciento cuando no es 100 (indicador junto a la estrella);
    /// `None` con el zoom normal.
    pub zoom: Option<u32>,
    /// Avance de las descargas en curso (0 a 1) para la barrita del botón de descargas; `None`
    /// si no hay ninguna en curso.
    pub downloads_progress: Option<f32>,
}

/// Barrita de avance del botón de descargas: ancho, alto y distancia al borde inferior, en DIP.
const DOWNLOAD_BAR_WIDTH: f32 = 18.0;
const DOWNLOAD_BAR_HEIGHT: f32 = 3.0;
const DOWNLOAD_BAR_BOTTOM: f32 = 3.0;

/// Un marcador de la barra, para dibujarlo.
#[derive(Debug, Clone, Copy)]
pub struct BookmarkView<'a> {
    /// Identificador del marcador, para reusar su etiqueta y su ícono dispuestos.
    pub id: u64,
    pub title: &'a str,
    pub is_folder: bool,
    /// Ícono del sitio (bytes de imagen) de un enlace; `None` si no tiene. En una carpeta se
    /// ignora: va el ícono de carpeta.
    pub favicon: Option<&'a Rc<[u8]>>,
}

/// Símbolo de la marca ya decodificado para un tema y una escala.
struct SymbolCache {
    theme: Theme,
    /// Ancho en píxeles físicos para el que se decodificó.
    width_px: u32,
    /// `None` si no se pudo decodificar; así no se reintenta en cada pintura.
    bitmap: Option<ID2D1Bitmap>,
}

/// Ícono de sitio ya decodificado de una pestaña.
struct TabIcon {
    /// Bytes de origen: si el `Rc` cambia, se vuelve a decodificar.
    source: Rc<[u8]>,
    /// `None` si no se pudo decodificar; así no se reintenta en cada pintura.
    bitmap: Option<ID2D1Bitmap>,
}

/// Título de una pestaña ya dispuesto (medido y recortado con puntos suspensivos). Se reusa
/// mientras no cambien el texto ni el tamaño de su hueco: así un cuadro de animación no vuelve
/// a medir el texto.
struct TitleLayout {
    text: String,
    size: (f32, f32),
    layout: IDWriteTextLayout,
}

/// Destino de dibujo y recursos asociados.
/// Copia en memoria de la franja (mapa de bits de 32 bits del tamaño de la franja). Direct2D
/// dibuja ahí y a la ventana se copia con `BitBlt`, que Windows recorta a la zona por repintar.
/// Ligado al contexto de la ventana en cada cuadro, `BindDC`, `BeginDraw` y `EndDraw` costaban
/// unos 1,8 millones de ciclos por cuadro, aunque solo girara un arco de 16 px.
struct Backbuffer {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    size: (u32, u32),
}

impl Backbuffer {
    fn new(window_dc: HDC, size: (u32, u32)) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0 as i32,
                // Negativo: filas de arriba abajo.
                biHeight: -(size.1 as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `window_dc` es el contexto vivo de `BeginPaint`; el contexto y el mapa de bits
        // creados aquí quedan a cargo de `Backbuffer`, que los suelta en `Drop`. `bits` no se usa
        // (Direct2D y GDI escriben por el contexto).
        unsafe {
            let dc = CreateCompatibleDC(Some(window_dc));
            if dc.is_invalid() {
                return Err(Error::from_thread());
            }
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(bitmap) => bitmap,
                Err(err) => {
                    let _ = DeleteDC(dc);
                    return Err(err);
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                previous,
                size,
            })
        }
    }
}

impl Drop for Backbuffer {
    fn drop(&mut self) {
        // SAFETY: contexto y mapa de bits propios, creados en `new`; se devuelve el objeto que
        // tenía el contexto antes de borrar el mapa de bits.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub struct Renderer {
    target: ID2D1DCRenderTarget,
    /// Copia en memoria donde dibuja `target`; se rehace al cambiar el tamaño de la franja. Va
    /// después de `target` para soltarse después de él.
    back: RefCell<Option<Backbuffer>>,
    brush: ID2D1SolidColorBrush,
    dwrite: IDWriteFactory,
    title_format: IDWriteTextFormat,
    /// Cifras del contador del escudo, centradas.
    badge_format: IDWriteTextFormat,
    /// Cifras del indicador de zoom (IBM Plex Mono si está instalada), centradas.
    mono_format: IDWriteTextFormat,
    icons: IconSet,
    dpi: Cell<u32>,
    /// Íconos de sitio por id de pestaña. Vive con el destino: al recrearlo se vacía.
    tab_icons: RefCell<HashMap<u64, TabIcon>>,
    /// Símbolos de la barra de título, uno por tema usado (así un cambio de tema no decodifica).
    symbol: RefCell<Vec<SymbolCache>>,
    /// Títulos dispuestos por id de pestaña; se sueltan los de pestañas que ya no existen.
    titles: RefCell<HashMap<u64, TitleLayout>>,
    /// Etiquetas dispuestas de la barra de marcadores, por id de marcador.
    bk_labels: RefCell<HashMap<u64, TitleLayout>>,
    /// Íconos de sitio decodificados de la barra de marcadores, por id de marcador.
    bk_icons: RefCell<HashMap<u64, TabIcon>>,
    /// Fábrica de WIC para decodificar íconos y símbolos. Se crea con el primer uso y se
    /// reutiliza (R11): antes cada ícono creaba la suya.
    wic: RefCell<Option<IWICImagingFactory>>,
    /// Zona que se está repintando (dibujo por regiones); lo que cae fuera no se dibuja.
    area: Cell<Option<RectF>>,
    /// El destino no tiene un cuadro completo y vigente (recién creado, cambiado de tamaño o
    /// de escala): el próximo dibujo es completo aunque pidan solo unas regiones.
    stale: Cell<bool>,
    /// Tamaño actual del destino en píxeles: ancho del área cliente y alto de la franja.
    size: Cell<(u32, u32)>,
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut rect = RECT::default();
    // SAFETY: `rect` es un destino válido durante la llamada.
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    (
        (rect.right - rect.left).max(1) as u32,
        (rect.bottom - rect.top).max(1) as u32,
    )
}

/// Destino de la franja de la ventana principal: por procesador y ligado (`BindDC`) a una copia
/// en memoria del tamaño de la franja, no a toda el área cliente (debajo está la vista web, que
/// la tapa). Así tecnonav.exe no crea un dispositivo de Direct3D (unos 30 MB privados, R4) y cada
/// cuadro copia a la ventana solo lo que se repintó: el contexto de `BeginPaint` ya viene
/// recortado a la región inválida.
fn create_strip_target(factory: &ID2D1Factory, dpi: u32) -> Result<ID2D1DCRenderTarget> {
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        // Formato fijo que pide un destino de contexto de dispositivo; sin alfa, con ClearType.
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        ..Default::default()
    };
    // SAFETY: las propiedades viven durante la llamada.
    let target = unsafe { factory.CreateDCRenderTarget(&props)? };
    // SAFETY: llamada sin punteros sobre un destino recién creado.
    unsafe { target.SetDpi(dpi as f32, dpi as f32) };
    Ok(target)
}

/// Destino de dibujo de una ventana, a la escala `dpi`. Con `retain` el destino conserva el
/// cuadro anterior al presentar, para poder repintar solo una parte.
fn create_target(
    factory: &ID2D1Factory,
    hwnd: HWND,
    dpi: u32,
    retain: bool,
) -> Result<ID2D1HwndRenderTarget> {
    let (width, height) = client_size(hwnd);
    // Formato de píxel y modo alfa sin especificar: Direct2D elige los de la ventana.
    let props = D2D1_RENDER_TARGET_PROPERTIES::default();
    let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
        hwnd,
        pixelSize: D2D_SIZE_U { width, height },
        // Sin esperar al retrazo en cada pintura: el escritorio ya compone la ventana. Esa
        // espera frenaba justo el cuadro de la cortina en que se repinta la interfaz.
        presentOptions: if retain {
            D2D1_PRESENT_OPTIONS(
                D2D1_PRESENT_OPTIONS_IMMEDIATELY.0 | D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS.0,
            )
        } else {
            D2D1_PRESENT_OPTIONS_IMMEDIATELY
        },
    };
    // SAFETY: las propiedades viven durante la llamada y `hwnd` es una ventana viva.
    let target = unsafe { factory.CreateHwndRenderTarget(&props, &hwnd_props)? };
    // SAFETY: llamada sin punteros sobre un destino recién creado.
    unsafe { target.SetDpi(dpi as f32, dpi as f32) };
    Ok(target)
}

fn resize_target(target: &ID2D1HwndRenderTarget, width: u32, height: u32) -> Result<()> {
    let size = D2D_SIZE_U {
        width: width.max(1),
        height: height.max(1),
    };
    // SAFETY: `size` es válido durante la llamada.
    unsafe { target.Resize(&size) }
}

impl Renderer {
    /// `height` es el alto de la franja en píxeles; el ancho es el del área cliente.
    pub fn new(hwnd: HWND, dpi: u32, height: u32) -> Result<Self> {
        let width = client_size(hwnd).0;
        // SAFETY: crea objetos COM de dibujo; todos los punteros pasados viven durante cada llamada.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let target = create_strip_target(&factory, dpi)?;
            let brush = target.CreateSolidColorBrush(&rgb(0, 1.0), None)?;

            let title_format = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.0,
                w!("es-ES"),
            )?;
            title_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            title_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let ellipsis = dwrite.CreateEllipsisTrimmingSign(&title_format)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            title_format.SetTrimming(&trimming, &ellipsis)?;

            let badge_format = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!("es-ES"),
            )?;
            badge_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            badge_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            badge_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;

            let mono_family = crate::gdi::family(crate::gdi::MONO);
            let mono_format = dwrite.CreateTextFormat(
                &mono_family,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("es-ES"),
            )?;
            mono_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            mono_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            mono_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;

            let icons = IconSet::new(&factory)?;
            Ok(Self {
                target,
                back: RefCell::new(None),
                brush,
                dwrite,
                title_format,
                badge_format,
                mono_format,
                icons,
                dpi: Cell::new(dpi),
                tab_icons: RefCell::new(HashMap::new()),
                symbol: RefCell::new(Vec::new()),
                titles: RefCell::new(HashMap::new()),
                bk_labels: RefCell::new(HashMap::new()),
                bk_icons: RefCell::new(HashMap::new()),
                wic: RefCell::new(None),
                area: Cell::new(None),
                stale: Cell::new(true),
                size: Cell::new((width.max(1), height.max(1))),
            })
        }
    }

    /// Ajusta el destino al ancho del área cliente y al alto de la franja, en píxeles; si no
    /// cambió, no hace nada. El tamaño se aplica al ligar el destino en el próximo cuadro.
    pub fn resize(&self, width: u32, height: u32) {
        let size = (width.max(1), height.max(1));
        if self.size.replace(size) != size {
            // Con otro tamaño hace falta el cuadro completo.
            self.stale.set(true);
        }
    }

    pub fn set_dpi(&self, dpi: u32) {
        self.stale.set(true);
        // SAFETY: llamada sin punteros sobre un destino válido.
        unsafe { self.target.SetDpi(dpi as f32, dpi as f32) };
        if self.dpi.replace(dpi) != dpi {
            // Los íconos se reducen al tamaño final en píxeles: hay que rehacerlos.
            self.tab_icons.borrow_mut().clear();
        }
    }

    /// Deja en caché el ícono de cada pestaña y suelta los de pestañas que ya no existen o
    /// cuyos bytes cambiaron. Decodifica solo lo que falta.
    fn sync_tab_icons(&self, tabs: &[TabView<'_>]) {
        let mut cache = self.tab_icons.borrow_mut();
        cache.retain(|id, entry| {
            tabs.iter().any(|t| {
                t.id == *id && t.icon.is_some_and(|bytes| Rc::ptr_eq(bytes, &entry.source))
            })
        });
        let px = (layout::TAB_ICON_SIZE * self.dpi.get() as f32 / 96.0).round() as u32;
        for tab in tabs {
            let Some(bytes) = tab.icon else { continue };
            if cache.contains_key(&tab.id) {
                continue;
            }
            let bitmap = match self
                .wic_factory()
                .and_then(|wic| load_tab_icon(&wic, &self.target, bytes, px.max(1)))
            {
                Ok(bitmap) => Some(bitmap),
                Err(err) => {
                    log::debug!("ícono de sitio descartado: {err}");
                    None
                }
            };
            cache.insert(
                tab.id,
                TabIcon {
                    source: Rc::clone(bytes),
                    bitmap,
                },
            );
        }
    }

    /// La pestaña `id` tiene un ícono decodificado listo para dibujar.
    fn has_tab_icon(&self, id: u64) -> bool {
        self.tab_icons
            .borrow()
            .get(&id)
            .is_some_and(|e| e.bitmap.is_some())
    }

    /// Dibuja el ícono de la pestaña `id` centrado en `slot`, si lo tiene.
    fn draw_tab_icon(&self, id: u64, slot: RectF) {
        if self.culled(slot) {
            return;
        }
        let cache = self.tab_icons.borrow();
        let Some(bitmap) = cache.get(&id).and_then(|e| e.bitmap.as_ref()) else {
            return;
        };
        // SAFETY: llamada sin punteros sobre un bitmap válido.
        let size = unsafe { bitmap.GetPixelSize() };
        let scale = self.dpi.get() as f32 / 96.0;
        let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
        // Se alinea a píxeles físicos para que no se vea borroso.
        let snap = |v: f32| (v * scale).round() / scale;
        let x = snap(slot.x + (slot.width - w) / 2.0);
        let y = snap(slot.y + (slot.height - h) / 2.0);
        let dest = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        // SAFETY: destino y bitmap válidos; `dest` vive durante la llamada.
        unsafe {
            self.target.DrawBitmap(
                bitmap,
                Some(&dest),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    /// Deja listo el símbolo de la marca para `theme` a la escala vigente. Es público para
    /// poder prepararlo antes de una cortina, cuando decodificarlo no se nota.
    /// La fábrica de WIC de este dibujo, creada la primera vez que hace falta.
    fn wic_factory(&self) -> Result<IWICImagingFactory> {
        if let Some(factory) = self.wic.borrow().as_ref() {
            return Ok(factory.clone());
        }
        let factory = create_wic_factory()?;
        *self.wic.borrow_mut() = Some(factory.clone());
        Ok(factory)
    }

    pub fn sync_symbol(&self, theme: Theme) {
        let width_px = (layout::SYMBOL_WIDTH * self.dpi.get() as f32 / 96.0).round() as u32;
        let mut cache = self.symbol.borrow_mut();
        // Los de otra escala ya no sirven.
        cache.retain(|c| c.width_px == width_px);
        if cache.iter().any(|c| c.theme == theme) {
            return;
        }
        let bytes = match theme {
            Theme::Dark => SYMBOL_WHITE,
            Theme::Light => SYMBOL_COLOR,
        };
        let bitmap = match self
            .wic_factory()
            .and_then(|wic| load_symbol(&wic, &self.target, bytes, width_px.max(1)))
        {
            Ok(bitmap) => Some(bitmap),
            Err(err) => {
                log::warn!("no se pudo cargar el símbolo de la barra de título: {err}");
                None
            }
        };
        cache.push(SymbolCache {
            theme,
            width_px,
            bitmap,
        });
    }

    /// Dibuja el símbolo de la marca dentro de `slot`, centrado y alineado a píxeles.
    fn draw_symbol(&self, theme: Theme, slot: RectF) {
        if self.culled(slot) {
            return;
        }
        let cache = self.symbol.borrow();
        let Some(bitmap) = cache
            .iter()
            .find(|c| c.theme == theme)
            .and_then(|c| c.bitmap.as_ref())
        else {
            return;
        };
        // SAFETY: llamada sin punteros sobre un bitmap válido.
        let size = unsafe { bitmap.GetPixelSize() };
        let scale = self.dpi.get() as f32 / 96.0;
        let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
        let snap = |v: f32| (v * scale).round() / scale;
        let x = snap(slot.x + (slot.width - w) / 2.0);
        let y = snap(slot.y + (slot.height - h) / 2.0);
        let dest = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        // SAFETY: destino y bitmap válidos; `dest` vive durante la llamada.
        unsafe {
            self.target.DrawBitmap(
                bitmap,
                Some(&dest),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    fn color(&self, hex: u32, opacity: f32) -> ID2D1Brush {
        // SAFETY: el pincel es válido; el color vive durante la llamada.
        unsafe {
            self.brush.SetColor(&rgb(hex, 1.0));
            self.brush.SetOpacity(opacity);
        }
        self.brush.clone().into()
    }

    fn rt(&self) -> ID2D1RenderTarget {
        self.target.clone().into()
    }

    /// `r` queda fuera de la zona que se repinta: no hace falta dibujarlo. El margen cubre el
    /// borde suavizado, que sale un poco del rectángulo.
    fn culled(&self, r: RectF) -> bool {
        self.area
            .get()
            .is_some_and(|a| !a.intersects(r.inflate(2.0)))
    }

    fn fill_rect(&self, r: RectF, hex: u32) {
        if self.culled(r) {
            return;
        }
        let brush = self.color(hex, 1.0);
        // SAFETY: destino y pincel válidos; el rectángulo vive durante la llamada.
        unsafe { self.target.FillRectangle(&d2d_rect(r), &brush) };
    }

    fn fill_rounded(&self, r: RectF, radius: f32, hex: u32, opacity: f32) {
        if opacity <= 0.0 || self.culled(r) {
            return;
        }
        let brush = self.color(hex, opacity);
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d_rect(r),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: destino y pincel válidos; `rounded` vive durante la llamada.
        unsafe { self.target.FillRoundedRectangle(&rounded, &brush) };
    }

    fn stroke_rounded(&self, r: RectF, radius: f32, width: f32, hex: u32) {
        if self.culled(r) {
            return;
        }
        let brush = self.color(hex, 1.0);
        // El trazo se centra en el borde: se reduce el rectángulo para que quede por dentro.
        let half = width / 2.0;
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d_rect(RectF::new(
                r.x + half,
                r.y + half,
                r.width - width,
                r.height - width,
            )),
            radiusX: (radius - half).max(0.0),
            radiusY: (radius - half).max(0.0),
        };
        // SAFETY: destino y pincel válidos; `rounded` vive durante la llamada.
        unsafe {
            self.target
                .DrawRoundedRectangle(&rounded, &brush, width, None)
        };
    }

    /// Dibuja el título de la pestaña `id` en `r`, recortado a ese rectángulo. Equivale a
    /// `DrawText` con el formato de títulos, pero reusa la disposición del cuadro anterior.
    fn draw_title(&self, id: u64, text: &str, r: RectF, hex: u32) {
        if r.width <= 0.0 || r.height <= 0.0 || self.culled(r) {
            return;
        }
        let size = (r.width, r.height);
        let mut titles = self.titles.borrow_mut();
        let fresh = titles
            .get(&id)
            .is_some_and(|t| t.size == size && t.text == text);
        if !fresh {
            let wide: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: fábrica y formato válidos; `wide` vive durante la llamada.
            let created = unsafe {
                self.dwrite
                    .CreateTextLayout(&wide, &self.title_format, r.width, r.height)
            };
            match created {
                Ok(layout) => {
                    titles.insert(
                        id,
                        TitleLayout {
                            text: text.to_owned(),
                            size,
                            layout,
                        },
                    );
                }
                Err(err) => {
                    titles.remove(&id);
                    log::debug!("no se pudo disponer el título de una pestaña: {err}");
                    return;
                }
            }
        }
        let Some(title) = titles.get(&id) else {
            return;
        };
        let brush = self.color(hex, 1.0);
        // Punto de Direct2D: su tipo viene de `windows_numerics` (no reexportado), como en
        // `icons.rs`.
        let mut origin = D2D1_ELLIPSE::default().point;
        origin.X = r.x;
        origin.Y = r.y;
        // SAFETY: destino, disposición y pincel válidos; `origin` vive durante la llamada.
        unsafe {
            self.target
                .DrawTextLayout(origin, &title.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }

    /// Suelta los títulos dispuestos de pestañas que ya no existen.
    fn sync_titles(&self, tabs: &[TabView<'_>], groups: &[GroupView<'_>]) {
        self.titles.borrow_mut().retain(|id, _| {
            *id == CONNECTION_TITLE_KEY
                || *id == PROFILE_TITLE_KEY
                || tabs.iter().any(|t| t.id == *id)
                || groups.iter().any(|g| group_title_key(g.id) == *id)
        });
    }

    /// Ancho del texto `text` en DIP con el formato de títulos, para disponer la barra de
    /// marcadores. Si DirectWrite falla, una estimación por número de caracteres.
    pub fn measure_label(&self, text: &str) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: fábrica y formato válidos; `wide` vive durante la llamada.
        let created = unsafe {
            self.dwrite.CreateTextLayout(
                &wide,
                &self.title_format,
                10_000.0,
                layout::BOOKMARK_ITEM_HEIGHT,
            )
        };
        match created {
            Ok(layout) => {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                // SAFETY: `metrics` es un destino válido durante la llamada.
                if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
                    metrics.width
                } else {
                    text.chars().count() as f32 * 7.0
                }
            }
            Err(_) => text.chars().count() as f32 * 7.0,
        }
    }

    /// Suelta las etiquetas dispuestas de marcadores que ya no están en la barra.
    fn sync_bk_labels(&self, items: &[BookmarkView<'_>]) {
        self.bk_labels
            .borrow_mut()
            .retain(|id, _| items.iter().any(|b| b.id == *id));
    }

    /// Decodifica (una sola vez) los íconos de sitio de los marcadores de la barra y suelta los
    /// que ya no están o cambiaron de bytes.
    fn sync_bk_icons(&self, items: &[BookmarkView<'_>]) {
        let mut cache = self.bk_icons.borrow_mut();
        cache.retain(|id, entry| {
            items.iter().any(|b| {
                b.id == *id
                    && b.favicon
                        .is_some_and(|bytes| Rc::ptr_eq(bytes, &entry.source))
            })
        });
        let px = (layout::BOOKMARK_ICON_SIZE * self.dpi.get() as f32 / 96.0).round() as u32;
        for item in items {
            let Some(bytes) = item.favicon else { continue };
            if item.is_folder || cache.contains_key(&item.id) {
                continue;
            }
            let bitmap = match self
                .wic_factory()
                .and_then(|wic| load_tab_icon(&wic, &self.target, bytes, px.max(1)))
            {
                Ok(bitmap) => Some(bitmap),
                Err(err) => {
                    log::debug!("ícono de marcador descartado: {err}");
                    None
                }
            };
            cache.insert(
                item.id,
                TabIcon {
                    source: Rc::clone(bytes),
                    bitmap,
                },
            );
        }
    }

    /// El marcador `id` tiene un ícono de sitio decodificado listo para dibujar.
    fn has_bk_icon(&self, id: u64) -> bool {
        self.bk_icons
            .borrow()
            .get(&id)
            .is_some_and(|e| e.bitmap.is_some())
    }

    /// Dibuja el ícono de sitio del marcador `id` centrado en `slot`.
    fn draw_bk_icon(&self, id: u64, slot: RectF) {
        if self.culled(slot) {
            return;
        }
        let cache = self.bk_icons.borrow();
        let Some(bitmap) = cache.get(&id).and_then(|e| e.bitmap.as_ref()) else {
            return;
        };
        // SAFETY: llamada sin punteros sobre un bitmap válido.
        let size = unsafe { bitmap.GetPixelSize() };
        let scale = self.dpi.get() as f32 / 96.0;
        let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
        let snap = |v: f32| (v * scale).round() / scale;
        let x = snap(slot.x + (slot.width - w) / 2.0);
        let y = snap(slot.y + (slot.height - h) / 2.0);
        let dest = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        // SAFETY: destino y bitmap válidos; `dest` vive durante la llamada.
        unsafe {
            self.target.DrawBitmap(
                bitmap,
                Some(&dest),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    /// Dibuja la etiqueta de un marcador, recortada con puntos suspensivos, reusando su
    /// disposición mientras no cambien el texto ni el hueco.
    fn draw_bookmark_label(&self, id: u64, text: &str, r: RectF, hex: u32) {
        if r.width <= 0.0 || r.height <= 0.0 || self.culled(r) {
            return;
        }
        let size = (r.width, r.height);
        let mut labels = self.bk_labels.borrow_mut();
        let fresh = labels
            .get(&id)
            .is_some_and(|t| t.size == size && t.text == text);
        if !fresh {
            let wide: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: fábrica y formato válidos; `wide` vive durante la llamada.
            let created = unsafe {
                self.dwrite
                    .CreateTextLayout(&wide, &self.title_format, r.width, r.height)
            };
            match created {
                Ok(layout) => {
                    labels.insert(
                        id,
                        TitleLayout {
                            text: text.to_owned(),
                            size,
                            layout,
                        },
                    );
                }
                Err(err) => {
                    labels.remove(&id);
                    log::debug!("no se pudo disponer la etiqueta de un marcador: {err}");
                    return;
                }
            }
        }
        let Some(label) = labels.get(&id) else {
            return;
        };
        let brush = self.color(hex, 1.0);
        let mut origin = D2D1_ELLIPSE::default().point;
        origin.X = r.x;
        origin.Y = r.y;
        // SAFETY: destino, disposición y pincel válidos; `origin` vive durante la llamada.
        unsafe {
            self.target
                .DrawTextLayout(origin, &label.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }

    /// Ícono de carpeta: cuerpo y una pestañita, en color plano.
    fn draw_folder_icon(&self, r: RectF, hex: u32) {
        let tab = RectF::new(r.x, r.y + r.height * 0.14, r.width * 0.5, r.height * 0.26);
        let body = RectF::new(r.x, r.y + r.height * 0.3, r.width, r.height * 0.58);
        self.fill_rounded(tab, 1.5, hex, 1.0);
        self.fill_rounded(body, 2.0, hex, 1.0);
    }

    /// Enlace sin ícono de sitio: un globo de línea (círculo, meridiano y ecuador).
    fn draw_globe_icon(&self, r: RectF, hex: u32) {
        if r.width <= 0.0 || self.culled(r) {
            return;
        }
        let brush = self.color(hex, 1.0);
        let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let radius = r.width.min(r.height) / 2.0 - 1.0;
        let mut ellipse = D2D1_ELLIPSE::default();
        ellipse.point.X = cx;
        ellipse.point.Y = cy;
        ellipse.radiusY = radius;
        let mut from = D2D1_ELLIPSE::default().point;
        from.X = cx - radius;
        from.Y = cy;
        let mut to = from;
        to.X = cx + radius;
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            ellipse.radiusX = radius;
            self.target.DrawEllipse(&ellipse, &brush, 1.2, None);
            ellipse.radiusX = radius * 0.45;
            self.target.DrawEllipse(&ellipse, &brush, 1.2, None);
            self.target.DrawLine(from, to, &brush, 1.2, None);
        }
    }

    /// Texto corto centrado en `r` (el indicador `»` del desborde).
    fn draw_centered_text(&self, r: RectF, text: &str, hex: u32) {
        if self.culled(r) {
            return;
        }
        let brush = self.color(hex, 1.0);
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: destino, formato y pincel válidos; `wide` y el rectángulo viven durante la llamada.
        unsafe {
            self.target.DrawText(
                &wide,
                &self.badge_format,
                &d2d_rect(r),
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Cifra del indicador de zoom centrada en `r`.
    fn draw_zoom_label(&self, r: RectF, text: &str, hex: u32) {
        if self.culled(r) {
            return;
        }
        let brush = self.color(hex, 1.0);
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: destino, formato y pincel válidos; `wide` y el rectángulo viven durante la llamada.
        unsafe {
            self.target.DrawText(
                &wide,
                &self.mono_format,
                &d2d_rect(r),
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Texto de ayuda a la izquierda de `r` (la barra de marcadores vacía).
    fn draw_hint(&self, r: RectF, text: &str, hex: u32) {
        if r.width <= 0.0 || self.culled(r) {
            return;
        }
        let brush = self.color(hex, 1.0);
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: destino, formato y pincel válidos; `wide` y el rectángulo viven durante la llamada.
        unsafe {
            self.target.DrawText(
                &wide,
                &self.title_format,
                &d2d_rect(r),
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Barra de marcadores, bajo la barra de carga.
    fn draw_bookmarks_bar(&self, scene: &Scene<'_>) {
        let l = scene.layout;
        let Some(bar) = l.bookmarks_bar else {
            return;
        };
        let pal = scene.theme.palette();
        // Separador fino entre la barra y el contenido web.
        self.fill_rect(
            RectF::new(bar.x, bar.bottom() - 1.0, bar.width, 1.0),
            pal.line,
        );
        self.sync_bk_labels(scene.bookmarks);
        self.sync_bk_icons(scene.bookmarks);
        if scene.bookmarks.is_empty() && !scene.bookmarks_overflow {
            let hint = RectF::new(
                bar.x + layout::BOOKMARK_BAR_LEFT + 2.0,
                bar.y,
                (bar.width - 2.0 * layout::BOOKMARK_BAR_LEFT).max(0.0),
                bar.height - 1.0,
            );
            self.draw_hint(
                hint,
                "Sus marcadores aparecerán aquí. Guarde una página con Ctrl+D.",
                pal.muted,
            );
            return;
        }
        for (i, (bk, geo)) in scene.bookmarks.iter().zip(&l.bookmarks).enumerate() {
            if scene.hover == Target::Bookmark(i) {
                self.fill_rounded(geo.rect, layout::BOOKMARK_ITEM_RADIUS, pal.hover, 1.0);
            }
            if bk.is_folder {
                self.draw_folder_icon(geo.icon, pal.muted);
            } else if self.has_bk_icon(bk.id) {
                self.draw_bk_icon(bk.id, geo.icon);
            } else {
                self.draw_globe_icon(geo.icon, pal.muted);
            }
            self.draw_bookmark_label(bk.id, bk.title, geo.label, pal.text);
        }
        if let Some(ov) = l.bookmarks_overflow {
            if scene.hover == Target::BookmarkOverflow {
                self.fill_rounded(ov, layout::BOOKMARK_ITEM_RADIUS, pal.hover, 1.0);
            }
            self.draw_centered_text(ov, "»", pal.muted);
        }
        self.draw_bookmark_drop(scene);
    }

    /// Arrastre en la barra: el marcador que se mueve queda marcado; una línea teal muestra
    /// dónde caería, o la carpeta que lo recibiría se resalta.
    fn draw_bookmark_drop(&self, scene: &Scene<'_>) {
        let Some((src, slot)) = scene.bk_drag else {
            return;
        };
        let l = scene.layout;
        let pal = scene.theme.palette();
        if let Some(geo) = l.bookmarks.get(src) {
            self.fill_rounded(geo.rect, layout::BOOKMARK_ITEM_RADIUS, pal.hover, 0.6);
        }
        match slot {
            Some(DropSlot::Into(i)) => {
                if let Some(geo) = l.bookmarks.get(i) {
                    self.fill_rounded(geo.rect, layout::BOOKMARK_ITEM_RADIUS, pal.accent, 0.35);
                }
            }
            Some(DropSlot::Before(k)) => {
                let half_gap = layout::BOOKMARK_ITEM_GAP / 2.0;
                let item = l.bookmarks.get(k).or_else(|| l.bookmarks.last());
                if let Some(geo) = item {
                    let x = if k < l.bookmarks.len() {
                        geo.rect.x - half_gap
                    } else {
                        geo.rect.right() + half_gap
                    };
                    self.fill_rect(
                        RectF::new(x - 1.0, geo.rect.y, 2.0, geo.rect.height),
                        pal.accent,
                    );
                }
            }
            None => {}
        }
    }

    fn icon_filled(&self, icon: Icon, r: RectF, hex: u32) {
        if self.culled(r) {
            return;
        }
        let brush = self.color(hex, 1.0);
        self.icons.draw_filled(
            &self.rt(),
            &brush,
            icon,
            (r.x + r.width / 2.0, r.y + r.height / 2.0),
        );
    }

    fn icon(&self, icon: Icon, r: RectF, hex: u32, opacity: f32, angle_deg: f32) {
        if self.culled(r) {
            return;
        }
        let brush = self.color(hex, opacity);
        self.icons.draw(
            &self.rt(),
            &brush,
            icon,
            (r.x + r.width / 2.0, r.y + r.height / 2.0),
            angle_deg,
        );
    }

    /// Dibuja la franja de interfaz. Con `regions` vacío dibuja todo; si no, solo esas zonas
    /// (en DIP, dentro de la franja) y el resto queda como en el cuadro anterior. Devuelve el
    /// error de `EndDraw`; si es `D2DERR_RECREATE_TARGET` quien llama debe crear un
    /// `Renderer` nuevo.
    pub fn draw(&self, hdc: HDC, scene: &Scene<'_>, regions: &[RectF]) -> Result<()> {
        self.sync_tab_icons(scene.tabs);
        self.sync_titles(scene.tabs, scene.groups);
        self.sync_symbol(scene.theme);
        let (width_px, height_px) = self.size.get();
        let back = self.bind_backbuffer(hdc, (width_px, height_px))?;
        let full = regions.is_empty() || self.stale.get();
        let drawn = if full {
            self.draw_full(scene)
        } else {
            self.draw_regions(scene, regions)
        };
        drawn?;
        // SAFETY: `hdc` es el contexto de `BeginPaint`, vivo hasta `EndPaint`, y `back` el de la
        // copia, vivo mientras `self.back` no cambie (no cambia durante esta llamada). Windows
        // recorta la copia a la zona por repintar.
        unsafe {
            BitBlt(
                hdc,
                0,
                0,
                width_px as i32,
                height_px as i32,
                Some(back),
                0,
                0,
                SRCCOPY,
            )
        }
    }

    /// Contexto de la copia en memoria, del tamaño `size` en píxeles, con el destino ligado a
    /// ella. Si hay que rehacerla, el próximo cuadro es completo.
    fn bind_backbuffer(&self, window_dc: HDC, size: (u32, u32)) -> Result<HDC> {
        let mut slot = self.back.borrow_mut();
        if let Some(back) = slot.as_ref().filter(|b| b.size == size) {
            return Ok(back.dc);
        }
        *slot = None;
        let back = Backbuffer::new(window_dc, size)?;
        let bound = RECT {
            left: 0,
            top: 0,
            right: size.0 as i32,
            bottom: size.1 as i32,
        };
        // SAFETY: contexto de la copia, vivo mientras esté en `self.back`; `bound` vive durante
        // la llamada.
        unsafe { self.target.BindDC(back.dc, &bound)? };
        self.stale.set(true);
        let dc = back.dc;
        *slot = Some(back);
        Ok(dc)
    }

    /// Cuadro completo de la franja en la copia en memoria.
    fn draw_full(&self, scene: &Scene<'_>) -> Result<()> {
        let l = scene.layout;
        let pal = scene.theme.palette();
        let width = l.tab_bar.width;
        // SAFETY: destino ligado a la copia; BeginDraw/EndDraw se emparejan aquí.
        unsafe {
            self.target.BeginDraw();
            // Fondo bajo la interfaz: es lo que se ve mientras la vista web de una pestaña
            // se crea. Sin esto esa zona queda negra.
            self.target.Clear(Some(&rgb(pal.surface, 1.0)));
            self.target.PushAxisAlignedClip(
                &d2d_rect(RectF::new(0.0, 0.0, width, l.content_top())),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
        }
        self.draw_chrome(scene);
        // SAFETY: empareja el clip y el BeginDraw de arriba.
        let result = unsafe {
            self.target.PopAxisAlignedClip();
            self.target.EndDraw(None, None)
        };
        if result.is_ok() {
            self.stale.set(false);
        }
        result
    }

    /// Solo `regions` (DIP) en la copia en memoria; el resto queda como en el cuadro anterior.
    fn draw_regions(&self, scene: &Scene<'_>, regions: &[RectF]) -> Result<()> {
        let pal = scene.theme.palette();
        // Por zonas, en un solo BeginDraw: cada zona se recorta y se dibuja sobre la copia, que
        // guarda el resto del cuadro anterior. Ligar el destino al rectángulo de cada zona
        // cambiaba el tamaño de su mapa de bits en cada pase y costaba casi 1 ms por zona.
        // SAFETY: destino ligado a la copia; BeginDraw/EndDraw se emparejan aquí y cada clip se
        // retira en su misma vuelta.
        unsafe { self.target.BeginDraw() };
        for &region in regions {
            self.area.set(Some(region));
            // SAFETY: destino en BeginDraw; el rectángulo vive durante la llamada.
            unsafe {
                self.target
                    .PushAxisAlignedClip(&d2d_rect(region), D2D1_ANTIALIAS_MODE_ALIASED);
                self.target.Clear(Some(&rgb(pal.surface, 1.0)));
            }
            self.draw_chrome(scene);
            // SAFETY: empareja el clip de arriba.
            unsafe { self.target.PopAxisAlignedClip() };
        }
        self.area.set(None);
        // SAFETY: empareja el BeginDraw de arriba.
        unsafe { self.target.EndDraw(None, None) }
    }

    /// Todo lo que va en la franja, sobre el fondo ya limpio con surface.
    fn draw_chrome(&self, scene: &Scene<'_>) {
        let l = scene.layout;
        // Barra de pestañas en strip; la de herramientas y la barra de carga, en surface
        // (ya pintado por el Clear). Sin líneas divisorias.
        self.fill_rect(l.tab_bar, scene.theme.palette().strip);

        self.draw_symbol(scene.theme, l.symbol);
        if scene.gate {
            self.draw_caption_buttons(scene);
            return;
        }
        self.draw_tabs(scene);
        self.draw_caption_buttons(scene);
        self.draw_toolbar(scene);
        self.draw_load_bar(scene);
        self.draw_bookmarks_bar(scene);
    }

    fn draw_tabs(&self, scene: &Scene<'_>) {
        let l = scene.layout;
        let pal = scene.theme.palette();
        let a = scene.anim;
        // SAFETY: destino válido; el clip se retira más abajo.
        unsafe {
            self.target.PushAxisAlignedClip(
                &d2d_rect(RectF::new(
                    l.tabs_clip_left,
                    0.0,
                    l.tabs_clip_right - l.tabs_clip_left,
                    layout::TAB_BAR_HEIGHT,
                )),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
        }
        // Con una pestaña en arrastre las demás se corren a su nuevo lugar y la arrastrada se
        // dibuja al final, encima de todas. Con un grupo en arrastre, o con grupos en la franja,
        // las demás no se corren: una marca de inserción muestra el lugar.
        let drag = scene.tab_drag.filter(|d| {
            if d.group {
                d.src < l.labels.len()
            } else {
                d.src < l.tabs.len()
            }
        });
        // Pestañas que siguen al puntero con el grupo arrastrado.
        let group_range = drag
            .filter(|d| d.group)
            .and_then(|d| l.labels.get(d.src))
            .map_or(0..0, |label| label.start..label.end);
        let group_dx = drag
            .filter(|d| d.group)
            .and_then(|d| l.labels.get(d.src).map(|label| d.left - label.rect.x));
        let mut order: Vec<usize> = (0..scene.tabs.len().min(l.tabs.len())).collect();
        if let Some(d) = drag {
            if d.group {
                order.retain(|i| !group_range.contains(i));
                order.extend(group_range.clone());
            } else {
                order.retain(|&i| i != d.src);
                order.push(d.src);
            }
        }
        // Líneas y etiquetas de los grupos; el que se arrastra va al final, encima.
        for n in 0..l.labels.len() {
            if !(drag.is_some_and(|d| d.group && d.src == n)) {
                self.draw_group_label(scene, n, 0.0, drag.is_none());
            }
        }
        if drag.is_none() {
            self.draw_tab_separators(scene);
        }
        for i in order {
            let (tab, base) = (&scene.tabs[i], &l.tabs[i]);
            // Una oculta por un grupo plegado no se dibuja.
            if base.rect.width <= 0.0 {
                continue;
            }
            let dragged = drag.is_some_and(|d| !d.group && d.src == i);
            let shifted;
            let geo = match drag {
                Some(d) if dragged => {
                    shifted = base.translated(d.left - base.rect.x);
                    &shifted
                }
                Some(_) if group_range.contains(&i) => {
                    shifted = base.translated(group_dx.unwrap_or(0.0));
                    &shifted
                }
                Some(d) if !d.group && d.indicator.is_none() => {
                    let place = layout::tab_drag_display_index(i, d.src, d.slot);
                    let step = base.rect.width + layout::TAB_GAP;
                    shifted = base.translated((place as f32 - i as f32) * step);
                    &shifted
                }
                _ => base,
            };
            // Una pestaña fuera del área visible no se dibuja.
            if geo.rect.right() <= l.tabs_clip_left || geo.rect.x >= l.tabs_clip_right {
                continue;
            }
            let hovered = drag.is_none()
                && matches!(
                    scene.hover,
                    Target::Tab(n) | Target::TabClose(n) | Target::TabAudio(n) if n == i
                );
            let level = a.level(Target::Tab(i), scene.now);

            let text = if tab.active {
                self.fill_rounded(geo.rect, layout::TAB_RADIUS, pal.surface, 1.0);
                pal.text
            } else {
                self.fill_rounded(geo.rect, layout::TAB_RADIUS, pal.hover, level);
                lerp_color(pal.muted, pal.text, level)
            };

            if tab.active && tab.indicator > 0.0 {
                let full = geo.rect.width - 2.0 * layout::INDICATOR_MARGIN;
                let w = full * tab.indicator.clamp(0.0, 1.0);
                let x = geo.rect.x + (geo.rect.width - w) / 2.0;
                self.fill_rounded(
                    RectF::new(
                        x,
                        geo.rect.bottom() - layout::INDICATOR_HEIGHT,
                        w,
                        layout::INDICATOR_HEIGHT,
                    ),
                    layout::INDICATOR_HEIGHT / 2.0,
                    pal.indicator,
                    1.0,
                );
            }

            // El arco de carga ocupa el lugar del ícono: nunca se muestran los dos.
            let has_icon = self.has_tab_icon(tab.id);
            if tab.pinned {
                // Fijada: solo el ícono centrado; sin título, sin bocina y sin X.
                if tab.loading {
                    let brush = self.color(pal.accent, 1.0);
                    let center = (
                        geo.icon.x + geo.icon.width / 2.0,
                        geo.icon.y + geo.icon.height / 2.0,
                    );
                    self.icons.draw_spinner(
                        &self.rt(),
                        &brush,
                        center,
                        anim::spin_angle(scene.now, scene.animate),
                    );
                } else if has_icon {
                    self.draw_tab_icon(tab.id, geo.icon);
                } else {
                    self.draw_globe_icon(geo.icon, pal.muted);
                }
                continue;
            }
            let mut title = geo.title;
            // Un sitio sin ícono propio (no lo declara y su servidor no tiene /favicon.ico) lleva
            // el globo, como las fijadas y como en Brave: el hueco del ícono existe siempre y el
            // título no se corre cuando el ícono llega tarde.
            if tab.loading {
                let brush = self.color(pal.accent, 1.0);
                let center_x = geo.icon.x + layout::TAB_ICON_SIZE / 2.0;
                let center = (center_x, geo.rect.y + geo.rect.height / 2.0);
                self.icons.draw_spinner(
                    &self.rt(),
                    &brush,
                    center,
                    anim::spin_angle(scene.now, scene.animate),
                );
            } else if has_icon {
                self.draw_tab_icon(tab.id, geo.icon);
            } else {
                self.draw_globe_icon(geo.icon, pal.muted);
            }
            let slot = layout::leading_slot(true, tab.loading);
            title.x += slot;
            title.width = (title.width - slot).max(0.0);
            let speaker = match tab.audio {
                TabAudio::Silent => None,
                TabAudio::Playing => Some(Icon::Speaker),
                TabAudio::Muted => Some(Icon::SpeakerOff),
            };
            if speaker.is_some() {
                title.width = title.width.min((geo.audio.x - 2.0 - title.x).max(0.0));
            }
            self.draw_title(tab.id, tab.title, title, text);
            if let Some(speaker) = speaker {
                let level = a.level(Target::TabAudio(i), scene.now);
                let bg = if tab.active { pal.hover } else { pal.surface };
                self.fill_rounded(geo.audio, CLOSE_RADIUS, bg, level);
                self.icon(speaker, geo.audio, pal.muted, 1.0, 0.0);
            }

            if geo.close_enabled && (tab.active || hovered) {
                let close_level = a.level(Target::TabClose(i), scene.now);
                // Sobre la pestaña activa el fondo de la X es hover; sobre una pestaña con
                // hover es surface.
                let bg = if tab.active { pal.hover } else { pal.surface };
                self.fill_rounded(geo.close, CLOSE_RADIUS, bg, close_level);
                self.icon(Icon::Close, geo.close, pal.muted, 1.0, 0.0);
            }
        }
        if let (Some(d), Some(dx)) = (drag, group_dx) {
            self.draw_group_label(scene, d.src, dx, false);
        }
        if let Some(x) = drag.and_then(|d| d.indicator) {
            self.fill_rounded(
                RectF::new(x - 1.0, layout::TAB_TOP, 2.0, layout::TAB_HEIGHT),
                1.0,
                pal.accent,
                1.0,
            );
        }
        // SAFETY: empareja el clip de arriba.
        unsafe { self.target.PopAxisAlignedClip() };

        // Marca del borde donde hay pestañas ocultas: línea de 1 DIP, de la altura de las
        // pestañas, en el hueco fuera del área (a la derecha, entre la última pestaña visible
        // y el botón +; a la izquierda, en el margen).
        let mark_y = layout::TAB_TOP;
        if l.hidden_left() {
            let x = l.tabs_clip_left - 4.0;
            self.fill_rect(RectF::new(x, mark_y, 1.0, layout::TAB_HEIGHT), pal.divider);
        }
        if l.hidden_right() {
            let x = l.tabs_clip_right + 2.0;
            self.fill_rect(RectF::new(x, mark_y, 1.0, layout::TAB_HEIGHT), pal.divider);
        }

        // Botón +.
        self.fill_rounded(
            l.new_tab,
            layout::NEW_TAB_RADIUS,
            pal.hover,
            a.level(Target::NewTab, scene.now),
        );
        self.icon(
            Icon::Plus,
            l.new_tab,
            pal.muted,
            1.0,
            anim::PLUS_ROTATION_DEG * a.plus_rotation.value(scene.now),
        );
    }

    /// Línea entre dos pestañas vecinas que están en reposo: ni activas ni bajo el puntero. Se
    /// alinea a la cuadrícula de píxeles para que salga nítida.
    fn draw_tab_separators(&self, scene: &Scene<'_>) {
        let l = scene.layout;
        let pal = scene.theme.palette();
        let scale = self.dpi.get() as f32 / 96.0;
        let width = scale.round().max(1.0) / scale;
        for i in 1..scene.tabs.len().min(l.tabs.len()) {
            let (before, after) = (&l.tabs[i - 1].rect, &l.tabs[i].rect);
            if !layout::tabs_touch(before, after)
                || scene.tabs[i - 1].active
                || scene.tabs[i].active
            {
                continue;
            }
            let hover = scene
                .anim
                .level(Target::Tab(i - 1), scene.now)
                .max(scene.anim.level(Target::Tab(i), scene.now));
            let middle = (before.right() + after.x) / 2.0;
            let x = ((middle - width / 2.0) * scale).round() / scale;
            if hover >= 1.0 || x < l.tabs_clip_left || x > l.tabs_clip_right {
                continue;
            }
            let line = RectF::new(
                x,
                before.y + (before.height - layout::SEPARATOR_HEIGHT) / 2.0,
                width,
                layout::SEPARATOR_HEIGHT,
            );
            self.fill_rounded(line, 0.0, pal.divider, 1.0 - hover);
        }
    }

    /// Etiqueta del grupo `n` y la línea de su color bajo sus pestañas, corridas `dx` DIP: una
    /// píldora del color del grupo con su nombre dentro (texto oscuro o claro según el color) o,
    /// sin nombre, con el número de sus pestañas. Así el grupo no depende solo del color.
    /// `hoverable` apaga el resaltado durante un arrastre.
    fn draw_group_label(&self, scene: &Scene<'_>, n: usize, dx: f32, hoverable: bool) {
        let (Some(label), Some(group)) = (scene.layout.labels.get(n), scene.groups.get(n)) else {
            return;
        };
        let r = RectF::new(
            label.rect.x + dx,
            label.rect.y,
            label.rect.width,
            label.rect.height,
        );
        if r.right() <= scene.layout.tabs_clip_left || r.x >= scene.layout.tabs_clip_right {
            return;
        }
        if let Some(line) = label.line {
            self.fill_rect(
                RectF::new(line.x + dx, line.y, line.width, line.height),
                group.rgb,
            );
        }
        let hovered = hoverable && scene.hover == Target::GroupLabel(n);
        self.fill_rounded(
            r,
            r.height / 2.0,
            group.rgb,
            if hovered { 0.85 } else { 1.0 },
        );
        let text = RectF::new(
            r.x + layout::GROUP_LABEL_PADDING,
            r.y,
            (r.width - 2.0 * layout::GROUP_LABEL_PADDING).max(0.0),
            r.height,
        );
        let ink = if group.dark_text { BADGE_INK } else { 0xFFFFFF };
        self.draw_title(group_title_key(group.id), group.label, text, ink);
    }

    /// Minimizar, maximizar (o restaurar) y cerrar, pegados al borde derecho de la barra.
    fn draw_caption_buttons(&self, scene: &Scene<'_>) {
        let l = scene.layout;
        let pal = scene.theme.palette();
        let maximize_glyph = if scene.maximized {
            Glyph::Restore
        } else {
            Glyph::Maximize
        };
        let buttons = [
            (Target::Minimize, l.minimize, Glyph::Minimize),
            (Target::Maximize, l.maximize, maximize_glyph),
            (Target::CloseWindow, l.close_window, Glyph::Close),
        ];
        let scale = self.dpi.get() as f32 / 96.0;
        for (target, rect, glyph) in buttons {
            let level = scene.anim.level(target, scene.now);
            let is_close = target == Target::CloseWindow;
            let background = if is_close { CLOSE_HOVER } else { pal.hover };
            if level > 0.0 {
                let brush = self.color(background, level);
                // SAFETY: destino y pincel válidos; el rectángulo vive durante la llamada.
                unsafe { self.target.FillRectangle(&d2d_rect(rect), &brush) };
            }
            let ink = if is_close {
                lerp_color(pal.text, CLOSE_HOVER_ICON, level)
            } else {
                pal.text
            };
            let brush = self.color(ink, 1.0);
            self.icons.draw_glyph(
                &self.rt(),
                &brush,
                glyph,
                (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0),
                layout::CAPTION_GLYPH_SIZE,
                scale,
            );
        }
    }

    fn draw_toolbar(&self, scene: &Scene<'_>) {
        let l = scene.layout;
        let pal = scene.theme.palette();
        let a = scene.anim;
        let reload_icon = if scene.loading {
            Icon::Close
        } else {
            Icon::Reload
        };
        let buttons = [
            (Target::Back, l.back, Icon::Back, scene.can_go_back),
            (
                Target::Forward,
                l.forward,
                Icon::Forward,
                scene.can_go_forward,
            ),
            (Target::Reload, l.reload, reload_icon, true),
        ];
        for (target, rect, icon, enabled) in buttons {
            if enabled {
                self.fill_rounded(rect, PILL_RADIUS, pal.hover, a.level(target, scene.now));
            }
            let opacity = if enabled { 1.0 } else { DISABLED_OPACITY };
            self.icon(icon, rect, pal.muted, opacity, 0.0);
        }

        // Campo de dirección: el control EDIT va encima, esto dibuja su marco.
        let field = l.address;
        let focus = a.focus.value(scene.now);
        self.fill_rounded(field, PILL_RADIUS, pal.field, 1.0);
        self.stroke_rounded(
            field,
            PILL_RADIUS,
            1.0 + 0.5 * focus,
            lerp_color(pal.divider, pal.accent, focus),
        );
        // Conexión sin cifrar: píldora con su rótulo, antes de la dirección.
        if let Some(pill) = l.connection {
            self.fill_rounded(pill, pill.height / 2.0, pal.hover, 1.0);
            let ink = match scene.connection {
                ConnectionMark::NotSecure => danger_ink(scene.theme),
                _ => pal.muted,
            };
            // Sin lugar para el rótulo queda el signo; lo demás lo dice el aviso al pasar.
            let short = pill.width <= layout::CONNECTION_HEIGHT;
            let (label, pad) = if short {
                let label = "!";
                let free = pill.width - self.measure_label(label);
                (label, (free / 2.0).max(0.0))
            } else {
                (scene.connection.label(), layout::CONNECTION_PADDING)
            };
            let text = RectF::new(
                pill.x + pad,
                pill.y,
                (pill.width - 2.0 * pad + 1.0).max(0.0),
                pill.height,
            );
            self.draw_title(CONNECTION_TITLE_KEY, label, text, ink);
        }
        // Estrella: de línea si la página no está guardada; llena en teal si ya lo está.
        if let Some(starred) = scene.star {
            self.fill_rounded(
                l.star,
                PILL_RADIUS,
                pal.hover,
                a.level(Target::Star, scene.now),
            );
            if starred {
                self.icon_filled(Icon::Star, l.star, pal.accent);
            } else {
                self.icon(Icon::Star, l.star, pal.muted, 1.0, 0.0);
            }
        }

        // Llave del gestor de contraseñas: solo con una página que pide contraseña.
        if scene.key {
            self.fill_rounded(
                l.key,
                PILL_RADIUS,
                pal.hover,
                a.level(Target::Key, scene.now),
            );
            self.icon(Icon::Key, l.key, pal.accent, 1.0, 0.0);
        }
        // Zoom distinto de 100 %: cifra en Plex Mono junto a la estrella; un clic lo restablece.
        if let Some(percent) = scene.zoom {
            let zoom = layout::zoom_rect(l, scene.key);
            self.fill_rounded(
                zoom,
                PILL_RADIUS,
                pal.hover,
                a.level(Target::Zoom, scene.now),
            );
            self.draw_zoom_label(zoom, &zoom_text(percent), pal.muted);
        }

        // Botón de tema: luna en claro, sol en nocturno.
        self.fill_rounded(
            l.theme,
            PILL_RADIUS,
            pal.hover,
            a.level(Target::Theme, scene.now),
        );
        let icon = match scene.theme {
            Theme::Light => Icon::Moon,
            Theme::Dark => Icon::Sun,
        };
        self.icon(
            icon,
            l.theme,
            pal.muted,
            1.0,
            anim::THEME_ROTATION_DEG * a.theme_rotation.value(scene.now),
        );

        // Botón de descargas: solo existe si hubo alguna; con una en curso lleva una barrita.
        if let Some(rect) = l.downloads {
            self.fill_rounded(
                rect,
                PILL_RADIUS,
                pal.hover,
                a.level(Target::Downloads, scene.now),
            );
            self.icon(Icon::Download, rect, pal.muted, 1.0, 0.0);
            if let Some(fraction) = scene.downloads_progress {
                let bar = RectF::new(
                    rect.x + (rect.width - DOWNLOAD_BAR_WIDTH) / 2.0,
                    rect.bottom() - DOWNLOAD_BAR_BOTTOM - DOWNLOAD_BAR_HEIGHT,
                    DOWNLOAD_BAR_WIDTH,
                    DOWNLOAD_BAR_HEIGHT,
                );
                self.fill_rounded(bar, DOWNLOAD_BAR_HEIGHT / 2.0, pal.line, 1.0);
                let done = fraction.clamp(0.0, 1.0) * bar.width;
                if done > 0.0 {
                    self.fill_rounded(
                        RectF::new(bar.x, bar.y, done, bar.height),
                        DOWNLOAD_BAR_HEIGHT / 2.0,
                        pal.mark,
                        1.0,
                    );
                }
            }
        }
        // Botón del menú principal: tres puntos.
        self.fill_rounded(
            l.menu,
            PILL_RADIUS,
            pal.hover,
            a.level(Target::MainMenu, scene.now),
        );
        self.icon(Icon::Dots, l.menu, pal.muted, 1.0, 0.0);

        // Botón de video flotante.
        self.fill_rounded(
            l.pip,
            PILL_RADIUS,
            pal.hover,
            a.level(Target::PictureInPicture, scene.now),
        );
        self.icon(Icon::PictureInPicture, l.pip, pal.muted, 1.0, 0.0);

        self.draw_shield(scene);

        // Selector de contexto: avatar del contexto de la pestaña activa (círculo de su color
        // con su dibujo), con borde para que se vea aunque el color se parezca al fondo.
        self.fill_rounded(
            l.context,
            PILL_RADIUS,
            pal.hover,
            a.level(Target::Context, scene.now),
        );
        let named = l.context.width > layout::BUTTON_SIZE;
        if named {
            self.stroke_rounded(l.context, PILL_RADIUS, 1.0, pal.divider);
            let text = RectF::new(
                l.context.x + layout::BUTTON_SIZE - 2.0,
                l.context.y,
                l.context.width - layout::BUTTON_SIZE - layout::PROFILE_PADDING + 4.0,
                l.context.height,
            );
            self.draw_title(PROFILE_TITLE_KEY, scene.profile, text, pal.text);
        }
        let dot = RectF::new(
            l.context.x + (layout::BUTTON_SIZE - CONTEXT_DOT) / 2.0,
            l.context.y + (l.context.height - CONTEXT_DOT) / 2.0,
            CONTEXT_DOT,
            CONTEXT_DOT,
        );
        let base = context_ink(scene.context_color, scene.theme);
        let r = CONTEXT_DOT / 2.0;
        if let Err(err) = avatar::draw(
            &self.rt(),
            dot.x + r,
            dot.y + r,
            r,
            base,
            pal.line,
            &scene.context_art,
        ) {
            log::warn!("no se pudo dibujar el avatar del contexto: {err}");
        }
    }

    /// Botón del escudo: escudo o escudo cruzado (en pausa) y, si algo se detuvo en la
    /// página, el número en una píldora teal sobre la esquina.
    fn draw_shield(&self, scene: &Scene<'_>) {
        let rect = scene.layout.shield;
        let pal = scene.theme.palette();
        let shield = scene.shield;
        if shield.available {
            self.fill_rounded(
                rect,
                PILL_RADIUS,
                pal.hover,
                scene.anim.level(Target::Shield, scene.now),
            );
        }
        let (icon, opacity) = if !shield.available {
            (Icon::Shield, DISABLED_OPACITY)
        } else if shield.paused {
            (Icon::ShieldOff, 1.0)
        } else {
            (Icon::Shield, 1.0)
        };
        self.icon(icon, rect, pal.muted, opacity, 0.0);

        if !shield.available || shield.paused || shield.blocked == 0 {
            return;
        }
        let text = badge_text(shield.blocked);
        let width = (7.0 + 6.3 * text.chars().count() as f32).max(BADGE_HEIGHT);
        let badge = RectF::new(
            rect.right() - width + 2.0,
            rect.y - 1.0,
            width,
            BADGE_HEIGHT,
        );
        self.fill_rounded(badge, BADGE_HEIGHT / 2.0, pal.mark, 1.0);
        let brush = self.color(BADGE_INK, 1.0);
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: destino, formato y pincel válidos; `wide` y el rectángulo viven durante la llamada.
        unsafe {
            self.target.DrawText(
                &wide,
                &self.badge_format,
                &d2d_rect(badge),
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn draw_load_bar(&self, scene: &Scene<'_>) {
        if !scene.loading {
            return;
        }
        let bar = scene.layout.load_bar;
        let (x, w) = anim::loading_segment(bar.width, scene.now, scene.animate);
        if w > 0.0 {
            self.fill_rounded(
                RectF::new(bar.x + x, bar.y, w, bar.height),
                bar.height / 2.0,
                scene.theme.palette().indicator,
                1.0,
            );
        }
    }
}

/// Dibujo de una hoja de la cortina de cambio de tema, sobre su propia ventana. Trabaja en
/// píxeles físicos (DPI 96 del destino) para que el símbolo caiga exacto sobre la cuadrícula.
/// Cada hoja lleva su mitad del símbolo, pegada al borde por el que se encuentra con la otra.
pub struct CurtainRenderer {
    target: ID2D1HwndRenderTarget,
    /// Símbolo ya escalado al tamaño final en píxeles; `None` si WIC falló (la cortina
    /// funciona igual, sin símbolo).
    logo: Option<ID2D1Bitmap>,
    side: curtain::Side,
}

impl CurtainRenderer {
    /// `dpi` es el de la ventana principal, `theme` el tema destino de la cortina y `side` la
    /// hoja que se dibuja.
    pub fn new(hwnd: HWND, dpi: u32, theme: Theme, side: curtain::Side) -> Result<Self> {
        // SAFETY: crea objetos COM de dibujo; los punteros viven durante cada llamada.
        let target = unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            create_target(&factory, hwnd, 96, false)?
        };
        let scale = dpi as f32 / 96.0;
        let bytes = match theme {
            Theme::Dark => SYMBOL_WHITE,
            Theme::Light => SYMBOL_COLOR,
        };
        let logo = match load_logo(&target, bytes, scale) {
            Ok(bitmap) => Some(bitmap),
            Err(err) => {
                log::warn!("no se pudo cargar el símbolo de la cortina: {err}");
                None
            }
        };
        Ok(Self { target, logo, side })
    }

    pub fn resize(&self, width: u32, height: u32) -> Result<()> {
        resize_target(&self.target, width, height)
    }

    /// Pinta el color de la cortina y, si `logo_opacity > 0`, la mitad del símbolo de la hoja.
    pub fn draw(&self, theme: Theme, logo_opacity: f32) -> Result<()> {
        // SAFETY: llamada sin punteros sobre un destino válido.
        let size = unsafe { self.target.GetPixelSize() };
        // SAFETY: destino válido; BeginDraw/EndDraw se emparejan en esta función.
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(theme.palette().strip, 1.0)));
            if logo_opacity > 0.0
                && let Some(bitmap) = &self.logo
            {
                let logo = bitmap.GetPixelSize();
                let (d, o) = curtain::logo_half(
                    self.side,
                    size.width as i32,
                    size.height as i32,
                    logo.width as i32,
                    logo.height as i32,
                );
                let dest = D2D_RECT_F {
                    left: d.0,
                    top: d.1,
                    right: d.2,
                    bottom: d.3,
                };
                let source = D2D_RECT_F {
                    left: o.0,
                    top: o.1,
                    right: o.2,
                    bottom: o.3,
                };
                self.target.DrawBitmap(
                    bitmap,
                    Some(&dest),
                    logo_opacity.clamp(0.0, 1.0),
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    Some(&source),
                );
            }
            self.target.EndDraw(None, None)
        }
    }
}

/// Fábrica de WIC del hilo de interfaz.
pub(crate) fn create_wic_factory() -> Result<IWICImagingFactory> {
    // SAFETY: crea un objeto COM sin punteros de entrada; COM ya está inicializado en este hilo
    // por `Window::create`.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Decodifica un PNG con WIC y lo deja como bitmap de Direct2D del tamaño final del símbolo.
fn load_logo(target: &ID2D1RenderTarget, bytes: &[u8], scale: f32) -> Result<ID2D1Bitmap> {
    let (width, height) = curtain::logo_size(scale);
    // Una decodificación por cortina: no hace falta guardar la fábrica.
    let factory = create_wic_factory()?;
    // SAFETY: objetos COM de WIC; los búferes (`bytes`) viven durante todas las llamadas y COM
    // ya está inicializado en este hilo por `Window::create`.
    unsafe {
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
        scaler.Initialize(
            &premultiplied,
            width,
            height,
            WICBitmapInterpolationModeFant,
        )?;
        target.CreateBitmapFromWicBitmap(&scaler, None)
    }
}

/// Decodifica el símbolo de la marca con WIC y lo deja como bitmap de Direct2D de `width_px`
/// píxeles de ancho; el alto sale de la proporción del archivo.
fn load_symbol(
    factory: &IWICImagingFactory,
    target: &ID2D1RenderTarget,
    bytes: &[u8],
    width_px: u32,
) -> Result<ID2D1Bitmap> {
    // SAFETY: objetos COM de WIC; `bytes` vive durante todas las llamadas, COM ya está
    // inicializado en este hilo por `Window::create` y los destinos de `GetSize` son válidos.
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut src_w, mut src_h) = (0u32, 0u32);
        frame.GetSize(&mut src_w, &mut src_h)?;
        if src_w == 0 || src_h == 0 {
            return Err(Error::from(E_INVALIDARG));
        }
        let height_px = ((width_px as f32 * src_h as f32 / src_w as f32).round() as u32).max(1);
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
        scaler.Initialize(
            &premultiplied,
            width_px,
            height_px,
            WICBitmapInterpolationModeFant,
        )?;
        target.CreateBitmapFromWicBitmap(&scaler, None)
    }
}

/// Decodifica los bytes de un ícono de sitio con WIC y lo deja como bitmap de Direct2D, con
/// buena reducción, dentro de un cuadrado de `max_px` píxeles y sin deformarlo.
///
/// Los bytes son entrada no confiable: se rechazan los muy grandes y las imágenes de más de
/// [`MAX_ICON_SIDE`] píxeles de lado antes de leer un solo píxel.
pub(crate) fn load_tab_icon(
    factory: &IWICImagingFactory,
    target: &ID2D1RenderTarget,
    bytes: &[u8],
    max_px: u32,
) -> Result<ID2D1Bitmap> {
    if bytes.is_empty() || bytes.len() > MAX_ICON_BYTES {
        return Err(Error::from(E_INVALIDARG));
    }
    // SAFETY: objetos COM de WIC; `bytes` vive durante todas las llamadas y COM ya está
    // inicializado en este hilo por `Window::create`. Los destinos de `GetSize` son válidos.
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut src_w, mut src_h) = (0u32, 0u32);
        frame.GetSize(&mut src_w, &mut src_h)?;
        if src_w == 0 || src_h == 0 || src_w > MAX_ICON_SIDE || src_h > MAX_ICON_SIDE {
            return Err(Error::from(E_INVALIDARG));
        }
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
        let (w, h) = fit_inside(src_w, src_h, max_px);
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&premultiplied, w, h, WICBitmapInterpolationModeFant)?;
        target.CreateBitmapFromWicBitmap(&scaler, None)
    }
}

/// Tamaño de `src_w` x `src_h` ajustado a un cuadrado de `max_px`, sin deformar.
fn fit_inside(src_w: u32, src_h: u32, max_px: u32) -> (u32, u32) {
    let factor = (max_px as f32 / src_w as f32).min(max_px as f32 / src_h as f32);
    let fit = |side: u32| ((side as f32 * factor).round() as u32).clamp(1, max_px);
    (fit(src_w), fit(src_h))
}

fn d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

/// Texto del indicador de zoom: «110 %» (espacio duro antes del signo, como en español).
fn zoom_text(percent: u32) -> String {
    format!("{percent}\u{A0}%")
}

/// Número del contador del escudo: hasta 99, y de ahí en adelante "99+".
fn badge_text(blocked: u32) -> String {
    if blocked > 99 {
        String::from("99+")
    } else {
        blocked.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{badge_text, fit_inside, zoom_text};

    #[test]
    fn badge_counts_up_to_ninety_nine() {
        assert_eq!(badge_text(1), "1");
        assert_eq!(badge_text(99), "99");
        assert_eq!(badge_text(100), "99+");
        assert_eq!(badge_text(u32::MAX), "99+");
    }

    #[test]
    fn zoom_text_has_a_hard_space() {
        assert_eq!(zoom_text(110), "110\u{A0}%");
        assert_eq!(zoom_text(25), "25\u{A0}%");
    }

    #[test]
    fn fit_inside_keeps_the_aspect_ratio() {
        assert_eq!(fit_inside(32, 32, 16), (16, 16));
        assert_eq!(fit_inside(512, 512, 24), (24, 24));
        assert_eq!(fit_inside(64, 32, 16), (16, 8));
        assert_eq!(fit_inside(16, 16, 16), (16, 16));
        // Nunca queda en cero ni pasa del cuadrado.
        assert_eq!(fit_inside(512, 1, 16), (16, 1));
        assert_eq!(fit_inside(8, 8, 16), (16, 16));
    }
}
