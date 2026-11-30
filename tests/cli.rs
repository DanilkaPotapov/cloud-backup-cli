use std::fs;
use std::process::Command;

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cloud_backup"));
    command.env_remove("YANDEX_DISK_TOKEN");
    command.env_remove("YANDEX_CLIENT_ID");
    command.env_remove("YANDEX_CLIENT_SECRET");
    command
}

#[test]
fn local_backup_works_from_another_working_directory() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("note.txt"), "test").unwrap();
    let config = dir.path().join("settings.toml");
    fs::write(&config, "source_dir = 'source'\nbackup_dir = 'backups'\n").unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let output = command()
        .current_dir(elsewhere.path())
        .args(["--config"])
        .arg(&config)
        .args(["run", "--local"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let backups: Vec<_> = fs::read_dir(dir.path().join("backups")).unwrap().collect();
    assert_eq!(backups.len(), 1);
    let output = command()
        .arg("--config")
        .arg(&config)
        .arg("status")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(".zip"));
}

#[test]
fn missing_token_returns_failure_before_creating_an_archive() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings.toml");
    fs::write(&config, "source_dir = '.'\nbackup_dir = 'backups'\n").unwrap();
    let output = command()
        .arg("--config")
        .arg(config)
        .arg("run")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("YANDEX_DISK_TOKEN"));
    assert!(!dir.path().join("backups").exists());
}

#[test]
fn invalid_config_returns_failure_instead_of_panicking() {
    let dir = tempfile::tempdir().unwrap();
    let output = command()
        .arg("--config")
        .arg(dir.path().join("missing.toml"))
        .arg("status")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
}
