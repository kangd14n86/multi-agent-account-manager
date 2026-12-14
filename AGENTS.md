# Multi Agent — Panduan Kolaborasi

Multi Agent adalah aplikasi Tauri multi-akun AI (Android utama), UI Bahasa
Indonesia, tema Amoled Blue, top bar bukan putih dan status bar harus terbaca.

## Kontribusi aman
Fork + branch + pull request. Pemilik review/merge; rilis hanya dari repo
pemilik. Collaborator langsung hanya atas undangan pemilik.

## Aturan yang tidak boleh dilanggar
- Fail-closed proxy regional: IP asli tidak boleh bocor diam-diam.
- Zona waktu real untuk zona pilihan apa pun, bukan gimmick.
- Back kembali ke dashboard Pesan; di dashboard tekan 2x untuk keluar.
- Edit/Hapus akun ada di tab Pesan mobile.
- Bahasa Indonesia menyeluruh, update checker tab Saya, performa WebView.

## Keputusan arsitektur
Proxy per akun, bukan VPN sistem satu region (mematikan Tailscale, satu
region untuk semua akun). Tidak memakai server/konfigurasi VPN pihak lain.
Node pool VLESS/VMess dll menunggu sing-box Android yang layak (audit
v0.6.2: tidak aman dipaksakan satu patch). Proxy username/password didukung
sejak v0.6.2.

## Build & verifikasi
Frontend build, cargo check, semua text() Kotlin 3 argumen, workflow YAML
valid. Bedakan teruji live vs build lolos. Tag bentrok: pindahkan tag.
Link download script harus diverifikasi zip asli.

## Keamanan
JANGAN commit/minta keystore, password, accounts.json, data akun/proxy
pribadi, atau secrets Actions. Rilis ditandatangani keystore pemilik.

## Status & peta jalan
v0.6.2 terbit 13 Des 2026 19:42 WIB (status bar terang, dialog fail-closed
gelap, Berlin→DE + negara diperluas, proxy auth). Sisa: sing-box/node pool,
audit tampilan chat lanjutan, utang lama (identifier, secrets plaintext,
updater unsigned, bundle satu chunk, error backend Mandarin langka).

## Lapor bug/usulan
Issue dengan versi, langkah reproduksi, screenshot, hasil diharapkan vs
aktual. Jangan sertakan data akun.
