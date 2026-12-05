//! Pruebas de la revisión de seguridad G11 (`docs/auditorias/2026-11-28-g11-boveda.md`).
//!
//! Dos clases de pruebas, todas con la interfaz pública de `tn-vault` y sin dependencias nuevas:
//!
//! - Fuzz determinista (generador xorshift propio, semilla fija): miles de entradas rotas contra
//!   el importador CSV, el contenido de un elemento, `otpauth://`, base32, la hoja de recuperación,
//!   el origen y el medidor. Ninguna debe entrar en pánico y lo aceptado debe cumplir sus reglas.
//! - Casos de ataque: registros manipulados en disco, y las pruebas marcadas `#[ignore]` que
//!   describen lo que debe cumplirse cuando se corrija cada hallazgo (el motivo cita su número).
//!   Las de G11-06 ya están corregidas (g11-boveda-fix) y perdieron la marca.

use std::time::{Duration, Instant};

use tn_vault::csv::{ARCHIVO_MAXIMO, FILAS_MAXIMO};
use tn_vault::generator::{self, Opciones};
use tn_vault::{
    Boveda, ClaveRecuperacion, ConfigTotp, Credencial, ElementoCifrado, ErrorBoveda,
    analizar_otpauth, decodificar_base32, exportar_csv, hay_celdas_de_formula, importar_csv,
    origen_normalizado,
};
use zeroize::Zeroizing;

// ---------------------------------------------------------------------------------------------
// Azar reproducible
// ---------------------------------------------------------------------------------------------

/// Generador xorshift64* con semilla fija: el fuzz da siempre las mismas entradas.
struct Azar(u64);

impl Azar {
    fn nuevo(semilla: u64) -> Self {
        Self(semilla | 1)
    }

    fn siguiente(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn hasta(&mut self, n: usize) -> usize {
        (self.siguiente() % n as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        (self.siguiente() >> 32) as u8
    }

    fn elegir<'a>(&mut self, opciones: &[&'a [u8]]) -> &'a [u8] {
        opciones[self.hasta(opciones.len())]
    }
}

/// Arma una entrada mezclando trozos con significado y bytes al azar.
fn mezcla(az: &mut Azar, trozos: &[&[u8]], piezas: usize, cada_cuanto_basura: usize) -> Vec<u8> {
    let mut v = Vec::new();
    for _ in 0..az.hasta(piezas + 1) {
        if az.hasta(cada_cuanto_basura) == 0 {
            v.push(az.byte());
        } else {
            v.extend_from_slice(az.elegir(trozos));
        }
    }
    v
}

fn z(s: &str) -> Zeroizing<String> {
    Zeroizing::new(s.to_owned())
}

fn cred(titulo: &str, origen: &str, usuario: &str, clave: &str, notas: &str) -> Credencial {
    Credencial {
        origen: z(origen),
        usuario: z(usuario),
        contrasena: z(clave),
        titulo: z(titulo),
        notas: z(notas),
        totp: None,
        proveedor: None,
        passkey: None,
    }
}

fn iguales(a: &Credencial, b: &Credencial) -> bool {
    a.origen == b.origen
        && a.usuario == b.usuario
        && a.contrasena == b.contrasena
        && a.titulo == b.titulo
        && a.notas == b.notas
        && a.totp == b.totp
}

// ---------------------------------------------------------------------------------------------
// Fuzz del importador CSV
// ---------------------------------------------------------------------------------------------

const TROZOS_CSV: &[&[u8]] = &[
    b",",
    b",,",
    b"\"",
    b"\"\"",
    b"\"\"\"",
    b"\r\n",
    b"\n",
    b"\r",
    b"\r\r\n",
    b" ",
    b"\t",
    b"a",
    b"=",
    b"+",
    b"-",
    b"@",
    b"name",
    b"url",
    b"username",
    b"password",
    b"note",
    b"notes",
    b"NAME,URL,USERNAME,PASSWORD\n",
    b"name,url,username,password,note\r\n",
    b"password,url\n",
    b"url,url,password,password\n",
    b"https://a.com",
    b"https://a.com/ruta?x=1#y",
    b"HTTPS://A.COM:443",
    b"https://a.com:8443",
    b"http://localhost:3000",
    b"http://a.com",
    b"https://u:p@a.com",
    b"https://a.com@b.com",
    b"https://",
    b"javascript:alert(1)",
    b"file:///c:/x",
    b"\xEF\xBB\xBF",
    b"\xFF",
    b"\xC3",
    b"\xC3\xB1",
    b"\xF0\x9F\x94\x92",
    b"\xED\xA0\x80",
    b"\0",
    b"=cmd|' /C calc'!A0",
];

/// Lo que el importador promete de cada fila aceptada.
fn comprobar_importadas(filas: &[Credencial]) {
    for c in filas {
        assert_eq!(
            origen_normalizado(&c.origen).as_deref(),
            Some(c.origen.as_str()),
            "el origen guardado ya debe estar normalizado"
        );
        assert!(!c.contrasena.is_empty());
        assert!(c.totp.is_none());
        // Todo lo aceptado se puede serializar y vuelve igual (topes por campo y total).
        let bytes = c.a_bytes().expect("una fila aceptada debe caber");
        let otra = Credencial::desde_bytes(bytes.como_bytes()).expect("y debe volver a leerse");
        assert!(iguales(c, &otra));
    }
}

#[test]
fn fuzz_importador_csv_miles_de_entradas_rotas_sin_panico() {
    let mut az = Azar::nuevo(0x6731_315F_4353_5601);
    let mut aceptados = 0usize;
    let mut con_filas = 0usize;
    for vuelta in 0..20_000 {
        let mut v = Vec::new();
        // Dos de cada tres llevan un encabezado válido, para llegar más allá del primer rechazo.
        match az.hasta(6) {
            0 | 1 => v.extend_from_slice(b"name,url,username,password,note\r\n"),
            2 => v.extend_from_slice(b"\xEF\xBB\xBFurl,password\n"),
            3 => v.extend_from_slice(b"Password , URL ,x\n"),
            _ => {}
        }
        v.extend(mezcla(&mut az, TROZOS_CSV, 80, 9));
        let Ok(r) = importar_csv(&v) else { continue };
        aceptados += 1;
        con_filas += usize::from(!r.filas.is_empty());
        assert!(r.filas.len() <= FILAS_MAXIMO, "vuelta {vuelta}");
        comprobar_importadas(&r.filas);
        // Lo importado se exporta y vuelve idéntico; exportar nunca produce un archivo ilegible.
        let csv = exportar_csv(&r.filas);
        let otra = importar_csv(&csv).expect("lo exportado se vuelve a importar");
        assert!(otra.omitidas.is_empty(), "vuelta {vuelta}");
        assert_eq!(otra.filas.len(), r.filas.len(), "vuelta {vuelta}");
        for (a, b) in r.filas.iter().zip(&otra.filas) {
            assert!(iguales(a, b), "vuelta {vuelta}");
        }
    }
    // El fuzz no es trivial: una parte de las entradas pasa el encabezado y deja filas.
    assert!(aceptados > 2_000, "aceptados: {aceptados}");
    assert!(con_filas > 100, "con filas: {con_filas}");
}

#[test]
fn fuzz_importador_csv_bytes_puros_sin_panico() {
    let mut az = Azar::nuevo(0xC0FF_EE00_1234_5678);
    for _ in 0..20_000 {
        let largo = az.hasta(300);
        let v: Vec<u8> = (0..largo).map(|_| az.byte()).collect();
        if let Ok(r) = importar_csv(&v) {
            comprobar_importadas(&r.filas);
        }
    }
}

#[test]
fn fuzz_importador_csv_mutaciones_de_un_archivo_valido() {
    let base = "name,url,username,password,note\r\n\
        Correo,https://correo.ejemplo.com/login,ana@ejemplo.com,\"cl,ave\"\"1\",\"nota\r\nde dos líneas\"\r\n\
        Banco,https://banco.ejemplo.org:8443/,beto,clave-ñ-\u{1F512},\r\n\
        Local,https://local.ejemplo.test:3000/app,,=1+1,@nota\r\n"
        .as_bytes()
        .to_vec();
    assert_eq!(importar_csv(&base).unwrap().filas.len(), 3);
    let mut az = Azar::nuevo(0x0BAD_5EED_0BAD_5EED);
    for _ in 0..20_000 {
        let mut v = base.clone();
        for _ in 0..=az.hasta(4) {
            let pos = az.hasta(v.len().max(1));
            match az.hasta(5) {
                0 if !v.is_empty() => v[pos] = az.byte(),
                1 if !v.is_empty() => {
                    v.remove(pos);
                }
                2 => v.insert(pos.min(v.len()), az.byte()),
                3 => v.truncate(pos),
                _ => {
                    let trozo = az.elegir(TROZOS_CSV);
                    let en = pos.min(v.len());
                    v.splice(en..en, trozo.iter().copied());
                }
            }
        }
        if let Ok(r) = importar_csv(&v) {
            comprobar_importadas(&r.filas);
        }
    }
}

#[test]
fn importador_csv_casos_raros_puntuales() {
    // Encabezado repetido como fila de datos: es una fila con url "url", que se omite.
    let r = importar_csv(b"url,password\nurl,password\nhttps://a.com,p\n").unwrap();
    assert_eq!(r.filas.len(), 1);
    assert_eq!(r.omitidas.len(), 1);
    // Columna repetida en el encabezado: manda la primera.
    let r = importar_csv(b"url,password,password\nhttps://a.com,uno,dos\n").unwrap();
    assert_eq!(r.filas[0].contrasena.as_str(), "uno");
    // Texto pegado tras cerrar comillas: se toma como parte del campo, sin pánico.
    let r = importar_csv(b"url,password\nhttps://a.com,\"ab\"cd\n").unwrap();
    assert_eq!(r.filas[0].contrasena.as_str(), "abcd");
    // Un NUL dentro de la contraseña se conserva (es texto válido) y vuelve igual al exportar.
    let r = importar_csv(b"url,password\nhttps://a.com,a\0b\n").unwrap();
    assert_eq!(r.filas[0].contrasena.as_str(), "a\0b");
    // Un sustituto suelto (UTF-8 inválido) omite la fila; nunca se guarda texto "arreglado".
    let r = importar_csv(b"url,password\nhttps://a.com,\xED\xA0\x80\n").unwrap();
    assert!(r.filas.is_empty() && r.omitidas.len() == 1);
    // Exactamente en el tope de filas y de tamaño.
    let mut s = String::from("url,password\n");
    for _ in 0..FILAS_MAXIMO {
        s.push_str("https://a.com,p\n");
    }
    assert_eq!(
        importar_csv(s.as_bytes()).unwrap().filas.len(),
        FILAS_MAXIMO
    );
    let mut justo = b"url,password\n".to_vec();
    justo.resize(ARCHIVO_MAXIMO, b' ');
    assert!(importar_csv(&justo).is_ok());
    justo.push(b' ');
    assert_eq!(
        importar_csv(&justo).unwrap_err(),
        ErrorBoveda::CsvDemasiadoGrande
    );
}

/// Medición informativa del peor archivo que pasa los topes: solo saltos de línea o solo comas
/// (las líneas en blanco no cuentan como filas y cada campo vacío borra dos veces el borrador de
/// 16 KiB). No exige nada, porque el equipo puede estar ocupado; deja la cifra en la salida.
/// En la revisión G11: unos 2 a 3 s para 16 MiB (hallazgo informativo I-08).
#[test]
fn csv_hostil_medicion_informativa() {
    const MUESTRA: usize = 256 * 1024;
    for relleno in *b"\n," {
        let mut v = b"url,password\n".to_vec();
        v.resize(v.len() + MUESTRA, relleno);
        let t = Instant::now();
        let _ = importar_csv(&v);
        let t = t.elapsed();
        println!(
            "CSV hostil, relleno {relleno:#04x}: 256 KiB en {t:?}; 16 MiB en unos {:?}",
            t * (ARCHIVO_MAXIMO / MUESTRA) as u32
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Exportación: fórmulas
// ---------------------------------------------------------------------------------------------

/// Lo que hay hoy: la exportación no neutraliza las celdas de fórmula; solo existe la función de
/// aviso, y esa sí las detecta. (Que la interfaz la use es el hallazgo G11-06.)
#[test]
fn exportacion_con_formulas_se_detecta_con_la_funcion_de_aviso() {
    let hostiles = [
        cred(
            "=HYPERLINK(\"http://malo\",\"x\")",
            "https://a.com",
            "u",
            "p",
            "",
        ),
        cred("t", "https://a.com", "=cmd|' /C calc'!A0", "p", ""),
        cred("t", "https://a.com", "u", "+1+1", ""),
        cred("t", "https://a.com", "u", "p", "@SUM(1)"),
        cred("t", "https://a.com", "-2+3", "p", ""),
    ];
    for c in hostiles {
        assert!(hay_celdas_de_formula(std::slice::from_ref(&c)));
        // La contraseña no se altera: lo exportado vuelve idéntico.
        let vuelta = importar_csv(&exportar_csv(std::slice::from_ref(&c))).unwrap();
        assert!(iguales(&c, &vuelta.filas[0]));
    }
}

/// Hallazgo G11-06. Excel y LibreOffice también tratan como fórmula una celda que empieza con
/// tabulador o retorno de carro; la función de aviso debe cubrirlos.
#[test]
fn g11_06_aviso_de_formulas_cubre_tab_y_retorno_de_carro() {
    for inicio in ["\t=1+1", "\r=1+1"] {
        let c = cred("t", "https://a.com", inicio, "p", "");
        assert!(hay_celdas_de_formula(&[c]), "{inicio:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Fuzz de los demás analizadores
// ---------------------------------------------------------------------------------------------

#[test]
fn fuzz_contenido_de_elemento_sin_panico() {
    let completa = Credencial {
        origen: z("https://banco.ejemplo.com"),
        usuario: z("ana"),
        contrasena: z("clave-ñ"),
        titulo: z("Banco"),
        notas: z("nota"),
        totp: Some(z("GEZDGNBVGY3TQOJQ")),
        proveedor: None,
        passkey: None,
    };
    let base = completa.a_bytes().unwrap().como_bytes().to_vec();
    let mut az = Azar::nuevo(0x1111_2222_3333_4444);
    let mut leidas = 0usize;
    for _ in 0..40_000 {
        let mut v = if az.hasta(3) == 0 {
            (0..az.hasta(96)).map(|_| az.byte()).collect()
        } else {
            base.clone()
        };
        for _ in 0..az.hasta(4) {
            if v.is_empty() {
                break;
            }
            let pos = az.hasta(v.len());
            match az.hasta(4) {
                0 => v[pos] = az.byte(),
                1 => v.truncate(pos),
                2 => v.insert(pos, az.byte()),
                _ => v[pos] ^= 1 << az.hasta(8),
            }
        }
        if let Ok(c) = Credencial::desde_bytes(&v) {
            leidas += 1;
            // Lo que se lee se puede volver a escribir y da lo mismo.
            let otra = c.a_bytes().expect("lo leído cabe en los topes");
            let c2 = Credencial::desde_bytes(otra.como_bytes()).unwrap();
            assert!(iguales(&c, &c2));
        }
    }
    assert!(leidas > 100, "leídas: {leidas}");
}

#[test]
fn fuzz_otpauth_base32_y_hoja_sin_panico() {
    const TROZOS: &[&[u8]] = &[
        b"otpauth://",
        b"totp/",
        b"hotp/",
        b"?",
        b"&",
        b"=",
        b"secret=",
        b"issuer=",
        b"algorithm=",
        b"digits=",
        b"period=",
        b"SHA1",
        b"SHA256",
        b"SHA512",
        b"6",
        b"8",
        b"30",
        b"0",
        b"4294967296",
        b"-1",
        b"GEZDGNBVGY3TQOJQ",
        b"JBSWY3DPEHPK3PXP",
        b"=====",
        b"%",
        b"%4",
        b"%41",
        b"%FF",
        b"%00",
        b"%C3%B1",
        b":",
        b"#",
        b" ",
        b"a",
        b"1",
        b"\xC3\xB1",
    ];
    let mut az = Azar::nuevo(0x7074_6F74_705F_3131);
    let mut validas = 0usize;
    for _ in 0..40_000 {
        let mut v = Vec::new();
        if az.hasta(2) == 0 {
            v.extend_from_slice(b"otpauth://totp/Emisor:cuenta?secret=");
        }
        v.extend(mezcla(&mut az, TROZOS, 14, 12));
        let texto = String::from_utf8_lossy(&v);
        if let Ok(a) = analizar_otpauth(&texto) {
            validas += 1;
            let c = a.config;
            assert!(c.digitos() == 6 || c.digitos() == 8);
            assert!((15..=120).contains(&c.periodo_s()));
            let codigo = c.codigo(az.siguiente() >> 20);
            assert_eq!(codigo.len(), c.digitos() as usize);
            assert!(codigo.bytes().all(|b| b.is_ascii_digit()));
            let restan = c.segundos_restantes(az.siguiente() >> 20);
            assert!((1..=u64::from(c.periodo_s())).contains(&restan));
        }
        if let Ok(c) = ConfigTotp::desde_texto(&texto) {
            let _ = c.codigo(0);
            let _ = c.codigo(u64::MAX);
        }
        if let Ok(b) = decodificar_base32(&texto) {
            assert!(!b.is_empty());
        }
        let _ = ClaveRecuperacion::desde_texto(&texto);
    }
    assert!(validas > 50, "válidas: {validas}");
}

#[test]
fn fuzz_hoja_de_recuperacion_sin_panico_y_sin_aceptar_basura() {
    const ALFABETO: &[u8] =
        b"0123456789ABCDEFGHJKMNPQRSTVWXYZabcdefghjkmnpqrstvwxyzILOUilou- \t\n*";
    let mut az = Azar::nuevo(0x686F_6A61_5F67_3131);
    for _ in 0..40_000 {
        let largo = az.hasta(80);
        let s: String = (0..largo)
            .map(|_| char::from(ALFABETO[az.hasta(ALFABETO.len())]))
            .collect();
        if let Ok(clave) = ClaveRecuperacion::desde_texto(&s) {
            // Si se aceptó, su forma canónica vuelve a leerse y da el mismo texto.
            let canon = clave.texto();
            let otra = ClaveRecuperacion::desde_texto(&canon).unwrap();
            assert_eq!(otra.texto().as_str(), canon.as_str());
            let simbolos = s
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '-')
                .count();
            assert_eq!(simbolos, 52);
        }
    }
}

#[test]
fn fuzz_origen_normalizado_sin_panico_y_estable() {
    const TROZOS: &[&[u8]] = &[
        b"https://",
        b"http://",
        b"HTTPS://",
        b"hTtP://",
        b"ftp://",
        b"//",
        b"/",
        b"@",
        b":",
        b":443",
        b":80",
        b":0",
        b":65536",
        b":8443",
        b".",
        b"..",
        b"-",
        b"_",
        b"%",
        b"%2e",
        b"?",
        b"#",
        b"\\",
        b"[",
        b"]",
        b"[::1]",
        b"localhost",
        b"127.0.0.1",
        b"banco",
        b"ejemplo.com",
        b"xn--bcher-kva",
        b"A",
        b"\xC3\xB1",
        b"\xD0\xB1",
        b"\xE2\x80\xAE",
        b"\xEF\xBC\x8E",
        b" ",
        b"\t",
        b"\0",
    ];
    let mut az = Azar::nuevo(0x6F72_6967_656E_3131);
    let mut aceptados = 0usize;
    for _ in 0..60_000 {
        let v = mezcla(&mut az, TROZOS, 10, 15);
        let texto = String::from_utf8_lossy(&v);
        let Some(origen) = origen_normalizado(&texto) else {
            continue;
        };
        aceptados += 1;
        // Estable: normalizar lo normalizado no lo cambia.
        assert_eq!(
            origen_normalizado(&origen).as_deref(),
            Some(origen.as_str())
        );
        // Forma: esquema fijo, solo ASCII en minúsculas, sin ruta, usuario ni espacios.
        let resto = origen
            .strip_prefix("https://")
            .or_else(|| origen.strip_prefix("http://"))
            .expect("esquema web");
        assert!(
            resto
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-:".contains(&b)),
            "{origen:?}"
        );
        // `http` solo en la red local, nunca en el propio equipo (G11-16); y el puerto de omisión no
        // se escribe.
        if let Some(resto) = origen.strip_prefix("http://") {
            let host = resto.split(':').next().unwrap_or_default();
            assert!(tn_vault::es_red_local(host), "{origen:?}");
            assert!(host != "localhost" && host != "127.0.0.1", "{origen:?}");
            assert!(!origen.ends_with(":80"), "{origen:?}");
        } else {
            assert!(!origen.ends_with(":443"), "{origen:?}");
        }
    }
    assert!(aceptados > 50, "aceptados: {aceptados}");
}

#[test]
fn fuzz_medidor_y_generador_sin_panico() {
    let mut az = Azar::nuevo(0x6D65_6469_725F_3131);
    for _ in 0..5_000 {
        let largo = az.hasta(200);
        let s: String = (0..largo)
            .filter_map(|_| char::from_u32((az.siguiente() % 0x11_0000) as u32))
            .collect();
        let f = generator::medir(&s);
        assert!(f.bits.is_finite() && f.bits >= 0.0);
    }
    // Texto pensado para el medidor: mayúsculas que cambian de largo al pasar a minúsculas,
    // secuencias en los bordes del rango de caracteres y patrones al final.
    for s in [
        "İİİİqwerty",
        "\u{10FFFF}\u{10FFFE}\u{10FFFD}",
        "\0\u{1}\u{2}\u{3}",
        "ßqwertyuiopß",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "poiuytrewq",
        "passwor",
    ] {
        let _ = generator::medir(s);
    }
    // El generador con todas las combinaciones de opciones y largos extremos.
    for bits in 0u32..32 {
        for largo in [0usize, 1, 7, 8, 9, 128, 129, usize::MAX] {
            let o = Opciones {
                largo,
                mayusculas: bits & 1 != 0,
                minusculas: bits & 2 != 0,
                digitos: bits & 4 != 0,
                simbolos: bits & 8 != 0,
                excluir_confusos: bits & 16 != 0,
            };
            if let Ok(c) = generator::generar(&o) {
                assert_eq!(c.expose().chars().count(), largo);
                assert!((8..=128).contains(&largo));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Datos manipulados en disco
// ---------------------------------------------------------------------------------------------

const MAESTRA: &str = "frase maestra de la revisión G11";

/// Una sola derivación real (64 MiB) para todas las comprobaciones de manipulación.
#[test]
fn registros_manipulados_en_disco_nunca_abren_ni_entran_en_panico() {
    let (boveda, cabecera, hoja) = Boveda::crear(MAESTRA, true).unwrap();
    let hoja = hoja.unwrap();
    let claro = cred("Banco", "https://banco.ejemplo.com", "ana", "s3creta", "")
        .a_bytes()
        .unwrap();
    let e1 = boveda.cifrar_elemento(1, claro.como_bytes()).unwrap();
    let e2 = boveda.cifrar_elemento(2, claro.como_bytes()).unwrap();

    // 1. Cada bit de la IK envuelta y de los datos: alterarlo siempre falla.
    for (nombre, largo) in [("ik", e1.ik_envuelta.len()), ("datos", e1.datos.len())] {
        for pos in 0..largo {
            for bit in 0..8 {
                let mut malo = e1.clone();
                let campo = if nombre == "ik" {
                    &mut malo.ik_envuelta
                } else {
                    &mut malo.datos
                };
                campo[pos] ^= 1 << bit;
                assert!(
                    boveda.descifrar_elemento(1, &malo).is_err(),
                    "{nombre} byte {pos} bit {bit}"
                );
            }
        }
    }

    // 2. Truncar o alargar cualquiera de los dos blobs falla sin pánico.
    for corte in 0..e1.datos.len() {
        let malo = ElementoCifrado {
            ik_envuelta: e1.ik_envuelta.clone(),
            datos: e1.datos[..corte].to_vec(),
        };
        assert!(boveda.descifrar_elemento(1, &malo).is_err());
    }
    for corte in 0..e1.ik_envuelta.len() {
        let malo = ElementoCifrado {
            ik_envuelta: e1.ik_envuelta[..corte].to_vec(),
            datos: e1.datos.clone(),
        };
        assert!(boveda.descifrar_elemento(1, &malo).is_err());
    }
    let mut largo = e1.clone();
    largo.datos.push(0);
    assert!(boveda.descifrar_elemento(1, &largo).is_err());

    // 3. Mover la fila a otro id, o cruzar la IK de una fila con los datos de otra.
    assert!(boveda.descifrar_elemento(2, &e1).is_err());
    assert!(boveda.descifrar_elemento(u64::MAX, &e1).is_err());
    let cruzado = ElementoCifrado {
        ik_envuelta: e2.ik_envuelta.clone(),
        datos: e1.datos.clone(),
    };
    assert!(boveda.descifrar_elemento(1, &cruzado).is_err());
    assert!(boveda.descifrar_elemento(2, &cruzado).is_err());

    // 4. Usar un blob en el papel de otro: la VK envuelta como IK, la IK como datos, etc.
    for (ik, datos) in [
        (&cabecera.vk_envuelta, &e1.datos),
        (&e1.ik_envuelta, &e1.ik_envuelta),
        (&e1.datos, &e1.datos),
        (cabecera.vk_recuperacion.as_ref().unwrap(), &e1.datos),
    ] {
        let malo = ElementoCifrado {
            ik_envuelta: ik.clone(),
            datos: datos.clone(),
        };
        assert!(boveda.descifrar_elemento(1, &malo).is_err());
    }

    // 5. Cabecera: cruzar la envoltura de la maestra con la de la hoja no abre con ninguna.
    let mut cruzada = cabecera.clone();
    cruzada.vk_recuperacion = Some(cabecera.vk_envuelta.clone());
    assert_eq!(
        Boveda::abrir_con_recuperacion(&hoja.texto(), &cruzada).unwrap_err(),
        ErrorBoveda::ClaveIncorrecta
    );
    // La IK de un elemento puesta como VK envuelta de la hoja tampoco (otra clave y otro AAD).
    let mut con_ik = cabecera.clone();
    con_ik.vk_recuperacion = Some(e1.ik_envuelta.clone());
    assert!(Boveda::abrir_con_recuperacion(&hoja.texto(), &con_ik).is_err());
    // Envolturas vacías o de un byte: error, no pánico.
    for corto in [vec![], vec![1], vec![1; 40], vec![2; 73]] {
        let mut c = cabecera.clone();
        c.vk_recuperacion = Some(corto);
        assert!(Boveda::abrir_con_recuperacion(&hoja.texto(), &c).is_err());
    }

    // 6. Rebaja de parámetros: por debajo del piso se rechaza antes de derivar; dentro del
    //    rango pero distintos de los reales, la clave derivada es otra y no abre.
    let mut rebajada = cabecera.clone();
    rebajada.kdf.m_kib = 8;
    rebajada.kdf.t = 1;
    assert_eq!(
        Boveda::abrir(MAESTRA, &rebajada).unwrap_err(),
        ErrorBoveda::ParametrosFueraDeRango
    );
    let mut piso = cabecera.clone();
    piso.kdf.m_kib = 19 * 1024;
    piso.kdf.t = 2;
    assert_eq!(
        Boveda::abrir(MAESTRA, &piso).unwrap_err(),
        ErrorBoveda::ClaveIncorrecta
    );
    let mut enorme = cabecera.clone();
    enorme.kdf.m_kib = u32::MAX;
    let t = Instant::now();
    assert_eq!(
        Boveda::abrir(MAESTRA, &enorme).unwrap_err(),
        ErrorBoveda::ParametrosFueraDeRango
    );
    assert!(t.elapsed() < Duration::from_millis(200), "no debe derivar");

    // 7. Sigue abriendo lo legítimo, con la maestra y con la hoja.
    let otra = Boveda::abrir_con_recuperacion(&hoja.texto(), &cabecera).unwrap();
    assert_eq!(
        otra.descifrar_elemento(1, &e1).unwrap().como_bytes(),
        claro.como_bytes()
    );
    assert_eq!(
        otra.etiqueta_origen("https://banco.ejemplo.com").unwrap(),
        boveda.etiqueta_origen("https://banco.ejemplo.com").unwrap()
    );
}

/// El índice ciego distingue orígenes parecidos: no hay normalización escondida que los junte.
#[test]
fn indice_ciego_no_junta_origenes_parecidos() {
    let (boveda, _, _) = Boveda::crear(MAESTRA, false).unwrap();
    let parecidos = [
        "https://banco.ejemplo.com",
        "https://banco.ejemplo.com:8443",
        "https://www.banco.ejemplo.com",
        "https://banco.ejemplo.com.malo.com",
        "https://banco.ejernplo.com",
        "http://localhost",
        "https://localhost",
        "https://BANCO.ejemplo.com",
        "https://banco.ejemplo.com/",
        "https://banco.ejemplo.com ",
        "",
    ];
    let etiquetas: Vec<_> = parecidos
        .iter()
        .map(|o| boveda.etiqueta_origen(o).unwrap())
        .collect();
    for i in 0..etiquetas.len() {
        for j in i + 1..etiquetas.len() {
            assert_ne!(
                etiquetas[i], etiquetas[j],
                "{} y {}",
                parecidos[i], parecidos[j]
            );
        }
    }
}

/// Reglas de origen que el rellenado da por ciertas (amenaza 4 del diseño).
#[test]
fn origen_normalizado_ataques_de_parecido() {
    let n = |u: &str| origen_normalizado(u);
    // El host real es el que sigue al último '@'; el anterior es usuario.
    assert_eq!(
        n("https://banco.com:443@malo.com/").as_deref(),
        Some("https://malo.com")
    );
    // Barra invertida, espacios, tabuladores, saltos y caracteres de control: fuera.
    for malo in [
        "https://banco.com\\.malo.com",
        "https://banco.com\t.malo.com",
        "https://banco.com\u{0}.malo.com",
        "https://banco.com\u{A0}.malo.com",
        "https://banco.com\u{2028}.malo.com",
    ] {
        assert_eq!(n(malo), None, "{malo:?}");
    }
    // Punto de ancho completo, punto final, guion bajo, porcentaje e IPv6: fuera.
    for malo in [
        "https://banco\u{FF0E}com",
        "https://banco.com.",
        "https://ban_co.com",
        "https://banco%2ecom",
        "https://[::ffff:127.0.0.1]",
    ] {
        assert_eq!(n(malo), None, "{malo:?}");
    }
    // `http` nunca en internet ni en el propio equipo (G11-16); ni subdominios ni variantes numéricas.
    for malo in [
        "http://localhost",
        "http://localhost:3000",
        "http://127.0.0.1",
        "http://127.0.0.1:8080/x",
        "http://localhost.malo.com",
        "http://127.0.0.1.malo.com",
        "http://127.1",
        "http://2130706433",
        "http://0x7f000001",
        "http://localhost@malo.com",
    ] {
        assert_eq!(n(malo), None, "{malo:?}");
    }
}
