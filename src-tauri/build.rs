fn main() {
    // The app's own commands (the read-only Outlook bridge, in-app updates, giving drawing files their titles, – 1.6.0 – the speed cache and – 1.6.1 – sending a removed file to the Recycle Bin and – 1.7.0 – switching account) get permissions the Eight Voids pages are allowed in capabilities/default.json.
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(
            tauri_build::AppManifest::new().commands(&["outlook_folders", "outlook_read", "outlook_aconex", "outlook_calendar", "outlook_save_atts", "outlook_test", "update_download", "update_install", "update_pending", "rename_in_folder", "trash_in_folder", "sync_folders", "keep_folders", "aconex_open", "cache_drives", "cache_setup", "cache_put", "cache_get", "cache_has", "cache_trim", "cache_clear", "account_list", "account_remember", "account_switch", "account_remove", "design_tools_scan", "claude_mcp_set"]),
        ),
    )
    .expect("failed to run tauri-build");
}
