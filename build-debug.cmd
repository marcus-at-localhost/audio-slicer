@echo off
rem Builds Vinyl Slicer (debug version, for trying) from wherever this file is started.
cd /d "%~dp0"
echo Building Vinyl Slicer (debug) in %cd% ...
cargo build
if errorlevel 1 (
    echo.
    echo Build failed. Read the messages above.
) else (
    echo.
    echo Done. The program is at: %cd%\target\debug\vinyl-slicer.exe
)
pause
