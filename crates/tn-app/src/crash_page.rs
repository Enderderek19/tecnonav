//! Página que se muestra en una pestaña cuando su proceso de página falla.
//!
//! La dirección de la pestaña es dato externo: se escapa antes de entrar al HTML y solo se
//! ofrece recargar si es `http` o `https`.

/// Escapa texto para ponerlo dentro de HTML, también dentro de un atributo entre comillas.
pub(crate) fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// HTML completo de la página de fallo para la pestaña que estaba en `url`.
pub fn html(url: &str) -> String {
    let action = if is_web_url(url) {
        format!(
            r#"<a class="btn" href="{}">Recargar página</a>"#,
            escape_html(url)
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
<title>La página dejó de funcionar</title>
<style>
  :root {{ --bg: #F3F8FC; --text: #3C4858; --head: #16365F; --accent: #1E7A80;
          --btn: #16365F; --btn-ink: #FFFFFF; --btn-hover: #59C7CF; --btn-hover-ink: #0B1E37; }}
  @media (prefers-color-scheme: dark) {{
    :root {{ --bg: #232528; --text: #B8BDC4; --head: #E6E8EA; --accent: #59C7CF;
            --btn: #59C7CF; --btn-ink: #1B1C1F; --btn-hover: #74D5DC; --btn-hover-ink: #09172A; }}
  }}
  body {{ margin: 0; min-height: 100vh; display: flex; align-items: center; background: var(--bg);
         color: var(--text); font: 16px/1.6 Inter, "Segoe UI", system-ui, sans-serif; }}
  main {{ max-width: 560px; margin: 0 auto; padding: 32px 24px; }}
  .eyebrow {{ font: 600 13px/1 Inter, "Segoe UI", sans-serif; letter-spacing: .08em;
             text-transform: uppercase; color: var(--accent); margin: 0 0 16px; }}
  h1 {{ font: 600 32px/1.15 "IBM Plex Sans", "Segoe UI", sans-serif; color: var(--head); margin: 0 0 16px; }}
  p {{ margin: 0 0 24px; }}
  .btn {{ display: inline-block; padding: 14px 24px; border-radius: 8px; background: var(--btn);
         color: var(--btn-ink); font-weight: 600; text-decoration: none;
         transition: background-color .16s ease-out, color .16s ease-out; }}
  .btn:hover, .btn:focus-visible {{ background: var(--btn-hover); color: var(--btn-hover-ink); }}
</style>
</head>
<body>
<main>
  <p class="eyebrow">Pestaña detenida</p>
  <h1>Esta página dejó de funcionar</h1>
  <p>El proceso de esta página se cerró de forma inesperada. El navegador y sus demás pestañas siguen funcionando.</p>
  {action}
</main>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_reload_for_web_addresses() {
        let page = html("https://example.com/a?b=1&c=2");
        assert!(page.contains(r#"href="https://example.com/a?b=1&amp;c=2""#));
        assert!(page.contains("Recargar página"));
    }

    #[test]
    fn escapes_markup_in_the_address() {
        let page = html(r#"https://example.com/"><script>alert(1)</script>"#);
        assert!(!page.contains("<script>"));
        assert!(page.contains("&quot;&gt;&lt;script&gt;"));
    }

    #[test]
    fn offers_no_link_for_other_schemes() {
        for url in ["javascript:alert(1)", "data:text/html,x", "", "about:blank"] {
            let page = html(url);
            assert!(!page.contains("href="), "{url}");
            assert!(page.contains("Esta página dejó de funcionar"));
        }
    }

    #[test]
    fn blocks_scripts_with_a_content_policy() {
        assert!(html("https://example.com").contains("default-src 'none'"));
    }
}
