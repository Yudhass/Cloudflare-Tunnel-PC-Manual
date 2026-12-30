@echo off
setlocal EnableDelayedExpansion
chcp 65001 >nul
cd /d "%~dp0"

title Cloudflare Tunnel Toggle - Setup ^& Run

echo ========================================================
echo   Cloudflare Tunnel Toggle (Rust) - Setup ^& Jalankan
echo ========================================================
echo.

:: Pastikan folder cargo masuk ke PATH untuk sesi ini
if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
)

:: 1. Cek Rust (rustc & cargo)
where cargo >nul 2>nul
if errorlevel 1 (
    echo [1/4] Rust belum terpasang. Memulai instalasi via winget...
    where winget >nul 2>nul
    if errorlevel 1 (
        echo [ERROR] winget tidak ditemukan di Windows ini.
        echo Silakan install Rust secara manual dari: https://rustup.rs/
        echo Setelah selesai, jalankan ulang file ini.
        pause
        exit /b 1
    )
    winget install --id Rustlang.Rustup -e --accept-package-agreements --accept-source-agreements
    if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
        set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
    )
    where cargo >nul 2>nul
    if errorlevel 1 (
        echo.
        echo [INFO] Rust baru selesai dipasang atau perlu restart terminal.
        echo Tutup jendela ini lalu double-click setup_and_run.bat lagi.
        pause
        exit /b 0
    )
) else (
    for /f "tokens=*" %%i in ('rustc --version') do echo [1/4] Rust sudah terpasang: %%i
)

:: 2. Cek MSVC Linker (Visual Studio C++ Build Tools)
where link.exe >nul 2>nul
if errorlevel 1 (
    if not exist "C:\Program Files (x86)\Microsoft Visual Studio" (
        if not exist "C:\Program Files\Microsoft Visual Studio" (
            echo [WARN] Visual Studio C++ Build Tools mungkin belum terpasang.
            echo        Jika build gagal dengan error 'linker link.exe not found',
            echo        jalankan: winget install --id Microsoft.VisualStudio.2022.BuildTools -e
            echo        lalu centang 'Desktop development with C++'.
            echo.
        )
    )
)

:: 3. Cek cloudflared.exe (opsional, bisa juga didownload di dalam aplikasi)
set "CF_FOUND=0"
if exist "%~dp0cloudflared.exe" set "CF_FOUND=1"
if exist "%LOCALAPPDATA%\cf-tunnel-toggle\cloudflared.exe" set "CF_FOUND=1"
where cloudflared >nul 2>nul
if not errorlevel 1 set "CF_FOUND=1"

if "%CF_FOUND%"=="0" (
    echo [2/4] cloudflared.exe belum ditemukan di PC ini.
    set /p "INSTALL_CF=Install cloudflared lewat winget sekarang? (Y/N, N = download lewat aplikasi): "
    if /i "!INSTALL_CF!"=="Y" (
        winget install --id Cloudflare.cloudflared -e --accept-package-agreements --accept-source-agreements
    ) else (
        echo       Oke, kamu bisa klik tombol 'Download cloudflared.exe' di dalam aplikasi nanti.
    )
) else (
    echo [2/4] cloudflared.exe sudah ditemukan.
)

:: 4. Unduh dependensi Cargo & build aplikasi
echo.
echo [3/4] Memastikan dependensi dan meng-compile aplikasi (release)...
echo       (Pertama kali bisa memakan waktu 2-5 menit, selanjutnya jauh lebih cepat.)
echo.
cargo build --release
if errorlevel 1 (
    echo.
    echo [ERROR] Build gagal. Periksa pesan error di atas.
    echo Tips: Jika muncul error 'link.exe not found', install Microsoft C++ Build Tools.
    pause
    exit /b 1
)

:: 5. Jalankan aplikasi
echo.
echo [4/4] Menjalankan Cloudflare Tunnel Toggle...
start "" "%~dp0target\release\cf-tunnel-toggle.exe"
echo Selesai! Kamu boleh menutup jendela ini.
timeout /t 3 >nul
exit /b 0
