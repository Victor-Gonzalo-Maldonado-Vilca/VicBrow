//! Listas grandes de anuncios y de sitios peligrosos, descargadas a petición del usuario.
//! Se guardan como texto y en memoria ocupan 8 bytes por dominio.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::adblock::split;
use crate::popups::same_site;

const ADS: (&str, &[&str]) = ("anuncios.txt", &["https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts"]);
const DANGER: (&str, &[&str]) = (
    "peligrosos.txt",
    &[
        "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-hosts-online.txt",
        "https://malware-filter.gitlab.io/malware-filter/phishing-filter-hosts.txt",
    ],
);
/// Dominio ficticio de `tests/security_test.html`.
const TEST_DANGER: &str = "malware.vicbrow.test";
const MAX_BYTES: usize = 15 * 1024 * 1024;

#[derive(Default)]
struct Lists {
    ads: Vec<u64>,
    danger: Vec<u64>,
}

static LISTS: RwLock<Lists> = RwLock::new(Lists { ads: Vec::new(), danger: Vec::new() });

fn hash(domain: &str) -> u64 {
    let mut h = DefaultHasher::new();
    domain.hash(&mut h);
    h.finish()
}

/// Dominio de una línea: `dominio.com` o formato hosts, `0.0.0.0 dominio.com`.
fn domain(line: &str) -> Option<String> {
    let mut words = line.split('#').next()?.split_whitespace();
    let first = words.next()?;
    let name = match first {
        "0.0.0.0" | "127.0.0.1" | "::" | "::1" => words.next()?,
        _ => first,
    };
    let valid = name.contains('.')
        && !name.ends_with(".localdomain")
        && name.parse::<std::net::IpAddr>().is_err()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    valid.then(|| name.to_ascii_lowercase())
}

fn index(text: &str) -> Vec<u64> {
    let mut out: Vec<u64> = text.lines().filter_map(domain).map(|d| hash(&d)).collect();
    out.sort_unstable();
    out.dedup();
    out.shrink_to_fit();
    out
}

/// El dominio o alguno de los que lo contienen está en la lista.
fn listed(list: &[u64], host: &str) -> bool {
    let mut name = host;
    while !list.is_empty() && name.contains('.') {
        if list.binary_search(&hash(name)).is_ok() {
            return true;
        }
        name = name.split_once('.').map_or("", |(_, parent)| parent);
    }
    false
}

/// Anuncio o rastreador de la lista grande, salvo que sea el propio sitio que se visita.
pub fn is_ad(url: &str, page: &str) -> bool {
    let Some((host, _)) = split(url) else { return false };
    LISTS.read().is_ok_and(|l| listed(&l.ads, &host)) && !same_site(url, page)
}

pub fn is_dangerous(url: &str) -> bool {
    let Some((host, _)) = split(url) else { return false };
    host == TEST_DANGER || LISTS.read().is_ok_and(|l| listed(&l.danger, &host))
}

/// Carga las listas guardadas. Pensada para un hilo aparte.
pub fn load(dir: &Path) -> Value {
    let read = |name| fs::read_to_string(dir.join(name)).map(|t| index(&t)).unwrap_or_default();
    let lists = Lists { ads: read(ADS.0), danger: read(DANGER.0) };
    let updated = fs::metadata(dir.join(ADS.0))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    let info = json!({ "ads": lists.ads.len(), "danger": lists.danger.len(), "updated": updated });
    if let Ok(mut l) = LISTS.write() {
        *l = lists;
    }
    info
}

async fn download(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_BYTES {
            return Err("lista demasiado grande".into());
        }
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

/// Descarga las listas. Si algo falla se conserva entera la versión anterior.
pub async fn update(dir: PathBuf) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut ready = Vec::new();
    for (name, sources) in [ADS, DANGER] {
        let mut text = String::new();
        for source in sources {
            let list = download(&client, source).await?;
            let before = text.len();
            for d in list.lines().filter_map(domain) {
                text.push_str(&d);
                text.push('\n');
            }
            // Una página de error o una lista vacía no debe sustituir a la buena.
            if text.len() - before < 1000 {
                return Err("lista incompleta".into());
            }
        }
        ready.push((name, text));
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, text) in ready {
        let temp = dir.join(format!("{name}.nuevo"));
        fs::write(&temp, text).and_then(|()| fs::rename(&temp, dir.join(name))).map_err(|e| e.to_string())?;
    }
    Ok(load(&dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_hosts_y_dominios() {
        let l = index("# nota\n0.0.0.0 Malo.com # x\n127.0.0.1 localhost\notro.net\n0.0.0.0 0.0.0.0\n<html>\n");
        assert_eq!(l.len(), 2);
        assert!(listed(&l, "malo.com") && listed(&l, "a.b.malo.com") && listed(&l, "otro.net"));
        assert!(!listed(&l, "nomalo.com") && !listed(&l, "com") && !listed(&[], "malo.com"));
    }
}
