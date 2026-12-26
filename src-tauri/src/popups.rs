//! Decide si una ventana o redirección que abre una página la ha pedido el usuario.

use crate::adblock::{is_blocked, split};

/// Servicios de inicio de sesión, pago y compartir, que se abren desde botones de otras webs.
const KNOWN: &[&str] = &[
    "accounts.google.com", "appleid.apple.com", "login.microsoftonline.com", "login.live.com", "facebook.com",
    "github.com", "gitlab.com", "x.com", "twitter.com", "linkedin.com", "discord.com", "slack.com", "auth0.com",
    "okta.com", "paypal.com", "stripe.com", "mercadopago.com", "mercadopago.com.pe", "whatsapp.com", "wa.me",
    "t.me", "telegram.me", "pinterest.com", "reddit.com", "amazon.com", "steamcommunity.com", "twitch.tv",
];

fn host(url: &str) -> Option<String> {
    split(url).map(|(host, _)| host).filter(|h| !h.is_empty())
}

/// Dominio principal, aproximado: `a.b.com` -> `b.com`, `a.b.com.pe` -> `b.com.pe`.
fn site(host: &str) -> &str {
    let mut dots = host.rmatch_indices('.').map(|(i, _)| i);
    let (Some(last), Some(second)) = (dots.next(), dots.next()) else {
        return host;
    };
    let shared = host.len() - last == 3
        && ["com", "co", "org", "net", "edu", "gob", "gov", "ac", "or", "ne"].contains(&&host[second + 1..last]);
    match (shared, dots.next()) {
        (true, Some(third)) => &host[third + 1..],
        (true, None) => host,
        _ => &host[second + 1..],
    }
}

pub fn same_site(a: &str, b: &str) -> bool {
    matches!((host(a), host(b)), (Some(a), Some(b)) if site(&a) == site(&b))
}

/// La ruta parece de inicio de sesión o de pago.
pub fn is_login(url: &str) -> bool {
    let path = split(url).map_or("", |(_, p)| p.split(['?', '#']).next().unwrap_or_default()).to_ascii_lowercase();
    ["oauth", "login", "signin", "/auth", "/sso", "checkout"].iter().any(|w| path.contains(w))
}

/// Publicidad conocida, venga de donde venga.
pub fn is_ad(url: &str) -> bool {
    is_blocked(url, "")
}

/// `link` es el último enlace por el que ha pasado el puntero, según el motor y no según la página.
/// Si lo que se abre lleva a otro sitio que el enlace pulsado, no es lo que el usuario quería.
/// `sized`: ventana pequeña con tamaño propio, como las de inicio de sesión.
pub fn is_wanted(url: &str, page: &str, link: &str, sized: bool) -> bool {
    let Some((name, _)) = split(url).filter(|(h, _)| !h.is_empty()) else {
        return true;
    };
    if is_ad(url) {
        return false;
    }
    same_site(url, page)
        || same_site(url, link)
        || KNOWN.iter().any(|d| name.strip_suffix(d).is_some_and(|p| p.is_empty() || p.ends_with('.')))
        || (sized && is_login(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://www.pelis.com.pe/ver/1";

    #[test]
    fn dominio_principal() {
        assert_eq!(site("a.b.com"), "b.com");
        assert_eq!(site("a.b.com.pe"), "b.com.pe");
        assert_eq!(site("b.com.pe"), "b.com.pe");
        assert_eq!(site("t.co"), "t.co");
        assert_eq!(site("localhost"), "localhost");
    }

    #[test]
    fn bloquea_lo_que_no_se_ha_pulsado() {
        assert!(!is_wanted("https://casino.example/", PAGE, "", false));
        assert!(!is_wanted("https://casino.example/", PAGE, "https://www.pelis.com.pe/ver/2", true));
        assert!(!is_wanted("https://otra.com.pe/", PAGE, "", false));
        assert!(!is_wanted("https://www.popads.net/x", PAGE, "https://popads.net/x", false));
    }

    #[test]
    fn permite_enlaces_e_inicios_de_sesion() {
        assert!(is_wanted("https://diario.example/nota", PAGE, "https://diario.example/nota", false));
        assert!(is_wanted("https://foro.pelis.com.pe/", PAGE, "", false));
        assert!(is_wanted("https://accounts.google.com/o/oauth2/auth", PAGE, "", true));
        assert!(is_wanted("https://id.empresa.example/oauth/authorize?x=1", PAGE, "", true));
        assert!(is_wanted("about:blank", PAGE, "", false));
        assert!(is_wanted("blob:https://www.pelis.com.pe/1", PAGE, "", false));
    }
}
