use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    pub category: String,
    pub icon_url: Option<String>,
    /// Base64 encoded icon bytes. This value is inside the encrypted vault.
    pub icon_b64: Option<String>,
    pub is_favorite: bool,
    pub deleted: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl Default for Bookmark {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            title: String::new(),
            url: String::new(),
            category: "Uncategorized".to_owned(),
            icon_url: None,
            icon_b64: None,
            is_favorite: false,
            deleted: false,
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub language: String,
    pub font_family: String,
    pub grid_columns: u8,
    pub accent_color: String,
    pub background_opacity: u8,
    /// Base64 encoded background image bytes, encrypted together with the vault.
    pub background_b64: Option<String>,
    pub browser_zoom: u8,
    pub clear_temp_on_exit: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".to_owned(),
            language: "vi".to_owned(),
            font_family: "system-ui".to_owned(),
            grid_columns: 12,
            accent_color: "#22d3ee".to_owned(),
            background_opacity: 85,
            background_b64: None,
            browser_zoom: 100,
            clear_temp_on_exit: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub schema_version: u32,
    pub bookmarks: Vec<Bookmark>,
    pub settings: Settings,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            schema_version: 1,
            bookmarks: Vec::new(),
            settings: Settings::default(),
        }
    }
}

impl AppState {
    pub fn normalize(&mut self) {
        self.schema_version = 1;
        for bookmark in &mut self.bookmarks {
            if bookmark.id.trim().is_empty() {
                bookmark.id = Uuid::new_v4().to_string();
            }
            if bookmark.category.trim().is_empty() {
                bookmark.category = "Uncategorized".to_owned();
            }
            bookmark.title = bookmark.title.trim().to_owned();
            bookmark.url = bookmark.url.trim().to_owned();
            if bookmark.created_at.is_empty() {
                bookmark.created_at = Utc::now().to_rfc3339();
            }
            if bookmark.updated_at.is_empty() {
                bookmark.updated_at = bookmark.created_at.clone();
            }
        }
        self.settings.grid_columns = self.settings.grid_columns.clamp(4, 18);
        self.settings.background_opacity = self.settings.background_opacity.min(100);
        self.settings.browser_zoom = self.settings.browser_zoom.clamp(50, 200);
        if self.settings.language != "en" {
            self.settings.language = "vi".to_owned();
        }
        if self.settings.theme != "light" {
            self.settings.theme = "dark".to_owned();
        }
    }

    pub fn bookmark(&self, id: &str) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|entry| entry.id == id)
    }

    pub fn bookmark_mut(&mut self, id: &str) -> Option<&mut Bookmark> {
        self.bookmarks.iter_mut().find(|entry| entry.id == id)
    }

    pub fn categories(&self) -> Vec<String> {
        let mut values = self.bookmarks.iter()
            .filter(|b| !b.deleted)
            .map(|b| b.category.trim().to_owned())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>();
        values.sort_unstable_by_key(|v| v.to_lowercase());
        values.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        values
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Home,
    Favorites,
    Trash,
    Library,
    Settings,
    System,
    Magic,
    Browser,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    Other,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Other => "Other",
        }
    }
}

#[derive(Clone, Debug)]
pub struct MediaItem {
    pub id: String,
    pub url: String,
    pub name: String,
    pub kind: MediaKind,
    pub size: u64,
    pub local_path: Option<std::path::PathBuf>,
    pub too_large: bool,
}

#[derive(Clone, Debug)]
pub struct BrowserSession {
    pub id: String,
    pub bookmark_id: Option<String>,
    pub title: String,
    pub url: String,
    pub zoom: u8,
    pub view_id: native_gui::WidgetId,
}

impl BrowserSession {
    pub fn new(url: String, bookmark_id: Option<String>, view_id: native_gui::WidgetId) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            bookmark_id,
            title: url.clone(),
            url,
            zoom: 100,
            view_id,
        }
    }
}
