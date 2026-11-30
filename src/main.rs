mod backup;
mod config;
mod oauth;
mod uploader;

use clap::{Parser, Subcommand};
use config::Settings;
use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Архивирование папки и загрузка на Яндекс Диск")]
struct Cli {
    #[arg(short, long, global = true, default_value = "config/default.toml")]
    config: PathBuf,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// получить и сохранить OAuth-токен
    Auth,
    /// создать ZIP-архив и загрузить его на Диск
    Run {
        /// только создать архив, без авторизации и загрузки
        #[arg(long)]
        local: bool,
    },
    /// показать последние локальные архивы
    Status,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ошибка: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let cli = Cli::parse();
    let settings = Settings::load(&cli.config)?;
    match cli.command {
        Commands::Auth => authorize(&settings),
        Commands::Run { local } => make_backup(&settings, local),
        Commands::Status => show_backups(&settings.backup_dir),
    }
}

fn authorize(settings: &Settings) -> Result<(), Box<dyn Error>> {
    let client_id =
        std::env::var("YANDEX_CLIENT_ID").unwrap_or_else(|_| settings.oauth.client_id.clone());
    let client_secret = std::env::var("YANDEX_CLIENT_SECRET")
        .unwrap_or_else(|_| settings.oauth.client_secret.clone());
    if client_id.trim().is_empty() || client_secret.trim().is_empty() {
        return Err("для auth нужны YANDEX_CLIENT_ID и YANDEX_CLIENT_SECRET. Для готового токена используй YANDEX_DISK_TOKEN, для локальной проверки — run --local".into());
    }
    let redirect = &settings.oauth.redirect_uri;
    println!("открой ссылку и разреши доступ:");
    println!("{}", oauth::build_authorize_url(&client_id, redirect)?);
    print!("введи полученный код: ");
    io::stdout().flush()?;
    let mut code = String::new();
    io::stdin().read_line(&mut code)?;
    if code.trim().is_empty() {
        return Err("код авторизации пустой".into());
    }
    let client = uploader::create_client()?;
    let tokens =
        oauth::exchange_code_for_token(&client, &client_id, &client_secret, code.trim(), redirect)?;
    oauth::save_tokens(&settings.tokens_file, &tokens)?;
    println!("токен сохранён: {}", settings.tokens_file.display());
    Ok(())
}

fn make_backup(settings: &Settings, local: bool) -> Result<(), Box<dyn Error>> {
    let token = if local {
        None
    } else {
        let token = match std::env::var("YANDEX_DISK_TOKEN") {
            Ok(value) if !value.trim().is_empty() => value,
            Ok(_) => return Err("YANDEX_DISK_TOKEN задан, но его значение пустое".into()),
            Err(std::env::VarError::NotPresent) => oauth::load_token(&settings.tokens_file)?,
            Err(error) => return Err(error.into()),
        };
        Some(token)
    };

    println!("исходная папка: {}", settings.source_dir.display());
    let archive = backup::create_backup_archive(&settings.source_dir, &settings.backup_dir)?;
    println!("архив создан: {}", archive.display());
    println!("размер: {} байт", fs::metadata(&archive)?.len());
    if let Some(token) = token {
        let file_name = archive
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("не удалось прочитать имя архива")?;
        let remote_dir = settings.remote_dir.trim_end_matches('/');
        let remote_path = if remote_dir.is_empty() {
            file_name.to_string()
        } else {
            format!("{remote_dir}/{file_name}")
        };
        println!("загрузка на Диск: {remote_path}");
        let status = uploader::upload_file_to_yandex(
            &uploader::create_client()?,
            &token,
            &archive,
            &remote_path,
        )?;
        match status {
            uploader::UploadStatus::Uploaded => println!("загрузка завершена"),
            uploader::UploadStatus::Processing => {
                println!("файл принят, Диск ещё обрабатывает загрузку");
            }
        }
    } else {
        println!("локальный режим, загрузка не выполнялась");
    }
    Ok(())
}

fn show_backups(dir: &Path) -> Result<(), Box<dyn Error>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            println!("архивов пока нет");
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && path.extension().and_then(|value| value.to_str()) == Some("zip")
        {
            files.push((entry.metadata()?.modified()?, path, entry.metadata()?.len()));
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    if files.is_empty() {
        println!("архивов пока нет");
    }
    for (_, path, size) in files.into_iter().take(20) {
        println!("{} — {} байт", path.display(), size);
    }
    Ok(())
}
