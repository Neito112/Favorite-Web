# Security notes and verification checklist

## Security boundary

Favo's native application code and its UI are Rust. Remote websites loaded inside the embedded browser remain arbitrary web content executed by the operating system's browser engine; Favo is not a network browser engine and cannot promise that a remote website is Rust.

### Data at rest

- Bookmarks, category fields, icon bytes, appearance settings and background-image bytes are serialized into one encrypted vault.
- The vault uses XChaCha20-Poly1305 authenticated encryption, a fresh OS-random 192-bit nonce on each save, and an authenticated format header.
- The random 256-bit vault master key is kept in Windows Credential Manager, macOS Keychain, or Linux Secret Service through the OS keyring. If that service is unavailable, vault creation fails closed. Favo must never create a plaintext fallback.
- The vault is written by a temporary file + fsync + replacement, with a previous-version backup.
- Portable backup is independently password protected with Argon2id (v=19, 64 MiB, 3 passes, 1 lane), salt and XChaCha20-Poly1305. The minimum backup password length is 12 characters.
- The backup password is not stored by the app.

The main vault is bound to the current OS account's keyring, not to a user-entered Favo master password. Protect the OS account and its keyring. Portable backup is the cross-machine transfer mechanism.

### Network and downloader

- Bookmarks and interactive browser tabs accept HTTP(S), reject URL user-info and non-HTTP schemes, but allow user-directed intranet hosts, localhost and custom ports.
- The downloader has a stricter policy: URL credentials, localhost, private/link-local/reserved address ranges and non-standard ports are rejected.
- Downloader DNS answers are checked and public addresses pinned for each HTTP request. Every redirect is re-parsed, revalidated and re-resolved.
- TLS certificate verification stays enabled. No ambient proxy, cookies, referer or authorization headers are inherited by the downloader.
- HTML is capped at 5 MiB; at most 30 media links are inspected; each downloaded media object is capped at 100 MiB; one scan is capped at 200 MiB aggregate downloaded bytes.
- Untrusted URL path segments are not used as filesystem paths. Temp file names are generated locally. Save/copy operations validate canonical paths under Favo's temp directory.
- Only direct, bounded files are downloaded. This is not a full scraper for DRM, authenticated/private resources, streaming manifests or dynamic JavaScript application state.

### Browser and remaining privacy limits

The embedded webview deliberately has no Node integration, application filesystem bridge or vault-key bridge. The host disallows camera, microphone, location and notification permission requests. Pop-up windows are refused by the engine; HTTP(S) target URLs are routed to another in-app tab.

The browser deliberately remains a general-purpose, user-directed web browser and can navigate to private/intranet hosts. Websites loaded there execute their own scripts and have whatever network access the system browser engine grants them. The downloader is separately restricted to public Internet hosts.

The system WebView has its own cookies, cache, history, service workers and profile data. Those browser-engine files are managed by Windows WebView2 / macOS WKWebView / Linux WebKitGTK, not by Favo's encrypted bookmark vault. This branch does not yet provide an in-app “clear browser data” or isolated per-tab profile control. Do not describe browser cookies or downloaded temp media as encrypted by the Favo vault.

## Manual security test checklist

- [ ] Launch without OS keyring / Secret Service access: app fails closed and does not write JSON/plaintext vault.
- [ ] Inspect vault.favo: it must contain no readable bookmark titles, URLs, icon bytes or background bytes.
- [ ] Modify a vault byte: load must fail authentication; original file and backup remain available.
- [ ] Export backup with a long passphrase; wrong passphrase and tampered backup must fail without replacing the current vault.
- [ ] Import backup to another OS account: imported content is re-encrypted under the destination keyring.
- [ ] Try downloader targets: loopback, RFC1918, link-local, IPv4-mapped IPv6, localhost names, non-standard ports, user-info URLs, file:, javascript:, redirect to private IP, DNS answer mixing public/private.
- [ ] Try redirects across multiple hosts; the destination must be checked independently.
- [ ] Use HTML with huge bodies and media with absent/false Content-Length; limits must still apply.
- [ ] Try malformed filenames and symbolic links in the temp folder; save/copy must not escape that folder.
- [ ] Confirm closing the app clears only files inside Favo's own temp directory.
- [ ] Confirm website scripts cannot access the vault, OS keyring, arbitrary disk files or native command execution.
- [ ] Test keyboard, popup, downloads, back/forward and session behavior across all three native WebView engines.
