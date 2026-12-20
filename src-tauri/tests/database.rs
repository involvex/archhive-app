//! Integration tests for the public `archhive_app_lib` surface.

use archhive_app_lib::db::Database;

/// The database bootstraps its schema on first open and keeps settings
/// across a reopen.
#[test]
fn database_persists_settings_across_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = Database::new(dir.path().to_path_buf()).expect("open database");

    let mut settings = db.get_settings().expect("read settings");
    assert_eq!(settings.lan_port, 8787, "default LAN port");
    settings.lan_port = 9123;
    db.save_settings(&settings).expect("save settings");

    let reopened = Database::new(dir.path().to_path_buf()).expect("reopen database");
    let reloaded = reopened.get_settings().expect("read settings");
    assert_eq!(reloaded.lan_port, 9123, "settings survive a reopen");
}
