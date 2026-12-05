//! Directivas `!#if`, `!#else` y `!#endif` de las listas de uBlock Origin.
//!
//! `adblock` las toma como comentarios y deja pasar las reglas de todos los entornos (Firefox,
//! Safari, móvil, uBO Lite). Aquí se evalúan como lo haría uBlock Origin en Chromium de
//! escritorio y se quitan las reglas de los bloques que no aplican. Una expresión que no se
//! entiende vale falso: es mejor perder una regla que meter la de otro entorno.
//!
//! `!#include` no se sigue: es un comentario más. Solo lo usa la lista Privacy, para una lista
//! aparte de minería en el navegador.

/// Lo que vale verdadero en TECNO NAV: motor Chromium (Edge), escritorio, hojas de estilo de
/// usuario. Todo lo demás (`cap_html_filtering`, `env_firefox`, `env_safari`, `env_mobile`,
/// `env_mv3`, `ext_ubol`, `cap_ipaddress`, `ext_devbuild`, `false`…) vale falso.
const TRUE_TOKENS: [&str; 4] = [
    "env_chromium",
    "env_edge",
    "cap_user_stylesheet",
    "ext_ublock",
];

/// Quita de `text` las líneas de los bloques `!#if` que no aplican. Sin directivas devuelve el
/// mismo texto, sin copiarlo.
pub(crate) fn preprocess(text: String) -> String {
    if !text.contains("!#if") {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    // Por cada bloque abierto: (estaba activo afuera, su condición, ya se pasó al `!#else`).
    let mut stack: Vec<(bool, bool, bool)> = Vec::new();
    let mut active = true;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(expr) = trimmed.strip_prefix("!#if ") {
            let holds = evaluate(expr);
            stack.push((active, holds, false));
            active = active && holds;
            continue;
        }
        if trimmed == "!#else" {
            if let Some(frame) = stack.last_mut()
                && !frame.2
            {
                frame.2 = true;
                active = frame.0 && !frame.1;
            }
            continue;
        }
        if trimmed == "!#endif" {
            if let Some((outer, _, _)) = stack.pop() {
                active = outer;
            }
            continue;
        }
        if active {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Evalúa una expresión con `!`, `&&`, `||` y paréntesis. Mal formada: falso.
/// Largo máximo de una expresión `!#if`. Las de uBlock Origin miden menos de 80 bytes; el tope
/// también limita la profundidad del analizador recursivo, que con miles de `!` o `(` en una
/// lista maliciosa desbordaría la pila del hilo de listas (y eso aborta el proceso).
const MAX_EXPR: usize = 256;

fn evaluate(expr: &str) -> bool {
    if expr.len() > MAX_EXPR {
        return false;
    }
    let tokens = tokenize(expr);
    let mut pos = 0;
    match parse_or(&tokens, &mut pos) {
        Some(value) if pos == tokens.len() => value,
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token<'a> {
    Not,
    And,
    Or,
    Open,
    Close,
    Word(&'a str),
}

fn tokenize(expr: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let bytes = expr.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' => i += 1,
            b'!' => {
                tokens.push(Token::Not);
                i += 1;
            }
            b'(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            b')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            b'&' if bytes.get(i + 1) == Some(&b'&') => {
                tokens.push(Token::And);
                i += 2;
            }
            b'|' if bytes.get(i + 1) == Some(&b'|') => {
                tokens.push(Token::Or);
                i += 2;
            }
            b if b.is_ascii_alphanumeric() || b == b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                tokens.push(Token::Word(&expr[start..i]));
            }
            // Un carácter extraño deja la expresión mal formada.
            _ => {
                tokens.push(Token::Close);
                tokens.push(Token::Close);
                return tokens;
            }
        }
    }
    tokens
}

fn parse_or(tokens: &[Token<'_>], pos: &mut usize) -> Option<bool> {
    let mut value = parse_and(tokens, pos)?;
    while tokens.get(*pos) == Some(&Token::Or) {
        *pos += 1;
        let rhs = parse_and(tokens, pos)?;
        value = value || rhs;
    }
    Some(value)
}

fn parse_and(tokens: &[Token<'_>], pos: &mut usize) -> Option<bool> {
    let mut value = parse_not(tokens, pos)?;
    while tokens.get(*pos) == Some(&Token::And) {
        *pos += 1;
        let rhs = parse_not(tokens, pos)?;
        value = value && rhs;
    }
    Some(value)
}

fn parse_not(tokens: &[Token<'_>], pos: &mut usize) -> Option<bool> {
    match tokens.get(*pos)? {
        Token::Not => {
            *pos += 1;
            parse_not(tokens, pos).map(|v| !v)
        }
        Token::Open => {
            *pos += 1;
            let value = parse_or(tokens, pos)?;
            if tokens.get(*pos) != Some(&Token::Close) {
                return None;
            }
            *pos += 1;
            Some(value)
        }
        Token::Word(word) => {
            *pos += 1;
            Some(TRUE_TOKENS.contains(word))
        }
        Token::And | Token::Or | Token::Close => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_expressions_are_false_without_overflow() {
        for expr in [
            "!".repeat(100_000) + "env_chromium",
            "(".repeat(100_000) + "env_chromium",
            format!("{}env_chromium{}", "(".repeat(200), ")".repeat(200)),
        ] {
            assert!(!evaluate(&expr));
            let text = format!("a\n!#if {expr}\nb\n!#endif\nc\n");
            assert_eq!(preprocess(text), "a\nc\n");
        }
        // Una expresión anidada razonable sigue funcionando.
        assert!(evaluate("((env_chromium && !env_safari) || ext_ubol)"));
    }

    fn run(text: &str) -> String {
        preprocess(text.to_owned())
    }

    #[test]
    fn without_directives_the_text_is_untouched() {
        let text = "||a.example^\n##.ad\n".to_owned();
        let ptr = text.as_ptr();
        let out = preprocess(text);
        assert_eq!(out.as_ptr(), ptr, "sin copia");
    }

    #[test]
    fn keeps_chromium_and_drops_other_environments() {
        let text = "\
a
!#if env_firefox
firefox
!#else
no-firefox
!#endif
!#if env_chromium
chromium
!#endif
!#if cap_html_filtering
html
!#else
sin-html
!#endif
!#if !env_mobile
escritorio
!#endif
z
";
        assert_eq!(
            run(text),
            "a\nno-firefox\nchromium\nsin-html\nescritorio\nz\n"
        );
    }

    #[test]
    fn nested_blocks_follow_the_outer_one() {
        let text = "\
!#if env_safari
!#if env_chromium
nunca
!#else
tampoco
!#endif
!#else
!#if ext_ublock
si
!#endif
!#endif
fin
";
        assert_eq!(run(text), "si\nfin\n");
    }

    #[test]
    fn expressions_with_and_or_and_parentheses() {
        assert!(evaluate("env_chromium && !env_mobile"));
        assert!(evaluate("env_firefox || env_chromium"));
        assert!(!evaluate("env_chromium && (env_safari || env_mobile)"));
        assert!(evaluate("!(env_safari || env_mobile)"));
        assert!(!evaluate("desconocido"));
        assert!(!evaluate("false"));
    }

    #[test]
    fn malformed_expressions_are_false() {
        for expr in [
            "",
            "&&",
            "env_chromium &&",
            "(env_chromium",
            "env_chromium)",
            "env-chromium",
            "a b",
        ] {
            assert!(!evaluate(expr), "{expr:?}");
        }
    }

    #[test]
    fn stray_else_and_endif_do_not_panic_or_flip_the_top_level() {
        assert_eq!(run("!#else\na\n!#endif\nb\n!#if env_chromium\n"), "a\nb\n");
    }
}
