//! Sesión: foto de las pestañas y su formato de texto (versión 4, con una sección por ventana;
//! se leen también la 3, la 2 y la 1, que son de una sola ventana).
//!
//! ```text
//! tecnonav-sesion 4
//! ventana
//! activa 0
//! https://ejemplo.com/a<TAB>Título
//! ventana
//! activa -
//! grupo<TAB>7<TAB>turquesa<TAB>0<TAB>Trabajo
//! https://ejemplo.com/b<TAB>Otra<TAB>1<TAB>g7
//! ```
//!
//! Cada sección `ventana` lleva lo mismo que una sesión de la versión 3 (línea `activa`, grupos
//! y pestañas), sin cabecera. Los grupos y los números de pestaña son de cada ventana. Una
//! ventana sin pestañas guardadas (solo "nueva pestaña") es una sección con `activa -`.
//!
//! Formato de una ventana (versión 3, que es también lo que lee de las versiones 1 y 2):
//!
//! ```text
//! tecnonav-sesion 3
//! activa 2
//! grupo<TAB>7<TAB>turquesa<TAB>0<TAB>Trabajo
//! grupo<TAB>9<TAB>coral<TAB>1<TAB>
//! https://ejemplo.com/a<TAB>Título de la página
//! https://ejemplo.com/b<TAB>Otra página<TAB>2<TAB>g7
//! https://ejemplo.com/c<TAB>Fijada<TAB>1<TAB>f
//! ```
//!
//! El tercer campo de una pestaña, opcional, es el número del contexto; sin él es el contexto
//! principal ([`DEFAULT_CONTEXT`]). El cuarto, opcional, es una marca: `f` (fijada, desde la
//! versión 2) o `g<id>` (pertenece al grupo `<id>`, desde la versión 3); la línea lleva entonces
//! también el contexto. Una fijada nunca está en un grupo. La versión 1 no tiene marcas y la 2
//! no tiene grupos; ambas se leen sin perder nada.
//!
//! Línea de grupo (solo versión 3, antes de la primera pestaña): `grupo`, id numérico, clave de
//! color (`marino`, `turquesa`, ...), plegado (`0` o `1`) y nombre escapado (puede faltar o
//! estar vacío). Por eso una pestaña cuya dirección sea exactamente `grupo` no se guarda.
//!
//! `from_text` trata el texto como entrada no confiable: limita tamaño, número de ventanas, de
//! pestañas y de grupos, recorta los nombres, ignora los grupos que no existen y nunca entra en pánico.

use std::fmt;

use crate::groups::{GroupColor, MAX_GROUPS, clean_group_name};

const HEADER: &str = "tecnonav-sesion";
/// Versión que escribe la aplicación (una sección por ventana, ver [`SessionSet`]).
const VERSION: &str = "4";
/// Versión de una sola ventana, con grupos: todavía se lee.
const VERSION_3: &str = "3";
/// Primera línea de cada ventana en la versión 4.
const WINDOW_TAG: &str = "ventana";
/// Ventanas que se leen y se guardan como máximo. Un archivo editado a mano no abre cientos.
pub const MAX_WINDOWS: usize = 20;
/// Pestañas que se leen y se guardan entre todas las ventanas.
const MAX_TOTAL_TABS: usize = 1000;
/// Versión con fijadas pero sin grupos: todavía se lee.
const VERSION_2: &str = "2";
/// Versión sin fijadas ni grupos: todavía se lee.
const VERSION_1: &str = "1";
/// Marca de pestaña fijada en el cuarto campo.
const PINNED_MARK: &str = "f";
/// Prefijo de la marca de grupo en el cuarto campo (`g<id>`).
const GROUP_MARK: char = 'g';
/// Primer campo de una línea de grupo.
const GROUP_TAG: &str = "grupo";
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_TABS: usize = 500;
/// Caracteres de título que se guardan y se muestran; más no cabe en ninguna pestaña.
pub(crate) const MAX_TITLE_CHARS: usize = 300;
/// Dirección más larga que se guarda en la sesión.
pub(crate) const MAX_URL_BYTES: usize = 16 * 1024;
/// Contexto de una pestaña que no dice otro: el principal de la persona. Es el mismo número que
/// `tn_profiles::MAIN_CONTEXT_ID` (este crate no depende de `tn-profiles`).
pub const DEFAULT_CONTEXT: u32 = 1;

/// Los primeros [`MAX_TITLE_CHARS`] caracteres del título, sin cortar un carácter.
pub(crate) fn clip_title(title: &str) -> &str {
    match title.char_indices().nth(MAX_TITLE_CHARS) {
        Some((end, _)) => &title[..end],
        None => title,
    }
}

/// Pestaña guardada en una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    /// Número del contexto (perfil de WebView2) de la pestaña.
    pub context: u32,
    /// Pestaña fijada.
    pub pinned: bool,
    /// Id del grupo (de [`Session::groups`]) al que pertenece. Una fijada no tiene grupo.
    pub group: Option<u64>,
}

/// Grupo de pestañas guardado en una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionGroup {
    pub id: u64,
    /// Nombre del grupo; vacío si no tiene (hasta 64 caracteres).
    pub name: String,
    pub color: GroupColor,
    pub collapsed: bool,
}

/// Foto de las pestañas abiertas.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    /// Grupos de pestañas, como máximo [`MAX_GROUPS`].
    pub groups: Vec<SessionGroup>,
    /// Índice de la pestaña activa dentro de `tabs`.
    pub active: Option<usize>,
}

/// Error al leer el texto de una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    TooLarge,
    BadHeader,
    UnsupportedVersion,
    /// Línea mal formada; el número es de base 1.
    BadLine {
        line: usize,
    },
    TooManyTabs,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("el archivo de sesión es demasiado grande"),
            Self::BadHeader => f.write_str("la cabecera del archivo de sesión no es válida"),
            Self::UnsupportedVersion => f.write_str("versión de sesión no compatible"),
            Self::BadLine { line } => write!(f, "línea {line} de la sesión mal formada"),
            Self::TooManyTabs => f.write_str("la sesión tiene demasiadas pestañas"),
        }
    }
}

impl std::error::Error for SessionError {}

fn escape_into(out: &mut String, field: &str) {
    for c in field.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
}

fn unescape(field: &str) -> Option<String> {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            _ => return None,
        }
    }
    Some(out)
}

fn parse_active(line: &str) -> Option<Option<usize>> {
    let value = line.strip_prefix("activa ")?;
    if value == "-" {
        return Some(None);
    }
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Un número que no cabe en `usize` queda fuera de rango, no es error.
    Some(Some(value.parse().unwrap_or(usize::MAX)))
}

fn parse_context(field: &str) -> Option<u32> {
    if field.is_empty() || !field.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    field.parse().ok().filter(|&id| id > 0)
}

/// Marca del cuarto campo: `f` (fijada) o `g<id>` (grupo). `None` si no es válida.
fn parse_mark(mark: &str, version: Version) -> Option<(bool, Option<u64>)> {
    if mark == PINNED_MARK && version != Version::V1 {
        return Some((true, None));
    }
    let id = mark.strip_prefix(GROUP_MARK)?;
    if !version.has_groups() || id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((false, Some(id.parse().ok()?)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Version {
    V1,
    V2,
    V3,
    /// Una sección por ventana; cada sección se lee como la versión 3.
    V4,
}

impl Version {
    /// Tiene líneas de grupo y marca `g<id>` (desde la versión 3).
    fn has_groups(self) -> bool {
        matches!(self, Self::V3 | Self::V4)
    }
}

fn parse_tab(line: &str, version: Version) -> Option<SessionTab> {
    let (url, rest) = line.split_once('\t')?;
    let (title, context, pinned, group) = match rest.split_once('\t') {
        None => (rest, DEFAULT_CONTEXT, false, None),
        Some((title, tail)) => match tail.split_once('\t') {
            None => (title, parse_context(tail)?, false, None),
            Some((context, mark)) => {
                let (pinned, group) = parse_mark(mark, version)?;
                (title, parse_context(context)?, pinned, group)
            }
        },
    };
    Some(SessionTab {
        url: unescape(url)?,
        title: unescape(title)?,
        context,
        pinned,
        group,
    })
}

/// `grupo<TAB>id<TAB>color<TAB>plegado[<TAB>nombre]`. El color desconocido se lee como el
/// predeterminado (no se pierde el grupo); un id o un plegado mal escritos descartan la línea.
fn parse_group(line: &str) -> Option<SessionGroup> {
    let mut fields = line.split('\t');
    if fields.next()? != GROUP_TAG {
        return None;
    }
    let id = fields.next()?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let color = GroupColor::from_key(fields.next()?).unwrap_or_default();
    let collapsed = match fields.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let name = match fields.next() {
        Some(raw) => clean_group_name(&unescape(raw)?),
        None => String::new(),
    };
    if fields.next().is_some() {
        return None;
    }
    Some(SessionGroup {
        id: id.parse().ok()?,
        name,
        color,
        collapsed,
    })
}

impl Session {
    /// Serializa la sesión (una sola ventana) en el formato de texto versión 3.
    ///
    /// Lo escrito siempre se puede volver a leer con [`Session::from_text`]: se guardan como
    /// mucho `MAX_TABS` pestañas, el título se recorta a [`MAX_TITLE_CHARS`], una pestaña con
    /// dirección de más de [`MAX_URL_BYTES`] (por ejemplo un `data:` enorme) no se guarda, y
    /// se deja de agregar pestañas antes de pasar de `MAX_TEXT_BYTES`. Se guardan como mucho
    /// [`MAX_GROUPS`] grupos, y solo los que alguna pestaña guardada usa; una pestaña que apunta
    /// a un grupo que no se guarda se escribe sin grupo. Sin esto, una sola
    /// página con un título gigante hacía que al arrancar se perdiera la sesión entera.
    ///
    /// La aplicación guarda con [`SessionSet::to_text`] (versión 4, varias ventanas); esta
    /// forma queda para leer y comparar el formato anterior.
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER} {VERSION_3}\n");
        out.push_str(&self.render(MAX_TEXT_BYTES.saturating_sub(out.len()), MAX_TABS));
        out
    }

    /// `activa`, grupos y pestañas de esta ventana, sin cabecera. Escribe como mucho `room`
    /// bytes y `tab_cap` pestañas.
    fn render(&self, room: usize, tab_cap: usize) -> String {
        /// Lugar reservado para la línea `activa`.
        const HEAD_RESERVE: usize = 32;
        let mut groups = String::new();
        let mut written: Vec<u64> = Vec::new();
        for group in self.groups.iter().take(MAX_GROUPS) {
            if written.contains(&group.id)
                || !self
                    .tabs
                    .iter()
                    .any(|t| t.group == Some(group.id) && !t.pinned)
            {
                continue;
            }
            written.push(group.id);
            groups.push_str(&format!(
                "{GROUP_TAG}\t{}\t{}\t{}\t",
                group.id,
                group.color.key(),
                u8::from(group.collapsed)
            ));
            escape_into(&mut groups, &clean_group_name(&group.name));
            groups.push('\n');
        }
        let mut body = String::new();
        let mut line = String::new();
        let mut kept = 0;
        let mut active = None;
        for (index, tab) in self.tabs.iter().enumerate() {
            if kept >= tab_cap {
                break;
            }
            if tab.url.len() > MAX_URL_BYTES || tab.url == GROUP_TAG {
                continue;
            }
            let group = tab.group.filter(|g| !tab.pinned && written.contains(g));
            line.clear();
            escape_into(&mut line, &tab.url);
            line.push('\t');
            escape_into(&mut line, clip_title(&tab.title));
            // La marca (fijada o grupo) es el cuarto campo: obliga a escribir también el contexto.
            if tab.context != DEFAULT_CONTEXT || tab.pinned || group.is_some() {
                line.push('\t');
                line.push_str(&tab.context.to_string());
            }
            if tab.pinned {
                line.push('\t');
                line.push_str(PINNED_MARK);
            } else if let Some(group) = group {
                line.push('\t');
                line.push(GROUP_MARK);
                line.push_str(&group.to_string());
            }
            line.push('\n');
            if HEAD_RESERVE + groups.len() + body.len() + line.len() > room {
                break;
            }
            if self.active == Some(index) {
                active = Some(kept);
            }
            body.push_str(&line);
            kept += 1;
        }
        let mut out = String::new();
        match active {
            Some(index) => out.push_str(&format!("activa {index}\n")),
            None => out.push_str("activa -\n"),
        }
        out.push_str(&groups);
        out.push_str(&body);
        out
    }

    /// Lee una sesión de una sola ventana desde texto no confiable (versiones 1 a 3). Tolerante
    /// con las pestañas: salta las líneas mal formadas y deja de leer al llegar a `MAX_TABS`.
    /// Solo el tamaño y la cabecera son errores. Un archivo de la versión 4 con varias ventanas
    /// devuelve la primera; la aplicación lee con [`SessionSet::from_text`].
    pub fn from_text(text: &str) -> Result<Session, SessionError> {
        Self::from_text_counted(text).map(|(session, _)| session)
    }

    /// Igual que [`Session::from_text`] y además devuelve cuántas líneas de pestaña se saltaron.
    pub fn from_text_counted(text: &str) -> Result<(Session, usize), SessionError> {
        let (mut set, skipped) = SessionSet::from_text_counted(text)?;
        if set.windows.is_empty() {
            return Ok((Session::default(), skipped));
        }
        Ok((set.windows.swap_remove(0), skipped))
    }

    /// Lee las líneas de una ventana (sin cabecera ni línea `activa`): grupos y pestañas.
    /// `active` es el índice de pestaña que dice la línea `activa`. Deja de leer pestañas al
    /// llegar a `tab_cap`. Devuelve la ventana y cuántas líneas se saltaron.
    fn parse_window(
        lines: &[&str],
        active: Option<usize>,
        version: Version,
        tab_cap: usize,
    ) -> (Session, usize) {
        let mut tabs = Vec::new();
        let mut groups: Vec<SessionGroup> = Vec::new();
        let mut kept_active = None;
        let mut skipped = 0;
        // Las líneas de grupo solo valen antes de la primera línea que no sea de grupo.
        let mut in_head = version.has_groups();
        let mut index = 0;
        for line in lines {
            if in_head && line.split('\t').next() == Some(GROUP_TAG) {
                match parse_group(line) {
                    // Pasado el tope, o con un id repetido, la línea se salta.
                    Some(group)
                        if groups.len() < MAX_GROUPS
                            && !groups.iter().any(|g| g.id == group.id) =>
                    {
                        groups.push(group);
                    }
                    _ => skipped += 1,
                }
                continue;
            }
            in_head = false;
            if tabs.len() >= tab_cap {
                break;
            }
            match parse_tab(line, version) {
                Some(mut tab) => {
                    if active == Some(index) {
                        kept_active = Some(tabs.len());
                    }
                    // Un grupo que no existe se ignora: la pestaña se conserva sin grupo.
                    tab.group = tab.group.filter(|g| groups.iter().any(|x| x.id == *g));
                    tabs.push(tab);
                }
                None => skipped += 1,
            }
            index += 1;
        }
        (
            Session {
                tabs,
                groups,
                active: kept_active,
            },
            skipped,
        )
    }
}

/// Sesión de todo el navegador: una [`Session`] por ventana, en el orden en que se crearon.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionSet {
    /// Ventanas abiertas, como máximo [`MAX_WINDOWS`].
    pub windows: Vec<Session>,
}

impl SessionSet {
    /// Una sesión de una sola ventana (lo que dejan las versiones 1 a 3).
    pub fn single(session: Session) -> Self {
        Self {
            windows: vec![session],
        }
    }

    /// Serializa en el formato de texto versión 4.
    ///
    /// Lo escrito siempre se puede volver a leer con [`SessionSet::from_text`]: se guardan como
    /// mucho [`MAX_WINDOWS`] ventanas y `MAX_TOTAL_TABS` pestañas entre todas (cada ventana con
    /// las reglas de [`Session::to_text`]), y se deja de agregar ventanas antes de pasar de
    /// `MAX_TEXT_BYTES`. Una ventana sin pestañas guardadas se escribe igual: al arrancar vuelve
    /// con una pestaña nueva.
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER} {VERSION}\n");
        let mut tabs_left = MAX_TOTAL_TABS;
        for window in self.windows.iter().take(MAX_WINDOWS) {
            let room = MAX_TEXT_BYTES
                .saturating_sub(out.len())
                .saturating_sub(WINDOW_TAG.len() + 1);
            let body = window.render(room, MAX_TABS.min(tabs_left));
            if out.len() + WINDOW_TAG.len() + 1 + body.len() > MAX_TEXT_BYTES {
                break;
            }
            tabs_left = tabs_left.saturating_sub(body.lines().filter(|l| is_tab_line(l)).count());
            out.push_str(WINDOW_TAG);
            out.push('\n');
            out.push_str(&body);
        }
        out
    }

    /// Lee una sesión desde texto no confiable (versiones 1 a 4). Una sesión de las versiones 1
    /// a 3 queda como una sola ventana, sin perder nada.
    pub fn from_text(text: &str) -> Result<SessionSet, SessionError> {
        Self::from_text_counted(text).map(|(set, _)| set)
    }

    /// Igual que [`SessionSet::from_text`] y además devuelve cuántas líneas se saltaron. Solo el
    /// tamaño, la cabecera y (en las versiones 1 a 3) la línea `activa` son errores; en la
    /// versión 4, una ventana con la línea `activa` mal escrita se lee sin pestaña activa.
    pub fn from_text_counted(text: &str) -> Result<(SessionSet, usize), SessionError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(SessionError::TooLarge);
        }
        let mut lines: Vec<&str> = text
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect();
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        let header = lines.first().ok_or(SessionError::BadHeader)?;
        let version = header
            .strip_prefix(HEADER)
            .and_then(|rest| rest.strip_prefix(' '))
            .ok_or(SessionError::BadHeader)?;
        let version = match version {
            VERSION => Version::V4,
            VERSION_3 => Version::V3,
            VERSION_2 => Version::V2,
            VERSION_1 => Version::V1,
            _ => return Err(SessionError::UnsupportedVersion),
        };

        if version != Version::V4 {
            let active_line = lines.get(1).ok_or(SessionError::BadLine { line: 2 })?;
            let active = parse_active(active_line).ok_or(SessionError::BadLine { line: 2 })?;
            let (window, skipped) = Session::parse_window(&lines[2..], active, version, MAX_TABS);
            return Ok((SessionSet::single(window), skipped));
        }

        // Versión 4: las secciones empiezan en cada línea `ventana`. Lo que haya antes de la
        // primera no es de nadie y se salta.
        let mut skipped = 0;
        let mut windows = Vec::new();
        let mut tabs_left = MAX_TOTAL_TABS;
        let mut sections: Vec<&[&str]> = Vec::new();
        let mut start = None;
        for (i, line) in lines.iter().enumerate().skip(1) {
            if *line == WINDOW_TAG {
                if let Some(from) = start {
                    sections.push(&lines[from..i]);
                }
                start = Some(i + 1);
            } else if start.is_none() {
                skipped += 1;
            }
        }
        if let Some(from) = start {
            sections.push(&lines[from..]);
        }
        for section in sections {
            if windows.len() >= MAX_WINDOWS {
                skipped += 1;
                continue;
            }
            // `activa` primero; si no está, la ventana se lee igual (sin activa) y esa línea se
            // trata como pestaña.
            let (active, body) = match section.first().map(|l| (l, parse_active(l))) {
                Some((_, Some(active))) => (active, &section[1..]),
                Some((line, None)) if line.starts_with("activa ") => {
                    skipped += 1;
                    (None, &section[1..])
                }
                _ => (None, section),
            };
            let (window, window_skipped) =
                Session::parse_window(body, active, version, MAX_TABS.min(tabs_left));
            skipped += window_skipped;
            tabs_left = tabs_left.saturating_sub(window.tabs.len());
            windows.push(window);
        }
        Ok((SessionSet { windows }, skipped))
    }
}

/// Una línea de `render` que es de pestaña: ni `activa`, ni de grupo.
fn is_tab_line(line: &str) -> bool {
    !line.starts_with("activa ") && line.split('\t').next() != Some(GROUP_TAG)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(url: &str, title: &str) -> SessionTab {
        SessionTab {
            url: url.to_owned(),
            title: title.to_owned(),
            context: DEFAULT_CONTEXT,
            pinned: false,
            group: None,
        }
    }

    #[test]
    fn context_round_trip_and_old_files() {
        let mut other = tab("https://b/", "B");
        other.context = 7;
        let session = Session {
            tabs: vec![tab("https://a/", "A"), other],
            groups: Vec::new(),
            active: Some(1),
        };
        let text = session.to_text();
        // El contexto principal no se escribe: el archivo queda como antes.
        assert_eq!(
            text,
            "tecnonav-sesion 3\nactiva 1\nhttps://a/\tA\nhttps://b/\tB\t7\n"
        );
        assert_eq!(Session::from_text(&text), Ok(session));
    }

    #[test]
    fn pinned_round_trip_and_format() {
        let mut pinned = tab("https://p/", "P");
        pinned.pinned = true;
        let mut other = pinned.clone();
        other.url = "https://q/".to_owned();
        other.context = 4;
        let session = Session {
            groups: Vec::new(),
            tabs: vec![pinned, other, tab("https://a/", "A")],
            active: Some(2),
        };
        let text = session.to_text();
        assert_eq!(
            text,
            "tecnonav-sesion 3\nactiva 2\nhttps://p/\tP\t1\tf\nhttps://q/\tP\t4\tf\nhttps://a/\tA\n"
        );
        assert_eq!(Session::from_text(&text), Ok(session));
    }

    #[test]
    fn version_1_files_still_read_without_pins() {
        let text = "tecnonav-sesion 1\nactiva 1\nhttps://a/\tA\nhttps://b/\tB\t7\n";
        let session = Session::from_text(text).expect("válida");
        assert_eq!(session.tabs.len(), 2);
        assert_eq!(session.active, Some(1));
        assert_eq!(session.tabs[1].context, 7);
        assert!(session.tabs.iter().all(|t| !t.pinned));
        // En la versión 1 el cuarto campo no existe: la línea se salta, como antes.
        let (session, skipped) =
            Session::from_text_counted("tecnonav-sesion 1\nactiva -\nhttps://a/\tA\t1\tf\n")
                .expect("válida");
        assert!(session.tabs.is_empty());
        assert_eq!(skipped, 1);
    }

    #[test]
    fn bad_pin_mark_skips_the_tab() {
        for bad in ["x", "F", "", "f\tf"] {
            let text = format!("tecnonav-sesion 2\nactiva -\nhttps://a/\tA\t1\t{bad}\n");
            let (session, skipped) = Session::from_text_counted(&text).expect("válida");
            assert!(session.tabs.is_empty(), "{bad}");
            assert_eq!(skipped, 1, "{bad}");
        }
    }

    #[test]
    fn bad_context_skips_the_tab() {
        for bad in ["0", "-1", "x", "", "99999999999", "1\t2"] {
            let text = format!("tecnonav-sesion 1\nactiva -\nhttps://a/\tA\t{bad}\n");
            let (session, skipped) = Session::from_text_counted(&text).expect("válida");
            assert!(session.tabs.is_empty(), "{bad}");
            assert_eq!(skipped, 1, "{bad}");
        }
    }

    #[test]
    fn round_trip_plain() {
        let session = Session {
            groups: Vec::new(),
            tabs: vec![
                tab("https://a.example/", "A"),
                tab("https://b.example/", ""),
            ],
            active: Some(1),
        };
        assert_eq!(Session::from_text(&session.to_text()), Ok(session));
    }

    #[test]
    fn round_trip_special_characters() {
        let session = Session {
            groups: Vec::new(),
            tabs: vec![
                tab(
                    "https://a/\t?q=\\n",
                    "tab\tlinea\nretorno\r barra\\ ñandú 日本語 🦀",
                ),
                tab("", "\\t literal"),
            ],
            active: None,
        };
        let text = session.to_text();
        assert_eq!(text.lines().count(), 4);
        assert_eq!(Session::from_text(&text), Ok(session));
    }

    #[test]
    fn round_trip_empty() {
        let session = Session::default();
        assert_eq!(session.to_text(), "tecnonav-sesion 3\nactiva -\n");
        assert_eq!(Session::from_text(&session.to_text()), Ok(session));
    }

    #[test]
    fn accepts_crlf_and_trailing_blank_lines() {
        let text = "tecnonav-sesion 1\r\nactiva 0\r\nhttps://a/\tA\r\n\r\n\n";
        let session = Session::from_text(text).expect("válida");
        assert_eq!(session.tabs, vec![tab("https://a/", "A")]);
        assert_eq!(session.active, Some(0));
    }

    #[test]
    fn out_of_range_active_becomes_none() {
        let text = "tecnonav-sesion 1\nactiva 5\nhttps://a/\tA\n";
        assert_eq!(Session::from_text(text).map(|s| s.active), Ok(None));
        let huge = "tecnonav-sesion 1\nactiva 99999999999999999999999\nhttps://a/\tA\n";
        assert_eq!(Session::from_text(huge).map(|s| s.active), Ok(None));
    }

    #[test]
    fn error_too_large() {
        let text = "x".repeat(MAX_TEXT_BYTES + 1);
        assert_eq!(Session::from_text(&text), Err(SessionError::TooLarge));
    }

    #[test]
    fn error_bad_header() {
        assert_eq!(Session::from_text(""), Err(SessionError::BadHeader));
        assert_eq!(
            Session::from_text("otra cosa\n"),
            Err(SessionError::BadHeader)
        );
        assert_eq!(
            Session::from_text("tecnonav-sesion\nactiva -\n"),
            Err(SessionError::BadHeader)
        );
    }

    #[test]
    fn error_unsupported_version() {
        assert_eq!(
            Session::from_text("tecnonav-sesion 5\nactiva -\n"),
            Err(SessionError::UnsupportedVersion)
        );
    }

    #[test]
    fn error_bad_line_only_for_the_active_line() {
        for bad_active in ["activa x", "activa", "activa ", "activa -1", "otra 1"] {
            let text = format!("tecnonav-sesion 1\n{bad_active}\n");
            assert_eq!(
                Session::from_text(&text),
                Err(SessionError::BadLine { line: 2 }),
                "{bad_active}"
            );
        }
        assert_eq!(
            Session::from_text("tecnonav-sesion 1\n"),
            Err(SessionError::BadLine { line: 2 })
        );
    }

    #[test]
    fn malformed_tab_lines_are_skipped_and_counted() {
        let text = "tecnonav-sesion 1\nactiva 4\nhttps://a/ sin tab\nhttps://b/\tB\nb\tmal\\x\n\nhttps://c/\tC\n";
        let (session, skipped) = Session::from_text_counted(text).expect("tolerante");
        assert_eq!(skipped, 3);
        assert_eq!(
            session.tabs,
            vec![tab("https://b/", "B"), tab("https://c/", "C")]
        );
        // La activa era la quinta línea de pestaña (https://c/): ahora es la segunda.
        assert_eq!(session.active, Some(1));
    }

    #[test]
    fn skipped_active_line_leaves_no_active() {
        let text = "tecnonav-sesion 1\nactiva 0\nmala\nhttps://b/\tB\n";
        let session = Session::from_text(text).expect("tolerante");
        assert_eq!(session.tabs.len(), 1);
        assert_eq!(session.active, None);
    }

    #[test]
    fn more_than_the_limit_stops_reading_without_error() {
        let mut text = String::from("tecnonav-sesion 1\nactiva -\n");
        for _ in 0..=MAX_TABS + 10 {
            text.push_str("a\t\n");
        }
        assert_eq!(
            Session::from_text(&text).map(|s| s.tabs.len()),
            Ok(MAX_TABS)
        );
        let mut ok = String::from("tecnonav-sesion 1\nactiva -\n");
        for _ in 0..MAX_TABS {
            ok.push_str("a\t\n");
        }
        assert_eq!(Session::from_text(&ok).map(|s| s.tabs.len()), Ok(MAX_TABS));
    }

    #[test]
    fn errors_display_in_spanish() {
        let all = [
            SessionError::TooLarge,
            SessionError::BadHeader,
            SessionError::UnsupportedVersion,
            SessionError::BadLine { line: 7 },
            SessionError::TooManyTabs,
        ];
        for error in all {
            assert!(!error.to_string().is_empty());
        }
        assert!(SessionError::BadLine { line: 7 }.to_string().contains('7'));
        let boxed: Box<dyn std::error::Error> = Box::new(SessionError::TooLarge);
        assert!(!boxed.to_string().is_empty());
    }

    #[test]
    fn a_huge_title_never_loses_the_session() {
        let session = Session {
            groups: Vec::new(),
            tabs: vec![
                tab("https://a.example/", &"x".repeat(1_100_000)),
                tab("https://b.example/", "B"),
            ],
            active: Some(1),
        };
        let back = Session::from_text(&session.to_text()).expect("se debe poder leer");
        assert_eq!(back.tabs.len(), 2);
        assert_eq!(back.tabs[0].title.chars().count(), MAX_TITLE_CHARS);
        assert_eq!(back.active, Some(1));
    }

    #[test]
    fn more_than_the_limit_keeps_the_first_tabs() {
        let session = Session {
            groups: Vec::new(),
            tabs: (0..MAX_TABS + 20)
                .map(|i| tab(&format!("https://{i}.example/"), "t"))
                .collect(),
            active: Some(MAX_TABS + 5),
        };
        let back = Session::from_text(&session.to_text()).expect("se debe poder leer");
        assert_eq!(back.tabs.len(), MAX_TABS);
        // La activa quedó fuera del límite: se arranca sin activa, no sin sesión.
        assert_eq!(back.active, None);
    }

    #[test]
    fn a_giant_address_is_skipped_and_the_active_index_follows() {
        let big = format!("data:text/html,{}", "a".repeat(MAX_URL_BYTES));
        let session = Session {
            groups: Vec::new(),
            tabs: vec![
                tab(&big, ""),
                tab("https://a.example/", "A"),
                tab("https://b.example/", "B"),
            ],
            active: Some(2),
        };
        let back = Session::from_text(&session.to_text()).expect("se debe poder leer");
        assert_eq!(back.tabs.len(), 2);
        assert_eq!(back.tabs[1].url, "https://b.example/");
        assert_eq!(back.active, Some(1));
    }

    #[test]
    fn the_text_never_passes_the_reader_limit() {
        // Direcciones al límite permitido: la suma pasaría de 1 MiB sin el corte.
        let url = format!("https://a.example/{}", "p".repeat(MAX_URL_BYTES - 40));
        let session = Session {
            groups: Vec::new(),
            tabs: (0..200).map(|_| tab(&url, "t")).collect(),
            active: Some(0),
        };
        let text = session.to_text();
        assert!(text.len() <= MAX_TEXT_BYTES);
        assert!(Session::from_text(&text).is_ok());
    }

    #[test]
    fn clip_title_respects_characters() {
        let title = "ñ".repeat(MAX_TITLE_CHARS + 10);
        assert_eq!(clip_title(&title).chars().count(), MAX_TITLE_CHARS);
        assert_eq!(clip_title("corto"), "corto");
    }

    fn group(id: u64, name: &str, color: GroupColor, collapsed: bool) -> SessionGroup {
        SessionGroup {
            id,
            name: name.to_owned(),
            color,
            collapsed,
        }
    }

    #[test]
    fn groups_round_trip_and_format() {
        let mut grouped = tab("https://b/", "B");
        grouped.group = Some(7);
        let mut second = tab("https://c/", "C");
        second.group = Some(7);
        second.context = 3;
        let session = Session {
            tabs: vec![tab("https://a/", "A"), grouped, second],
            groups: vec![
                group(7, "Trabajo", GroupColor::Turquesa, false),
                // Sin pestañas: no se guarda.
                group(9, "Vacío", GroupColor::Coral, true),
            ],
            active: Some(1),
        };
        let text = session.to_text();
        assert_eq!(
            text,
            "tecnonav-sesion 3\nactiva 1\ngrupo\t7\tturquesa\t0\tTrabajo\nhttps://a/\tA\nhttps://b/\tB\t1\tg7\nhttps://c/\tC\t3\tg7\n"
        );
        let mut expected = session.clone();
        expected.groups.pop();
        assert_eq!(Session::from_text(&text), Ok(expected));
    }

    #[test]
    fn group_names_are_escaped_clipped_and_collapsed_state_survives() {
        let mut member = tab("https://a/", "A");
        member.group = Some(1);
        let session = Session {
            tabs: vec![member],
            groups: vec![group(
                1,
                &format!("a\tb\\{}", "ñ".repeat(100)),
                GroupColor::Rosa,
                true,
            )],
            active: None,
        };
        let text = session.to_text();
        // El tabulador del nombre se pierde por limpieza; la barra se escapa.
        assert!(text.contains("grupo\t1\trosa\t1\tab\\\\ñ"));
        let back = Session::from_text(&text).expect("válida");
        assert!(back.groups[0].collapsed);
        assert_eq!(back.groups[0].name.chars().count(), 64);
        assert_eq!(back.tabs[0].group, Some(1));
    }

    #[test]
    fn old_versions_read_without_groups_and_lose_nothing() {
        let v2 = "tecnonav-sesion 2\nactiva 1\nhttps://a/\tA\nhttps://p/\tP\t1\tf\n";
        let session = Session::from_text(v2).expect("válida");
        assert!(session.groups.is_empty());
        assert_eq!(session.tabs.len(), 2);
        assert!(session.tabs[1].pinned);
        assert_eq!(session.active, Some(1));
        // En la versión 2 no hay grupos: ni líneas de grupo ni la marca `g`.
        let (session, skipped) = Session::from_text_counted(
            "tecnonav-sesion 2\nactiva -\ngrupo\t1\tcoral\t0\tX\nhttps://a/\tA\t1\tg1\n",
        )
        .expect("válida");
        assert!(session.tabs.is_empty());
        assert_eq!(skipped, 2);
    }

    #[test]
    fn pinned_tabs_are_never_written_into_a_group() {
        let mut pinned = tab("https://p/", "P");
        pinned.pinned = true;
        pinned.group = Some(1);
        let session = Session {
            tabs: vec![pinned],
            groups: vec![group(1, "G", GroupColor::Verde, false)],
            active: None,
        };
        let text = session.to_text();
        assert!(!text.contains("grupo\t"));
        assert!(text.contains("\t1\tf\n"));
        assert_eq!(Session::from_text(&text).map(|s| s.tabs[0].group), Ok(None));
    }

    #[test]
    fn a_tab_with_an_unknown_group_is_kept_without_group() {
        let text = "tecnonav-sesion 3\nactiva 0\ngrupo\t1\tcoral\t0\tA\nhttps://a/\tA\t1\tg5\nhttps://b/\tB\t1\tg1\n";
        let (session, skipped) = Session::from_text_counted(text).expect("válida");
        assert_eq!(skipped, 0);
        assert_eq!(session.tabs.len(), 2);
        assert_eq!(session.tabs[0].group, None);
        assert_eq!(session.tabs[1].group, Some(1));
        assert_eq!(session.active, Some(0));
    }

    #[test]
    fn broken_group_lines_are_skipped_and_counted() {
        for bad in [
            "grupo",
            "grupo\t",
            "grupo\tx\tcoral\t0\tN",
            "grupo\t-1\tcoral\t0\tN",
            "grupo\t99999999999999999999999\tcoral\t0\tN",
            "grupo\t1\tcoral",
            "grupo\t1\tcoral\t2\tN",
            "grupo\t1\tcoral\t\tN",
            "grupo\t1\tcoral\t0\tN\textra",
            "grupo\t1\tcoral\t0\tmal\\x",
        ] {
            let text = format!("tecnonav-sesion 3\nactiva -\n{bad}\nhttps://a/\tA\n");
            let (session, skipped) = Session::from_text_counted(&text).expect("válida");
            assert!(session.groups.is_empty(), "{bad}");
            assert_eq!(skipped, 1, "{bad}");
            assert_eq!(session.tabs.len(), 1, "{bad}");
        }
    }

    #[test]
    fn unknown_color_falls_back_and_duplicate_ids_are_skipped() {
        let text = "tecnonav-sesion 3\nactiva -\ngrupo\t1\tfucsia\t0\tA\ngrupo\t1\tcoral\t1\tB\ngrupo\t2\tverde\t0\nhttps://a/\tA\n";
        let (session, skipped) = Session::from_text_counted(text).expect("válida");
        assert_eq!(skipped, 1);
        assert_eq!(session.groups.len(), 2);
        assert_eq!(session.groups[0].color, GroupColor::default());
        assert_eq!(session.groups[0].name, "A");
        // El nombre puede faltar del todo.
        assert_eq!(session.groups[1].name, "");
    }

    #[test]
    fn groups_beyond_the_limit_are_ignored() {
        let mut text = String::from("tecnonav-sesion 3\nactiva -\n");
        for id in 0..MAX_GROUPS + 20 {
            text.push_str(&format!("grupo\t{id}\tcoral\t0\tg\n"));
        }
        text.push_str("https://a/\tA\t1\tg5\nhttps://b/\tB\t1\tg105\n");
        let (session, skipped) = Session::from_text_counted(&text).expect("válida");
        assert_eq!(session.groups.len(), MAX_GROUPS);
        assert_eq!(skipped, 20);
        assert_eq!(session.tabs[0].group, Some(5));
        assert_eq!(session.tabs[1].group, None);
        // Al escribir también hay tope.
        let many = Session {
            tabs: (0..MAX_GROUPS + 20)
                .map(|i| {
                    let mut t = tab(&format!("https://{i}/"), "");
                    t.group = Some(i as u64);
                    t
                })
                .collect(),
            groups: (0..MAX_GROUPS + 20)
                .map(|i| group(i as u64, "", GroupColor::Verde, false))
                .collect(),
            active: None,
        };
        let back = Session::from_text(&many.to_text()).expect("válida");
        assert_eq!(back.groups.len(), MAX_GROUPS);
        assert_eq!(back.tabs.len(), MAX_GROUPS + 20);
        assert_eq!(back.tabs[MAX_GROUPS + 1].group, None);
    }

    #[test]
    fn group_lines_only_count_before_the_first_tab_and_do_not_shift_active() {
        let text = "tecnonav-sesion 3\nactiva 1\ngrupo\t1\tcoral\t0\tA\nhttps://a/\tA\ngrupo\t2\tcoral\t0\tB\nhttps://b/\tB\n";
        let (session, skipped) = Session::from_text_counted(text).expect("válida");
        // La segunda línea de grupo, ya entre pestañas, es una pestaña mal formada.
        assert_eq!(skipped, 1);
        assert_eq!(session.groups.len(), 1);
        assert_eq!(session.tabs.len(), 2);
        // La activa cuenta líneas de pestaña (la mala incluida): índice 1 era la línea mala.
        assert_eq!(session.active, None);
        let ok =
            "tecnonav-sesion 3\nactiva 1\ngrupo\t1\tcoral\t0\tA\nhttps://a/\tA\nhttps://b/\tB\n";
        assert_eq!(Session::from_text(ok).map(|s| s.active), Ok(Some(1)));
    }

    #[test]
    fn a_tab_address_equal_to_the_group_tag_is_not_written() {
        let session = Session {
            tabs: vec![tab("grupo", "x"), tab("https://a/", "A")],
            groups: Vec::new(),
            active: Some(1),
        };
        let back = Session::from_text(&session.to_text()).expect("válida");
        assert_eq!(back.tabs.len(), 1);
        assert_eq!(back.active, Some(0));
    }

    #[test]
    fn bad_group_marks_skip_the_tab() {
        for bad in ["g", "gx", "g-1", "g1\tg2", "G1", "g99999999999999999999999"] {
            let text = format!("tecnonav-sesion 3\nactiva -\nhttps://a/\tA\t1\t{bad}\n");
            let (session, skipped) = Session::from_text_counted(&text).expect("válida");
            assert!(session.tabs.is_empty(), "{bad}");
            assert_eq!(skipped, 1, "{bad}");
        }
    }

    #[test]
    fn garbage_never_panics() {
        let pieces = [
            "tecnonav-sesion 3",
            "activa 0",
            "grupo",
            "grupo\t1\tcoral\t0\tn",
            "\t\t\t",
            "g1",
            "https://a/\tA\t1\tg1",
            "\\",
            "ñ\u{0}\u{7f}",
            "",
        ];
        for a in pieces {
            for b in pieces {
                for c in pieces {
                    let text = format!("{a}\n{b}\n{c}\n{b}\t{c}\n");
                    let _ = Session::from_text_counted(&text);
                }
            }
        }
    }

    // ---- Versión 4: varias ventanas ----------------------------------------------------------

    fn window_of(urls: &[&str]) -> Session {
        Session {
            tabs: urls.iter().map(|u| tab(u, "T")).collect(),
            groups: Vec::new(),
            active: Some(0),
        }
    }

    #[test]
    fn v4_round_trip_keeps_each_window_apart() {
        let mut pinned = tab("https://p/", "P");
        pinned.pinned = true;
        let mut grouped = tab("https://g/", "G");
        grouped.group = Some(7);
        grouped.context = 3;
        let set = SessionSet {
            windows: vec![
                Session {
                    tabs: vec![pinned, tab("https://a/", "A")],
                    groups: Vec::new(),
                    active: Some(1),
                },
                Session {
                    tabs: vec![grouped, tab("https://b/", "B")],
                    groups: vec![group(7, "Trabajo", GroupColor::Coral, true)],
                    active: Some(0),
                },
                // Una ventana con solo "nueva pestaña": sin pestañas guardadas, pero existe.
                Session::default(),
            ],
        };
        let text = set.to_text();
        assert!(text.starts_with("tecnonav-sesion 4\nventana\nactiva 1\n"));
        assert_eq!(
            text.matches(
                "ventana
"
            )
            .count(),
            3
        );
        assert_eq!(SessionSet::from_text(&text), Ok(set));
    }

    #[test]
    fn an_empty_set_round_trips_to_no_windows() {
        let text = SessionSet::default().to_text();
        assert_eq!(text, "tecnonav-sesion 4\n");
        assert_eq!(SessionSet::from_text(&text), Ok(SessionSet::default()));
    }

    #[test]
    fn versions_1_to_3_read_as_one_window_without_losing_anything() {
        let mut pinned = tab("https://p/", "P");
        pinned.pinned = true;
        pinned.context = 2;
        let mut grouped = tab("https://g/", "G");
        grouped.group = Some(9);
        let single = Session {
            tabs: vec![pinned, grouped, tab("https://a/", "A")],
            groups: vec![group(9, "Nombre", GroupColor::Turquesa, false)],
            active: Some(2),
        };
        // Lo que escribía la versión 3 se lee entero como una ventana.
        let text = single.to_text();
        assert!(text.starts_with("tecnonav-sesion 3\n"));
        assert_eq!(
            SessionSet::from_text(&text),
            Ok(SessionSet::single(single.clone()))
        );
        // Y las versiones 1 y 2 (sin grupos) también.
        let v2 = "tecnonav-sesion 2\nactiva 1\nhttps://a/\tA\nhttps://p/\tP\t2\tf\n";
        let set = SessionSet::from_text(v2).expect("válida");
        assert_eq!(set.windows.len(), 1);
        assert_eq!(set.windows[0].tabs.len(), 2);
        assert!(set.windows[0].tabs[1].pinned);
        assert_eq!(set.windows[0].active, Some(1));
        let v1 = "tecnonav-sesion 1\nactiva 0\nhttps://a/\tA\n";
        assert_eq!(SessionSet::from_text(v1).expect("válida").windows.len(), 1);
    }

    #[test]
    fn a_v3_file_still_fails_on_a_broken_active_line_but_v4_does_not() {
        assert_eq!(
            SessionSet::from_text("tecnonav-sesion 3\nbasura\nhttps://a/\tA\n"),
            Err(SessionError::BadLine { line: 2 })
        );
        let (set, skipped) =
            SessionSet::from_text_counted("tecnonav-sesion 4\nventana\nactiva x\nhttps://a/\tA\n")
                .expect("v4 es tolerante");
        assert_eq!(set.windows.len(), 1);
        assert_eq!(set.windows[0].tabs.len(), 1);
        assert_eq!(set.windows[0].active, None);
        assert_eq!(skipped, 1);
    }

    #[test]
    fn v4_window_without_active_line_reads_its_first_line_as_a_tab() {
        let set =
            SessionSet::from_text("tecnonav-sesion 4\nventana\nhttps://a/\tA\n").expect("válida");
        assert_eq!(set.windows[0].tabs.len(), 1);
        assert_eq!(set.windows[0].active, None);
    }

    #[test]
    fn v4_lines_before_the_first_window_are_skipped_and_counted() {
        let (set, skipped) = SessionSet::from_text_counted(
            "tecnonav-sesion 4\nhttps://suelta/\tX\nventana\nactiva 0\nhttps://a/\tA\n",
        )
        .expect("válida");
        assert_eq!(set.windows.len(), 1);
        assert_eq!(set.windows[0].tabs[0].url, "https://a/");
        assert_eq!(skipped, 1);
    }

    #[test]
    fn v4_groups_belong_to_their_window() {
        // El mismo id de grupo en dos ventanas son dos grupos distintos.
        let text = "tecnonav-sesion 4\nventana\nactiva 0\ngrupo\t1\tcoral\t0\tUno\n\
                    https://a/\tA\t1\tg1\nventana\nactiva 0\ngrupo\t1\tverde\t1\tDos\n\
                    https://b/\tB\t1\tg1\n";
        let set = SessionSet::from_text(text).expect("válida");
        assert_eq!(set.windows[0].groups[0].name, "Uno");
        assert_eq!(set.windows[1].groups[0].name, "Dos");
        assert_eq!(set.windows[1].tabs[0].group, Some(1));
    }

    #[test]
    fn v4_windows_beyond_the_limit_are_ignored_and_counted() {
        let mut text = String::from("tecnonav-sesion 4\n");
        for i in 0..MAX_WINDOWS + 3 {
            text.push_str(&format!("ventana\nactiva 0\nhttps://{i}/\tT\n"));
        }
        let (set, skipped) = SessionSet::from_text_counted(&text).expect("válida");
        assert_eq!(set.windows.len(), MAX_WINDOWS);
        assert_eq!(skipped, 3);
        // Al escribir también se respeta el tope.
        let many = SessionSet {
            windows: (0..MAX_WINDOWS + 5)
                .map(|_| window_of(&["https://a/"]))
                .collect(),
        };
        let back = SessionSet::from_text(&many.to_text()).expect("válida");
        assert_eq!(back.windows.len(), MAX_WINDOWS);
    }

    #[test]
    fn v4_total_tabs_are_capped_across_windows() {
        let urls: Vec<String> = (0..MAX_TABS).map(|i| format!("https://{i}/")).collect();
        let refs: Vec<&str> = urls.iter().map(String::as_str).collect();
        let set = SessionSet {
            windows: (0..4).map(|_| window_of(&refs)).collect(),
        };
        let text = set.to_text();
        assert!(text.len() <= MAX_TEXT_BYTES);
        let back = SessionSet::from_text(&text).expect("válida");
        let total: usize = back.windows.iter().map(|w| w.tabs.len()).sum();
        assert_eq!(total, MAX_TOTAL_TABS);
        assert_eq!(back.windows[0].tabs.len(), MAX_TABS);
        assert_eq!(back.windows[1].tabs.len(), MAX_TABS);
    }

    #[test]
    fn v4_text_never_passes_the_reader_limit() {
        let big = "x".repeat(MAX_URL_BYTES - 100);
        let set = SessionSet {
            windows: (0..MAX_WINDOWS)
                .map(|_| Session {
                    tabs: (0..MAX_TABS)
                        .map(|_| tab(&format!("https://a/{big}"), "T"))
                        .collect(),
                    groups: Vec::new(),
                    active: None,
                })
                .collect(),
        };
        let text = set.to_text();
        assert!(text.len() <= MAX_TEXT_BYTES);
        assert!(SessionSet::from_text(&text).is_ok());
    }

    #[test]
    fn v4_active_index_follows_skipped_tabs_inside_its_window() {
        // La tercera línea de pestaña de la ventana es la activa; la segunda está rota.
        let text =
            "tecnonav-sesion 4\nventana\nactiva 2\nhttps://a/\tA\nroto sin tab\nhttps://c/\tC\n";
        let (set, skipped) = SessionSet::from_text_counted(text).expect("válida");
        assert_eq!(skipped, 1);
        assert_eq!(set.windows[0].active, Some(1));
    }

    #[test]
    fn v4_errors_are_the_same_as_before() {
        assert_eq!(
            SessionSet::from_text("tecnonav-sesion 9\n"),
            Err(SessionError::UnsupportedVersion)
        );
        assert_eq!(SessionSet::from_text(""), Err(SessionError::BadHeader));
        assert_eq!(
            SessionSet::from_text(&"x".repeat(MAX_TEXT_BYTES + 1)),
            Err(SessionError::TooLarge)
        );
    }

    #[test]
    fn session_from_text_reads_the_first_window_of_a_v4_file() {
        let set = SessionSet {
            windows: vec![window_of(&["https://a/"]), window_of(&["https://b/"])],
        };
        let first = Session::from_text(&set.to_text()).expect("válida");
        assert_eq!(first.tabs[0].url, "https://a/");
    }

    #[test]
    fn v4_garbage_never_panics() {
        let pieces = [
            "ventana",
            "activa 0",
            "activa",
            "grupo\t1\tcoral\t0\tn",
            "\t\t\t",
            "https://a/\tA\t1\tg1",
            "\\",
            "ñ\u{0}\u{7f}",
            "",
        ];
        for a in pieces {
            for b in pieces {
                for c in pieces {
                    for d in pieces {
                        let text = format!("tecnonav-sesion 4\n{a}\n{b}\n{c}\n{d}\n");
                        let _ = SessionSet::from_text_counted(&text);
                    }
                }
            }
        }
    }
}
