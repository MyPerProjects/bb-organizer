use crate::crawler::{build_bb_client, BB_ORIGIN};
use crate::models::{
    DownloadErrorItem, DownloadProgress, DownloadRequest, DownloadSummary, ExternalLinkItem,
};
use html_escape::{encode_double_quoted_attribute, encode_text};
use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, Url};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

const MAX_CONCURRENT_DOWNLOADS: usize = 4;
const MAX_RETRIES: usize = 2;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_SEGMENT_CHARS: usize = 120;

struct ResolvedTask {
    index: usize,
    candidate_urls: Vec<String>,
    final_path: PathBuf,
    display_name: String,
    relative_display: String,
}

enum TaskOutcome {
    Downloaded,
    Skipped,
    SessionExpired,
    Failed(DownloadErrorItem),
}

enum AttemptError {
    Retryable(String),
    TryNextCandidate(String),
    Fatal(String),
    SessionExpired,
    Cancelled,
}

pub async fn execute_downloads(
    app: &AppHandle,
    cookies: &[(String, String)],
    validated_urls: &HashMap<String, Vec<String>>,
    request: DownloadRequest,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadSummary, String> {
    let base_dir = PathBuf::from(&request.destination_dir);
    let base_meta = fs::metadata(fs_path(&base_dir))
        .await
        .map_err(|_| "La carpeta destino seleccionada no existe o no es accesible.".to_string())?;
    if !base_meta.is_dir() {
        return Err("La ruta destino seleccionada no es un directorio válido.".to_string());
    }

    let course_folder = sanitize_segment(&request.course_folder_name, false)
        .unwrap_or_else(|| "Curso_Blackboard".to_string());
    let course_dir = base_dir.join(&course_folder);

    fs::create_dir_all(fs_path(&course_dir))
        .await
        .map_err(|e| format!("No se pudo crear la carpeta del curso: {}", e))?;

    for folder_segments in &request.folders {
        if let Some(safe_rel) = sanitize_folder_segments(folder_segments) {
            let folder_path = course_dir.join(safe_rel);
            if folder_path.starts_with(&course_dir) {
                fs::create_dir_all(fs_path(&folder_path))
                    .await
                    .map_err(|e| format!("Error creando subcarpeta: {}", e))?;
            }
        }
    }

    let mut used_paths = HashSet::<String>::new();
    let mut resolved_tasks = Vec::with_capacity(request.tasks.len());
    let mut pre_errors = Vec::new();

    for (index, task) in request.tasks.iter().enumerate() {
        let display_target = if task.folder_segments.is_empty() {
            task.file_name.clone()
        } else {
            format!("{}/{}", task.folder_segments.join("/"), task.file_name)
        };

        let Some(raw_candidates) = validated_urls.get(&task.file_id) else {
            pre_errors.push(DownloadErrorItem {
                file_name: task.file_name.clone(),
                target_path: display_target,
                reason: "El archivo no figura en el escaneo actual. Vuelve a escanear el curso."
                    .to_string(),
            });
            continue;
        };

        let safe_candidates: Vec<String> = raw_candidates
            .iter()
            .filter(|u| u.starts_with(BB_ORIGIN))
            .cloned()
            .collect();

        if safe_candidates.is_empty() {
            pre_errors.push(DownloadErrorItem {
                file_name: task.file_name.clone(),
                target_path: display_target,
                reason: "URL bloqueada por política de seguridad.".to_string(),
            });
            continue;
        }

        let Some(safe_rel) = sanitize_task_path(&task.folder_segments, &task.file_name) else {
            pre_errors.push(DownloadErrorItem {
                file_name: task.file_name.clone(),
                target_path: display_target,
                reason: "Nombre de archivo inválido.".to_string(),
            });
            continue;
        };

        let unique_rel = resolve_unique_relative_path(&safe_rel, &mut used_paths);
        let final_path = course_dir.join(&unique_rel);

        if !final_path.starts_with(&course_dir) {
            pre_errors.push(DownloadErrorItem {
                file_name: task.file_name.clone(),
                target_path: display_target,
                reason: "Ruta fuera de la carpeta del curso.".to_string(),
            });
            continue;
        }

        let display_name = final_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archivo")
            .to_string();

        resolved_tasks.push(ResolvedTask {
            index,
            candidate_urls: safe_candidates,
            final_path,
            display_name,
            relative_display: unique_rel.to_string_lossy().to_string(),
        });
    }

    let total = resolved_tasks.len();
    let completed = Arc::new(AtomicUsize::new(0));
    let session_expired = Arc::new(AtomicBool::new(false));
    let mut downloaded = 0usize;
    let mut errors = pre_errors;

    if total > 0 {
        let (client, xsrf_token) = build_bb_client(cookies)?;
        let client = Arc::new(client);
        let xsrf_token = Arc::new(xsrf_token);
        let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS));

        emit_progress(app, 0, total, "Preparando descargas...".to_string(), "starting");

        let mut join_set = JoinSet::new();

        for task in resolved_tasks {
            let permit_sem = Arc::clone(&semaphore);
            let client = Arc::clone(&client);
            let xsrf_token = Arc::clone(&xsrf_token);
            let cancel = Arc::clone(&cancel_flag);
            let expired = Arc::clone(&session_expired);
            let completed_counter = Arc::clone(&completed);
            let app_handle = app.clone();

            join_set.spawn(async move {
                let Ok(_permit) = permit_sem.acquire_owned().await else {
                    return TaskOutcome::Skipped;
                };

                if cancel.load(Ordering::Relaxed) || expired.load(Ordering::Relaxed) {
                    return TaskOutcome::Skipped;
                }

                let outcome = download_with_candidates(
                    &client,
                    xsrf_token.as_deref(),
                    &task,
                    &cancel,
                )
                .await;

                match &outcome {
                    TaskOutcome::Downloaded => {
                        let done = completed_counter.fetch_add(1, Ordering::Relaxed) + 1;
                        emit_progress(&app_handle, done, total, task.display_name.clone(), "ok");
                    }
                    TaskOutcome::Failed(_) => {
                        let done = completed_counter.fetch_add(1, Ordering::Relaxed) + 1;
                        emit_progress(&app_handle, done, total, task.display_name.clone(), "error");
                    }
                    TaskOutcome::SessionExpired => {
                        expired.store(true, Ordering::SeqCst);
                        let done = completed_counter.load(Ordering::Relaxed);
                        emit_progress(
                            &app_handle,
                            done,
                            total,
                            "Sesión de Blackboard expirada".to_string(),
                            "expired",
                        );
                    }
                    TaskOutcome::Skipped => {}
                }

                outcome
            });
        }

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(TaskOutcome::Downloaded) => downloaded += 1,
                Ok(TaskOutcome::Failed(err)) => errors.push(err),
                Ok(TaskOutcome::SessionExpired) => {
                    session_expired.store(true, Ordering::SeqCst);
                }
                Ok(TaskOutcome::Skipped) => {}
                Err(join_err) => {
                    errors.push(DownloadErrorItem {
                        file_name: "Tarea interna".to_string(),
                        target_path: String::new(),
                        reason: format!("Fallo inesperado en hilo de descarga: {}", join_err),
                    });
                }
            }
        }
    }

    let cancelled = cancel_flag.load(Ordering::Relaxed);
    let expired = session_expired.load(Ordering::SeqCst);
    let mut links_file_created = false;

    if !request.external_links.is_empty() && !cancelled {
        let links_path = course_dir.join("_Enlaces_Externos.html");
        match write_external_links_html(
            &links_path,
            &request.course_folder_name,
            &request.external_links,
        )
        .await
        {
            Ok(()) => links_file_created = true,
            Err(e) => errors.push(DownloadErrorItem {
                file_name: "_Enlaces_Externos.html".to_string(),
                target_path: "_Enlaces_Externos.html".to_string(),
                reason: e,
            }),
        }
    }

    let final_status = if expired {
        "expired"
    } else if cancelled {
        "cancelled"
    } else {
        "done"
    };

    emit_progress(
        app,
        completed.load(Ordering::Relaxed),
        total,
        if cancelled {
            "Descarga cancelada".to_string()
        } else if expired {
            "Sesión expirada".to_string()
        } else {
            "Proceso finalizado".to_string()
        },
        final_status,
    );

    Ok(DownloadSummary {
        downloaded,
        failed: errors.len(),
        cancelled,
        session_expired: expired,
        course_dir: course_dir.to_string_lossy().to_string(),
        links_file_created,
        errors,
    })
}

async fn download_with_candidates(
    client: &Client,
    xsrf_token: Option<&str>,
    task: &ResolvedTask,
    cancel_flag: &AtomicBool,
) -> TaskOutcome {
    let mut last_error = "No se encontró una URL válida para descargar.".to_string();

    for url in &task.candidate_urls {
        for attempt in 0..=MAX_RETRIES {
            if cancel_flag.load(Ordering::Relaxed) {
                return TaskOutcome::Skipped;
            }

            match download_single_file(client, xsrf_token, url, task, cancel_flag).await {
                Ok(()) => return TaskOutcome::Downloaded,
                Err(AttemptError::Cancelled) => return TaskOutcome::Skipped,
                Err(AttemptError::SessionExpired) => return TaskOutcome::SessionExpired,
                Err(AttemptError::TryNextCandidate(reason)) => {
                    last_error = reason;
                    break;
                }
                Err(AttemptError::Fatal(reason)) => {
                    return TaskOutcome::Failed(DownloadErrorItem {
                        file_name: task.display_name.clone(),
                        target_path: task.relative_display.clone(),
                        reason,
                    });
                }
                Err(AttemptError::Retryable(reason)) => {
                    last_error = reason;
                    if attempt < MAX_RETRIES {
                        let backoff = Duration::from_millis(600 * (attempt as u64 + 1));
                        tokio::time::sleep(backoff).await;
                    }
                }
            }
        }
    }

    TaskOutcome::Failed(DownloadErrorItem {
        file_name: task.display_name.clone(),
        target_path: task.relative_display.clone(),
        reason: last_error,
    })
}

async fn is_bb_session_alive(client: &Client, xsrf_token: Option<&str>) -> bool {
    let mut req = client
        .get(format!("{}/learn/api/public/v1/users/me", BB_ORIGIN))
        .header("Accept", "application/json");
    if let Some(xsrf) = xsrf_token {
        req = req.header("X-Blackboard-XSRF", xsrf);
    }

    match tokio::time::timeout(Duration::from_secs(10), req.send()).await {
        Ok(Ok(res)) => res.status().is_success() && !is_login_redirect(res.url()),
        _ => true,
    }
}

fn is_expected_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "xhtml"))
        .unwrap_or(false)
}

async fn download_single_file(
    client: &Client,
    xsrf_token: Option<&str>,
    url: &str,
    task: &ResolvedTask,
    cancel_flag: &AtomicBool,
) -> Result<(), AttemptError> {
    if let Some(parent) = task.final_path.parent() {
        fs::create_dir_all(fs_path(parent))
            .await
            .map_err(|e| AttemptError::Fatal(format!("No se pudo crear carpeta destino: {}", e)))?;
    }

    let mut req = client.get(url);
    if let Some(xsrf) = xsrf_token {
        req = req.header("X-Blackboard-XSRF", xsrf);
    }

    let mut response = tokio::time::timeout(REQUEST_TIMEOUT, req.send())
        .await
        .map_err(|_| AttemptError::Retryable("Tiempo de espera agotado al conectar.".to_string()))?
        .map_err(|e| AttemptError::Retryable(format!("Error de red: {}", e)))?;

    let final_url = response.url().clone();
    let status = response.status();

    if is_login_redirect(&final_url) || status.as_u16() == 401 {
        return Err(AttemptError::SessionExpired);
    }

    if !status.is_success() {
        if status.as_u16() == 403 {
            let is_bb_host = final_url
                .host_str()
                .map(|h| h.eq_ignore_ascii_case("aulavirtual.upc.edu.pe"))
                .unwrap_or(false);

            if is_bb_host && !is_bb_session_alive(client, xsrf_token).await {
                return Err(AttemptError::SessionExpired);
            }
            return Err(AttemptError::TryNextCandidate(format!(
                "Sin permisos para este archivo (HTTP {})",
                status
            )));
        }

        if status.as_u16() == 404 || status.as_u16() == 410 {
            return Err(AttemptError::TryNextCandidate(format!(
                "No disponible (HTTP {})",
                status
            )));
        }

        if status.as_u16() == 429 || status.is_server_error() {
            return Err(AttemptError::Retryable(format!(
                "El servidor respondió con HTTP {}",
                status
            )));
        }

        return Err(AttemptError::Fatal(format!(
            "No disponible (HTTP {})",
            status
        )));
    }

    let is_html_response = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("text/html"))
        .unwrap_or(false);

    if is_html_response && !is_expected_html(&task.final_path) {
        if !is_bb_session_alive(client, xsrf_token).await {
            return Err(AttemptError::SessionExpired);
        }
        return Err(AttemptError::TryNextCandidate(
            "El servidor devolvió una página HTML en lugar del archivo.".to_string(),
        ));
    }

    let temp_path = task
        .final_path
        .with_file_name(format!(".bbtmp_{}.part", task.index));
    let temp_fs = fs_path(&temp_path);
    let final_fs = fs_path(&task.final_path);

    let write_result: Result<u64, AttemptError> = async {
        let mut file = File::create(&temp_fs)
            .await
            .map_err(|e| AttemptError::Fatal(format!("Error al crear archivo en disco: {}", e)))?;
        let mut total_bytes: u64 = 0;

        loop {
            if cancel_flag.load(Ordering::Relaxed) {
                return Err(AttemptError::Cancelled);
            }

            let next_chunk = tokio::time::timeout(CHUNK_TIMEOUT, response.chunk())
                .await
                .map_err(|_| {
                    AttemptError::Retryable("Conexión detenida durante la descarga.".to_string())
                })?
                .map_err(|e| {
                    AttemptError::Retryable(format!("Error leyendo datos del servidor: {}", e))
                })?;

            match next_chunk {
                Some(bytes) => {
                    total_bytes += bytes.len() as u64;
                    file.write_all(&bytes).await.map_err(|e| {
                        AttemptError::Fatal(format!("Error escribiendo en disco: {}", e))
                    })?;
                }
                None => break,
            }
        }

        file.flush()
            .await
            .map_err(|e| AttemptError::Fatal(format!("Error guardando archivo en disco: {}", e)))?;
        drop(file);
        Ok(total_bytes)
    }
    .await;

    let bytes_written = match write_result {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = fs::remove_file(&temp_fs).await;
            return Err(err);
        }
    };

    if bytes_written == 0 {
        let _ = fs::remove_file(&temp_fs).await;
        return Err(AttemptError::TryNextCandidate(
            "El archivo descargado está vacío (0 bytes).".to_string(),
        ));
    }

    if let Err(rename_err) = fs::rename(&temp_fs, &final_fs).await {
        let _ = fs::remove_file(&final_fs).await;
        if let Err(retry_err) = fs::rename(&temp_fs, &final_fs).await {
            let _ = fs::remove_file(&temp_fs).await;
            return Err(AttemptError::Fatal(format!(
                "No se pudo finalizar el guardado ({}; {})",
                rename_err, retry_err
            )));
        }
    }

    Ok(())
}

#[cfg(windows)]
fn fs_path(path: &Path) -> PathBuf {
    if !path.is_absolute() {
        return path.to_path_buf();
    }
    let s = path.to_string_lossy();
    if s.starts_with(r"\\?\") {
        return path.to_path_buf();
    }
    let normalized = s.replace('/', r"\");
    if let Some(unc) = normalized.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{}", unc))
    } else {
        PathBuf::from(format!(r"\\?\{}", normalized))
    }
}

#[cfg(not(windows))]
fn fs_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

fn is_login_redirect(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if host.contains("login.microsoftonline.com")
        || host.contains("login.live.com")
        || host.contains("adfs.")
    {
        return true;
    }

    let path = url.path().to_ascii_lowercase();
    host == "aulavirtual.upc.edu.pe"
        && (path.starts_with("/webapps/login") || path.contains("/auth-saml/saml/login"))
}

fn emit_progress(app: &AppHandle, current: usize, total: usize, file_name: String, status: &str) {
    let _ = app.emit(
        "download-progress",
        DownloadProgress {
            current,
            total,
            file_name,
            status: status.to_string(),
        },
    );
}

fn sanitize_folder_segments(segments: &[String]) -> Option<PathBuf> {
    let mut clean_path = PathBuf::new();
    for seg in segments {
        if let Some(clean) = sanitize_segment(seg, false) {
            clean_path.push(clean);
        }
    }
    if clean_path.as_os_str().is_empty() {
        None
    } else {
        Some(clean_path)
    }
}

fn sanitize_task_path(folder_segments: &[String], file_name: &str) -> Option<PathBuf> {
    let clean_file = sanitize_segment(file_name, true)?;
    let mut clean_path = sanitize_folder_segments(folder_segments).unwrap_or_default();
    clean_path.push(clean_file);
    Some(clean_path)
}

fn sanitize_segment(raw: &str, preserve_ext: bool) -> Option<String> {
    let replaced: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();

    let mut cleaned = replaced
        .trim()
        .trim_end_matches(['.', ' '])
        .to_string();

    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return None;
    }

    let stem_before_dot = cleaned.split('.').next().unwrap_or(&cleaned);
    if is_windows_reserved_name(stem_before_dot) {
        cleaned = format!("_{}", cleaned);
    }

    if cleaned.chars().count() > MAX_SEGMENT_CHARS {
        if preserve_ext {
            if let Some(dot_pos) = cleaned.rfind('.') {
                let ext = &cleaned[dot_pos..];
                let ext_chars = ext.chars().count();
                if ext_chars > 1 && ext_chars <= 15 && dot_pos > 0 {
                    let allowed_stem = MAX_SEGMENT_CHARS.saturating_sub(ext_chars);
                    let truncated_stem: String =
                        cleaned[..dot_pos].chars().take(allowed_stem).collect();
                    cleaned = format!("{}{}", truncated_stem.trim_end_matches(['.', ' ']), ext);
                } else {
                    cleaned = cleaned.chars().take(MAX_SEGMENT_CHARS).collect();
                }
            } else {
                cleaned = cleaned.chars().take(MAX_SEGMENT_CHARS).collect();
            }
        } else {
            cleaned = cleaned
                .chars()
                .take(MAX_SEGMENT_CHARS)
                .collect::<String>()
                .trim_end_matches(['.', ' '])
                .to_string();
        }
    }

    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn is_windows_reserved_name(name: &str) -> bool {
    matches!(
        name.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn resolve_unique_relative_path(relative: &Path, used_keys: &mut HashSet<String>) -> PathBuf {
    let initial_key = relative.to_string_lossy().to_lowercase();
    if used_keys.insert(initial_key) {
        return relative.to_path_buf();
    }

    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let stem = relative
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("archivo");
    let ext = relative.extension().and_then(|e| e.to_str());

    let mut counter = 1usize;
    loop {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{} ({}).{}", stem, counter, e),
            _ => format!("{} ({})", stem, counter),
        };
        let candidate_path = parent.join(candidate_name);
        let key = candidate_path.to_string_lossy().to_lowercase();
        if used_keys.insert(key) {
            return candidate_path;
        }
        counter += 1;
    }
}

async fn write_external_links_html(
    path: &Path,
    course_name: &str,
    links: &[ExternalLinkItem],
) -> Result<(), String> {
    let mut grouped: BTreeMap<&str, Vec<&ExternalLinkItem>> = BTreeMap::new();
    for link in links {
        grouped
            .entry(link.folder_path.as_str())
            .or_default()
            .push(link);
    }

    let mut sections_html = String::new();
    for (folder, items) in grouped {
        sections_html.push_str("<section class=\"group\"><h2>");
        sections_html.push_str(&encode_text(folder));
        sections_html.push_str("</h2><ul>");

        for item in items {
            let trimmed_url = item.url.trim();
            let is_safe_url =
                trimmed_url.starts_with("https://") || trimmed_url.starts_with("http://");

            sections_html.push_str("<li>");
            if is_safe_url {
                sections_html.push_str("<a href=\"");
                sections_html.push_str(&encode_double_quoted_attribute(trimmed_url));
                sections_html.push_str("\" target=\"_blank\" rel=\"noopener noreferrer\">");
                sections_html.push_str(&encode_text(&item.title));
                sections_html.push_str("</a><span class=\"url\">");
                sections_html.push_str(&encode_text(trimmed_url));
                sections_html.push_str("</span>");
            } else {
                sections_html.push_str("<span>");
                sections_html.push_str(&encode_text(&item.title));
                sections_html.push_str("</span><span class=\"url\">");
                sections_html.push_str(&encode_text(trimmed_url));
                sections_html.push_str("</span>");
            }
            sections_html.push_str("</li>");
        }

        sections_html.push_str("</ul></section>");
    }

    let safe_course = encode_text(course_name);
    let html = format!(
        r#"<!doctype html>
<html lang="es">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Enlaces externos - {safe_course}</title>
  <style>
    :root {{ color-scheme: light dark; }}
    body {{
      font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      max-width: 900px;
      margin: 2rem auto;
      padding: 0 1.25rem;
      line-height: 1.5;
    }}
    h1 {{ font-size: 1.4rem; margin-bottom: 0.25rem; }}
    .meta {{ opacity: 0.72; font-size: 0.9rem; margin-bottom: 1.75rem; }}
    .group {{
      border: 1px solid rgba(128, 128, 128, 0.25);
      border-radius: 10px;
      padding: 1rem 1.25rem;
      margin-bottom: 1rem;
    }}
    .group h2 {{ font-size: 1rem; margin: 0 0 0.75rem; }}
    ul {{ margin: 0; padding-left: 1.25rem; }}
    li {{ margin-bottom: 0.6rem; }}
    a {{ font-weight: 600; text-decoration: none; }}
    a:hover {{ text-decoration: underline; }}
    .url {{
      display: block;
      font-size: 0.82rem;
      opacity: 0.68;
      word-break: break-all;
    }}
  </style>
</head>
<body>
  <h1>Enlaces externos: {safe_course}</h1>
  <p class="meta">Total de recursos externos recopilados desde Blackboard UPC: {count}</p>
  {sections_html}
</body>
</html>
"#,
        safe_course = safe_course,
        count = links.len(),
        sections_html = sections_html
    );

    fs::write(fs_path(path), html)
        .await
        .map_err(|e| format!("No se pudo crear _Enlaces_Externos.html: {}", e))
}