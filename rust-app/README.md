# Favo — Rust Native

Favo is being rebuilt as a desktop-native Rust application. The old React/Vite/Electron application remains on the original main branch; the Rust implementation is isolated on rust-native so the old app and its user data are not overwritten during migration.

## Goals

- Native desktop controls and system WebView (no React, JavaScript frontend, Node.js, Electron, or web UI).
- Bookmark manager: add, edit, search, favourites, categories, soft-delete, restore, permanent delete and empty trash.
- Embedded browser: navigation, multiple sessions, tab duplication, zoom controls, pop-up handling and browser shortcuts.
- Magic Downloader: direct media URLs and page scraping for image/video/audio tags, Open Graph and Twitter cards; duplicate removal; maximum 30 items; 100 MiB per downloaded item; copy image and Save As.
- Appearance/settings: dark/light, Vietnamese/English, accent color, background and opacity, grid preference, fonts, local font folder and system fonts.
- Mini mode, window controls, drag and drop, diagnostics, migration and secure backup.
- Keep the historic data schema readable to the migration layer; never delete the source data during import.

The native UI will look like a desktop application rather than a web page. Exact CSS layout, animation, hover timing and card geometry are intentionally not copied; they are replaced by host-native controls.

## Security model

Interactive browser navigation accepts user-directed intranet/localhost URLs over HTTP(S); Magic Downloader uses a stricter public-host-only URL policy and validates every redirect.

- Vault data is serialized as one encrypted file using XChaCha20-Poly1305 with a fresh 192-bit nonce per write and authenticated format header.
- A random 256-bit master key is stored in the operating system credential vault (Windows Credential Manager, macOS Keychain, or Linux Secret Service). If the secure credential store is unavailable, the app must fail closed rather than silently writing plaintext.
- Vault writes use a temporary file, fsync, atomic replacement and a backup file.
- URL fetching allows HTTP/HTTPS only, rejects URL user-info, localhost, private/link-local/reserved IPs and non-standard ports, revalidates every redirect and pins validated DNS answers to reduce rebinding/SSRF risk.
- HTTP clients do not inherit ambient proxies, cookies, credentials or referrers; TLS certificate verification remains enabled.
- HTML and media responses are bounded; media is capped at 100 MiB; generated local filenames never use untrusted path segments.
- Web content runs in the system WebView without Node integration, filesystem bridge or application secrets. Camera, microphone, location and notification prompts are denied by the native WebView host.
- Temporary downloader files are stored under a private app-specific directory; cleanup rejects a symlinked temp root and never follows symlinks or recursively removes nested folders.
- The original Electron application contains unsafe settings (Node integration, disabled context isolation, disabled web security and a certificate-validation bypass). These are not carried forward.

## Build

The Cargo feature `webview` is explicitly exposed by this package and forwarded to `native-gui/webview`.

Install Rust 1.92+ and a native backend:

- Windows 10/11: WebView2 Evergreen Runtime; then run cargo run --release --features windows-backend,webview
- macOS: Xcode Command Line Tools; then run cargo run --release --features cocoa-backend,webview
- Ubuntu/Debian: GTK4 and libwebkitgtk-6.0-dev; then run cargo run --release --features gtk-backend,webview

The current execution environment used to author this branch did not have rustc or cargo, so a local build has not been claimed. CI is configured to compile/test on native runners. Resolve every CI error before merging or distributing a binary.

## Data migration

The migration layer searches common Electron userData/UserData, repository data, bookmarks, icons, fonts, settings and background locations. It maps old fields such as iconUrl, localIconPath, isFavorite, deleted, createdAt, gridCols, bgOpacity, lang and font into the Rust model. The importer reads but does not remove the source files. After first launch, verify the number of imported records and icons before moving or deleting the old app profile.

Bundled fonts are not copied wholesale into the Git history of the Rust app. The app can migrate user-installed fonts from an existing profile.

## Known parity limits / verification required

The Rust system-WebView API offers navigation and history but currently does not provide native downloads, browser find-in-page, browser zoom, printing/PDF export, separate/persistent browser profiles, clearing browser data, custom URL schemes, or permission prompts. The old app's browser zoom can be emulated with page CSS, but this is not equivalent for all sites. Pop-up and target-blank navigation is blocked by the system host and must be routed into a separate in-app session. Verify these behaviours on Windows WebView2, macOS WKWebView and Linux WebKitGTK.

The original app's updater and its UI-specific styling/animations are not considered complete parity yet. Do not mark the migration complete until CI, migration tests, security tests and feature-by-feature desktop QA pass.

## Project status

CI is configured to check native WebView backends; the latest fixes add the package-level `webview` feature alias, explicit WebView backend bounds, and Linux D-Bus development headers.

This branch is the implementation scaffold and security/data layer. It is not yet a signed or release-ready installer. Keep main untouched until the full parity checklist is verified.
