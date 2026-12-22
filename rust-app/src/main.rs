use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::Utc;
use favo_rust::{
    backup::{export_portable, import_portable},
    media::{copy_image_to_clipboard, save_media_as, scan_page, clear_temp_dir},
    model::{AppState, Bookmark, BrowserSession, MediaItem, Page},
    security::{normalize_browser_url, normalize_http_url},
    vault::{MigrationReport, Vault},
};
use native_gui::prelude::*;
use native_gui::{Stacking, WindowOptions, WebViewOptions};
use zeroize::Zeroizing;
use std::{
    fs,
    path::PathBuf,
    process::Command,
};

#[derive(Clone, Copy)]
struct UiIds {
    window: WidgetId,
    header: WidgetId,
    status: WidgetId,

    nav_home: WidgetId,
    nav_favorites: WidgetId,
    nav_trash: WidgetId,
    nav_library: WidgetId,
    nav_browser: WidgetId,
    nav_magic: WidgetId,
    nav_settings: WidgetId,
    nav_system: WidgetId,
    nav_mini: WidgetId,
    nav_quit: WidgetId,

    dashboard: WidgetId,
    search: WidgetId,
    bookmarks: WidgetId,
    url: WidgetId,
    title: WidgetId,
    category: WidgetId,
    icon_url: WidgetId,
    save_bookmark: WidgetId,
    edit_bookmark: WidgetId,
    open_bookmark: WidgetId,
    toggle_favorite: WidgetId,
    delete_bookmark: WidgetId,
    restore_bookmark: WidgetId,
    purge_bookmark: WidgetId,
    empty_trash: WidgetId,

    library: WidgetId,
    categories: WidgetId,
    category_name: WidgetId,
    rename_category: WidgetId,
    remove_category: WidgetId,

    browser: WidgetId,
    browser_address: WidgetId,
    browser_go: WidgetId,
    browser_back: WidgetId,
    browser_forward: WidgetId,
    browser_reload: WidgetId,
    browser_home: WidgetId,
    browser_zoom: WidgetId,
    browser_zoom_reset: WidgetId,
    sessions: WidgetId,
    close_session: WidgetId,
    clone_session: WidgetId,
    browser_stage: WidgetId,
    browser_message: WidgetId,
    mini_exit: WidgetId,

    magic: WidgetId,
    magic_url: WidgetId,
    magic_scan: WidgetId,
    magic_filter: WidgetId,
    magic_results: WidgetId,
    magic_copy: WidgetId,
    magic_save: WidgetId,
    magic_open_link: WidgetId,

    settings: WidgetId,
    theme: WidgetId,
    language: WidgetId,
    font: WidgetId,
    grid_columns: WidgetId,
    background_opacity: WidgetId,
    accent: WidgetId,
    background_upload: WidgetId,
    background_remove: WidgetId,
    clear_temp: WidgetId,

    system: WidgetId,
    backup_password: WidgetId,
    backup_export: WidgetId,
    backup_import: WidgetId,
    open_fonts: WidgetId,
    diagnostics: WidgetId,
}

#[derive(Clone, Copy)]
enum ConfirmAction {
    SoftDelete,
    PermanentDelete,
    EmptyTrash,
}

pub struct FavoApp {
    state: AppState,
    vault: Option<Vault>,
    migration: MigrationReport,
    vault_error: Option<String>,
    ui: Option<UiIds>,
    page: Page,
    search_text: String,
    selected_category: Option<String>,
    selected_bookmark_id: Option<String>,
    visible_bookmark_ids: Vec<String>,
    selected_category_index: Option<usize>,
    category_items: Vec<String>,
    editing_bookmark: bool,

    sessions: Vec<BrowserSession>,
    active_session_id: Option<String>,
    session_order: Vec<String>,

    media_items: Vec<MediaItem>,
    media_order: Vec<String>,
    selected_media_id: Option<String>,
    media_filter: String,

    pending_confirmation: Option<(u64, ConfirmAction)>,
    compact_mode: bool,
    last_status: String,
}

impl FavoApp {
    pub fn new() -> Self {
        let mut state = AppState::default();
        let mut vault = None;
        let mut migration = MigrationReport::default();
        let mut vault_error = None;

        match Vault::open() {
            Ok((opened_vault, loaded_state, report)) => {
                state = loaded_state;
                migration = report;
                match opened_vault.copy_fonts_from_legacy() {
                    Ok(count) => migration.copied_fonts = count,
                    Err(error) => vault_error = Some(format!("Không thể di trú thư mục font: {error}")),
                }
                vault = Some(opened_vault);
            }
            Err(error) => {
                vault_error = Some(format!(
                    "Không mở được kho dữ liệu bảo mật: {error}. Favo sẽ không ghi dữ liệu dạng văn bản thuần."
                ));
            }
        }

        Self {
            state,
            vault,
            migration,
            vault_error,
            ui: None,
            page: Page::Home,
            search_text: String::new(),
            selected_category: None,
            selected_bookmark_id: None,
            visible_bookmark_ids: Vec::new(),
            selected_category_index: None,
            category_items: Vec::new(),
            editing_bookmark: false,
            sessions: Vec::new(),
            active_session_id: None,
            session_order: Vec::new(),
            media_items: Vec::new(),
            media_order: Vec::new(),
            selected_media_id: None,
            media_filter: "Tất cả".to_owned(),
            pending_confirmation: None,
            compact_mode: false,
            last_status: "Favo Rust đã khởi động.".to_owned(),
        }
    }

    fn set_status(&mut self, ui: &mut Ui<impl Backend>, message: impl Into<String>) {
        self.last_status = message.into();
        if let Some(ids) = self.ui {
            let _ = ui.set_text(ids.status, &self.last_status);
        }
    }

    fn persist(&mut self, ui: &mut Ui<impl Backend>) {
        self.state.normalize();
        match self.vault.as_ref().map(|vault| vault.save(&self.state)) {
            Some(Ok(())) => {
                if self.vault_error.is_none() {
                    self.last_status = "Đã lưu dữ liệu vào vault mã hóa.".to_owned();
                }
            }
            Some(Err(error)) => {
                self.last_status = format!("Lỗi lưu vault: {error}");
            }
            None => {
                self.last_status = "Vault chưa sẵn sàng; thay đổi chỉ còn trong bộ nhớ.".to_owned();
            }
        }
        if let Some(ids) = self.ui {
            let _ = ui.set_text(ids.status, &self.last_status);
        }
    }

    fn show_page(&mut self, ui: &mut Ui<impl Backend>, page: Page) {
        let Some(ids) = self.ui else { return };
        self.page = page;
        let _ = ui.set_visible(ids.dashboard, matches!(page, Page::Home | Page::Favorites | Page::Trash));
        let _ = ui.set_visible(ids.library, page == Page::Library);
        let _ = ui.set_visible(ids.browser, page == Page::Browser);
        let _ = ui.set_visible(ids.magic, page == Page::Magic);
        let _ = ui.set_visible(ids.settings, page == Page::Settings);
        let _ = ui.set_visible(ids.system, page == Page::System);
        self.refresh_lists(ui);
    }

    fn current_bookmark(&self) -> Option<&Bookmark> {
        self.selected_bookmark_id
            .as_deref()
            .and_then(|id| self.state.bookmark(id))
    }

    fn refresh_lists(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(ids) = self.ui else { return };

        let query = self.search_text.to_lowercase();
        let filtered: Vec<&Bookmark> = self.state.bookmarks.iter().filter(|bookmark| {
            let page_match = match self.page {
                Page::Trash => bookmark.deleted,
                Page::Favorites => !bookmark.deleted && bookmark.is_favorite,
                _ => !bookmark.deleted,
            };
            page_match
                && (query.is_empty()
                    || bookmark.title.to_lowercase().contains(&query)
                    || bookmark.url.to_lowercase().contains(&query)
                    || bookmark.category.to_lowercase().contains(&query))
                && self.selected_category.as_ref()
                    .map(|category| bookmark.category.eq_ignore_ascii_case(category))
                    .unwrap_or(true)
        }).collect();

        self.visible_bookmark_ids = filtered.iter().map(|bookmark| bookmark.id.clone()).collect();
        let entries = filtered.iter().map(|bookmark| {
            let star = if bookmark.is_favorite { " ★" } else { "" };
            let prefix = if bookmark.deleted { "🗑 " } else { "" };
            format!("{prefix}{}{star}  —  {}", bookmark.title, bookmark.url)
        }).collect::<Vec<_>>();
        let _ = ui.set_data_list_items(ids.bookmarks, &entries);

        self.category_items = self.state.categories();
        let _ = ui.set_data_list_items(ids.categories, &self.category_items);

        self.session_order = self.sessions.iter().map(|session| session.id.clone()).collect();
        let session_lines = self.sessions.iter().map(|session| {
            let active = if self.active_session_id.as_deref() == Some(&session.id) { "● " } else { "  " };
            format!("{active}{}", session.title)
        }).collect::<Vec<_>>();
        let _ = ui.set_data_list_items(ids.sessions, &session_lines);

        self.media_order = self.media_items.iter()
            .filter(|item| self.media_filter == "Tất cả" || item.kind.as_str() == self.media_filter)
            .map(|item| item.id.clone())
            .collect();
        let media_lines = self.media_order.iter().filter_map(|id| {
            self.media_items.iter().find(|item| &item.id == id)
        }).map(|item| {
            let state = if item.too_large {
                format!("quá 100 MiB · {}", format_bytes(item.size))
            } else {
                format!("{} · {}", item.kind.as_str(), format_bytes(item.size))
            };
            format!("{}  —  {state}", item.name)
        }).collect::<Vec<_>>();
        let _ = ui.set_data_list_items(ids.magic_results, &media_lines);

        let _ = ui.set_text(ids.status, &self.last_status);
        let _ = ui.set_text(ids.diagnostics, &self.system_diagnostics());
    }

    fn select_bookmark_row(&mut self, ui: &mut Ui<impl Backend>, index: Option<usize>) {
        let Some(index) = index else { return };
        let Some(id) = self.visible_bookmark_ids.get(index).cloned() else { return };
        self.selected_bookmark_id = Some(id.clone());
        self.editing_bookmark = false;
        let Some(bookmark) = self.state.bookmark(&id).cloned() else { return };
        let Some(ids) = self.ui else { return };
        let _ = ui.set_text(ids.url, &bookmark.url);
        let _ = ui.set_text(ids.title, &bookmark.title);
        let _ = ui.set_text(ids.category, &bookmark.category);
        let _ = ui.set_text(ids.icon_url, bookmark.icon_url.as_deref().unwrap_or(""));
    }

    fn open_selected_for_edit(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(bookmark) = self.current_bookmark().cloned() else {
            self.set_status(ui, "Hãy chọn một bookmark trước.");
            return;
        };
        if bookmark.deleted {
            self.set_status(ui, "Không thể chỉnh sửa bookmark trong thùng rác.");
            return;
        }
        let Some(ids) = self.ui else { return };
        let _ = ui.set_text(ids.url, &bookmark.url);
        let _ = ui.set_text(ids.title, &bookmark.title);
        let _ = ui.set_text(ids.category, &bookmark.category);
        let _ = ui.set_text(ids.icon_url, bookmark.icon_url.as_deref().unwrap_or(""));
        self.editing_bookmark = true;
        self.set_status(ui, "Đang sửa bookmark. Nhấn Lưu thay đổi để hoàn tất.");
    }

    fn save_bookmark(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(ids) = self.ui else { return };
        let raw_url = ui.text(ids.url).unwrap_or("").trim().to_owned();
        let title = ui.text(ids.title).unwrap_or("").trim().to_owned();
        let category = ui.text(ids.category).unwrap_or("").trim().to_owned();
        let icon_url = ui.text(ids.icon_url).unwrap_or("").trim().to_owned();

        let url = match normalize_browser_url(&raw_url) {
            Ok(url) => url.to_string(),
            Err(error) => {
                self.set_status(ui, format!("URL không hợp lệ hoặc bị chặn: {error}"));
                return;
            }
        };
        let host_title = url::Url::parse(&url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_owned))
            .unwrap_or_else(|| url.clone());
        let title = if title.is_empty() { host_title } else { title };

        if self.editing_bookmark {
            let Some(id) = self.selected_bookmark_id.clone() else {
                self.set_status(ui, "Không tìm thấy bookmark đang sửa.");
                return;
            };
            if let Some(bookmark) = self.state.bookmark_mut(&id) {
                bookmark.url = url;
                bookmark.title = title;
                bookmark.category = if category.is_empty() { "Uncategorized".to_owned() } else { category };
                bookmark.icon_url = if icon_url.is_empty() { None } else { Some(icon_url) };
                bookmark.updated_at = Utc::now().to_rfc3339();
            }
        } else {
            let mut bookmark = Bookmark::default();
            bookmark.url = url;
            bookmark.title = title;
            bookmark.category = if category.is_empty() { "Uncategorized".to_owned() } else { category };
            bookmark.icon_url = if icon_url.is_empty() { None } else { Some(icon_url) };
            self.selected_bookmark_id = Some(bookmark.id.clone());
            self.state.bookmarks.push(bookmark);
        }

        self.editing_bookmark = false;
        self.persist(ui);
        self.refresh_lists(ui);
        self.set_status(ui, "Đã lưu bookmark.");
    }

    fn toggle_selected_favorite(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(id) = self.selected_bookmark_id.clone() else {
            self.set_status(ui, "Chưa chọn bookmark.");
            return;
        };
        if self.state.bookmark(&id).is_some_and(|bookmark| bookmark.deleted) {
            self.set_status(ui, "Không thể đổi yêu thích trong thùng rác.");
            return;
        }
        let Some(bookmark) = self.state.bookmark_mut(&id) else { return };
        bookmark.is_favorite = !bookmark.is_favorite;
        bookmark.updated_at = Utc::now().to_rfc3339();
        let is_favorite = bookmark.is_favorite;
        self.persist(ui);
        self.refresh_lists(ui);
        self.set_status(ui, if is_favorite { "Đã thêm vào Yêu thích." } else { "Đã bỏ khỏi Yêu thích." });
    }

    fn request_confirmation(&mut self, ui: &mut Ui<impl Backend>, title: &str, message: &str, action: ConfirmAction) {
        match ui.show_confirm_dialog(title, message) {
            Ok(token) => self.pending_confirmation = Some((token, action)),
            Err(error) => self.set_status(ui, format!("Không mở được hộp xác nhận: {error}")),
        }
    }

    fn delete_selected(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(is_deleted) = self.current_bookmark().map(|bookmark| bookmark.deleted) else {
            self.set_status(ui, "Chưa chọn bookmark.");
            return;
        };
        if is_deleted {
            self.request_confirmation(ui, "Xóa vĩnh viễn?", "Bookmark đã nằm trong thùng rác. Không thể khôi phục sau thao tác này.", ConfirmAction::PermanentDelete);
        } else {
            self.request_confirmation(ui, "Chuyển vào thùng rác?", "Bạn có thể khôi phục bookmark này sau.", ConfirmAction::SoftDelete);
        }
    }

    fn execute_confirmation(&mut self, ui: &mut Ui<impl Backend>, action: ConfirmAction) {
        match action {
            ConfirmAction::SoftDelete => {
                if let Some(id) = self.selected_bookmark_id.as_deref() {
                    if let Some(bookmark) = self.state.bookmark_mut(id) {
                        bookmark.deleted = true;
                        bookmark.updated_at = Utc::now().to_rfc3339();
                    }
                }
                self.set_status(ui, "Đã chuyển bookmark vào thùng rác.");
            }
            ConfirmAction::PermanentDelete => {
                if let Some(id) = self.selected_bookmark_id.clone() {
                    self.state.bookmarks.retain(|bookmark| bookmark.id != id);
                    self.selected_bookmark_id = None;
                }
                self.set_status(ui, "Đã xóa bookmark vĩnh viễn.");
            }
            ConfirmAction::EmptyTrash => {
                self.state.bookmarks.retain(|bookmark| !bookmark.deleted);
                self.selected_bookmark_id = None;
                self.set_status(ui, "Đã dọn sạch thùng rác.");
            }
        }
        self.persist(ui);
        self.refresh_lists(ui);
    }

    fn restore_selected(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(id) = self.selected_bookmark_id.as_deref() else {
            self.set_status(ui, "Chưa chọn bookmark trong thùng rác.");
            return;
        };
        let Some(bookmark) = self.state.bookmark_mut(id) else { return };
        bookmark.deleted = false;
        bookmark.updated_at = Utc::now().to_rfc3339();
        self.persist(ui);
        self.refresh_lists(ui);
        self.set_status(ui, "Đã khôi phục bookmark.");
    }

    fn open_selected_bookmark(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>) {
        let Some(bookmark) = self.current_bookmark().cloned() else {
            self.set_status(ui, "Chưa chọn bookmark.");
            return;
        };
        if bookmark.deleted {
            self.set_status(ui, "Hãy khôi phục bookmark trước khi mở.");
            return;
        }
        self.open_url(ui, &bookmark.url, Some(bookmark.id), false);
    }

    fn open_url(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>, raw_url: &str, bookmark_id: Option<String>, clone_tab: bool) {
        let normalized = match normalize_browser_url(raw_url) {
            Ok(url) => url.to_string(),
            Err(error) => {
                self.set_status(ui, format!("URL không an toàn hoặc không hợp lệ: {error}"));
                return;
            }
        };
        let Some(ids) = self.ui else { return };

        if clone_tab {
            if let Some(active_id) = self.active_session_id.clone() {
                if let Some(session) = self.sessions.iter().find(|session| session.id == active_id) {
                    let clone_url = session.url.clone();
                    let clone_bookmark = session.bookmark_id.clone();
                    self.open_url(ui, &clone_url, clone_bookmark, false);
                    return;
                }
            }
        }

        let options = WebViewOptions::new()
            .allow_navigation("https://")
            .allow_navigation("http://")
            .devtools(false);
        let view_id = match ui.create_webview(options) {
            Ok(view_id) => view_id,
            Err(error) => {
                self.set_status(ui, format!("Không khởi tạo được WebView: {error}"));
                return;
            }
        };
        if let Err(error) = ui.attach(ids.browser_stage, view_id) {
            self.set_status(ui, format!("Không gắn được WebView vào giao diện: {error}"));
            let _ = ui.remove(view_id);
            return;
        }
        let _ = ui.set_flex_grow(view_id, 1.0);
        for session in &self.sessions {
            let _ = ui.hide(session.view_id);
        }

        let session = BrowserSession::new(normalized.clone(), bookmark_id, view_id);
        self.active_session_id = Some(session.id.clone());
        self.sessions.push(session);
        let _ = ui.show(view_id);
        let _ = ui.set_text(ids.browser_address, &normalized);
        self.show_page(ui, Page::Browser);

        match ui.webview_load_url(view_id, &normalized) {
            Ok(()) => self.set_status(ui, format!("Đang mở {normalized}")),
            Err(error) => self.set_status(ui, format!("Không thể mở trang: {error}")),
        }
        self.refresh_lists(ui);
    }

    fn switch_session(&mut self, ui: &mut Ui<impl Backend>, index: Option<usize>) {
        let Some(index) = index else { return };
        let Some(session_id) = self.session_order.get(index).cloned() else { return };
        self.activate_session(ui, &session_id);
    }

    fn activate_session(&mut self, ui: &mut Ui<impl Backend>, id: &str) {
        let Some(ids) = self.ui else { return };
        let Some(target) = self.sessions.iter().find(|session| session.id == id) else { return };
        let target_url = target.url.clone();
        for session in &self.sessions {
            let _ = ui.set_visible(session.view_id, session.id == id);
        }
        self.active_session_id = Some(id.to_owned());
        let _ = ui.set_text(ids.browser_address, &target_url);
        self.show_page(ui, Page::Browser);
        self.refresh_lists(ui);
    }

    fn clone_active_session(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>) {
        let Some(active_id) = self.active_session_id.clone() else {
            self.set_status(ui, "Chưa có tab để nhân bản.");
            return;
        };
        let Some(session) = self.sessions.iter().find(|session| session.id == active_id) else {
            self.set_status(ui, "Không tìm thấy phiên trình duyệt.");
            return;
        };
        let url = session.url.clone();
        let bookmark_id = session.bookmark_id.clone();
        self.open_url(ui, &url, bookmark_id, false);
    }

    fn close_active_session(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(id) = self.active_session_id.clone() else {
            self.set_status(ui, "Không có tab trình duyệt đang mở.");
            return;
        };
        if let Some(position) = self.sessions.iter().position(|session| session.id == id) {
            let session = self.sessions.remove(position);
            let _ = ui.remove(session.view_id);
        }
        self.active_session_id = self.sessions.last().map(|session| session.id.clone());
        if let Some(next_id) = self.active_session_id.clone() {
            self.activate_session(ui, &next_id);
        } else {
            self.show_page(ui, Page::Home);
        }
        self.refresh_lists(ui);
    }

    fn browser_action(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>, action: &str) {
        let Some(ids) = self.ui else { return };
        let Some(session_id) = self.active_session_id.clone() else {
            self.set_status(ui, "Chưa có tab trình duyệt.");
            return;
        };
        let Some(session) = self.sessions.iter().find(|session| session.id == session_id) else { return };
        let view = session.view_id;
        let result = match action {
            "back" => ui.webview_go_back(view),
            "forward" => ui.webview_go_forward(view),
            "reload" => ui.webview_reload(view),
            "stop" => ui.webview_stop(view),
            "home" => {
                self.show_page(ui, Page::Home);
                return;
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.set_status(ui, format!("Lệnh trình duyệt không thực hiện được: {error}"));
        } else if action != "zoom_reset" {
            self.set_status(ui, "Đã gửi lệnh cho trình duyệt.");
        }
        let _ = ids;
    }

    fn set_browser_zoom(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>, zoom: u8) {
        self.state.settings.browser_zoom = zoom.clamp(50, 200);
        if let Some(id) = self.active_session_id.as_deref() {
            if let Some(session) = self.sessions.iter().find(|session| session.id == id) {
                let script = format!(
                    "document.documentElement.style.zoom = '{}%';",
                    self.state.settings.browser_zoom
                );
                let _ = ui.webview_evaluate_script(session.view_id, &script);
            }
        }
        self.persist(ui);
        if let Some(ids) = self.ui {
            let _ = ui.set_value(ids.browser_zoom, self.state.settings.browser_zoom as i32);
        }
        self.set_status(ui, format!("Zoom giao diện trang: {}% (CSS; không thay đổi mức zoom của engine).", self.state.settings.browser_zoom));
    }

    fn set_mini_mode(&mut self, ui: &mut Ui<impl Backend>, enabled: bool) {
        let Some(ids) = self.ui else { return };
        self.compact_mode = enabled;
        let options = if enabled {
            WindowOptions {
                stacking: Stacking::AlwaysOnTop,
                ..WindowOptions::default()
            }
        } else {
            WindowOptions::default()
        };
        match ui.set_window_options(ids.window, options) {
            Ok(()) => {}
            Err(error) => self.set_status(ui, format!("Không hỗ trợ Always-on-top trên nền tảng này: {error}")),
        }
        if enabled {
            let _ = ui.set_size(ids.window, 435, 295);
            self.show_page(ui, Page::Browser);
            let _ = ui.set_visible(ids.header, false);
        } else {
            let _ = ui.set_size(ids.window, 1280, 800);
            let _ = ui.set_visible(ids.header, true);
            self.show_page(ui, if self.active_session_id.is_some() { Page::Browser } else { Page::Home });
        }
        let _ = ui.set_text(ids.nav_mini, if enabled { "Thoát Mini" } else { "Mini" });
    }

    fn rename_selected_category(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(ids) = self.ui else { return };
        let Some(index) = self.selected_category_index else {
            self.set_status(ui, "Chọn danh mục trong Thư viện trước.");
            return;
        };
        let Some(old) = self.category_items.get(index).cloned() else { return };
        let new_name = ui.text(ids.category_name).unwrap_or("").trim().to_owned();
        if new_name.is_empty() {
            self.set_status(ui, "Tên danh mục không được để trống.");
            return;
        }
        for bookmark in &mut self.state.bookmarks {
            if bookmark.category.eq_ignore_ascii_case(&old) {
                bookmark.category = new_name.clone();
                bookmark.updated_at = Utc::now().to_rfc3339();
            }
        }
        self.selected_category = Some(new_name.clone());
        self.persist(ui);
        self.refresh_lists(ui);
        self.set_status(ui, format!("Đã đổi tên danh mục thành {new_name}."));
    }

    fn remove_selected_category(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(index) = self.selected_category_index else {
            self.set_status(ui, "Chọn danh mục cần bỏ trước.");
            return;
        };
        let Some(category) = self.category_items.get(index).cloned() else { return };
        for bookmark in &mut self.state.bookmarks {
            if bookmark.category.eq_ignore_ascii_case(&category) {
                bookmark.category = "Uncategorized".to_owned();
            }
        }
        self.selected_category = None;
        self.selected_category_index = None;
        self.persist(ui);
        self.refresh_lists(ui);
        self.set_status(ui, format!("Đã chuyển bookmark trong {category} về Uncategorized."));
    }

    fn select_media(&mut self, index: Option<usize>) {
        let Some(index) = index else { return };
        self.selected_media_id = self.media_order.get(index).cloned();
    }

    fn selected_media(&self) -> Option<&MediaItem> {
        self.selected_media_id.as_deref()
            .and_then(|id| self.media_items.iter().find(|item| item.id == id))
    }

    fn scan_magic(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(ids) = self.ui else { return };
        let input = ui.text(ids.magic_url).unwrap_or("").trim().to_owned();
        if input.is_empty() {
            self.set_status(ui, "Nhập URL trang web hoặc URL media cần quét.");
            return;
        }
        self.media_items.clear();
        self.selected_media_id = None;
        self.set_status(ui, "Đang kiểm tra URL, quét HTML và tải media an toàn...");
        match scan_page(&input) {
            Ok(items) => {
                let count = items.len();
                self.media_items = items;
                self.refresh_lists(ui);
                self.set_status(ui, format!("Magic Downloader: tìm thấy {count} mục media. Tệp lớn hơn 100 MiB chỉ hiển thị liên kết."));
            }
            Err(error) => {
                self.refresh_lists(ui);
                self.set_status(ui, format!("Quét media thất bại: {error}"));
            }
        }
    }

    fn copy_selected_media(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(item) = self.selected_media().cloned() else {
            self.set_status(ui, "Chọn một media đã tải trước.");
            return;
        };
        match copy_image_to_clipboard(&item) {
            Ok(()) => self.set_status(ui, format!("Đã sao chép ảnh {} vào clipboard.", item.name)),
            Err(error) => self.set_status(ui, format!("Không thể sao chép media: {error}")),
        }
    }

    fn save_selected_media(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(item) = self.selected_media().cloned() else {
            self.set_status(ui, "Chọn một media đã tải trước.");
            return;
        };
        match save_media_as(&item) {
            Ok(Some(path)) => self.set_status(ui, format!("Đã lưu tệp vào {}.", path.display())),
            Ok(None) => self.set_status(ui, "Đã hủy lưu tệp."),
            Err(error) => self.set_status(ui, format!("Không thể lưu media: {error}")),
        }
    }

    fn export_backup(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(ids) = self.ui else { return };
        let password = Zeroizing::new(ui.text(ids.backup_password).unwrap_or("").to_owned());
        if password.chars().count() < 12 {
            self.set_status(ui, "Mật khẩu backup cần ít nhất 12 ký tự.");
            return;
        }
        if self.vault.is_none() {
            self.set_status(ui, "Vault chưa sẵn sàng nên không thể sao lưu.");
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("favo-backup.favobak")
            .add_filter("Favo encrypted backup", &["favobak"])
            .save_file()
        else {
            self.set_status(ui, "Đã hủy sao lưu.");
            return;
        };
        let result = {
            let vault = self.vault.as_ref().expect("checked above");
            export_portable(vault, &path, password.as_str())
        };
        match result {
            Ok(()) => self.set_status(ui, format!("Đã tạo bản sao lưu mã hóa: {}.", path.display())),
            Err(error) => self.set_status(ui, format!("Sao lưu thất bại: {error}")),
        }
    }

    fn import_backup(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(ids) = self.ui else { return };
        let password = Zeroizing::new(ui.text(ids.backup_password).unwrap_or("").to_owned());
        if password.chars().count() < 12 {
            self.set_status(ui, "Nhập đúng mật khẩu backup (ít nhất 12 ký tự).");
            return;
        }
        if self.vault.is_none() {
            self.set_status(ui, "Vault chưa sẵn sàng nên không thể khôi phục.");
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Favo encrypted backup", &["favobak"])
            .pick_file()
        else {
            self.set_status(ui, "Đã hủy khôi phục.");
            return;
        };
        let result = {
            let vault = self.vault.as_ref().expect("checked above");
            import_portable(vault, &path, password.as_str())
        };
        match result {
            Ok(state) => {
                self.state = state;
                self.selected_bookmark_id = None;
                self.refresh_lists(ui);
                self.set_status(ui, "Đã khôi phục backup. Dữ liệu được mã hóa lại bằng khóa hệ điều hành hiện tại.");
            }
            Err(error) => self.set_status(ui, format!("Khôi phục thất bại: {error}")),
        }
    }

    fn open_fonts_folder(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(vault) = self.vault.as_ref() else {
            self.set_status(ui, "Chưa khởi tạo được thư mục font.");
            return;
        };
        let path = vault.fonts_dir();
        if let Err(error) = fs::create_dir_all(&path) {
            self.set_status(ui, format!("Không tạo được thư mục font: {error}"));
            return;
        }
        match open_folder(&path) {
            Ok(()) => self.set_status(ui, format!("Đã mở thư mục font: {}.", path.display())),
            Err(error) => self.set_status(ui, format!("Không mở được thư mục font: {error}")),
        }
    }

    fn choose_background(&mut self, ui: &mut Ui<impl Backend>) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp"])
            .pick_file()
        else {
            self.set_status(ui, "Đã hủy chọn hình nền.");
            return;
        };
        match fs::metadata(&path) {
            Ok(meta) if meta.len() <= 20 * 1024 * 1024 => match fs::read(&path) {
                Ok(bytes) => {
                    self.state.settings.background_b64 = Some(BASE64.encode(bytes));
                    self.persist(ui);
                    self.set_status(ui, "Đã lưu hình nền trong vault mã hóa.");
                }
                Err(error) => self.set_status(ui, format!("Không đọc được hình nền: {error}")),
            },
            Ok(_) => self.set_status(ui, "Hình nền vượt giới hạn 20 MiB."),
            Err(error) => self.set_status(ui, format!("Không đọc được thông tin tệp: {error}")),
        }
    }

    fn system_diagnostics(&self) -> String {
        let vault_text = if self.vault.is_some() { "Vault: sẵn sàng (mã hóa)" } else { "Vault: chưa sẵn sàng (đang fail-closed)" };
        let location = self.vault.as_ref()
            .map(|vault| vault.path().display().to_string())
            .unwrap_or_else(|| "không có".to_owned());
        format!(
            "{vault_text}\nĐường dẫn vault: {location}\nBookmark: {}\nYêu thích: {}\nThùng rác: {}\nPhiên trình duyệt: {}\nMedia hiện tại: {}\nDi trú bookmark: {}\nDi trú icon: {}\nFont đã sao chép: {}\nGiới hạn tải mỗi media: 100 MiB\n",
            self.state.bookmarks.len(),
            self.state.bookmarks.iter().filter(|b| b.is_favorite && !b.deleted).count(),
            self.state.bookmarks.iter().filter(|b| b.deleted).count(),
            self.sessions.len(),
            self.media_items.len(),
            self.migration.imported_bookmarks,
            self.migration.imported_icons,
            self.migration.copied_fonts,
        )
    }

    fn handle_file_drop(&mut self, ui: &mut Ui<impl Backend>, paths: Vec<String>) {
        for dropped_path in paths {
            let path = PathBuf::from(dropped_path);
            if !path.is_file() {
                continue;
            }
            let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(ext.as_str(), "url" | "txt" | "webloc") {
                continue;
            }
            if let Ok(text) = fs::read_to_string(&path) {
                let dropped_url = text.lines().find_map(|line| {
                    let value = line.trim();
                    let value = value.strip_prefix("URL=").unwrap_or(value);
                    let value = value
                        .strip_prefix("<string>")
                        .and_then(|inner| inner.strip_suffix("</string>"))
                        .unwrap_or(value);
                    if value.starts_with("https://") || value.starts_with("http://") {
                        Some(value.to_owned())
                    } else {
                        None
                    }
                });
                if let Some(url) = dropped_url {
                    if let Some(ids) = self.ui {
                        let _ = ui.set_text(ids.magic_url, &url);
                    }
                    self.show_page(ui, Page::Magic);
                    self.scan_magic(ui);
                    return;
                }
            }
        }
        self.set_status(ui, "Chỉ nhận tệp .url hoặc .txt chứa liên kết HTTP/HTTPS khi kéo thả.");
    }

    fn handle_click(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>, widget_id: WidgetId) -> GuiResult<AppFlow> {
        let Some(ids) = self.ui else { return Ok(AppFlow::Continue) };

        if widget_id == ids.nav_home {
            self.selected_category = None;
            self.show_page(ui, Page::Home);
        } else if widget_id == ids.nav_favorites {
            self.show_page(ui, Page::Favorites);
        } else if widget_id == ids.nav_trash {
            self.show_page(ui, Page::Trash);
        } else if widget_id == ids.nav_library {
            self.show_page(ui, Page::Library);
        } else if widget_id == ids.nav_browser {
            self.show_page(ui, Page::Browser);
        } else if widget_id == ids.nav_magic {
            self.show_page(ui, Page::Magic);
        } else if widget_id == ids.nav_settings {
            self.show_page(ui, Page::Settings);
        } else if widget_id == ids.nav_system {
            self.show_page(ui, Page::System);
        } else if widget_id == ids.nav_mini || widget_id == ids.mini_exit {
            self.set_mini_mode(ui, !self.compact_mode);
        } else if widget_id == ids.nav_quit {
            self.persist(ui);
            return Ok(AppFlow::Exit);
        } else if widget_id == ids.save_bookmark {
            self.save_bookmark(ui);
        } else if widget_id == ids.edit_bookmark {
            self.open_selected_for_edit(ui);
        } else if widget_id == ids.open_bookmark {
            self.open_selected_bookmark(ui);
        } else if widget_id == ids.toggle_favorite {
            self.toggle_selected_favorite(ui);
        } else if widget_id == ids.delete_bookmark {
            self.delete_selected(ui);
        } else if widget_id == ids.restore_bookmark {
            self.restore_selected(ui);
        } else if widget_id == ids.purge_bookmark {
            self.request_confirmation(ui, "Xóa vĩnh viễn?", "Không thể khôi phục bookmark đã xóa.", ConfirmAction::PermanentDelete);
        } else if widget_id == ids.empty_trash {
            self.request_confirmation(ui, "Dọn sạch thùng rác?", "Tất cả bookmark trong thùng rác sẽ bị xóa vĩnh viễn.", ConfirmAction::EmptyTrash);
        } else if widget_id == ids.rename_category {
            self.rename_selected_category(ui);
        } else if widget_id == ids.remove_category {
            self.remove_selected_category(ui);
        } else if widget_id == ids.browser_go {
            let url = ui.text(ids.browser_address).unwrap_or("").to_owned();
            self.open_url(ui, &url, None, false);
        } else if widget_id == ids.browser_back {
            self.browser_action(ui, "back");
        } else if widget_id == ids.browser_forward {
            self.browser_action(ui, "forward");
        } else if widget_id == ids.browser_reload {
            self.browser_action(ui, "reload");
        } else if widget_id == ids.browser_home {
            self.browser_action(ui, "home");
        } else if widget_id == ids.browser_zoom_reset {
            self.set_browser_zoom(ui, 100);
        } else if widget_id == ids.close_session {
            self.close_active_session(ui);
        } else if widget_id == ids.clone_session {
            self.clone_active_session(ui);
        } else if widget_id == ids.magic_scan {
            self.scan_magic(ui);
        } else if widget_id == ids.magic_copy {
            self.copy_selected_media(ui);
        } else if widget_id == ids.magic_save {
            self.save_selected_media(ui);
        } else if widget_id == ids.magic_open_link {
            let item = self.selected_media().cloned();
            if let Some(item) = item {
                if let Ok(url) = normalize_http_url(&item.url) {
                    let _ = webbrowser::open(url.as_str());
                }
            }
        } else if widget_id == ids.background_upload {
            self.choose_background(ui);
        } else if widget_id == ids.background_remove {
            self.state.settings.background_b64 = None;
            self.persist(ui);
            self.set_status(ui, "Đã xóa hình nền.");
        } else if widget_id == ids.clear_temp {
            match clear_temp_dir() {
                Ok(()) => self.set_status(ui, "Đã xóa các tệp tạm của Magic Downloader."),
                Err(error) => self.set_status(ui, format!("Không dọn được tệp tạm: {error}")),
            }
        } else if widget_id == ids.backup_export {
            self.export_backup(ui);
        } else if widget_id == ids.backup_import {
            self.import_backup(ui);
        } else if widget_id == ids.open_fonts {
            self.open_fonts_folder(ui);
        }

        Ok(AppFlow::Continue)
    }

    fn handle_selection(&mut self, ui: &mut Ui<impl Backend>, widget_id: WidgetId, index: Option<usize>) {
        let Some(ids) = self.ui else { return };
        if widget_id == ids.bookmarks {
            self.select_bookmark_row(ui, index);
        } else if widget_id == ids.categories {
            self.selected_category_index = index;
            if let Some(index) = index {
                self.selected_category = self.category_items.get(index).cloned();
                if let (Some(category), Some(ids)) = (self.selected_category.clone(), self.ui) {
                    let _ = ui.set_text(ids.category_name, &category);
                }
            }
        } else if widget_id == ids.sessions {
            self.switch_session(ui, index);
        } else if widget_id == ids.magic_results {
            self.select_media(index);
        }
    }

    fn update_setting(&mut self, ui: &mut Ui<impl Backend>, widget_id: WidgetId, selected: &str) {
        let Some(ids) = self.ui else { return };
        if widget_id == ids.theme {
            self.state.settings.theme = if selected == "Sáng" || selected == "Light" { "light" } else { "dark" }.to_owned();
            self.persist(ui);
        } else if widget_id == ids.language {
            self.state.settings.language = if selected == "English" { "en" } else { "vi" }.to_owned();
            self.persist(ui);
        } else if widget_id == ids.font {
            self.state.settings.font_family = selected.to_owned();
            self.persist(ui);
        } else if widget_id == ids.magic_filter {
            self.media_filter = selected.to_owned();
            self.refresh_lists(ui);
        }
    }

    fn update_slider(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>, widget_id: WidgetId, value: i32) {
        let Some(ids) = self.ui else { return };
        if widget_id == ids.grid_columns {
            self.state.settings.grid_columns = value.clamp(4, 18) as u8;
            self.persist(ui);
        } else if widget_id == ids.background_opacity {
            self.state.settings.background_opacity = value.clamp(0, 100) as u8;
            self.persist(ui);
        } else if widget_id == ids.browser_zoom {
            self.set_browser_zoom(ui, value.clamp(50, 200) as u8);
        }
    }

    fn apply_zoom_to_loaded_view(&mut self, ui: &mut Ui<impl Backend + native_gui::WebViewBackend>, view_id: WidgetId) {
        let zoom = self.state.settings.browser_zoom;
        let script = format!("document.documentElement.style.zoom = '{}%';", zoom);
        let _ = ui.webview_evaluate_script(view_id, &script);
    }
}

impl<B: Backend + native_gui::WebViewBackend> App<B> for FavoApp {
    fn build(&mut self, ui: &mut Ui<B>) -> GuiResult<WidgetId> {
        let window = ui.create(WidgetKind::Window, Some("Favo — Rust Native"))?;
        ui.set_size(window, 1280, 800)?;
        ui.set_min_size(window, 435, 295)?;

        let root = ui.create(WidgetKind::Container, None)?;
        ui.set_container_direction(root, ContainerDirection::Vertical)?;
        ui.set_container_gap(root, 8)?;
        ui.set_container_padding(root, 10)?;
        ui.set_flex_grow(root, 1.0)?;
        ui.attach(window, root)?;

        let header = ui.create(WidgetKind::Container, None)?;
        ui.set_container_direction(header, ContainerDirection::Horizontal)?;
        ui.set_container_gap(header, 4)?;
        ui.attach(root, header)?;

        let nav_home = button(ui, header, "Tất cả")?;
        let nav_favorites = button(ui, header, "Yêu thích")?;
        let nav_trash = button(ui, header, "Thùng rác")?;
        let nav_library = button(ui, header, "Thư viện")?;
        let nav_browser = button(ui, header, "Trình duyệt")?;
        let nav_magic = button(ui, header, "Magic Downloader")?;
        let nav_settings = button(ui, header, "Cài đặt")?;
        let nav_system = button(ui, header, "Hệ thống")?;
        let nav_mini = button(ui, header, "Mini")?;
        let nav_quit = button(ui, header, "Thoát")?;

        let dashboard = column(ui, root)?;
        let search_row = row(ui, dashboard)?;
        let search = text_input(ui, search_row, "Tìm bookmark theo tên, URL, danh mục...")?;
        ui.set_flex_grow(search, 1.0)?;
        let bookmarks = ui.create(WidgetKind::DataList, None)?;
        ui.set_min_size(bookmarks, 0, 280)?;
        ui.set_flex_grow(bookmarks, 1.0)?;
        ui.attach(dashboard, bookmarks)?;

        let editor_row_1 = row(ui, dashboard)?;
        let url = text_input(ui, editor_row_1, "URL (https://...)")?;
        ui.set_flex_grow(url, 3.0)?;
        let title = text_input(ui, editor_row_1, "Tiêu đề")?;
        ui.set_flex_grow(title, 2.0)?;

        let editor_row_2 = row(ui, dashboard)?;
        let category = text_input(ui, editor_row_2, "Danh mục")?;
        ui.set_flex_grow(category, 1.0)?;
        let icon_url = text_input(ui, editor_row_2, "URL icon (tùy chọn)")?;
        ui.set_flex_grow(icon_url, 1.0)?;

        let editor_row_3 = row(ui, dashboard)?;
        let save_bookmark = button(ui, editor_row_3, "Lưu / Cập nhật")?;
        let edit_bookmark = button(ui, editor_row_3, "Sửa")?;
        let open_bookmark = button(ui, editor_row_3, "Mở")?;
        let toggle_favorite = button(ui, editor_row_3, "★ Yêu thích")?;
        let delete_bookmark = button(ui, editor_row_3, "Thùng rác / Xóa")?;
        let restore_bookmark = button(ui, editor_row_3, "Khôi phục")?;
        let purge_bookmark = button(ui, editor_row_3, "Xóa vĩnh viễn")?;
        let empty_trash = button(ui, editor_row_3, "Dọn thùng rác")?;

        let library = column(ui, root)?;
        let library_label = label(ui, library, "Danh mục bookmark — chọn mục để lọc danh sách Tất cả")?;
        let categories = ui.create(WidgetKind::DataList, None)?;
        ui.set_min_size(categories, 0, 280)?;
        ui.set_flex_grow(categories, 1.0)?;
        ui.attach(library, categories)?;
        let category_editor = row(ui, library)?;
        let category_name = text_input(ui, category_editor, "Tên danh mục")?;
        ui.set_flex_grow(category_name, 1.0)?;
        let rename_category = button(ui, category_editor, "Đổi tên danh mục")?;
        let remove_category = button(ui, category_editor, "Bỏ danh mục")?;

        let browser = column(ui, root)?;
        let browser_toolbar = row(ui, browser)?;
        let browser_back = button(ui, browser_toolbar, "←")?;
        let browser_forward = button(ui, browser_toolbar, "→")?;
        let browser_reload = button(ui, browser_toolbar, "Tải lại")?;
        let browser_home = button(ui, browser_toolbar, "Trang chủ")?;
        let browser_address = text_input(ui, browser_toolbar, "Nhập URL HTTP/HTTPS...")?;
        ui.set_flex_grow(browser_address, 1.0)?;
        let browser_go = button(ui, browser_toolbar, "Đi")?;
        let browser_zoom = ui.create(WidgetKind::Slider, None)?;
        ui.set_range(browser_zoom, 50, 200)?;
        ui.set_step(browser_zoom, 5)?;
        ui.set_value(browser_zoom, self.state.settings.browser_zoom as i32)?;
        ui.set_min_size(browser_zoom, 120, 24)?;
        ui.attach(browser_toolbar, browser_zoom)?;
        let browser_zoom_reset = button(ui, browser_toolbar, "100%")?;
        let browser_tabs = row(ui, browser)?;
        let sessions = ui.create(WidgetKind::DataList, None)?;
        ui.set_min_size(sessions, 0, 64)?;
        ui.set_flex_grow(sessions, 1.0)?;
        ui.attach(browser_tabs, sessions)?;
        let close_session = button(ui, browser_tabs, "Đóng tab")?;
        let clone_session = button(ui, browser_tabs, "Nhân bản tab")?;
        let mini_exit = button(ui, browser_tabs, "Thoát Mini")?;
        let browser_message = label(ui, browser, "WebView native dùng WebView2 / WKWebView / WebKitGTK.")?;
        let browser_stage = column(ui, browser)?;
        ui.set_flex_grow(browser_stage, 1.0)?;
        ui.set_min_size(browser_stage, 0, 380)?;
        ui.attach(browser, browser_stage)?;
        ui.set_flex_grow(browser, 1.0)?;

        let magic = column(ui, root)?;
        let magic_info = label(ui, magic, "Quét ảnh / video / audio / Open Graph / Twitter Cards. Mỗi tệp tối đa 100 MiB; tối đa 30 kết quả.")?;
        let magic_toolbar = row(ui, magic)?;
        let magic_url = text_input(ui, magic_toolbar, "URL trang hoặc URL media trực tiếp")?;
        ui.set_flex_grow(magic_url, 1.0)?;
        let magic_scan = button(ui, magic_toolbar, "Quét / Tải")?;
        let magic_filter = ui.create_combo_box(&["Tất cả", "Image", "Video", "Audio"])?;
        ui.attach(magic_toolbar, magic_filter)?;
        let magic_results = ui.create(WidgetKind::DataList, None)?;
        ui.set_min_size(magic_results, 0, 250)?;
        ui.set_flex_grow(magic_results, 1.0)?;
        ui.attach(magic, magic_results)?;
        let magic_actions = row(ui, magic)?;
        let magic_copy = button(ui, magic_actions, "Copy ảnh")?;
        let magic_save = button(ui, magic_actions, "Lưu tệp...")?;
        let magic_open_link = button(ui, magic_actions, "Mở link ngoài")?;

        let settings = column(ui, root)?;
        let theme_label = label(ui, settings, "Giao diện")?;
        let theme = ui.create_combo_box(&["Tối", "Sáng"])?;
        ui.set_selected_index(theme, if self.state.settings.theme == "light" { 1 } else { 0 })?;
        ui.attach(settings, theme)?;
        let language_label = label(ui, settings, "Ngôn ngữ")?;
        let language = ui.create_combo_box(&["Tiếng Việt", "English"])?;
        ui.set_selected_index(language, if self.state.settings.language == "en" { 1 } else { 0 })?;
        ui.attach(settings, language)?;
        let font_label = label(ui, settings, "Phông chữ (ưu tiên system font có sẵn trên máy)")?;
        let font = ui.create_combo_box(&[
            "system-ui", "Segoe UI", "Arial", "Roboto", "Times New Roman", "Courier New",
        ])?;
        ui.attach(settings, font)?;
        let grid_label = label(ui, settings, "Số cột lưới (4–18)")?;
        let grid_columns = ui.create(WidgetKind::Slider, None)?;
        ui.set_range(grid_columns, 4, 18)?;
        ui.set_step(grid_columns, 1)?;
        ui.set_value(grid_columns, self.state.settings.grid_columns as i32)?;
        ui.attach(settings, grid_columns)?;
        let opacity_label = label(ui, settings, "Độ mờ nền (0–100)")?;
        let background_opacity = ui.create(WidgetKind::Slider, None)?;
        ui.set_range(background_opacity, 0, 100)?;
        ui.set_step(background_opacity, 5)?;
        ui.set_value(background_opacity, self.state.settings.background_opacity as i32)?;
        ui.attach(settings, background_opacity)?;
        let accent_label = label(ui, settings, "Mã màu nhấn (#RRGGBB)")?;
        let accent = text_input(ui, settings, "Ví dụ: #22d3ee")?;
        ui.set_text(accent, &self.state.settings.accent_color)?;
        ui.attach(settings, accent)?;
        let setting_actions = row(ui, settings)?;
        let background_upload = button(ui, setting_actions, "Chọn hình nền")?;
        let background_remove = button(ui, setting_actions, "Xóa hình nền")?;
        let clear_temp = button(ui, setting_actions, "Dọn tệp tạm")?;

        let system = column(ui, root)?;
        let system_label = label(ui, system, "Bảo mật / di trú / sao lưu")?;
        let diagnostics = ui.create(WidgetKind::TextArea, Some(""))?;
        ui.set_min_size(diagnostics, 0, 220)?;
        ui.set_flex_grow(diagnostics, 1.0)?;
        ui.attach(system, diagnostics)?;
        let backup_password = text_input(ui, system, "Mật khẩu backup tối thiểu 12 ký tự")?;
        ui.attach(system, backup_password)?;
        let backup_actions = row(ui, system)?;
        let backup_export = button(ui, backup_actions, "Xuất backup mã hóa")?;
        let backup_import = button(ui, backup_actions, "Khôi phục backup")?;
        let open_fonts = button(ui, backup_actions, "Mở thư mục Fonts")?;

        let status = label(ui, root, &self.last_status)?;

        let ids = UiIds {
            window, header, status,
            nav_home, nav_favorites, nav_trash, nav_library, nav_browser, nav_magic,
            nav_settings, nav_system, nav_mini, nav_quit,
            dashboard, search, bookmarks, url, title, category, icon_url, save_bookmark,
            edit_bookmark, open_bookmark, toggle_favorite, delete_bookmark, restore_bookmark,
            purge_bookmark, empty_trash,
            library, categories, category_name, rename_category, remove_category,
            browser, browser_address, browser_go, browser_back, browser_forward, browser_reload,
            browser_home, browser_zoom, browser_zoom_reset, sessions, close_session, clone_session,
            browser_stage, browser_message, mini_exit,
            magic, magic_url, magic_scan, magic_filter, magic_results, magic_copy, magic_save,
            magic_open_link,
            settings, theme, language, font, grid_columns, background_opacity, accent,
            background_upload, background_remove, clear_temp,
            system, backup_password, backup_export, backup_import, open_fonts, diagnostics,
        };
        self.ui = Some(ids);

        let _ = (library_label, magic_info, theme_label, language_label, font_label, grid_label, opacity_label, accent_label, system_label, browser_message);
        ui.set_visible(library, false)?;
        ui.set_visible(browser, false)?;
        ui.set_visible(settings, false)?;
        ui.set_visible(magic, false)?;
        ui.set_visible(system, false)?;
        ui.set_close_guard(window, true)?;
        ui.set_file_drop_target(window, true)?;
        ui.set_layout_root(window)?;
        ui.set_accessible_name(bookmarks, "Bookmark collection")?;
        ui.set_accessible_name(browser_address, "Browser address")?;
        ui.set_accessible_name(magic_url, "Magic Downloader URL")?;

        self.refresh_lists(ui);
        if let Some(error) = self.vault_error.clone() {
            self.set_status(ui, error);
        } else if self.migration.found_legacy_data {
            self.set_status(ui, format!(
                "Đã di trú {} bookmark, {} icon; đã sao chép {} font. Tệp cũ được giữ nguyên.",
                self.migration.imported_bookmarks,
                self.migration.imported_icons,
                self.migration.copied_fonts
            ));
        } else {
            self.set_status(ui, "Vault mã hóa đã sẵn sàng. Dữ liệu mới sẽ được ghi an toàn.");
        }
        Ok(window)
    }

    fn update(&mut self, ui: &mut Ui<B>, event: UiEvent) -> GuiResult<AppFlow> {
        let Some(ids) = self.ui else { return Ok(AppFlow::Continue) };

        match event {
            UiEvent::Clicked { widget_id } => return self.handle_click(ui, widget_id),
            UiEvent::SelectionChanged { widget_id, index, selected } => {
                self.handle_selection(ui, widget_id, index);
                if widget_id == ids.theme || widget_id == ids.language || widget_id == ids.font || widget_id == ids.magic_filter {
                    if let Some(selected) = selected {
                        self.update_setting(ui, widget_id, &selected);
                    }
                }
            }
            UiEvent::Activated { widget_id, index: Some(index) } if widget_id == ids.bookmarks => {
                if let Some(id) = self.visible_bookmark_ids.get(index).cloned() {
                    self.selected_bookmark_id = Some(id);
                    self.open_selected_bookmark(ui);
                }
            }
            UiEvent::TextChanged { widget_id, text } => {
                if widget_id == ids.search {
                    self.search_text = text;
                    self.refresh_lists(ui);
                } else if widget_id == ids.accent {
                    let color = text.trim();
                    if color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit()) {
                        self.state.settings.accent_color = color.to_owned();
                        self.persist(ui);
                    }
                }
            }
            UiEvent::TextSubmitted { widget_id, text } => {
                if widget_id == ids.browser_address {
                    self.open_url(ui, &text, None, false);
                } else if widget_id == ids.magic_url {
                    self.scan_magic(ui);
                } else if widget_id == ids.url {
                    self.save_bookmark(ui);
                }
            }
            UiEvent::ValueChanged { widget_id, value } => {
                self.update_slider(ui, widget_id, value);
            }
            UiEvent::KeyDown { key, ctrl, alt, .. } => {
                let key_lower = key.to_ascii_lowercase();
                if key_lower == "f5" || (ctrl && key_lower == "r") {
                    self.browser_action(ui, "reload");
                } else if alt && key_lower == "left" {
                    self.browser_action(ui, "back");
                } else if alt && key_lower == "right" {
                    self.browser_action(ui, "forward");
                } else if ctrl && (key == "+" || key == "=") {
                    let next = self.state.settings.browser_zoom.saturating_add(10).min(200);
                    self.set_browser_zoom(ui, next);
                } else if ctrl && key == "-" {
                    let next = self.state.settings.browser_zoom.saturating_sub(10).max(50);
                    self.set_browser_zoom(ui, next);
                } else if ctrl && key == "0" {
                    self.set_browser_zoom(ui, 100);
                } else if key_lower == "escape" && self.compact_mode {
                    self.set_mini_mode(ui, false);
                }
            }
            UiEvent::DialogResponse { token, confirmed } => {
                if let Some((pending_token, action)) = self.pending_confirmation {
                    if token == pending_token {
                        self.pending_confirmation = None;
                        if confirmed {
                            self.execute_confirmation(ui, action);
                        }
                    }
                }
            }
            UiEvent::FilesDropped { widget_id: _, paths } => {
                self.handle_file_drop(ui, paths);
            }
            UiEvent::UrlsDropped { urls, .. } => {
                if let Some(url) = urls.first() {
                    let _ = ui.set_text(ids.magic_url, url);
                    self.show_page(ui, Page::Magic);
                    self.scan_magic(ui);
                }
            }
            UiEvent::TextDropped { text, .. } => {
                if let Some(url) = text.lines().map(str::trim)
                    .find(|line| line.starts_with("https://") || line.starts_with("http://"))
                {
                    let _ = ui.set_text(ids.magic_url, url);
                    self.show_page(ui, Page::Magic);
                    self.scan_magic(ui);
                }
            }
            UiEvent::WebViewTitleChanged { widget_id, title } => {
                let mut changed = false;
                if let Some(session) = self.sessions.iter_mut().find(|session| session.view_id == widget_id) {
                    session.title = if title.trim().is_empty() { session.url.clone() } else { title };
                    changed = true;
                }
                if changed {
                    self.refresh_lists(ui);
                }
            }
            UiEvent::WebViewLoadFinished { widget_id, url } => {
                let mut loaded = false;
                if let Some(session) = self.sessions.iter_mut().find(|session| session.view_id == widget_id) {
                    session.url = url.clone();
                    loaded = true;
                }
                if loaded {
                    self.apply_zoom_to_loaded_view(ui, widget_id);
                }
                if self.active_session_id.as_ref().and_then(|id| self.sessions.iter().find(|s| &s.id == id)).map(|s| s.view_id) == Some(widget_id) {
                    let _ = ui.set_text(ids.browser_address, &url);
                    self.set_status(ui, format!("Đã tải xong {url}"));
                }
            }
            UiEvent::WebViewLoadFailed { widget_id, error, .. } => {
                self.set_status(ui, format!("WebView load thất bại: {error}"));
                let _ = widget_id;
            }
            UiEvent::WebViewNavigationBlocked { widget_id: _, url } => {
                // The system WebView blocks target=_blank/window.open. Re-route
                // only plain HTTP(S) links into a new in-app tab.
                if normalize_browser_url(&url).is_ok() {
                    self.open_url(ui, &url, None, false);
                } else {
                    self.set_status(ui, "WebView đã chặn cửa sổ mới hoặc lược đồ URL không an toàn.");
                }
            }
            UiEvent::WebViewEngineFailed { widget_id: _, error } => {
                self.set_status(ui, format!("Lỗi engine WebView: {error}"));
            }
            UiEvent::CloseRequested { widget_id } if widget_id == ids.window => {
                self.persist(ui);
                let _ = ui.set_close_guard(ids.window, false);
                let _ = ui.remove(ids.window);
                return Ok(AppFlow::Exit);
            }
            _ => {}
        }

        Ok(AppFlow::Continue)
    }

    fn finish(&mut self) {
        if let Some(vault) = self.vault.as_ref() {
            let _ = vault.save(&self.state);
        }
        if self.state.settings.clear_temp_on_exit {
            let _ = clear_temp_dir();
        }
    }
}

fn button<B: Backend>(ui: &mut Ui<B>, parent: WidgetId, text: &str) -> GuiResult<WidgetId> {
    let id = ui.create(WidgetKind::Button, Some(text))?;
    ui.attach(parent, id)?;
    Ok(id)
}

fn label<B: Backend>(ui: &mut Ui<B>, parent: WidgetId, text: &str) -> GuiResult<WidgetId> {
    let id = ui.create(WidgetKind::Label, Some(text))?;
    ui.attach(parent, id)?;
    Ok(id)
}

fn text_input<B: Backend>(ui: &mut Ui<B>, parent: WidgetId, placeholder: &str) -> GuiResult<WidgetId> {
    let id = ui.create(WidgetKind::TextInput, None)?;
    ui.set_placeholder_text(id, placeholder)?;
    ui.attach(parent, id)?;
    Ok(id)
}

fn row<B: Backend>(ui: &mut Ui<B>, parent: WidgetId) -> GuiResult<WidgetId> {
    let id = ui.create(WidgetKind::Container, None)?;
    ui.set_container_direction(id, ContainerDirection::Horizontal)?;
    ui.set_container_gap(id, 6)?;
    ui.attach(parent, id)?;
    Ok(id)
}

fn column<B: Backend>(ui: &mut Ui<B>, parent: WidgetId) -> GuiResult<WidgetId> {
    let id = ui.create(WidgetKind::Container, None)?;
    ui.set_container_direction(id, ContainerDirection::Vertical)?;
    ui.set_container_gap(id, 8)?;
    ui.set_flex_grow(id, 1.0)?;
    ui.attach(parent, id)?;
    Ok(id)
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn open_folder(path: &PathBuf) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe").arg(path).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(path).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(any(
    all(target_os = "windows", feature = "windows-backend"),
    all(target_os = "macos", feature = "cocoa-backend"),
    all(target_os = "linux", feature = "gtk-backend"),
))]
fn main() -> GuiResult<()> {
    native_gui::app::run("Favo — Rust Native", FavoApp::new())
}

#[cfg(not(any(
    all(target_os = "windows", feature = "windows-backend"),
    all(target_os = "macos", feature = "cocoa-backend"),
    all(target_os = "linux", feature = "gtk-backend"),
)))]
fn main() {
    eprintln!("Build a desktop version with the matching backend feature and WebView: windows-backend, cocoa-backend, or gtk-backend together with webview.");
}
