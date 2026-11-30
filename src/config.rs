use serde::Deserialize;
use std::error::Error;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub struct OAuthConfig {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default = "default_redirect")]
    pub redirect_uri: String,
}

impl Default for OAuthConfig {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            client_secret: String::new(),
            redirect_uri: default_redirect(),
        }
    }
}

#[derive(Deserialize)]
pub struct Settings {
    pub source_dir: PathBuf,
    pub backup_dir: PathBuf,
    #[serde(default = "default_tokens_file")]
    pub tokens_file: PathBuf,
    #[serde(default)]
    pub remote_dir: String,
    #[serde(default)]
    pub oauth: OAuthConfig,
}

fn default_redirect() -> String {
    "https://oauth.yandex.ru/verification_code".to_string()
}

fn default_tokens_file() -> PathBuf {
    PathBuf::from("tokens.json")
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self, Box<dyn Error>> {
        let path = path
            .canonicalize()
            .map_err(|error| format!("не удалось открыть настройки {}: {error}", path.display()))?;
        let mut settings: Self = config::Config::builder()
            .add_source(config::File::from(path.as_path()))
            .build()?
            .try_deserialize()?;

        let base = path
            .parent()
            .ok_or("у файла настроек нет родительской папки")?;
        for dir in [
            &mut settings.source_dir,
            &mut settings.backup_dir,
            &mut settings.tokens_file,
        ] {
            if dir.is_relative() {
                *dir = base.join(&*dir);
            }
        }
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn paths_are_relative_to_config_file() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("settings.toml");
        fs::write(&config, "source_dir = 'input'\nbackup_dir = 'output'\n").unwrap();

        let settings = Settings::load(&config).unwrap();
        let base = dir.path().canonicalize().unwrap();
        assert_eq!(settings.source_dir, base.join("input"));
        assert_eq!(settings.backup_dir, base.join("output"));
        assert_eq!(settings.tokens_file, base.join("tokens.json"));
    }
}
