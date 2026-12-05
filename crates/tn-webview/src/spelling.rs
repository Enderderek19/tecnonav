//! Sugerencias de ortografía del corrector de Windows (`ISpellChecker`), el mismo que usa el motor
//! para subrayar. El motor anuncia sus elementos de ortografía en el clic derecho pero no da su
//! texto (WebView2Feedback #2340), así que se pide aquí.
//!
//! Todo es local: ninguna palabra sale del equipo ni va a registros. Se llama desde un hilo aparte:
//! crear el corrector puede arrancar el proceso de Windows que lo atiende.

use windows::{
    Win32::{
        Globalization::{
            GetUserPreferredUILanguages, ISpellChecker, ISpellCheckerFactory, MUI_LANGUAGE_NAME,
            SpellCheckerFactory,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, IEnumString,
        },
    },
    core::{HSTRING, PWSTR, Result},
};

/// Largo máximo de una palabra, en caracteres.
pub(crate) const MAX_WORD: usize = 64;
/// Cuántas sugerencias se ofrecen.
pub const MAX_SUGGESTIONS: usize = 5;
/// Idioma si ninguno de los de la persona tiene corrector.
const FALLBACK: &str = "es-ES";

/// Sugerencias para `word`, la mejor primero, sin repetidas. Vacío si no hay corrector. Bloquea
/// mientras el corrector responde: nunca desde el hilo de interfaz.
pub fn suggestions(word: &str) -> Vec<String> {
    if word.is_empty() || word.chars().count() > MAX_WORD {
        return Vec::new();
    }
    // SAFETY: sin punteros; se empareja con `CoUninitialize` solo si tuvo éxito.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let found = ask(word).unwrap_or_else(|err| {
        log::info!(
            "ortografía: el corrector de Windows no respondió ({:#x})",
            err.code().0
        );
        Vec::new()
    });
    if com.is_ok() {
        // SAFETY: empareja el `CoInitializeEx` de arriba; `ask` ya soltó sus interfaces.
        unsafe { CoUninitialize() };
    }
    found
}

fn ask(word: &str) -> Result<Vec<String>> {
    // SAFETY: clase y interfaz del sistema; sin punteros propios.
    let factory: ISpellCheckerFactory =
        unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }?;
    let mut tags = preferred_languages();
    tags.retain(|tag| supported(&factory, tag));
    if tags.is_empty() && supported(&factory, FALLBACK) {
        tags.push(FALLBACK.to_owned());
    }
    let mut lists = Vec::new();
    for tag in &tags {
        // SAFETY: interfaz válida; la cadena vive durante la llamada.
        let checker: ISpellChecker = unsafe { factory.CreateSpellChecker(&HSTRING::from(tag)) }?;
        // SAFETY: interfaz válida; la cadena vive durante la llamada.
        let list = unsafe { checker.Suggest(&HSTRING::from(word)) }?;
        lists.push(read_list(&list, MAX_SUGGESTIONS * 2));
    }
    Ok(merge(word, &lists))
}

fn supported(factory: &ISpellCheckerFactory, tag: &str) -> bool {
    // SAFETY: interfaz válida; la cadena vive durante la llamada.
    unsafe { factory.IsSupported(&HSTRING::from(tag)) }.is_ok_and(|yes| yes.as_bool())
}

/// Idiomas de la persona en orden de preferencia.
fn preferred_languages() -> Vec<String> {
    let mut count = 0u32;
    let mut size = 0u32;
    // SAFETY: punteros a locales vivos; sin destino, Windows da el tamaño que hace falta.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size) }
        .is_err()
        || size == 0
        || size > 4096
    {
        return Vec::new();
    }
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: destino de `size` unidades, como lo pidió Windows; locales vivos.
    let read = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut size,
        )
    };
    if read.is_err() {
        return Vec::new();
    }
    split_multi(&buffer)
}

/// Cadenas de una lista terminada en doble cero. Lógica pura.
fn split_multi(buffer: &[u16]) -> Vec<String> {
    buffer
        .split(|&unit| unit == 0)
        .take_while(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

fn read_list(list: &IEnumString, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    while out.len() < max {
        let mut item = [PWSTR::null()];
        let mut got = 0u32;
        // SAFETY: interfaz válida; destinos vivos durante la llamada.
        let code = unsafe { list.Next(&mut item, Some(&mut got)) };
        if code.is_err() || got == 0 || item[0].is_null() {
            break;
        }
        // SAFETY: Windows entregó una cadena terminada en cero que hay que liberar.
        unsafe {
            if let Ok(text) = item[0].to_string() {
                out.push(text);
            }
            CoTaskMemFree(Some(item[0].0.cast()));
        }
    }
    out
}

/// Junta las sugerencias de cada idioma alternándolas, sin repetidas (sin mirar mayúsculas) y sin
/// la propia palabra. Lógica pura.
fn merge(word: &str, lists: &[Vec<String>]) -> Vec<String> {
    let mut seen = vec![word.to_lowercase()];
    let mut out = Vec::new();
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    for index in 0..longest {
        for list in lists {
            let Some(text) = list.get(index) else {
                continue;
            };
            let key = text.to_lowercase();
            let sane = !text.is_empty()
                && text.chars().count() <= MAX_WORD * 2
                && !text.chars().any(char::is_control);
            if sane && !seen.contains(&key) && out.len() < MAX_SUGGESTIONS {
                seen.push(key);
                out.push(text.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn junta_sin_repetir_y_alterna_idiomas() {
        let es = list(&["nacimiento", "Nacimiento", "nacimientos", "nocimiento"]);
        assert_eq!(
            merge("naciemiento", std::slice::from_ref(&es)),
            ["nacimiento", "nacimientos", "nocimiento"]
        );
        let en = list(&["nascent", "nacimiento"]);
        assert_eq!(
            merge("naciemiento", &[es, en]),
            ["nacimiento", "nascent", "nacimientos", "nocimiento"]
        );
    }

    #[test]
    fn no_sugiere_la_misma_palabra_ni_basura_y_tiene_tope() {
        assert!(merge("hola", &[list(&["Hola", "", "a\nb"])]).is_empty());
        let many: Vec<String> = (0..20).map(|i| format!("p{i}")).collect();
        assert_eq!(merge("x", &[many]).len(), MAX_SUGGESTIONS);
        assert!(merge("x", &[]).is_empty());
    }

    #[test]
    fn idiomas_en_lista_de_windows() {
        let raw: Vec<u16> = "es-CO\0en-US\0\0".encode_utf16().collect();
        assert_eq!(split_multi(&raw), ["es-CO", "en-US"]);
        assert!(split_multi(&[0, 0]).is_empty());
        assert!(split_multi(&[]).is_empty());
    }

    #[test]
    fn palabra_fuera_de_rango_no_se_consulta() {
        assert!(suggestions("").is_empty());
        assert!(suggestions(&"a".repeat(MAX_WORD + 1)).is_empty());
    }

    /// Con el corrector de Windows de verdad (depende de los idiomas instalados).
    #[test]
    #[ignore = "usa el corrector de Windows del equipo"]
    fn corrector_de_windows_real() {
        for round in 0..3 {
            let start = std::time::Instant::now();
            let found = std::thread::spawn(|| suggestions("naciemiento"))
                .join()
                .unwrap();
            println!(
                "ronda {round}: {} ms {found:?}",
                start.elapsed().as_millis()
            );
            assert_eq!(found.first().map(String::as_str), Some("nacimiento"));
        }
    }
}
