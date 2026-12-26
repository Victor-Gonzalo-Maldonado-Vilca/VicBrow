//! Limpieza de direcciones, HTTPS primero y acortadores.

use tauri::Url;

use crate::popups::{is_login, same_site};

const TRACKING: &[&str] = &[
    "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "yclid", "twclid", "ttclid", "igshid",
    "igsh", "mc_cid", "mc_eid", "_hsenc", "_hsmi", "mkt_tok", "vero_id", "oly_anon_id", "oly_enc_id", "srsltid",
];
const TARGETS: &[&str] = &["url", "to", "r", "redirect", "dest", "destination", "target", "u"];

/// Quita los parámetros de seguimiento sin tocar el resto. `None` si no hay ninguno.
pub fn clean(url: &str) -> Option<String> {
    let (rest, fragment) = url.split_once('#').map_or((url, None), |(a, b)| (a, Some(b)));
    let (base, query) = rest.split_once('?')?;
    let tracking = |p: &&str| {
        let name = p.split('=').next().unwrap_or_default().to_ascii_lowercase();
        name.starts_with("utm_") || TRACKING.contains(&name.as_str())
    };
    if !url.starts_with("http") || !query.split('&').any(|p| tracking(&p)) {
        return None;
    }
    let kept: Vec<_> = query.split('&').filter(|p| !tracking(p)).collect();
    let mut out = base.to_string();
    if !kept.is_empty() {
        out = format!("{out}?{}", kept.join("&"));
    }
    if let Some(f) = fragment {
        out = format!("{out}#{f}");
    }
    Some(out)
}

/// Equipos propios o de la red local, que no suelen tener HTTPS.
fn is_local(url: &Url) -> bool {
    match url.host_str().map(|h| (h, h.trim_matches(['[', ']']).parse::<std::net::IpAddr>())) {
        Some((_, Ok(std::net::IpAddr::V4(ip)))) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Some((_, Ok(std::net::IpAddr::V6(ip)))) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Some((name, Err(_))) => {
            !name.contains('.') || [".localhost", ".local", ".test", ".internal", ".lan"].iter().any(|s| name.ends_with(s))
        }
        None => true,
    }
}

/// La versión segura de una dirección `http://` de internet.
pub fn https(url: &str) -> Option<String> {
    let mut u = Url::parse(url).ok()?;
    if u.scheme() != "http" || is_local(&u) {
        return None;
    }
    u.set_scheme("https").ok()?;
    Some(u.into())
}

/// Destino que un acortador o página intermedia lleva escrito en su dirección.
pub fn shortcut(url: &str) -> Option<String> {
    if is_login(url) {
        return None;
    }
    let target = Url::parse(url)
        .ok()?
        .query_pairs()
        .find(|(k, v)| TARGETS.contains(&k.as_ref()) && (v.starts_with("https://") || v.starts_with("http://")))?
        .1
        .into_owned();
    Url::parse(&target).ok()?.host_str()?;
    (!same_site(url, &target)).then(|| clean(&target).unwrap_or(target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limpia_solo_el_seguimiento() {
        let c = |u| clean(u);
        assert_eq!(c("https://a.com/?utm_source=x&id=1&fbclid=2#p").as_deref(), Some("https://a.com/?id=1#p"));
        assert_eq!(c("https://a.com/x?gclid=2").as_deref(), Some("https://a.com/x"));
        assert_eq!(c("https://a.com/?q=utm_source&b=%20+"), None);
        assert_eq!(c("https://a.com/#?utm_source=1"), None);
    }

    #[test]
    fn https_solo_en_internet() {
        assert_eq!(https("http://a.com:80/x?y=1").as_deref(), Some("https://a.com/x?y=1"));
        for u in ["http://localhost:3000/", "http://192.168.1.1/", "http://[::1]/", "http://router/", "https://a.com/"] {
            assert_eq!(https(u), None, "{u}");
        }
        assert!(https("http://8.8.8.8/").is_some());
    }

    #[test]
    fn encuentra_el_destino() {
        assert_eq!(shortcut("https://corto.es/?url=https%3A%2F%2Fexample.com%2F%3Futm_source%3D1").as_deref(), Some("https://example.com/"));
        assert_eq!(shortcut("file:///C:/t/acortador.html?url=https://example.com").as_deref(), Some("https://example.com"));
        assert_eq!(shortcut("https://a.com/?url=https://www.a.com/x"), None);
        assert_eq!(shortcut("https://a.com/login?redirect=https://b.com/"), None);
        assert_eq!(shortcut("https://a.com/?url=hola"), None);
    }
}
