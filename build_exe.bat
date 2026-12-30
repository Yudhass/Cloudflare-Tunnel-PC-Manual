@echo off
setlocal EnableDelayedExpansion
chcp 65001 >nul
cd /d "%~dp0"

title Cloudflare Tunnel Toggle - Build Standalone EXE

echo ========================================================
echo   Cloudflare Tunnel Toggle - Build 1 File EXE (Release)
echo ========================================================
echo.

if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
)

where cargo >nul 2>nul
if errorlevel 1 (
    echo [ERROR] Rust / cargo belum terpasang.
    echo Jalankan setup_and_run.bat terlebih dahulu untuk memasang dependensi.
    pause
    exit /b 1
)

echo [1/2] Meng-compile proyek ke binary release tunggal...
echo       (Tidak akan memunculkan jendela CMD hitam saat dijalankan.)
echo.
cargo build --release
if errorlevel 1 (
    echo.
    echo [ERROR] Build gagal. Periksa pesan error di atas.
    pause
    exit /b 1
)

set "SRC=%~dp0target\release\cf-tunnel-toggle.exe"
set "DIST_DIR=%~dp0dist"
set "DEST=%DIST_DIR%\cf-tunnel-toggle.exe"

if not exist "%SRC%" (
    echo [ERROR] File hasil build tidak ditemukan: %SRC%
    pause
    exit /b 1
)

echo [2/2] Menyalin hasil build ke folder dist\...
if not exist "%DIST_DIR%" mkdir "%DIST_DIR%"
copy /y "%SRC%" "%DEST%" >nul

for %%F in ("%DEST%") do set "FILESIZE=%%~zF"
echo.
echo ========================================================
echo   BUILD BERHASIL!
echo   File EXE siap pakai:
echo   %DEST%
echo   Ukuran: !FILESIZE! bytes
echo ========================================================
echo.
echo File EXE tersebut sudah bisa dipindahkan/dijalankan sendiri di Windows 11.
echo (cloudflared.exe bisa didownload otomatis dari dalam aplikasi saat pertama dibuka.)
echo.
set /p "OPEN_DIR=Buka folder dist sekarang? (Y/N): "
if /i "!OPEN_DIR!"=="Y" explorer "%DIST_DIR%"

pause
exit /b 0
