//! Filtro ligero de anuncios y rastreadores basado en una lista fija de reglas.

use std::collections::HashMap;
use std::sync::OnceLock;

const LIST: &str = include_str!("../resources/blocklist.txt");

fn lines() -> impl Iterator<Item = &'static str> {
    LIST.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// Dominio -> prefijos de ruta bloqueados ("" significa todo el dominio).
fn rules() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static RULES: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut map: HashMap<_, Vec<_>> = HashMap::new();
        for line in lines() {
            let (domain, path) = line.find('/').map_or((line, ""), |i| line.split_at(i));
            map.entry(domain).or_default().push(path);
        }
        map
    })
}

/// Patrones para WebView2. Solo las URL que encajan llegan a nuestro código,
/// así que el resto de peticiones no paga ningún coste.
pub fn patterns() -> impl Iterator<Item = String> {
    lines().map(|l| {
        if l.contains('/') {
            format!("*{l}*")
        } else {
            format!("*{l}/*")
        }
    })
}

/// Separa una URL http(s)/ws(s) en (host, ruta).
pub fn split(url: &str) -> Option<(String, &str)> {
    let rest = url.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let host = authority.rsplit('@').next()?.split(':').next()?;
    Some((host.to_ascii_lowercase(), path))
}

fn belongs(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|p| p.is_empty() || p.ends_with('.'))
}

/// Decide si `url`, pedida desde la página `page`, debe bloquearse.
pub fn is_blocked(url: &str, page: &str) -> bool {
    let Some((host, path)) = split(url) else {
        return false;
    };
    let mut domain = host.as_str();
    loop {
        if let Some(paths) = rules().get(domain) {
            for prefix in paths {
                let hit = if prefix.is_empty() {
                    // No romper el propio sitio cuando el usuario lo visita.
                    !split(page).is_some_and(|(p, _)| belongs(&p, domain))
                } else {
                    path.strip_prefix(prefix).is_some_and(|rest| {
                        rest.is_empty() || rest.starts_with(['/', '?', '.', '#'])
                    })
                };
                if hit {
                    return true;
                }
            }
        }
        match domain.split_once('.') {
            Some((_, parent)) => domain = parent,
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://periodico.es/noticia";

    #[test]
    fn bloquea_dominios_y_subdominios() {
        assert!(is_blocked("https://doubleclick.net/x", PAGE));
        assert!(is_blocked("https://stats.g.DoubleClick.net/dc.js?a=1", PAGE));
        assert!(is_blocked("https://www.googletagmanager.com/gtm.js?id=1", PAGE));
    }

    #[test]
    fn respeta_lo_que_no_es_publicidad() {
        assert!(!is_blocked("https://notdoubleclick.net/x", PAGE));
        assert!(!is_blocked("https://ok.com/?u=https://doubleclick.net/", PAGE));
        assert!(!is_blocked("https://www.facebook.com/trabajo", PAGE));
        assert!(!is_blocked("https://www.google.com/search?q=pagead", PAGE));
        assert!(!is_blocked("https://connect.facebook.net/es_ES/sdk.js", PAGE));
    }

    #[test]
    fn permite_visitar_el_propio_sitio() {
        assert!(!is_blocked("https://cdn.hotjar.com/a.js", "https://www.hotjar.com/"));
        assert!(is_blocked("https://www.facebook.com/tr?id=1", "https://www.facebook.com/"));
    }
}
