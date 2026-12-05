//! Rellenado seguro y lectura por gesto de los campos de acceso (G8b y G9).
//!
//! Todo va por el protocolo de depuración (CDP), sin nada permanente en la página: ni guion de
//! documento ni `Runtime.addBinding` ni mensajes por el puente de páginas.
//!
//! - El origen sale de `Page.getFrameTree` (el navegador), nunca de lo que diga la página.
//! - Los guiones corren en un mundo aislado nuevo (`Page.createIsolatedWorld`) del marco
//!   principal: ven el DOM pero no las variables ni los prototipos de la página.
//! - El rellenado escribe el valor SOBRE EL CAMPO EXACTO, por su `objectId`, con
//!   `Runtime.callFunctionOn` en el mundo aislado (G11-01): setter nativo de
//!   `HTMLInputElement.prototype.value` y eventos `input` y `change`. Nada depende del foco:
//!   `Input.insertText` escribe en lo que tenga el foco, y un iframe hostil puede robarlo.
//!   Solo el marco principal: los iframes no reciben nada.
//! - El secreto pasa por el mundo aislado (la página no lo ve) en un búfer propio que se borra.
//!   Los eventos que recibe la página no son de confianza (`isTrusted=false`).
//! - Un sitio con error de certificado registrado en la vista nunca se rellena (G11-04).
//!
//! Esta parte es lógica pura (guiones, análisis de JSON, comparación de origen) más el
//! encadenado de llamadas. Sin dependencias de JSON: el análisis es propio y pequeño.
//! Límite conocido: el texto con el secreto viaja una vez como cadena COM (`HSTRING`) hacia el
//! motor; se borra el búfer propio, no la copia COM ni la que hace el propio WebView2.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    fmt,
    rc::Rc,
};

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::{Shared, devtools_call};

// ---------------------------------------------------------------------------------------------
// Tipos públicos
// ---------------------------------------------------------------------------------------------

/// Motivo de un rechazo o fallo. No lleva datos: ni origen, ni usuario, ni contraseña.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FillError {
    /// No hay un campo de contraseña visible en el marco principal.
    NoFields,
    /// El origen del marco principal no es el esperado (byte a byte).
    OriginMismatch,
    /// El origen no es seguro: no es `https` (`http` solo en `localhost` y `127.0.0.1`, que el
    /// gestor de la aplicación igual no acepta, G11-16), o la vista registró un error de
    /// certificado para ese sitio (G11-04).
    Insecure,
    /// El motor falló o respondió algo inesperado; el código dice en qué paso.
    Engine(&'static str),
    /// Ya hay un rellenado o lectura en curso en esta vista.
    Busy,
    /// La página cambió de documento u origen justo DESPUÉS de escribir: el secreto pudo quedar
    /// en una página que no era la elegida. La persona debe saberlo (G11-01).
    ChangedAfterWrite,
}

impl FillError {
    /// Motivo corto para los registros (sin datos).
    pub fn reason(&self) -> &'static str {
        match self {
            Self::NoFields => "sin campos",
            Self::OriginMismatch => "otro origen",
            Self::Insecure => "origen inseguro",
            Self::Engine(code) => code,
            Self::Busy => "ocupado",
            Self::ChangedAfterWrite => "cambio tras escribir",
        }
    }
}

impl fmt::Display for FillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFields => f.write_str("no hay campos de acceso visibles en esta página"),
            Self::OriginMismatch => f.write_str("la página no es la que guardó esta credencial"),
            Self::Insecure => f.write_str("la conexión de esta página no es segura"),
            Self::Engine(code) => write!(f, "el motor no pudo completar la operación ({code})"),
            Self::Busy => f.write_str("ya hay una operación en curso en esta pestaña"),
            Self::ChangedAfterWrite => {
                f.write_str("la página cambió justo después de rellenar; revise esa contraseña")
            }
        }
    }
}

impl std::error::Error for FillError {}

/// Lo que se ve de un formulario de acceso. Sin valores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginForm {
    /// Origen exacto del marco principal, tal como lo informa el navegador.
    pub origin: String,
    /// `https`, o `http` solo en `localhost` y `127.0.0.1`.
    pub secure: bool,
    /// Hay al menos un campo de contraseña visible.
    pub has_password_field: bool,
    /// Hay un campo de usuario asociado al de contraseña.
    pub has_username_field: bool,
    /// Cuántos campos de contraseña visibles hay (más de uno suele ser un registro).
    pub password_field_count: u32,
    /// Página SIN campo de contraseña visible pero con un campo visible de usuario o correo
    /// (`type=email`, `autocomplete=username|email` o nombre/id de usuario): primer paso de un
    /// acceso en dos pasos (G12).
    pub has_identifier_field: bool,
    /// Hay un campo visible de código de un solo uso (`autocomplete=one-time-code`, o
    /// `inputmode=numeric` con `maxlength` de 4 a 8 y nombre/id de código) (G12).
    pub has_one_time_code_field: bool,
}

/// Usuario y contraseña leídos de la página para guardarlos (G9). Se borran al soltarlos; el
/// `Debug` no muestra contenido.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct CapturedLogin {
    origin: String,
    username: String,
    password: String,
}

impl CapturedLogin {
    /// Arma una captura. Las cadenas se mueven: quedan bajo `ZeroizeOnDrop`.
    pub(crate) fn new(origin: String, username: String, password: String) -> Self {
        Self {
            origin,
            username,
            password,
        }
    }
    /// Origen exacto del marco principal.
    pub fn origin(&self) -> &str {
        &self.origin
    }
    /// Usuario escrito (vacío si la página no tiene campo de usuario).
    pub fn username(&self) -> &str {
        &self.username
    }
    /// Contraseña escrita.
    pub fn password(&self) -> &str {
        &self.password
    }
}

impl fmt::Debug for CapturedLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CapturedLogin { .. }")
    }
}

// ---------------------------------------------------------------------------------------------
// Guiones (solo DOM; ningún valor ni secreto en ellos)
// ---------------------------------------------------------------------------------------------

/// Nombre del mundo aislado y del grupo de objetos de las llamadas.
const WORLD_NAME: &str = "tn-gestor";

/// Función `vis(e)` del DOM: «visible» pide opacidad suficiente, texto no transparente y que en
/// el centro del campo lo que se ve sea el propio campo (`elementFromPoint`, G11B-07). Un trozo
/// de guion compartido por la detección y el vigilante (`watch.rs`).
macro_rules! vis_js {
    () => {
        "function vis(e){\
if(!e||!e.isConnected||e.disabled||e.readOnly)return false;\
var r=e.getBoundingClientRect();\
if(r.width<10||r.height<10)return false;\
var d=document.documentElement;\
var sx=window.scrollX,sy=window.scrollY;\
if(r.right+sx<=0||r.bottom+sy<=0)return false;\
if(r.left+sx>=Math.max(d.scrollWidth,window.innerWidth))return false;\
if(r.top+sy>=Math.max(d.scrollHeight,window.innerHeight))return false;\
if(getComputedStyle(e).visibility!=='visible')return false;\
var o=1;\
for(var n=e;n&&n.nodeType===1;n=n.parentElement){\
var s=getComputedStyle(n);\
if(s.display==='none'||n.inert||n.getAttribute('aria-hidden')==='true')return false;\
o*=parseFloat(s.opacity);}\
if(o<=0.3)return false;var cs=getComputedStyle(e).color;if(cs==='transparent'||/rgba[(].*,[ ]*0[)]$/.test(cs))return false;var cx=r.left+r.width/2,cy=r.top+r.height/2;if(cx>=0&&cy>=0&&cx<window.innerWidth&&cy<window.innerHeight&&document.elementFromPoint(cx,cy)!==e)return false;return true;}"
    };
}

/// Función `isId(e)`: campo de usuario o correo (sin mirar su valor): `text`, `email` o `tel`
/// con `type=email`, `autocomplete=username|email` o nombre/id de usuario.
macro_rules! id_js {
    () => {
        "function isId(e){var t=(e.getAttribute('type')||'text').toLowerCase();\
if(['text','email','tel'].indexOf(t)<0)return false;\
var a=(e.getAttribute('autocomplete')||'').toLowerCase().split(' ');\
if(t==='email'||a.indexOf('username')>=0||a.indexOf('email')>=0)return true;\
return /user|usuario|e-?mail|correo|login|identifier|account|cuenta/i.test((e.getAttribute('name')||'')+' '+(e.id||''));}"
    };
}

/// Función `isOtp(e)`: campo de código de un solo uso (sin mirar su valor).
macro_rules! otp_js {
    () => {
        "function isOtp(e){var t=(e.getAttribute('type')||'text').toLowerCase();\
if(['text','tel','number','password'].indexOf(t)<0)return false;\
if((e.getAttribute('autocomplete')||'').toLowerCase().split(' ').indexOf('one-time-code')>=0)return true;\
var m=parseInt(e.getAttribute('maxlength')||'0',10);\
return e.getAttribute('inputmode')==='numeric'&&m>=4&&m<=8&&/code|otp|totp|2fa|c[oó]digo/i.test((e.getAttribute('name')||'')+' '+(e.id||''));}"
    };
}

pub(crate) use id_js;
pub(crate) use otp_js;
pub(crate) use vis_js;

/// Detecta el campo de contraseña visible y el de usuario asociado, los deja en
/// `globalThis.__tnCampos` (del mundo aislado, invisible a la página) y devuelve solo metadatos
/// y el origen REAL del documento (`self.origin`, `null` si es opaco, G11B-01). Informa también
/// si hay campo de identificador (solo sin contraseña visible) y de código de un solo uso (G12).
const DETECT_SCRIPT: &str = concat!(
    "(function(){",
    vis_js!(),
    id_js!(),
    otp_js!(),
    "var all=[].slice.call(document.querySelectorAll('input'));\
var otp=all.some(function(e){return isOtp(e)&&vis(e)});\
var pws=[].filter.call(document.querySelectorAll('input[type=password]'),vis);\
if(!pws.length){var idf=all.some(function(e){return isId(e)&&vis(e)});\
return{pw:false,user:false,pwCount:0,id:idf,otp:otp,o:self.origin};}\
var pw=pws[0],user=null;\
var scope=pw.form?[].slice.call(pw.form.elements):all;\
for(var i=0;i<scope.length;i++){var e=scope[i];if(e===pw)break;\
if(e.tagName==='INPUT'&&['text','email','tel'].indexOf(e.type)>=0&&vis(e))user=e;}\
globalThis.__tnCampos={pw:pw,user:user};\
return{pw:true,user:!!user,pwCount:pws.length,id:false,otp:otp,o:self.origin};})()"
);

/// Detecta el primer campo visible de código de un solo uso y lo deja en
/// `globalThis.__tnCampos.pw` (así comparte el encadenado del rellenado de contraseñas).
/// Responde con la misma forma que `DETECT_SCRIPT`: `pw` significa «encontrado».
const OTP_DETECT_SCRIPT: &str = concat!(
    "(function(){",
    vis_js!(),
    otp_js!(),
    "var l=[].slice.call(document.querySelectorAll('input')).filter(function(e){return isOtp(e)&&vis(e)});\
if(!l.length)return{pw:false,user:false,pwCount:0,o:self.origin};\
globalThis.__tnCampos={pw:l[0],user:null};\
return{pw:true,user:false,pwCount:l.length,o:self.origin};})()"
);

/// Detecta el primer campo visible de usuario o correo y lo deja en `globalThis.__tnCampos.pw`,
/// con la misma forma de respuesta que los otros dos (primer paso de un acceso en dos pasos).
const ID_DETECT_SCRIPT: &str = concat!(
    "(function(){",
    vis_js!(),
    id_js!(),
    "var l=[].slice.call(document.querySelectorAll('input')).filter(function(e){return isId(e)&&vis(e)});\
if(!l.length)return{pw:false,user:false,pwCount:0,o:self.origin};\
globalThis.__tnCampos={pw:l[0],user:null};\
return{pw:true,user:false,pwCount:l.length,o:self.origin};})()"
);

/// Lee los valores de los campos detectados (solo en G9, al guardar).
const READ_SCRIPT: &str = "(function(){var c=globalThis.__tnCampos;\
return{p:c.pw.value,u:c.user?c.user.value:null};})()";

/// Borra lo que el guion dejó en el mundo aislado.
const CLEAN_SCRIPT: &str = "delete globalThis.__tnCampos";

/// Escribe el valor recibido como argumento en el campo (`this`), que debe seguir conectado al
/// documento principal y ser un `input` editable. Usa el setter nativo del prototipo del mundo
/// aislado (la página no puede cambiarlo) y avisa con `input` y `change`. Devuelve si escribió.
/// Sin foco: el campo es el objeto elegido, no «lo que tenga el foco» (G11-01). El segundo
/// argumento es el origen esperado: se compara con el origen REAL del documento justo antes de
/// escribir, así un documento apartado con `sandbox` (origen opaco) no recibe nada (G11B-01).
const WRITE_FUNCTION: &str = concat!(
    "function(v,o){",
    "if(self.origin!==o||this.tagName!=='INPUT'||!this.isConnected||this.ownerDocument!==document",
    "||window.top!==window||this.disabled||this.readOnly)return false;",
    "Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(this,v);",
    "this.dispatchEvent(new Event('input',{bubbles:true}));",
    "this.dispatchEvent(new Event('change',{bubbles:true}));",
    "return true}"
);

// ---------------------------------------------------------------------------------------------
// Origen
// ---------------------------------------------------------------------------------------------

/// Los orígenes se comparan byte a byte: subdominio, otro puerto, `http`, mayúsculas o punto
/// final son otro origen. Un origen esperado vacío no coincide con nada.
pub(crate) fn origins_match(expected: &str, actual: &str) -> bool {
    !expected.is_empty() && expected.as_bytes() == actual.as_bytes()
}

/// `esquema://host[:puerto]` de `http` o `https`, sin ruta ni usuario: `(es_https, host)`.
fn web_origin_parts(origin: &str) -> Option<(bool, &str)> {
    let (https, rest) = if let Some(rest) = origin.strip_prefix("https://") {
        (true, rest)
    } else {
        (false, origin.strip_prefix("http://")?)
    };
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (rest, None),
    };
    let host_ok = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let port_ok =
        port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
    (host_ok && port_ok).then_some((https, host))
}

/// El origen es una dirección web bien formada (`http` o `https`).
pub(crate) fn is_web_origin(origin: &str) -> bool {
    web_origin_parts(origin).is_some()
}

/// Apto para el gestor: `https`, o `http` solo en `localhost` y `127.0.0.1` (exactos, para
/// laboratorios: la bóveda no los acepta) y en equipos de la red local (decisión del dueño,
/// 2026-12-01; misma regla que `tn_vault::es_red_local`, y la interfaz avisa que va sin cifrar).
pub(crate) fn is_secure_origin(origin: &str) -> bool {
    match web_origin_parts(origin) {
        Some((true, _)) => true,
        Some((false, host)) => {
            host == "localhost" || host == "127.0.0.1" || is_local_network_host(host)
        }
        None => false,
    }
}

/// Equipo de la red local: IPv4 privada en decimal, nombre de una sola etiqueta que empieza por
/// letra (nunca `localhost`) o dominio reservado para redes propias.
pub fn is_local_network_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let valid = |label: &&str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if host.len() > 253 || !labels.iter().all(valid) {
        return false;
    }
    if let [a, b, c, d] = labels.as_slice() {
        let octet = |t: &str| {
            let plain = t.len() <= 3 && t.bytes().all(|x| x.is_ascii_digit());
            let canonical = t == "0" || !t.starts_with('0');
            (plain && canonical).then(|| t.parse::<u8>().ok()).flatten()
        };
        if let (Some(a), Some(b), Some(_), Some(_)) = (octet(a), octet(b), octet(c), octet(d)) {
            return matches!((a, b), (10, _) | (172, 16..=31) | (192, 168));
        }
    }
    if let [only] = labels.as_slice() {
        return *only != "localhost" && only.starts_with(|c: char| c.is_ascii_lowercase());
    }
    [".local", ".lan", ".internal", ".home.arpa"]
        .iter()
        .any(|end| host.ends_with(end))
}

/// Host (en minúsculas) de una dirección `http` o `https` completa, sin usuario ni puerto.
pub(crate) fn host_of_uri(uri: &str) -> Option<String> {
    let rest = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))?;
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host_port.split_once(':').map_or(host_port, |(h, _)| h);
    let valid = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    valid.then(|| host.to_ascii_lowercase())
}

/// ¿El host del origen está entre los que la vista registró con error de certificado? Un sitio
/// así no se rellena aunque la persona haya aceptado continuar (G11-04).
pub(crate) fn cert_blocked(bad_hosts: &[String], origin: &str) -> bool {
    web_origin_parts(origin)
        .is_some_and(|(_, host)| bad_hosts.iter().any(|h| h.eq_ignore_ascii_case(host)))
}

// ---------------------------------------------------------------------------------------------
// JSON mínimo
// ---------------------------------------------------------------------------------------------

/// Valor JSON. Solo lo necesario para leer respuestas del protocolo; el orden de las claves no
/// importa (CDP las manda en orden alfabético).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub(crate) fn path(&self, keys: &[&str]) -> Option<&Json> {
        keys.iter().try_fold(self, |node, key| node.get(key))
    }
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Num(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Some(*n as i64),
            _ => None,
        }
    }
    /// Borra todas las cadenas del árbol (respuestas que pueden traer secretos).
    pub(crate) fn zeroize_strings(&mut self) {
        match self {
            Json::Str(s) => s.zeroize(),
            Json::Arr(items) => items.iter_mut().for_each(Json::zeroize_strings),
            Json::Obj(fields) => fields.iter_mut().for_each(|(k, v)| {
                k.zeroize();
                v.zeroize_strings();
            }),
            _ => {}
        }
    }
}

const MAX_DEPTH: usize = 32;

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }
    fn eat(&mut self, byte: u8) -> Option<()> {
        (self.bytes.get(self.pos) == Some(&byte)).then(|| self.pos += 1)
    }
    fn literal(&mut self, word: &str) -> Option<()> {
        self.bytes
            .get(self.pos..)?
            .starts_with(word.as_bytes())
            .then(|| self.pos += word.len())
    }
    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.skip_ws();
        match *self.bytes.get(self.pos)? {
            b'{' => {
                let mut fields = Vec::new();
                let done = self.object(depth, &mut fields);
                wiped_unless(done, Json::Obj(fields))
            }
            b'[' => {
                let mut items = Vec::new();
                let done = self.array(depth, &mut items);
                wiped_unless(done, Json::Arr(items))
            }
            b'"' => self.string().map(Json::Str),
            b't' => self.literal("true").map(|()| Json::Bool(true)),
            b'f' => self.literal("false").map(|()| Json::Bool(false)),
            b'n' => self.literal("null").map(|()| Json::Null),
            _ => self.number(),
        }
    }
    /// Lo que lleva hasta el error queda en `fields`: quien llama lo borra (G12-09).
    fn object(&mut self, depth: usize, fields: &mut Vec<(String, Json)>) -> Option<()> {
        self.pos += 1;
        self.skip_ws();
        if self.eat(b'}').is_some() {
            return Some(());
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.eat(b':')?;
            fields.push((key, self.value(depth + 1)?));
            self.skip_ws();
            if self.eat(b',').is_some() {
                continue;
            }
            return self.eat(b'}');
        }
    }
    fn array(&mut self, depth: usize, items: &mut Vec<Json>) -> Option<()> {
        self.pos += 1;
        self.skip_ws();
        if self.eat(b']').is_some() {
            return Some(());
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            if self.eat(b',').is_some() {
                continue;
            }
            return self.eat(b']');
        }
    }
    fn number(&mut self) -> Option<Json> {
        let start = self.pos;
        while matches!(
            self.bytes.get(self.pos),
            Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
        ) {
            self.pos += 1;
        }
        self.text.get(start..self.pos)?.parse().ok().map(Json::Num)
    }
    fn hex4(&mut self) -> Option<u32> {
        let digits = self.text.get(self.pos..self.pos + 4)?;
        let value = u32::from_str_radix(digits, 16).ok()?;
        self.pos += 4;
        Some(value)
    }
    /// Fin (exclusive) del contenido de la cadena que empieza en `self.pos`, sin decodificar.
    fn string_end(&self) -> Option<usize> {
        let mut i = self.pos;
        loop {
            match *self.bytes.get(i)? {
                b'"' => return Some(i),
                b'\\' => i += 2,
                _ => i += 1,
            }
        }
    }
    fn string(&mut self) -> Option<String> {
        self.eat(b'"')?;
        // Capacidad exacta de antemano: lo decodificado nunca es más largo que lo escrito, así
        // que la cadena no crece y no deja copias parciales sin borrar (G11-17). Si el resto no
        // se puede leer, lo decodificado se borra al soltarse (G12-09).
        let mut out = Zeroizing::new(String::with_capacity(
            self.string_end()?.saturating_sub(self.pos),
        ));
        loop {
            let ch = self.text.get(self.pos..)?.chars().next()?;
            self.pos += ch.len_utf8();
            match ch {
                '"' => return Some(std::mem::take(&mut *out)),
                '\\' => {
                    let esc = self.text.get(self.pos..)?.chars().next()?;
                    self.pos += esc.len_utf8();
                    match esc {
                        '"' | '\\' | '/' => out.push(esc),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let high = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&high) {
                                self.literal("\\u")?;
                                let low = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return None;
                                }
                                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
                            } else {
                                high
                            };
                            out.push(char::from_u32(code)?);
                        }
                        _ => return None,
                    }
                }
                c if (c as u32) < 0x20 => return None,
                c => out.push(c),
            }
        }
    }
}

/// `json` si se leyó entero; si no, se borran sus cadenas antes de soltarlo.
fn wiped_unless(done: Option<()>, mut json: Json) -> Option<Json> {
    if done.is_none() {
        json.zeroize_strings();
    }
    done.map(|()| json)
}

/// Analiza un JSON completo; `None` si está roto o sobra texto.
pub(crate) fn parse_json(text: &str) -> Option<Json> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        text,
        pos: 0,
    };
    let value = parser.value(0)?;
    parser.skip_ws();
    wiped_unless((parser.pos == text.len()).then_some(()), value)
}

/// Agrega `text` a `out` como cadena JSON entre comillas.
pub(crate) fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

// ---------------------------------------------------------------------------------------------
// Análisis de respuestas de CDP
// ---------------------------------------------------------------------------------------------

/// Identificador del protocolo reenviable dentro de un JSON sin escapar: letras y cifras ASCII.
pub(crate) fn valid_token(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `objectId` del motor: cifras, letras, `.`, `-`, `_` o `:`. Cualquier otro carácter se
/// rechaza (nada que pueda romper un JSON ni colarse como otro parámetro).
pub(crate) fn valid_object_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':'))
}

/// Marco principal del árbol de marcos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MainFrame {
    pub(crate) id: String,
    pub(crate) loader_id: String,
    pub(crate) origin: String,
}

/// Marco principal de la respuesta de `Page.getFrameTree`: es `frameTree.frame`. Los marcos
/// hijos (`childFrames`) se ignoran por completo.
pub(crate) fn main_frame(tree: &Json) -> Option<MainFrame> {
    let frame = tree.path(&["frameTree", "frame"])?;
    let id = frame.get("id")?.as_str()?;
    let loader_id = frame.get("loaderId")?.as_str()?;
    let origin = frame.get("securityOrigin")?.as_str()?;
    if !valid_token(id) || !valid_token(loader_id) || origin.chars().any(char::is_control) {
        return None;
    }
    Some(MainFrame {
        id: id.to_owned(),
        loader_id: loader_id.to_owned(),
        origin: origin.to_owned(),
    })
}

/// `executionContextId` de `Page.createIsolatedWorld`.
pub(crate) fn context_id(response: &Json) -> Option<i64> {
    response
        .get("executionContextId")?
        .as_i64()
        .filter(|id| *id > 0)
}

/// Valor devuelto por `Runtime.evaluate` con `returnByValue`; `None` si hubo excepción.
pub(crate) fn eval_value(response: &Json) -> Option<&Json> {
    if response.get("exceptionDetails").is_some() {
        return None;
    }
    response.path(&["result", "value"])
}

/// `objectId` devuelto por `Runtime.evaluate` sin `returnByValue`, ya validado.
pub(crate) fn eval_object_id(response: &Json) -> Option<String> {
    if response.get("exceptionDetails").is_some() {
        return None;
    }
    let id = response.path(&["result", "objectId"])?.as_str()?;
    valid_object_id(id).then(|| id.to_owned())
}

/// Metadatos del guion de detección: `(contraseña, usuario, cantidad de contraseñas)`.
pub(crate) fn detect_result(response: &Json) -> Option<(bool, bool, u32)> {
    let value = eval_value(response)?;
    let pw = value.get("pw")?.as_bool()?;
    let user = value.get("user")?.as_bool()?;
    let count = u32::try_from(value.get("pwCount")?.as_i64()?).ok()?;
    Some((pw, user, count))
}

/// Campos extra del guion de detección: `(identificador, código de un solo uso)`. Ausentes o
/// de otro tipo cuentan como falso.
pub(crate) fn detect_extra(response: &Json) -> (bool, bool) {
    let Some(value) = eval_value(response) else {
        return (false, false);
    };
    let flag = |key: &str| value.get(key).and_then(Json::as_bool).unwrap_or(false);
    (flag("id"), flag("otp"))
}

/// Origen real del documento que informó el guion de detección (`self.origin`).
pub(crate) fn detect_origin(response: &Json) -> Option<&str> {
    eval_value(response)?.get("o")?.as_str()
}

/// ¿El origen real del documento coincide con el del árbol de marcos? El árbol sale de la
/// dirección; el documento sabe su origen verdadero. Uno opaco (`null`, por `sandbox`) o
/// distinto nunca coincide (G11B-01).
pub(crate) fn document_origin_ok(tree_origin: &str, document_origin: &str) -> bool {
    is_web_origin(document_origin) && origins_match(tree_origin, document_origin)
}

/// Contraseña y usuario (si hay) del guion de lectura, ya en cadenas que se borran al soltar.
fn read_result(response: &Json) -> Option<(Zeroizing<String>, Zeroizing<String>)> {
    let value = eval_value(response)?;
    let password = Zeroizing::new(value.get("p")?.as_str()?.to_owned());
    let username = match value.get("u")? {
        Json::Null => String::new(),
        Json::Str(s) => s.clone(),
        _ => return None,
    };
    Some((password, Zeroizing::new(username)))
}

/// Parámetros de `Runtime.evaluate` para un guion fijo en un contexto.
pub(crate) fn evaluate_params(script: &str, context: i64, by_value: bool) -> String {
    let mut out = String::from("{\"expression\":");
    push_json_string(&mut out, script);
    out.push_str(&format!(
        ",\"contextId\":{context},\"returnByValue\":{by_value},\"objectGroup\":\"{WORLD_NAME}\"}}"
    ));
    out
}

/// Largo en bytes de `text` como cadena JSON entre comillas (lo que agrega `push_json_string`).
fn json_string_len(text: &str) -> usize {
    2 + text
        .chars()
        .map(|ch| match ch {
            '"' | '\\' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf8(),
        })
        .sum::<usize>()
}

/// `true` si la respuesta de `Runtime.callFunctionOn` de escritura dice que escribió.
pub(crate) fn write_result(response: &Json) -> bool {
    eval_value(response).and_then(Json::as_bool) == Some(true)
}

/// Parámetros de `Runtime.callFunctionOn` que escriben `text` en el campo `object_id`. El
/// resultado lleva el secreto y se borra al soltarlo; la capacidad se calcula con el largo ya
/// escapado para que el búfer no crezca (cada crecimiento dejaría una copia parcial sin borrar).
fn write_params(object_id: &str, text: &str, origin: &str) -> Zeroizing<String> {
    const HEAD: &str = "{\"objectId\":\"";
    const MID: &str = "\",\"functionDeclaration\":";
    const ARGS: &str = ",\"arguments\":[{\"value\":";
    const SECOND: &str = "},{\"value\":";
    const TAIL: &str = "}],\"returnByValue\":true,\"silent\":true}";
    let capacity = HEAD.len()
        + object_id.len()
        + MID.len()
        + json_string_len(WRITE_FUNCTION)
        + ARGS.len()
        + json_string_len(text)
        + SECOND.len()
        + json_string_len(origin)
        + TAIL.len();
    let mut out = Zeroizing::new(String::with_capacity(capacity));
    out.push_str(HEAD);
    out.push_str(object_id);
    out.push_str(MID);
    push_json_string(&mut out, WRITE_FUNCTION);
    out.push_str(ARGS);
    push_json_string(&mut out, text);
    out.push_str(SECOND);
    push_json_string(&mut out, origin);
    out.push_str(TAIL);
    out
}

// ---------------------------------------------------------------------------------------------
// Encadenado de llamadas
// ---------------------------------------------------------------------------------------------

/// Una operación en curso en una vista. Marca la vista como ocupada hasta soltarla.
struct Flow {
    core: ICoreWebView2,
    shared: Rc<Shared>,
    held: Cell<bool>,
}

impl Flow {
    fn begin(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<Rc<Flow>, FillError> {
        if shared.fill_busy.replace(true) {
            return Err(FillError::Busy);
        }
        Ok(Rc::new(Flow {
            core: core.clone(),
            shared: shared.clone(),
            held: Cell::new(true),
        }))
    }
    fn release(&self) {
        if self.held.replace(false) {
            self.shared.fill_busy.set(false);
        }
    }
}

impl Drop for Flow {
    fn drop(&mut self) {
        self.release();
    }
}

/// Llama un método de CDP y entrega la respuesta ya analizada. Un fallo al lanzar la llamada o
/// en la respuesta llega a `next` como `Engine(code)`. La respuesta en texto se borra.
fn call(
    flow: &Rc<Flow>,
    method: &str,
    params: &str,
    code: &'static str,
    next: impl FnOnce(Result<Json, FillError>) + 'static,
) {
    let slot = Rc::new(RefCell::new(Some(next)));
    let slot_in = slot.clone();
    let started = devtools_call(&flow.core, method, params, move |response| {
        let taken = slot_in.borrow_mut().take();
        let Some(next) = taken else { return };
        next(match response {
            Ok(mut text) => {
                let parsed = parse_json(&text);
                text.zeroize();
                parsed.ok_or(FillError::Engine("respuesta"))
            }
            Err(_) => Err(FillError::Engine(code)),
        });
    });
    if started.is_err() {
        let taken = slot.borrow_mut().take();
        if let Some(next) = taken {
            next(Err(FillError::Engine(code)));
        }
    }
}

/// Lo que entrega la inspección del marco principal.
struct Prepared {
    loader_id: String,
    origin: String,
    /// Contexto del mundo aislado; 0 si no se creó (origen que no es web).
    context_id: i64,
    form: LoginForm,
}

/// Reglas de una inspección.
struct Rules {
    /// Origen que debe coincidir byte a byte; `None` en la búsqueda y en leer para guardar.
    expected: Option<String>,
    require_secure: bool,
    /// Sin campo de contraseña visible es `NoFields` (en la búsqueda solo se informa).
    need_fields: bool,
    /// Qué campo se busca: contraseña (y usuario) o código de un solo uso.
    mode: Mode,
}

/// Qué detecta una inspección.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Password,
    OneTimeCode,
    Identifier,
}

/// Suelta lo que el guion dejó en el mundo aislado. Sin esperar respuesta.
fn cleanup(flow: &Rc<Flow>, context: i64) {
    if context <= 0 {
        return;
    }
    call(
        flow,
        "Runtime.evaluate",
        &evaluate_params(CLEAN_SCRIPT, context, true),
        "limpieza",
        |_| {},
    );
    call(
        flow,
        "Runtime.releaseObjectGroup",
        &format!("{{\"objectGroup\":\"{WORLD_NAME}\"}}"),
        "limpieza",
        |_| {},
    );
}

/// Árbol de marcos, mundo aislado nuevo en el marco principal y detección de campos.
fn inspect(
    flow: &Rc<Flow>,
    rules: Rules,
    next: impl FnOnce(Result<Prepared, FillError>) + 'static,
) {
    let flow_in = flow.clone();
    call(flow, "Page.getFrameTree", "{}", "arbol", move |tree| {
        let main = match tree.and_then(|t| main_frame(&t).ok_or(FillError::Engine("arbol"))) {
            Ok(main) => main,
            Err(err) => return next(Err(err)),
        };
        // El origen se juzga ANTES de tocar la página: nada de guiones en un origen ajeno.
        if let Some(expected) = &rules.expected
            && !origins_match(expected, &main.origin)
        {
            return next(Err(FillError::OriginMismatch));
        }
        // Un error de certificado registrado para este sitio lo vuelve inseguro (G11-04), aunque
        // la persona haya aceptado continuar.
        let secure =
            is_secure_origin(&main.origin) && !crate::cert::blocked(&flow_in.shared, &main.origin);
        if rules.require_secure && !secure {
            return next(Err(FillError::Insecure));
        }
        let mut form = LoginForm {
            origin: main.origin.clone(),
            secure,
            has_password_field: false,
            has_username_field: false,
            password_field_count: 0,
            has_identifier_field: false,
            has_one_time_code_field: false,
        };
        let mut prepared = Prepared {
            loader_id: main.loader_id.clone(),
            origin: main.origin.clone(),
            context_id: 0,
            form: form.clone(),
        };
        if !is_web_origin(&main.origin) {
            return next(if rules.need_fields {
                Err(FillError::NoFields)
            } else {
                Ok(prepared)
            });
        }
        let params = format!(
            "{{\"frameId\":\"{}\",\"worldName\":\"{WORLD_NAME}\",\"grantUniveralAccess\":false}}",
            main.id
        );
        let flow_world = flow_in.clone();
        let main_origin = main.origin.clone();
        let script = match rules.mode {
            Mode::Password => DETECT_SCRIPT,
            Mode::OneTimeCode => OTP_DETECT_SCRIPT,
            Mode::Identifier => ID_DETECT_SCRIPT,
        };
        call(
            &flow_in,
            "Page.createIsolatedWorld",
            &params,
            "mundo",
            move |world| {
                let made = world.and_then(|w| context_id(&w).ok_or(FillError::Engine("mundo")));
                let context = match made {
                    Ok(context) => context,
                    Err(err) => return next(Err(err)),
                };
                prepared.context_id = context;
                let flow_detect = flow_world.clone();
                call(
                    &flow_world,
                    "Runtime.evaluate",
                    &evaluate_params(script, context, true),
                    "guion",
                    move |detected| {
                        let found = detected.and_then(|d| {
                            let fields = detect_result(&d).ok_or(FillError::Engine("guion"))?;
                            let extra = detect_extra(&d);
                            let origin = detect_origin(&d).ok_or(FillError::Engine("guion"))?;
                            // El origen REAL del documento debe ser el del árbol (G11B-01).
                            if !document_origin_ok(&main_origin, origin) {
                                return Err(FillError::OriginMismatch);
                            }
                            Ok((fields, extra))
                        });
                        let ((pw, user, count), (identifier, code)) = match found {
                            Ok(found) => found,
                            Err(err) => {
                                cleanup(&flow_detect, context);
                                return next(Err(err));
                            }
                        };
                        form.has_password_field = pw;
                        form.has_username_field = user;
                        form.password_field_count = count;
                        form.has_identifier_field = identifier;
                        form.has_one_time_code_field = code;
                        prepared.form = form;
                        if !pw && rules.need_fields {
                            cleanup(&flow_detect, context);
                            return next(Err(FillError::NoFields));
                        }
                        next(Ok(prepared));
                    },
                );
            },
        );
    });
}

/// Vuelve a pedir el árbol de marcos: el marco principal debe seguir siendo el mismo documento
/// y el mismo origen que cuando se inspeccionó (una navegación en medio invalida lo hecho).
fn recheck(
    flow: &Rc<Flow>,
    prepared: &Prepared,
    next: impl FnOnce(Result<(), FillError>) + 'static,
) {
    recheck_doc(flow, doc_of(prepared), next);
}

/// Documento que se inspeccionó: origen y `loaderId` del marco principal.
type Doc = (String, String);

fn doc_of(prepared: &Prepared) -> Doc {
    (prepared.origin.clone(), prepared.loader_id.clone())
}

fn recheck_doc(flow: &Rc<Flow>, doc: Doc, next: impl FnOnce(Result<(), FillError>) + 'static) {
    let (origin, loader) = doc;
    call(flow, "Page.getFrameTree", "{}", "arbol", move |tree| {
        let main = match tree.and_then(|t| main_frame(&t).ok_or(FillError::Engine("arbol"))) {
            Ok(main) => main,
            Err(err) => return next(Err(err)),
        };
        next(if !origins_match(&origin, &main.origin) {
            Err(FillError::OriginMismatch)
        } else if main.loader_id != loader {
            Err(FillError::Engine("navegacion"))
        } else {
            Ok(())
        });
    });
}

/// `objectId` del campo `globalThis.__tnCampos.<field>` en el mundo aislado.
fn field_object(
    flow: &Rc<Flow>,
    context: i64,
    field: &str,
    next: impl FnOnce(Result<String, FillError>) + 'static,
) {
    let script = format!("globalThis.__tnCampos.{field}");
    call(
        flow,
        "Runtime.evaluate",
        &evaluate_params(&script, context, false),
        "campo",
        move |response| {
            next(response.and_then(|r| eval_object_id(&r).ok_or(FillError::Engine("campo"))));
        },
    );
}

/// Cierra la operación: suelta la vista, deja el registro (sin datos) y entrega el resultado.
fn finish<T>(
    flow: &Rc<Flow>,
    what: &str,
    done: impl FnOnce(Result<T, FillError>),
    result: Result<T, FillError>,
) {
    flow.release();
    match &result {
        Ok(_) => log::info!("{what} hecho"),
        Err(err) => log::info!("{what} rechazado ({})", err.reason()),
    }
    done(result);
}

/// Un campo por escribir: su `objectId` y el texto.
type Step = (String, Zeroizing<String>);

/// Escribe cada campo de `steps` en orden (sobre el objeto exacto, sin foco) y, al final, vuelve
/// a comprobar documento y origen y limpia.
fn write_all<D>(flow: &Rc<Flow>, context: i64, doc: Doc, mut steps: VecDeque<Step>, done: D)
where
    D: FnOnce(Result<(), FillError>) + 'static,
{
    let Some((object_id, text)) = steps.pop_front() else {
        // Después de escribir: mismo documento y mismo origen (G11-01, punto 3). Si cambió,
        // la persona debe saberlo.
        let flow_end = flow.clone();
        return recheck_doc(flow, doc, move |same| {
            cleanup(&flow_end, context);
            let result = same.map_err(|_| FillError::ChangedAfterWrite);
            finish(&flow_end, "rellenado", done, result);
        });
    };
    let params = write_params(&object_id, &text, &doc.0);
    drop(text);
    let flow_next = flow.clone();
    call(
        flow,
        "Runtime.callFunctionOn",
        &params,
        "escritura",
        move |written| {
            let result = written.and_then(|r| {
                write_result(&r)
                    .then_some(())
                    .ok_or(FillError::Engine("campo"))
            });
            match result {
                Ok(()) => write_all(&flow_next, context, doc, steps, done),
                Err(err) => {
                    cleanup(&flow_next, context);
                    finish(&flow_next, "rellenado", done, Err(err));
                }
            }
        },
    );
}

/// Comprueba otra vez el origen y escribe los campos (usuario primero, si hay).
fn recheck_and_write<D>(
    flow: &Rc<Flow>,
    prepared: &Prepared,
    user: Option<Step>,
    password: Step,
    done: D,
) where
    D: FnOnce(Result<(), FillError>) + 'static,
{
    let context = prepared.context_id;
    let doc = doc_of(prepared);
    let mut steps = VecDeque::new();
    steps.extend(user);
    steps.push_back(password);
    let flow_write = flow.clone();
    recheck(flow, prepared, move |same| match same {
        Ok(()) => write_all(&flow_write, context, doc, steps, done),
        Err(err) => {
            cleanup(&flow_write, context);
            finish(&flow_write, "rellenado", done, Err(err));
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Operaciones (las envuelve `WebView`)
// ---------------------------------------------------------------------------------------------

pub(crate) fn find_login_fields(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    done: impl FnOnce(Result<LoginForm, FillError>) + 'static,
) {
    let flow = match Flow::begin(core, shared) {
        Ok(flow) => flow,
        Err(err) => return done(Err(err)),
    };
    let rules = Rules {
        expected: None,
        require_secure: false,
        need_fields: false,
        mode: Mode::Password,
    };
    let flow_in = flow.clone();
    inspect(&flow, rules, move |result| match result {
        Ok(prepared) => {
            cleanup(&flow_in, prepared.context_id);
            flow_in.release();
            done(Ok(prepared.form));
        }
        Err(err) => {
            flow_in.release();
            done(Err(err));
        }
    });
}

pub(crate) fn fill_login(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    expected_origin: &str,
    username: &str,
    password: &str,
    done: impl FnOnce(Result<(), FillError>) + 'static,
) {
    let flow = match Flow::begin(core, shared) {
        Ok(flow) => flow,
        Err(err) => {
            log::info!("rellenado rechazado ({})", err.reason());
            return done(Err(err));
        }
    };
    let username = Zeroizing::new(username.to_owned());
    let password = Zeroizing::new(password.to_owned());
    let rules = Rules {
        expected: Some(expected_origin.to_owned()),
        require_secure: true,
        need_fields: true,
        mode: Mode::Password,
    };
    let flow_in = flow.clone();
    inspect(&flow, rules, move |result| {
        let prepared = match result {
            Ok(prepared) => prepared,
            Err(err) => return finish(&flow_in, "rellenado", done, Err(err)),
        };
        let context = prepared.context_id;
        let want_user = prepared.form.has_username_field && !username.is_empty();
        let flow_pw = flow_in.clone();
        field_object(&flow_in, context, "pw", move |pw_id| {
            let pw_id = match pw_id {
                Ok(id) => id,
                Err(err) => {
                    cleanup(&flow_pw, context);
                    return finish(&flow_pw, "rellenado", done, Err(err));
                }
            };
            if !want_user {
                return recheck_and_write(&flow_pw, &prepared, None, (pw_id, password), done);
            }
            let flow_user = flow_pw.clone();
            field_object(&flow_pw, context, "user", move |user_id| match user_id {
                Ok(user_id) => recheck_and_write(
                    &flow_user,
                    &prepared,
                    Some((user_id, username)),
                    (pw_id, password),
                    done,
                ),
                Err(err) => {
                    cleanup(&flow_user, context);
                    finish(&flow_user, "rellenado", done, Err(err));
                }
            });
        });
    });
}

/// Código de un solo uso aceptable: de 1 a 16 caracteres ASCII, letras y cifras.
pub(crate) fn valid_one_time_code(code: &str) -> bool {
    (1..=16).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Escribe `code` en el campo de código de un solo uso del marco principal, con las mismas
/// garantías que `fill_login`: origen exacto y seguro, campo exacto por `objectId` desde el
/// mundo aislado, documento y origen vueltos a comprobar, sin foco.
pub(crate) fn fill_one_time_code(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    expected_origin: &str,
    code: &str,
    done: impl FnOnce(Result<(), FillError>) + 'static,
) {
    if !valid_one_time_code(code) {
        log::info!("rellenado de código rechazado (código no válido)");
        return done(Err(FillError::Engine("codigo")));
    }
    fill_single(
        core,
        shared,
        expected_origin,
        Zeroizing::new(code.to_owned()),
        (Mode::OneTimeCode, "rellenado de código"),
        done,
    );
}

/// Escribe `username` en el campo de usuario o correo del marco principal, con las mismas
/// garantías que `fill_login` (para el primer paso de un acceso en dos pasos).
pub(crate) fn fill_username(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    expected_origin: &str,
    username: &str,
    done: impl FnOnce(Result<(), FillError>) + 'static,
) {
    if username.is_empty() || username.len() > 1024 || username.chars().any(char::is_control) {
        log::info!("rellenado de usuario rechazado (usuario no válido)");
        return done(Err(FillError::Engine("usuario")));
    }
    fill_single(
        core,
        shared,
        expected_origin,
        Zeroizing::new(username.to_owned()),
        (Mode::Identifier, "rellenado de usuario"),
        done,
    );
}

/// Rellena un solo campo, el que detecta `mode`.
fn fill_single(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    expected_origin: &str,
    text: Zeroizing<String>,
    (mode, what): (Mode, &'static str),
    done: impl FnOnce(Result<(), FillError>) + 'static,
) {
    let flow = match Flow::begin(core, shared) {
        Ok(flow) => flow,
        Err(err) => {
            log::info!("{what} rechazado ({})", err.reason());
            return done(Err(err));
        }
    };
    let rules = Rules {
        expected: Some(expected_origin.to_owned()),
        require_secure: true,
        need_fields: true,
        mode,
    };
    let flow_in = flow.clone();
    inspect(&flow, rules, move |result| {
        let prepared = match result {
            Ok(prepared) => prepared,
            Err(err) => return finish(&flow_in, what, done, Err(err)),
        };
        let context = prepared.context_id;
        let flow_field = flow_in.clone();
        field_object(&flow_in, context, "pw", move |field| match field {
            Ok(id) => recheck_and_write(&flow_field, &prepared, None, (id, text), done),
            Err(err) => {
                cleanup(&flow_field, context);
                finish(&flow_field, what, done, Err(err));
            }
        });
    });
}

pub(crate) fn read_login_for_save(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    done: impl FnOnce(Result<CapturedLogin, FillError>) + 'static,
) {
    const WHAT: &str = "lectura para guardar";
    let flow = match Flow::begin(core, shared) {
        Ok(flow) => flow,
        Err(err) => {
            log::info!("{WHAT} rechazada ({})", err.reason());
            return done(Err(err));
        }
    };
    let rules = Rules {
        expected: None,
        require_secure: true,
        need_fields: true,
        mode: Mode::Password,
    };
    let flow_in = flow.clone();
    inspect(&flow, rules, move |result| {
        let prepared = match result {
            Ok(prepared) => prepared,
            Err(err) => return finish(&flow_in, WHAT, done, Err(err)),
        };
        let context = prepared.context_id;
        let flow_read = flow_in.clone();
        call(
            &flow_in,
            "Runtime.evaluate",
            &evaluate_params(READ_SCRIPT, context, true),
            "lectura",
            move |response| {
                let read = response.and_then(|mut json| {
                    let read = read_result(&json);
                    json.zeroize_strings();
                    read.ok_or(FillError::Engine("lectura"))
                });
                cleanup(&flow_read, context);
                let (password, username) = match read {
                    Ok(read) => read,
                    Err(err) => return finish(&flow_read, WHAT, done, Err(err)),
                };
                if password.is_empty() {
                    return finish(&flow_read, WHAT, done, Err(FillError::NoFields));
                }
                // La página no debe haber cambiado de documento ni de origen mientras se leía.
                let flow_end = flow_read.clone();
                let origin = prepared.origin.clone();
                recheck(&flow_read, &prepared, move |same| {
                    let result = same.map(|()| CapturedLogin {
                        origin,
                        username: username.to_string(),
                        password: password.to_string(),
                    });
                    finish(&flow_end, WHAT, done, result);
                });
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://acceso.ejemplo.com";

    #[test]
    fn origin_comparison_is_byte_exact() {
        assert!(origins_match(ORIGIN, ORIGIN));
        // Parecidos que NO son el mismo origen.
        assert!(!origins_match(ORIGIN, "https://sub.acceso.ejemplo.com"));
        assert!(!origins_match(ORIGIN, "https://ejemplo.com"));
        assert!(!origins_match(ORIGIN, "https://acceso.ejemplo.com:8443"));
        assert!(!origins_match(ORIGIN, "http://acceso.ejemplo.com"));
        assert!(!origins_match(ORIGIN, "https://ACCESO.ejemplo.com"));
        assert!(!origins_match(ORIGIN, "https://acceso.ejemplo.com."));
        assert!(!origins_match(ORIGIN, "https://acceso.ejemplo.com/"));
        assert!(!origins_match(
            ORIGIN,
            "https://acceso.ejemplo.com.evil.test"
        ));
        assert!(!origins_match(ORIGIN, ""));
        assert!(!origins_match("", ""));
    }

    #[test]
    fn secure_origins() {
        assert!(is_secure_origin("https://acceso.ejemplo.com"));
        assert!(is_secure_origin("https://acceso.ejemplo.com:8443"));
        assert!(is_secure_origin("http://localhost"));
        assert!(is_secure_origin("http://localhost:3000"));
        assert!(is_secure_origin("http://127.0.0.1:18441"));
        // Inseguros o mal formados.
        assert!(!is_secure_origin("http://acceso.ejemplo.com"));
        assert!(!is_secure_origin("http://localhost.evil.test"));
        assert!(!is_secure_origin("http://127.0.0.1.evil.test"));
        assert!(!is_secure_origin("http://localhost@evil.test"));
        assert!(!is_secure_origin("http://127.0.0.2"));
        // Red local sin cifrar: sí. Internet que se le parece: no.
        assert!(is_secure_origin("http://192.168.0.6:8092"));
        assert!(is_secure_origin("http://servidor"));
        assert!(!is_secure_origin("http://192.168.0.6.evil.test"));
        assert!(!is_secure_origin("http://172.32.0.1"));
        assert!(!is_secure_origin("http://servidor.local.evil.test"));
        assert!(!is_secure_origin("https://"));
        assert!(!is_secure_origin("https://host:"));
        assert!(!is_secure_origin("https://host:99x"));
        assert!(!is_secure_origin("https://host/ruta"));
        assert!(!is_secure_origin("ftp://localhost"));
        assert!(!is_secure_origin("://"));
        assert!(!is_secure_origin(""));
        assert!(is_web_origin("http://acceso.ejemplo.com"));
        assert!(!is_web_origin("about:blank"));
        assert!(!is_web_origin("://"));
    }

    /// Respuesta real de CDP: claves en orden alfabético, `childFrames` ANTES que `frame`.
    const TREE: &str = r#"{"frameTree":{"childFrames":[{"frame":{"crossOriginIsolatedContextType":"NotIsolated","domainAndRegistry":"","id":"HIJO0001","loaderId":"LOADERHIJO","mimeType":"text/html","parentId":"MARCO0001","secureContextType":"InsecureAncestor","securityOrigin":"http://127.0.0.1:18442","url":"http://127.0.0.1:18442/hijo.html"}}],"frame":{"id":"MARCO0001","loaderId":"LOADERMAIN","mimeType":"text/html","secureContextType":"SecureLocalhost","securityOrigin":"http://127.0.0.1:18441","url":"http://127.0.0.1:18441/pagina.html"}}}"#;

    #[test]
    fn frame_tree_main_frame_ignores_children_and_key_order() {
        let tree = parse_json(TREE).expect("json válido");
        let main = main_frame(&tree).expect("marco principal");
        assert_eq!(main.id, "MARCO0001");
        assert_eq!(main.loader_id, "LOADERMAIN");
        assert_eq!(main.origin, "http://127.0.0.1:18441");
    }

    #[test]
    fn frame_tree_rejects_odd_identifiers_and_missing_parts() {
        for json in [
            r#"{"frameTree":{"frame":{"id":"A\"B","loaderId":"L","securityOrigin":"http://a"}}}"#,
            r#"{"frameTree":{"frame":{"id":"A B","loaderId":"L","securityOrigin":"http://a"}}}"#,
            r#"{"frameTree":{"frame":{"id":"","loaderId":"L","securityOrigin":"http://a"}}}"#,
            r#"{"frameTree":{"frame":{"id":"A","loaderId":"L","securityOrigin":"http://a\nb"}}}"#,
            r#"{"frameTree":{"frame":{"id":"A","securityOrigin":"http://a"}}}"#,
            r#"{"frameTree":{}}"#,
            r#"{"childFrames":[]}"#,
            "[]",
        ] {
            let tree = parse_json(json).expect("json válido");
            assert_eq!(main_frame(&tree), None, "{json}");
        }
    }

    #[test]
    fn object_ids_with_odd_characters_are_rejected() {
        assert!(valid_object_id("-1234567890.1.2"));
        assert!(valid_object_id("6803219841.4.7"));
        assert!(valid_object_id("a_b:c-d.1"));
        for bad in [
            "",
            "1\",\"x\":\"y",
            "{\"injectedScriptId\":4,\"id\":1}",
            "1 2",
            "1\n2",
            "1\\2",
            "año",
            &"1".repeat(129),
        ] {
            assert!(!valid_object_id(bad), "{bad:?}");
        }
        let ok = parse_json(r#"{"result":{"type":"object","objectId":"-77.3.9"}}"#).unwrap();
        assert_eq!(eval_object_id(&ok).as_deref(), Some("-77.3.9"));
        let raro = parse_json(r#"{"result":{"objectId":"1\",\"2"}}"#).unwrap();
        assert_eq!(eval_object_id(&raro), None);
        let excepcion =
            parse_json(r#"{"exceptionDetails":{},"result":{"objectId":"1.2"}}"#).unwrap();
        assert_eq!(eval_object_id(&excepcion), None);
    }

    #[test]
    fn detect_result_reads_metadata_in_any_order() {
        let json = parse_json(
            r#"{"result":{"type":"object","value":{"pw":true,"pwCount":2,"user":false}}}"#,
        )
        .unwrap();
        assert_eq!(detect_result(&json), Some((true, false, 2)));
        let sin =
            parse_json(r#"{"result":{"value":{"pw":false,"pwCount":0,"user":false}}}"#).unwrap();
        assert_eq!(detect_result(&sin), Some((false, false, 0)));
        let falla = parse_json(r#"{"exceptionDetails":{"text":"x"},"result":{"value":{"pw":true,"pwCount":1,"user":true}}}"#)
            .unwrap();
        assert_eq!(detect_result(&falla), None);
        let raro =
            parse_json(r#"{"result":{"value":{"pw":"si","pwCount":1,"user":true}}}"#).unwrap();
        assert_eq!(detect_result(&raro), None);
    }

    #[test]
    fn context_id_must_be_positive_integer() {
        assert_eq!(
            context_id(&parse_json(r#"{"executionContextId":4}"#).unwrap()),
            Some(4)
        );
        assert_eq!(
            context_id(&parse_json(r#"{"executionContextId":0}"#).unwrap()),
            None
        );
        assert_eq!(
            context_id(&parse_json(r#"{"executionContextId":1.5}"#).unwrap()),
            None
        );
        assert_eq!(
            context_id(&parse_json(r#"{"executionContextId":"4"}"#).unwrap()),
            None
        );
        assert_eq!(context_id(&parse_json("{}").unwrap()), None);
    }

    #[test]
    fn read_result_takes_password_and_optional_user() {
        let json =
            parse_json(r#"{"result":{"value":{"p":"clave-\u00e1\"x","u":"ana@ejemplo.com"}}}"#)
                .unwrap();
        let (password, username) = read_result(&json).unwrap();
        assert_eq!(password.as_str(), "clave-á\"x");
        assert_eq!(username.as_str(), "ana@ejemplo.com");
        let sin_usuario = parse_json(r#"{"result":{"value":{"p":"k","u":null}}}"#).unwrap();
        let (password, username) = read_result(&sin_usuario).unwrap();
        assert_eq!((password.as_str(), username.as_str()), ("k", ""));
        let mal = parse_json(r#"{"result":{"value":{"p":1,"u":null}}}"#).unwrap();
        assert!(read_result(&mal).is_none());
    }

    #[test]
    fn json_parser_handles_escapes_and_rejects_garbage() {
        let json =
            parse_json(r#" {"a":"x\ny\u0041\ud83d\ude00","b":[1,-2.5e1,true,null,{}],"c":{}} "#)
                .unwrap();
        assert_eq!(json.get("a").and_then(Json::as_str), Some("x\nyA\u{1F600}"));
        assert!(matches!(json.get("b"), Some(Json::Arr(items)) if items.len() == 5));
        for bad in [
            "",
            "{",
            "{\"a\":}",
            "{\"a\":1,}",
            "[1,]",
            "{\"a\":1} x",
            "\"\\q\"",
            "\"\\ud83d\"",
            "tru",
            "\"a\u{1}\"",
            "{'a':1}",
            "nul",
        ] {
            assert!(parse_json(bad).is_none(), "{bad:?}");
        }
        // Profundidad limitada: no desborda la pila.
        let hondo = format!("{}{}", "[".repeat(200), "]".repeat(200));
        assert!(parse_json(&hondo).is_none());
    }

    #[test]
    fn write_params_escape_every_special_character_and_never_grow() {
        let secret = "a\"b\\c\nd\te\u{1}ñ\"\"\\\\";
        let params = write_params("1234.5-6", secret, ORIGIN);
        // La capacidad se calculó con el largo escapado: no hubo reasignación (G11-17).
        assert_eq!(params.capacity(), params.len());
        let json = parse_json(&params).expect("JSON válido");
        assert_eq!(
            json.get("objectId").and_then(Json::as_str),
            Some("1234.5-6")
        );
        assert_eq!(
            json.get("functionDeclaration").and_then(Json::as_str),
            Some(WRITE_FUNCTION)
        );
        let arg = match json.get("arguments") {
            Some(Json::Arr(items)) if items.len() == 2 => items,
            other => panic!("argumentos inesperados: {other:?}"),
        };
        assert_eq!(arg[0].get("value").and_then(Json::as_str), Some(secret));
        // El segundo argumento es el origen esperado (G11B-01).
        assert_eq!(arg[1].get("value").and_then(Json::as_str), Some(ORIGIN));
        assert_eq!(
            json.get("returnByValue").and_then(Json::as_bool),
            Some(true)
        );
    }

    #[test]
    fn write_function_targets_the_field_not_the_focus() {
        // G11-01: nada de foco ni de `insertText`; setter nativo y eventos; campo del documento.
        for banned in ["focus", "insertText", "execCommand", "activeElement"] {
            assert!(!WRITE_FUNCTION.contains(banned), "{banned}");
        }
        for needed in [
            "isConnected",
            "self.origin!==o",
            "ownerDocument!==document",
            "window.top!==window",
            "HTMLInputElement.prototype",
            "'input'",
            "'change'",
        ] {
            assert!(WRITE_FUNCTION.contains(needed), "{needed}");
        }
        assert!(!WRITE_FUNCTION.contains("addEventListener"));
        assert!(!WRITE_FUNCTION.contains("fetch("));
    }

    #[test]
    fn document_origin_must_equal_the_tree_origin_g11b_01() {
        // Igual y web: pasa.
        assert!(document_origin_ok(ORIGIN, ORIGIN));
        assert!(document_origin_ok(
            "http://127.0.0.1:18471",
            "http://127.0.0.1:18471"
        ));
        // Documento apartado con `sandbox`: el árbol dice el sitio, el documento dice `null`.
        assert!(!document_origin_ok(ORIGIN, "null"));
        assert!(!document_origin_ok(ORIGIN, ""));
        // Distinto, aunque sea parecido.
        assert!(!document_origin_ok(ORIGIN, "https://otro.ejemplo.com"));
        assert!(!document_origin_ok(ORIGIN, "http://acceso.ejemplo.com"));
        assert!(!document_origin_ok(
            ORIGIN,
            "https://acceso.ejemplo.com:8443"
        ));
        // Ni dos orígenes opacos se dan por buenos.
        assert!(!document_origin_ok("null", "null"));
        assert!(!document_origin_ok("", ""));
    }

    #[test]
    fn detect_origin_reads_the_real_document_origin() {
        let json =
            parse_json(r#"{"result":{"value":{"o":"null","pw":true,"pwCount":1,"user":false}}}"#)
                .unwrap();
        assert_eq!(detect_origin(&json), Some("null"));
        assert_eq!(detect_result(&json), Some((true, false, 1)));
        let sin =
            parse_json(r#"{"result":{"value":{"pw":true,"pwCount":1,"user":false}}}"#).unwrap();
        assert_eq!(detect_origin(&sin), None);
        let falla = parse_json(r#"{"exceptionDetails":{},"result":{"value":{"o":"https://a.b"}}}"#)
            .unwrap();
        assert_eq!(detect_origin(&falla), None);
        // El guion de detección informa el origen real en las dos salidas.
        assert_eq!(DETECT_SCRIPT.matches("o:self.origin").count(), 2);
    }

    #[test]
    fn detect_script_checks_what_is_really_visible_g11b_07() {
        for needed in ["elementFromPoint", "o<=0.3", "transparent"] {
            assert!(DETECT_SCRIPT.contains(needed), "{needed}");
        }
        assert!(!DETECT_SCRIPT.contains("o>0.05"));
    }

    #[test]
    fn write_result_needs_an_explicit_true() {
        let ok = parse_json(r#"{"result":{"type":"boolean","value":true}}"#).unwrap();
        let no = parse_json(r#"{"result":{"type":"boolean","value":false}}"#).unwrap();
        let exc = parse_json(r#"{"result":{"type":"object"},"exceptionDetails":{}}"#).unwrap();
        let vacio = parse_json(r#"{"result":{"type":"undefined"}}"#).unwrap();
        assert!(write_result(&ok));
        assert!(!write_result(&no));
        assert!(!write_result(&exc));
        assert!(!write_result(&vacio));
    }

    #[test]
    fn cert_error_hosts_block_the_origin_g11_04() {
        let bad = vec!["banco.ejemplo.com".to_owned()];
        assert!(cert_blocked(&bad, "https://banco.ejemplo.com"));
        assert!(cert_blocked(&bad, "https://banco.ejemplo.com:8443"));
        assert!(cert_blocked(&bad, "https://BANCO.ejemplo.com"));
        assert!(!cert_blocked(&bad, "https://otro.ejemplo.com"));
        assert!(!cert_blocked(&bad, "https://ejemplo.com"));
        assert!(!cert_blocked(&bad, "https://banco.ejemplo.com.malo.test"));
        assert!(!cert_blocked(&[], "https://banco.ejemplo.com"));
        assert!(!cert_blocked(&bad, "about:blank"));
        assert_eq!(
            host_of_uri("https://Usuario:x@Banco.Ejemplo.com:8443/ruta?q=1#f").as_deref(),
            Some("banco.ejemplo.com")
        );
        assert_eq!(host_of_uri("https://a.test").as_deref(), Some("a.test"));
        assert_eq!(host_of_uri("ftp://a.test"), None);
        assert_eq!(host_of_uri("https:///x"), None);
        assert_eq!(host_of_uri("https://a b.test/"), None);
    }

    #[test]
    fn json_strings_do_not_reallocate_while_decoding() {
        let text = r#""a\"b\\c\u00f1\ud83d\ude00z""#;
        let mut parser = Parser {
            bytes: text.as_bytes(),
            text,
            pos: 0,
        };
        let out = parser.string().expect("cadena");
        assert_eq!(out, "a\"b\\cñ\u{1F600}z");
        assert_eq!(out.capacity(), text.len() - 2);
    }

    #[test]
    fn evaluate_params_quote_the_script_and_carry_the_context() {
        let params = evaluate_params(DETECT_SCRIPT, 7, true);
        let json = parse_json(&params).expect("JSON válido");
        assert_eq!(
            json.get("expression").and_then(Json::as_str),
            Some(DETECT_SCRIPT)
        );
        assert_eq!(json.get("contextId").and_then(Json::as_i64), Some(7));
        assert_eq!(
            json.get("returnByValue").and_then(Json::as_bool),
            Some(true)
        );
        assert_eq!(
            json.get("objectGroup").and_then(Json::as_str),
            Some(WORLD_NAME)
        );
    }

    #[test]
    fn scripts_have_no_values_and_no_persistence() {
        for script in [DETECT_SCRIPT, CLEAN_SCRIPT] {
            assert!(!script.contains(".value"), "el guion no debe tocar valores");
            assert!(!script.contains("addEventListener"));
            assert!(!script.contains("fetch("));
        }
        // La lectura de G9 es el único guion que toca valores.
        assert!(READ_SCRIPT.contains(".value"));
    }

    #[test]
    fn errors_carry_no_data_and_have_reasons() {
        for err in [
            FillError::NoFields,
            FillError::OriginMismatch,
            FillError::Insecure,
            FillError::Engine("guion"),
            FillError::Busy,
            FillError::ChangedAfterWrite,
        ] {
            assert!(!err.reason().is_empty());
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    fn captured_login_debug_hides_content() {
        let captured = CapturedLogin {
            origin: ORIGIN.to_owned(),
            username: "ana@ejemplo.com".to_owned(),
            password: "clave-secreta".to_owned(),
        };
        let shown = format!("{captured:?}");
        assert!(!shown.contains("clave"));
        assert!(!shown.contains("ana"));
        assert!(!shown.contains("ejemplo"));
        assert_eq!(captured.password(), "clave-secreta");
        assert_eq!(captured.origin(), ORIGIN);
    }

    #[test]
    fn detect_extra_reads_identifier_and_code_flags() {
        let json = parse_json(
            r#"{"result":{"value":{"id":true,"o":"https://a.b","otp":false,"pw":false,"pwCount":0,"user":false}}}"#,
        )
        .unwrap();
        assert_eq!(detect_extra(&json), (true, false));
        let otp = parse_json(r#"{"result":{"value":{"id":false,"otp":true,"pw":true}}}"#).unwrap();
        assert_eq!(detect_extra(&otp), (false, true));
        // Sin los campos (guion viejo), de otro tipo o con excepción: falso.
        let viejo =
            parse_json(r#"{"result":{"value":{"pw":true,"pwCount":1,"user":false}}}"#).unwrap();
        assert_eq!(detect_extra(&viejo), (false, false));
        let raro = parse_json(r#"{"result":{"value":{"id":"si","otp":1}}}"#).unwrap();
        assert_eq!(detect_extra(&raro), (false, false));
        let falla =
            parse_json(r#"{"exceptionDetails":{},"result":{"value":{"id":true}}}"#).unwrap();
        assert_eq!(detect_extra(&falla), (false, false));
    }

    #[test]
    fn detection_scripts_report_identifier_and_code_without_touching_values() {
        for needed in ["isId", "isOtp", "one-time-code", "id:idf", "otp:otp"] {
            assert!(DETECT_SCRIPT.contains(needed), "{needed}");
        }
        // El de código comparte la forma de respuesta y deja el campo donde lo espera el rellenado.
        assert!(OTP_DETECT_SCRIPT.contains("globalThis.__tnCampos={pw:l[0],user:null}"));
        assert_eq!(OTP_DETECT_SCRIPT.matches("o:self.origin").count(), 2);
        assert!(ID_DETECT_SCRIPT.contains("globalThis.__tnCampos={pw:l[0],user:null}"));
        assert_eq!(ID_DETECT_SCRIPT.matches("o:self.origin").count(), 2);
        for script in [DETECT_SCRIPT, OTP_DETECT_SCRIPT, ID_DETECT_SCRIPT] {
            assert!(!script.contains(".value"));
            assert!(!script.contains("addEventListener"));
            assert!(!script.contains("fetch("));
        }
    }

    #[test]
    fn one_time_codes_are_short_ascii_alphanumerics() {
        for ok in ["123456", "ABCD1234", "0", "a1b2c3d4e5f6g7h8"] {
            assert!(valid_one_time_code(ok), "{ok}");
        }
        for bad in [
            "",
            "12 34",
            "12-34",
            "123456789012345678",
            "12\"34",
            "año123",
            "12\n",
        ] {
            assert!(!valid_one_time_code(bad), "{bad:?}");
        }
    }
}
