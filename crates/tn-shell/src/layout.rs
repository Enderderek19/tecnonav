//! Disposición de la interfaz, en DIP. Lógica pura: sin Win32 ni dibujo, con pruebas.
//!
//! Todas las medidas salen de la especificación de diseño de la marca TECNOSOFTT.

/// Alto de la barra de pestañas.
pub const TAB_BAR_HEIGHT: f32 = 44.0;
/// Alto de la barra de herramientas.
pub const TOOLBAR_HEIGHT: f32 = 50.0;
/// Alto de la barra de carga, justo bajo la barra de herramientas.
pub const LOAD_BAR_HEIGHT: f32 = 2.0;
/// Alto total de la interfaz propia; debajo va el contenido web.
pub const CHROME_HEIGHT: f32 = TAB_BAR_HEIGHT + TOOLBAR_HEIGHT + LOAD_BAR_HEIGHT;
/// Tamaño mínimo de la ventana (área cliente).
pub const MIN_WIDTH: f32 = 520.0;
pub const MIN_HEIGHT: f32 = 320.0;

pub const TAB_HEIGHT: f32 = 34.0;
/// Distancia de las pestañas flotantes al borde superior de la barra.
pub const TAB_TOP: f32 = 2.0;
pub const TAB_RADIUS: f32 = 8.0;
pub const TAB_GAP: f32 = 4.0;
pub const TAB_MIN_WIDTH: f32 = 56.0;
pub const TAB_MAX_WIDTH: f32 = 240.0;
/// Ancho de una pestaña fijada: solo el ícono, sin título ni X.
pub const PINNED_TAB_WIDTH: f32 = 40.0;
/// Ancho desde el cual una pestaña inactiva puede mostrar su X de cierre.
pub const TAB_CLOSE_MIN_TAB_WIDTH: f32 = 72.0;
pub const TAB_PADDING: f32 = 12.0;
pub const CLOSE_ZONE: f32 = 20.0;
/// Cuánto crece por cada lado la zona que cierra, sin cambiar el dibujo: 24 DIP en total.
pub const CLOSE_SLACK: f32 = 2.0;
pub const CLOSE_RIGHT_MARGIN: f32 = 6.0;
/// Dónde empiezan las pestañas: detrás del símbolo de la marca.
pub const TABS_LEFT: f32 = 46.0;
/// Ancho del símbolo de TECNOSOFTT en la barra de título.
pub const SYMBOL_WIDTH: f32 = 20.0;
/// Alto del símbolo, según la proporción del archivo (1343 x 1084).
pub const SYMBOL_HEIGHT: f32 = SYMBOL_WIDTH * 1084.0 / 1343.0;
/// Distancia del símbolo al borde izquierdo.
pub const SYMBOL_LEFT: f32 = 14.0;
/// Ancho de cada botón de ventana (minimizar, maximizar, cerrar); su alto es el de la barra.
pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
/// Ancho de los tres botones de ventana juntos.
pub const CAPTION_BUTTONS_WIDTH: f32 = 3.0 * CAPTION_BUTTON_WIDTH;
/// Lado del ícono de línea de un botón de ventana.
pub const CAPTION_GLYPH_SIZE: f32 = 10.0;
/// Hueco arrastrable mínimo entre el botón + y los botones de ventana.
pub const DRAG_GAP_MIN: f32 = 48.0;
/// Lo que se reserva a la derecha de las pestañas y del botón +.
pub const TABS_RIGHT_RESERVED: f32 = CAPTION_BUTTONS_WIDTH + DRAG_GAP_MIN;
/// Grosor del borde superior de redimensionar (solo sin maximizar).
pub const RESIZE_TOP: f32 = 6.0;
/// Lado de las esquinas superiores de redimensionar.
pub const RESIZE_CORNER: f32 = 6.0;
/// Margen a cada lado del indicador de pestaña activa.
pub const INDICATOR_MARGIN: f32 = 14.0;
pub const INDICATOR_HEIGHT: f32 = 2.0;
/// Alto de la línea entre dos pestañas en reposo.
pub const SEPARATOR_HEIGHT: f32 = 16.0;
/// Lado del ícono del sitio dentro de la pestaña.
pub const TAB_ICON_SIZE: f32 = 16.0;
/// Separación entre el ícono del sitio y el título.
pub const TAB_ICON_GAP: f32 = 8.0;
/// Espacio que ocupa el arco de carga antes del título cuando la pestaña no tiene ícono.
pub const SPINNER_SLOT: f32 = 18.0;
/// Diámetro del arco de carga: radio de 6 DIP (`icons.rs`), centrado a 6 DIP del inicio del
/// título cuando la pestaña no tiene ícono (`paint.rs`).
pub const SPINNER_EXTENT: f32 = 12.0;

/// Alto de la etiqueta de un grupo (píldora con su nombre o con cuántas pestañas tiene).
pub const GROUP_LABEL_HEIGHT: f32 = 22.0;
/// Relleno a cada lado del nombre dentro de la etiqueta.
pub const GROUP_LABEL_PADDING: f32 = 9.0;
/// Ancho máximo del texto del nombre dentro de la etiqueta; más largo, se recorta.
pub const GROUP_LABEL_MAX_TEXT: f32 = 110.0;
/// Distancia de la línea del grupo al borde inferior de las pestañas.
pub const GROUP_LINE_OFFSET: f32 = 2.0;
/// Grosor de la línea del grupo bajo sus pestañas.
pub const GROUP_LINE_HEIGHT: f32 = 2.0;

pub const NEW_TAB_SIZE: f32 = 32.0;
pub const NEW_TAB_GAP: f32 = 4.0;
pub const NEW_TAB_RADIUS: f32 = 8.0;

/// Barra de marcadores, bajo la barra de carga, cuando está visible. Debajo va el contenido.
pub const BOOKMARKS_BAR_HEIGHT: f32 = 34.0;
/// Alto de cada marcador: zona sensible y fondo al pasar el puntero.
pub const BOOKMARK_ITEM_HEIGHT: f32 = 28.0;
/// Señal de conexión: alto, aire a cada lado del rótulo, separación con el borde del campo y
/// ancho que debe quedarle a la dirección para que la señal quepa.
pub const CONNECTION_HEIGHT: f32 = 24.0;
pub const CONNECTION_PADDING: f32 = 8.0;
pub const CONNECTION_INSET: f32 = 6.0;
pub const CONNECTION_MIN_ADDRESS: f32 = 200.0;
/// Nombre del perfil junto a su círculo: mayor ancho del texto, aire alrededor y ancho que debe
/// quedarle al campo de dirección.
pub const PROFILE_MAX_TEXT: f32 = 110.0;
pub const PROFILE_PADDING: f32 = 12.0;
pub const PROFILE_MIN_ADDRESS: f32 = 280.0;
pub const BOOKMARK_ITEM_RADIUS: f32 = 6.0;
/// Margen a cada lado de la barra de marcadores.
pub const BOOKMARK_BAR_LEFT: f32 = 8.0;
pub const BOOKMARK_ITEM_GAP: f32 = 2.0;
/// Relleno a cada lado del contenido de un marcador.
pub const BOOKMARK_ITEM_PADDING: f32 = 8.0;
/// Lado del ícono de carpeta dentro del marcador.
pub const BOOKMARK_ICON_SIZE: f32 = 14.0;
/// Separación entre el ícono de carpeta y el texto.
pub const BOOKMARK_ICON_GAP: f32 = 6.0;
/// Ancho máximo del texto de un marcador; más largo, se recorta.
pub const BOOKMARK_MAX_LABEL: f32 = 160.0;
/// Ancho del botón de desborde (los marcadores que no caben).
pub const BOOKMARK_OVERFLOW_WIDTH: f32 = 26.0;
/// Borde de una carpeta que, al soltar, inserta antes o después en vez de meter dentro.
pub const DROP_EDGE: f32 = 5.0;
/// Tolerancia vertical por fuera de la barra al arrastrar un marcador.
const DROP_SLACK: f32 = 14.0;

/// Dónde cae un marcador arrastrado en la barra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropSlot {
    /// Antes del marcador visible `i`; con `i` igual a los visibles, después del último.
    Before(usize),
    /// Al final de la carpeta visible `i`.
    Into(usize),
}

pub const BUTTON_SIZE: f32 = 36.0;
pub const BUTTON_GAP: f32 = 4.0;
/// Distancia de los botones de la barra de herramientas a su borde superior.
pub const TOOLBAR_TOP: f32 = 8.0;
pub const TOOLBAR_LEFT_MARGIN: f32 = 12.0;
pub const THEME_RIGHT_MARGIN: f32 = 12.0;
pub const ADDRESS_GAP: f32 = 6.0;
pub const ADDRESS_HEIGHT: f32 = 36.0;
pub const ADDRESS_PADDING: f32 = 16.0;
/// Botón de la estrella, dentro del campo de dirección a la derecha.
pub const STAR_SIZE: f32 = 28.0;
/// Separación de la estrella al borde derecho del campo.
pub const STAR_INSET: f32 = 4.0;
/// Ancho del indicador de zoom («110 %»), a la izquierda de la estrella.
pub const ZOOM_WIDTH: f32 = 54.0;
/// Alto del control de edición nativo dentro del campo de dirección.
pub const EDIT_HEIGHT: f32 = 20.0;

/// Rectángulo en DIP (coordenadas cliente).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    /// Los dos rectángulos comparten algún punto interior.
    pub fn intersects(&self, other: RectF) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// El mismo rectángulo, agrandado `d` por cada lado.
    pub fn inflate(&self, d: f32) -> RectF {
        RectF::new(
            self.x - d,
            self.y - d,
            self.width + 2.0 * d,
            self.height + 2.0 * d,
        )
    }
}

/// Elemento de la interfaz bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    None,
    Tab(usize),
    TabClose(usize),
    /// Bocina de la pestaña (solo existe si la pestaña suena o está silenciada).
    TabAudio(usize),
    /// Etiqueta de un grupo de pestañas, por índice en [`Layout::labels`].
    GroupLabel(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Address,
    /// Estrella del campo de dirección: guarda la página en los marcadores o la edita.
    Star,
    /// Llave del gestor de contraseñas: dentro del campo de dirección, a la izquierda de la
    /// estrella. Solo existe con una página que tiene campo de contraseña.
    Key,
    /// Señal de conexión sin cifrar, dentro del campo de dirección a la izquierda.
    Connection,
    /// Indicador de zoom del campo de dirección (solo con zoom distinto de 100 %): un clic lo
    /// devuelve a 100 %.
    Zoom,
    /// Botón de video flotante: saca el video de la página a una ventana pequeña encima de las
    /// demás aplicaciones, o lo devuelve.
    PictureInPicture,
    /// Botón del escudo: muestra lo bloqueado y pausa o reanuda el bloqueo del sitio.
    Shield,
    /// Botón de descargas: abre la lista de descargas de la sesión. Solo existe si hubo alguna.
    Downloads,
    /// Selector de contexto: abre una pestaña en otro contexto o crea uno.
    Context,
    /// Botón de tema (luna o sol).
    Theme,
    /// Botón del menú principal (tres puntos), al final de la barra de herramientas.
    MainMenu,
    /// Botón de ventana: minimizar.
    Minimize,
    /// Botón de ventana: maximizar o restaurar.
    Maximize,
    /// Botón de ventana: cerrar.
    CloseWindow,
    /// Un marcador de la barra de marcadores, por índice entre los que se muestran.
    Bookmark(usize),
    /// Botón de desborde de la barra de marcadores (abre los que no caben).
    BookmarkOverflow,
}

/// Zona de la barra de título para la prueba de impacto no cliente (`WM_NCHITTEST`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NcZone {
    /// Interactivo o fuera de la barra de pestañas: lo atiende la ventana como cliente.
    Client,
    /// Parte libre de la barra: arrastra, doble clic maximiza, clic derecho abre el menú.
    Caption,
    Minimize,
    Maximize,
    Close,
    ResizeTop,
    ResizeTopLeft,
    ResizeTopRight,
}

/// Medidas de un marcador de la barra, que trae quien mide el texto (la capa de dibujo).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BookmarkMetric {
    /// Ancho del texto ya medido, en DIP (se recorta a [`BOOKMARK_MAX_LABEL`]).
    pub label_width: f32,
    /// Es una carpeta: lleva el ícono de carpeta y, al pulsarla, abre un menú.
    pub has_icon: bool,
}

/// Geometría de un marcador ya dispuesto en la barra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BookmarkGeometry {
    pub rect: RectF,
    /// Zona del texto, ya sin el hueco del ícono de carpeta si lo lleva.
    pub label: RectF,
    /// Hueco del ícono de carpeta; ancho cero en un enlace.
    pub icon: RectF,
    pub has_icon: bool,
}

/// Geometría de una pestaña.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabGeometry {
    pub rect: RectF,
    /// Zona de la X de cierre (20 x 20).
    pub close: RectF,
    /// Zona de la bocina (20 x 20), a la izquierda de la X (o en su lugar si la pestaña no
    /// muestra X). Solo se usa si la pestaña tiene sonido.
    pub audio: RectF,
    /// Área del título, ya sin la zona de la X cuando esta existe. No incluye el hueco del
    /// ícono ni del arco de carga: ver [`leading_slot`].
    pub title: RectF,
    /// Hueco de 16 x 16 del ícono del sitio (o del arco de carga), al inicio de la pestaña.
    pub icon: RectF,
    /// La pestaña puede mostrar X: es la activa o es lo bastante ancha.
    pub close_enabled: bool,
}

impl TabGeometry {
    /// La misma geometría corrida `dx` DIP en horizontal.
    pub fn translated(&self, dx: f32) -> TabGeometry {
        let shift = |r: RectF| RectF::new(r.x + dx, r.y, r.width, r.height);
        TabGeometry {
            rect: shift(self.rect),
            close: shift(self.close),
            audio: shift(self.audio),
            title: shift(self.title),
            icon: shift(self.icon),
            close_enabled: self.close_enabled,
        }
    }
}

/// Geometría de la etiqueta de un grupo de pestañas y de la línea bajo sus pestañas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelGeometry {
    /// Identificador del grupo.
    pub id: u64,
    /// Píldora (o punto) de la etiqueta; también es lo que se pulsa y se arrastra.
    pub rect: RectF,
    /// Línea fina del color del grupo bajo sus pestañas; `None` si está plegado.
    pub line: Option<RectF>,
    /// Primera pestaña del grupo y la siguiente a la última (índices de la lista).
    pub start: usize,
    pub end: usize,
}

/// Disposición completa de la interfaz para un ancho dado.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub tab_bar: RectF,
    /// Símbolo de TECNOSOFTT, a la izquierda de la barra de título.
    pub symbol: RectF,
    pub minimize: RectF,
    pub maximize: RectF,
    pub close_window: RectF,
    pub toolbar: RectF,
    pub tabs: Vec<TabGeometry>,
    /// Etiquetas de los grupos de pestañas, de izquierda a derecha.
    pub labels: Vec<LabelGeometry>,
    /// Borde izquierdo del área donde se dibujan pestañas.
    pub tabs_clip_left: f32,
    /// Borde derecho del área donde se dibujan pestañas (hasta el botón +).
    pub tabs_clip_right: f32,
    /// Desplazamiento horizontal aplicado a las pestañas, ya acotado.
    pub scroll: f32,
    /// Mayor desplazamiento posible; cero si todas caben.
    pub max_scroll: f32,
    pub new_tab: RectF,
    pub back: RectF,
    pub forward: RectF,
    pub reload: RectF,
    pub address: RectF,
    /// Estrella, dentro del campo de dirección a la derecha.
    pub star: RectF,
    /// Llave del gestor de contraseñas, justo a la izquierda de la estrella (solo se muestra
    /// con una página que pide contraseña; la disposición no lo sabe).
    pub key: RectF,
    /// Señal de conexión sin cifrar; `None` si no la hay o no cabe (ver
    /// [`Layout::with_connection`]).
    pub connection: Option<RectF>,
    /// Indicador de zoom, junto a la estrella (a su izquierda). Siempre se calcula; solo se
    /// dibuja y responde cuando el zoom de la página no es 100 %.
    pub zoom: RectF,
    /// Botón del escudo, a la izquierda del de tema.
    pub pip: RectF,
    /// Botón de descargas, a la izquierda del de video flotante; `None` mientras no haya habido
    /// ninguna descarga (ver [`Layout::with_downloads`]).
    pub downloads: Option<RectF>,
    pub shield: RectF,
    pub context: RectF,
    pub theme: RectF,
    /// Botón del menú principal, el último de la derecha.
    pub menu: RectF,
    /// Franja de la barra de carga.
    pub load_bar: RectF,
    /// Franja de la barra de marcadores; `None` si está oculta.
    pub bookmarks_bar: Option<RectF>,
    /// Marcadores que caben en la barra, de izquierda a derecha.
    pub bookmarks: Vec<BookmarkGeometry>,
    /// Botón de desborde con los marcadores que no caben; `None` si todos caben o no hay barra.
    pub bookmarks_overflow: Option<RectF>,
}

/// Un grupo de pestañas tal como lo ve la disposición: las pestañas `start..end` (índices de
/// la lista, contiguos y sin fijar) llevan una etiqueta al inicio. Plegado, sus pestañas no
/// ocupan lugar y solo queda la etiqueta.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupSpan {
    pub id: u64,
    pub start: usize,
    pub end: usize,
    pub collapsed: bool,
    /// Ancho de la etiqueta, ya calculado con [`group_label_width`].
    pub label_w: f32,
}

/// Qué hay en la franja de pestañas: cuántas, cuántas fijadas y qué grupos. Sin grupos
/// ([`Plan::plain`]) la disposición es la de siempre.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    count: usize,
    pinned: usize,
    spans: Vec<GroupSpan>,
}

impl Plan {
    /// Sin grupos: `count` pestañas, las primeras `pinned` fijadas.
    pub fn plain(count: usize, pinned: usize) -> Self {
        Self {
            count,
            pinned: pinned.min(count),
            spans: Vec::new(),
        }
    }

    /// Con grupos. Los tramos inválidos (sobre fijadas, fuera de rango, vacíos o solapados) se
    /// descartan: la disposición nunca se rompe por datos incoherentes.
    pub fn new(count: usize, pinned: usize, spans: Vec<GroupSpan>) -> Self {
        let pinned = pinned.min(count);
        let mut kept: Vec<GroupSpan> = Vec::with_capacity(spans.len());
        let mut floor = pinned;
        for span in spans {
            if span.start >= floor && span.start < span.end && span.end <= count {
                floor = span.end;
                kept.push(span);
            }
        }
        Self {
            count,
            pinned,
            spans: kept,
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn pinned(&self) -> usize {
        self.pinned
    }

    pub fn spans(&self) -> &[GroupSpan] {
        &self.spans
    }

    /// No hay grupos: la franja es la clásica.
    pub fn is_plain(&self) -> bool {
        self.spans.is_empty()
    }

    /// Pestañas ocultas por un grupo plegado.
    fn hidden_count(&self) -> usize {
        self.spans
            .iter()
            .filter(|s| s.collapsed)
            .map(|s| s.end - s.start)
            .sum()
    }
}

/// El texto sobre el color `0xRRGGBB` debe ser oscuro (navy) y no claro: luminancia relativa
/// simple, la misma regla que `GroupColor::prefers_dark_text` de `tn-tabs`.
pub fn prefers_dark_text(rgb: u32) -> bool {
    let lin = |v: u32| {
        let s = f64::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let l = 0.2126 * lin((rgb >> 16) & 0xFF)
        + 0.7152 * lin((rgb >> 8) & 0xFF)
        + 0.0722 * lin(rgb & 0xFF);
    l > 0.35
}

/// Ancho de la etiqueta de un grupo. `text_width` es el ancho medido de lo que dice (DIP).
pub fn group_label_width(text_width: f32) -> f32 {
    text_width.clamp(0.0, GROUP_LABEL_MAX_TEXT) + 2.0 * GROUP_LABEL_PADDING
}

/// ¿Las dos pestañas son vecinas en pantalla, sin una etiqueta de grupo ni un hueco entre ellas?
pub fn tabs_touch(before: &RectF, after: &RectF) -> bool {
    before.width > 0.0 && after.width > 0.0 && (after.x - before.right() - TAB_GAP).abs() < 0.75
}

/// Tramos de grupo a partir del grupo de cada pestaña (en el orden de la lista). `info(id)`
/// devuelve `(plegado, ancho de etiqueta)` del grupo, o `None` si no se conoce (la pestaña se
/// trata entonces como sin grupo). Las fijadas nunca forman tramo; dos grupos distintos
/// seguidos forman dos tramos.
pub fn spans_from_groups(
    groups: &[Option<u64>],
    pinned: usize,
    info: &dyn Fn(u64) -> Option<(bool, f32)>,
) -> Vec<GroupSpan> {
    let mut out: Vec<GroupSpan> = Vec::new();
    for (i, group) in groups.iter().enumerate().skip(pinned) {
        let Some(id) = *group else { continue };
        if let Some(last) = out.last_mut()
            && last.id == id
            && last.end == i
        {
            last.end = i + 1;
            continue;
        }
        // Un grupo que reaparece más adelante (no contiguo) no forma un segundo tramo.
        if out.iter().any(|s| s.id == id) {
            continue;
        }
        let Some((collapsed, label_w)) = info(id) else {
            continue;
        };
        out.push(GroupSpan {
            id,
            start: i,
            end: i + 1,
            collapsed,
            label_w,
        });
    }
    out
}

/// Dónde cae cada pieza de la franja, en DIP desde el inicio de la franja (sin contar
/// [`TABS_LEFT`] ni el desplazamiento).
struct Placed {
    /// Borde izquierdo de cada pestaña; una oculta queda donde terminaría lo anterior.
    x: Vec<f32>,
    /// Ancho de cada pestaña; cero si está oculta.
    w: Vec<f32>,
    /// Borde izquierdo de la etiqueta de cada tramo.
    label_x: Vec<f32>,
    /// Final de la última pieza.
    end: f32,
}

impl Placed {
    /// Borde izquierdo de lo que va antes de la pestaña `index`: su etiqueta si abre un grupo,
    /// si no la propia pestaña.
    fn leading_x(&self, plan: &Plan, index: usize) -> f32 {
        plan.spans
            .iter()
            .position(|s| s.start == index)
            .map_or(self.x[index], |s| self.label_x[s])
    }

    /// Extensión `(inicio, fin)` de un tramo: etiqueta y pestañas visibles.
    fn span_extent(&self, plan: &Plan, span: usize) -> (f32, f32) {
        let s = &plan.spans[span];
        let x0 = self.label_x[span];
        let x1 = (s.start..s.end)
            .filter(|&i| self.w[i] > 0.0)
            .map(|i| self.x[i] + self.w[i])
            .fold(x0 + s.label_w, f32::max);
        (x0, x1)
    }
}

fn place(plan: &Plan, tab_w: f32) -> Placed {
    let mut x = 0.0f32;
    let mut any = false;
    let mut out = Placed {
        x: Vec::with_capacity(plan.count),
        w: Vec::with_capacity(plan.count),
        label_x: Vec::with_capacity(plan.spans.len()),
        end: 0.0,
    };
    let mut next = 0usize;
    let mut current: Option<usize> = None;
    for i in 0..plan.count {
        if current.is_some_and(|c| plan.spans[c].end <= i) {
            current = None;
        }
        if let Some(span) = plan.spans.get(next)
            && span.start == i
        {
            if any {
                x += TAB_GAP;
            }
            out.label_x.push(x);
            x += span.label_w;
            any = true;
            current = Some(next);
            next += 1;
        }
        if current.is_some_and(|c| plan.spans[c].collapsed) {
            out.x.push(x);
            out.w.push(0.0);
            continue;
        }
        let w = if i < plan.pinned {
            PINNED_TAB_WIDTH
        } else {
            tab_w
        };
        if any {
            x += TAB_GAP;
        }
        out.x.push(x);
        out.w.push(w);
        x += w;
        any = true;
    }
    out.end = x;
    out
}

/// Ancho de cada pestaña sin fijar para `count` pestañas en un ancho de barra de `width` DIP,
/// de las cuales las primeras `pinned` están fijadas (angostas, de [`PINNED_TAB_WIDTH`]).
pub fn tab_width(width: f32, count: usize, pinned: usize) -> f32 {
    tab_width_plan(width, &Plan::plain(count, pinned))
}

/// Como [`tab_width`], con grupos: las etiquetas y sus separaciones restan espacio y las
/// pestañas de un grupo plegado no cuentan.
pub fn tab_width_plan(width: f32, plan: &Plan) -> f32 {
    let loose = (plan.count - plan.pinned).saturating_sub(plan.hidden_count());
    if loose == 0 {
        return TAB_MAX_WIDTH;
    }
    let labels: f32 = plan.spans.iter().map(|s| s.label_w).sum();
    let items = plan.pinned + loose + plan.spans.len();
    let available = width
        - TABS_LEFT
        - TABS_RIGHT_RESERVED
        - NEW_TAB_SIZE
        - NEW_TAB_GAP
        - TAB_GAP * (items - 1) as f32
        - PINNED_TAB_WIDTH * plan.pinned as f32
        - labels;
    (available / loose as f32).clamp(TAB_MIN_WIDTH, TAB_MAX_WIDTH)
}

/// Medidas de la franja de pestañas, sin desplazamiento.
struct Strip {
    tab_w: f32,
    new_tab_x: f32,
    clip_left: f32,
    clip_right: f32,
    max_scroll: f32,
}

fn strip(width: f32, plan: &Plan) -> (Strip, Placed) {
    let tab_w = tab_width_plan(width, plan);
    let placed = place(plan, tab_w);
    let content_right = TABS_LEFT + placed.end;
    // El botón + sigue a la última pestaña; si no cabe, se ancla al borde derecho.
    let natural_x = if plan.count == 0 {
        TABS_LEFT
    } else {
        content_right + NEW_TAB_GAP
    };
    let max_x = (width - TABS_RIGHT_RESERVED - NEW_TAB_SIZE).max(TABS_LEFT);
    let s = if natural_x > max_x + 0.01 {
        let clip_right = max_x - TAB_GAP;
        Strip {
            tab_w,
            new_tab_x: max_x,
            clip_left: TABS_LEFT,
            clip_right,
            max_scroll: (content_right - clip_right).max(0.0),
        }
    } else {
        Strip {
            tab_w,
            new_tab_x: natural_x,
            clip_left: 0.0,
            clip_right: width,
            max_scroll: 0.0,
        }
    };
    (s, placed)
}

#[cfg(test)]
/// Mayor desplazamiento de la barra de pestañas; cero si todas caben a su ancho mínimo.
pub fn max_scroll(width: f32, count: usize, pinned: usize) -> f32 {
    max_scroll_plan(width, &Plan::plain(count, pinned))
}

pub fn max_scroll_plan(width: f32, plan: &Plan) -> f32 {
    strip(width.max(0.0), plan).0.max_scroll
}

#[cfg(test)]
/// Lo que mueve un paso de rueda: una pestaña con su separación (la angosta si solo hay
/// fijadas).
pub fn scroll_step(width: f32, count: usize, pinned: usize) -> f32 {
    scroll_step_plan(width, &Plan::plain(count, pinned))
}

pub fn scroll_step_plan(width: f32, plan: &Plan) -> f32 {
    let (s, _) = strip(width.max(0.0), plan);
    if plan.pinned >= plan.count && plan.count > 0 {
        PINNED_TAB_WIDTH + TAB_GAP
    } else {
        s.tab_w + TAB_GAP
    }
}

#[cfg(test)]
/// Desplazamiento mínimo, partiendo de `scroll`, para que la pestaña `index` quede entera a
/// la vista. Si ya se ve, devuelve `scroll` acotado.
pub fn reveal_scroll(width: f32, count: usize, pinned: usize, scroll: f32, index: usize) -> f32 {
    reveal_scroll_plan(width, &Plan::plain(count, pinned), scroll, index)
}

pub fn reveal_scroll_plan(width: f32, plan: &Plan, scroll: f32, index: usize) -> f32 {
    let (s, placed) = strip(width.max(0.0), plan);
    let scroll = scroll.clamp(0.0, s.max_scroll);
    if s.max_scroll <= 0.0 || index >= plan.count {
        return scroll;
    }
    let start = placed.x[index];
    let tab_w = placed.w[index];
    // Si queda a la izquierda del área, su borde izquierdo pasa a ser el del área. Si se
    // pasa por la derecha, su final se pega al recorte derecho.
    let right_min = TABS_LEFT + start + tab_w - s.clip_right;
    let revealed = if scroll > start {
        start
    } else if scroll < right_min {
        right_min
    } else {
        scroll
    };
    revealed.clamp(0.0, s.max_scroll)
}

/// Espacio que se reserva antes del título: el ícono (16 + 8), el arco de carga sin ícono
/// (18) o nada.
pub fn leading_slot(has_icon: bool, loading: bool) -> f32 {
    if has_icon {
        TAB_ICON_SIZE + TAB_ICON_GAP
    } else if loading {
        SPINNER_SLOT
    } else {
        0.0
    }
}

/// Zona donde puede caer el arco de carga de una pestaña: sobre el hueco del ícono o al inicio
/// del título. Lleva 1 DIP de margen por el borde suavizado.
pub fn spinner_area(geo: &TabGeometry) -> RectF {
    let cy = geo.rect.y + geo.rect.height / 2.0;
    let left = geo.icon.x.min(geo.title.x);
    let right = geo.icon.right().max(geo.title.x + SPINNER_EXTENT);
    let top = geo.icon.y.min(cy - SPINNER_EXTENT / 2.0);
    let bottom = geo.icon.bottom().max(cy + SPINNER_EXTENT / 2.0);
    RectF::new(left, top, right - left, bottom - top).inflate(1.0)
}

/// Ancho total de un marcador: relleno a los lados, el ícono de carpeta (si lo lleva) y el
/// texto recortado.
fn bookmark_item_width(m: &BookmarkMetric) -> f32 {
    let label = m.label_width.clamp(0.0, BOOKMARK_MAX_LABEL);
    let icon = if m.has_icon {
        BOOKMARK_ICON_SIZE + BOOKMARK_ICON_GAP
    } else {
        0.0
    };
    2.0 * BOOKMARK_ITEM_PADDING + icon + label
}

/// Dispone los marcadores de izquierda a derecha hasta `right_limit`. Devuelve los que caben y
/// si alguno quedó fuera.
fn lay_bookmarks(
    metrics: &[BookmarkMetric],
    item_y: f32,
    right_limit: f32,
) -> (Vec<BookmarkGeometry>, bool) {
    let mut geoms = Vec::new();
    let mut x = BOOKMARK_BAR_LEFT;
    for m in metrics {
        let w = bookmark_item_width(m);
        if x + w > right_limit + 0.01 {
            return (geoms, true);
        }
        let rect = RectF::new(x, item_y, w, BOOKMARK_ITEM_HEIGHT);
        let icon = if m.has_icon {
            RectF::new(
                rect.x + BOOKMARK_ITEM_PADDING,
                item_y + (BOOKMARK_ITEM_HEIGHT - BOOKMARK_ICON_SIZE) / 2.0,
                BOOKMARK_ICON_SIZE,
                BOOKMARK_ICON_SIZE,
            )
        } else {
            RectF::new(
                rect.x + BOOKMARK_ITEM_PADDING,
                item_y,
                0.0,
                BOOKMARK_ITEM_HEIGHT,
            )
        };
        let label_x = if m.has_icon {
            icon.right() + BOOKMARK_ICON_GAP
        } else {
            rect.x + BOOKMARK_ITEM_PADDING
        };
        let label = RectF::new(
            label_x,
            item_y,
            (rect.right() - BOOKMARK_ITEM_PADDING - label_x).max(0.0),
            BOOKMARK_ITEM_HEIGHT,
        );
        geoms.push(BookmarkGeometry {
            rect,
            label,
            icon,
            has_icon: m.has_icon,
        });
        x = rect.right() + BOOKMARK_ITEM_GAP;
    }
    (geoms, false)
}

/// Desplazamiento horizontal mínimo, en DIP, para que un clic sobre una pestaña pase a ser un
/// arrastre.
pub const TAB_DRAG_THRESHOLD: f32 = 6.0;

/// Distancia, en DIP y en vertical, fuera de la barra de pestañas desde la cual soltar una
/// pestaña la saca a una ventana nueva.
pub const TAB_DETACH_DISTANCE: f32 = 40.0;

/// Soltar una pestaña con el puntero a `y` DIP (desde el borde superior de la ventana) la saca
/// de la franja: más de [`TAB_DETACH_DISTANCE`] por encima o por debajo de la barra de
/// pestañas.
pub fn tab_drag_detaches(y: f32) -> bool {
    y < -TAB_DETACH_DISTANCE || y > TAB_BAR_HEIGHT + TAB_DETACH_DISTANCE
}

/// El movimiento de `start_x` a `x` (DIP) ya es un arrastre y no un clic con pulso tembloroso.
pub fn tab_drag_started(start_x: f32, x: f32) -> bool {
    (x - start_x).abs() > TAB_DRAG_THRESHOLD
}

/// Grupo en el que se mueve la pestaña `src` al arrastrarla: las fijadas solo entre fijadas y
/// las demás solo entre las demás. Devuelve el ancho de sus pestañas, el borde izquierdo de la
/// primera del grupo (DIP, sin desplazamiento), el primer índice y cuántas son.
fn drag_group(width: f32, count: usize, pinned: usize, src: usize) -> (f32, f32, usize, usize) {
    let pinned = pinned.min(count);
    if src < pinned {
        (PINNED_TAB_WIDTH, TABS_LEFT, 0, pinned)
    } else {
        let tab_w = tab_width(width.max(0.0), count, pinned);
        let first = TABS_LEFT + pinned as f32 * (PINNED_TAB_WIDTH + TAB_GAP);
        (tab_w, first, pinned, count - pinned)
    }
}

/// Borde izquierdo (DIP, en pantalla) de la pestaña `src` arrastrada cuando el puntero está en
/// `cursor_x` y la tomó a `grab_dx` de su borde izquierdo. Se acota a su grupo (fijadas o no) y
/// a la franja visible. `scroll` es el desplazamiento de la franja.
pub fn tab_drag_left(
    width: f32,
    count: usize,
    pinned: usize,
    src: usize,
    scroll: f32,
    cursor_x: f32,
    grab_dx: f32,
) -> f32 {
    let s = strip(width.max(0.0), &Plan::plain(count, pinned)).0;
    let scroll = scroll.clamp(0.0, s.max_scroll);
    let (tab_w, first, _, n) = drag_group(width, count, pinned, src);
    let min = (first - scroll).max(TABS_LEFT);
    let last = first + n.saturating_sub(1) as f32 * (tab_w + TAB_GAP) - scroll;
    let max = (s.clip_right - tab_w).min(last).max(min);
    (cursor_x - grab_dx).clamp(min, max)
}

/// Índice final de la pestaña `src` arrastrada según el centro de su cuerpo: `left` es su
/// borde izquierdo en pantalla (DIP) y `scroll` el desplazamiento de la franja. Queda dentro de
/// su grupo: una fijada no sale de las fijadas ni una sin fijar entra en ellas.
pub fn tab_drag_index(
    width: f32,
    count: usize,
    pinned: usize,
    src: usize,
    scroll: f32,
    left: f32,
) -> usize {
    if count == 0 {
        return 0;
    }
    let s = strip(width.max(0.0), &Plan::plain(count, pinned)).0;
    let scroll = scroll.clamp(0.0, s.max_scroll);
    let (tab_w, first, base, n) = drag_group(width, count, pinned, src);
    if n == 0 {
        return src.min(count - 1);
    }
    let center = left + tab_w / 2.0 + scroll - first;
    let slot = (center / (tab_w + TAB_GAP)).floor();
    let slot = if slot <= 0.0 {
        0
    } else {
        (slot as usize).min(n - 1)
    };
    base + slot
}

/// Lugar que ocupa la pestaña `i` mientras la pestaña `src` se arrastra hacia el lugar
/// `slot`: la arrastrada va en `slot` y las demás se corren para dejarle espacio.
pub fn tab_drag_display_index(i: usize, src: usize, slot: usize) -> usize {
    if i == src {
        return slot;
    }
    let rank = if i < src { i } else { i - 1 };
    if rank >= slot { rank + 1 } else { rank }
}

/// Lo que se arrastra en una franja con grupos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragItem {
    /// Una pestaña, por índice de la lista.
    Tab(usize),
    /// Un grupo entero (etiqueta y pestañas), por índice de su etiqueta en [`Layout::labels`].
    Group(usize),
}

/// Dónde caería lo arrastrado en una franja con grupos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragDrop {
    /// Una pestaña: índice final en la lista. Un grupo: hueco de destino contado sobre las
    /// demás pestañas (el `to` de `move_group`).
    pub slot: usize,
    /// Borde, en pantalla (DIP), donde se dibuja la marca de inserción.
    pub indicator_x: f32,
}

/// Extensión `(inicio, fin)`, sin desplazamiento, de lo arrastrado.
fn drag_extent(plan: &Plan, placed: &Placed, item: DragItem) -> Option<(f32, f32)> {
    match item {
        DragItem::Tab(i) => (i < plan.count).then(|| (placed.x[i], placed.x[i] + placed.w[i])),
        DragItem::Group(n) => (n < plan.spans.len()).then(|| placed.span_extent(plan, n)),
    }
}

/// Borde izquierdo (DIP, en pantalla) de lo arrastrado cuando el puntero está en `cursor_x` y
/// lo tomó a `grab_dx` de su borde izquierdo, en una franja con grupos. Una fijada se acota
/// entre las fijadas; una pestaña o un grupo, entre lo que no está fijado.
pub fn drag_left_plan(
    width: f32,
    plan: &Plan,
    item: DragItem,
    scroll: f32,
    cursor_x: f32,
    grab_dx: f32,
) -> f32 {
    let (s, placed) = strip(width.max(0.0), plan);
    let scroll = scroll.clamp(0.0, s.max_scroll);
    let Some((x0, x1)) = drag_extent(plan, &placed, item) else {
        return cursor_x - grab_dx;
    };
    let w = x1 - x0;
    let (lo, hi) = match item {
        DragItem::Tab(i) if i < plan.pinned => (0.0, placed.x[plan.pinned - 1]),
        _ => {
            let first = if plan.pinned < plan.count {
                placed.leading_x(plan, plan.pinned)
            } else {
                0.0
            };
            (first, placed.end - w)
        }
    };
    let min = (TABS_LEFT + lo - scroll).max(TABS_LEFT);
    let max = (TABS_LEFT + hi - scroll).min(s.clip_right - w).max(min);
    (cursor_x - grab_dx).clamp(min, max)
}

/// Dónde caería lo arrastrado, según su centro, en una franja con grupos. `left` es su borde
/// izquierdo en pantalla (DIP). Se compara con el centro de cada pestaña visible; las de un
/// grupo plegado cuentan todas o ninguna, de modo que nunca se cae dentro de un grupo plegado.
pub fn drag_drop_plan(
    width: f32,
    plan: &Plan,
    item: DragItem,
    scroll: f32,
    left: f32,
) -> Option<DragDrop> {
    let (s, placed) = strip(width.max(0.0), plan);
    let scroll = scroll.clamp(0.0, s.max_scroll);
    let (x0, x1) = drag_extent(plan, &placed, item)?;
    // Bordes de lo arrastrado, sin desplazamiento ni margen izquierdo.
    let edge_left = left + scroll - TABS_LEFT;
    let edge_right = edge_left + (x1 - x0);
    // Piezas contra las que se compara, en orden: las pestañas de su zona sin lo arrastrado.
    let (base, others): (usize, Vec<usize>) = match item {
        DragItem::Tab(i) if i < plan.pinned => (0, (0..plan.pinned).filter(|&j| j != i).collect()),
        DragItem::Tab(i) => (
            plan.pinned,
            (plan.pinned..plan.count).filter(|&j| j != i).collect(),
        ),
        DragItem::Group(n) => {
            let span = &plan.spans[n];
            (
                0,
                (0..plan.count)
                    .filter(|&j| j < span.start || j >= span.end)
                    .collect(),
            )
        }
    };
    // Primera pestaña de la lista que está después de lo arrastrado en su sitio de origen.
    let origin_end = match item {
        DragItem::Tab(i) => i + 1,
        DragItem::Group(n) => plan.spans[n].end,
    };
    // Como en Chrome, una pieza cede el paso cuando el borde de lo arrastrado que va por
    // delante pasa de su centro: el izquierdo si se mueve hacia atrás, el derecho hacia delante.
    let passed = others
        .iter()
        .filter(|&&j| {
            let center = placed.x[j] + placed.w[j] / 2.0;
            if j < origin_end {
                center <= edge_left
            } else {
                center < edge_right
            }
        })
        .count();
    let edge = if let Some(&k) = others.get(passed) {
        placed.leading_x(plan, k) - TAB_GAP / 2.0
    } else if let Some(&j) = others.last() {
        placed.x[j] + placed.w[j] + TAB_GAP / 2.0
    } else {
        x0
    };
    Some(DragDrop {
        slot: base + passed,
        indicator_x: TABS_LEFT + edge - scroll,
    })
}

#[cfg(test)]
/// Calcula la disposición. `pinned` es cuántas de las primeras pestañas están fijadas. `active`
/// es el índice de la pestaña activa, si hay. `scroll` es el desplazamiento horizontal pedido,
/// en DIP; se acota a lo posible. `bookmarks` son las medidas
/// de los marcadores de la barra, o `None` si la barra está oculta.
pub fn compute(
    width: f32,
    tab_count: usize,
    pinned: usize,
    active: Option<usize>,
    scroll: f32,
    bookmarks: Option<&[BookmarkMetric]>,
) -> Layout {
    compute_plan(
        width,
        &Plan::plain(tab_count, pinned),
        active,
        scroll,
        bookmarks,
    )
}

/// Como [`compute`], con grupos de pestañas: cada grupo trae su etiqueta ([`Layout::labels`]) y
/// las pestañas de uno plegado quedan con rectángulo de ancho cero (no se ven ni se pulsan).
pub fn compute_plan(
    width: f32,
    plan: &Plan,
    active: Option<usize>,
    scroll: f32,
    bookmarks: Option<&[BookmarkMetric]>,
) -> Layout {
    let width = width.max(0.0);
    let pinned = plan.pinned;
    let (s, placed) = strip(width, plan);
    let tab_w = s.tab_w;
    let tab_y = TAB_TOP;
    let scroll = scroll.clamp(0.0, s.max_scroll);

    let tabs: Vec<TabGeometry> = (0..plan.count)
        .map(|i| {
            let x = TABS_LEFT + placed.x[i] - scroll;
            let rect = RectF::new(x, tab_y, placed.w[i], TAB_HEIGHT);
            if placed.w[i] <= 0.0 {
                // Oculta por un grupo plegado: sin zonas.
                let nothing = RectF::new(x, tab_y, 0.0, TAB_HEIGHT);
                return TabGeometry {
                    rect,
                    close: nothing,
                    audio: nothing,
                    title: nothing,
                    icon: nothing,
                    close_enabled: false,
                };
            }
            if i < pinned {
                // Fijada: solo el ícono, centrado; sin X, sin bocina y sin título.
                let icon = RectF::new(
                    rect.x + (rect.width - TAB_ICON_SIZE) / 2.0,
                    tab_y + (TAB_HEIGHT - TAB_ICON_SIZE) / 2.0,
                    TAB_ICON_SIZE,
                    TAB_ICON_SIZE,
                );
                let nothing = RectF::new(icon.x, tab_y, 0.0, TAB_HEIGHT);
                return TabGeometry {
                    rect,
                    close: nothing,
                    audio: nothing,
                    title: nothing,
                    icon,
                    close_enabled: false,
                };
            }
            let close_enabled = active == Some(i) || tab_w >= TAB_CLOSE_MIN_TAB_WIDTH;
            let close = RectF::new(
                rect.right() - CLOSE_RIGHT_MARGIN - CLOSE_ZONE,
                tab_y + (TAB_HEIGHT - CLOSE_ZONE) / 2.0,
                CLOSE_ZONE,
                CLOSE_ZONE,
            );
            let title_right = if close_enabled {
                close.x - 2.0
            } else {
                rect.right() - TAB_PADDING
            };
            let audio = if close_enabled {
                RectF::new(close.x - CLOSE_ZONE, close.y, CLOSE_ZONE, CLOSE_ZONE)
            } else {
                close
            };
            let title_x = rect.x + TAB_PADDING;
            let title = RectF::new(title_x, tab_y, (title_right - title_x).max(0.0), TAB_HEIGHT);
            let icon = RectF::new(
                title_x,
                tab_y + (TAB_HEIGHT - TAB_ICON_SIZE) / 2.0,
                TAB_ICON_SIZE,
                TAB_ICON_SIZE,
            );
            TabGeometry {
                rect,
                close,
                audio,
                title,
                icon,
                close_enabled,
            }
        })
        .collect();

    let labels: Vec<LabelGeometry> = plan
        .spans
        .iter()
        .enumerate()
        .map(|(n, span)| {
            let (x0, x1) = placed.span_extent(plan, n);
            let rect = RectF::new(
                TABS_LEFT + placed.label_x[n] - scroll,
                tab_y + (TAB_HEIGHT - GROUP_LABEL_HEIGHT) / 2.0,
                span.label_w,
                GROUP_LABEL_HEIGHT,
            );
            let line = (!span.collapsed).then(|| {
                RectF::new(
                    TABS_LEFT + x0 - scroll,
                    tab_y + TAB_HEIGHT + GROUP_LINE_OFFSET,
                    x1 - x0,
                    GROUP_LINE_HEIGHT,
                )
            });
            LabelGeometry {
                id: span.id,
                rect,
                line,
                start: span.start,
                end: span.end,
            }
        })
        .collect();

    let new_tab = RectF::new(
        s.new_tab_x,
        tab_y + (TAB_HEIGHT - NEW_TAB_SIZE) / 2.0,
        NEW_TAB_SIZE,
        NEW_TAB_SIZE,
    );

    let button_y = TAB_BAR_HEIGHT + TOOLBAR_TOP;
    let button = |i: f32| {
        RectF::new(
            TOOLBAR_LEFT_MARGIN + i * (BUTTON_SIZE + BUTTON_GAP),
            button_y,
            BUTTON_SIZE,
            BUTTON_SIZE,
        )
    };
    let back = button(0.0);
    let forward = button(1.0);
    let reload = button(2.0);
    let menu = RectF::new(
        (width - THEME_RIGHT_MARGIN - BUTTON_SIZE)
            .max(reload.right() + ADDRESS_GAP + 4.0 * (BUTTON_SIZE + BUTTON_GAP)),
        button_y,
        BUTTON_SIZE,
        BUTTON_SIZE,
    );
    let theme = RectF::new(
        menu.x - BUTTON_GAP - BUTTON_SIZE,
        button_y,
        BUTTON_SIZE,
        BUTTON_SIZE,
    );
    let context = RectF::new(
        theme.x - BUTTON_GAP - BUTTON_SIZE,
        button_y,
        BUTTON_SIZE,
        BUTTON_SIZE,
    );
    let shield = RectF::new(
        context.x - BUTTON_GAP - BUTTON_SIZE,
        button_y,
        BUTTON_SIZE,
        BUTTON_SIZE,
    );
    let pip = RectF::new(
        shield.x - BUTTON_GAP - BUTTON_SIZE,
        button_y,
        BUTTON_SIZE,
        BUTTON_SIZE,
    );
    let address_x = reload.right() + ADDRESS_GAP;
    let address = RectF::new(
        address_x,
        button_y,
        (pip.x - ADDRESS_GAP - address_x).max(0.0),
        ADDRESS_HEIGHT,
    );
    let star = RectF::new(
        address.right() - STAR_INSET - STAR_SIZE,
        address.y + (ADDRESS_HEIGHT - STAR_SIZE) / 2.0,
        STAR_SIZE,
        STAR_SIZE,
    );

    let key = RectF::new(star.x - STAR_SIZE, star.y, STAR_SIZE, STAR_SIZE);

    let caption = |i: f32| {
        RectF::new(
            width - CAPTION_BUTTONS_WIDTH + i * CAPTION_BUTTON_WIDTH,
            0.0,
            CAPTION_BUTTON_WIDTH,
            TAB_BAR_HEIGHT,
        )
    };

    // Barra de marcadores: justo bajo la barra de carga, a lo ancho. Los que no caben van al
    // botón de desborde de la derecha.
    let (bookmarks_bar, bookmark_geoms, bookmarks_overflow) = match bookmarks {
        Some(metrics) => {
            let bar = RectF::new(0.0, CHROME_HEIGHT, width, BOOKMARKS_BAR_HEIGHT);
            let item_y = CHROME_HEIGHT + (BOOKMARKS_BAR_HEIGHT - BOOKMARK_ITEM_HEIGHT) / 2.0;
            let (all, truncated) = lay_bookmarks(metrics, item_y, width - BOOKMARK_BAR_LEFT);
            if truncated {
                let limit = width - BOOKMARK_BAR_LEFT - BOOKMARK_OVERFLOW_WIDTH - BOOKMARK_ITEM_GAP;
                let (geoms, _) = lay_bookmarks(metrics, item_y, limit);
                let overflow = RectF::new(
                    width - BOOKMARK_BAR_LEFT - BOOKMARK_OVERFLOW_WIDTH,
                    item_y,
                    BOOKMARK_OVERFLOW_WIDTH,
                    BOOKMARK_ITEM_HEIGHT,
                );
                (Some(bar), geoms, Some(overflow))
            } else {
                (Some(bar), all, None)
            }
        }
        None => (None, Vec::new(), None),
    };

    Layout {
        tab_bar: RectF::new(0.0, 0.0, width, TAB_BAR_HEIGHT),
        symbol: RectF::new(
            SYMBOL_LEFT,
            (TAB_BAR_HEIGHT - SYMBOL_HEIGHT) / 2.0,
            SYMBOL_WIDTH,
            SYMBOL_HEIGHT,
        ),
        minimize: caption(0.0),
        maximize: caption(1.0),
        close_window: caption(2.0),
        toolbar: RectF::new(0.0, TAB_BAR_HEIGHT, width, TOOLBAR_HEIGHT),
        tabs,
        labels,
        tabs_clip_left: s.clip_left,
        tabs_clip_right: s.clip_right,
        scroll,
        max_scroll: s.max_scroll,
        new_tab,
        back,
        forward,
        reload,
        address,
        star,
        key,
        connection: None,
        zoom: RectF::new(
            star.x - STAR_INSET - ZOOM_WIDTH,
            star.y,
            ZOOM_WIDTH,
            STAR_SIZE,
        ),
        pip,
        downloads: None,
        shield,
        context,
        theme,
        menu,
        load_bar: RectF::new(0.0, TAB_BAR_HEIGHT + TOOLBAR_HEIGHT, width, LOAD_BAR_HEIGHT),
        bookmarks_bar,
        bookmarks: bookmark_geoms,
        bookmarks_overflow,
    }
}

impl Layout {
    /// Con `visible`, agrega el botón de descargas a la izquierda del de video flotante y acorta
    /// el campo de dirección (con su estrella y su llave) lo que ocupa. Sin él, la disposición
    /// es la de siempre: la barra no se mueve hasta que haya habido una descarga.
    pub fn with_downloads(mut self, visible: bool) -> Self {
        if !visible {
            self.downloads = None;
            return self;
        }
        let button = RectF::new(
            self.pip.x - BUTTON_GAP - BUTTON_SIZE,
            self.pip.y,
            BUTTON_SIZE,
            BUTTON_SIZE,
        );
        self.address.width = (button.x - ADDRESS_GAP - self.address.x).max(0.0);
        self.place_field();
        self.downloads = Some(button);
        self
    }

    /// Escribe el nombre del perfil junto a su círculo: `label` es su ancho medido (DIP); cero lo
    /// deja sin nombre. No se escribe si el campo de dirección quedaría muy corto.
    pub fn with_profile(mut self, label: f32) -> Self {
        if label <= 0.0 {
            return self;
        }
        let extra = label.min(PROFILE_MAX_TEXT) + PROFILE_PADDING;
        if self.address.width - extra < PROFILE_MIN_ADDRESS {
            return self;
        }
        self.context.x -= extra;
        self.context.width += extra;
        self.shield.x -= extra;
        self.pip.x -= extra;
        self.address.width -= extra;
        self.place_field();
        self
    }

    /// Pone la señal de conexión de `width` DIP al comienzo del campo de dirección. Si el campo
    /// quedaría muy corto va solo su signo: la señal nunca falta.
    pub fn with_connection(mut self, width: Option<f32>) -> Self {
        self.connection = width.map(|w| {
            let fits = self.address.width - w >= CONNECTION_MIN_ADDRESS;
            RectF::new(
                self.address.x + CONNECTION_INSET,
                self.address.y + (ADDRESS_HEIGHT - CONNECTION_HEIGHT) / 2.0,
                if fits { w } else { CONNECTION_HEIGHT },
                CONNECTION_HEIGHT,
            )
        });
        self
    }

    /// Donde empieza el texto de la dirección: después de la señal de conexión, si la hay.
    pub fn address_text_x(&self) -> f32 {
        self.connection
            .map_or(self.address.x + ADDRESS_PADDING, |c| {
                c.right() + CONNECTION_INSET
            })
    }

    /// La estrella, la llave y el zoom siguen al borde derecho del campo de dirección.
    fn place_field(&mut self) {
        self.star = RectF::new(
            self.address.right() - STAR_INSET - STAR_SIZE,
            self.address.y + (ADDRESS_HEIGHT - STAR_SIZE) / 2.0,
            STAR_SIZE,
            STAR_SIZE,
        );
        self.key = RectF::new(self.star.x - STAR_SIZE, self.star.y, STAR_SIZE, STAR_SIZE);
        self.zoom = RectF::new(
            self.star.x - STAR_INSET - ZOOM_WIDTH,
            self.star.y,
            ZOOM_WIDTH,
            STAR_SIZE,
        );
    }

    /// Lugar de un control, para poner su aviso al lado.
    pub fn rect_of(&self, target: Target) -> Option<RectF> {
        match target {
            Target::None => None,
            Target::Tab(i) => self.tabs.get(i).map(|t| t.rect),
            Target::TabClose(i) => self.tabs.get(i).map(|t| t.close),
            Target::TabAudio(i) => self.tabs.get(i).map(|t| t.audio),
            Target::GroupLabel(i) => self.labels.get(i).map(|l| l.rect),
            Target::NewTab => Some(self.new_tab),
            Target::Back => Some(self.back),
            Target::Forward => Some(self.forward),
            Target::Reload => Some(self.reload),
            Target::Address => Some(self.address),
            Target::Star => Some(self.star),
            Target::Key => Some(self.key),
            Target::Connection => self.connection,
            Target::Zoom => Some(self.zoom),
            Target::PictureInPicture => Some(self.pip),
            Target::Shield => Some(self.shield),
            Target::Downloads => self.downloads,
            Target::Context => Some(self.context),
            Target::Theme => Some(self.theme),
            Target::MainMenu => Some(self.menu),
            Target::Minimize => Some(self.minimize),
            Target::Maximize => Some(self.maximize),
            Target::CloseWindow => Some(self.close_window),
            Target::Bookmark(i) => self.bookmarks.get(i).map(|b| b.rect),
            Target::BookmarkOverflow => self.bookmarks_overflow,
        }
    }

    /// Borde inferior de la interfaz propia: donde empieza el contenido web. Con la barra de
    /// marcadores visible baja [`BOOKMARKS_BAR_HEIGHT`].
    pub fn content_top(&self) -> f32 {
        self.bookmarks_bar.map_or(CHROME_HEIGHT, |b| b.bottom())
    }

    /// Hay pestañas ocultas a la izquierda del área.
    pub fn hidden_left(&self) -> bool {
        self.scroll > 0.01
    }

    /// Hay pestañas ocultas a la derecha del área.
    pub fn hidden_right(&self) -> bool {
        self.scroll < self.max_scroll - 0.01
    }

    /// Dónde caería un marcador arrastrado y soltado en `(x, y)`. `is_folder(i)` dice si el
    /// marcador visible `i` es una carpeta. `None` lejos de la barra (soltar ahí no hace nada).
    ///
    /// Sobre un enlace, la mitad izquierda inserta antes y la derecha después. Sobre una carpeta,
    /// los bordes de [`DROP_EDGE`] insertan antes o después y el centro mete dentro. Sobre el
    /// desborde o pasado el último, después del último visible.
    pub fn drop_slot(&self, x: f32, y: f32, is_folder: &dyn Fn(usize) -> bool) -> Option<DropSlot> {
        let bar = self.bookmarks_bar?;
        if y < bar.y - DROP_SLACK || y > bar.bottom() + DROP_SLACK {
            return None;
        }
        if self.bookmarks_overflow.is_some_and(|o| x >= o.x) {
            return Some(DropSlot::Before(self.bookmarks.len()));
        }
        for (i, g) in self.bookmarks.iter().enumerate() {
            let r = g.rect;
            if x >= r.right() + BOOKMARK_ITEM_GAP / 2.0 {
                continue;
            }
            if is_folder(i) {
                return Some(if x < r.x + DROP_EDGE {
                    DropSlot::Before(i)
                } else if x > r.right() - DROP_EDGE {
                    DropSlot::Before(i + 1)
                } else {
                    DropSlot::Into(i)
                });
            }
            return Some(if x < r.x + r.width / 2.0 {
                DropSlot::Before(i)
            } else {
                DropSlot::Before(i + 1)
            });
        }
        Some(DropSlot::Before(self.bookmarks.len()))
    }

    /// Qué elemento queda bajo el punto `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32) -> Target {
        if y < 0.0 || y >= self.content_top() {
            return Target::None;
        }
        // Barra de marcadores: debajo de la barra de carga. Dentro de ella nada más responde.
        if let Some(bar) = self.bookmarks_bar
            && bar.contains(x, y)
        {
            for (i, g) in self.bookmarks.iter().enumerate() {
                if g.rect.contains(x, y) {
                    return Target::Bookmark(i);
                }
            }
            if let Some(o) = self.bookmarks_overflow
                && o.contains(x, y)
            {
                return Target::BookmarkOverflow;
            }
            return Target::None;
        }
        if self.minimize.contains(x, y) {
            return Target::Minimize;
        }
        if self.maximize.contains(x, y) {
            return Target::Maximize;
        }
        if self.close_window.contains(x, y) {
            return Target::CloseWindow;
        }
        if self.new_tab.contains(x, y) {
            return Target::NewTab;
        }
        if x >= self.tabs_clip_left && x < self.tabs_clip_right {
            for (i, label) in self.labels.iter().enumerate() {
                if label.rect.contains(x, y) {
                    return Target::GroupLabel(i);
                }
            }
            for (i, tab) in self.tabs.iter().enumerate() {
                if tab.close_enabled && tab.close.inflate(CLOSE_SLACK).contains(x, y) {
                    return Target::TabClose(i);
                }
                if tab.rect.contains(x, y) {
                    return Target::Tab(i);
                }
            }
        }
        if self.back.contains(x, y) {
            Target::Back
        } else if self.forward.contains(x, y) {
            Target::Forward
        } else if self.reload.contains(x, y) {
            Target::Reload
        } else if self.pip.contains(x, y) {
            Target::PictureInPicture
        } else if self.downloads.is_some_and(|d| d.contains(x, y)) {
            Target::Downloads
        } else if self.shield.contains(x, y) {
            Target::Shield
        } else if self.context.contains(x, y) {
            Target::Context
        } else if self.theme.contains(x, y) {
            Target::Theme
        } else if self.menu.contains(x, y) {
            Target::MainMenu
        } else if self.connection.is_some_and(|c| c.contains(x, y)) {
            Target::Connection
        } else if self.key.contains(x, y) {
            Target::Key
        } else if self.star.contains(x, y) {
            Target::Star
        } else if self.address.contains(x, y) {
            Target::Address
        } else {
            Target::None
        }
    }

    /// Zona no cliente bajo `(x, y)` (DIP, coordenadas cliente) para `WM_NCHITTEST`.
    ///
    /// Los botones de ventana mandan sobre el borde de redimensionar; este manda sobre las
    /// pestañas. Todo lo interactivo es cliente y el resto de la barra es título.
    pub fn nc_hit(&self, x: f32, y: f32, maximized: bool) -> NcZone {
        if y < 0.0 || y >= TAB_BAR_HEIGHT {
            return NcZone::Client;
        }
        if self.minimize.contains(x, y) {
            return NcZone::Minimize;
        }
        if self.maximize.contains(x, y) {
            return NcZone::Maximize;
        }
        if self.close_window.contains(x, y) {
            return NcZone::Close;
        }
        if !maximized && y < RESIZE_TOP {
            return if x < RESIZE_CORNER {
                NcZone::ResizeTopLeft
            } else if x >= self.tab_bar.width - RESIZE_CORNER {
                NcZone::ResizeTopRight
            } else {
                NcZone::ResizeTop
            };
        }
        if self.hit_test(x, y) != Target::None {
            NcZone::Client
        } else {
            NcZone::Caption
        }
    }
}

/// Lugar del indicador de zoom en el campo de dirección. La disposición lo calcula pegado a la
/// estrella; con la llave del gestor a la vista se corre a la izquierda de la llave para que
/// no se pisen. Lo usan el dibujo, el clic y el ancho del texto, para que coincidan.
pub fn zoom_rect(l: &Layout, key_visible: bool) -> RectF {
    if key_visible {
        RectF::new(l.key.x - ZOOM_WIDTH, l.zoom.y, l.zoom.width, l.zoom.height)
    } else {
        l.zoom
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn el_zoom_y_la_llave_no_se_pisan() {
        let l = compute(1200.0, 3, 0, Some(0), 0.0, None);
        let solo = zoom_rect(&l, false);
        assert_eq!(solo, l.zoom);
        assert!(solo.right() <= l.star.x);
        let con_llave = zoom_rect(&l, true);
        assert!(con_llave.right() <= l.key.x);
        assert!(l.key.right() <= l.star.x + f32::EPSILON);
        assert!(con_llave.x > l.address.x);
        // Con el botón de descargas el campo se acorta y el zoom se corre con la estrella.
        let d = compute(1200.0, 3, 0, Some(0), 0.0, None).with_downloads(true);
        assert!(zoom_rect(&d, false).right() <= d.star.x);
        assert!(zoom_rect(&d, true).right() <= d.key.x);
        assert!(d.star.right() <= d.address.right());
    }

    use super::*;

    #[test]
    fn drag_threshold() {
        assert!(!tab_drag_started(100.0, 105.0));
        assert!(!tab_drag_started(100.0, 94.0));
        assert!(tab_drag_started(100.0, 107.0));
        assert!(tab_drag_started(100.0, 93.0));
    }

    #[test]
    fn drag_index_follows_cursor() {
        let w = 1280.0;
        let n = 4;
        let tw = tab_width(w, n, 0);
        // Sobre su propio lugar no cambia.
        for i in 0..n {
            let left = TABS_LEFT + i as f32 * (tw + TAB_GAP);
            assert_eq!(tab_drag_index(w, n, 0, 0, 0.0, left), i);
        }
        assert_eq!(tab_drag_index(w, n, 0, 0, 0.0, -500.0), 0);
        assert_eq!(tab_drag_index(w, n, 0, 0, 0.0, 5000.0), n - 1);
        // Pasa al siguiente cuando su centro cruza el límite.
        let left = TABS_LEFT + (tw + TAB_GAP) * 0.6;
        assert_eq!(tab_drag_index(w, n, 0, 0, 0.0, left), 1);
        assert_eq!(tab_drag_index(w, 0, 0, 0, 0.0, 10.0), 0);
    }

    #[test]
    fn drag_left_is_clamped_to_the_strip() {
        let w = 1280.0;
        let n = 3;
        let tw = tab_width(w, n, 0);
        assert_eq!(tab_drag_left(w, n, 0, 0, 0.0, -50.0, 10.0), TABS_LEFT);
        let last = TABS_LEFT + 2.0 * (tw + TAB_GAP);
        assert!((tab_drag_left(w, n, 0, 0, 0.0, 4000.0, 10.0) - last).abs() < 0.001);
        assert!((tab_drag_left(w, n, 0, 0, 0.0, 200.0, 10.0) - 190.0).abs() < 0.001);
        // Con muchas pestañas no pasa del borde visible.
        let m = 40;
        let s = strip(480.0, &Plan::plain(m, 0)).0;
        let left = tab_drag_left(480.0, m, 0, 0, 0.0, 4000.0, 0.0);
        assert!(left + s.tab_w <= s.clip_right + 0.001);
    }

    #[test]
    fn drag_display_order_matches_a_move() {
        for n in 1..6usize {
            for src in 0..n {
                for slot in 0..n {
                    let mut order: Vec<usize> = (0..n).collect();
                    let item = order.remove(src);
                    order.insert(slot, item);
                    for i in 0..n {
                        assert_eq!(order[tab_drag_display_index(i, src, slot)], i);
                    }
                }
            }
        }
    }

    #[test]
    fn drag_stays_inside_its_group() {
        let (w, n, pinned) = (1280.0, 6, 2);
        // Una sin fijar arrastrada hasta el borde izquierdo no entra en las fijadas.
        let left = tab_drag_left(w, n, pinned, 4, 0.0, -500.0, 0.0);
        assert_eq!(tab_drag_index(w, n, pinned, 4, 0.0, left), pinned);
        assert!(left >= TABS_LEFT + pinned as f32 * (PINNED_TAB_WIDTH + TAB_GAP) - 0.001);
        // Una fijada arrastrada lejos a la derecha queda en la última fijada.
        let left = tab_drag_left(w, n, pinned, 0, 0.0, 5000.0, 0.0);
        assert_eq!(tab_drag_index(w, n, pinned, 0, 0.0, left), pinned - 1);
        // Sin fijadas se comporta como antes.
        assert_eq!(tab_drag_index(w, n, 0, 3, 0.0, -500.0), 0);
    }

    #[test]
    fn translated_geometry_keeps_sizes() {
        let layout = compute(800.0, 2, 0, Some(0), 0.0, None);
        let geo = layout.tabs[0];
        let moved = geo.translated(30.0);
        assert!((moved.rect.x - geo.rect.x - 30.0).abs() < 0.001);
        assert!((moved.close.x - geo.close.x - 30.0).abs() < 0.001);
        assert_eq!(moved.rect.width, geo.rect.width);
    }

    #[test]
    fn tab_width_is_clamped() {
        assert_eq!(tab_width(1280.0, 1, 0), TAB_MAX_WIDTH);
        assert_eq!(tab_width(480.0, 40, 0), TAB_MIN_WIDTH);
        let w = tab_width(1280.0, 14, 0);
        assert!(w > TAB_MIN_WIDTH && w < TAB_MAX_WIDTH);
    }

    #[test]
    fn tabs_fill_available_space_without_overlap() {
        let layout = compute(1280.0, 14, 0, Some(0), 0.0, None);
        for pair in layout.tabs.windows(2) {
            assert!((pair[1].rect.x - pair[0].rect.right() - TAB_GAP).abs() < 0.001);
        }
        let last = layout.tabs.last().map(|t| t.rect.right()).unwrap_or(0.0);
        assert!((layout.new_tab.x - last - NEW_TAB_GAP).abs() < 0.001);
        assert!(layout.new_tab.right() <= 1280.0 - TABS_RIGHT_RESERVED + 0.001);
    }

    #[test]
    fn tabs_float_two_dip_below_the_top_edge() {
        let layout = compute(800.0, 3, 0, Some(1), 0.0, None);
        for tab in &layout.tabs {
            assert_eq!(tab.rect.y, 2.0);
            assert_eq!(tab.rect.height, 34.0);
            // Quedan 8 DIP libres bajo la pestaña.
            assert_eq!(TAB_BAR_HEIGHT - tab.rect.bottom(), 8.0);
        }
        assert_eq!(layout.tabs[0].rect.x, TABS_LEFT);
        assert_eq!(TAB_RADIUS, 8.0);
    }

    #[test]
    fn chrome_is_96_tall() {
        assert_eq!(CHROME_HEIGHT, 96.0);
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, None);
        assert_eq!(layout.load_bar.y, 94.0);
        assert_eq!(layout.load_bar.height, 2.0);
        assert_eq!(layout.load_bar.bottom(), CHROME_HEIGHT);
        assert_eq!(layout.toolbar.height, 50.0);
    }

    #[test]
    fn new_tab_is_32_square_and_centered_on_tabs() {
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, None);
        let n = layout.new_tab;
        assert_eq!((n.width, n.height), (32.0, 32.0));
        let tab = layout.tabs[0].rect;
        assert_eq!(n.y + n.height / 2.0, tab.y + tab.height / 2.0);
    }

    #[test]
    fn overflow_pins_new_tab_to_right_edge() {
        let layout = compute(480.0, 14, 0, Some(0), 0.0, None);
        assert!((layout.new_tab.right() - (480.0 - TABS_RIGHT_RESERVED)).abs() < 0.001);
        assert!(layout.tabs_clip_right < 480.0);
        // Una pestaña más allá del recorte no recibe clics.
        let hidden = layout.tabs[13].rect;
        assert_eq!(
            layout.hit_test(hidden.x + 5.0, hidden.y + 10.0),
            Target::None
        );
    }

    #[test]
    fn close_button_rules_depend_on_width() {
        // Anchas: todas pueden mostrar X.
        let wide = compute(1280.0, 4, 0, Some(0), 0.0, None);
        assert!(wide.tabs.iter().all(|t| t.close_enabled));
        // Muy estrechas (menos de 72): solo la activa.
        let narrow = compute(480.0, 10, 0, Some(2), 0.0, None);
        assert!(narrow.tabs[0].rect.width < TAB_CLOSE_MIN_TAB_WIDTH);
        for (i, tab) in narrow.tabs.iter().enumerate() {
            assert_eq!(tab.close_enabled, i == 2);
        }
    }

    #[test]
    fn title_leaves_room_for_close_zone() {
        let layout = compute(1280.0, 4, 0, Some(0), 0.0, None);
        let tab = &layout.tabs[0];
        assert!(tab.title.right() <= tab.close.x);
        assert_eq!(tab.title.x, tab.rect.x + TAB_PADDING);
    }

    #[test]
    fn toolbar_geometry_matches_spec() {
        let layout = compute(1280.0, 1, 0, Some(0), 0.0, None);
        for b in [
            layout.back,
            layout.forward,
            layout.reload,
            layout.pip,
            layout.shield,
            layout.context,
            layout.theme,
            layout.menu,
        ] {
            assert_eq!((b.width, b.height), (36.0, 36.0));
            assert_eq!(b.y, TAB_BAR_HEIGHT + 8.0);
            assert!(b.bottom() <= TAB_BAR_HEIGHT + TOOLBAR_HEIGHT);
        }
        assert_eq!(layout.back.x, 12.0);
        assert_eq!(layout.forward.x - layout.back.right(), 4.0);
        assert_eq!(layout.address.x - layout.reload.right(), 6.0);
        assert_eq!(layout.pip.x - layout.address.right(), 6.0);
        assert_eq!(layout.shield.x - layout.pip.right(), 4.0);
        assert_eq!(layout.context.x - layout.shield.right(), 4.0);
        assert_eq!(layout.theme.x - layout.context.right(), 4.0);
        assert_eq!(layout.menu.x - layout.theme.right(), 4.0);
        assert_eq!(1280.0 - layout.menu.right(), 12.0);
        assert_eq!(layout.address.height, 36.0);
        assert_eq!(layout.address.y, layout.back.y);
    }

    #[test]
    fn address_fits_at_minimum_width() {
        let layout = compute(MIN_WIDTH, 4, 0, Some(0), 0.0, None);
        // Con el selector de contexto el campo mide 172 DIP al ancho mínimo (antes 212).
        assert!(layout.address.width > 160.0);
        assert!(layout.menu.right() <= MIN_WIDTH);
        assert!(layout.address.right() < layout.pip.x);
    }

    #[test]
    fn hit_test_finds_each_target() {
        let layout = compute(1280.0, 3, 0, Some(1), 0.0, None);
        let c = |r: RectF| (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let (x, y) = c(layout.tabs[0].rect);
        assert_eq!(layout.hit_test(x, y), Target::Tab(0));
        let (x, y) = c(layout.tabs[1].close);
        assert_eq!(layout.hit_test(x, y), Target::TabClose(1));
        let (x, y) = c(layout.new_tab);
        assert_eq!(layout.hit_test(x, y), Target::NewTab);
        let (x, y) = c(layout.back);
        assert_eq!(layout.hit_test(x, y), Target::Back);
        let (x, y) = c(layout.forward);
        assert_eq!(layout.hit_test(x, y), Target::Forward);
        let (x, y) = c(layout.reload);
        assert_eq!(layout.hit_test(x, y), Target::Reload);
        let (x, y) = c(layout.address);
        assert_eq!(layout.hit_test(x, y), Target::Address);
        let (x, y) = c(layout.theme);
        assert_eq!(layout.hit_test(x, y), Target::Theme);
        let (x, y) = c(layout.menu);
        assert_eq!(layout.hit_test(x, y), Target::MainMenu);
        let (x, y) = c(layout.shield);
        assert_eq!(layout.hit_test(x, y), Target::Shield);
        let (x, y) = c(layout.pip);
        assert_eq!(layout.hit_test(x, y), Target::PictureInPicture);
        let (x, y) = c(layout.context);
        assert_eq!(layout.hit_test(x, y), Target::Context);
        assert_eq!(layout.hit_test(1275.0, 60.0), Target::None);
        // La barra de carga no recibe clics.
        assert_eq!(layout.hit_test(600.0, 95.0), Target::None);
        assert_eq!(layout.hit_test(100.0, CHROME_HEIGHT + 5.0), Target::None);
        assert_eq!(layout.hit_test(-1.0, 10.0), Target::None);
    }

    #[test]
    fn el_boton_de_descargas_solo_existe_si_se_pide_y_acorta_la_direccion() {
        let base = compute(1280.0, 3, 0, Some(1), 0.0, None);
        assert!(base.downloads.is_none());
        let same = base.clone().with_downloads(false);
        assert_eq!(same, base);

        let with = base.clone().with_downloads(true);
        let button = with.downloads.expect("el botón existe");
        // Entre la dirección y el botón de video flotante, con el mismo hueco de siempre.
        assert_eq!(with.pip.x - button.right(), BUTTON_GAP);
        assert_eq!(button.x - with.address.right(), ADDRESS_GAP);
        assert!(with.address.width < base.address.width);
        assert_eq!(with.address.x, base.address.x);
        // La estrella y la llave siguen dentro del campo.
        assert!(with.star.right() <= with.address.right());
        assert!(with.key.right() <= with.star.x + 0.001);
        let (x, y) = (button.x + 1.0, button.y + 1.0);
        assert_eq!(with.hit_test(x, y), Target::Downloads);
        // Sin el botón, ese punto ya no es de nadie en particular.
        assert_ne!(base.hit_test(x, y), Target::Downloads);
    }

    #[test]
    fn el_nombre_del_perfil_corre_la_barra_y_respeta_la_direccion() {
        let base = compute(1280.0, 3, 0, Some(1), 0.0, None);
        assert_eq!(base.clone().with_profile(0.0), base);
        let named = base.clone().with_profile(50.0);
        let extra = 50.0 + PROFILE_PADDING;
        assert_eq!(named.context.right(), base.context.right());
        assert_eq!(named.context.width, base.context.width + extra);
        assert_eq!(named.shield.x, base.shield.x - extra);
        assert_eq!(named.pip.x - named.address.right(), ADDRESS_GAP);
        assert!(named.star.right() <= named.address.right());
        // Un nombre largo se recorta y, en una ventana angosta, no se escribe.
        let long = base.clone().with_profile(900.0);
        assert_eq!(
            long.context.width,
            base.context.width + PROFILE_MAX_TEXT + PROFILE_PADDING
        );
        let narrow = compute(MIN_WIDTH, 3, 0, Some(1), 0.0, None);
        assert_eq!(narrow.clone().with_profile(50.0), narrow);
        // Con descargas, todo sigue en orden.
        let both = named.with_downloads(true);
        let button = both.downloads.expect("el botón existe");
        assert_eq!(both.pip.x - button.right(), BUTTON_GAP);
        assert_eq!(button.x - both.address.right(), ADDRESS_GAP);
    }

    #[test]
    fn la_senal_de_conexion_va_dentro_del_campo_y_se_acorta_si_no_cabe() {
        let base = compute(1280.0, 3, 0, Some(1), 0.0, None);
        assert_eq!(base.address_text_x(), base.address.x + ADDRESS_PADDING);
        let with = base.clone().with_connection(Some(80.0));
        let pill = with.connection.expect("cabe");
        assert!(pill.x > with.address.x && pill.right() < with.star.x);
        assert!(with.address_text_x() > pill.right());
        assert_eq!(
            with.hit_test(pill.x + 2.0, pill.y + 2.0),
            Target::Connection
        );
        assert_eq!(with.rect_of(Target::Connection), Some(pill));
        assert_eq!(base.clone().with_connection(None), base);
        let narrow = compute(MIN_WIDTH, 3, 0, Some(1), 0.0, None);
        let short = narrow.with_connection(Some(140.0));
        let pill = short.connection.expect("la señal nunca falta");
        assert_eq!(pill.width, CONNECTION_HEIGHT);
        assert!(short.address_text_x() < short.star.x);
    }

    #[test]
    fn el_boton_de_descargas_cabe_al_ancho_minimo() {
        let with = compute(MIN_WIDTH, 4, 0, Some(0), 0.0, None).with_downloads(true);
        let button = with.downloads.expect("el botón existe");
        assert!(with.address.right() <= button.x);
        assert!(with.address.width >= 0.0);
        assert!(with.theme.right() <= MIN_WIDTH);
    }

    #[test]
    fn nothing_scrolls_when_tabs_fit() {
        assert_eq!(max_scroll(1280.0, 4, 0), 0.0);
        let layout = compute(1280.0, 4, 0, Some(0), 500.0, None);
        assert_eq!(layout.scroll, 0.0);
        assert_eq!(layout.tabs[0].rect.x, TABS_LEFT);
        assert!(!layout.hidden_left() && !layout.hidden_right());
        assert_eq!(layout.tabs_clip_left, 0.0);
    }

    #[test]
    fn max_scroll_leaves_the_last_tab_against_the_plus_button() {
        let max = max_scroll(480.0, 30, 0);
        assert!(max > 0.0);
        let layout = compute(480.0, 30, 0, Some(0), max, None);
        let last = layout.tabs.last().map(|t| t.rect.right()).unwrap_or(0.0);
        assert!((last - layout.tabs_clip_right).abs() < 0.001);
        // Más allá del máximo se acota: no queda hueco a la derecha.
        let beyond = compute(480.0, 30, 0, Some(0), max + 1000.0, None);
        assert_eq!(beyond.scroll, max);
        assert!(beyond.hidden_left() && !beyond.hidden_right());
        // Al ensanchar la ventana el máximo baja.
        assert!(max_scroll(1000.0, 30, 0) < max);
    }

    #[test]
    fn scrolled_tabs_shift_left_and_flag_hidden_sides() {
        let start = compute(480.0, 30, 0, Some(0), 0.0, None);
        assert!(!start.hidden_left() && start.hidden_right());
        let shifted = compute(480.0, 30, 0, Some(0), 100.0, None);
        assert!((start.tabs[3].rect.x - shifted.tabs[3].rect.x - 100.0).abs() < 0.001);
        assert!(shifted.hidden_left() && shifted.hidden_right());
        // El botón + no se mueve.
        assert_eq!(start.new_tab, shifted.new_tab);
        assert_eq!(shifted.tabs_clip_left, TABS_LEFT);
    }

    #[test]
    fn hit_test_respects_scroll() {
        let layout = compute(480.0, 30, 0, Some(0), 0.0, None);
        let far = layout.tabs[20].rect;
        assert_eq!(layout.hit_test(far.x + 5.0, far.y + 10.0), Target::None);
        // Desplazada hasta esa pestaña, sí recibe el clic.
        let scroll = reveal_scroll(480.0, 30, 0, 0.0, 20);
        let layout = compute(480.0, 30, 0, Some(0), scroll, None);
        let seen = layout.tabs[20].rect;
        assert_eq!(
            layout.hit_test(seen.x + 5.0, seen.y + 10.0),
            Target::Tab(20)
        );
        // La primera quedó fuera de la vista.
        let first = layout.tabs[0].rect;
        assert_eq!(layout.hit_test(first.x + 5.0, first.y + 10.0), Target::None);
        // Lo que asoma bajo el margen izquierdo del área tampoco responde.
        assert_eq!(layout.hit_test(TABS_LEFT - 1.0, 10.0), Target::None);
    }

    #[test]
    fn reveal_brings_the_active_tab_fully_into_view() {
        let (width, count) = (480.0, 30);
        for index in 0..count {
            for from in [0.0, 150.0, 10_000.0] {
                let scroll = reveal_scroll(width, count, 0, from, index);
                let layout = compute(width, count, 0, Some(index), scroll, None);
                let r = layout.tabs[index].rect;
                assert!(
                    r.x >= layout.tabs_clip_left - 0.01,
                    "tab {index} desde {from}"
                );
                assert!(r.right() <= layout.tabs_clip_right + 0.01, "tab {index}");
            }
        }
        // Si ya se ve, no se mueve.
        let s = reveal_scroll(width, count, 0, 0.0, 2);
        assert_eq!(s, 0.0);
        let s = reveal_scroll(width, count, 0, 40.0, 2);
        assert_eq!(s, 40.0);
        // Sin desbordamiento no hay desplazamiento.
        assert_eq!(reveal_scroll(1280.0, 4, 0, 0.0, 3), 0.0);
        // Índice fuera de rango: solo se acota.
        assert_eq!(reveal_scroll(width, count, 0, 5.0, 99), 5.0);
    }

    #[test]
    fn wheel_step_is_one_tab() {
        assert!((scroll_step(480.0, 30, 0) - (TAB_MIN_WIDTH + TAB_GAP)).abs() < 0.001);
        assert!((scroll_step(1280.0, 1, 0) - (TAB_MAX_WIDTH + TAB_GAP)).abs() < 0.001);
    }

    #[test]
    fn spinner_area_covers_both_spinner_places_and_stays_in_the_tab() {
        let l = compute(1280.0, 3, 0, Some(0), 0.0, None);
        for geo in &l.tabs {
            let area = spinner_area(geo);
            let cy = geo.rect.y + geo.rect.height / 2.0;
            // Sobre el ícono.
            assert!(area.x < geo.icon.x && area.right() > geo.icon.right());
            assert!(area.y < geo.icon.y && area.bottom() > geo.icon.bottom());
            // Al inicio del título, sin ícono.
            assert!(area.x < geo.title.x && area.right() > geo.title.x + SPINNER_EXTENT);
            assert!(
                area.y < cy - SPINNER_EXTENT / 2.0 && area.bottom() > cy + SPINNER_EXTENT / 2.0
            );
            // Mucho más chica que la pestaña: es lo único que se repinta mientras carga.
            assert!(area.x >= geo.rect.x && area.right() <= geo.rect.right());
            assert!(area.width < geo.rect.width / 3.0);
        }
    }

    #[test]
    fn intersects_needs_a_shared_interior_point() {
        let a = RectF::new(0.0, 0.0, 10.0, 10.0);
        assert!(a.intersects(RectF::new(9.0, 9.0, 5.0, 5.0)));
        assert!(!a.intersects(RectF::new(10.0, 0.0, 5.0, 5.0)));
        assert!(!a.intersects(RectF::new(0.0, 12.0, 5.0, 5.0)));
        assert!(a.inflate(1.0).intersects(RectF::new(10.5, 0.0, 5.0, 5.0)));
    }

    #[test]
    fn leading_slot_depends_on_icon_and_spinner() {
        assert_eq!(leading_slot(false, false), 0.0);
        assert_eq!(leading_slot(false, true), SPINNER_SLOT);
        // Con ícono, cargando o no, el título queda en el mismo sitio.
        assert_eq!(leading_slot(true, false), 24.0);
        assert_eq!(leading_slot(true, true), 24.0);
    }

    #[test]
    fn icon_slot_is_16_square_and_centered() {
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, None);
        let t = &layout.tabs[0];
        assert_eq!((t.icon.width, t.icon.height), (16.0, 16.0));
        assert_eq!(t.icon.x, t.rect.x + TAB_PADDING);
        assert_eq!(t.icon.y + 8.0, t.rect.y + t.rect.height / 2.0);
    }

    #[test]
    fn caption_buttons_are_46_by_44_flush_to_the_right_edge() {
        let layout = compute(1280.0, 3, 0, Some(0), 0.0, None);
        let buttons = [layout.minimize, layout.maximize, layout.close_window];
        for b in buttons {
            assert_eq!((b.width, b.height), (46.0, 44.0));
            assert_eq!(b.y, 0.0);
        }
        assert_eq!(layout.minimize.right(), layout.maximize.x);
        assert_eq!(layout.maximize.right(), layout.close_window.x);
        assert_eq!(layout.close_window.right(), 1280.0);
    }

    #[test]
    fn symbol_is_20_wide_14_from_the_edge_and_centered() {
        let layout = compute(1280.0, 1, 0, Some(0), 0.0, None);
        let s = layout.symbol;
        assert_eq!((s.x, s.width), (14.0, 20.0));
        assert!((s.y + s.height / 2.0 - TAB_BAR_HEIGHT / 2.0).abs() < 0.001);
        // Las pestañas empiezan después del símbolo.
        assert!(s.right() < TABS_LEFT);
        assert_eq!(TABS_LEFT, 46.0);
    }

    #[test]
    fn drag_gap_before_window_buttons_is_never_below_48() {
        for (width, count) in [
            (480.0, 1),
            (480.0, 40),
            (800.0, 6),
            (1280.0, 14),
            (1280.0, 0),
        ] {
            let layout = compute(width, count, 0, Some(0), 0.0, None);
            let gap = layout.minimize.x - layout.new_tab.right();
            assert!(
                gap >= DRAG_GAP_MIN - 0.001,
                "{width} x {count}: hueco {gap}"
            );
            if let Some(last) = layout.tabs.last() {
                assert!(last.rect.right() <= layout.new_tab.x + 0.001 || layout.max_scroll > 0.0);
            }
        }
    }

    #[test]
    fn caption_buttons_never_overlap_tabs_or_plus() {
        let layout = compute(MIN_WIDTH, 30, 0, Some(0), 0.0, None);
        assert!(layout.tabs_clip_right < layout.minimize.x);
        assert!(layout.new_tab.right() < layout.minimize.x);
    }

    #[test]
    fn hit_test_finds_caption_buttons() {
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, None);
        let c = |r: RectF| (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let (x, y) = c(layout.minimize);
        assert_eq!(layout.hit_test(x, y), Target::Minimize);
        let (x, y) = c(layout.maximize);
        assert_eq!(layout.hit_test(x, y), Target::Maximize);
        let (x, y) = c(layout.close_window);
        assert_eq!(layout.hit_test(x, y), Target::CloseWindow);
    }

    #[test]
    fn nc_hit_splits_the_title_bar_into_zones() {
        let layout = compute(1280.0, 3, 0, Some(1), 0.0, None);
        let c = |r: RectF| (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let (x, y) = c(layout.minimize);
        assert_eq!(layout.nc_hit(x, y, false), NcZone::Minimize);
        let (x, y) = c(layout.maximize);
        assert_eq!(layout.nc_hit(x, y, false), NcZone::Maximize);
        let (x, y) = c(layout.close_window);
        assert_eq!(layout.nc_hit(x, y, false), NcZone::Close);
        // Pestañas, X de cierre y botón +: cliente.
        let (x, y) = c(layout.tabs[0].rect);
        assert_eq!(layout.nc_hit(x, y, false), NcZone::Client);
        let (x, y) = c(layout.tabs[1].close);
        assert_eq!(layout.nc_hit(x, y, false), NcZone::Client);
        let (x, y) = c(layout.new_tab);
        assert_eq!(layout.nc_hit(x, y, false), NcZone::Client);
        // El símbolo, el margen y el hueco arrastrable son título.
        let (x, y) = c(layout.symbol);
        assert_eq!(layout.nc_hit(x, y, false), NcZone::Caption);
        assert_eq!(layout.nc_hit(3.0, 20.0, false), NcZone::Caption);
        assert_eq!(
            layout.nc_hit(layout.new_tab.right() + 10.0, 20.0, false),
            NcZone::Caption
        );
        let last = layout.tabs.last().map(|t| t.rect.right()).unwrap_or(0.0);
        assert_eq!(layout.nc_hit(last + 1.0, 20.0, false), NcZone::Caption);
        // Debajo de la barra de pestañas todo es cliente.
        assert_eq!(layout.nc_hit(600.0, 60.0, false), NcZone::Client);
        assert_eq!(layout.nc_hit(600.0, TAB_BAR_HEIGHT, false), NcZone::Client);
    }

    #[test]
    fn nc_hit_top_edge_resizes_only_when_not_maximized() {
        let layout = compute(1280.0, 3, 0, Some(1), 0.0, None);
        // Sobre una pestaña, el borde superior redimensiona; 6 DIP abajo ya es pestaña.
        let tab_x = layout.tabs[0].rect.x + 20.0;
        assert_eq!(layout.nc_hit(tab_x, 1.0, false), NcZone::ResizeTop);
        assert_eq!(layout.nc_hit(tab_x, 5.9, false), NcZone::ResizeTop);
        assert_eq!(layout.nc_hit(tab_x, 6.0, false), NcZone::Client);
        assert_eq!(layout.nc_hit(100.0, 1.0, false), NcZone::ResizeTop);
        // Esquinas.
        assert_eq!(layout.nc_hit(2.0, 2.0, false), NcZone::ResizeTopLeft);
        assert_eq!(layout.nc_hit(1000.0, 2.0, false), NcZone::ResizeTop);
        assert_eq!(layout.nc_hit(1278.0, 2.0, false), NcZone::Close);
        // Maximizada no hay borde: el borde es tab o título.
        assert_eq!(layout.nc_hit(tab_x, 3.0, true), NcZone::Client);
        assert_eq!(layout.nc_hit(tab_x, 1.0, true), NcZone::Caption);
        assert_eq!(layout.nc_hit(100.0, 1.0, true), NcZone::Caption);
        assert_eq!(layout.nc_hit(2.0, 2.0, true), NcZone::Caption);
    }

    #[test]
    fn caption_buttons_win_over_the_resize_edge() {
        let layout = compute(1280.0, 1, 0, Some(0), 0.0, None);
        assert_eq!(layout.nc_hit(1278.0, 0.5, false), NcZone::Close);
        assert_eq!(layout.nc_hit(1160.0, 0.5, false), NcZone::Minimize);
    }

    #[test]
    fn no_tabs_still_has_new_tab_button() {
        let layout = compute(800.0, 0, 0, None, 0.0, None);
        assert!(layout.tabs.is_empty());
        assert_eq!(layout.new_tab.x, TABS_LEFT);
    }

    fn link(width: f32) -> BookmarkMetric {
        BookmarkMetric {
            label_width: width,
            has_icon: false,
        }
    }

    #[test]
    fn without_a_bar_the_content_starts_right_below_the_chrome() {
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, None);
        assert!(layout.bookmarks_bar.is_none());
        assert_eq!(layout.content_top(), CHROME_HEIGHT);
        assert!(layout.hit_test(100.0, CHROME_HEIGHT + 5.0) == Target::None);
    }

    #[test]
    fn a_visible_bar_pushes_the_content_down_and_lays_out_items() {
        let items = [link(60.0), link(80.0)];
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, Some(&items));
        let bar = layout.bookmarks_bar.expect("barra visible");
        assert_eq!(bar.y, CHROME_HEIGHT);
        assert_eq!(bar.height, BOOKMARKS_BAR_HEIGHT);
        assert_eq!(layout.content_top(), CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT);
        assert_eq!(layout.bookmarks.len(), 2);
        assert!(layout.bookmarks_overflow.is_none());
        // Primer marcador a la izquierda; el segundo, a su derecha con su separación.
        assert_eq!(layout.bookmarks[0].rect.x, BOOKMARK_BAR_LEFT);
        assert!(layout.bookmarks[1].rect.x > layout.bookmarks[0].rect.right());
    }

    #[test]
    fn the_star_sits_inside_the_address_field_on_the_right() {
        let layout = compute(1280.0, 1, 0, Some(0), 0.0, None);
        let (a, st) = (layout.address, layout.star);
        assert!(st.x > a.x && st.right() <= a.right());
        assert_eq!(a.right() - st.right(), STAR_INSET);
        assert_eq!(
            layout.hit_test(st.x + st.width / 2.0, st.y + st.height / 2.0),
            Target::Star
        );
    }

    #[test]
    fn the_key_sits_left_of_the_star_inside_the_field() {
        let layout = compute(1280.0, 1, 0, Some(0), 0.0, None);
        let (a, k, st) = (layout.address, layout.key, layout.star);
        assert!(k.x > a.x && k.right() <= st.x);
        assert_eq!(k.y, st.y);
        assert_eq!(
            layout.hit_test(k.x + k.width / 2.0, k.y + k.height / 2.0),
            Target::Key
        );
    }

    #[test]
    fn drop_slots_follow_the_item_halves_and_folder_edges() {
        let items = [link(60.0), link(80.0), link(70.0)];
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, Some(&items));
        let folder = |i: usize| i == 1;
        let y = layout.bookmarks[0].rect.y + 5.0;
        let a = layout.bookmarks[0].rect;
        let f = layout.bookmarks[1].rect;
        assert_eq!(
            layout.drop_slot(a.x + 2.0, y, &folder),
            Some(DropSlot::Before(0))
        );
        assert_eq!(
            layout.drop_slot(a.right() - 2.0, y, &folder),
            Some(DropSlot::Before(1))
        );
        assert_eq!(
            layout.drop_slot(f.x + 2.0, y, &folder),
            Some(DropSlot::Before(1))
        );
        assert_eq!(
            layout.drop_slot(f.x + f.width / 2.0, y, &folder),
            Some(DropSlot::Into(1))
        );
        assert_eq!(
            layout.drop_slot(f.right() - 2.0, y, &folder),
            Some(DropSlot::Before(2))
        );
        // Pasado el último: al final. Lejos de la barra: nada.
        assert_eq!(
            layout.drop_slot(1200.0, y, &folder),
            Some(DropSlot::Before(3))
        );
        assert_eq!(layout.drop_slot(a.x, y + 200.0, &folder), None);
    }

    #[test]
    fn a_click_on_a_bar_item_is_reported() {
        let items = [link(60.0), link(80.0)];
        let layout = compute(1280.0, 2, 0, Some(0), 0.0, Some(&items));
        let first = layout.bookmarks[0].rect;
        assert_eq!(
            layout.hit_test(first.x + 5.0, first.y + 5.0),
            Target::Bookmark(0)
        );
        // Dentro de la barra pero no sobre un marcador: nada.
        assert_eq!(layout.hit_test(1270.0, first.y + 5.0), Target::None);
    }

    #[test]
    fn items_that_do_not_fit_go_to_the_overflow_button() {
        // Muchos marcadores anchos en una ventana estrecha.
        let items: Vec<BookmarkMetric> = (0..20).map(|_| link(BOOKMARK_MAX_LABEL)).collect();
        let layout = compute(640.0, 1, 0, Some(0), 0.0, Some(&items));
        assert!(layout.bookmarks.len() < items.len());
        let overflow = layout.bookmarks_overflow.expect("botón de desborde");
        // El último marcador mostrado no se mete bajo el botón de desborde.
        if let Some(last) = layout.bookmarks.last() {
            assert!(last.rect.right() <= overflow.x + 0.01);
        }
        assert_eq!(
            layout.hit_test(overflow.x + 2.0, overflow.y + 2.0),
            Target::BookmarkOverflow
        );
    }

    #[test]
    fn a_folder_item_reserves_room_for_its_icon() {
        let items = [BookmarkMetric {
            label_width: 50.0,
            has_icon: true,
        }];
        let layout = compute(1280.0, 1, 0, Some(0), 0.0, Some(&items));
        let g = layout.bookmarks[0];
        assert!(g.has_icon);
        assert_eq!(g.icon.width, BOOKMARK_ICON_SIZE);
        assert!(g.label.x >= g.icon.right() + BOOKMARK_ICON_GAP - 0.01);
    }

    #[test]
    fn pinned_tabs_are_narrow_icon_only_and_first() {
        let layout = compute(1280.0, 5, 2, Some(3), 0.0, None);
        for geo in &layout.tabs[..2] {
            assert_eq!(geo.rect.width, PINNED_TAB_WIDTH);
            assert!(!geo.close_enabled);
            assert_eq!(geo.title.width, 0.0);
            // El ícono queda centrado en la pestaña.
            let center = geo.rect.x + geo.rect.width / 2.0;
            assert!((geo.icon.x + geo.icon.width / 2.0 - center).abs() < 0.001);
            assert!(geo.icon.x >= geo.rect.x && geo.icon.right() <= geo.rect.right());
        }
        assert_eq!(layout.tabs[0].rect.x, TABS_LEFT);
        for pair in layout.tabs.windows(2) {
            assert!((pair[1].rect.x - pair[0].rect.right() - TAB_GAP).abs() < 0.001);
        }
        let loose = layout.tabs[2].rect.width;
        assert!(loose > PINNED_TAB_WIDTH);
        assert!(layout.tabs[2..].iter().all(|t| t.rect.width == loose));
        let last = layout.tabs.last().map(|t| t.rect.right()).unwrap_or(0.0);
        assert!((layout.new_tab.x - last - NEW_TAB_GAP).abs() < 0.001);
        assert!(layout.new_tab.right() <= 1280.0 - TABS_RIGHT_RESERVED + 0.001);
    }

    #[test]
    fn pinned_tabs_give_the_rest_a_narrower_width_that_still_fills_the_strip() {
        // Sin sobrar ni faltar: con pocas pestañas sueltas el reparto ocupa lo mismo que
        // sin fijadas más el ancho que cada fijada ahorra.
        let plain = tab_width(800.0, 6, 0);
        let with_pins = tab_width(800.0, 6, 2);
        assert!(with_pins > plain);
        let layout = compute(800.0, 6, 2, Some(0), 0.0, None);
        let last = layout.tabs.last().map(|t| t.rect.right()).unwrap_or(0.0);
        assert!((layout.new_tab.x - last - NEW_TAB_GAP).abs() < 0.001);
        assert_eq!(layout.max_scroll, 0.0);
    }

    #[test]
    fn only_pinned_tabs_keep_the_new_tab_button_after_them() {
        let layout = compute(1280.0, 3, 3, Some(0), 0.0, None);
        assert!(layout.tabs.iter().all(|t| t.rect.width == PINNED_TAB_WIDTH));
        let expected = TABS_LEFT + 3.0 * PINNED_TAB_WIDTH + 2.0 * TAB_GAP + NEW_TAB_GAP;
        assert!((layout.new_tab.x - expected).abs() < 0.001);
        assert_eq!(tab_width(1280.0, 3, 3), TAB_MAX_WIDTH);
        assert!((scroll_step(1280.0, 3, 3) - (PINNED_TAB_WIDTH + TAB_GAP)).abs() < 0.001);
        // Un pinned mayor que la cuenta se acota.
        let clamped = compute(1280.0, 3, 9, Some(0), 0.0, None);
        assert_eq!(clamped.tabs, layout.tabs);
    }

    #[test]
    fn pinned_tab_hits_the_tab_and_never_the_close_button() {
        let layout = compute(1280.0, 3, 1, Some(0), 0.0, None);
        let geo = layout.tabs[0];
        let (x, y) = (geo.rect.right() - 2.0, geo.rect.y + geo.rect.height / 2.0);
        assert_eq!(layout.hit_test(x, y), Target::Tab(0));
        assert_eq!(
            layout.hit_test(geo.icon.x + 1.0, geo.icon.y + 1.0),
            Target::Tab(0)
        );
        let next = layout.tabs[1];
        assert_eq!(
            layout.hit_test(next.rect.x + 2.0, next.rect.y + 2.0),
            Target::Tab(1)
        );
    }

    #[test]
    fn overflow_with_pinned_scrolls_to_reveal_each_tab() {
        let (width, count, pinned) = (480.0, 30, 3);
        let max = max_scroll(width, count, pinned);
        assert!(max > 0.0);
        let at_end = compute(width, count, pinned, Some(29), max, None);
        assert!((at_end.tabs[29].rect.right() - at_end.tabs_clip_right).abs() < 0.01);
        for index in [0, 2, 3, 10, 29] {
            for from in [0.0, max / 2.0, max] {
                let scroll = reveal_scroll(width, count, pinned, from, index);
                let layout = compute(width, count, pinned, Some(index), scroll, None);
                let rect = layout.tabs[index].rect;
                assert!(rect.x >= layout.tabs_clip_left - 0.01, "{index} {from}");
                assert!(
                    rect.right() <= layout.tabs_clip_right + 0.01,
                    "{index} {from}"
                );
            }
        }
    }

    // ---- Grupos de pestañas ----------------------------------------------------------------

    fn span(id: u64, start: usize, end: usize, collapsed: bool, label_w: f32) -> GroupSpan {
        GroupSpan {
            id,
            start,
            end,
            collapsed,
            label_w,
        }
    }

    /// 6 pestañas, la primera fijada y un grupo con las pestañas 2 y 3.
    fn grouped(collapsed: bool, label_w: f32) -> Plan {
        Plan::new(6, 1, vec![span(7, 2, 4, collapsed, label_w)])
    }

    #[test]
    fn a_plan_without_groups_is_the_classic_layout() {
        for (count, pinned) in [(0, 0), (1, 0), (5, 2), (40, 3)] {
            let classic = compute(900.0, count, pinned, Some(0), 0.0, None);
            let planned = compute_plan(900.0, &Plan::plain(count, pinned), Some(0), 0.0, None);
            assert_eq!(classic, planned);
            assert!(planned.labels.is_empty());
        }
    }

    #[test]
    fn invalid_spans_are_dropped() {
        let spans = vec![
            span(1, 0, 2, false, 22.0), // sobre una fijada
            span(2, 3, 3, false, 22.0), // vacío
            span(3, 4, 9, false, 22.0), // fuera de rango
            span(4, 2, 4, false, 22.0), // válido
            span(5, 3, 5, false, 22.0), // solapado con el anterior
        ];
        let plan = Plan::new(6, 1, spans);
        assert_eq!(plan.spans().len(), 1);
        assert_eq!(plan.spans()[0].id, 4);
        assert!(!plan.is_plain());
    }

    #[test]
    fn spans_come_from_the_group_of_each_tab() {
        let per_tab = [None, None, Some(7), Some(7), Some(9), None, Some(9)];
        let info = |id: u64| (id != 99).then_some((id == 9, 30.0));
        let spans = spans_from_groups(&per_tab, 1, &info);
        // Dos grupos seguidos son dos tramos; el que reaparece no abre otro.
        assert_eq!(spans.len(), 2);
        assert_eq!((spans[0].id, spans[0].start, spans[0].end), (7, 2, 4));
        assert_eq!((spans[1].id, spans[1].start, spans[1].end), (9, 4, 5));
        assert!(!spans[0].collapsed && spans[1].collapsed);
        // Una fijada nunca forma tramo y un grupo desconocido se ignora.
        let spans = spans_from_groups(&[Some(7), Some(99), Some(7), Some(7)], 1, &info);
        assert_eq!((spans.len(), spans[0].start, spans[0].end), (1, 2, 4));
        assert!(spans_from_groups(&[Some(7), Some(7)], 2, &info).is_empty());
    }

    #[test]
    fn labels_sit_before_the_first_tab_of_their_group() {
        let plan = grouped(false, 60.0);
        let l = compute_plan(1280.0, &plan, Some(0), 0.0, None);
        assert_eq!(l.labels.len(), 1);
        let label = l.labels[0];
        assert_eq!((label.id, label.start, label.end), (7, 2, 4));
        // Fijada, tab 1, etiqueta, tab 2, tab 3, tab 4: todo con la separación de siempre.
        assert!((label.rect.x - (l.tabs[1].rect.right() + TAB_GAP)).abs() < 0.01);
        assert!((l.tabs[2].rect.x - (label.rect.right() + TAB_GAP)).abs() < 0.01);
        assert!((l.tabs[4].rect.x - (l.tabs[3].rect.right() + TAB_GAP)).abs() < 0.01);
        assert_eq!(label.rect.width, 60.0);
        assert_eq!(label.rect.height, GROUP_LABEL_HEIGHT);
        // La etiqueta queda centrada en vertical con las pestañas.
        let center = label.rect.y + label.rect.height / 2.0;
        assert!((center - (TAB_TOP + TAB_HEIGHT / 2.0)).abs() < 0.01);
        // La línea va bajo las pestañas, de la etiqueta al final de la última del grupo.
        let line = label.line.expect("grupo desplegado");
        assert!((line.x - label.rect.x).abs() < 0.01);
        assert!((line.right() - l.tabs[3].rect.right()).abs() < 0.01);
        assert!(line.y >= TAB_TOP + TAB_HEIGHT);
        assert!(line.bottom() <= TAB_BAR_HEIGHT);
    }

    #[test]
    fn labels_make_the_tabs_narrower_and_the_strip_still_fills() {
        let with = tab_width_plan(1000.0, &grouped(false, 60.0));
        let without = tab_width(1000.0, 6, 1);
        assert!(with < without);
        // Sin hueco libre: ancho justo a la derecha, el botón + pegado a la última pestaña.
        let l = compute_plan(1000.0, &grouped(false, 60.0), Some(0), 0.0, None);
        assert!((l.new_tab.x - (l.tabs[5].rect.right() + NEW_TAB_GAP)).abs() < 0.5);
        // Una etiqueta más ancha deja menos a las pestañas.
        assert!(tab_width_plan(1000.0, &grouped(false, 120.0)) < with);
        // Un número ocupa menos que un nombre, y un nombre largo se recorta.
        assert!(group_label_width(7.0) < group_label_width(40.0));
        assert_eq!(
            group_label_width(500.0),
            group_label_width(GROUP_LABEL_MAX_TEXT)
        );
    }

    #[test]
    fn a_collapsed_group_keeps_only_its_label() {
        let open = compute_plan(1000.0, &grouped(false, 60.0), Some(0), 0.0, None);
        let shut = compute_plan(1000.0, &grouped(true, 60.0), Some(0), 0.0, None);
        // Sus pestañas no ocupan lugar ni se pulsan.
        for i in [2, 3] {
            assert_eq!(shut.tabs[i].rect.width, 0.0);
            assert!(!shut.tabs[i].close_enabled);
            let (x, y) = (shut.tabs[i].rect.x, TAB_TOP + 5.0);
            assert!(!matches!(shut.hit_test(x, y), Target::Tab(n) if n == i));
        }
        assert!(shut.labels[0].line.is_none());
        // La siguiente pestaña sigue a la etiqueta y las demás ganan ancho.
        assert!((shut.tabs[4].rect.x - (shut.labels[0].rect.right() + TAB_GAP)).abs() < 0.01);
        assert!(shut.tabs[4].rect.width >= open.tabs[4].rect.width);
        // El hueco que dejan se aprovecha: el botón + queda más a la izquierda o igual.
        assert!(shut.new_tab.x <= open.new_tab.x + 0.01);
    }

    #[test]
    fn a_collapsed_group_at_the_end_or_alone_is_laid_out() {
        let plan = Plan::new(3, 0, vec![span(1, 0, 3, true, 22.0)]);
        let l = compute_plan(800.0, &plan, None, 0.0, None);
        assert_eq!(l.labels.len(), 1);
        assert!(l.tabs.iter().all(|t| t.rect.width == 0.0));
        assert!((l.new_tab.x - (l.labels[0].rect.right() + NEW_TAB_GAP)).abs() < 0.01);
        assert_eq!(tab_width_plan(800.0, &plan), TAB_MAX_WIDTH);
    }

    #[test]
    fn pinned_tabs_stay_before_the_groups() {
        let l = compute_plan(1280.0, &grouped(false, 22.0), Some(0), 0.0, None);
        assert_eq!(l.tabs[0].rect.width, PINNED_TAB_WIDTH);
        assert!(l.tabs[0].rect.right() < l.labels[0].rect.x);
    }

    #[test]
    fn clicking_a_label_hits_it() {
        let l = compute_plan(1280.0, &grouped(false, 60.0), Some(0), 0.0, None);
        let r = l.labels[0].rect;
        assert_eq!(
            l.hit_test(r.x + r.width / 2.0, r.y + r.height / 2.0),
            Target::GroupLabel(0)
        );
        // Una etiqueta es interactiva: no arrastra la ventana.
        assert_eq!(
            l.nc_hit(r.x + r.width / 2.0, r.y + r.height / 2.0, false),
            NcZone::Client
        );
    }

    #[test]
    fn scrolling_reveals_a_tab_inside_a_group() {
        let plan = Plan::new(30, 0, vec![span(1, 10, 20, false, 60.0)]);
        let max = max_scroll_plan(480.0, &plan);
        assert!(max > 0.0);
        for index in [0, 10, 15, 19, 29] {
            let scroll = reveal_scroll_plan(480.0, &plan, 0.0, index);
            let l = compute_plan(480.0, &plan, Some(index), scroll, None);
            let rect = l.tabs[index].rect;
            assert!(rect.x >= l.tabs_clip_left - 0.01, "{index}");
            assert!(rect.right() <= l.tabs_clip_right + 0.01, "{index}");
        }
        assert!(scroll_step_plan(480.0, &plan) > TAB_GAP);
    }

    #[test]
    fn text_ink_follows_the_color() {
        assert!(!prefers_dark_text(0x16365F));
        assert!(prefers_dark_text(0x59C7CF));
        assert!(!prefers_dark_text(0x5B86BF));
    }

    /// Plan para arrastrar: 6 pestañas sin fijar, grupo en la 2 y la 3, ancho que cabe.
    fn drag_plan() -> Plan {
        Plan::new(6, 0, vec![span(7, 2, 4, false, 60.0)])
    }

    #[test]
    fn dragging_a_tab_picks_the_slot_by_its_center() {
        let plan = drag_plan();
        let l = compute_plan(1280.0, &plan, Some(0), 0.0, None);
        let item = DragItem::Tab(0);
        // En su sitio: se queda en el índice 0.
        let left = l.tabs[0].rect.x;
        assert_eq!(
            drag_drop_plan(1280.0, &plan, item, 0.0, left).unwrap().slot,
            0
        );
        // Con el centro sobre la pestaña 1 pasa a ocupar el índice 1.
        let left = l.tabs[1].rect.x + 20.0;
        let drop = drag_drop_plan(1280.0, &plan, item, 0.0, left).unwrap();
        assert_eq!(drop.slot, 1);
        // La marca cae en el hueco después de la pestaña 1, antes de la etiqueta del grupo.
        assert!(drop.indicator_x > l.tabs[1].rect.right());
        assert!(drop.indicator_x <= l.labels[0].rect.x);
        // Hasta el final: queda en el último índice, con la marca a la derecha de la última.
        let left = l.tabs[5].rect.x;
        let drop = drag_drop_plan(1280.0, &plan, item, 0.0, left).unwrap();
        assert_eq!(drop.slot, 5);
        let drop = drag_drop_plan(1280.0, &plan, item, 0.0, 1270.0).unwrap();
        assert_eq!(drop.slot, 5);
        assert!(drop.indicator_x >= l.tabs[5].rect.right());
    }

    #[test]
    fn dragging_never_lands_inside_a_collapsed_group() {
        let plan = Plan::new(6, 0, vec![span(7, 2, 4, true, 60.0)]);
        let l = compute_plan(1280.0, &plan, Some(0), 0.0, None);
        let item = DragItem::Tab(0);
        for step in 0..=60 {
            let left = l.tabs[0].rect.x + step as f32 * 15.0;
            let slot = drag_drop_plan(1280.0, &plan, item, 0.0, left).unwrap().slot;
            // Los índices 2 y 3 (el interior del grupo) no son destinos: o antes de ambas
            // pestañas (1) o después (3 contando la arrastrada, que sale de delante).
            assert!(slot == 0 || slot == 1 || slot >= 3, "slot {slot}");
        }
    }

    #[test]
    fn dragging_a_group_moves_it_as_a_block() {
        let plan = drag_plan();
        let l = compute_plan(1280.0, &plan, Some(0), 0.0, None);
        let item = DragItem::Group(0);
        let label = l.labels[0].rect;
        // En su sitio no se mueve: el hueco es el de las pestañas que ya tiene delante.
        let drop = drag_drop_plan(1280.0, &plan, item, 0.0, label.x).unwrap();
        assert_eq!(drop.slot, 2);
        // Llevado al principio, va delante de todo.
        let drop = drag_drop_plan(1280.0, &plan, item, 0.0, 0.0).unwrap();
        assert_eq!(drop.slot, 0);
        // Llevado al final, tras las otras 4 pestañas.
        let drop = drag_drop_plan(1280.0, &plan, item, 0.0, 1270.0).unwrap();
        assert_eq!(drop.slot, 4);
        // Lo arrastrado se acota a la franja.
        let left = drag_left_plan(1280.0, &plan, item, 0.0, 5000.0, 10.0);
        let (_, end) = (label.x, l.tabs[5].rect.right());
        assert!(left + (l.tabs[3].rect.right() - label.x) <= end + 0.01);
        let left = drag_left_plan(1280.0, &plan, item, 0.0, -100.0, 10.0);
        assert!(left >= TABS_LEFT);
    }

    #[test]
    fn dragging_a_pinned_tab_stays_among_the_pinned() {
        let plan = Plan::new(6, 2, vec![span(7, 3, 5, false, 60.0)]);
        let l = compute_plan(1280.0, &plan, Some(0), 0.0, None);
        let item = DragItem::Tab(0);
        let far = drag_left_plan(1280.0, &plan, item, 0.0, 900.0, 5.0);
        assert!(far <= l.tabs[1].rect.x + 0.01);
        let drop = drag_drop_plan(1280.0, &plan, item, 0.0, far).unwrap();
        assert_eq!(drop.slot, 1);
        // Un grupo no cae entre las fijadas: acotado a la izquierda, queda tras ellas.
        let left = drag_left_plan(1280.0, &plan, DragItem::Group(0), 0.0, 0.0, 0.0);
        assert!(left >= l.tabs[1].rect.right());
        let drop = drag_drop_plan(1280.0, &plan, DragItem::Group(0), 0.0, left).unwrap();
        assert_eq!(drop.slot, 2);
    }

    #[test]
    fn a_tab_dropped_far_from_the_bar_detaches() {
        // Dentro de la barra y hasta 40 DIP de margen: se queda.
        assert!(!tab_drag_detaches(0.0));
        assert!(!tab_drag_detaches(TAB_BAR_HEIGHT));
        assert!(!tab_drag_detaches(-TAB_DETACH_DISTANCE));
        assert!(!tab_drag_detaches(TAB_BAR_HEIGHT + TAB_DETACH_DISTANCE));
        // Más allá: se saca, hacia arriba o hacia abajo.
        assert!(tab_drag_detaches(-TAB_DETACH_DISTANCE - 0.5));
        assert!(tab_drag_detaches(
            TAB_BAR_HEIGHT + TAB_DETACH_DISTANCE + 0.5
        ));
        assert!(tab_drag_detaches(600.0));
    }
}
