# Cloudflare Tunnel Toggle (Rust — Windows 11)

Aplikasi desktop ringan berbasis **Rust (`eframe`/`egui`)** untuk menghidupkan dan mematikan Cloudflare Tunnel **secara manual**.

- **OFF = Tidak terhubung sama sekali** ke Cloudflare Tunnel (bukan Windows Service, tidak auto-start saat PC menyala).
- **ON = Alamat web langsung aktif** selama aplikasi berjalan dan toggle ON.
- **Menutup jendela aplikasi = otomatis memutus tunnel**.

## Cara Paling Praktis (Pakai File `.bat`)

1. **`setup_and_run.bat`** — Double-click untuk mengecek/meng-install Rust (via `winget`), opsi install `cloudflared`, mengunduh semua dependensi Cargo, meng-compile, lalu langsung **menjalankan aplikasi**.
2. **`build_exe.bat`** — Double-click kapan saja untuk mem-build proyek menjadi **1 file EXE tunggal** yang langsung siap pakai di `dist\cf-tunnel-toggle.exe`.

> **Catatan `cloudflared.exe`:** Kamu **tidak wajib** meng-install `cloudflared` secara manual. Saat aplikasi pertama kali dibuka, klik tombol **`Download cloudflared.exe`** di dalam aplikasi. Atau pilih `Y` saat diminta di `setup_and_run.bat`.

## Persiapan Manual (Jika Tidak Pakai `.bat`)

1. Install Rust via PowerShell:
   ```powershell
   winget install --id Rustlang.Rustup -e
   ```
   Pastikan **MSVC Build Tools** (*Desktop development with C++*) juga ikut terpasang jika diminta oleh `rustup-init`.
2. Build & jalankan:
   ```powershell
   cargo build --release
   .\target\release\cf-tunnel-toggle.exe
   ```

## Cara Pakai

### Mode A: Quick Tunnel (Tanpa Akun Cloudflare — Cocok untuk Tes Cepat)
1. Pastikan web lokalmu sudah jalan (misal `http://127.0.0.1:8000` atau `http://localhost:3000`).
2. Pilih **Quick Tunnel (Tanpa Akun)**.
3. Masukkan URL lokalmu.
4. Klik **`AKTIFKAN TUNNEL (ON)`**.
5. Tunggu beberapa detik hingga status berubah menjadi **`ONLINE`** dan link publik `https://xxxx.trycloudflare.com` muncul.
6. Klik **Salin** atau **Buka** untuk mengaksesnya.
7. Klik **`MATIKAN TUNNEL (OFF)`** kapan saja untuk memutus akses.

### Mode B: Named Tunnel (Domain Sendiri — Permanen)
1. Buka **Cloudflare Zero Trust Dashboard → Networks → Tunnels → Create a tunnel**.
2. Pilih **Cloudflared**, beri nama tunnel.
3. Di bagian *Install and run a connector*, **jangan jalankan perintah `service install`**! Cukup **salin token panjangnya** (teks setelah `--token `).
4. Di tab **Public Hostname** tunnel tersebut, arahkan domainmu (misal `web.domainkamu.com`) ke URL lokal PC-mu (misal `http://127.0.0.1:8000`).
5. Di aplikasi **Cloudflare Tunnel Toggle**, pilih **Named Tunnel (Token Domain)**, tempel tokennya, isi domain opsional untuk tombol **Buka**, lalu klik **`AKTIFKAN TUNNEL (ON)`**.

## Penyimpanan Lokal
- Konfigurasi (tanpa auto-start): `%APPDATA%\cf-tunnel-toggle\config.json`
- Binary hasil download otomatis: `%LOCALAPPDATA%\cf-tunnel-toggle\cloudflared.exe`
