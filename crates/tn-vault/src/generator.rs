//! Generador de contraseñas y medidor de fortaleza (tarea G5, `docs/contrasenas.md` 2.11).
//!
//! Lógica pura, sin disco ni red. El azar sale solo de `getrandom` (generador seguro del sistema);
//! nunca de un generador sembrado. La elección de cada carácter es uniforme: se rechazan los
//! valores que caerían en la zona sobrante del módulo (muestreo por rechazo), sin `% n` directo.
//!
//! Pendiente: modo frase de varias palabras. Falta una lista de palabras con licencia clara.
//!
//! El medidor de contraseñas tecleadas por la persona es una estimación conservadora y simple.
//! No es `zxcvbn`: no usa diccionarios grandes ni busca todas las formas de predecir una clave.
//! Sirve para avisar, no para garantizar.

use std::fmt;

use zeroize::Zeroizing;

/// Largo mínimo permitido al generar.
pub const LARGO_MIN: usize = 8;
/// Largo máximo permitido al generar.
pub const LARGO_MAX: usize = 128;
/// Largo por omisión.
pub const LARGO_OMISION: usize = 20;

const MAYUSCULAS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const MINUSCULAS: &str = "abcdefghijklmnopqrstuvwxyz";
const DIGITOS: &str = "0123456789";
const SIMBOLOS: &str = "!@#$%^&*()-_=+[]{};:,.<>?/~|";
/// Caracteres fáciles de confundir al leer o copiar a mano.
const CONFUSOS: &str = "0Ool1I|";
/// Tope de intentos para cumplir "al menos uno de cada clase" (en la práctica basta 1 a 3).
const INTENTOS_MAX: usize = 10_000;

/// Fallos al generar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorGenerador {
    /// No se eligió ninguna clase de caracteres.
    SinClases,
    /// El largo está fuera de `LARGO_MIN..=LARGO_MAX`.
    LargoFueraDeRango,
    /// El largo no alcanza para poner un carácter de cada clase elegida.
    LargoInsuficiente,
    /// El generador seguro del sistema no respondió.
    Azar,
}

impl fmt::Display for ErrorGenerador {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let texto = match self {
            Self::SinClases => "Elija al menos un tipo de carácter.",
            Self::LargoFueraDeRango => "El largo debe estar entre 8 y 128 caracteres.",
            Self::LargoInsuficiente => "El largo no alcanza para los tipos de carácter elegidos.",
            Self::Azar => "No se pudo obtener azar seguro del sistema.",
        };
        f.write_str(texto)
    }
}

impl std::error::Error for ErrorGenerador {}

/// Opciones del generador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opciones {
    pub largo: usize,
    pub mayusculas: bool,
    pub minusculas: bool,
    pub digitos: bool,
    pub simbolos: bool,
    /// Excluye `0 O o l 1 I |`.
    pub excluir_confusos: bool,
}

impl Default for Opciones {
    fn default() -> Self {
        Self {
            largo: LARGO_OMISION,
            mayusculas: true,
            minusculas: true,
            digitos: true,
            simbolos: true,
            excluir_confusos: false,
        }
    }
}

impl Opciones {
    /// Alfabetos (uno por clase elegida), ya sin los caracteres excluidos.
    fn clases(&self) -> Vec<Vec<char>> {
        let mut clases = Vec::new();
        for (activa, base) in [
            (self.mayusculas, MAYUSCULAS),
            (self.minusculas, MINUSCULAS),
            (self.digitos, DIGITOS),
            (self.simbolos, SIMBOLOS),
        ] {
            if activa {
                let letras: Vec<char> = base
                    .chars()
                    .filter(|c| !(self.excluir_confusos && CONFUSOS.contains(*c)))
                    .collect();
                if !letras.is_empty() {
                    clases.push(letras);
                }
            }
        }
        clases
    }

    fn validar(&self) -> Result<Vec<Vec<char>>, ErrorGenerador> {
        let clases = self.clases();
        if clases.is_empty() {
            return Err(ErrorGenerador::SinClases);
        }
        if !(LARGO_MIN..=LARGO_MAX).contains(&self.largo) {
            return Err(ErrorGenerador::LargoFueraDeRango);
        }
        if self.largo < clases.len() {
            return Err(ErrorGenerador::LargoInsuficiente);
        }
        Ok(clases)
    }

    /// Entropía en bits de lo que generaría con estas opciones: `largo × log2(alfabeto)`.
    /// Es un poco optimista porque exigir una de cada clase la reduce muy poco.
    pub fn entropia_bits(&self) -> Result<f64, ErrorGenerador> {
        let clases = self.validar()?;
        let total: usize = clases.iter().map(Vec::len).sum();
        Ok(self.largo as f64 * (total as f64).log2())
    }
}

/// Contraseña generada. Se borra de la memoria al soltarse y `Debug` no la muestra.
pub struct ContrasenaGenerada(Zeroizing<String>);

impl ContrasenaGenerada {
    /// Texto de la contraseña. Quien lo llame debe tratarlo como secreto.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ContrasenaGenerada {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ContrasenaGenerada(***)")
    }
}

/// Entero uniforme en `0..n` por rechazo. `n` debe ser mayor que 0.
fn al_azar_menor_que(n: usize) -> Result<usize, ErrorGenerador> {
    debug_assert!(n > 0 && n <= u32::MAX as usize);
    let n = n as u64;
    let rango = 1u64 << 32;
    // Zona aceptada: el mayor múltiplo de n que cabe en 2^32. Lo demás se descarta.
    let zona = rango - rango % n;
    loop {
        let v = u64::from(getrandom::u32().map_err(|_| ErrorGenerador::Azar)?);
        if v < zona {
            return Ok((v % n) as usize);
        }
    }
}

/// Genera una contraseña con las opciones dadas.
///
/// Cada carácter se elige uniforme del alfabeto unido. Para exigir al menos uno de cada clase se
/// genera completa y se rechaza si falta alguna (reintento), sin colocar caracteres a mano.
pub fn generar(opciones: &Opciones) -> Result<ContrasenaGenerada, ErrorGenerador> {
    let clases = opciones.validar()?;
    let alfabeto: Vec<char> = clases.iter().flatten().copied().collect();
    for _ in 0..INTENTOS_MAX {
        let mut texto = Zeroizing::new(String::with_capacity(opciones.largo));
        for _ in 0..opciones.largo {
            texto.push(alfabeto[al_azar_menor_que(alfabeto.len())?]);
        }
        let completa = clases
            .iter()
            .all(|clase| texto.chars().any(|c| clase.contains(&c)));
        if completa {
            return Ok(ContrasenaGenerada(texto));
        }
    }
    // Inalcanzable en la práctica con largo >= 8; se devuelve error en vez de relajar la regla.
    Err(ErrorGenerador::LargoInsuficiente)
}

/// Nivel de fortaleza.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Nivel {
    Debil,
    Aceptable,
    Fuerte,
    MuyFuerte,
}

impl Nivel {
    /// Nivel según bits de entropía estimada.
    pub fn desde_bits(bits: f64) -> Self {
        if bits < 40.0 {
            Self::Debil
        } else if bits < 60.0 {
            Self::Aceptable
        } else if bits < 80.0 {
            Self::Fuerte
        } else {
            Self::MuyFuerte
        }
    }
}

/// Resultado del medidor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fortaleza {
    pub bits: f64,
    pub nivel: Nivel,
}

/// Filas de teclado y palabras muy comunes. Estimación mínima, no un diccionario.
const PATRONES: &[&str] = &[
    "qwertyuiop",
    "asdfghjkl",
    "zxcvbnm",
    "qazwsx",
    "1qaz2wsx",
    "password",
    "contrasena",
    "contraseña",
    "admin",
    "letmein",
    "welcome",
    "iloveyou",
    "abc123",
    "tecnonav",
];

/// Estima la fortaleza de una contraseña tecleada por la persona.
///
/// Método: tamaño del alfabeto según las clases presentes (minúsculas 26, mayúsculas 26,
/// dígitos 10, símbolos 33, otros 100) y un largo efectivo que cuenta menos los caracteres
/// repetidos, las secuencias (`1234`, `abcd`, `4321`) y los patrones de teclado o palabras
/// comunes. Es conservador: prefiere subestimar. No es `zxcvbn`.
pub fn medir(contrasena: &str) -> Fortaleza {
    // Copias que se borran al terminar: aquí entra la clave maestra al crearla.
    let chars: Zeroizing<Vec<char>> = Zeroizing::new(contrasena.chars().collect());
    if chars.is_empty() {
        return Fortaleza {
            bits: 0.0,
            nivel: Nivel::Debil,
        };
    }
    let mut pool: f64 = 0.0;
    if chars.iter().any(|c| c.is_ascii_lowercase()) {
        pool += 26.0;
    }
    if chars.iter().any(|c| c.is_ascii_uppercase()) {
        pool += 26.0;
    }
    if chars.iter().any(|c| c.is_ascii_digit()) {
        pool += 10.0;
    }
    if chars
        .iter()
        .any(|c| c.is_ascii() && !c.is_ascii_alphanumeric())
    {
        pool += 33.0;
    }
    if chars.iter().any(|c| !c.is_ascii()) {
        pool += 100.0;
    }

    let mut peso = vec![1.0_f64; chars.len()];
    marcar_repetidos(&chars, &mut peso);
    marcar_secuencias(&chars, &mut peso);
    marcar_patrones(&chars, &mut peso);
    let efectivo: f64 = peso.iter().sum();

    let bits = efectivo * pool.log2();
    let mut nivel = Nivel::desde_bits(bits);
    // Un largo corto nunca pasa de aceptable, por mucha variedad que tenga.
    if chars.len() < 8 {
        nivel = Nivel::Debil;
    } else if chars.len() < 12 && nivel > Nivel::Aceptable {
        nivel = Nivel::Aceptable;
    }
    Fortaleza { bits, nivel }
}

/// Un carácter igual al anterior o ya visto muchas veces aporta casi nada.
fn marcar_repetidos(chars: &[char], peso: &mut [f64]) {
    for i in 1..chars.len() {
        if chars[i] == chars[i - 1] {
            peso[i] = peso[i].min(0.1);
        }
    }
    // Un carácter que aparece más de 3 veces: las apariciones extra pesan poco.
    for (i, c) in chars.iter().enumerate() {
        let antes = chars[..i].iter().filter(|x| *x == c).count();
        if antes >= 3 {
            peso[i] = peso[i].min(0.25);
        }
    }
}

/// Corridas de 3 o más caracteres consecutivos (ascendentes o descendentes, por código).
/// Los dos primeros pesan normal; los siguientes casi nada.
fn marcar_secuencias(chars: &[char], peso: &mut [f64]) {
    let mut i = 0;
    while i + 1 < chars.len() {
        let paso = chars[i + 1] as i64 - chars[i] as i64;
        if paso == 1 || paso == -1 {
            let mut fin = i + 1;
            while fin + 1 < chars.len() && chars[fin + 1] as i64 - chars[fin] as i64 == paso {
                fin += 1;
            }
            if fin - i + 1 >= 3 {
                for p in &mut peso[i + 2..=fin] {
                    *p = p.min(0.1);
                }
                peso[i + 1] = peso[i + 1].min(0.25);
            }
            i = fin;
        } else {
            i += 1;
        }
    }
}

/// Subcadenas de 4 o más caracteres que coinciden (sin mayúsculas, en ambos sentidos) con filas de
/// teclado o palabras comunes: todo el tramo pesa poco.
fn marcar_patrones(chars: &[char], peso: &mut [f64]) {
    let minus: Zeroizing<Vec<char>> =
        Zeroizing::new(chars.iter().flat_map(|c| c.to_lowercase()).collect());
    // `to_lowercase` puede cambiar la cantidad de caracteres; en ese caso no se analiza.
    if minus.len() != chars.len() {
        return;
    }
    for patron in PATRONES {
        let directo: Vec<char> = patron.chars().collect();
        let inverso: Vec<char> = directo.iter().rev().copied().collect();
        for modelo in [&directo, &inverso] {
            let n = modelo.len();
            // Ventanas de 4 dentro del patrón: cualquier tramo de 4 o más cuenta.
            let mut i = 0;
            while i + 4 <= minus.len() {
                let mut largo = 0;
                for inicio in 0..=n.saturating_sub(4) {
                    let mut k = 0;
                    while i + k < minus.len()
                        && inicio + k < n
                        && minus[i + k] == modelo[inicio + k]
                    {
                        k += 1;
                    }
                    largo = largo.max(k);
                }
                if largo >= 4 {
                    for p in &mut peso[i..i + largo] {
                        *p = p.min(0.25);
                    }
                    i += largo;
                } else {
                    i += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn con(f: impl FnOnce(&mut Opciones)) -> Opciones {
        let mut o = Opciones::default();
        f(&mut o);
        o
    }

    #[test]
    fn respeta_largo_y_clases() {
        for largo in [8, 20, 64, 128] {
            let o = con(|o| o.largo = largo);
            let c = generar(&o).unwrap();
            let t = c.expose();
            assert_eq!(t.chars().count(), largo);
            assert!(t.chars().any(|c| c.is_ascii_uppercase()));
            assert!(t.chars().any(|c| c.is_ascii_lowercase()));
            assert!(t.chars().any(|c| c.is_ascii_digit()));
            assert!(t.chars().any(|c| SIMBOLOS.contains(c)));
        }
    }

    #[test]
    fn solo_usa_las_clases_elegidas() {
        let o = con(|o| {
            o.mayusculas = false;
            o.simbolos = false;
            o.largo = 64;
        });
        let c = generar(&o).unwrap();
        assert!(
            c.expose()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        );
    }

    #[test]
    fn nunca_usa_caracteres_excluidos() {
        let o = con(|o| {
            o.excluir_confusos = true;
            o.largo = 128;
        });
        for _ in 0..300 {
            let c = generar(&o).unwrap();
            assert!(!c.expose().chars().any(|c| CONFUSOS.contains(c)));
        }
    }

    #[test]
    fn opciones_imposibles_dan_error() {
        let sin = con(|o| {
            o.mayusculas = false;
            o.minusculas = false;
            o.digitos = false;
            o.simbolos = false;
        });
        assert_eq!(generar(&sin).unwrap_err(), ErrorGenerador::SinClases);
        assert_eq!(
            generar(&con(|o| o.largo = 7)).unwrap_err(),
            ErrorGenerador::LargoFueraDeRango
        );
        assert_eq!(
            generar(&con(|o| o.largo = 129)).unwrap_err(),
            ErrorGenerador::LargoFueraDeRango
        );
        assert_eq!(sin.entropia_bits().unwrap_err(), ErrorGenerador::SinClases);
    }

    #[test]
    fn dos_generaciones_son_distintas() {
        let o = Opciones::default();
        let a = generar(&o).unwrap();
        let b = generar(&o).unwrap();
        assert_ne!(a.expose(), b.expose());
    }

    #[test]
    fn debug_no_muestra_la_contrasena() {
        let c = generar(&Opciones::default()).unwrap();
        let texto = format!("{c:?}");
        assert!(!texto.contains(c.expose()));
        assert!(texto.contains("***"));
    }

    #[test]
    fn rechazo_uniforme_con_n_que_no_divide_2_a_32() {
        // n = 3 no divide 2^32: un `% n` directo sesgaría; con rechazo no.
        let mut cuentas = [0u32; 3];
        let muestras = 90_000;
        for _ in 0..muestras {
            cuentas[al_azar_menor_que(3).unwrap()] += 1;
        }
        let esperado = f64::from(muestras) / 3.0;
        let chi: f64 = cuentas
            .iter()
            .map(|&c| (f64::from(c) - esperado).powi(2) / esperado)
            .sum();
        // 2 grados de libertad: el valor crítico con p = 0,001 es 13,8.
        assert!(chi < 20.0, "chi-cuadrado {chi}");
    }

    #[test]
    fn distribucion_aproximadamente_uniforme_en_100_000_muestras() {
        // Alfabeto de 10 dígitos, 800 contraseñas de 128 = 102 400 caracteres.
        // Chi-cuadrado con 9 grados de libertad: crítico p = 0,001 es 27,9. Se usa 40 para que
        // la prueba casi nunca falle por azar (p < 0,00002) y aun así detecte un sesgo real.
        let o = Opciones {
            largo: 128,
            mayusculas: false,
            minusculas: false,
            digitos: true,
            simbolos: false,
            excluir_confusos: false,
        };
        let mut cuentas = [0u32; 10];
        let mut total = 0u32;
        for _ in 0..800 {
            let c = generar(&o).unwrap();
            for ch in c.expose().chars() {
                cuentas[ch.to_digit(10).unwrap() as usize] += 1;
                total += 1;
            }
        }
        assert!(total >= 100_000);
        let esperado = f64::from(total) / 10.0;
        let chi: f64 = cuentas
            .iter()
            .map(|&c| (f64::from(c) - esperado).powi(2) / esperado)
            .sum();
        assert!(chi < 40.0, "chi-cuadrado {chi}, cuentas {cuentas:?}");
    }

    #[test]
    fn entropia_del_generado() {
        let o = Opciones::default();
        let bits = o.entropia_bits().unwrap();
        // 20 × log2(90) ≈ 129,8 bits (26 + 26 + 10 + 28 símbolos).
        assert!((bits - 20.0 * 90f64.log2()).abs() < 1e-9);
        assert_eq!(Nivel::desde_bits(bits), Nivel::MuyFuerte);
    }

    #[test]
    fn medidor_numerica_larga_es_debil() {
        assert_eq!(medir("123456789012").nivel, Nivel::Debil);
        assert_eq!(medir("").nivel, Nivel::Debil);
        assert_eq!(medir("aB3$").nivel, Nivel::Debil);
    }

    #[test]
    fn medidor_generada_de_20_es_fuerte_o_mas() {
        for _ in 0..50 {
            let c = generar(&Opciones::default()).unwrap();
            assert!(medir(c.expose()).nivel >= Nivel::Fuerte);
        }
    }

    #[test]
    fn medidor_penaliza_secuencias_y_repeticiones() {
        let al_azar = medir("kT7#vQ2!mZ9@");
        let con_secuencia = medir("kT7#abcdefgh");
        assert!(con_secuencia.bits < al_azar.bits);
        assert!(medir("aaaaaaaaaaaa").nivel == Nivel::Debil);
        assert!(medir("abcdefghijkl").nivel == Nivel::Debil);
        assert!(medir("4321876509").bits < medir("4827163950").bits);
    }

    #[test]
    fn medidor_penaliza_patrones_de_teclado_y_palabras() {
        assert_eq!(medir("qwertyuiop").nivel, Nivel::Debil);
        assert_eq!(medir("Password1234").nivel, Nivel::Debil);
        assert!(medir("QWERTYuiopAS").bits < medir("mXrTvYuiopAS").bits);
    }

    #[test]
    fn medidor_frase_larga_con_variedad_sube() {
        let f = medir("Mi gato bebe leche 7 veces al dia!");
        assert!(f.nivel >= Nivel::Fuerte);
    }
}
