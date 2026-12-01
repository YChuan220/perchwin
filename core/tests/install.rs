use perchwin_core::install::{command_for, install, is_installed, uninstall};
use serde_json::{json, Value};
use std::path::Path;

fn read(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

#[test]
fn commands_survive_git_bash_and_spaces() {
    assert_eq!(
        command_for(Path::new(r"C:\Users\felix\AppData\Local\PerchWin\perchwin.exe"), "claude", "Stop"),
        "C:/Users/felix/AppData/Local/PerchWin/perchwin.exe hook claude Stop"
    );
    assert_eq!(
        command_for(Path::new(r"C:\Users\Felix Chen\AppData\Local\PerchWin\perchwin.exe"), "claude", "Stop"),
        "\"C:/Users/Felix Chen/AppData/Local/PerchWin/perchwin.exe\" hook claude Stop"
    );
}

#[test]
fn installs_beside_your_own_hooks_and_leaves_them_on_removal() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    let mine = json!({
        "model": "opus",
        "hooks": { "Stop": [ { "hooks": [ { "type": "command", "command": "say done" } ] } ] }
    });
    std::fs::write(&settings, serde_json::to_string_pretty(&mine).unwrap()).unwrap();
    let exe = Path::new(r"C:\Apps\PerchWin\perchwin.exe");

    install(&settings, exe).unwrap();
    assert!(is_installed(&settings));
    let v = read(&settings);
    assert_eq!(v["model"], "opus");
    assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);
    assert_eq!(v["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 3600);
    assert_eq!(v["hooks"]["PermissionRequest"][0]["hooks"][0].get("async"), None);
    assert_eq!(v["hooks"]["Stop"][1]["hooks"][0]["async"], true);
    assert!(dir.path().join("settings.json.before-perchwin").exists());

    install(&settings, exe).unwrap(); // a second time replaces, never doubles
    assert_eq!(read(&settings)["hooks"]["Stop"].as_array().unwrap().len(), 2);

    uninstall(&settings).unwrap();
    assert!(!is_installed(&settings));
    assert_eq!(read(&settings), mine);
}

#[test]
fn a_missing_file_is_created_and_a_broken_one_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join(".claude").join("settings.json");
    install(&settings, Path::new("/opt/perchwin")).unwrap();
    assert!(is_installed(&settings));
    uninstall(&settings).unwrap();
    assert_eq!(read(&settings), json!({}));

    std::fs::write(&settings, "{ not json").unwrap();
    assert!(install(&settings, Path::new("/opt/perchwin")).is_err());
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{ not json");
}
