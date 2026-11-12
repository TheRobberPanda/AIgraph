@echo off
rem Start AIGraph in dev mode from the rust branch checkout this file sits in.
rem Double-click, or run from a terminal. Extra args go to `tauri dev`.

cd /d "%~dp0"

for /f "delims=" %%b in ('git branch --show-current 2^>nul') do set "BRANCH=%%b"
echo AIGraph dev start - branch: %BRANCH%

where npm >nul 2>nul
if errorlevel 1 (
  echo npm not found. Install Node.js LTS first.
  pause
  exit /b 1
)

if not exist node_modules (
  echo node_modules missing - running npm install...
  call npm install
  if errorlevel 1 (
    echo npm install failed.
    pause
    exit /b 1
  )
)

call npm run tauri dev -- %*
if errorlevel 1 pause
