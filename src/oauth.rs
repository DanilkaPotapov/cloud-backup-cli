use reqwest::blocking::Client;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

#[derive(Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<i64>,
}

pub fn build_authorize_url(client_id: &str, redirect: &str) -> Result<Url, Box<dyn Error>> {
    let mut url = Url::parse("https://oauth.yandex.ru/authorize")?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect);
    Ok(url)
}

pub fn exchange_code_for_token(
    client: &Client,
    client_id: &str,
    client_secret: &str,
    code: &str,
    redirect: &str,
) -> Result<Tokens, Box<dyn Error>> {
    let params = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("client_secret", client_secret),
        ("code", code),
        ("redirect_uri", redirect),
    ];
    let response = client
        .post("https://oauth.yandex.ru/token")
        .form(&params)
        .send()?
        .error_for_status()?;
    let tokens: Tokens = response.json()?;
    if tokens.access_token.trim().is_empty() {
        return Err("Яндекс вернул пустой токен".into());
    }
    Ok(tokens)
}

pub fn save_tokens(path: &Path, tokens: &Tokens) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(serde_json::to_string_pretty(tokens)?.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

pub fn load_token(path: &Path) -> Result<String, Box<dyn Error>> {
    let data = fs::read_to_string(path).map_err(|error| {
        format!(
            "не удалось прочитать токен {}: {error}. Выполни auth или задай YANDEX_DISK_TOKEN",
            path.display()
        )
    })?;
    let tokens: Tokens = serde_json::from_str(&data)?;
    if tokens.access_token.trim().is_empty() {
        return Err("сохранённый токен пустой, выполни auth заново".into());
    }
    Ok(tokens.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_token_can_be_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config/tokens.json");
        let tokens = Tokens {
            access_token: "test-token".to_string(),
            refresh_token: None,
            expires_in: None,
        };
        save_tokens(&path, &tokens).unwrap();
        assert_eq!(load_token(&path).unwrap(), "test-token");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
