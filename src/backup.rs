use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

pub fn create_backup_archive(
    source_dir: &Path,
    backup_dir: &Path,
) -> Result<PathBuf, Box<dyn Error>> {
    let source = source_dir
        .canonicalize()
        .map_err(|error| format!("не удалось открыть папку {}: {error}", source_dir.display()))?;
    if !source.is_dir() {
        return Err(format!("{} не является папкой", source.display()).into());
    }

    fs::create_dir_all(backup_dir)?;
    let destination = backup_dir.canonicalize()?;
    if destination.starts_with(&source) {
        return Err("папка с архивами должна находиться вне исходной папки".into());
    }

    let (archive_path, file) = create_archive_file(&destination)?;
    if let Err(error) = write_archive(file, &source) {
        let _ = fs::remove_file(&archive_path);
        return Err(error);
    }
    Ok(archive_path)
}

fn create_archive_file(dir: &Path) -> io::Result<(PathBuf, File)> {
    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S_%3f");
    for index in 0..1000 {
        let name = if index == 0 {
            format!("backup_{timestamp}.zip")
        } else {
            format!("backup_{timestamp}_{index}.zip")
        };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "не удалось подобрать имя для архива",
    ))
}

fn write_archive(file: File, source: &Path) -> Result<(), Box<dyn Error>> {
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);

    for entry in WalkDir::new(source) {
        let entry = entry?;
        let relative = entry.path().strip_prefix(source)?;
        if relative.as_os_str().is_empty() || entry.file_type().is_symlink() {
            continue;
        }
        let name = relative
            .to_str()
            .ok_or("в пути к файлу есть символы, которые нельзя записать в ZIP")?
            .replace('\\', "/");
        if entry.file_type().is_dir() {
            zip.add_directory(format!("{name}/"), options)?;
        } else if entry.file_type().is_file() {
            zip.start_file(name, options)?;
            let mut input = File::open(entry.path())?;
            // копируем потоком, чтобы большой файл не занимал всю память
            io::copy(&mut input, &mut zip)?;
        } else {
            return Err(format!("неподдерживаемый тип файла: {}", entry.path().display()).into());
        }
    }
    let file = zip.finish()?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn archive_contains_nested_files_and_empty_directories() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("вложенная/пустая")).unwrap();
        fs::write(source.join("вложенная/данные.txt"), "проверка архива").unwrap();
        let bytes = vec![0, 255, 128, 1, 2, 3];
        fs::write(source.join("binary.bin"), &bytes).unwrap();

        let path = create_backup_archive(&source, &dir.path().join("backups")).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        let mut content = String::new();
        archive
            .by_name("вложенная/данные.txt")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "проверка архива");
        assert!(archive.by_name("вложенная/пустая/").unwrap().is_dir());
        let mut restored = Vec::new();
        archive
            .by_name("binary.bin")
            .unwrap()
            .read_to_end(&mut restored)
            .unwrap();
        assert_eq!(restored, bytes);
    }

    #[test]
    fn missing_source_does_not_leave_an_archive() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("backups");
        assert!(create_backup_archive(&dir.path().join("missing"), &destination).is_err());
        assert!(!destination.exists());
    }

    #[test]
    fn destination_inside_source_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        assert!(create_backup_archive(dir.path(), &dir.path().join("backups")).is_err());
    }

    #[test]
    fn consecutive_backups_do_not_overwrite_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("note.txt"), "first").unwrap();
        let destination = dir.path().join("backups");
        let first = create_backup_archive(&source, &destination).unwrap();
        let second = create_backup_archive(&source, &destination).unwrap();
        assert_ne!(first, second);
        assert!(first.is_file() && second.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::write(dir.path().join("outside.txt"), "outside").unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside.txt"), source.join("link")).unwrap();
        let path = create_backup_archive(&source, &dir.path().join("backups")).unwrap();
        let archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        assert!(archive.is_empty());
    }
}
