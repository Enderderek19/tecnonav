//! Importar y exportar contraseñas en CSV (formato de Chrome, Brave y Edge). Tarea G7.
//!
//! Lógica pura, sin crate de CSV: un analizador propio mínimo (RFC 4180) con topes contra archivos
//! hostiles. Nunca se evalúa nada: una celda que empieza con `=`, `+`, `-` o `@` es texto.
//!
//! Riesgo de la exportación: un CSV con contraseñas queda en claro en el disco, y al abrirlo en
//! Excel una celda que empieza con `=`, `+`, `-`, `@`, tabulador o retorno de carro puede
//! ejecutarse como fórmula. Título, usuario y notas (que un tercero puede controlar) se
//! neutralizan al exportar con un apóstrofo delante de cada celda que se tomaría como fórmula
//! (el inicio del campo y lo que sigue a un `;` o a un tabulador, que abren celda nueva con el
//! separador de listas de Colombia o España), y al importar se quita. Las contraseñas NO
//! se alteran (el archivo dejaría de volver a importarse con el valor correcto); la interfaz
//! avisa con [`hay_celdas_de_formula`] y recuerda borrar el archivo al terminar.

use std::collections::HashSet;

use zeroize::{Zeroize, Zeroizing};

use crate::base64;
use crate::credencial::{Credencial, origen_importado};
use crate::error::{ErrorBoveda, Resultado};
use crate::passkey::Passkey;

/// Tamaño máximo del archivo a importar.
pub const ARCHIVO_MAXIMO: usize = 16 * 1024 * 1024;
/// Filas de datos máximas (sin contar el encabezado ni las líneas en blanco).
pub const FILAS_MAXIMO: usize = 10_000;
/// Tope de un campo al leer: el mayor de los topes de [`Credencial`] (notas). Los campos más
/// largos se marcan y la fila se omite; no se guardan.
const TOPE_CAMPO: usize = 16384;
/// Columnas que se conservan por fila; las demás se descartan.
const COLUMNAS_MAXIMO: usize = 256;
const ENCABEZADO_EXPORTAR: &str = "name,url,username,password,note\r\n";

/// Por qué se omitió una fila. No lleva datos de la fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotivoOmision {
    /// La columna `url` está vacía.
    SinUrl,
    /// La columna `password` está vacía.
    SinContrasena,
    /// La url no da un origen válido (esquema no permitido, host inválido...).
    OrigenInvalido,
    /// Algún campo pasa los topes de [`Credencial`].
    CampoDemasiado,
    /// Algún campo no es UTF-8 válido.
    TextoInvalido,
}

/// Resultado de leer un CSV.
#[derive(Debug)]
pub struct Importacion {
    /// Credenciales válidas, en el orden del archivo.
    pub filas: Vec<Credencial>,
    /// Filas omitidas: número de fila de datos (1 = la primera tras el encabezado) y motivo.
    pub omitidas: Vec<(usize, MotivoOmision)>,
}

struct Campo {
    valor: Zeroizing<Vec<u8>>,
    excedido: bool,
}

enum Fin {
    Coma,
    Fila,
    Eof,
}

struct Lector<'a> {
    b: &'a [u8],
    pos: usize,
    /// Buffer de trabajo de capacidad fija: nunca se reasigna, así no quedan copias sueltas.
    borrador: Zeroizing<Vec<u8>>,
}

impl<'a> Lector<'a> {
    fn nuevo(b: &'a [u8]) -> Self {
        Self {
            b,
            pos: 0,
            borrador: Zeroizing::new(Vec::with_capacity(TOPE_CAMPO)),
        }
    }

    fn poner(&mut self, x: u8, excedido: &mut bool) {
        if self.borrador.len() < TOPE_CAMPO {
            self.borrador.push(x);
        } else {
            *excedido = true;
        }
    }

    fn mirar(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn campo(&mut self) -> Resultado<(Campo, Fin)> {
        self.borrador.zeroize();
        let mut excedido = false;
        if self.mirar() == Some(b'"') {
            self.pos += 1;
            loop {
                let Some(x) = self.mirar() else {
                    return Err(ErrorBoveda::CsvInvalido);
                };
                self.pos += 1;
                if x == b'"' {
                    if self.mirar() == Some(b'"') {
                        self.pos += 1;
                        self.poner(b'"', &mut excedido);
                    } else {
                        break;
                    }
                } else {
                    self.poner(x, &mut excedido);
                }
            }
        }
        let fin = loop {
            match self.mirar() {
                None => break Fin::Eof,
                Some(b',') => {
                    self.pos += 1;
                    break Fin::Coma;
                }
                Some(b'\n') => {
                    self.pos += 1;
                    break Fin::Fila;
                }
                Some(b'\r') => {
                    self.pos += 1;
                    if self.mirar() == Some(b'\n') {
                        self.pos += 1;
                    }
                    break Fin::Fila;
                }
                Some(x) => {
                    self.pos += 1;
                    self.poner(x, &mut excedido);
                }
            }
        };
        let valor = Zeroizing::new(self.borrador.to_vec());
        self.borrador.zeroize();
        Ok((Campo { valor, excedido }, fin))
    }

    /// Siguiente registro, o `None` al llegar al final.
    fn registro(&mut self) -> Resultado<Option<Vec<Campo>>> {
        if self.pos >= self.b.len() {
            return Ok(None);
        }
        let mut campos = Vec::new();
        loop {
            let (c, fin) = self.campo()?;
            if campos.len() < COLUMNAS_MAXIMO {
                campos.push(c);
            }
            if !matches!(fin, Fin::Coma) {
                break;
            }
        }
        Ok(Some(campos))
    }
}

fn es_en_blanco(r: &[Campo]) -> bool {
    r.len() == 1 && r[0].valor.is_empty() && !r[0].excedido
}

#[derive(Default)]
struct Columnas {
    nombre: Option<usize>,
    url: usize,
    usuario: Option<usize>,
    contrasena: usize,
    nota: Option<usize>,
}

fn ubicar_columnas(encabezado: &[Campo]) -> Resultado<Columnas> {
    let (mut nombre, mut url, mut usuario, mut contrasena, mut nota) =
        (None, None, None, None, None);
    for (i, c) in encabezado.iter().enumerate() {
        let n = String::from_utf8_lossy(&c.valor).trim().to_lowercase();
        let casilla = match n.as_str() {
            "name" => &mut nombre,
            "url" => &mut url,
            "username" => &mut usuario,
            "password" => &mut contrasena,
            "note" | "notes" => &mut nota,
            _ => continue,
        };
        casilla.get_or_insert(i);
    }
    Ok(Columnas {
        nombre,
        url: url.ok_or(ErrorBoveda::CsvInvalido)?,
        usuario,
        contrasena: contrasena.ok_or(ErrorBoveda::CsvInvalido)?,
        nota,
    })
}

/// Lee un campo de la fila como texto. `Err(motivo)` si pasó el tope o no es UTF-8.
fn texto(fila: &[Campo], indice: Option<usize>) -> Result<Zeroizing<String>, MotivoOmision> {
    let Some(c) = indice.and_then(|i| fila.get(i)) else {
        return Ok(Zeroizing::new(String::new()));
    };
    if c.excedido {
        return Err(MotivoOmision::CampoDemasiado);
    }
    match std::str::from_utf8(&c.valor) {
        Ok(s) => Ok(Zeroizing::new(s.to_owned())),
        Err(_) => Err(MotivoOmision::TextoInvalido),
    }
}

/// Caracteres con los que una hoja de cálculo toma una celda como fórmula.
const INICIO_DE_FORMULA: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

/// ¿El texto empieza con apóstrofos seguidos de un carácter de fórmula? (Incluye cero
/// apóstrofos: la fórmula misma.) Es lo que se neutraliza al exportar; contar también los
/// apóstrofos hace que exportar e importar sean inversos exactos.
fn pide_neutralizar(s: &str) -> bool {
    s.trim_start_matches('\'').starts_with(INICIO_DE_FORMULA)
}

/// Posiciones (en bytes) donde la exportación pone un apóstrofo: el inicio del texto y lo que
/// sigue a un `;` o a un tabulador, que en una hoja de cálculo abren una celda nueva (G11B-05).
/// En cada una, solo si lo que sigue (apóstrofos y un carácter de fórmula) se tomaría como fórmula.
fn inicios_de_formula(s: &str) -> impl Iterator<Item = usize> + '_ {
    let mut inicio = true;
    s.char_indices().filter_map(move |(i, c)| {
        let marcar = inicio && pide_neutralizar(&s[i..]);
        inicio = matches!(c, ';' | '\t');
        marcar.then_some(i)
    })
}

/// Quita los apóstrofos que puso la exportación: uno por cada inicio de celda donde, sin él,
/// lo que sigue sigue siendo de fórmula. Es el inverso exacto de [`inicios_de_formula`].
fn quitar_neutralizacion(s: Zeroizing<String>) -> Zeroizing<String> {
    if !s.contains('\'') {
        return s;
    }
    // Capacidad exacta: sin reasignaciones que dejen copias sueltas.
    let mut fuera = Zeroizing::new(String::with_capacity(s.len()));
    let mut inicio = true;
    for (i, c) in s.char_indices() {
        if inicio && c == '\'' && pide_neutralizar(&s[i + 1..]) {
            inicio = false;
            continue;
        }
        inicio = matches!(c, ';' | '\t');
        fuera.push(c);
    }
    fuera
}

/// ¿Alguna celda del texto (su inicio, o lo que sigue a `;` o a un tabulador) empieza con un
/// carácter de fórmula tal cual? Es la regla del aviso de la exportación.
fn tiene_celda_de_formula(s: &str) -> bool {
    let mut inicio = true;
    for (i, c) in s.char_indices() {
        if inicio && s[i..].starts_with(INICIO_DE_FORMULA) {
            return true;
        }
        inicio = matches!(c, ';' | '\t');
    }
    false
}

fn convertir(fila: &[Campo], col: &Columnas) -> Result<Credencial, MotivoOmision> {
    let url = texto(fila, Some(col.url))?;
    let contrasena = texto(fila, Some(col.contrasena))?;
    let titulo = quitar_neutralizacion(texto(fila, col.nombre)?);
    let usuario = quitar_neutralizacion(texto(fila, col.usuario)?);
    let notas = quitar_neutralizacion(texto(fila, col.nota)?);
    let url = url.trim();
    if url.is_empty() {
        return Err(MotivoOmision::SinUrl);
    }
    if contrasena.is_empty() {
        return Err(MotivoOmision::SinContrasena);
    }
    let origen = origen_importado(url).ok_or(MotivoOmision::OrigenInvalido)?;
    let c = Credencial {
        origen: Zeroizing::new(origen),
        usuario,
        contrasena,
        titulo,
        notas,
        totp: None,
        proveedor: None,
        passkey: None,
    };
    // Los topes por campo y el total los valida la serialización de la propia credencial.
    if c.a_bytes().is_err() {
        return Err(MotivoOmision::CampoDemasiado);
    }
    Ok(c)
}

/// Lee un CSV de contraseñas (Chrome, Brave, Edge). Encabezado obligatorio con al menos `url` y
/// `password`; columnas por nombre sin distinguir mayúsculas, en cualquier orden; las extras se
/// ignoran. Filas sin url, sin contraseña o con origen inválido se omiten y se informan.
///
/// Errores de archivo: más de 16 MiB, más de 10 000 filas, sin encabezado o sin las columnas
/// obligatorias, comillas sin cerrar. Los bytes de entrada los maneja quien llama.
pub fn importar_csv(bytes: &[u8]) -> Resultado<Importacion> {
    if bytes.len() > ARCHIVO_MAXIMO {
        return Err(ErrorBoveda::CsvDemasiadoGrande);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let mut lector = Lector::nuevo(bytes);
    let columnas = loop {
        match lector.registro()? {
            None => return Err(ErrorBoveda::CsvInvalido),
            Some(r) if es_en_blanco(&r) => continue,
            Some(r) => break ubicar_columnas(&r)?,
        }
    };
    let mut filas = Vec::new();
    let mut omitidas = Vec::new();
    let mut numero = 0usize;
    let mut con_datos = 0usize;
    while let Some(r) = lector.registro()? {
        numero += 1;
        if es_en_blanco(&r) {
            continue;
        }
        con_datos += 1;
        if con_datos > FILAS_MAXIMO {
            return Err(ErrorBoveda::CsvDemasiadasFilas);
        }
        match convertir(&r, &columnas) {
            Ok(c) => filas.push(c),
            Err(m) => omitidas.push((numero, m)),
        }
    }
    Ok(Importacion { filas, omitidas })
}

/// Clave para detectar repetidas: (origen, usuario), comparación exacta. Con passkey, su
/// identificador en vez del usuario: dos passkeys de la misma cuenta son dos elementos.
pub fn clave_duplicado(c: &Credencial) -> (String, String) {
    (
        c.origen.as_str().to_owned(),
        clave_de_cuenta(&c.usuario, c.passkey.as_ref().map(Passkey::id)),
    )
}

/// Segunda parte de [`clave_duplicado`]. El carácter nulo separa los dos casos.
pub fn clave_de_cuenta(usuario: &str, passkey: Option<&[u8]>) -> String {
    match passkey {
        Some(id) => format!("\0{}", *base64::codificar(id)),
        None => usuario.to_owned(),
    }
}

/// Borra de la memoria las claves de duplicado (origen y usuario) de un conjunto que ya no hace
/// falta: son datos de la persona en `String` común, que al soltarse no se borran solos.
pub fn borrar_claves(claves: HashSet<(String, String)>) {
    for (origen, usuario) in claves {
        drop(Zeroizing::new(origen));
        drop(Zeroizing::new(usuario));
    }
}

/// Resultado de separar lo nuevo de lo repetido.
#[derive(Debug)]
pub struct Separacion {
    pub nuevas: Vec<Credencial>,
    /// Ya existían (o se repiten dentro del mismo archivo). No se sobrescribe nada: la interfaz
    /// decide con la persona qué hacer con ellas.
    pub repetidas: Vec<Credencial>,
}

/// Separa las credenciales que no están en `existentes` de las que sí. Una clave que aparece dos
/// veces en `candidatas` cuenta una vez como nueva y las siguientes como repetidas.
pub fn separar_duplicados(
    candidatas: Vec<Credencial>,
    existentes: &HashSet<(String, String)>,
) -> Separacion {
    let mut vistas: HashSet<(String, String)> = HashSet::new();
    let mut nuevas = Vec::new();
    let mut repetidas = Vec::new();
    for c in candidatas {
        let clave = clave_duplicado(&c);
        if existentes.contains(&clave) || !vistas.insert(clave) {
            repetidas.push(c);
        } else {
            nuevas.push(c);
        }
    }
    borrar_claves(vistas);
    Separacion { nuevas, repetidas }
}

fn necesita_comillas(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b',' | b'"' | b'\r' | b'\n'))
        || s.starts_with(' ')
        || s.ends_with(' ')
}

/// Un campo a exportar: su texto y si se neutraliza (apóstrofo en cada inicio de celda que se
/// tomaría como fórmula, ver [`inicios_de_formula`]).
struct CampoSalida<'a> {
    texto: &'a str,
    neutralizar: bool,
}

fn largo_campo(c: &CampoSalida<'_>) -> usize {
    let s = c.texto;
    let extra = if c.neutralizar {
        inicios_de_formula(s).count()
    } else {
        0
    };
    // Con apóstrofo delante el texto nunca empieza con espacio, pero sí puede necesitar comillas
    // por el resto; `necesita_comillas` se evalúa sobre el texto sin él.
    if necesita_comillas(s) {
        2 + extra + s.len() + s.bytes().filter(|&b| b == b'"').count()
    } else {
        extra + s.len()
    }
}

fn escribir_campo(salida: &mut Vec<u8>, c: &CampoSalida<'_>) {
    let s = c.texto;
    let comillas = necesita_comillas(s);
    if comillas {
        salida.push(b'"');
    }
    let mut marcas = c
        .neutralizar
        .then(|| inicios_de_formula(s))
        .into_iter()
        .flatten()
        .peekable();
    for (i, b) in s.bytes().enumerate() {
        if marcas.next_if_eq(&i).is_some() {
            salida.push(b'\'');
        }
        if comillas && b == b'"' {
            salida.push(b'"');
        }
        salida.push(b);
    }
    if comillas {
        salida.push(b'"');
    }
}

/// Los cinco campos de la fila. Título, usuario y notas se neutralizan; la dirección sale
/// normalizada (empieza con `https://` o `http://`) y la contraseña va intacta.
fn campos_de<'a>(c: &'a Credencial, notas: &'a str) -> [CampoSalida<'a>; 5] {
    fn con(texto: &str) -> CampoSalida<'_> {
        CampoSalida {
            texto,
            neutralizar: true,
        }
    }
    fn sin(texto: &str) -> CampoSalida<'_> {
        CampoSalida {
            texto,
            neutralizar: false,
        }
    }
    [
        con(c.titulo.as_str()),
        sin(c.origen.as_str()),
        con(c.usuario.as_str()),
        sin(c.contrasena.as_str()),
        con(notas),
    ]
}

/// Notas tal como salen en el archivo. Un elemento «entra con proveedor» o con passkey no tiene
/// contraseña que exportar: se conserva a la vista con una marca al inicio de las notas, en vez de
/// perderlo en silencio. Sin nada de eso son las notas tal cual (`None`).
fn notas_exportadas(c: &Credencial) -> Option<Zeroizing<String>> {
    let marca = match (c.proveedor, c.passkey.is_some()) {
        (None, false) => return None,
        (Some(p), false) => format!("Entra con {}", p.nombre()),
        (None, true) => "Entra con una passkey (no se exporta)".to_owned(),
        (Some(p), true) => format!("Entra con {} o con una passkey (no se exporta)", p.nombre()),
    };
    Some(Zeroizing::new(if c.notas.is_empty() {
        marca
    } else {
        format!("{marca}\n{}", c.notas.as_str())
    }))
}

/// Exporta en el formato de Chrome: `name,url,username,password,note`, líneas con CRLF y comillas
/// solo donde hacen falta. El segundo factor y las passkeys no se exportan (el formato no los
/// tiene). Un elemento con proveedor o passkey sale con la contraseña vacía y la marca «Entra con
/// X» en las notas. El resultado
/// lleva las contraseñas en claro; ver el aviso del módulo sobre fórmulas (título, usuario y
/// notas que tienen una celda que empieza como fórmula llevan un apóstrofo delante de ella).
pub fn exportar_csv(items: &[Credencial]) -> Zeroizing<Vec<u8>> {
    // Capacidad exacta de antemano: sin reasignaciones que dejen copias de contraseñas sueltas.
    let mut total = ENCABEZADO_EXPORTAR.len();
    for c in items {
        let notas = notas_exportadas(c);
        let notas = notas.as_ref().map_or(c.notas.as_str(), |n| n.as_str());
        total += campos_de(c, notas).iter().map(largo_campo).sum::<usize>() + 4 + 2;
    }
    let mut salida = Zeroizing::new(Vec::with_capacity(total));
    salida.extend_from_slice(ENCABEZADO_EXPORTAR.as_bytes());
    for c in items {
        let notas = notas_exportadas(c);
        let notas = notas.as_ref().map_or(c.notas.as_str(), |n| n.as_str());
        for (i, campo) in campos_de(c, notas).iter().enumerate() {
            if i > 0 {
                salida.push(b',');
            }
            escribir_campo(&mut salida, campo);
        }
        salida.extend_from_slice(b"\r\n");
    }
    salida
}

/// `true` si alguna celda que se exportaría (el campo entero, o lo que sigue a un `;` o a un
/// tabulador dentro de él) empieza con `=`, `+`, `-`, `@`, tabulador o retorno de carro: una
/// hoja de cálculo podría tomarla como fórmula al abrir el archivo. La interfaz debe avisar:
/// título, usuario y notas salen con apóstrofo en esas celdas (ver [`exportar_csv`]), pero una
/// contraseña así sale tal cual.
pub fn hay_celdas_de_formula(items: &[Credencial]) -> bool {
    let sospechosa = tiene_celda_de_formula;
    items.iter().any(|c| {
        [
            c.titulo.as_str(),
            c.origen.as_str(),
            c.usuario.as_str(),
            c.contrasena.as_str(),
            c.notas.as_str(),
        ]
        .into_iter()
        .any(sospechosa)
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cred(titulo: &str, origen: &str, usuario: &str, clave: &str, notas: &str) -> Credencial {
        Credencial {
            origen: Zeroizing::new(origen.into()),
            usuario: Zeroizing::new(usuario.into()),
            contrasena: Zeroizing::new(clave.into()),
            titulo: Zeroizing::new(titulo.into()),
            notas: Zeroizing::new(notas.into()),
            totp: None,
            proveedor: None,
            passkey: None,
        }
    }

    fn igual(a: &Credencial, b: &Credencial) -> bool {
        a.origen == b.origen
            && a.usuario == b.usuario
            && a.contrasena == b.contrasena
            && a.titulo == b.titulo
            && a.notas == b.notas
            && a.totp == b.totp
    }

    const CHROME: &str = "name,url,username,password,note\r\n\
        Ejemplo,https://www.ejemplo.com/login,ana@ejemplo.com,clave-uno,mi nota\r\n\
        Banco,https://banco.ejemplo.org:8443/,beto,\"cl,ave\"\"dos\",\r\n";

    #[test]
    fn chrome_con_note() {
        let r = importar_csv(CHROME.as_bytes()).unwrap();
        assert!(r.omitidas.is_empty());
        assert_eq!(r.filas.len(), 2);
        assert!(igual(
            &r.filas[0],
            &cred(
                "Ejemplo",
                "https://www.ejemplo.com",
                "ana@ejemplo.com",
                "clave-uno",
                "mi nota"
            )
        ));
        assert!(igual(
            &r.filas[1],
            &cred(
                "Banco",
                "https://banco.ejemplo.org:8443",
                "beto",
                "cl,ave\"dos",
                ""
            )
        ));
    }

    #[test]
    fn chrome_viejo_sin_note_edge_y_brave() {
        let viejo = "name,url,username,password\nEjemplo,https://ejemplo.com,ana,x1\n";
        let r = importar_csv(viejo.as_bytes()).unwrap();
        assert_eq!(r.filas.len(), 1);
        assert!(r.filas[0].notas.is_empty());
        // Edge y Brave: mismo encabezado; Edge puede traer "notes".
        let edge = "name,url,username,password,notes\r\nSitio,https://edge.ejemplo.net/a,u,p,n\r\n";
        let r = importar_csv(edge.as_bytes()).unwrap();
        assert_eq!(r.filas[0].notas.as_str(), "n");
        let brave = "name,url,username,password,note\nBrave,https://brave.ejemplo.net,u,p,\n";
        assert_eq!(importar_csv(brave.as_bytes()).unwrap().filas.len(), 1);
    }

    #[test]
    fn bom_crlf_y_lf() {
        let mut v = vec![0xEF, 0xBB, 0xBF];
        v.extend_from_slice(CHROME.as_bytes());
        assert_eq!(importar_csv(&v).unwrap().filas.len(), 2);
        let lf = CHROME.replace("\r\n", "\n");
        assert_eq!(importar_csv(lf.as_bytes()).unwrap().filas.len(), 2);
        // Sin salto final, y con líneas en blanco intercaladas.
        let s = "name,url,username,password\n\nA,https://a.com,u,p\n\nB,https://b.com,u,p";
        let r = importar_csv(s.as_bytes()).unwrap();
        assert_eq!(r.filas.len(), 2);
        assert!(r.omitidas.is_empty());
    }

    #[test]
    fn comillas_y_saltos_dentro_de_campos() {
        let s = "name,url,username,password,note\r\n\"A, \"\"B\"\"\",https://a.com,u,p,\"l1\r\nl2\nl3\"\r\n";
        let r = importar_csv(s.as_bytes()).unwrap();
        assert_eq!(r.filas.len(), 1);
        assert_eq!(r.filas[0].titulo.as_str(), "A, \"B\"");
        assert_eq!(r.filas[0].notas.as_str(), "l1\r\nl2\nl3");
    }

    #[test]
    fn columnas_en_otro_orden_y_extras() {
        let s =
            "Password,extra,URL,NOTES,Name,UserName,otra\nclave,x,https://a.com/p,nota,Tit,usr,y\n";
        let r = importar_csv(s.as_bytes()).unwrap();
        assert!(igual(
            &r.filas[0],
            &cred("Tit", "https://a.com", "usr", "clave", "nota")
        ));
        // Filas más cortas que el encabezado: lo que falta se lee vacío.
        let s = "name,url,username,password,note\nA,https://a.com,u,p\n";
        let r = importar_csv(s.as_bytes()).unwrap();
        assert_eq!(r.filas.len(), 1);
        assert!(r.filas[0].notas.is_empty());
    }

    #[test]
    fn encabezado_ausente_o_incompleto() {
        assert_eq!(importar_csv(b"").unwrap_err(), ErrorBoveda::CsvInvalido);
        assert_eq!(
            importar_csv(b"\xEF\xBB\xBF").unwrap_err(),
            ErrorBoveda::CsvInvalido
        );
        assert_eq!(importar_csv(b"\n\n").unwrap_err(), ErrorBoveda::CsvInvalido);
        // Sin encabezado: la primera fila de datos se toma como encabezado y no tiene columnas.
        assert!(importar_csv(b"Ejemplo,https://a.com,u,p\n").is_err());
        assert!(importar_csv(b"name,url,username\nA,https://a.com,u\n").is_err());
        assert!(importar_csv(b"name,username,password\nA,u,p\n").is_err());
        // Solo encabezado: archivo válido sin filas.
        let r = importar_csv(b"name,url,username,password\n").unwrap();
        assert!(r.filas.is_empty() && r.omitidas.is_empty());
    }

    #[test]
    fn comillas_sin_cerrar() {
        let s = "name,url,username,password\nA,https://a.com,u,\"sin cerrar\n";
        assert_eq!(
            importar_csv(s.as_bytes()).unwrap_err(),
            ErrorBoveda::CsvInvalido
        );
        assert!(importar_csv(b"\"name,url,username,password\n").is_err());
    }

    #[test]
    fn filas_omitidas_con_motivo_y_numero() {
        let s = "name,url,username,password\n\
            A,,u,p\n\
            B,https://b.com,u,\n\
            C,javascript:alert(1),u,p\n\
            D,http://noseguro.com:8080,u,p\n\
            E,sitio-sin-esquema.com,u,p\n\
            F,http://localhost:3000/x,u,p\n\
            G,https://g.com,u,p\n";
        let r = importar_csv(s.as_bytes()).unwrap();
        assert_eq!(
            r.omitidas,
            vec![
                (1, MotivoOmision::SinUrl),
                (2, MotivoOmision::SinContrasena),
                (3, MotivoOmision::OrigenInvalido),
                (4, MotivoOmision::OrigenInvalido),
                (5, MotivoOmision::OrigenInvalido),
                // G11-16: `http://localhost` tampoco entra.
                (6, MotivoOmision::OrigenInvalido),
            ]
        );
        assert_eq!(r.filas.len(), 1);
        assert_eq!(r.filas[0].origen.as_str(), "https://g.com");
    }

    #[test]
    fn campos_enormes_se_omiten_sin_panico() {
        let larga = "x".repeat(2000);
        let s = format!(
            "name,url,username,password\nA,https://a.com,u,{larga}\nB,https://b.com,u,ok\n"
        );
        let r = importar_csv(s.as_bytes()).unwrap();
        assert_eq!(r.omitidas, vec![(1, MotivoOmision::CampoDemasiado)]);
        assert_eq!(r.filas.len(), 1);
        // Una nota de 1 MiB entre comillas.
        let enorme = "n".repeat(1 << 20);
        let s = format!(
            "name,url,username,password,note\nA,https://a.com,u,p,\"{enorme}\"\nB,https://b.com,u,p,\n"
        );
        let r = importar_csv(s.as_bytes()).unwrap();
        assert_eq!(r.omitidas, vec![(1, MotivoOmision::CampoDemasiado)]);
        assert_eq!(r.filas.len(), 1);
        // Muchas columnas: se descartan las que sobran.
        let comas = ",".repeat(5000);
        let s = format!("name,url,username,password\nA,https://a.com,u,p{comas}x\n");
        assert_eq!(importar_csv(s.as_bytes()).unwrap().filas.len(), 1);
    }

    #[test]
    fn utf8_invalido_se_omite() {
        let mut v = b"name,url,username,password\nA,https://a.com,u,".to_vec();
        v.extend_from_slice(&[0xFF, 0xFE]);
        v.push(b'\n');
        let r = importar_csv(&v).unwrap();
        assert_eq!(r.omitidas, vec![(1, MotivoOmision::TextoInvalido)]);
    }

    #[test]
    fn tope_de_tamano_y_de_filas() {
        let grande = vec![b'a'; ARCHIVO_MAXIMO + 1];
        assert_eq!(
            importar_csv(&grande).unwrap_err(),
            ErrorBoveda::CsvDemasiadoGrande
        );
        let mut s = String::from("name,url,username,password\n");
        for i in 0..FILAS_MAXIMO {
            s.push_str(&format!("s{i},https://s{i}.com,u,p\n"));
        }
        assert_eq!(
            importar_csv(s.as_bytes()).unwrap().filas.len(),
            FILAS_MAXIMO
        );
        s.push_str("x,https://x.com,u,p\n");
        assert_eq!(
            importar_csv(s.as_bytes()).unwrap_err(),
            ErrorBoveda::CsvDemasiadasFilas
        );
    }

    #[test]
    fn formulas_se_importan_como_texto() {
        let s = "name,url,username,password,note\n=CMD(),https://a.com,+usr,-pass,@nota\n";
        let r = importar_csv(s.as_bytes()).unwrap();
        assert!(igual(
            &r.filas[0],
            &cred("=CMD()", "https://a.com", "+usr", "-pass", "@nota")
        ));
    }

    #[test]
    fn duplicados() {
        let existentes: HashSet<_> = [("https://a.com".to_owned(), "ana".to_owned())].into();
        let cands = vec![
            cred("1", "https://a.com", "ana", "p1", ""),
            cred("2", "https://a.com", "beto", "p2", ""),
            cred("3", "https://b.com", "ana", "p3", ""),
            cred("4", "https://b.com", "ana", "p4", ""),
        ];
        let s = separar_duplicados(cands, &existentes);
        assert_eq!(s.nuevas.len(), 2);
        assert_eq!(s.nuevas[0].titulo.as_str(), "2");
        assert_eq!(s.nuevas[1].titulo.as_str(), "3");
        let rep: Vec<_> = s.repetidas.iter().map(|c| c.titulo.as_str()).collect();
        assert_eq!(rep, ["1", "4"]);
        assert_eq!(
            clave_duplicado(&s.nuevas[0]),
            ("https://a.com".to_owned(), "beto".to_owned())
        );
    }

    #[test]
    fn exportar_formato() {
        let items = [
            cred("Simple", "https://a.com", "u", "p", ""),
            cred("A, B", "https://b.com", " u ", "c\"d", "l1\nl2"),
        ];
        let v = exportar_csv(&items);
        let t = std::str::from_utf8(&v).unwrap();
        assert_eq!(
            t,
            "name,url,username,password,note\r\n\
             Simple,https://a.com,u,p,\r\n\
             \"A, B\",https://b.com,\" u \",\"c\"\"d\",\"l1\nl2\"\r\n"
        );
        assert_eq!(v.capacity(), v.len());
        assert_eq!(exportar_csv(&[]).as_slice(), ENCABEZADO_EXPORTAR.as_bytes());
    }

    #[test]
    fn ida_y_vuelta() {
        let items = vec![
            cred("Uno", "https://uno.com", "ana", "p@ss,w\"ord", "nota"),
            cred("", "https://dos.com:8443", "", "  espacios  ", "a\r\nb"),
            cred(
                "Ñandú",
                "https://localhost:3000",
                "üser",
                "=cmd|' /C calc'!A0",
                "\"\"",
            ),
            cred("Cuatro", "https://cuatro.com", "x", "-1+1", "@x,y"),
        ];
        let csv = exportar_csv(&items);
        let r = importar_csv(&csv).unwrap();
        assert!(r.omitidas.is_empty());
        assert_eq!(r.filas.len(), items.len());
        for (a, b) in items.iter().zip(&r.filas) {
            assert!(igual(a, b));
        }
    }

    #[test]
    fn aviso_de_formulas() {
        assert!(!hay_celdas_de_formula(&[cred(
            "a",
            "https://a.com",
            "u",
            "p",
            "n"
        )]));
        for c in [
            cred("=a", "https://a.com", "u", "p", ""),
            cred("a", "https://a.com", "+u", "p", ""),
            cred("a", "https://a.com", "u", "-p", ""),
            cred("a", "https://a.com", "u", "p", "@n"),
        ] {
            assert!(hay_celdas_de_formula(&[c]));
        }
        assert!(!hay_celdas_de_formula(&[]));
    }

    #[test]
    fn exportar_elemento_con_proveedor_no_se_pierde() {
        use crate::proveedor::Proveedor;
        let mut c = cred(
            "Tienda",
            "https://tienda.ejemplo.com",
            "ana@ejemplo.com",
            "",
            "",
        );
        c.proveedor = Some(Proveedor::Google);
        let fuera = exportar_csv(std::slice::from_ref(&c));
        let texto = std::str::from_utf8(&fuera).unwrap();
        assert_eq!(
            texto,
            "name,url,username,password,note\r\nTienda,https://tienda.ejemplo.com,ana@ejemplo.com,,Entra con Google\r\n"
        );
        // Con notas propias: la marca va primero y las notas siguen (entre comillas por el salto).
        let mut c = cred("Tienda", "https://tienda.ejemplo.com", "", "", "nota mía");
        c.proveedor = Some(Proveedor::GitHub);
        let fuera = exportar_csv(std::slice::from_ref(&c));
        let texto = std::str::from_utf8(&fuera).unwrap();
        assert!(
            texto.ends_with(",,\"Entra con GitHub\nnota mía\"\r\n"),
            "{texto}"
        );
        // La clave de una passkey nunca sale: solo la marca.
        let mut p = cred("Foro", "https://foro.ejemplo.com", "ana", "", "");
        p.passkey = Some(crate::passkey::pruebas::una("foro.ejemplo.com", "ana"));
        let fuera = exportar_csv(std::slice::from_ref(&p));
        let texto = std::str::from_utf8(&fuera).unwrap();
        assert!(
            texto.ends_with(",ana,,Entra con una passkey (no se exporta)\r\n"),
            "{texto}"
        );
        // Mezclado con uno normal: ambos salen y la capacidad calculada alcanza.
        let normal = cred("Banco", "https://banco.ejemplo.com", "ana", "clave", "");
        let fuera = exportar_csv(&[normal, c]);
        assert_eq!(fuera.iter().filter(|&&b| b == b'\n').count(), 1 + 1 + 2);
        // Importar sigue como hoy: la fila sin contraseña se omite, la normal entra.
        let r = importar_csv(&fuera).unwrap();
        assert_eq!(r.filas.len(), 1);
        assert_eq!(r.omitidas.len(), 1);
    }

    #[test]
    fn exportar_neutraliza_titulo_usuario_y_notas_pero_no_la_contrasena() {
        let c = cred(
            "=HYPERLINK(\"x\")",
            "https://a.com",
            "@usuario",
            "=clave,con\"coma",
            "\t-nota",
        );
        let fuera = exportar_csv(std::slice::from_ref(&c));
        let texto = std::str::from_utf8(&fuera).unwrap();
        // La contraseña va intacta; los otros tres campos, con apóstrofo delante.
        assert!(texto.contains(",\"=clave,con\"\"coma\","), "{texto}");
        assert!(texto.contains("\"'=HYPERLINK(\"\"x\"\")\""), "{texto}");
        assert!(texto.contains(",'@usuario,"), "{texto}");
        assert!(texto.contains("'\t'-nota"), "{texto}");
        // Ida y vuelta: al importar se quita el apóstrofo y todo vuelve igual.
        let de_vuelta = importar_csv(&fuera).unwrap();
        assert_eq!(de_vuelta.filas.len(), 1);
        assert!(igual(&de_vuelta.filas[0], &c));
    }

    #[test]
    fn punto_y_coma_y_tabulador_abren_celda_g11b_05() {
        let c = cred(
            "x;=WEBSERVICE(1);",
            "https://a.com",
            "u\t=cmd;@y;'-2;''+3",
            "pw",
            "q;@x;-1;+2;;=z\t\t@w",
        );
        let fuera = exportar_csv(std::slice::from_ref(&c));
        let texto = std::str::from_utf8(&fuera).unwrap();
        let fila = texto.split("\r\n").nth(1).unwrap();
        // Partiendo por `,`, `;` y tabulador, ninguna celda empieza con carácter de fórmula.
        for celda in fila.split([',', ';', '\t']) {
            assert!(
                !celda.starts_with(INICIO_DE_FORMULA),
                "celda {celda:?} en {fila:?}"
            );
        }
        assert!(fila.contains(";'=WEBSERVICE"), "{fila}");
        assert!(hay_celdas_de_formula(std::slice::from_ref(&c)));
        // Ida y vuelta exacta.
        let r = importar_csv(&fuera).unwrap();
        assert_eq!(r.filas.len(), 1);
        assert!(igual(&r.filas[0], &c));
    }

    #[test]
    fn punto_y_coma_inocuo_no_cambia_nada_ni_avisa() {
        let c = cred("a;b", "https://a.com", "u;v", "p;w", "x\ty;z-1;a=b");
        let fuera = exportar_csv(std::slice::from_ref(&c));
        let texto = std::str::from_utf8(&fuera).unwrap();
        assert!(!texto.contains('\''), "{texto}");
        assert!(!hay_celdas_de_formula(std::slice::from_ref(&c)));
        // Una contraseña con una celda de fórmula tras `;` sí avisa (sale intacta).
        let p = cred("a", "https://a.com", "u", "p;=1", "");
        assert!(hay_celdas_de_formula(&[p]));
        assert!(importar_csv(&fuera).is_ok());
    }

    #[test]
    fn la_neutralizacion_es_inversa_exacta_con_apostrofos_propios() {
        for valor in [
            "'=a", "''=a", "'+", "'a", "''", "'", "=", "'\r", "texto", "-1", "a;'=b", "a;''=b;'",
            ";=", ";'", "\t", "'\t'-x", "a\t=b;=c",
        ] {
            let c = cred(valor, "https://a.com", valor, "p", valor);
            let fuera = exportar_csv(std::slice::from_ref(&c));
            let r = importar_csv(&fuera).unwrap();
            assert_eq!(r.filas.len(), 1, "{valor:?}");
            assert!(igual(&r.filas[0], &c), "{valor:?}");
        }
    }

    /// Generador xorshift con semilla fija: el fuzz es reproducible.
    struct Azar(u64);
    impl Azar {
        fn siguiente(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn hasta(&mut self, n: usize) -> usize {
            (self.siguiente() % n as u64) as usize
        }
    }

    #[test]
    fn fuzz_corto_determinista_sin_panico() {
        let trozos: [&[u8]; 14] = [
            b",",
            b"\"",
            b"\"\"",
            b"\r\n",
            b"\n",
            b"\r",
            b"a",
            b"https://a.com",
            b"=",
            b" ",
            b"name,url,username,password,note\n",
            b"\xEF\xBB\xBF",
            b"\xFF",
            b"\xC3\xB1",
        ];
        let mut az = Azar(0x9E37_79B9_7F4A_7C15);
        for _ in 0..2000 {
            let mut v: Vec<u8> = Vec::new();
            if az.hasta(3) > 0 {
                v.extend_from_slice(b"name,url,username,password,note\r\n");
            }
            for _ in 0..az.hasta(60) {
                if az.hasta(8) == 0 {
                    v.push(az.siguiente() as u8);
                } else {
                    v.extend_from_slice(trozos[az.hasta(trozos.len())]);
                }
            }
            if let Ok(r) = importar_csv(&v) {
                for c in &r.filas {
                    assert!(crate::origen_normalizado(&c.origen).is_some());
                    assert!(!c.contrasena.is_empty());
                }
                // Lo que se importó se exporta y vuelve idéntico.
                let otra = importar_csv(&exportar_csv(&r.filas)).unwrap();
                assert_eq!(otra.filas.len(), r.filas.len());
                for (a, b) in r.filas.iter().zip(&otra.filas) {
                    assert!(igual(a, b));
                }
            }
        }
    }
}
