mod download;
mod mbz;
mod meta;
mod tools;

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use download::{Analysis, DlState, Job};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct EngineStatus {
    installed: bool,
    version: Option<String>,
}

fn status(app: &AppHandle) -> EngineStatus {
    let t = tools::locate(app);
    let version = t.version();
    EngineStatus { installed: version.is_some() && t.complete(), version }
}

#[tauri::command]
async fn engine_status(app: AppHandle) -> EngineStatus {
    tauri::async_runtime::spawn_blocking(move || status(&app)).await.unwrap_or(EngineStatus {
        installed: false,
        version: None,
    })
}

#[tauri::command]
async fn install_engine(app: AppHandle) -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let t = tools::locate(&app);
        tools::install(&app, &t).map_err(|e| format!("{e:#}"))?;
        let s = status(&app);
        if !s.installed {
            return Err("@engineNoStart".into());
        }
        Ok(s)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Mise à jour discrète de yt-dlp en arrière-plan.
#[tauri::command]
fn update_engine(app: AppHandle) {
    std::thread::spawn(move || {
        let t = tools::locate(&app);
        if tools::update_if_due(&t) {
            let _ = app.emit("engine://status", status(&app));
        }
    });
}

#[tauri::command]
async fn analyze(app: AppHandle, url: String) -> Result<Analysis, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let t = tools::locate(&app);
        download::analyze(&t, url.trim()).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn start_download(app: AppHandle, state: State<'_, Arc<DlState>>, job: Job) -> Result<String, String> {
    let t = tools::locate(&app);
    download::start(app.clone(), t, state.inner().clone(), job).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn cancel_download(state: State<'_, Arc<DlState>>) {
    let s = state.inner().clone();
    std::thread::spawn(move || s.cancel());
}

#[tauri::command]
fn default_folder(app: AppHandle) -> String {
    app.path()
        .audio_dir()
        .or_else(|_| app.path().home_dir().map(|h| h.join("Music")))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

#[tauri::command]
fn open_folder(path: String) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(&path).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
}

// ------------------------------------------------------------ MusicBrainz

#[derive(Serialize, Clone)]
struct MbProgress {
    phase: &'static str,
    done: usize,
    total: usize,
    current: String,
}

fn tools_dir(folder: &str) -> std::path::PathBuf {
    std::path::Path::new(folder).join(mbz::TOOLS_DIR)
}

fn proposals_path(folder: &str) -> std::path::PathBuf {
    tools_dir(folder).join("propositions_musicbrainz.csv")
}

#[tauri::command]
fn mb_load(folder: String) -> Option<Vec<mbz::Proposal>> {
    mbz::read_proposals(&proposals_path(&folder)).ok()
}

#[tauri::command]
async fn mb_analyze(app: AppHandle, folder: String) -> Result<Vec<mbz::Proposal>, String> {
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Vec<mbz::Proposal>> {
        mbz::CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
        let root = std::path::PathBuf::from(&folder);
        let out = tools_dir(&folder);
        std::fs::create_dir_all(&out)?;
        let _ = app.emit("mb://progress", MbProgress { phase: "scan", done: 0, total: 0, current: String::new() });
        let inv = mbz::scan(&root);
        if inv.is_empty() {
            anyhow::bail!("@noTracks");
        }
        mbz::write_csv(&out.join("inventaire_morceaux.csv"), &inv)?;
        let mut mb = mbz::Mb::open(out.join("cache_musicbrainz.json"));
        let mut props = Vec::new();
        for (i, row) in inv.iter().enumerate() {
            if mbz::CANCEL.load(std::sync::atomic::Ordering::SeqCst) {
                mb.save();
                anyhow::bail!("@cancelledAnalysis");
            }
            let name = std::path::Path::new(&row.chemin.replace('\\', "/"))
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let _ = app.emit("mb://progress", MbProgress { phase: "search", done: i, total: inv.len(), current: name });
            props.push(mbz::propose(&mut mb, row));
            if i % 25 == 24 {
                mb.save();
            }
        }
        mb.save();
        mbz::write_csv(&proposals_path(&folder), &props)?;
        Ok(props)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn mb_apply(app: AppHandle, folder: String, chemins: Vec<String>) -> Result<mbz::ApplyResult, String> {
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<mbz::ApplyResult> {
        mbz::CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
        let path = proposals_path(&folder);
        let mut rows = mbz::read_proposals(&path)?;
        let set: std::collections::HashSet<&String> = chemins.iter().collect();
        for r in rows.iter_mut() {
            r.appliquer = if set.contains(&r.chemin) { "oui".into() } else { "non".into() };
        }
        mbz::write_csv(&path, &rows)?;
        mbz::apply(std::path::Path::new(&folder), &rows, |done, total, cur| {
            let _ = app.emit("mb://progress", MbProgress { phase: "apply", done, total, current: cur.to_string() });
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn mb_restore(folder: String) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || mbz::restore_last(std::path::Path::new(&folder)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn mb_cancel() {
    mbz::CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
fn mb_csv_path(folder: String) -> String {
    proposals_path(&folder).to_string_lossy().to_string()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Arc::new(DlState::default()))
        .invoke_handler(tauri::generate_handler![
            engine_status,
            install_engine,
            update_engine,
            analyze,
            start_download,
            cancel_download,
            default_folder,
            open_folder,
            mb_load,
            mb_analyze,
            mb_apply,
            mb_restore,
            mb_cancel,
            mb_csv_path
        ])
        .run(tauri::generate_context!())
        .expect("erreur au lancement d'Ecco DL");
}
