//! Lista compacta de amenazas: huellas de 64 bits de cada regla `||sitio[/ruta]^`.
//!
//! Las listas de malware y phishing son casi solo reglas de sitio o de sitio más ruta exacta
//! (150 000 en las listas por defecto). Guardarlas en el motor de `adblock` costaba decenas de
//! MB en el proceso del navegador; aquí cada regla ocupa 8 bytes en un vector ordenado.
//!
//! Qué se entiende:
//! - `||sitio^`: el sitio y sus subdominios, con cualquier ruta.
//! - `||sitio/ruta^`: esa ruta (sin distinguir mayúsculas) seguida de un separador o del final.
//! - `||sitio/ruta`, sin `^`: igual que la anterior. Las listas por defecto no traen ninguna.
//! - Opciones tras `$` (`$all`, `$document`...): se ignoran; una amenaza se detiene siempre.
//!
//! Qué se descarta (se cuenta en [`ThreatSet::skipped`]): comodines `*`, excepciones `@@`,
//! reglas cosméticas y cualquier otra forma. Una huella repetida solo produce un bloqueo de
//! más (probabilidad del orden de 1 en 10^14 por consulta), nunca deja pasar una amenaza listada.

/// Formato del archivo de caché: firma y versión, cantidad de huellas, reglas descartadas y
/// cantidad de sitios con reglas de ruta; luego las huellas y después las de esos sitios.
// TNA2: claves de regla sin ensanchar (2026-11-24). TNA3: más los sitios con reglas de ruta
// (R7, 2026-11-24). Un archivo de una versión anterior se rehace desde las listas.
const MAGIC: &[u8; 4] = b"TNA3";
const HEADER_LEN: usize = 16;
/// Más huellas que esto no viene de las listas por defecto: se rechaza la caché.
const MAX_ENTRIES: usize = 4_000_000;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ThreatSet {
    /// Huellas ordenadas y sin repetir.
    hashes: Vec<u64>,
    /// Índice de cubetas por los bits altos de la huella (se arma al cargar, no se guarda):
    /// `index[b]..index[b + 1]` es el tramo de `hashes` con esa cubeta. Las huellas se reparten
    /// de forma pareja, así que cada consulta toca unas pocas huellas en vez de recorrer una
    /// búsqueda binaria de ~17 pasos. Pesa unos 128 KB con las listas por defecto.
    index: Vec<u32>,
    /// Desplazamiento que lleva una huella a su cubeta (`64 - bits`).
    shift: u32,
    skipped: usize,
    /// Huellas de los sitios que tienen al menos una regla `sitio/ruta`, ordenadas y sin
    /// repetir (unos 500 con las listas por defecto). Solo para esos sitios se recorre la ruta
    /// de la dirección; para los demás basta la huella del sitio (R7).
    path_hosts: Vec<u64>,
}

/// Huellas por cubeta que busca el índice y tope de bits del índice (2^15 cubetas).
const PER_BUCKET: usize = 4;
const MAX_INDEX_BITS: u32 = 15;

/// FNV-1a de 64 bits. Estable entre versiones de Rust (la caché se guarda en disco).
fn fnv1a(parts: &[&[u8]]) -> u64 {
    let mut hash = FNV_OFFSET;
    for part in parts {
        for byte in *part {
            hash = fnv_step(hash, *byte);
        }
    }
    hash
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// Un byte más del FNV-1a: permite seguir un cálculo sin repetir el prefijo.
#[inline]
fn fnv_step(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
}

/// FNV-1a del texto pasado a minúsculas ASCII, sin crear la copia.
fn fnv_lower(text: &str) -> u64 {
    text.bytes()
        .fold(FNV_OFFSET, |h, b| fnv_step(h, b.to_ascii_lowercase()))
}

/// `text` sin `prefix` (ASCII en minúsculas), sin distinguir mayúsculas del prefijo.
fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.as_bytes().get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix.as_bytes())
        .then(|| &text[prefix.len()..])
}

/// Separador de las listas (`^`): todo lo que no es letra, cifra ni `_ - . %`.
fn is_separator(byte: u8) -> bool {
    !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'%'))
}

/// Opciones que no estrechan la regla: bloquear el sitio o la ruta entera sigue siendo lo que
/// dice. Cualquier otra (`domain=`, `third-party`, `badfilter`, tipos de recurso…) limita a
/// qué se aplica, y tratarla como bloqueo total bloquearía más de lo escrito.
const PLAIN_OPTIONS: &[&str] = &["all", "document", "doc", "important"];

/// Texto de la regla entre `||` y el `^` final (sin opciones), en minúsculas, o `None` si no
/// es de las que se entienden.
///
/// Las opciones van después del último `$` (la ruta puede traer `$` propios). Una regla con
/// opciones que no son de [`PLAIN_OPTIONS`], o con `^` o `*` en medio, se descarta entera:
/// cortarla en el primer `^` o `$` la convertía en un bloqueo del sitio completo.
fn rule_key(line: &str) -> Option<String> {
    let body = line.strip_prefix("||")?;
    let (pattern, options) = match body.rsplit_once('$') {
        Some((pattern, options)) if looks_like_options(options) => (pattern, options),
        _ => (body, ""),
    };
    if !options.is_empty()
        && !options.split(',').all(|option| {
            PLAIN_OPTIONS
                .iter()
                .any(|plain| option.eq_ignore_ascii_case(plain))
        })
    {
        return None;
    }
    let pattern = pattern.strip_suffix('|').unwrap_or(pattern);
    let key = pattern.strip_suffix('^').unwrap_or(pattern);
    // El motor entrega el host en punycode: una clave no ASCII nunca coincidiría.
    if key.is_empty()
        || !key.is_ascii()
        || key.contains(['*', '^'])
        || key.contains(char::is_whitespace)
    {
        return None;
    }
    let (host, _) = key.split_once(['/', '?']).unwrap_or((key, ""));
    if host.is_empty() || host.contains(':') {
        return None;
    }
    Some(key.to_ascii_lowercase())
}

/// ¿Parece una lista de opciones (`all`, `domain=a.com|b.com`, `~third-party`)?
fn looks_like_options(text: &str) -> bool {
    !text.is_empty()
        && text.split(',').all(|option| {
            !option.is_empty()
                && option
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_=~|.".contains(&b))
        })
}

/// Arma un [`ThreatSet`] lista por lista: cada texto se puede soltar apenas se pasan sus
/// huellas, sin tener todas las listas en memoria a la vez (N4).
#[derive(Default)]
pub(crate) struct ThreatSetBuilder {
    hashes: Vec<u64>,
    path_hosts: Vec<u64>,
    skipped: usize,
}

impl ThreatSetBuilder {
    pub(crate) fn add_list(&mut self, list: &str) {
        for line in list.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
                continue;
            }
            match rule_key(line) {
                Some(key) => {
                    self.hashes.push(fnv1a(&[key.as_bytes()]));
                    if let Some((host, _)) = key.split_once(['/', '?']) {
                        self.path_hosts.push(fnv1a(&[host.as_bytes()]));
                    }
                }
                None => self.skipped += 1,
            }
        }
    }

    pub(crate) fn finish(self) -> ThreatSet {
        let Self {
            mut hashes,
            mut path_hosts,
            skipped,
        } = self;
        for list in [&mut hashes, &mut path_hosts] {
            list.sort_unstable();
            list.dedup();
            list.shrink_to_fit();
        }
        ThreatSet::with_index(hashes, path_hosts, skipped)
    }
}

impl ThreatSet {
    #[cfg(test)]
    pub(crate) fn from_lists(lists: &[&str]) -> Self {
        let mut builder = ThreatSetBuilder::default();
        for list in lists {
            builder.add_list(list);
        }
        builder.finish()
    }

    /// Arma el conjunto y su índice de cubetas. `hashes` y `path_hosts` deben venir ordenados y
    /// sin repetidos.
    fn with_index(hashes: Vec<u64>, path_hosts: Vec<u64>, skipped: usize) -> Self {
        let mut bits = 1;
        while bits < MAX_INDEX_BITS && (hashes.len() >> bits) > PER_BUCKET {
            bits += 1;
        }
        let shift = 64 - bits;
        let buckets = 1usize << bits;
        // `index[b]` = cuántas huellas tienen cubeta menor que `b`.
        let mut index = vec![0u32; buckets + 1];
        for hash in &hashes {
            index[(hash >> shift) as usize + 1] += 1;
        }
        for b in 0..buckets {
            index[b + 1] += index[b];
        }
        Self {
            hashes,
            index,
            shift,
            skipped,
            path_hosts,
        }
    }

    /// Reglas que no se pudieron representar.
    pub(crate) fn skipped(&self) -> usize {
        self.skipped
    }

    pub(crate) fn len(&self) -> usize {
        self.hashes.len()
    }

    /// ¿Está la huella? Busca solo en su cubeta.
    #[inline]
    fn has(&self, hash: u64) -> bool {
        let bucket = (hash >> self.shift) as usize;
        let (Some(&from), Some(&to)) = (self.index.get(bucket), self.index.get(bucket + 1)) else {
            return false;
        };
        self.hashes
            .get(from as usize..to as usize)
            .is_some_and(|slice| slice.binary_search(&hash).is_ok())
    }

    /// ¿La dirección `http`/`https` coincide con alguna regla? Otras direcciones: no.
    pub(crate) fn matches(&self, url: &str) -> bool {
        if self.hashes.is_empty() {
            return false;
        }
        // Sin copias: el prefijo se compara sin distinguir mayúsculas y las huellas se calculan
        // sobre los bytes pasados a minúsculas. Mismos cortes y mismas huellas que la versión
        // de referencia, sin reservar memoria por consulta.
        let rest = strip_prefix_ci(url, "https://").or_else(|| strip_prefix_ci(url, "http://"));
        let Some(rest) = rest else {
            return false;
        };
        let rest = rest.split('#').next().unwrap_or(rest);
        let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_end);
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = if host.starts_with('[') {
            host.split_inclusive(']').next().unwrap_or(host)
        } else {
            host.split(':').next().unwrap_or(host)
        };
        let host = host.trim_end_matches('.');
        if host.is_empty() {
            return false;
        }
        let tail = tail.as_bytes();

        // `||` vale para el sitio y para cualquiera de sus subdominios.
        let mut candidate = host;
        loop {
            let host_hash = fnv_lower(candidate);
            if self.has(host_hash) {
                return true;
            }
            // Cortes de la ruta donde una regla `sitio/ruta^` puede terminar: la huella de
            // `sitio` + `ruta[..corte]` se sigue byte a byte desde la del sitio. Solo para los
            // sitios que tienen reglas de ruta: la clave de una regla así empieza por su sitio,
            // así que en cualquier otro no puede coincidir ninguna.
            if !tail.is_empty() && self.path_hosts.binary_search(&host_hash).is_ok() {
                let mut hash = host_hash;
                for (i, byte) in tail.iter().enumerate() {
                    hash = fnv_step(hash, byte.to_ascii_lowercase());
                    let cut = i + 1;
                    if (cut == tail.len() || is_separator(tail[cut])) && self.has(hash) {
                        return true;
                    }
                }
            }
            match candidate.split_once('.') {
                Some((_, parent)) if !parent.is_empty() => candidate = parent,
                _ => return false,
            }
        }
    }

    /// La consulta de antes (copias y búsqueda binaria), solo para comprobar en pruebas que la
    /// optimizada decide igual.
    #[cfg(test)]
    pub(crate) fn matches_reference(&self, url: &str) -> bool {
        if self.hashes.is_empty() {
            return false;
        }
        let contains = |parts: &[&[u8]]| self.hashes.binary_search(&fnv1a(parts)).is_ok();
        let lower = url.to_ascii_lowercase();
        let Some(rest) = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
        else {
            return false;
        };
        let rest = rest.split('#').next().unwrap_or(rest);
        let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_end);
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = if host.starts_with('[') {
            host.split_inclusive(']').next().unwrap_or(host)
        } else {
            host.split(':').next().unwrap_or(host)
        };
        let host = host.trim_end_matches('.');
        if host.is_empty() {
            return false;
        }

        // Cortes de la ruta donde una regla `sitio/ruta^` puede terminar.
        let tail = tail.as_bytes();
        let cuts: Vec<usize> = (1..=tail.len())
            .filter(|&i| i == tail.len() || is_separator(tail[i]))
            .collect();

        // `||` vale para el sitio y para cualquiera de sus subdominios.
        let mut candidate = host;
        loop {
            if contains(&[candidate.as_bytes()]) {
                return true;
            }
            if cuts
                .iter()
                .any(|&cut| contains(&[candidate.as_bytes(), &tail[..cut]]))
            {
                return true;
            }
            match candidate.split_once('.') {
                Some((_, parent)) if !parent.is_empty() => candidate = parent,
                _ => return false,
            }
        }
    }

    pub(crate) fn serialize(&self) -> Vec<u8> {
        let total = self.hashes.len() + self.path_hosts.len();
        let mut out = Vec::with_capacity(HEADER_LEN + total * 8);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.hashes.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.skipped as u32).to_le_bytes());
        out.extend_from_slice(&(self.path_hosts.len() as u32).to_le_bytes());
        for hash in self.hashes.iter().chain(&self.path_hosts) {
            out.extend_from_slice(&hash.to_le_bytes());
        }
        out
    }

    /// `None` si el archivo no tiene la forma esperada.
    pub(crate) fn from_serialized(bytes: &[u8]) -> Option<Self> {
        let header = bytes.get(..HEADER_LEN)?;
        if &header[..4] != MAGIC {
            return None;
        }
        let count = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
        let skipped = u32::from_le_bytes(header[8..12].try_into().ok()?) as usize;
        let path_count = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
        let body = &bytes[HEADER_LEN..];
        if count > MAX_ENTRIES || path_count > count || body.len() != (count + path_count) * 8 {
            return None;
        }
        let mut all = body
            .as_chunks::<8>()
            .0
            .iter()
            .map(|chunk| u64::from_le_bytes(*chunk));
        let hashes: Vec<u64> = all.by_ref().take(count).collect();
        let path_hosts: Vec<u64> = all.collect();
        // Deben venir ordenados y sin repetidos; si no, la búsqueda binaria fallaría en silencio.
        if [&hashes, &path_hosts]
            .iter()
            .any(|list| list.windows(2).any(|w| w[0] >= w[1]))
        {
            return None;
        }
        Some(Self::with_index(hashes, path_hosts, skipped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "! Title: prueba\n\
        [Adblock Plus]\n\
        ||malware.example^$all\n\
        ||phish.example/login^$all\n\
        ||raw.files.example/u/repo/main/app.zip^$all\n\
        ||qr.example/abc?id=1^\n\
        ||10.0.0.9^$all\n\
        ||comodin*.example^$all\n\
        @@||bueno.example^\n\
        ejemplo.example##.anuncio\n";

    fn set() -> ThreatSet {
        ThreatSet::from_lists(&[LIST])
    }

    #[test]
    fn non_ascii_hosts_are_skipped_and_counted() {
        assert_eq!(rule_key("||bücher.example^$all"), None);
        assert_eq!(rule_key("||ok.example/ñandú^"), None);
        let s = ThreatSet::from_lists(&["||bücher.example^$all\n||ok.example^$all\n"]);
        assert_eq!(s.skipped(), 1);
        assert!(s.matches("https://ok.example/"));
    }

    #[test]
    fn site_rules_cover_subdomains_and_any_path() {
        let s = set();
        assert!(s.matches("https://malware.example/"));
        assert!(s.matches("http://www.malware.example/x?y=1"));
        assert!(s.matches("https://MALWARE.example:8443/a"));
        assert!(s.matches("https://user@malware.example/"));
        assert!(s.matches("https://malware.example./"));
        assert!(s.matches("https://10.0.0.9/a"));
        assert!(!s.matches("https://notmalware.example/"));
        assert!(!s.matches("https://malware.example.otro/"));
    }

    #[test]
    fn path_rules_need_the_exact_path_then_a_separator() {
        let s = set();
        assert!(s.matches("https://phish.example/login"));
        assert!(s.matches("https://phish.example/login?next=1"));
        assert!(s.matches("https://phish.example/login/"));
        assert!(s.matches("https://cdn.phish.example/login#x"));
        assert!(s.matches("https://raw.files.example/u/repo/main/app.zip"));
        assert!(s.matches("https://qr.example/abc?id=1"));
        assert!(!s.matches("https://phish.example/loginx"));
        assert!(!s.matches("https://phish.example/otra"));
        assert!(!s.matches("https://phish.example/"));
        assert!(!s.matches("https://qr.example/abc"));
    }

    #[test]
    fn unsupported_rules_are_counted_not_used() {
        let s = set();
        // Comodín, excepción y regla cosmética.
        assert_eq!(s.skipped(), 3);
        assert_eq!(s.len(), 5);
        assert!(!s.matches("https://comodin1.example/"));
    }

    #[test]
    fn rules_are_never_widened_to_the_whole_site() {
        let list = "||github.com^*/malware.zip\n\
            ||ejemplo.com^$domain=otro.com\n\
            ||ejemplo.org^$badfilter\n\
            ||ejemplo.net^$third-party\n\
            ||pagos.example/a$b/x^$all\n\
            ||tienda.example^$important,all\n";
        let s = ThreatSet::from_lists(&[list]);
        // Ninguna de las cuatro primeras se puede expresar como bloqueo total: se descartan.
        assert!(!s.matches("https://github.com/"));
        assert!(!s.matches("https://ejemplo.com/"));
        assert!(!s.matches("https://ejemplo.org/"));
        assert!(!s.matches("https://ejemplo.net/"));
        assert_eq!(s.skipped(), 4);
        // Un `$` dentro de la ruta no corta la regla: solo bloquea esa ruta.
        assert!(s.matches("https://pagos.example/a$b/x"));
        assert!(!s.matches("https://pagos.example/a"));
        assert!(s.matches("https://tienda.example/"));
    }

    #[test]
    fn other_schemes_never_match() {
        let s = set();
        for url in [
            "file:///malware.example/",
            "ftp://malware.example/",
            "malware.example",
            "",
        ] {
            assert!(!s.matches(url), "{url}");
        }
    }

    #[test]
    fn round_trips_and_rejects_damaged_files() {
        let s = set();
        let bytes = s.serialize();
        assert_eq!(ThreatSet::from_serialized(&bytes), Some(s));
        assert_eq!(ThreatSet::from_serialized(b"danado"), None);
        assert_eq!(ThreatSet::from_serialized(&bytes[..bytes.len() - 1]), None);
        let mut unsorted = bytes.clone();
        let (a, b) = (HEADER_LEN, HEADER_LEN + 8);
        let first: Vec<u8> = unsorted[a..b].to_vec();
        let second: Vec<u8> = unsorted[b..b + 8].to_vec();
        unsorted[a..b].copy_from_slice(&second);
        unsorted[b..b + 8].copy_from_slice(&first);
        assert_eq!(ThreatSet::from_serialized(&unsorted), None);
        // Un archivo del formato anterior se rechaza y se rehace desde las listas.
        let mut old = bytes.clone();
        old[..4].copy_from_slice(b"TNA2");
        assert_eq!(ThreatSet::from_serialized(&old), None);
    }

    #[test]
    fn only_sites_with_path_rules_walk_the_path() {
        let s = set();
        assert!(!s.path_hosts.is_empty());
        let walks = |host: &str| s.path_hosts.binary_search(&fnv_lower(host)).is_ok();
        assert!(walks("phish.example"));
        assert!(!walks("malware.example"));
        // Una ruta larga en un sitio sin reglas de ruta no cambia la decisión.
        let long = format!("https://otro.example/{}", "a/".repeat(1000));
        assert!(!s.matches(&long));
        assert_eq!(s.matches(&long), s.matches_reference(&long));
        let listed = format!("https://www.malware.example/{}", "a/".repeat(1000));
        assert!(s.matches(&listed));
    }

    /// Con las listas reales: `TECNONAV_LISTAS` apunta a una carpeta `escudo\listas`.
    #[test]
    #[ignore = "necesita listas reales en TECNONAV_LISTAS"]
    fn real_threat_lists_fit_in_a_few_megabytes() {
        let Some(dir) = std::env::var_os("TECNONAV_LISTAS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let texts: Vec<String> = ["urlhaus.txt", "phishing.txt"]
            .iter()
            .map(|name| std::fs::read_to_string(dir.join(name)).unwrap())
            .collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let started = std::time::Instant::now();
        let s = ThreatSet::from_lists(&refs);
        println!(
            "{} reglas, {} descartadas, {:.1} MB, {:?}",
            s.len(),
            s.skipped(),
            (s.len() * 8) as f64 / 1_048_576.0,
            started.elapsed()
        );
        assert!(s.len() > 100_000);
        assert!(s.skipped() < 1000);
        assert!(s.matches("https://023kew6.top/"));
        assert!(!s.matches("https://tecnosoftt.com/"));
        assert!(!s.matches("https://github.com/rust-lang/rust"));
    }

    #[test]
    fn optimized_query_matches_the_reference_one() {
        let s = set();
        let hosts = [
            "malware.example",
            "MALWARE.Example",
            "www.malware.example",
            "phish.example",
            "cdn.phish.example",
            "raw.files.example",
            "qr.example",
            "10.0.0.9",
            "notmalware.example",
            "otro.example",
            "malware.example.",
            "[::1]",
            "",
        ];
        let tails = [
            "",
            "/",
            "/login",
            "/LOGIN",
            "/login?next=1",
            "/login/",
            "/loginx",
            "/u/repo/main/app.zip",
            "/u/repo/main/app.zipx",
            "/abc?id=1",
            "/abc?id=12",
            "?x=1&y=2",
            "/a/b/c/d?e=f&g=h#frag",
            "#frag",
        ];
        for scheme in ["https://", "http://", "HTTPS://", "ftp://", ""] {
            for host in hosts {
                for tail in tails {
                    for auth in ["", "u@", "u:p@"] {
                        for port in ["", ":8443"] {
                            let url = format!("{scheme}{auth}{host}{port}{tail}");
                            assert_eq!(s.matches(&url), s.matches_reference(&url), "{url}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn index_finds_every_hash_and_nothing_else() {
        let rules: Vec<String> = (0..5000).map(|i| format!("||sitio{i}.example^")).collect();
        let text = rules.join(
            "
",
        );
        let s = ThreatSet::from_lists(&[&text]);
        assert_eq!(s.len(), 5000);
        for i in 0..5000 {
            assert!(s.matches(&format!("https://sitio{i}.example/")));
            assert!(s.matches(&format!("https://www.sitio{i}.example/x")));
            assert!(!s.matches(&format!("https://sitio{i}.otro/")));
        }
        assert!(!s.matches("https://sitio5000.example/"));
    }

    #[test]
    fn empty_set_matches_nothing() {
        assert!(!ThreatSet::default().matches("https://malware.example/"));
    }
}
