@echo off
rem Builds Vinyl Slicer (release version) from wherever this file is started.
cd /d "%~dp0"
echo Building Vinyl Slicer in %cd% ...
cargo build --release
if errorlevel 1 (
    echo.
    echo Build failed. Read the messages above.
) else (
    echo.
    echo Done. The program is at: %cd%\target\release\vinyl-slicer.exe
)
pause
