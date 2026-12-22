# Favo Rust — feature parity ledger

Status is deliberately explicit. “Implemented” means code exists in this branch; it does **not** mean it has passed a desktop QA session. No feature is called complete until the Windows, macOS and Linux desktop lanes have been exercised.

| Original feature in Favorite-Web | Rust branch status | Notes / remaining work |
|---|---|---|
| Add bookmark | Implemented, unverified | URL validation, title, category and optional icon URL. |
| Edit bookmark | Implemented, unverified | Edits the selected record. |
| Search bookmarks | Implemented, unverified | Searches title, URL and category. |
| Favorites | Implemented, unverified | Toggle and dedicated view. |
| Trash / soft delete | Implemented, unverified | Confirmation before moving to trash. |
| Restore from trash | Implemented, unverified | Restores selected item. |
| Permanent delete / empty trash | Implemented, unverified | Native confirmation dialogs. |
| Bookmark categories / library | Partial | Category filtering/rename/removal are present; original visual library presentation still needs QA. |
| Bookmark icon and favicon display | Partial | Icon URLs and local image bytes migrate into encrypted vault; native card icon rendering/favicons are not implemented yet. |
| Responsive bookmark grid / grid columns | Partial | Grid preference is persisted; the first native screen uses a native list and does not yet render the old adaptive icon grid. |
| Embedded browser | Implemented, unverified | System WebView2 / WKWebView / WebKitGTK. |
| Multiple browser sessions / switching | Implemented, unverified | Each tab is a native WebView widget. |
| Clone tab / close tab | Implemented, unverified | Creates a new session at the selected tab URL. |
| Back / forward / reload / home | Implemented, unverified | Uses native WebView history APIs. |
| Browser zoom | Partial | CSS page zoom is applied after load; it is not engine-level zoom and some sites will ignore/override it. |
| Popup / target=_blank handling | Partial | System WebView refuses new windows; HTTP(S) popup URL is routed into a new app tab. A dedicated floating popup window is not ported. |
| Context menu | Not ported | Native right-click page context menu and its zoom/navigation popup still need implementation. |
| Browser shortcuts | Partial | F5, Ctrl+R, Alt+Left/Right, Ctrl+/−/0 and Escape are handled where the backend emits key events. Ctrl+F, Ctrl+L, mouse-wheel zoom and all browser edit shortcuts still need QA/implementation. |
| Mini mode / always-on-top | Partial | Compact size and window stacking are requested. Always-on-top is platform-capability dependent and unavailable on GTK4. |
| Frameless window / custom titlebar controls | Not ported | The Rust build currently uses native window decorations and host controls. |
| Magic Downloader: direct media URL | Implemented, unverified | Images, video and audio with HTTP(S) validation. |
| Magic Downloader: page scrape | Partial | Parses img/video/audio, Open Graph and Twitter image/video/audio metadata; dynamic JavaScript-rendered media and site-specific extractors are not ported. |
| Magic Downloader: duplicate removal / result limit | Implemented | De-duplicates URLs and caps discovery at 30 results. |
| Per-item / whole-scan download limits | Implemented | 100 MiB per item and 200 MiB aggregate bytes per scan; bounded 5 MiB HTML read. |
| Large file link-only entry | Partial | Oversized resources are listed with their source URL; richer poster/preview and link UI are pending. |
| Downloader image/video/audio filters | Implemented, unverified | Native ComboBox filter. |
| Copy downloaded image | Implemented, unverified | Image clipboard path validates that source file is inside Favo’s temp directory. |
| Save downloaded file | Implemented, unverified | Native Save dialog. |
| Downloader preview gallery | Not ported | Native result list exists; image/video thumbnail gallery and inline playback remain pending. |
| Drag/drop links and files | Partial | External dropped URLs/text and .url/.txt files are accepted; drag-preview and broad file-format handling are not ported. |
| Dark / light theme | Partial | Setting persists; applying a full native palette to every control is not finished. |
| Vietnamese / English | Partial | Preference persists; full string localization is not finished. |
| Accent color | Partial | Validated and persisted; not yet applied globally. |
| Background image / opacity | Partial | Image is stored inside encrypted vault and can be cleared; rendering it with opacity is not finished. |
| Grid size | Partial | Preference persists; grid rendering is pending. |
| Font family / font folder | Partial | Font preference persists; folder opens and legacy fonts can be copied; applying custom fonts globally is pending. |
| System fonts | Partial | Native host defaults remain active; custom font selection/application needs work. |
| Auto updater | Not ported | Release/update channel and signed package verification are not implemented. |
| Import existing Electron data | Partial | JSON bookmarks/settings, icons, background and user fonts are searched and copied; migration needs real-profile tests on each OS. Source data is never deleted. |
| Secure backup / restore | Implemented, unverified | Portable backup uses Argon2id and XChaCha20-Poly1305; import re-encrypts with destination OS key. |
| System diagnostics | Implemented, unverified | Displays vault/data/migration counts. |
| Clear temp downloads on exit | Implemented, unverified | Default is enabled; only Favo’s app-specific temp directory is cleaned. |

## Release gate

Before claiming parity, verify all rows on actual Windows 10/11 + WebView2, macOS + WKWebView and Linux + GTK4/WebKitGTK. Verify an existing real Electron profile and compare record, icon, font, and settings counts. Run the manual checklist in SECURITY.md and resolve every CI failure. Preserve the existing main branch until that work is complete.
