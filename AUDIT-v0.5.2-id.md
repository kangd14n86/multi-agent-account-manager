# Audit kekurangan v0.5.2 — Multi Agent Account Manager

Basis: v0.5.1 (kangd14n86). Temuan dari pemakaian nyata di Android:
tombol Back langsung keluar aplikasi.

## Diperbaiki di v0.5.2

1. **Tombol Back Android** — sebelumnya tidak ada penanganan sama sekali,
   sehingga Back langsung menutup aplikasi dari layar mana pun. Sekarang
   memakai `onBackButtonPress` resmi Tauri: dari layar mana pun
   (modal chat, grup, tab Kontak/Saya) Back kembali ke dashboard utama
   AI agent di tab Pesan. Hanya di dashboard utama Back berfungsi
   keluar: tekan pertama menampilkan toast "Tekan sekali lagi untuk
   keluar", tekan kedua dalam 2 detik keluar.
   Izin `core:app:allow-exit` ditambahkan ke capability lokal.
2. **Zoom aksesibilitas diblokir** — viewport memakai
   `maximum-scale=1.0, user-scalable=no`, pengguna low-vision tidak bisa
   memperbesar tampilan. Batasan itu dihapus.
3. **Tinggi layar mobile** — memakai `100vh` yang tidak menyesuaikan
   keyboard/area aman Android; ditambah fallback `100dvh`.

## Kekurangan lain yang ditemukan (belum diperbaiki)

- Pesan error backend Rust sebagian besar masih Mandarin dan ditampilkan
  mentah ke pengguna Indonesia (perlu kode error stabil + pemetaan i18n).
- Identifier aplikasi masih `com.ldjx.accountmanager` (upstream):
  folder data/sesi berbagi dengan aplikasi upstream dan tidak bisa
  terpasang berdampingan. Menggantinya perlu migrasi data.
- Relay sync default masih server upstream (opt-in, payload E2E,
  metadata tetap ke upstream bila diaktifkan). Idealnya self-host
  `relay-worker/` sendiri.
- Rahasia (kata sandi WebDAV, frasa sync, API key, URL proxy berpassword)
  masih plaintext di `accounts.json` dan snapshot frontend; baru
  dilindungi izin file Unix 0600/0700. Perlu keychain OS + redaksi.
- Hash updater berasal dari manifest yang sama dengan URL unduhan;
  belum ada tanda tangan/public-key sebagai trust anchor.
- Bundle frontend satu chunk ~545 kB (peringatan Vite >500 kB);
  perlu code-splitting agar startup mobile lebih ringan.
- Banyak teks UI berukuran <11px (50 aturan CSS) dan ratusan tombol
  ikon tanpa `aria-label` eksplisit; aksesibilitas pembaca layar lemah.
- 261 `unwrap()`/`expect()` di Rust dan 67 `allow(dead_code)`;
  permukaan panic dan kode mati masih besar.
- CI actions belum dipin ke SHA commit; dependensi `serde_yaml 0.9`
  deprecated dan `rand 0.8` lama.
- Auto-approve masih berbasis denylist kata berbahaya, bukan allowlist
  read-only.

## Verifikasi

- Build frontend dan `cargo check` dijalankan sebelum rilis v0.5.2.
- Perilaku Back hanya bisa diverifikasi penuh di perangkat Android
  setelah APK v0.5.2 terpasang.

## Tambahan v0.5.3: workflow anti-gagal runner

Build v0.5.2 gagal terbit karena runner macOS/iOS tidak didapat dan
Publish Release dilewati, padahal APK Android berhasil. Di v0.5.3,
Publish Release berjalan selama job Android sukses (`always()` +
`needs.android.result == 'success'`), unduhan artefak macOS/Windows/iOS
bersifat opsional, dan `latest.json` hanya memuat platform yang
artefaknya benar-benar ada. Judul rilis juga diganti "Multi Agent".

## Tambahan v0.5.4: bahasa Indonesia menyeluruh + tema Amoled Blue

- Akar masalah toolbar Mandarin ("← 账号 / 刷新"): bahasa "id" dipetakan
  ke english=false di Rust, sehingga plugin Android/iOS jatuh ke Mandarin.
  Rantai bahasa sekarang meneruskan kode bahasa ("id"/"en"/"zh-CN") utuh
  dari frontend -> Rust -> Kotlin/Swift, dan semua teks native
  (toolbar, unduhan, pemindai QR, popup autentikasi) punya terjemahan
  Indonesia. Pesan backend Rust yang paling sering tampil diterjemahkan
  di toast frontend; sisa string backend yang jarang tampil masih
  Mandarin (tercatat sebagai kekurangan).
- Tema baru "Amoled Blue" menjadi default: latar hitam pekat, aksen
  biru, toolbar native Android hitam-biru (tidak putih lagi), status
  bar dan navigation bar hitam. Siklus tema: Amoled Blue -> Sistem ->
  Terang -> Gelap.
- Workflow: job desktop/iOS continue-on-error agar run tidak berstatus
  gagal hanya karena runner macOS tidak didapat (rilis v0.5.3 sebenarnya
  terbit; status run merah karena job macOS/iOS dibatalkan).
- Back masih keluar di v0.5.3: izin `core:app:allow-register-listener`
  belum ada di capabilities, sehingga registrasi `onBackButtonPress`
  ditolak diam-diam dan Android memakai perilaku default (keluar).
  Diperbaiki di v0.5.4 beserta `allow-remove-listener`.
- v0.5.5: tombol Edit dan Hapus akun ditambahkan di setiap baris akun
  tab Pesan mobile (sebelumnya hanya ada di desktop), memakai modal
  rename dan konfirmasi hapus yang sudah ada, sehingga akun gagal bisa
  dihapus dari HP.

## Catatan perbaikan berikutnya (2026-12-13, dari test live Pak Dian)
- Dialog fail-closed proxy masih putih, belum Amoled Blue.
- expectedCountryForTimezone: Europe/Berlin masih FR, seharusnya DE; perluas pemetaan negara.
- Fail-closed terverifikasi live di HP Pak Dian (dialog muncul, halaman tidak dibuka).

## Audit tampilan chat agent (2026-12-13, screenshot Pak Dian v0.6.1)
1. Avatar melayang tengah atas menutupi teks pesan.
2. Ikon hamburger & kado melayang menimpa bubble.
3. Top bar: status bar tenggelam (ikon gelap di biru tua, kontras nol) -> paksa ikon terang saat Amoled Blue; bar aplikasi padat, nama agent dobel, Muat Ulang jadi ikon.
4. Bubble agent terlalu lebar seperti dokumen; tanpa penanda waktu/pembeda agent vs pengguna.
5. Composer masih Inggris: "Message" -> "Tulis pesan…".
6. Navigasi bawah tanpa label teks.
7. Area chat belum Amoled Blue, kontras teks redup rendah.
Bukan bug: jam 4:29 = zona Amerika dari override, timezone bekerja.

## Audit resume/minimize berat (2026-12-13, test Pak Dian v0.6.2)
- onResume: bila proxy terisi & override belum terpasang, WebView di-pause lalu verifikasi IP ulang (fail-closed) -> terasa load dari awal. Perbaikan: lewati verifikasi ulang bila proxy/zona tidak berubah & baru diverifikasi.
- Halaman parkir maks 2, idle 10 menit; lewat itu / proses dibunuh Android = cold load.
- Muse berat: halaman web besar + quota hook + probe 8 detik.
- ADB tunnel mati saat audit, live belum teruji.

## Error redirect-cycle Instagram (2026-12-14, test Pak Dian)
- Bukan fail-closed: halaman dibuka, redirect instagram.com/aymh/redirect-cycle ERR_CONNECTION_ABORTED. Dugaan: IP Turbo VPN diblokir Meta / cookie region lama / VPN tidak stabil / konflik proxy khusus.
- Perbaikan kita: halaman error WebView Indonesia Amoled Blue + Coba Lagi/Kembali, deteksi redirect-cycle.
- Status bar terang v0.6.2 terkonfirmasi live.
