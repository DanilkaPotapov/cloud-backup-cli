use reqwest::blocking::{Body, Client};
use reqwest::header::AUTHORIZATION;
use serde::Deserialize;
use std::error::Error;
use std::fs::File;
use std::path::Path;
use std::time::Duration;

#[derive(Deserialize)]
struct UploadLink {
    href: String,
}

#[derive(Debug, PartialEq)]
pub enum UploadStatus {
    Uploaded,
    Processing,
}

pub fn create_client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .build()
}

pub fn upload_file_to_yandex(
    client: &Client,
    token: &str,
    local_path: &Path,
    remote_path: &str,
) -> Result<UploadStatus, Box<dyn Error>> {
    upload_file(
        client,
        "https://cloud-api.yandex.net/v1/disk/resources/upload",
        token,
        local_path,
        remote_path,
    )
}

fn upload_file(
    client: &Client,
    api_url: &str,
    token: &str,
    local_path: &Path,
    remote_path: &str,
) -> Result<UploadStatus, Box<dyn Error>> {
    let file = File::open(local_path)?;
    let size = file.metadata()?.len();
    let response = client
        .get(api_url)
        .query(&[("path", remote_path), ("overwrite", "false")])
        .header(AUTHORIZATION, format!("OAuth {token}"))
        .send()?
        .error_for_status()?;
    let link: UploadLink = response.json()?;

    let response = client
        .put(link.href)
        .body(Body::sized(file, size))
        .send()?
        .error_for_status()?;
    match response.status() {
        reqwest::StatusCode::CREATED => Ok(UploadStatus::Uploaded),
        reqwest::StatusCode::ACCEPTED => Ok(UploadStatus::Processing),
        status => Err(format!("сервер загрузки вернул неожиданный статус: {status}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            header.push(byte[0]);
        }
        let header = String::from_utf8(header).unwrap();
        let size: usize = header
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .map(|value| value.trim().parse().unwrap())
            })
            .unwrap_or(0);
        let mut body = vec![0; size];
        stream.read_exact(&mut body).unwrap();
        (header, body)
    }

    fn check_upload_response(http_status: &str, expected_status: UploadStatus) {
        let http_status = http_status.to_string();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.zip");
        let bytes = vec![0, 255, 128, 10, 20];
        std::fs::write(&path, &bytes).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let expected = bytes.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (header, _) = read_request(&mut stream);
            let request_line = header.lines().next().unwrap();
            let target = request_line.split_whitespace().nth(1).unwrap();
            let url = reqwest::Url::parse(&format!("http://{address}{target}")).unwrap();
            let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
            assert_eq!(params.get("path").unwrap(), "/копии/backup 1.zip");
            assert_eq!(params.get("overwrite").unwrap(), "false");
            assert!(header
                .to_ascii_lowercase()
                .contains("authorization: oauth test-token\r\n"));
            let body = format!(r#"{{"href":"http://{address}/upload"}}"#);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            ).unwrap();
            drop(stream);
            let (mut stream, _) = listener.accept().unwrap();
            let (header, body) = read_request(&mut stream);
            assert!(header.starts_with("PUT /upload "));
            assert!(!header.to_ascii_lowercase().contains("authorization:"));
            assert_eq!(body, expected);
            write!(
                stream,
                "HTTP/1.1 {http_status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let status = upload_file(
            &client,
            &format!("http://{address}/upload-link"),
            "test-token",
            &path,
            "/копии/backup 1.zip",
        )
        .unwrap();
        assert_eq!(status, expected_status);
        server.join().unwrap();
    }

    #[test]
    fn upload_requests_a_link_and_sends_the_archive() {
        check_upload_response("201 Created", UploadStatus::Uploaded);
    }

    #[test]
    fn accepted_upload_is_not_reported_as_completed() {
        check_upload_response("202 Accepted", UploadStatus::Processing);
    }

    #[test]
    fn rejected_token_is_reported_as_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.zip");
        std::fs::write(&path, "test").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            stream
                .write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let result = upload_file(
            &client,
            &format!("http://{address}/upload-link"),
            "bad-token",
            &path,
            "/backup.zip",
        );
        assert!(result.is_err());
        server.join().unwrap();
    }
}
