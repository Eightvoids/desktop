// Eight Voids app – one code base for Windows, macOS, iPhone / iPad and Android.
// One window that opens the Eight Voids sign-in, then the workspace from app.eightvoids.com.
// Desktop adds: taskbar/tray icon, one copy only, saving files to a linked folder (desk.js),
// and the Outlook bridge: reads the person's own classic Outlook on this computer (read only –
// never sends, moves or deletes anything) so their project emails reach Eight Voids without a
// Microsoft 365 admin approval.
// Phones and tablets add: the phone camera and photo library for site photos, notifications,
// outside links opening in the phone's browser (mob.js).

use tauri::{WebviewUrl, WebviewWindowBuilder};

#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(desktop)]
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WindowEvent,
};
#[cfg(desktop)]
use tauri_plugin_notification::NotificationExt;
#[cfg(desktop)]
use tauri_plugin_fs::FsExt;

// Desktop behaviour added to every Eight Voids page shown in the window.
#[cfg(desktop)]
const DESK_JS: &str = include_str!("../desk.js");
// Phone / tablet behaviour added to every Eight Voids page shown in the app.
#[cfg(mobile)]
const MOB_JS: &str = include_str!("../mob.js");

#[cfg(desktop)]
static TOLD_TRAY: AtomicBool = AtomicBool::new(false);

// ---------- Outlook bridge (Windows, classic Outlook) – read only ----------
#[cfg(desktop)]
mod outlook {
    pub const COMMON: &str = include_str!("../ps/outlook_common.ps1");
    pub const FOLDERS: &str = include_str!("../ps/outlook_folders.ps1");
    pub const READ: &str = include_str!("../ps/outlook_read.ps1");
    pub const SAVE: &str = include_str!("../ps/outlook_save_atts.ps1");
    pub const TEST: &str = include_str!("../ps/outlook_test.ps1");
    pub const CAL: &str = include_str!("../ps/outlook_calendar.ps1");
    pub const ACX: &str = include_str!("../ps/outlook_aconex.ps1");

    #[allow(dead_code)]
    fn b64(data: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
        for c in data.chunks(3) {
            let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(T[(n >> 18) as usize & 63] as char);
            out.push(T[(n >> 12) as usize & 63] as char);
            out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
            out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
        }
        out
    }

    /// Runs one of the fixed scripts above (never anything sent by a page) with its settings in environment variables.
    #[cfg(windows)]
    pub fn run(script: &str, envs: Vec<(&'static str, String)>) -> Result<String, String> {
        ps(format!("{}\n{}", COMMON, script), envs, "Outlook did not answer – is classic Outlook open?")
    }

    /// Runs a fixed script without the Outlook helpers (used by the app update download).
    #[cfg(windows)]
    pub fn run_plain(script: &str, envs: Vec<(&'static str, String)>) -> Result<String, String> {
        ps(script.to_string(), envs, "The download did not finish – check the internet connection and try again.")
    }

    /// 1.6.1: runs a fixed script with its own "did not work" message (used to send a file to the Recycle Bin).
    #[cfg(windows)]
    pub fn run_plain_msg(script: &str, envs: Vec<(&'static str, String)>, fallback: &str) -> Result<String, String> {
        ps(script.to_string(), envs, fallback)
    }

    /// Starts a fixed script on its own (it keeps running after Eight Voids closes) – used to install an update.
    #[cfg(windows)]
    pub fn spawn_plain(script: &str, envs: Vec<(&'static str, String)>) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let mut c = std::process::Command::new("powershell.exe");
        let enc = b64(&utf16);
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", enc.as_str()]);
        for (k, v) in envs {
            c.env(k, v);
        }
        // no console window, own process group (keeps running after Eight Voids closes);
        // also leaves any job Eight Voids may run in, when Windows allows it
        c.creation_flags(0x0800_0000 | 0x0000_0200 | 0x0100_0000);
        match c.spawn() {
            Ok(_) => Ok(()),
            Err(_) => {
                c.creation_flags(0x0800_0000 | 0x0000_0200);
                c.spawn().map(|_| ()).map_err(|e| format!("The update could not start: {e}"))
            }
        }
    }

    /// Starts the downloaded installer itself, straight from Eight Voids (the way Tauri's own updater does it).
    #[cfg(windows)]
    pub fn start_installer(path: &std::path::Path, args: &[&str]) -> Result<u32, String> {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new(path);
        c.args(args);
        c.creation_flags(0x0000_0200 | 0x0100_0000);
        match c.spawn() {
            Ok(ch) => Ok(ch.id()),
            Err(_) => {
                let mut c2 = std::process::Command::new(path);
                c2.args(args);
                c2.spawn().map(|ch| ch.id()).map_err(|e| format!("The installer could not start: {e}"))
            }
        }
    }

    #[cfg(windows)]
    fn ps(full: String, envs: Vec<(&'static str, String)>, fallback: &str) -> Result<String, String> {
        use std::os::windows::process::CommandExt;
        let utf16: Vec<u8> = full.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let mut c = std::process::Command::new("powershell.exe");
        let enc = b64(&utf16);
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", enc.as_str()]);
        for (k, v) in envs {
            c.env(k, v);
        }
        c.creation_flags(0x0800_0000); // no console window
        let o = c.output().map_err(|e| format!("PowerShell could not start: {e}"))?;
        if !o.status.success() {
            let err: String = String::from_utf8_lossy(&o.stderr).chars().take(400).collect();
            return Err(if err.trim().is_empty() { fallback.to_string() } else { err });
        }
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    #[cfg(not(windows))]
    pub fn run(_script: &str, _envs: Vec<(&'static str, String)>) -> Result<String, String> {
        Err("The Outlook bridge works on Windows with classic Outlook.".into())
    }

    #[cfg(not(windows))]
    #[allow(dead_code)]
    pub fn spawn_plain(_script: &str, _envs: Vec<(&'static str, String)>) -> Result<(), String> {
        Err("In-app updates work on Windows.".into())
    }

    #[cfg(not(windows))]
    pub fn start_installer(_path: &std::path::Path, _args: &[&str]) -> Result<u32, String> {
        Err("In-app updates work on Windows.".into())
    }

    #[cfg(not(windows))]
    pub fn run_plain(_script: &str, _envs: Vec<(&'static str, String)>) -> Result<String, String> {
        Err("In-app updates work on Windows. On a Mac the new version downloads in the browser.".into())
    }
}

// ---------- app updates (Windows): download the new installer from the Eight Voids releases page, then open it ----------
#[cfg(desktop)]
const UPDATE_DOWNLOAD: &str = include_str!("../ps/update_download.ps1");
#[cfg(desktop)]
const UPDATE_APPLY: &str = include_str!("../ps/update_apply.ps1");
/// A downloaded update the person chose to install later: it installs by itself when Eight Voids is quit.
#[cfg(desktop)]
static PENDING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The installer is kept in the app's own cache folder as EightVoids-Update-<version>.exe.
#[cfg(desktop)]
fn update_file(app: &AppHandle, version: &str) -> Result<std::path::PathBuf, String> {
    let v: String = version.chars().filter(|c| c.is_ascii_digit() || *c == '.').take(20).collect();
    if v.is_empty() || v.starts_with('.') {
        return Err("No version given.".into());
    }
    let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join(format!("EightVoids-Update-{v}.exe")))
}

/// 1.4.2: the Eight Voids update key (public part only). It is put into the app when GitHub builds it, from the
/// repository variable TAURI_SIGNING_PUBLIC_KEY. When it is there, an update installs only if its signature
/// (EightVoids-Windows-Setup.exe.sig, made with the private key kept in GitHub's secrets) matches.
/// Builds made before the key was added work as before.
#[cfg(desktop)]
const UPDATE_PUBKEY: Option<&str> = option_env!("EV_UPDATE_PUBKEY");

#[cfg(desktop)]
fn update_key() -> Option<&'static str> {
    UPDATE_PUBKEY.map(|k| k.trim()).filter(|k| !k.is_empty())
}

/// The signature file kept next to the downloaded installer.
#[cfg(desktop)]
fn sig_file(p: &std::path::Path) -> std::path::PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".sig");
    std::path::PathBuf::from(s)
}

/// Checks the downloaded installer against its signature (same check as Tauri's own updater).
#[cfg(desktop)]
fn update_verify(p: &std::path::Path) -> Result<(), String> {
    let key = match update_key() {
        Some(k) => k,
        None => return Ok(()),
    };
    use base64::Engine;
    const BAD: &str = "This update is not signed by Eight Voids, so it was not installed. Download the new version from the Eight Voids releases page instead.";
    let dec = |s: &str| -> Result<String, String> {
        let raw = base64::engine::general_purpose::STANDARD.decode(s.trim()).map_err(|_| BAD.to_string())?;
        String::from_utf8(raw).map_err(|_| BAD.to_string())
    };
    let pk = minisign_verify::PublicKey::decode(&dec(key)?).map_err(|_| "The update key in this app is not valid.".to_string())?;
    let sig_txt = std::fs::read_to_string(sig_file(p)).map_err(|_| BAD.to_string())?;
    let sig = minisign_verify::Signature::decode(&dec(sig_txt.as_str())?).map_err(|_| BAD.to_string())?;
    let data = std::fs::read(p).map_err(|e| e.to_string())?;
    pk.verify(&data, &sig, true).map_err(|_| BAD.to_string())
}

/// Removes a download that did not pass the check, so it is downloaded again next time.
#[cfg(desktop)]
fn update_discard(p: &std::path::Path) {
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_file(sig_file(p));
}

/// Downloads the new installer (only from the Eight Voids GitHub releases). The page shows the progress by
/// reading the size of the ".part" file while this runs. 1.4.2: with the update key, its signature is downloaded
/// too and checked; a download that does not match is removed.
#[cfg(desktop)]
#[tauri::command]
async fn update_download(app: AppHandle, url: String, version: String) -> Result<String, String> {
    const OK: &str = "https://github.com/Eightvoids/desktop/releases/download/";
    if !url.starts_with(OK) || !url.ends_with(".exe") || url.contains("..") || url.contains('?') {
        return Err("This is not an Eight Voids installer link.".into());
    }
    let out = update_file(&app, &version)?;
    let outs = out.to_string_lossy().to_string();
    // already downloaded (and, with the update key, signed): nothing to do
    if out.is_file() && (update_key().is_none() || update_verify(&out).is_ok()) {
        return Ok(outs);
    }
    update_discard(&out);
    let target = outs.clone();
    let u = url.clone();
    tauri::async_runtime::spawn_blocking(move || outlook::run_plain(UPDATE_DOWNLOAD, vec![("EV_URL", u), ("EV_OUT", target)]))
        .await
        .map_err(|e| e.to_string())??;
    if update_key().is_some() {
        let sig_url = format!("{url}.sig");
        let sig_out = sig_file(&out).to_string_lossy().to_string();
        let r = tauri::async_runtime::spawn_blocking(move || {
            outlook::run_plain(UPDATE_DOWNLOAD, vec![("EV_URL", sig_url), ("EV_OUT", sig_out), ("EV_MIN", "50".to_string())])
        })
        .await
        .map_err(|e| e.to_string())?;
        let check = match r {
            Err(_) => Err("The update signature could not be downloaded – try again.".to_string()),
            Ok(_) => update_verify(&out),
        };
        if let Err(e) = check {
            update_discard(&out);
            return Err(e);
        }
    }
    Ok(outs)
}

/// Installs the update without questions (silent = true): no window, then Eight Voids opens again.
#[cfg(desktop)]
fn update_apply(app: &AppHandle, version: &str, relaunch: bool) -> Result<(), String> {
    let p = update_file(app, version)?;
    if !p.is_file() {
        return Err("The update has not been downloaded yet.".into());
    }
    if let Err(e) = update_verify(&p) {
        update_discard(&p);
        return Err(e);
    }
    // 1.3.9: the installer is started straight from Eight Voids (silent update mode). It closes Eight Voids by itself
    // if it is still open, installs, and with /R opens it again. A small watcher reopens Eight Voids if the installer
    // did not, and writes EightVoids-Update.log next to the download (to see what happened).
    let args: &[&str] = if relaunch { &["/S", "/UPDATE", "/R"] } else { &["/S", "/UPDATE"] };
    let ipid = outlook::start_installer(&p, args)?;
    let exe = if relaunch { std::env::current_exe().map(|x| x.to_string_lossy().to_string()).unwrap_or_default() } else { String::new() };
    let log = p.with_file_name("EightVoids-Update.log").to_string_lossy().to_string();
    let _ = outlook::spawn_plain(UPDATE_APPLY, vec![
        ("EV_IPID", ipid.to_string()),
        ("EV_EXE", exe),
        ("EV_LOG", log),
        ("EV_V", version.chars().filter(|c| c.is_ascii_digit() || *c == '.').take(20).collect::<String>()),
    ]);
    Ok(())
}

/// Gives a drawing file its title: renames ONE file inside its own folder (never moves, replaces or deletes).
/// Only allowed when the new name starts with the file's current number, keeps the same file type,
/// the file is in a folder linked to Eight Voids (1.4.2) and no file with the new name is there yet.
#[cfg(desktop)]
#[tauri::command]
fn rename_in_folder(app: AppHandle, path: String, new_name: String) -> Result<String, String> {
    use std::path::PathBuf;
    let n = new_name.trim().to_string();
    if n.is_empty() || n.chars().count() > 200 || n.ends_with('.') || n.ends_with(' ')
        || n.chars().any(|c| c.is_control() || "\\/:*?\"<>|".contains(c)) || n.contains("..")
    {
        return Err("The new name is not allowed.".into());
    }
    let p = PathBuf::from(&path);
    if !p.is_absolute() || !p.is_file() {
        return Err("The file is not there (it may have been renamed or moved already).".into());
    }
    if !app.fs_scope().is_allowed(&p) || in_app_dirs(&app, &p) {
        return Err("Only files in the folders linked to Eight Voids can be renamed.".into());
    }
    let old = p.file_name().and_then(|x| x.to_str()).ok_or("No file name.")?.to_string();
    let ext = |s: &str| s.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    if ext(&old) != ext(&n) {
        return Err("The file type must stay the same.".into());
    }
    let num: String = old.trim_start_matches(|c: char| c == '\u{200c}' || c == '\u{200b}' || c == '\u{feff}')
        .split(|c: char| c == ' ' || c == '_' || c == '(' || c == '.').next().unwrap_or("").to_string();
    if num.len() < 6 || !n.to_lowercase().starts_with(&num.to_lowercase()) {
        return Err("The new name must start with the file's number.".into());
    }
    let to = p.parent().ok_or("No folder.")?.join(&n);
    if to.exists() {
        return Err("A file with the new name is already in the folder.".into());
    }
    std::fs::rename(&p, &to).map_err(|e| format!("Could not rename (is the file open in another program?): {}", e))?;
    Ok(to.to_string_lossy().to_string())
}

/// 1.6.1: puts ONE file of a folder linked to Eight Voids in the Recycle Bin (Windows) or the Trash (macOS). Eight Voids asks
/// for it when the Super Admin removes a project file there, so the SharePoint folder follows. Never a folder, never a file
/// outside the linked folders, never erased for good here: SharePoint / OneDrive keep their own recycle bin as well.
#[cfg(desktop)]
#[tauri::command]
async fn trash_in_folder(app: AppHandle, path: String) -> Result<String, String> {
    use std::path::{Component, PathBuf};
    let p = PathBuf::from(&path);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("The file path is wrong.".into());
    }
    let md = std::fs::symlink_metadata(&p).map_err(|_| "The file is no longer there.".to_string())?;
    if !md.is_file() {
        return Err("Only a single file can be removed.".into());
    }
    if !app.fs_scope().is_allowed(&p) || in_app_dirs(&app, &p) {
        return Err("Only files in the folders linked to Eight Voids can be removed.".into());
    }
    tauri::async_runtime::spawn_blocking(move || recycle(&p)).await.map_err(|e| e.to_string())??;
    Ok("recycled".into())
}

/// The fixed script that sends one file to the Windows Recycle Bin (the same way File Explorer does).
#[cfg(all(desktop, windows))]
const RECYCLE_PS: &str = r#"$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName Microsoft.VisualBasic
$p = $env:EV_PATH
if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { throw 'The file is no longer there.' }
[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, [Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs, [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin)
if (Test-Path -LiteralPath $p) { throw 'The file is still in the folder.' }
'ok'
"#;

#[cfg(all(desktop, windows))]
fn recycle(p: &std::path::Path) -> Result<(), String> {
    outlook::run_plain_msg(RECYCLE_PS, vec![("EV_PATH", p.to_string_lossy().to_string())], "The file could not be put in the Recycle Bin (is it open in another program?).").map(|_| ())
}

#[cfg(all(desktop, target_os = "macos"))]
fn recycle(p: &std::path::Path) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|_| "The Trash folder is missing.".to_string())?;
    let trash = std::path::PathBuf::from(home).join(".Trash");
    let name = p.file_name().ok_or("No file name.")?.to_string_lossy().to_string();
    let mut to = trash.join(&name);
    let mut n = 1;
    while to.exists() {
        to = trash.join(format!("{} {}", n, name));
        n += 1;
    }
    std::fs::rename(p, &to).map_err(|e| format!("The file could not be moved to the Trash: {}", e))
}

#[cfg(all(desktop, not(any(windows, target_os = "macos"))))]
fn recycle(_p: &std::path::Path) -> Result<(), String> {
    Err("Removing files works on Windows and macOS.".into())
}

/// Remembers (or forgets) an update to install when Eight Voids is quit.
#[cfg(desktop)]
#[tauri::command]
fn update_pending(app: AppHandle, version: Option<String>) -> Result<(), String> {
    if let Some(v) = &version {
        let p = update_file(&app, v)?;
        if !p.is_file() {
            return Err("The update has not been downloaded yet.".into());
        }
        update_verify(&p)?;
    }
    *PENDING.lock().map_err(|e| e.to_string())? = version;
    Ok(())
}

/// Called when Eight Voids is quit: a pending update installs quietly (Eight Voids is not reopened).
#[cfg(desktop)]
fn update_on_exit(app: &AppHandle) {
    let v = PENDING.lock().ok().and_then(|mut g| g.take());
    if let Some(v) = v {
        let _ = update_apply(app, &v, false);
    }
}

#[cfg(desktop)]
fn update_check_exit(h: &AppHandle, e: &tauri::RunEvent) {
    if let tauri::RunEvent::Exit = e {
        update_on_exit(h);
    }
}

/// Opens the downloaded installer and closes Eight Voids so the installer can replace it.
#[cfg(desktop)]
#[tauri::command]
fn update_install(app: AppHandle, version: String, silent: Option<bool>) -> Result<(), String> {
    if silent.unwrap_or(false) {
        if let Ok(mut g) = PENDING.lock() {
            *g = None;
        }
        update_apply(&app, &version, true)?;
        let h = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            h.exit(0);
        });
        return Ok(());
    }
    if let Ok(mut g) = PENDING.lock() {
        *g = None;
    }
    let p = update_file(&app, &version)?;
    if !p.is_file() {
        return Err("The update has not been downloaded yet.".into());
    }
    if let Err(e) = update_verify(&p) {
        update_discard(&p);
        return Err(e);
    }
    std::process::Command::new(&p)
        .spawn()
        .map_err(|e| format!("The installer could not start: {e}"))?;
    let h = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(800));
        h.exit(0);
    });
    Ok(())
}

// ---------- 1.4.2: folder access only for linked folders ----------
// Pages can open only: the SharePoint / OneDrive folders Windows syncs on this computer (Windows' own list),
// the folders the person chooses in Eight Voids, and the app's own settings and cache folders.
// Everything else in the user folder (Desktop, Downloads, AppData, keys, other programs) stays closed.

#[cfg(desktop)]
static FOLDERS_ASKED: AtomicBool = AtomicBool::new(false);

#[cfg(desktop)]
fn home_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from)
}

#[cfg(desktop)]
fn in_app_dirs(app: &AppHandle, p: &std::path::Path) -> bool {
    let a = app.path().app_cache_dir().ok();
    let b = app.path().app_config_dir().ok();
    [a, b].iter().flatten().any(|d| p.starts_with(d))
}

/// A folder that may be linked: an existing folder, never a whole drive, the user folder itself (or above it),
/// AppData, or a system folder.
#[cfg(desktop)]
fn folder_ok(p: &std::path::Path) -> bool {
    use std::path::Component;
    if !p.is_absolute() || !p.is_dir() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    if p.components().count() < 3 {
        return false;
    }
    if let Some(h) = home_dir() {
        if h.starts_with(p) || p.starts_with(h.join("AppData")) || p.starts_with(h.join("Library").join("Keychains")) {
            return false;
        }
    }
    for k in ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "ProgramW6432"] {
        if let Some(d) = std::env::var_os(k) {
            if p.starts_with(std::path::PathBuf::from(d)) {
                return false;
            }
        }
    }
    #[cfg(not(windows))]
    {
        for d in ["/System", "/Library", "/Applications", "/usr", "/bin", "/sbin", "/etc", "/private", "/var"] {
            if p.starts_with(d) {
                return false;
            }
        }
    }
    true
}

/// The SharePoint and OneDrive folders this computer syncs (from Windows' own list; on a Mac, ~/Library/CloudStorage).
#[cfg(desktop)]
fn sync_roots() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    let mut v: Vec<PathBuf> = vec![];
    for k in ["OneDriveCommercial", "OneDrive", "OneDriveConsumer"] {
        if let Some(p) = std::env::var_os(k) {
            v.push(PathBuf::from(p));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(o) = std::process::Command::new("reg.exe")
            .args(["query", r"HKCU\Software\SyncEngines\Providers\OneDrive", "/s", "/v", "MountPoint"])
            .creation_flags(0x0800_0000)
            .output()
        {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let t = line.trim();
                if t.starts_with("MountPoint") {
                    if let Some(i) = t.find("REG_SZ") {
                        let m = t[i + 6..].trim();
                        if !m.is_empty() {
                            v.push(PathBuf::from(m));
                        }
                    }
                }
            }
        }
    }
    if let Some(h) = home_dir() {
        if let Ok(rd) = std::fs::read_dir(&h) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().to_lowercase().starts_with("onedrive") {
                    v.push(e.path());
                }
            }
        }
        if let Ok(rd) = std::fs::read_dir(h.join("Library").join("CloudStorage")) {
            for e in rd.flatten() {
                v.push(e.path());
            }
        }
    }
    let mut out: Vec<PathBuf> = vec![];
    for p in v {
        if folder_ok(&p) && !out.iter().any(|q| p.starts_with(q)) {
            out.retain(|q| !q.starts_with(&p));
            out.push(p);
        }
    }
    out
}

/// At start: the synced SharePoint / OneDrive folders are open to Eight Voids (with everything inside them).
#[cfg(desktop)]
fn allow_sync_roots(app: &AppHandle) {
    let scope = app.fs_scope();
    for r in sync_roots() {
        let _ = scope.allow_directory(&r, true);
    }
}

/// The synced SharePoint / OneDrive folders (name and path), for the Desktop settings and for finding project folders.
#[cfg(desktop)]
#[tauri::command]
async fn sync_folders() -> Result<Vec<serde_json::Value>, String> {
    let list = tauri::async_runtime::spawn_blocking(sync_roots).await.map_err(|e| e.to_string())?;
    Ok(list
        .into_iter()
        .map(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            serde_json::json!({ "name": name, "path": p.to_string_lossy() })
        })
        .collect())
}

/// Folders linked before 1.4.2 (outside the synced folders): asks the person once, in a Windows message, before
/// Eight Voids may open them again. Folders already open are skipped, so normally no question is shown.
#[cfg(desktop)]
#[tauri::command]
async fn keep_folders(app: AppHandle, paths: Vec<String>) -> Result<Vec<String>, String> {
    use std::path::PathBuf;
    let scope = app.fs_scope();
    let mut list: Vec<PathBuf> = vec![];
    for s in paths.iter().take(30) {
        let p = PathBuf::from(s.trim());
        if !folder_ok(&p) || in_app_dirs(&app, &p) {
            continue;
        }
        if scope.is_allowed(&p) && scope.is_allowed(p.join("a").join("b")) {
            continue;
        }
        if !list.iter().any(|q| p.starts_with(q)) {
            list.retain(|q| !q.starts_with(&p));
            list.push(p);
        }
    }
    if list.is_empty() {
        return Ok(vec![]);
    }
    if FOLDERS_ASKED.swap(true, Ordering::SeqCst) {
        return Ok(vec![]);
    }
    let names: Vec<String> = list.iter().map(|p| format!("  •  {}", p.display())).collect();
    let msg = format!(
        "Eight Voids now opens only the folders linked to it.\n\nKeep access to these folders you linked before?\n\n{}\n\nEight Voids reads them and adds new copies – it never moves or deletes your files.",
        names.join("\n")
    );
    let a = app.clone();
    let yes = tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
        a.dialog()
            .message(msg)
            .title("Eight Voids – linked folders")
            .kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::OkCancelCustom("Keep access".to_string(), "Not now".to_string()))
            .blocking_show()
    })
    .await
    .map_err(|e| e.to_string())?;
    if !yes {
        return Ok(vec![]);
    }
    let mut done = vec![];
    for p in &list {
        let _ = scope.allow_directory(p, true);
        done.push(p.to_string_lossy().to_string());
    }
    Ok(done)
}

#[cfg(desktop)]
#[tauri::command]
async fn outlook_folders() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| outlook::run(outlook::FOLDERS, vec![]))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(desktop)]
#[tauri::command]
async fn outlook_read(since: String, folders: Vec<String>, max: u32, until: Option<String>) -> Result<String, String> {
    let f = folders.join("\n");
    let max = max.clamp(1, 1000).to_string();
    // "until" (optional): read older emails, newest first, received before this time – used to bring in the full history.
    let until = until.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        outlook::run(outlook::READ, vec![("EV_SINCE", since), ("EV_FOLDERS", f), ("EV_MAX", max), ("EV_UNTIL", until)])
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 1.5.2: Aconex fast scan – one run over the chosen folders for the whole period; only Aconex emails are opened and handed over
/// (emails the platform already has – `known` message ids – are skipped). Read only.
#[cfg(desktop)]
#[tauri::command]
async fn outlook_aconex(since: String, until: Option<String>, folders: Vec<String>, known: Vec<String>) -> Result<String, String> {
    let f = folders.join("\n");
    let until = until.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("ev_acx_known_{}_{}.txt", std::process::id(), stamp));
        let _ = std::fs::write(&p, known.join("\n"));
        let r = outlook::run(outlook::ACX, vec![("EV_SINCE", since), ("EV_UNTIL", until), ("EV_FOLDERS", f), ("EV_KNOWN", p.to_string_lossy().to_string())]);
        let _ = std::fs::remove_file(&p);
        r
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 1.4.5: meetings in the person's own Outlook calendar between two dates (read only), so the platform can show project meetings.
#[cfg(desktop)]
#[tauri::command]
async fn outlook_calendar(from: String, to: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || outlook::run(outlook::CAL, vec![("EV_FROM", from), ("EV_TO", to)]))
        .await
        .map_err(|e| e.to_string())?
}

/// Self-test of the Outlook bridge (read only): what it sees in the first ticked folders and the Inbox.
#[cfg(desktop)]
#[tauri::command]
async fn outlook_test(since: String, folders: Vec<String>) -> Result<String, String> {
    let f = folders.join("\n");
    tauri::async_runtime::spawn_blocking(move || outlook::run(outlook::TEST, vec![("EV_SINCE", since), ("EV_FOLDERS", f)]))
        .await
        .map_err(|e| e.to_string())?
}

/// Saves one email's attachments into the app's own cache folder so the page can upload them; they are removed an hour later.
#[cfg(desktop)]
#[tauri::command]
async fn outlook_save_atts(app: AppHandle, entry: String) -> Result<String, String> {
    let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dir = dir.to_string_lossy().to_string();
    tauri::async_runtime::spawn_blocking(move || outlook::run(outlook::SAVE, vec![("EV_ENTRY", entry), ("EV_DIR", dir)]))
        .await
        .map_err(|e| e.to_string())?
}

// ---------- 1.4.6: Aconex window – the person signs in on Aconex's own page; downloads go to Eight Voids ----------
// Eight Voids never sees or keeps the Aconex password: this is a normal browser window on Aconex (no access to the
// app's commands). Each document's link opens here; files downloaded in it are saved in the app's own cache folder
// under the document's reference and handed to the Eight Voids page, which files them into 502 Attachments.
#[cfg(desktop)]
static ACX_KEY: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
// 1.5.0: where each Aconex download is being saved (by its web address) – used when Windows reports "finished" without the file path
static ACX_DL: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
#[cfg(desktop)]
static ACX_N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// 1.4.7: the Aconex page helper (acx.js) – presses Aconex's own "Download all" once when an element with exactly that
// text shows, and saves the opened mail page (text, layout, its logos) as evmail.json so Eight Voids can make the
// "<REF>.pdf" print of the mail. It only reads the page; nothing is typed, sent or changed in Aconex.
#[cfg(desktop)]
const ACX_JS: &str = include_str!("../acx.js");

#[cfg(desktop)]
fn acx_key_clean(k: &str) -> String {
    k.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '&').map(|c| if c == '&' { '_' } else { c }).take(60).collect()
}

// 1.5.1: one Aconex window with tabs (like a browser) – every document opens as its own tab; the tab bar on top lets you pick
// which one you see. Several tabs download at the same time; a new tab never takes the focus from your work.
#[cfg(desktop)]
const ACX_TAB_H: f64 = 40.0;
// (tab label, title, downloads running)
#[cfg(desktop)]
static ACX_TABS: std::sync::Mutex<Vec<(String, String, i32)>> = std::sync::Mutex::new(Vec::new());
#[cfg(desktop)]
static ACX_ACTIVE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

#[cfg(desktop)]
fn acx_layout(app: &AppHandle) {
    let win = match app.get_window("acxwin") {
        Some(w) => w,
        None => return,
    };
    let f = win.scale_factor().unwrap_or(1.0);
    let sz = match win.inner_size() {
        Ok(s) => s,
        Err(_) => return,
    };
    if sz.width == 0 || sz.height == 0 || f <= 0.0 {
        return;
    }
    let w = sz.width as f64 / f;
    let h = sz.height as f64 / f;
    if let Some(t) = app.get_webview("acxtabs") {
        let _ = t.set_position(tauri::LogicalPosition::new(0.0, 0.0));
        let _ = t.set_size(tauri::LogicalSize::new(w, ACX_TAB_H));
    }
    let active = ACX_ACTIVE.lock().map(|g| g.clone()).unwrap_or_default();
    let tabs = ACX_TABS.lock().map(|g| g.clone()).unwrap_or_default();
    for (label, _, _) in tabs.iter() {
        if let Some(v) = app.get_webview(label) {
            // the tab you look at fills the window; the others keep working just outside it
            let x = if *label == active { 0.0 } else { -(w + 200.0) };
            let _ = v.set_size(tauri::LogicalSize::new(w, (h - ACX_TAB_H).max(200.0)));
            let _ = v.set_position(tauri::LogicalPosition::new(x, ACX_TAB_H));
        }
    }
}

#[cfg(desktop)]
fn acx_tabs_emit(app: &AppHandle) {
    let active = ACX_ACTIVE.lock().map(|g| g.clone()).unwrap_or_default();
    let tabs = ACX_TABS.lock().map(|g| g.clone()).unwrap_or_default();
    let list: Vec<serde_json::Value> = tabs
        .iter()
        .map(|(l, t, b)| serde_json::json!({ "label": l, "title": t, "busy": *b, "active": *l == active }))
        .collect();
    if let Some(t) = app.get_webview("acxtabs") {
        let js = format!("window.__acxTabs&&window.__acxTabs({})", serde_json::Value::Array(list));
        let _ = t.eval(&js);
    }
}

#[cfg(desktop)]
fn acx_tab_select(app: &AppHandle, label: &str) {
    let known = ACX_TABS.lock().map(|g| g.iter().any(|(l, _, _)| l == label)).unwrap_or(false);
    if !known {
        return;
    }
    if let Ok(mut g) = ACX_ACTIVE.lock() {
        *g = label.to_string();
    }
    acx_layout(app);
    acx_tabs_emit(app);
}

#[cfg(desktop)]
fn acx_tab_close(app: &AppHandle, label: &str) {
    if let Some(v) = app.get_webview(label) {
        let _ = v.close();
    }
    let mut next = String::new();
    if let Ok(mut g) = ACX_TABS.lock() {
        g.retain(|(l, _, _)| l != label);
        if let Some((l, _, _)) = g.last() {
            next = l.clone();
        }
    }
    if let Ok(mut a) = ACX_ACTIVE.lock() {
        if *a == label {
            *a = next;
        }
    }
    acx_layout(app);
    acx_tabs_emit(app);
}

// the tab bar is a plain page without access to the app: its clicks are read here from the address it asks for
#[cfg(desktop)]
fn acx_tab_nav(app: &AppHandle, u: &tauri::Url) -> bool {
    if u.host_str() != Some("acxtab.invalid") {
        return true;
    }
    let path = u.path().to_string();
    let mut parts = path.trim_start_matches('/').splitn(2, '/');
    let what = parts.next().unwrap_or("").to_string();
    let label: String = parts
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
    let h = app.clone();
    std::thread::spawn(move || match what.as_str() {
        "select" => acx_tab_select(&h, &label),
        "close" => acx_tab_close(&h, &label),
        _ => {
            acx_layout(&h);
            acx_tabs_emit(&h);
        }
    });
    false
}

#[cfg(desktop)]
fn acx_busy(app: &AppHandle, label: &str, d: i32) {
    if let Ok(mut g) = ACX_TABS.lock() {
        if let Some(t) = g.iter_mut().find(|(l, _, _)| l == label) {
            t.2 = (t.2 + d).max(0);
        }
    }
    let h = app.clone();
    std::thread::spawn(move || acx_tabs_emit(&h));
}

#[cfg(desktop)]
#[tauri::command]
async fn aconex_open(
    app: AppHandle,
    url: String,
    key: String,
    auto: Option<bool>,
    script: Option<String>,
    bg: Option<bool>,
    slot: Option<u32>,
) -> Result<String, String> {
    let u: tauri::Url = url.trim().parse().map_err(|_| "This is not a web link.".to_string())?;
    if u.scheme() != "https" {
        return Err("Only https links are opened.".into());
    }
    let k = acx_key_clean(&key);
    if let Ok(mut g) = ACX_KEY.lock() {
        *g = k.clone();
    }
    // 1.4.8: the page helper comes from the Eight Voids page (so it can improve without a new app); the built-in one otherwise
    let js = match script {
        Some(s) if !s.trim().is_empty() && s.len() < 400_000 => s,
        _ => ACX_JS.to_string(),
    };
    let quiet = bg.unwrap_or(false);
    // with "slot" up to 3 tabs download at the same time – only the earlier tab of the same slot closes
    let mine = match slot {
        Some(sl) => format!("acx{}-", sl.min(9)),
        None => "acx".to_string(),
    };
    let old: Vec<String> = ACX_TABS
        .lock()
        .map(|g| g.iter().map(|(l, _, _)| l.clone()).filter(|l| l.starts_with(&mine)).collect())
        .unwrap_or_default();
    let active_before = ACX_ACTIVE.lock().map(|g| g.clone()).unwrap_or_default();
    let was_active = old.iter().any(|l| *l == active_before);
    for l in old.iter() {
        if let Some(v) = app.get_webview(l) {
            let _ = v.close();
        }
    }
    if let Ok(mut g) = ACX_TABS.lock() {
        g.retain(|(l, _, _)| !old.contains(l));
    }
    // the one Aconex window (made the first time, with its tab bar)
    let win = match app.get_window("acxwin") {
        Some(w) => w,
        None => {
            if let Ok(mut g) = ACX_TABS.lock() {
                g.clear();
            }
            let w = tauri::window::WindowBuilder::new(&app, "acxwin")
                .title("Aconex · downloads go to Eight Voids")
                .inner_size(1240.0, 880.0)
                .min_inner_size(800.0, 600.0)
                .center()
                .focused(!quiet)
                .build()
                .map_err(|e| e.to_string())?;
            let hn = app.clone();
            let tb = tauri::webview::WebviewBuilder::new("acxtabs", WebviewUrl::App("acxtabs.html".into()))
                .on_navigation(move |nu| acx_tab_nav(&hn, nu));
            w.add_child(tb, tauri::LogicalPosition::new(0.0, 0.0), tauri::LogicalSize::new(1240.0, ACX_TAB_H))
                .map_err(|e| e.to_string())?;
            w
        }
    };
    let n = ACX_N.fetch_add(1, Ordering::SeqCst);
    let base = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("aconex");
    let h = app.clone();
    let label = match slot {
        Some(sl) => format!("acx{}-{}", sl.min(9), n),
        None => format!("acx{}", n),
    };
    // the files of this tab always go to this document's folder (several tabs can download at once)
    let wkey = k.clone();
    let wlab = label.clone();
    let mut b = tauri::webview::WebviewBuilder::new(label.clone(), WebviewUrl::External(u)).on_download(move |_wv, ev| {
        match ev {
            tauri::webview::DownloadEvent::Requested { url, destination, .. } => {
                let k = wkey.clone();
                let dir = base.join(if k.is_empty() { "_".to_string() } else { k });
                let _ = std::fs::create_dir_all(&dir);
                let mut name = destination
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "download".to_string());
                let ext = std::path::Path::new(&name)
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                // very long names (Aconex zips) are shortened here so the full path stays short; the extension is kept
                if name.chars().count() > 80 {
                    let stem: String = name.chars().take(80 - ext.chars().count().min(20)).collect();
                    name = format!("{}{}", stem.trim_end(), ext);
                }
                // a second file with the same name never replaces the first
                let stem0: String = name.chars().take(name.chars().count() - ext.chars().count()).collect();
                let mut target = dir.join(&name);
                let mut i = 2;
                while target.exists() && i < 100 {
                    target = dir.join(format!("{} ({}){}", stem0, i, ext));
                    i += 1;
                }
                let _ = h.emit_to(
                    tauri::EventTarget::webview_window("main"),
                    "ev-aconex-dl",
                    serde_json::json!({ "path": target.to_string_lossy().to_string(), "start": true }),
                );
                if let Ok(mut g) = ACX_DL.lock() {
                    g.push((url.to_string(), target.to_string_lossy().to_string()));
                    if g.len() > 400 {
                        g.remove(0);
                    }
                }
                *destination = target;
                acx_busy(&h, &wlab, 1);
                true
            }
            tauri::webview::DownloadEvent::Finished { url, path, success, .. } => {
                let mut p = path.map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                let u = url.to_string();
                if let Ok(mut g) = ACX_DL.lock() {
                    if let Some(i) = g.iter().rposition(|(a, _)| *a == u) {
                        let (_, t) = g.remove(i);
                        if p.is_empty() {
                            p = t;
                        }
                    }
                }
                let _ = h.emit_to(
                    tauri::EventTarget::webview_window("main"),
                    "ev-aconex-dl",
                    serde_json::json!({ "path": p, "ok": success }),
                );
                acx_busy(&h, &wlab, -1);
                true
            }
            _ => true,
        }
    });
    if auto.unwrap_or(true) {
        b = b.initialization_script(&js);
    }
    let f = win.scale_factor().unwrap_or(1.0);
    let (ww, wh) = match win.inner_size() {
        Ok(s) if s.width > 0 && f > 0.0 => (s.width as f64 / f, s.height as f64 / f),
        _ => (1240.0, 880.0),
    };
    let wv = win
        .add_child(b, tauri::LogicalPosition::new(-(ww + 200.0), ACX_TAB_H), tauri::LogicalSize::new(ww, (wh - ACX_TAB_H).max(200.0)))
        .map_err(|e| e.to_string())?;
    let title = {
        let mut t = k.clone();
        if let Some(i) = t.find("__L") {
            let rest = t[i + 3..].to_string();
            t = format!("{} · link {}", &t[..i], rest);
        }
        t
    };
    if let Ok(mut g) = ACX_TABS.lock() {
        g.push((label.clone(), title, 0));
    }
    // the first tab, a tab replacing the one you were looking at, or an opened-by-hand document is shown; others open behind
    if let Ok(mut a) = ACX_ACTIVE.lock() {
        let still = ACX_TABS.lock().map(|g| g.iter().any(|(l, _, _)| *l == *a)).unwrap_or(false);
        if !quiet || !still || was_active {
            *a = label.clone();
        }
    }
    acx_layout(&app);
    acx_tabs_emit(&app);
    #[cfg(windows)]
    acx_autofill(&wv);
    #[cfg(not(windows))]
    let _ = wv;
    // "new2" tells the Eight Voids page that several Aconex tabs may run at once
    let r: &str = if slot.is_some() { "new2" } else { "new" };
    Ok(r.to_string())
}

// 1.4.9: in the Aconex window only, the browser engine (Microsoft Edge WebView2) may offer to save the Aconex password and
// fills it in next time. The password is kept by Windows, encrypted for this Windows user (DPAPI) inside the app's own
// browser profile; Eight Voids code never reads it, and the Eight Voids pages cannot reach it.
#[cfg(windows)]
fn acx_autofill(w: &tauri::Webview) {
    let _ = w.with_webview(|wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
        use windows_core::Interface;
        if let Ok(core) = wv.controller().CoreWebView2() {
            if let Ok(st) = core.Settings() {
                if let Ok(s4) = st.cast::<ICoreWebView2Settings4>() {
                    let _ = s4.SetIsPasswordAutosaveEnabled(true);
                    let _ = s4.SetIsGeneralAutofillEnabled(true);
                }
            }
        }
    });
}


// ---------- 1.7.0: accounts – switch between Eight Voids accounts (e.g. RWN, Squad A, Eight Voids) ----------
// Each account keeps its own sign-in: on Windows and Linux every account has its own browser profile
// (WebView2 / WebKit data folder), so switching is one click and nobody has to sign in again.
// The first account keeps the profile the app always used (nobody is signed out by this update).
// Only the list (e-mail, name, company) is kept in accounts.json – never a password or a token.
#[cfg(desktop)]
static SWITCHING: AtomicBool = AtomicBool::new(false);

#[cfg(desktop)]
fn acct_file(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app.path().app_config_dir().map_err(|e| e.to_string())?.join("accounts.json"))
}

#[cfg(desktop)]
fn acct_load(app: &AppHandle) -> serde_json::Value {
    let v = acct_file(app)
        .ok()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .unwrap_or(serde_json::Value::Null);
    let mut o = if v.is_object() { v } else { serde_json::json!({}) };
    if !o["list"].is_array() {
        o["list"] = serde_json::json!([]);
    }
    if !o["cur"].is_string() {
        o["cur"] = serde_json::json!("default");
    }
    o
}

#[cfg(desktop)]
fn acct_save(app: &AppHandle, v: &serde_json::Value) -> Result<(), String> {
    let f = acct_file(app)?;
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&f, serde_json::to_string_pretty(v).unwrap_or_default()).map_err(|e| e.to_string())
}

#[cfg(desktop)]
fn acct_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 24 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// The browser profile folder of an account ("default" = the app's own profile, as before 1.7.0).
#[cfg(desktop)]
fn acct_dir(app: &AppHandle, id: &str) -> Option<std::path::PathBuf> {
    if id == "default" || !acct_id_ok(id) {
        return None;
    }
    app.path().app_local_data_dir().ok().map(|d| d.join("profiles").join(id))
}

/// Separate profiles work with WebView2 (Windows) and WebKitGTK (Linux). On a Mac the page signs out and in instead
/// (a separate sign-in store there needs macOS 14 or later).
#[cfg(desktop)]
fn acct_profiles() -> bool {
    cfg!(not(target_os = "macos"))
}

#[cfg(desktop)]
fn build_main(app: &AppHandle, id: &str) -> tauri::Result<()> {
    let mut b = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Eight Voids")
        .inner_size(1280.0, 800.0)
        .min_inner_size(1000.0, 660.0)
        .center()
        .maximized(true)
        .disable_drag_drop_handler()
        .initialization_script(DESK_JS);
    if acct_profiles() {
        if let Some(d) = acct_dir(app, id) {
            let _ = std::fs::create_dir_all(&d);
            b = b.data_directory(d);
        }
    }
    b.build()?;
    Ok(())
}

// ---------- 1.8.0: AI design tools – which design programs are on this computer and connecting the official Revit AI connector to Claude ----------
// Only fixed, known folders are looked at (Program Files\Autodesk, \SketchUp, \Adobe and Claude's own settings file); nothing else is read.
// Only the official Autodesk Revit connector can be added to Claude from here (read-only unless the person allows changes), and only
// under its own name "Revit (Eight Voids)"; Claude's settings file is copied to a dated backup first. Nothing is installed or started.
#[cfg(desktop)]
fn dt_list(dir: &std::path::Path, prefix: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with(prefix)).collect())
        .unwrap_or_default();
    v.sort();
    v
}
#[cfg(desktop)]
fn dt_pf() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into()))
}
#[cfg(desktop)]
fn dt_claude_cfg() -> Option<std::path::PathBuf> {
    std::env::var("APPDATA").ok().map(|a| std::path::PathBuf::from(a).join("Claude").join("claude_desktop_config.json"))
}
#[cfg(desktop)]
fn dt_revit_mcp() -> Vec<(String, std::path::PathBuf)> {
    let ad = dt_pf().join("Autodesk");
    let mut out = vec![];
    for n in dt_list(&ad, "Revit 20") {
        if !n.contains("MCP Server") { continue; }
        for exe in ["Autodesk.RevitMcpServer.Stdio.exe", "RevitMCPServer.exe"] {
            let p = ad.join(&n).join(exe);
            if p.is_file() { out.push((n.clone(), p)); break; }
        }
    }
    out
}
#[cfg(desktop)]
#[tauri::command]
async fn design_tools_scan() -> Result<serde_json::Value, String> {
    if !cfg!(windows) { return Ok(serde_json::json!({ "supported": false })); }
    let pf = dt_pf();
    let ad = pf.join("Autodesk");
    let revit: Vec<String> = dt_list(&ad, "Revit 20").into_iter().filter(|n| !n.contains("MCP")).collect();
    let mcp: Vec<String> = dt_revit_mcp().into_iter().map(|(n, _)| n).collect();
    let cfg = dt_claude_cfg();
    let (claude, servers) = match &cfg {
        Some(p) => {
            let has_dir = p.parent().map(|d| d.is_dir()).unwrap_or(false);
            let names: Vec<String> = std::fs::read_to_string(p).ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|j| j.get("mcpServers").and_then(|m| m.as_object()).map(|o| o.keys().cloned().collect()))
                .unwrap_or_default();
            (has_dir, names)
        }
        None => (false, vec![]),
    };
    Ok(serde_json::json!({
        "supported": true,
        "revit": revit, "revitMcp": mcp,
        "autocad": dt_list(&ad, "AutoCAD 20"), "max": dt_list(&ad, "3ds Max 20"),
        "sketchup": dt_list(&pf.join("SketchUp"), "SketchUp 20"),
        "photoshop": dt_list(&pf.join("Adobe"), "Adobe Photoshop"),
        "claude": claude, "claudeServers": servers
    }))
}
#[cfg(desktop)]
#[tauri::command]
async fn claude_mcp_set(tool: String, on: bool, write: Option<bool>) -> Result<serde_json::Value, String> {
    if !cfg!(windows) { return Err("only on Windows".into()); }
    if tool != "revit" { return Err("only the official Revit connector can be connected from Eight Voids".into()); }
    let key = "Revit (Eight Voids)";
    let p = dt_claude_cfg().ok_or("Claude's settings folder was not found")?;
    let dir = p.parent().ok_or("no folder")?.to_path_buf();
    if !dir.is_dir() { return Err("Claude desktop is not installed on this computer (no Claude settings folder)".into()); }
    let old = std::fs::read_to_string(&p).unwrap_or_else(|_| "{}".into());
    let mut j: serde_json::Value = if old.trim().is_empty() { serde_json::json!({}) } else { serde_json::from_str(&old).map_err(|_| "Claude's settings file could not be read – nothing was changed".to_string())? };
    if !j.is_object() { return Err("Claude's settings file has an unexpected shape – nothing was changed".into()); }
    if on {
        let w = write.unwrap_or(false);
        let all = dt_revit_mcp();
        let pick = if w { all.iter().find(|(n, _)| n.contains("Write")) } else { all.iter().find(|(n, _)| n.contains("Read")).or_else(|| all.iter().find(|(n, _)| n.contains("Write"))) };
        let (n, exe) = pick.ok_or(if w { "the Revit MCP Server Write-Tools add-on is not installed" } else { "the Revit MCP Server add-on is not installed" })?;
        let args: Vec<&str> = if n.contains("Write") { if w { vec!["--tool-min-permission=Stable"] } else { vec!["--tool-permission=StableReadOnly"] } } else { vec![] };
        if p.is_file() {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            std::fs::copy(&p, dir.join(format!("claude_desktop_config.backup-{}.json", secs))).map_err(|e| format!("backup failed – nothing was changed ({})", e))?;
        }
        let m = j.as_object_mut().unwrap().entry("mcpServers").or_insert(serde_json::json!({}));
        if !m.is_object() { return Err("Claude's mcpServers setting has an unexpected shape – nothing was changed".into()); }
        m.as_object_mut().unwrap().insert(key.into(), serde_json::json!({ "command": exe.to_string_lossy(), "args": args }));
    } else {
        let had = j.get("mcpServers").and_then(|m| m.get(key)).is_some();
        if !had { return Ok(serde_json::json!({ "ok": true, "changed": false })); }
        if p.is_file() {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            std::fs::copy(&p, dir.join(format!("claude_desktop_config.backup-{}.json", secs))).map_err(|e| format!("backup failed – nothing was changed ({})", e))?;
        }
        if let Some(m) = j.get_mut("mcpServers").and_then(|m| m.as_object_mut()) { m.remove(key); }
    }
    let txt = serde_json::to_string_pretty(&j).map_err(|e| e.to_string())?;
    let tmp = dir.join("claude_desktop_config.eightvoids-tmp.json");
    std::fs::write(&tmp, txt).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "ok": true, "changed": true, "name": key, "restart": "Quit Claude desktop (tray icon › Quit) and open it again to load the change." }))
}

#[cfg(desktop)]
#[tauri::command]
async fn account_list(app: AppHandle) -> Result<serde_json::Value, String> {
    let mut v = acct_load(&app);
    v["profiles"] = serde_json::json!(acct_profiles());
    Ok(v)
}

/// The page tells the app who is signed in in the open account (e-mail, name, company) – shown in the switcher.
#[cfg(desktop)]
#[tauri::command]
async fn account_remember(app: AppHandle, email: String, name: Option<String>, company: Option<String>) -> Result<(), String> {
    let email = email.trim().to_lowercase();
    if email.is_empty() || email.len() > 200 || !email.contains('@') {
        return Err("no e-mail".into());
    }
    let clip = |s: Option<String>| s.unwrap_or_default().chars().take(120).collect::<String>();
    let mut v = acct_load(&app);
    let cur = v["cur"].as_str().unwrap_or("default").to_string();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let list = v["list"].as_array_mut().unwrap();
    let entry = serde_json::json!({ "id": cur, "email": email, "name": clip(name), "company": clip(company), "at": now });
    match list.iter_mut().find(|x| x["id"].as_str() == Some(cur.as_str())) {
        Some(x) => *x = entry,
        None => list.push(entry),
    }
    acct_save(&app, &v)
}

/// Opens another account: closes the window and opens it again with that account's own sign-in.
/// id "new" adds an account (the sign-in page opens; sign in with the other e-mail).
#[cfg(desktop)]
#[tauri::command]
async fn account_switch(app: AppHandle, id: String) -> Result<String, String> {
    if !acct_profiles() {
        return Ok("signout".into());
    }
    let mut v = acct_load(&app);
    let mut id = id.trim().to_lowercase();
    if id == "new" {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        id = format!("a{}", n % 1_000_000_000_000);
        let now = n as u64;
        v["list"].as_array_mut().unwrap().push(serde_json::json!({ "id": id, "email": "", "name": "", "company": "", "at": now }));
    } else if id != "default" && !v["list"].as_array().unwrap().iter().any(|x| x["id"].as_str() == Some(id.as_str())) {
        return Err("This account is not in the list.".into());
    }
    if !acct_id_ok(&id) {
        return Err("bad account".into());
    }
    v["cur"] = serde_json::json!(id.clone());
    acct_save(&app, &v)?;
    SWITCHING.store(true, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.destroy();
    }
    for _ in 0..100 {
        if app.get_webview_window("main").is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let r = build_main(&app, &id).or_else(|_| {
        // if that profile cannot open, come back to the first account so the person is never left without a window
        let mut v2 = acct_load(&app);
        v2["cur"] = serde_json::json!("default");
        let _ = acct_save(&app, &v2);
        build_main(&app, "default")
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    SWITCHING.store(false, Ordering::SeqCst);
    r.map_err(|e| e.to_string())?;
    show_main(&app);
    Ok(id)
}

/// Removes an account from this computer: its sign-in profile is deleted (not the open one; the first account
/// only leaves the list). Nothing on Eight Voids itself changes.
#[cfg(desktop)]
#[tauri::command]
async fn account_remove(app: AppHandle, id: String) -> Result<(), String> {
    let id = id.trim().to_lowercase();
    let mut v = acct_load(&app);
    if v["cur"].as_str() == Some(id.as_str()) {
        return Err("Switch to another account first.".into());
    }
    v["list"].as_array_mut().unwrap().retain(|x| x["id"].as_str() != Some(id.as_str()));
    acct_save(&app, &v)?;
    if let Some(d) = acct_dir(&app, &id) {
        let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("profiles");
        if d.starts_with(&root) && d != root && d.exists() {
            let _ = std::fs::remove_dir_all(&d);
        }
    }
    Ok(())
}

#[cfg(desktop)]
fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[cfg(desktop)]
fn setup_main(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    // 1.4.2: open the synced SharePoint / OneDrive folders before the first page loads
    allow_sync_roots(app.handle());

    // The main window: starts on the Eight Voids sign-in screen, with the account used last (1.7.0).
    {
        let h = app.handle().clone();
        let cur = acct_load(&h)["cur"].as_str().unwrap_or("default").to_string();
        if build_main(&h, &cur).is_err() {
            build_main(&h, "default")?;
        }
    }

    // Attachments copied out of Outlook for upload are kept only briefly in the app's own cache folder.
    if let Ok(dir) = app.path().app_cache_dir() {
        std::thread::spawn(move || {
            if let Ok(list) = std::fs::read_dir(&dir) {
                for e in list.flatten() {
                    let age = e.metadata().and_then(|m| m.modified()).ok()
                        .and_then(|t| t.elapsed().ok()).map(|d| d.as_secs()).unwrap_or(0);
                    let name = e.file_name().to_string_lossy().to_string();
                    if age > 3600 && name.starts_with("evatt-") {
                        let _ = std::fs::remove_dir_all(e.path());
                    }
                    // 1.4.6: files downloaded in the Aconex window are kept 3 days after they were filed
                    if name == "aconex" {
                        if let Ok(sub) = std::fs::read_dir(e.path()) {
                            for d in sub.flatten() {
                                let a2 = d.metadata().and_then(|m| m.modified()).ok()
                                    .and_then(|t| t.elapsed().ok()).map(|x| x.as_secs()).unwrap_or(0);
                                if a2 > 259200 {
                                    let _ = std::fs::remove_dir_all(d.path());
                                }
                            }
                        }
                    }
                    // installers of earlier updates are removed a day later
                    if age > 86400 && name.starts_with("EightVoids-Update-") {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        });
    }

    // Taskbar tray icon with a small menu.
    let open = MenuItem::with_id(app, "open", "Open Eight Voids", true, None::<&str>)?;
    let accounts = MenuItem::with_id(app, "accounts", "Switch account…", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Desktop settings…", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Eight Voids", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &accounts, &settings, &sep, &quit])?;
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("Eight Voids")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "settings" => {
                show_main(app);
                let _ = app.emit("ev-settings", ());
            }
            "accounts" => {
                show_main(app);
                let _ = app.emit("ev-accounts", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg(mobile)]
fn setup_main(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    // Full-screen app window: starts on the Eight Voids sign-in screen.
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .initialization_script(MOB_JS)
        .build()?;
    Ok(())
}

// ---------- 1.6.0: speed cache – temporary copies of Eight Voids files on the drive the company chooses ----------
// Only this folder is ever written or emptied: "<drive>\EightVoidsCache" (or the app's own cache folder on C:).
// Each file starts with its own name (key), so a copy can never be mixed up with another one.
#[cfg(desktop)]
mod speed {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime};

    pub const NAME: &str = "EightVoidsCache";
    pub static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

    #[cfg(windows)]
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
    }

    #[cfg(windows)]
    fn wide(p: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// (free for this person, total) bytes of the drive holding `p`.
    #[cfg(windows)]
    pub fn space(p: &Path) -> (u64, u64) {
        let w = wide(p);
        let (mut a, mut t, mut f) = (0u64, 0u64, 0u64);
        let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut a, &mut t, &mut f) };
        if ok != 0 {
            (a, t)
        } else {
            (0, 0)
        }
    }

    #[cfg(not(windows))]
    pub fn space(p: &Path) -> (u64, u64) {
        let out = match std::process::Command::new("df").arg("-k").arg(p).output() {
            Ok(o) => o,
            Err(_) => return (0, 0),
        };
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some(l) = s.lines().nth(1) {
            let c: Vec<&str> = l.split_whitespace().collect();
            if c.len() >= 4 {
                let t = c[1].parse::<u64>().unwrap_or(0) * 1024;
                let a = c[3].parse::<u64>().unwrap_or(0) * 1024;
                return (a, t);
            }
        }
        (0, 0)
    }

    /// The fixed (built-in) drives of this computer: ("D:", free, total). USB sticks and network drives are left out.
    #[cfg(windows)]
    pub fn drives() -> Vec<(String, u64, u64)> {
        let mut out = vec![];
        for l in b'C'..=b'Z' {
            let root = format!("{}:\\", l as char);
            let w = wide(Path::new(&root));
            if unsafe { GetDriveTypeW(w.as_ptr()) } == 3 {
                let (a, t) = space(Path::new(&root));
                if t > 0 {
                    out.push((format!("{}:", l as char), a, t));
                }
            }
        }
        out
    }

    #[cfg(not(windows))]
    pub fn drives() -> Vec<(String, u64, u64)> {
        vec![]
    }

    /// "<drive>\EightVoidsCache" on a fixed drive; the app's own cache folder (C:) when no drive is chosen or the
    /// chosen drive is not on this computer (then `true`: fallback).
    pub fn dir_for(app_cache: &Path, drive: &str) -> (PathBuf, bool) {
        let d = drive.trim().to_ascii_uppercase();
        let b = d.as_bytes();
        if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            if drives().iter().any(|x| x.0 == d) {
                return (PathBuf::from(format!("{}\\{}", d, NAME)), false);
            }
            return (app_cache.join(NAME), true);
        }
        (app_cache.join(NAME), false)
    }

    fn ours(p: &Path) -> bool {
        p.file_name().map(|n| n == NAME).unwrap_or(false)
    }

    fn file_of(dir: &Path, key: &str) -> PathBuf {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in key.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        let n = format!("{:016x}{:x}", h, key.len());
        dir.join(&n[..2]).join(n)
    }

    /// Keeps one copy. Refused when it would leave less free space on the drive than the company set.
    pub fn put(dir: &Path, key: &str, data: &[u8], keep_free: u64) -> Result<(), String> {
        if !ours(dir) {
            return Err("not the cache folder".into());
        }
        let (free, total) = space(dir);
        if total > 0 && free < keep_free.saturating_add(data.len() as u64) {
            return Err("full".into());
        }
        let f = file_of(dir, key);
        if let Some(p) = f.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let tmp = f.with_extension("tmp");
        {
            use std::io::Write;
            let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(|e| e.to_string())?);
            w.write_all(&(key.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
            w.write_all(key.as_bytes()).map_err(|e| e.to_string())?;
            w.write_all(data).map_err(|e| e.to_string())?;
            w.flush().map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, &f).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
    }

    /// A kept copy (and marks it as used now, so it is removed last).
    pub fn get(dir: &Path, key: &str) -> Option<Vec<u8>> {
        let f = file_of(dir, key);
        let mut b = std::fs::read(&f).ok()?;
        if b.len() < 4 {
            return None;
        }
        let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
        if b.len() < 4 + n || &b[4..4 + n] != key.as_bytes() {
            return None;
        }
        if let Ok(fh) = std::fs::OpenOptions::new().write(true).open(&f) {
            let _ = fh.set_modified(SystemTime::now());
        }
        b.drain(..4 + n);
        Some(b)
    }

    pub fn has(dir: &Path, key: &str) -> bool {
        file_of(dir, key).is_file()
    }

    pub struct Stat {
        pub used: u64,
        pub files: u64,
        pub removed: u64,
        pub free: u64,
        pub total: u64,
    }

    /// Keeps the folder within the size set and the drive above the free space set; removes copies older than the
    /// days set. The least recently used copies go first. Gentle: a short pause every 50 removals.
    pub fn trim(dir: &Path, max: u64, keep_free: u64, days: u64) -> Stat {
        let mut list: Vec<(PathBuf, u64, SystemTime)> = vec![];
        if ours(dir) {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for sub in rd.flatten() {
                    let sp = sub.path();
                    if !sp.is_dir() {
                        continue;
                    }
                    if let Ok(rd2) = std::fs::read_dir(&sp) {
                        for f in rd2.flatten() {
                            if let Ok(m) = f.metadata() {
                                if m.is_file() {
                                    list.push((f.path(), m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
                                }
                            }
                        }
                    }
                }
            }
        }
        list.sort_by_key(|x| x.2);
        let mut used: u64 = list.iter().map(|x| x.1).sum();
        let (mut free, total) = space(dir);
        let now = SystemTime::now();
        let max_age = Duration::from_secs(days.max(1) * 86400);
        let (mut removed, mut files) = (0u64, list.len() as u64);
        for (i, (p, n, t)) in list.iter().enumerate() {
            let age = now.duration_since(*t).unwrap_or(Duration::ZERO);
            let stale_tmp = p.extension().map(|e| e == "tmp").unwrap_or(false) && age.as_secs() > 3600;
            let over = used > max || (total > 0 && free < keep_free);
            if !(age > max_age || over || stale_tmp) {
                continue;
            }
            if std::fs::remove_file(p).is_ok() {
                used = used.saturating_sub(*n);
                free = free.saturating_add(*n);
                removed += 1;
                files = files.saturating_sub(1);
            }
            if i % 50 == 49 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Stat { used, files, removed, free, total }
    }

    /// Empties the cache folder (only a folder named EightVoidsCache).
    pub fn clear(dir: &Path) -> Result<(), String> {
        if !ours(dir) {
            return Err("not the cache folder".into());
        }
        if dir.is_dir() {
            std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(desktop)]
fn speed_dir() -> Result<std::path::PathBuf, String> {
    speed::DIR.lock().map_err(|e| e.to_string())?.clone().ok_or_else(|| "speed cache not set up".to_string())
}

/// The built-in drives of this computer, for the drive choice in Settings › Speed & cache.
#[cfg(desktop)]
#[tauri::command]
async fn cache_drives() -> Result<Vec<serde_json::Value>, String> {
    let l = tauri::async_runtime::spawn_blocking(speed::drives).await.map_err(|e| e.to_string())?;
    Ok(l.into_iter().map(|(r, a, t)| serde_json::json!({ "root": r, "free": a, "total": t })).collect())
}

/// Opens the speed cache folder on the chosen drive ("" = the app's own cache folder on C:).
#[cfg(desktop)]
#[tauri::command]
async fn cache_setup(app: AppHandle, drive: String) -> Result<serde_json::Value, String> {
    let base = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    let (dir, fallback) = tauri::async_runtime::spawn_blocking(move || {
        let (mut d, mut fb) = speed::dir_for(&base, &drive);
        if std::fs::create_dir_all(&d).is_err() {
            d = base.join(speed::NAME);
            fb = true;
            std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        }
        Ok::<(std::path::PathBuf, bool), String>((d, fb))
    })
    .await
    .map_err(|e| e.to_string())??;
    let (free, total) = speed::space(&dir);
    *speed::DIR.lock().map_err(|e| e.to_string())? = Some(dir.clone());
    let s = dir.to_string_lossy().to_string();
    let drv: String = s.chars().take(2).collect();
    Ok(serde_json::json!({ "dir": s, "drive": if drv.ends_with(':') { drv } else { String::new() }, "fallback": fallback, "free": free, "total": total }))
}

/// Keeps one copy (the file itself is the request body; its name in the "ev-key" header).
#[cfg(desktop)]
#[tauri::command]
async fn cache_put(request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let data = match request.body() {
        tauri::ipc::InvokeBody::Raw(b) => b.clone(),
        _ => return Err("raw body expected".into()),
    };
    let h = request.headers();
    let key = h.get("ev-key").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let keep: u64 = h.get("ev-keep").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    if key.is_empty() || key.len() > 400 {
        return Err("key expected".into());
    }
    let dir = speed_dir()?;
    tauri::async_runtime::spawn_blocking(move || speed::put(&dir, &key, &data, keep)).await.map_err(|e| e.to_string())?
}

/// A kept copy, as raw bytes ("miss" when there is none).
#[cfg(desktop)]
#[tauri::command]
async fn cache_get(key: String) -> Result<tauri::ipc::Response, String> {
    let dir = speed_dir()?;
    let v = tauri::async_runtime::spawn_blocking(move || speed::get(&dir, &key)).await.map_err(|e| e.to_string())?;
    v.map(tauri::ipc::Response::new).ok_or_else(|| "miss".to_string())
}

#[cfg(desktop)]
#[tauri::command]
async fn cache_has(key: String) -> Result<bool, String> {
    let dir = speed_dir()?;
    tauri::async_runtime::spawn_blocking(move || speed::has(&dir, &key)).await.map_err(|e| e.to_string())
}

/// Keeps the cache within the size and the free space the company set (least used copies go first).
#[cfg(desktop)]
#[tauri::command]
async fn cache_trim(max: u64, keep: u64, days: u64) -> Result<serde_json::Value, String> {
    let dir = speed_dir()?;
    let s = tauri::async_runtime::spawn_blocking(move || speed::trim(&dir, max, keep, days)).await.map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "used": s.used, "files": s.files, "removed": s.removed, "free": s.free, "total": s.total }))
}

/// Empties the speed cache folder ("" = the one in use now) – never anything else.
#[cfg(desktop)]
#[tauri::command]
async fn cache_clear(app: AppHandle, drive: String) -> Result<(), String> {
    let base = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    let cur = speed_dir().ok();
    tauri::async_runtime::spawn_blocking(move || {
        let d = if drive.trim().is_empty() { cur.unwrap_or_else(|| base.join(speed::NAME)) } else { speed::dir_for(&base, &drive).0 };
        speed::clear(&d)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    // Desktop: opening the app a second time just brings the open window to the front.
    // Clicking a desktop notification starts Eight Voids again: the open window comes to the front
    // and the page opens the notifications list.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        show_main(app);
        let _ = app.emit("ev-activate", ());
    }));

    let builder = builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init());

    // Desktop: remembers the folders the person linked (1.4.2: only those, and the synced SharePoint / OneDrive folders, can be opened).
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_persisted_scope::init());

    let builder = builder
        .plugin(tauri_plugin_opener::init())
        .setup(|app| setup_main(app));

    // Desktop: the Outlook bridge (read only) and in-app updates.
    #[cfg(desktop)]
    let builder = builder.invoke_handler(tauri::generate_handler![outlook_folders, outlook_read, outlook_aconex, outlook_calendar, outlook_save_atts, outlook_test, update_download, update_install, update_pending, rename_in_folder, trash_in_folder, sync_folders, keep_folders, aconex_open, cache_drives, cache_setup, cache_put, cache_get, cache_has, cache_trim, cache_clear, account_list, account_remember, account_switch, account_remove, design_tools_scan, claude_mcp_set]);

    // On Windows, closing the main window keeps Eight Voids running in the tray
    // (like Teams), so notifications still arrive. Quit from the tray menu.
    #[cfg(desktop)]
    let builder = builder.on_window_event(|window, event| {
        if window.label() == "acxwin" {
            match event {
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => acx_layout(window.app_handle()),
                WindowEvent::Destroyed => {
                    if let Ok(mut g) = ACX_TABS.lock() {
                        g.clear();
                    }
                }
                _ => {}
            }
        }
        if let WindowEvent::CloseRequested { api, .. } = event {
            if cfg!(windows) && window.label() == "main" {
                api.prevent_close();
                let _ = window.hide();
                if !TOLD_TRAY.swap(true, Ordering::SeqCst) {
                    let _ = window
                        .app_handle()
                        .notification()
                        .builder()
                        .title("Eight Voids is still running")
                        .body("You will keep getting notifications. To close it completely, right-click the Eight Voids icon in the taskbar tray and choose Quit.")
                        .show();
                }
            }
        }
    });

    let app = builder.build(tauri::generate_context!()).expect("Eight Voids could not start");
    app.run(|_h, _e| {
        // 1.7.0: switching account closes the window and opens it again – Eight Voids must not quit in between.
        #[cfg(desktop)]
        if let tauri::RunEvent::ExitRequested { api, code, .. } = &_e {
            if code.is_none() && SWITCHING.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
        // Desktop: an update the person chose to install later installs when Eight Voids is quit.
        #[cfg(desktop)]
        update_check_exit(_h, &_e);
    });
}
