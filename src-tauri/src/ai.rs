//! Puente entre el panel de IA y los proveedores.
//!
//! La interfaz construye la petición y decide qué herramientas ejecutar; aquí solo se añade la
//! clave y se reenvía la respuesta en streaming. Las claves viven en el Administrador de
//! credenciales de Windows y nunca se devuelven a la interfaz.

use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::ipc::Channel;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::*;
use windows_core::{HSTRING, PCWSTR, PWSTR};

const PROVIDERS: [&str; 3] = ["claude", "openai", "gemini"];

/// Última petición cancelada; las peticiones se numeran en orden creciente.
static CANCELLED: AtomicU32 = AtomicU32::new(0);

// ---------------------------------------------------------------- claves

fn target(provider: &str) -> Result<HSTRING, String> {
    if !PROVIDERS.contains(&provider) {
        return Err("Proveedor desconocido".into());
    }
    Ok(HSTRING::from(format!("VicBrow/{provider}")))
}

fn read_key(provider: &str) -> Option<String> {
    let name = target(provider).ok()?;
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        CredReadW(&name, CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let blob = std::slice::from_raw_parts(
            (*found).CredentialBlob,
            (*found).CredentialBlobSize as usize,
        );
        let key = String::from_utf8(blob.to_vec()).ok();
        CredFree(found.cast());
        key
    }
}

/// Qué proveedores tienen clave guardada (nunca la clave en sí).
#[tauri::command]
pub fn ai_keys() -> Value {
    PROVIDERS.iter().map(|p| (p.to_string(), json!(read_key(p).is_some()))).collect()
}

/// Guarda la clave de un proveedor; vacía la borra.
#[tauri::command]
pub fn ai_set_key(provider: String, key: String) -> Result<(), String> {
    let name = target(&provider)?;
    let mut key = key.trim().as_bytes().to_vec();
    unsafe {
        if key.is_empty() {
            return match CredDeleteW(&name, CRED_TYPE_GENERIC, None) {
                Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => Err(e.message()),
                _ => Ok(()),
            };
        }
        if key.len() > 1024 || !key.iter().all(u8::is_ascii_graphic) {
            return Err("La clave contiene espacios o caracteres no válidos".into());
        }
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(PCWSTR(name.as_ptr()).0.cast_mut()),
            CredentialBlobSize: key.len() as u32,
            CredentialBlob: key.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        CredWriteW(&credential, 0).map_err(|e| e.message())
    }
}

// ---------------------------------------------------------------- peticiones

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(20)))
            // Hasta que empieza la respuesta; después puede durar lo que haga falta.
            .timeout_recv_response(Some(Duration::from_secs(90)))
            .timeout_global(Some(Duration::from_secs(15 * 60)))
            .build()
            .into()
    })
}

/// Dirección base del proveedor. Solo en compilaciones de desarrollo se puede desviar a un
/// servidor simulado, para que la versión final no envíe claves a otro sitio.
fn base(official: &str) -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("VICBROW_AI_BASE") {
        return url;
    }
    official.to_string()
}

fn send(id: u32, provider: &str, model: &str, body: Value, events: &Channel<Value>) -> Result<(), String> {
    let key = read_key(provider).ok_or("Falta la clave API de este proveedor")?;
    if model.is_empty() || !model.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)) {
        return Err("Modelo no válido".into());
    }
    let http = agent();
    let request = match provider {
        "claude" => http
            .post(format!("{}/v1/messages", base("https://api.anthropic.com")))
            .header("x-api-key", key)
            .header("anthropic-version", "2026-10-21")
            .header("anthropic-beta", "server-side-fallback-2026-07-01"),
        "openai" => http
            .post(format!("{}/v1/responses", base("https://api.openai.com")))
            .header("authorization", format!("Bearer {key}")),
        "gemini" => http
            .post(format!(
                "{}/v1beta/models/{model}:streamGenerateContent?alt=sse",
                base("https://generativelanguage.googleapis.com")
            ))
            .header("x-goog-api-key", key),
        _ => return Err("Proveedor desconocido".into()),
    };
    let mut response = request
        .header("content-type", "application/json")
        .send(body.to_string())
        .map_err(|e| match e {
            ureq::Error::Timeout(_) => "El proveedor no responde. Prueba otra vez o elige otro modelo".into(),
            e => format!("No se pudo conectar: {e}"),
        })?;

    let status = response.status().as_u16();
    if status != 200 {
        let mut text = String::new();
        let _ = response.body_mut().as_reader().take(64 * 1024).read_to_string(&mut text);
        return Err(describe(status, &text));
    }

    // SSE: cada evento de estas API ocupa una sola línea `data:`.
    for line in BufReader::new(response.body_mut().as_reader()).lines() {
        if CANCELLED.load(Ordering::Relaxed) >= id {
            return Ok(());
        }
        let line = line.map_err(|e| format!("Se cortó la conexión: {e}"))?;
        if let Some(event) = line.strip_prefix("data:").and_then(|d| serde_json::from_str(d.trim()).ok()) {
            let event: Value = event;
            events.send(event).map_err(|e| e.to_string())?;
        }
    }
    // La orden puede resolverse antes de que lleguen los últimos eventos del canal.
    events.send(json!({ "vicbrow_end": true })).map_err(|e| e.to_string())
}

fn describe(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            let v = v.get(0).cloned().unwrap_or(v);
            v["error"]["message"].as_str().map(str::to_string)
        })
        .unwrap_or_default();
    let reason = match status {
        401 | 403 => "La clave API no es válida o no tiene permiso",
        404 => "El modelo no está disponible para tu cuenta",
        413 => "La conversación es demasiado larga. Empieza una nueva",
        429 => "Límite de uso o de saldo alcanzado",
        500..=599 => "El proveedor tiene problemas. Prueba dentro de un momento",
        _ => "El proveedor rechazó la petición",
    };
    if detail.is_empty() {
        format!("{reason} (error {status}).")
    } else {
        format!("{reason} (error {status}): {detail}")
    }
}

/// Envía una petición y emite cada evento del streaming. Termina cuando acaba la respuesta.
#[tauri::command]
pub async fn ai_request(
    id: u32,
    provider: String,
    model: String,
    body: Value,
    events: Channel<Value>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || send(id, &provider, &model, body, &events))
        .await
        .map_err(|e| e.to_string())?
}

/// Cancela la petición `id` y las anteriores.
#[tauri::command]
pub fn ai_cancel(id: u32) {
    CANCELLED.fetch_max(id, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explica_los_errores() {
        let claude = r#"{"type":"error","error":{"type":"x","message":"invalid x-api-key"}}"#;
        assert!(describe(401, claude).ends_with("(error 401): invalid x-api-key"));
        let gemini = r#"[{"error":{"code":429,"message":"quota"}}]"#;
        assert!(describe(429, gemini).ends_with(": quota"));
        assert!(describe(503, "<html>").ends_with("(error 503)."));
    }

    #[test]
    fn solo_acepta_proveedores_conocidos() {
        assert!(target("claude").is_ok());
        assert!(target("../otro").is_err());
    }
}
