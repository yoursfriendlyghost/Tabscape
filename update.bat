@echo off
rem Update Tabscape from a zip of new files: drop the zip on this file, or just double-click
rem it to use the newest Tabscape*.zip in Downloads (or in this folder).
rem It backs up the files it replaces, closes Tabscape, builds, and starts the new one.
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0update.ps1" %*
if errorlevel 1 pause
