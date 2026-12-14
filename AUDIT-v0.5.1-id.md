# Audit & Patch Edisi Indonesia — v0.5.1

Basis: `imammukhlish/multi-agent-account-manager` tag `v0.5.0`
(commit `9e264f1`), fork terjemahan Indonesia dari `ldjx7/multi-agent-account-manager`
(lisensi Apache-2.0, atribusi penulis asli dipertahankan).
Audit dilakukan 12 Desember 2026: frontend/i18n, backend Rust, dan
konfigurasi build/dependensi. Dokumen ini mencatat temuan, patch yang
diterapkan di v0.5.1, dan sisa risiko yang sengaja **belum** diubah.

## Ringkasan

Fondasi i18n fork ini sudah kuat (996 kunci id/en, escaping frontend disiplin,
enkripsi sync AES-256-GCM dengan salt/nonce acak, capability Tauri terbatas
ke webview manager, CSP ketat, tidak ada secret tertanam). Masalah terbesar
bukan terjemahan, melainkan jalur kepercayaan yang masih menunjuk upstream
dan beberapa rantai serangan realistis di sekitar cookie sesi, updater,
import sync, dan callback login. Patch v0.5.1 menutup yang aman diperbaiki
tanpa mengubah format data.

## Bahasa Indonesia

Sudah ada sebelum patch: README Indonesia, locale `id`, `lang="id"`.
Ditambah/dirapikan di v0.5.1:

- Bahasa default sekarang **Indonesia** bila belum ada pilihan tersimpan
  (sebelumnya jatuh ke Inggris untuk sistem non-Indonesia/non-Tionghoa).
- Satu kunci locale Indonesia yang salah ketik diperbaiki — banner kuota
  habis sebelumnya jatuh ke teks Mandarin mentah.
- Preset skill grup kini disimpan dalam bahasa UI aktif, termasuk isi
  prompt-nya; preset pertama tidak lagi memerintahkan agen menjawab Mandarin.
- Mention `@semua` / `@semuanya` dikenali dan disisipkan untuk pengguna
  Indonesia (sebelumnya menyisipkan teks Mandarin).
- Prefix konteks bersama, kesimpulan sesi, dan label lampiran dilokalisasi.
- Branding disamakan menjadi **Multi Agent** (judul mobile, profil,
  aria-label, judul jendela); provider 小豆 ditampilkan sebagai **Xiaodou**.
- `community.json` dan fallback komunitas diterjemahkan dan diarahkan ke
  repo fork; deteksi toast error mengenali kata Indonesia/Inggris.
- Verifikasi: locale id dan en sama-sama **1005 kunci**, tanpa duplikat,
  placeholder cocok, dan tidak ada kunci literal `t()`/`tHtml()` yang hilang.

Catatan: pesan error backend Rust sebagian besar masih berbahasa Mandarin
dan ditampilkan mentah oleh frontend. Perbaikan yang benar adalah kode error
stabil dari backend yang dipetakan frontend ke pesan Indonesia; itu perubahan
besar tersendiri, belum dikerjakan di patch ini. Pesan pada jalur yang
dipatch (updater, kata sandi sync, komunitas) sudah berbahasa Indonesia.

## Temuan keamanan & patch

### Tinggi — sudah dipatch

1. **Cookie sesi dikirim ke URL media arbitrer** (`protocol_client.rs`).
   URL media dari output AI/server sebelumnya menerima header Cookie penuh
   tanpa validasi skema/host (eksfiltrasi + SSRF ke alamat privat).
   Sekarang: wajib HTTPS, host privat/loopback/link-local ditolak (termasuk
   setelah redirect), cookie hanya dikirim ke host first-party penyedia
   (muse.ai, meta.com, hark.com, cue.im, manus.im, doubao.com,
   chatgpt.com, openai.com), dan content-type dibatasi image/video.
2. **Updater menunjuk upstream dan tidak punya trust anchor**
   (`updater.rs`). Manifest/API/halaman rilis kini ke repo fork Indonesia;
   unduhan hanya diterima dari path rilis repo fork; SHA-256 **wajib**;
   versi harus lebih baru dari versi terpasang (anti-downgrade); host
   redirect divalidasi; ukuran unduhan dibatasi 512 MB.
   Sisa: hash masih datang dari manifest yang sama dengan URL (bukan tanda
   tangan). Jangka menengah: tandatangani manifest/paket (mis. minisign
   atau Tauri updater) dengan public key tertanam.
3. **Import sync menerima agent CLI mentah** (`session_manager.rs`).
   Agent eksternal hasil import kini melewati validasi yang sama dengan
   jalur UI (API hanya HTTPS/localhost), dan perintah CLI hasil import
   **dikosongkan** — pengguna harus mengisinya ulang secara lokal agar sadar
   perintah apa yang dieksekusi di mesin ini. Konsekuensi: sinkronisasi
   antarperangkat sendiri kini perlu setup ulang perintah CLI di perangkat
   tujuan.
4. **Callback login Cue/Hark menerima nonce salah/kosong**
   (`session_manager.rs`). Fallback ke login terakhir/akun pertama dihapus;
   nonce wajib persis cocok dengan login yang pending.
5. **Passphrase sync lemah** (`sync_bundle.rs`). Kode LAN otomatis kini
   acak 128-bit (32 hex, tetap terkirim lewat QR), bukan PIN 6 digit yang
   sekaligus kunci enkripsi. Kata sandi baru untuk enkripsi minimal 12
   karakter; dekripsi cadangan lama tetap menerima kata sandi lama.
   PBKDF2-HMAC-SHA256 untuk enkripsi baru naik 120.000 → 600.000 iterasi;
   cadangan lama tetap bisa dibuka. Perhatian: WebDAV auto-push dengan
   passphrase tersimpan < 12 karakter akan gagal sampai passphrase diganti.

### Sedang — sudah dipatch

6. **URL media frontend tanpa validasi skema** (`main.ts`): `href`/`src`
   media kini melewati allowlist http/https (data:image/video/blob hanya
   untuk `src`), dan klik anchor media selalu dicegah default-nya.
   `providerId` di atribut class kini di-escape; fallback `tHtml()` di-escape.
7. **Secrets plaintext tanpa permission file** (`storage.rs`):
   `accounts.json` ditulis 0600 dan direktorinya 0700 di Unix.
   Sisa: isinya tetap plaintext (kata sandi WebDAV, passphrase sync,
   API key, proxy ber-kredensial) dan snapshot ke frontend masih memuat
   nilai-nilainya. Perbaikan penuh = OS keychain + redaksi snapshot,
   belum dikerjakan karena mengubah UI pengaturan.
8. **Fetch subscription proxy mematikan verifikasi TLS diam-diam**
   (`singbox_sidecar.rs`): fallback `danger_accept_invalid_certs` dan
   `curl -k` dihapus; curl dibatasi 10 MB. Subscription `http://` polos
   masih diterima bila pengguna sendiri yang memasukkannya.
9. **Auto-approve bisa memilih persetujuan permanen**
   (`session_manager.rs`): `allow_session`/`allow_always` tidak lagi dipilih
   otomatis (protokol maupun watcher web), opsi kosong tidak lagi
   dikarang menjadi persetujuan, dan daftar kata berbahaya ditambah istilah
   Indonesia. Sisa: penyaring masih denylist kata; allowlist operasi
   baca-saja adalah perbaikan yang lebih kokoh.
10. **sing-box diunduh tanpa verifikasi** (`scripts/fetch-sing-box.mjs`):
    SHA-256 arsip dan binary 1.11.4 kini terpin dan diverifikasi, termasuk
    binary yang sudah ada. Hash diperoleh dari unduhan langsung rilis resmi
    SagerNet pada 12 Des 2026 (pin TOFU — cocokkan dengan sumber resmi bila
    ingin kepastian independen). Sisa: fallback binary `sing-box` dari PATH
    saat runtime belum dihapus.
11. **Provider kustom boleh navigasi ke host mana pun**
    (`providers.rs`): `"*"` dihapus; hanya host entry URL +
    `allowed_hosts` eksplisit. Situs kustom yang redirect login ke host
    lain kini perlu host itu ditambahkan eksplisit.
12. **CSP diperkeras** (`tauri.conf.json`): tambah `object-src 'none'`,
    `base-uri 'self'`, `form-action 'none'`, `media-src` eksplisit.
    `.gitignore` ditambah `*.maam`, `*.apk`, `*.aab`.

### Belum diubah — perlu keputusan sadar

- **Identifier aplikasi masih `com.ldjx.accountmanager`**: build Indonesia
  berbagi folder data/sesi dengan aplikasi upstream dan tidak bisa terpasang
  berdampingan di Android. Menggantinya memutus akses data lama, jadi perlu
  migrasi dan keputusan maintainer, bukan patch diam-diam.
- **Relay sinkronisasi default masih `sync.ldjx7.qzz.io`** (opt-in, nonaktif
  secara default; payload terenkripsi E2E dengan kunci 256-bit sekali pakai,
  server hanya melihat IP/waktu/ukuran). Untuk fork Indonesia sebaiknya
  self-host `relay-worker/` lalu set `MAAM_RELAY_URL` saat build, atau
  jadikan relay wajib isi URL sendiri.
- **Proxy lokal & Clash API tanpa autentikasi** di `127.0.0.1`: proses lokal
  lain dapat memakai kredensial proxy upstream. Perlu token per listener.
- **Dependensi**: npm sehat dan terkunci; `serde_yaml 0.9` sudah deprecated
  resmi (parse subscription Clash), `rand 0.8` tertinggal dua major.
  CI GitHub Actions belum dipin ke SHA.
- **Nama sisa upstream**: folder instalasi Windows `Diehao`, judul rilis/DMG
  `叠号`, deskripsi izin iOS berbahasa Mandarin di skrip build.

## Verifikasi build

- Frontend: `npm ci && npm run build` (`tsc && vite build`) — **lulus**
  di VM Linux (Node 24), menghasilkan `dist/` (JS 545 kB / gzip 153 kB).
- Rust: `cargo check --locked` **lulus** dan `cargo test --locked`
  **75 test lulus, 0 gagal** di VM Linux (toolchain Rust stable + library
  sistem WebKitGTK dipasang untuk verifikasi ini). Build desktop/mobile
  penuh (macOS/Windows/Android/iOS) tetap lewat matriks CI repo karena
  butuh toolchain dan sidecar per platform; APK Android keluar dari
  GitHub Actions setelah tag `v0.5.1` di-push ke repo fork, sebagai
  `account-manager-android-universal-release.apk` di GitHub Releases.
- Tidak ada login ke akun pengguna, tidak ada publish/rilis yang dilakukan
  dari patch ini.

## Cara memakai patch ini

1. Tinjau diff terhadap tag `v0.5.0`, terutama perubahan perilaku:
   kata sandi sync baru ≥ 12 karakter, perintah CLI hasil import dikosongkan,
   provider kustom tanpa `"*"`, dan updater yang hanya menerima rilis fork.
2. Naikkan versi sudah dilakukan ke `0.5.1` (package.json, Cargo.toml,
   tauri.conf.json, lockfile). Rilis lewat tag `v0.5.1` agar updater fork
   menemukan `latest.json` beserta SHA-256 tiap artefak.
3. Putuskan dua hal di atas (identifier, relay) sebelum rilis publik.
