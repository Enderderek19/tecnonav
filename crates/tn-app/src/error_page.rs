//! Página que se muestra en una pestaña cuando su dirección no carga (sin conexión, nombre no
//! resuelto, certificado inválido, conexión rechazada, tiempo agotado).
//!
//! Mismas reglas que `crash_page`: HTML servido con `show_html`, política de contenido que no
//! deja cargar nada remoto ni ejecutar código, y todo texto externo escapado. De la dirección
//! solo se ve el servidor, no la ruta ni los parámetros. Con un certificado inválido se puede
//! seguir bajo el propio riesgo solo en un equipo de la red local o un servidor que se abre por
//! su dirección IP (`tn_webview::can_accept_certificate`): el enlace va a
//! [`CONTINUE_URL`], que no carga nada; la aplicación lo detiene y pregunta en su interfaz.

use tn_webview::NavFailureKind;

use crate::address;
use crate::crash_page::{escape_html, is_web_url};

/// Destino del enlace para seguir con un certificado no válido. El guardián de navegación lo
/// detiene siempre; solo significa algo en la pestaña que muestra esta página.
pub const CONTINUE_URL: &str = "https://interno.tecnonav.example/continuar-sin-certificado";

/// Textos de la página para un tipo de fallo. `{host}` se reemplaza por el servidor ya escapado.
struct Copy {
    eyebrow: &'static str,
    title: &'static str,
    detail: &'static str,
    tips: &'static [&'static str],
}

fn copy(kind: NavFailureKind) -> Copy {
    match kind {
        NavFailureKind::Offline => Copy {
            eyebrow: "Sin conexión",
            title: "Su equipo no tiene conexión a internet",
            detail: "No fue posible llegar a {host} porque no hay una red disponible.",
            tips: &[
                "Revise el cable de red o la conexión Wi-Fi.",
                "Cuando la conexión regrese, vuelva a intentar.",
            ],
        },
        NavFailureKind::NameNotResolved => Copy {
            eyebrow: "Sitio no encontrado",
            title: "No encontramos {host}",
            detail: "El nombre de este sitio no existe o su equipo no pudo resolverlo.",
            tips: &[
                "Revise que la dirección esté bien escrita.",
                "Revise su conexión a internet.",
            ],
        },
        NavFailureKind::Certificate => Copy {
            eyebrow: "Conexión no segura",
            title: "El certificado de {host} no es válido",
            detail: "TECNO NAV no cargó la página para proteger sus datos: no se puede confirmar que el sitio sea quien dice ser.",
            tips: &[
                "Revise que la fecha y la hora de su equipo sean correctas.",
                "Si el sitio es suyo, renueve o corrija su certificado.",
            ],
        },
        NavFailureKind::Refused => Copy {
            eyebrow: "Sin respuesta",
            title: "{host} rechazó la conexión",
            detail: "El servidor no está aceptando conexiones o no se pudo alcanzar.",
            tips: &[
                "Revise que la dirección sea la correcta.",
                "Intente de nuevo en unos minutos.",
            ],
        },
        NavFailureKind::TimedOut => Copy {
            eyebrow: "Tiempo agotado",
            title: "{host} tardó demasiado en responder",
            detail: "El servidor no contestó a tiempo.",
            tips: &[
                "Revise su conexión a internet.",
                "Intente de nuevo en unos minutos.",
            ],
        },
        NavFailureKind::Interrupted => Copy {
            eyebrow: "Conexión interrumpida",
            title: "Se cortó la conexión con {host}",
            detail: "La conexión se interrumpió antes de terminar de cargar la página.",
            tips: &["Revise su conexión a internet y vuelva a intentar."],
        },
        NavFailureKind::Other => Copy {
            eyebrow: "No se pudo cargar",
            title: "No se pudo abrir {host}",
            detail: "No fue posible conectarse con el servidor: puede estar apagado, no aceptar conexiones o haber un error de red.",
            tips: &["Revise la dirección.", "Revise su conexión a internet."],
        },
    }
}

/// HTML completo de la página de error para la dirección `url`, que no cargó por `kind`.
pub fn html(kind: NavFailureKind, url: &str) -> String {
    let raw_host = address::site_host(url);
    let host = raw_host
        .as_deref()
        .map(escape_html)
        .unwrap_or_else(|| String::from("este sitio"));
    let copy = copy(kind);
    let title = copy.title.replace("{host}", &host);
    let detail = copy.detail.replace("{host}", &host);
    let tips: String = copy
        .tips
        .iter()
        .map(|tip| format!("<li>{tip}</li>"))
        .collect();
    let action = if is_web_url(url) {
        format!(
            r#"<a class="btn" href="{}">Volver a intentar</a>"#,
            escape_html(url)
        )
    } else {
        String::new()
    };
    // Un nombre que no se resolvió puede ser un error de tecleo: se ofrece buscarlo, sin ruta.
    let search = match (kind, raw_host.as_deref().and_then(address::search_url)) {
        (NavFailureKind::NameNotResolved, Some(link)) => format!(
            r#"<a class="buscar" href="{}">Buscar "{host}" en Google</a>"#,
            escape_html(&link)
        ),
        _ => String::new(),
    };
    let proceed = if kind == NavFailureKind::Certificate && tn_webview::can_accept_certificate(url)
    {
        format!(
            r#"<p class="aparte">¿Es un servidor suyo y lo conoce?
  <a class="seguir" href="{CONTINUE_URL}">Continuar bajo mi riesgo</a></p>"#
        )
    } else {
        String::new()
    };

    format!(
        r#"<!doctype html>
<html lang="es">
<head>
<meta charset="utf-8">
<meta name="color-scheme" content="light dark">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>No se pudo cargar la página</title>
<style>
  :root {{ --bg: #F3F8FC; --text: #3C4858; --head: #16365F; --accent: #1E7A80; --line: #D9E1E8;
          --btn: #16365F; --btn-ink: #FFFFFF; --btn-hover: #59C7CF; --btn-hover-ink: #0B1E37; }}
  @media (prefers-color-scheme: dark) {{
    :root {{ --bg: #232528; --text: #B8BDC4; --head: #E6E8EA; --accent: #59C7CF; --line: #3A3D42;
            --btn: #59C7CF; --btn-ink: #1B1C1F; --btn-hover: #74D5DC; --btn-hover-ink: #09172A; }}
  }}
  body {{ margin: 0; min-height: 100vh; display: flex; align-items: center; background: var(--bg);
         color: var(--text); font: 16px/1.6 Inter, "Segoe UI", system-ui, sans-serif; }}
  main {{ max-width: 560px; margin: 0 auto; padding: 32px 24px; }}
  .eyebrow {{ font: 600 13px/1 Inter, "Segoe UI", sans-serif; letter-spacing: .08em;
             text-transform: uppercase; color: var(--accent); margin: 0 0 16px; }}
  h1 {{ font: 600 32px/1.15 "IBM Plex Sans", "Segoe UI", sans-serif; color: var(--head);
       margin: 0 0 16px; overflow-wrap: anywhere; }}
  p {{ margin: 0 0 16px; }}
  ul {{ margin: 0 0 24px; padding-left: 20px; }}
  li {{ margin: 0 0 4px; }}
  .btn {{ display: inline-block; padding: 14px 24px; border-radius: 8px; background: var(--btn);
         color: var(--btn-ink); font-weight: 600; text-decoration: none;
         transition: background-color .16s ease-out, color .16s ease-out; }}
  .btn:hover, .btn:focus-visible {{ background: var(--btn-hover); color: var(--btn-hover-ink); }}
  .buscar {{ display: inline-block; margin-left: 12px; padding: 12px 20px; border-radius: 8px;
           border: 1px solid var(--line); color: var(--head); font-weight: 600; text-decoration: none;
           overflow-wrap: anywhere; }}
  .buscar:hover, .buscar:focus-visible {{ border-color: var(--accent); color: var(--accent); }}
  .aparte {{ margin: 32px 0 0; padding-top: 16px; border-top: 1px solid var(--line); }}
  .seguir {{ color: var(--accent); font-weight: 600; white-space: nowrap; }}
  .seguir:hover, .seguir:focus-visible {{ color: var(--head); }}
</style>
</head>
<body>
<main>
  <p class="eyebrow">{eyebrow}</p>
  <h1>{title}</h1>
  <p>{detail}</p>
  <ul>{tips}</ul>
  {action}{search}
  {proceed}
</main>
</body>
</html>
"#,
        eyebrow = copy.eyebrow
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [NavFailureKind; 7] = [
        NavFailureKind::Offline,
        NavFailureKind::NameNotResolved,
        NavFailureKind::Certificate,
        NavFailureKind::Refused,
        NavFailureKind::TimedOut,
        NavFailureKind::Interrupted,
        NavFailureKind::Other,
    ];

    #[test]
    fn shows_the_host_and_not_the_path() {
        let url = "https://Ejemplo.test:8443/privado/ruta?q=secreto";
        let page = html(NavFailureKind::NameNotResolved, url);
        assert!(page.contains("No encontramos ejemplo.test"));
        // La dirección completa solo viaja en el enlace de reintento.
        let visible = page.replace(&format!(r#"href="{url}""#), "");
        assert!(!visible.contains("secreto") && !visible.contains("privado"));
    }

    #[test]
    fn unresolved_name_offers_a_search_without_the_path() {
        let page = html(
            NavFailureKind::NameNotResolved,
            "https://Ejemplo.test/privado?q=secreto",
        );
        assert!(page.contains(r#"class="buscar""#));
        assert!(page.contains(r#"Buscar "ejemplo.test" en Google"#));
        assert!(page.contains("ejemplo.test"));
        let link = address::search_url("ejemplo.test").expect("búsqueda");
        assert!(page.contains(&format!(r#"href="{}""#, escape_html(&link))));
        let tail = &page[page.find(r#"class="buscar""#).expect("enlace")..];
        assert!(!tail.contains("secreto") && !tail.contains("privado"));
    }

    #[test]
    fn search_link_only_for_unresolved_names_and_escapes_the_host() {
        for kind in KINDS
            .into_iter()
            .filter(|k| *k != NavFailureKind::NameNotResolved)
        {
            assert!(!html(kind, "https://example.com/").contains(r#"class="buscar""#));
        }
        let page = html(NavFailureKind::NameNotResolved, "about:blank");
        assert!(!page.contains(r#"class="buscar""#));
        let page = html(
            NavFailureKind::NameNotResolved,
            r#"https://a"><script>x</script>.test/"#,
        );
        assert!(!page.contains("<script>"));
    }

    #[test]
    fn retry_link_goes_to_the_same_address() {
        let page = html(NavFailureKind::Offline, "https://example.com/a?b=1&c=2");
        assert!(page.contains(r#"href="https://example.com/a?b=1&amp;c=2""#));
        assert!(page.contains("Volver a intentar"));
    }

    #[test]
    fn escapes_markup_in_the_address() {
        for kind in KINDS {
            let page = html(kind, r#"https://a"><script>alert(1)</script>.test/"#);
            assert!(!page.contains("<script>"), "{kind:?}");
        }
    }

    #[test]
    fn offers_no_link_for_other_schemes() {
        for url in ["javascript:alert(1)", "data:text/html,x", "", "about:blank"] {
            let page = html(NavFailureKind::Other, url);
            assert!(!page.contains("href="), "{url}");
            assert!(page.contains("este sitio"), "{url}");
        }
    }

    #[test]
    fn only_a_local_certificate_offers_to_continue() {
        let link = format!(r#"href="{CONTINUE_URL}""#);
        for url in ["https://192.168.0.5:444/x", "https://203.0.113.10:8443/"] {
            let page = html(NavFailureKind::Certificate, url);
            assert!(page.contains("Conexión no segura"), "{url}");
            assert!(
                page.contains(&link) && page.contains("Continuar bajo mi riesgo"),
                "{url}"
            );
        }
        for url in [
            "https://vencido.test/",
            "https://banco.com/192.168.0.5",
            "http://192.168.0.5/",
        ] {
            let page = html(NavFailureKind::Certificate, url);
            for word in [&link, "ontinuar", "Avanzado", "de todos modos"] {
                assert!(!page.contains(word), "{url} {word}");
            }
        }
        for kind in KINDS
            .into_iter()
            .filter(|k| *k != NavFailureKind::Certificate)
        {
            assert!(!html(kind, "https://192.168.0.5:444/").contains(&link));
        }
    }

    #[test]
    fn every_kind_has_its_own_text_and_blocks_scripts() {
        let mut titles = Vec::new();
        for kind in KINDS {
            let page = html(kind, "https://example.com");
            assert!(page.contains("default-src 'none'"), "{kind:?}");
            assert!(!page.contains("<script"), "{kind:?}");
            assert!(!page.contains("{host}"), "{kind:?}");
            titles.push(copy(kind).title);
        }
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), KINDS.len());
    }
}
