mod crawler;
mod downloader;
mod models;

use crawler::{BbCrawler, BB_ORIGIN};
use models::{CourseInfo, CourseScanResult, DownloadRequest, DownloadSummary};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Manager, State, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Mutex;

pub struct AppState {
    pub session_cookies: Mutex<Vec<(String, String)>>,
    pub validated_file_urls: Mutex<HashMap<String, Vec<String>>>,
    pub is_downloading: Arc<AtomicBool>,
    pub cancel_download: Arc<AtomicBool>,
    pub last_downloaded_dir: Mutex<Option<String>>,
}

struct DownloadLockGuard(Arc<AtomicBool>);

impl Drop for DownloadLockGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
async fn abrir_blackboard(app: AppHandle) -> Result<(), String> {
    if let Some(ventana) = app.get_webview_window("bb_login") {
        let _ = ventana.set_focus();
        return Ok(());
    }

    let url = Url::parse(BB_ORIGIN).map_err(|e| e.to_string())?;
    let builder = WebviewWindowBuilder::new(&app, "bb_login", WebviewUrl::External(url))
        .title("Inicio de sesión - Blackboard UPC")
        .inner_size(1100.0, 750.0);

    #[cfg(not(debug_assertions))]
    let builder = builder.incognito(true);

    builder.build().map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
async fn verificar_sesion_y_listar_cursos(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<CourseInfo>, String> {
    let (pairs, ventana_opt) = if let Some(ventana) = app.get_webview_window("bb_login") {
        let url = Url::parse(BB_ORIGIN).map_err(|e| e.to_string())?;
        let raw_cookies = ventana.cookies_for_url(url).map_err(|e| e.to_string())?;

        let pairs: Vec<(String, String)> = raw_cookies
            .iter()
            .map(|c| (c.name().to_string(), c.value().to_string()))
            .collect();

        let tiene_sesion = pairs
            .iter()
            .any(|(name, _)| name == "JSESSIONID" || name == "BbRouter");

        if !tiene_sesion {
            return Err("Aún no se detecta una sesión activa. Completa el inicio de sesión en la ventana de Blackboard.".into());
        }

        (pairs, Some(ventana))
    } else {
        let stored = state.session_cookies.lock().await.clone();
        if stored.is_empty() {
            return Err("Primero abre la ventana de Blackboard e inicia sesión con tu cuenta UPC.".into());
        }
        (stored, None)
    };

    let crawler = BbCrawler::from_cookies(&pairs)?;
    let courses = crawler.fetch_active_courses().await?;

    if let Some(ventana) = ventana_opt {
        let mut stored = state.session_cookies.lock().await;
        *stored = pairs;
        let _ = ventana.close();
    }

    Ok(courses)
}

#[tauri::command]
async fn escanear_curso(
    course_id: String,
    course_name: String,
    state: State<'_, AppState>,
) -> Result<CourseScanResult, String> {
    if state.is_downloading.load(Ordering::SeqCst) {
        return Err("Espera a que finalice o se cancele la descarga actual antes de escanear otro curso.".into());
    }

    let pairs = {
        let stored = state.session_cookies.lock().await;
        if stored.is_empty() {
            return Err("No hay una sesión activa en memoria. Conecta tu cuenta primero.".into());
        }
        stored.clone()
    };

    let crawler = BbCrawler::from_cookies(&pairs)?;
    let mut new_registry = HashMap::new();
    let result = crawler
        .scan_course(&course_id, &course_name, &mut new_registry)
        .await?;

    {
        let mut registry = state.validated_file_urls.lock().await;
        *registry = new_registry;
    }

    Ok(result)
}

#[tauri::command]
async fn descargar_curso(
    app: AppHandle,
    state: State<'_, AppState>,
    request: DownloadRequest,
) -> Result<DownloadSummary, String> {
    if state
        .is_downloading
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Ya hay una descarga en curso.".into());
    }

    let _lock_guard = DownloadLockGuard(Arc::clone(&state.is_downloading));
    state.cancel_download.store(false, Ordering::SeqCst);

    let cookies = {
        let stored = state.session_cookies.lock().await;
        if stored.is_empty() {
            return Err("No hay una sesión activa en memoria. Vuelve a iniciar sesión.".into());
        }
        stored.clone()
    };

    let validated_urls = state.validated_file_urls.lock().await.clone();

    let summary = downloader::execute_downloads(
        &app,
        &cookies,
        &validated_urls,
        request,
        Arc::clone(&state.cancel_download),
    )
    .await?;

    {
        let mut last_dir = state.last_downloaded_dir.lock().await;
        *last_dir = Some(summary.course_dir.clone());
    }

    Ok(summary)
}

#[tauri::command]
fn cancelar_descarga(state: State<'_, AppState>) -> Result<(), String> {
    state.cancel_download.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
async fn abrir_carpeta_destino(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let dir = {
        let stored = state.last_downloaded_dir.lock().await;
        stored
            .clone()
            .ok_or_else(|| "Todavía no se ha completado ninguna descarga.".to_string())?
    };

    if !Path::new(&dir).is_dir() {
        return Err("La carpeta del curso ya no existe en la ubicación guardada.".into());
    }

    app.opener()
        .open_path(dir, None::<&str>)
        .map_err(|e| format!("No se pudo abrir el explorador de archivos: {}", e))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            session_cookies: Mutex::new(Vec::new()),
            validated_file_urls: Mutex::new(HashMap::new()),
            is_downloading: Arc::new(AtomicBool::new(false)),
            cancel_download: Arc::new(AtomicBool::new(false)),
            last_downloaded_dir: Mutex::new(None),
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            abrir_blackboard,
            verificar_sesion_y_listar_cursos,
            escanear_curso,
            descargar_curso,
            cancelar_descarga,
            abrir_carpeta_destino
        ])
        .run(tauri::generate_context!())
        .expect("Error al iniciar la aplicación Tauri");
}