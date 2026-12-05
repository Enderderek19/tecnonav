//! Service worker trabado al arrancar (Gmail, 2026-11-27; ver
//! `docs/soluciones/gmail-service-worker-trabado.md`).
//!
//! Con el navegador recién abierto, el worker de `mail.google.com` quedaba en `starting` para
//! siempre. Todas las peticiones de la página esperan a su worker, así que la carga no terminaba
//! y faltaban íconos y la foto de cuenta. Detener ese worker y recargar la página lo cura: el
//! motor lo arranca de nuevo y queda en `running`.
//!
//! Aquí solo se lee el aviso `ServiceWorker.workerVersionUpdated` del protocolo de depuración,
//! sin dependencias de JSON: se busca la versión del mismo origen que la página que siga en
//! `starting`.

/// Origen (`esquema://host[:puerto]`) de una dirección `http` o `https`. Otras, `None`.
pub(crate) fn origin(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if host_len == 0 {
        return None;
    }
    Some(&url[..url.len() - rest.len() + host_len])
}

/// Valor de texto de `"key":"..."` dentro de `segment`. Las direcciones y estados del aviso no
/// traen comillas escapadas en lo que se compara; un valor con `\"` se corta antes y no coincide.
fn string_field<'a>(segment: &'a str, key: &str) -> Option<&'a str> {
    let pattern = format!("\"{key}\":\"");
    let start = segment.find(&pattern)? + pattern.len();
    let len = segment[start..].find('"')?;
    Some(&segment[start..start + len])
}

/// Valor de `"key":"..."` en `json` si es un identificador del protocolo (letras y cifras ASCII):
/// se puede reenviar al motor dentro de un JSON sin escapar nada.
pub(crate) fn token_field(json: &str, key: &str) -> Option<String> {
    string_field(json, key)
        .filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_owned)
}

/// Objetos JSON de primer nivel dentro de la primera lista de `json` (los de
/// `"versions":[...]`). Respeta cadenas y escapes; un JSON roto da lo que alcanzó a cerrar.
fn objects_in_list(json: &str) -> Vec<&str> {
    let Some(list) = json.find('[') else {
        return Vec::new();
    };
    let mut objects = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    let (mut in_string, mut escaped) = (false, false);
    for (i, b) in json.bytes().enumerate().skip(list + 1) {
        if in_string {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1;
            }
            b'}' | b']' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                if depth == 0 && b == b'}' {
                    objects.push(&json[start..=i]);
                }
            }
            _ => {}
        }
    }
    objects
}

/// Identificador de la versión trabada en `starting` cuyo guion es del origen `page_origin`, si
/// el aviso trae una. Los campos llegan en orden alfabético (Edge 158). Solo se aceptan
/// identificadores numéricos: se reenvían al motor dentro de un JSON.
pub(crate) fn stuck_version(json: &str, page_origin: &str) -> Option<String> {
    objects_in_list(json).into_iter().find_map(|version| {
        let id = string_field(version, "versionId")?;
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let starting = string_field(version, "runningStatus") == Some("starting");
        let same_origin = string_field(version, "scriptURL").and_then(origin) == Some(page_origin);
        (starting && same_origin).then(|| id.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Forma del aviso de Edge 158: campos en orden alfabético y reglas de ruta como cadena
    /// con comillas escapadas.
    const EVENT: &str = r#"{"versions":[{"controlledClients":[],"registrationId":"3","routerRules":"[{\"id\":1,\"runningStatus\":\"starting\"}]","runningStatus":"running","scriptLastModified":0,"scriptURL":"https://chat.google.com/serviceworker.js","status":"activated","targetId":"AA","versionId":"7"},{"controlledClients":["AB"],"registrationId":"5","runningStatus":"starting","scriptURL":"https://mail.google.com/mail/u/0/sw.js?x=1","status":"activated","targetId":"BB","versionId":"17"}]}"#;

    #[test]
    fn origin_of_web_addresses() {
        assert_eq!(
            origin("https://mail.google.com/mail/u/0/#inbox"),
            Some("https://mail.google.com")
        );
        assert_eq!(
            origin("http://127.0.0.1:8771?x"),
            Some("http://127.0.0.1:8771")
        );
        assert_eq!(origin("https://a.example"), Some("https://a.example"));
        assert_eq!(origin("about:blank"), None);
        assert_eq!(origin("https:///x"), None);
    }

    #[test]
    fn finds_the_stuck_worker_of_the_page_origin() {
        assert_eq!(
            stuck_version(EVENT, "https://mail.google.com"),
            Some("17".into())
        );
    }

    #[test]
    fn running_or_foreign_workers_are_left_alone() {
        assert_eq!(stuck_version(EVENT, "https://chat.google.com"), None);
        assert_eq!(
            stuck_version(EVENT, "https://mail.google.com.evil.example"),
            None
        );
        let running = EVENT.replace("\"starting\"", "\"running\"");
        assert_eq!(stuck_version(&running, "https://mail.google.com"), None);
    }

    #[test]
    fn protocol_ids_are_plain_tokens() {
        let info = r#"{"targetInfo":{"targetId":"3F2A9C","type":"page"}}"#;
        assert_eq!(token_field(info, "targetId"), Some("3F2A9C".into()));
        assert_eq!(token_field(r#"{"sessionId":"A1\"x"}"#, "sessionId"), None);
        assert_eq!(token_field(r#"{"sessionId":""}"#, "sessionId"), None);
        assert_eq!(token_field("{}", "sessionId"), None);
    }

    #[test]
    fn odd_ids_and_broken_json_are_ignored() {
        let odd = EVENT.replace("\"versionId\":\"17\"", "\"versionId\":\"1\\\"}\"");
        assert_eq!(stuck_version(&odd, "https://mail.google.com"), None);
        assert_eq!(stuck_version("", "https://mail.google.com"), None);
        assert_eq!(
            stuck_version(r#"{"versions":[{"versionId":"#, "https://a"),
            None
        );
    }
}
