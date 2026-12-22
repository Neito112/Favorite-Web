use crate::{
    model::{MediaItem, MediaKind},
    security::{normalize_http_url, request_following_safe_redirects, SafeUrlError},
    vault::Vault,
};
use reqwest::Method;
use scraper::{Html, Selector};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use thiserror::Error;
use url::Url;
use uuid::Uuid;

pub const MAX_MEDIA_BYTES: u64 = 100 * 1024 * 1024;
const MAX_SCAN_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
const MAX_HTML_BYTES: u64 = 5 * 1024 * 1024;
const MAX_MEDIA_ITEMS: usize = 30;

#[derive(Debug, Error)]
pub enum MediaError {
    #[error(transparent)]
    Url(#[from] SafeUrlError),
    #[error("Không thể đọc nội dung trang: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Lỗi tệp: {0}")]
    Io(#[from] io::Error),
    #[error("Trang không trả về HTML hợp lệ.")]
    NotHtml,
    #[error("Không thể phân tích cấu trúc trang.")]
    HtmlParse,
    #[error("Định dạng media không được hỗ trợ.")]
    UnsupportedMedia,
    #[error("Đường dẫn media không thuộc thư mục tạm của Favo.")]
    UnsafeLocalPath,
}

pub fn scan_page(input: &str) -> Result<Vec<MediaItem>, MediaError> {
    let start = normalize_http_url(input)?;
    clear_temp_dir()?;
    let (final_url, response) = request_following_safe_redirects(&start, Method::GET)?;

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if is_media_content_type(&content_type) || is_media_extension(&final_url) {
        let item = download_response(final_url, content_type, response, MAX_MEDIA_BYTES)?;
        return Ok(vec![item]);
    }

    if !content_type.contains("text/html") && !content_type.contains("application/xhtml+xml") {
        return Err(MediaError::NotHtml);
    }

    let mut html = Vec::new();
    response.take(MAX_HTML_BYTES + 1).read_to_end(&mut html)?;
    if html.len() as u64 > MAX_HTML_BYTES {
        return Err(MediaError::HtmlParse);
    }

    let document = Html::parse_document(&String::from_utf8_lossy(&html));
    let base_selector = Selector::parse("base[href]").map_err(|_| MediaError::HtmlParse)?;
    let base_url = document
        .select(&base_selector)
        .next()
        .and_then(|node| node.value().attr("href"))
        .and_then(|href| final_url.join(href).ok())
        .unwrap_or_else(|| final_url.clone());

    let mut links = Vec::new();
    let mut seen = HashSet::new();
    let selectors = [
        ("img[src], img[data-src], img[srcset]", "image"),
        ("video[src], video[data-src], video source[src]", "video"),
        ("audio[src], audio[data-src], audio source[src]", "audio"),
        ("meta[property='og:image'], meta[name='twitter:image'], meta[property='og:video'], meta[property='og:video:url'], meta[property='og:audio']", "meta"),
    ];

    for (selector_text, source_kind) in selectors {
        let selector = Selector::parse(selector_text).map_err(|_| MediaError::HtmlParse)?;
        for node in document.select(&selector) {
            let mut candidates = Vec::new();
            if let Some(value) = node.value().attr("src") {
                candidates.push(value.to_owned());
            }
            if let Some(value) = node.value().attr("data-src") {
                candidates.push(value.to_owned());
            }
            if let Some(value) = node.value().attr("srcset") {
                if let Some(first) = value.split(',').next() {
                    if let Some(url) = first.split_whitespace().next() {
                        candidates.push(url.to_owned());
                    }
                }
            }
            if source_kind == "meta" {
                if let Some(value) = node.value().attr("content") {
                    candidates.push(value.to_owned());
                }
            }

            for candidate in candidates {
                if candidate.trim().is_empty() || candidate.starts_with("data:") {
                    continue;
                }
                let resolved = match base_url.join(candidate.trim()) {
                    Ok(url) => url,
                    Err(_) => continue,
                };
                let safe = match normalize_http_url(resolved.as_str()) {
                    Ok(url) => url,
                    Err(_) => continue,
                };
                if seen.insert(safe.as_str().to_owned()) {
                    links.push(safe);
                    if links.len() >= MAX_MEDIA_ITEMS {
                        break;
                    }
                }
            }
            if links.len() >= MAX_MEDIA_ITEMS {
                break;
            }
        }
        if links.len() >= MAX_MEDIA_ITEMS {
            break;
        }
    }

    let mut result = Vec::new();
    let mut total_downloaded = 0u64;
    for url in links {
        let remaining = MAX_SCAN_TOTAL_BYTES.saturating_sub(total_downloaded);
        if remaining == 0 {
            break;
        }
        if let Ok(item) = inspect_and_download(url, remaining) {
            if !item.too_large {
                total_downloaded = total_downloaded.saturating_add(item.size);
            }
            result.push(item);
        }
    }
    Ok(result)
}

fn inspect_and_download(url: Url, remaining_budget: u64) -> Result<MediaItem, MediaError> {
    // Fetch the resource once, with redirects revalidated at every hop.
    let (final_url, response) = request_following_safe_redirects(&url, Method::GET)?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !is_media_content_type(&content_type) && !is_media_extension(&final_url) {
        return Err(MediaError::UnsupportedMedia);
    }
    download_response(final_url, content_type, response, remaining_budget.min(MAX_MEDIA_BYTES))
}

fn download_response(
    url: Url,
    content_type: String,
    response: reqwest::blocking::Response,
    download_limit: u64,
) -> Result<MediaItem, MediaError> {
    let declared_size = response.content_length().or_else(|| {
        response
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
    });
    let kind = classify_media(&url, &content_type);
    let mut item = MediaItem {
        id: Uuid::new_v4().to_string(),
        url: url.to_string(),
        name: safe_media_name(&url, &content_type),
        kind,
        size: declared_size.unwrap_or(0),
        local_path: None,
        too_large: false,
    };

    if !matches!(kind, MediaKind::Image | MediaKind::Video | MediaKind::Audio) {
        return Err(MediaError::UnsupportedMedia);
    }
    if declared_size.is_some_and(|size| size > download_limit) {
        item.too_large = true;
        return Ok(item);
    }

    let directory = ensure_temp_dir()?;
    let extension = Path::new(&item.name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("bin");
    let file_name = format!("media_{}.{}", Uuid::new_v4(), extension);
    let destination = directory.join(file_name);
    let mut file = OpenOptions::new().write(true).create_new(true).open(&destination)?;

    let mut limited = response.take(download_limit.saturating_add(1));
    let bytes_written = match io::copy(&mut limited, &mut file) {
        Ok(count) => count,
        Err(error) => {
            let _ = fs::remove_file(&destination);
            return Err(MediaError::Io(error));
        }
    };
    if bytes_written > download_limit {
        drop(file);
        let _ = fs::remove_file(&destination);
        item.too_large = true;
        item.size = bytes_written;
        return Ok(item);
    }

    file.flush()?;
    file.sync_all()?;
    item.size = bytes_written;
    item.local_path = Some(destination);
    Ok(item)
}

fn classify_media(url: &Url, content_type: &str) -> MediaKind {
    if content_type.starts_with("image/") {
        MediaKind::Image
    } else if content_type.starts_with("video/") {
        MediaKind::Video
    } else if content_type.starts_with("audio/") {
        MediaKind::Audio
    } else {
        let path = url.path().to_ascii_lowercase();
        if [".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp", ".ico", ".svg"]
            .iter()
            .any(|ext| path.ends_with(ext))
        {
            MediaKind::Image
        } else if [".mp4", ".webm", ".mov", ".avi", ".mkv", ".flv"]
            .iter()
            .any(|ext| path.ends_with(ext))
        {
            MediaKind::Video
        } else if [".mp3", ".wav", ".ogg", ".m4a", ".flac"]
            .iter()
            .any(|ext| path.ends_with(ext))
        {
            MediaKind::Audio
        } else {
            MediaKind::Other
        }
    }
}

fn is_media_content_type(value: &str) -> bool {
    value.starts_with("image/") || value.starts_with("video/") || value.starts_with("audio/")
}

fn is_media_extension(url: &Url) -> bool {
    matches!(
        classify_media(url, ""),
        MediaKind::Image | MediaKind::Video | MediaKind::Audio
    )
}

fn safe_media_name(url: &Url, content_type: &str) -> String {
    let original = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .filter(|name| !name.is_empty())
        .unwrap_or("media");
    let cleaned = original
        .chars()
        .take(80)
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();

    if Path::new(&cleaned).extension().is_some() {
        return cleaned;
    }
    let extension = if content_type.contains("png") {
        "png"
    } else if content_type.contains("jpeg") {
        "jpg"
    } else if content_type.contains("webp") {
        "webp"
    } else if content_type.contains("gif") {
        "gif"
    } else if content_type.contains("mp4") {
        "mp4"
    } else if content_type.contains("webm") {
        "webm"
    } else if content_type.contains("mpeg") {
        "mp3"
    } else {
        "bin"
    };
    format!("{cleaned}.{extension}")
}

pub fn clear_temp_dir() -> Result<(), MediaError> {
    let directory = ensure_temp_dir()?;
    // Only regular files directly inside our verified, private directory are removed.
    // Symlinks and nested directories are never followed or recursively deleted.
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

pub fn save_media_as(item: &MediaItem) -> Result<Option<PathBuf>, MediaError> {
    let source = item.local_path.as_deref().ok_or(MediaError::UnsafeLocalPath)?;
    validate_temp_file(source)?;
    let Some(destination) = rfd::FileDialog::new().set_file_name(&item.name).save_file() else {
        return Ok(None);
    };
    fs::copy(source, &destination)?;
    Ok(Some(destination))
}

pub fn copy_image_to_clipboard(item: &MediaItem) -> Result<(), MediaError> {
    if item.kind != MediaKind::Image {
        return Err(MediaError::UnsupportedMedia);
    }
    let source = item.local_path.as_deref().ok_or(MediaError::UnsafeLocalPath)?;
    validate_temp_file(source)?;
    let image = image::open(source)
        .map_err(|_| MediaError::UnsupportedMedia)?
        .to_rgba8();
    let (width, height) = image.dimensions();
    let mut clipboard = arboard::Clipboard::new().map_err(|_| MediaError::UnsupportedMedia)?;
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: std::borrow::Cow::Owned(image.into_raw()),
        })
        .map_err(|_| MediaError::UnsupportedMedia)?;
    Ok(())
}

fn validate_temp_file(path: &Path) -> Result<(), MediaError> {
    let root = ensure_temp_dir()?
        .canonicalize()
        .map_err(|_| MediaError::UnsafeLocalPath)?;
    let candidate = path.canonicalize().map_err(|_| MediaError::UnsafeLocalPath)?;
    if !candidate.starts_with(root) || !candidate.is_file() {
        return Err(MediaError::UnsafeLocalPath);
    }
    Ok(())
}

fn ensure_temp_dir() -> Result<PathBuf, MediaError> {
    let directory = Vault::temp_dir();

    match fs::symlink_metadata(&directory) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(MediaError::UnsafeLocalPath);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700).recursive(true);
                match builder.create(&directory) {
                    Ok(()) => {}
                    Err(race) if race.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(race) => return Err(MediaError::Io(race)),
                }
            }
            #[cfg(not(unix))]
            {
                match fs::create_dir_all(&directory) {
                    Ok(()) => {}
                    Err(race) if race.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(race) => return Err(MediaError::Io(race)),
                }
            }
            let metadata = fs::symlink_metadata(&directory)?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(MediaError::UnsafeLocalPath);
            }
        }
        Err(error) => return Err(MediaError::Io(error)),
    }

    set_private_permissions(&directory);
    Ok(directory)
}

fn set_private_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_never_include_parent_segments() {
        let url = Url::parse("https://example.com/../../../../secret.jpg?token=x").unwrap();
        let name = safe_media_name(&url, "image/jpeg");
        assert!(!name.contains('/'));
        assert!(!name.contains('\\'));
        assert!(!name.contains(".."));
    }

    #[test]
    fn classifies_common_media() {
        assert_eq!(
            classify_media(&Url::parse("https://cdn.example/a.mp4").unwrap(), ""),
            MediaKind::Video
        );
        assert_eq!(
            classify_media(&Url::parse("https://cdn.example/a").unwrap(), "audio/mpeg"),
            MediaKind::Audio
        );
        assert_eq!(
            classify_media(&Url::parse("https://cdn.example/a.png").unwrap(), ""),
            MediaKind::Image
        );
    }
}
