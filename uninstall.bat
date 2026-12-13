@echo off
setlocal
title Uninstall Tabscape

echo.
echo  This removes Tabscape and everything it saved on this PC:
echo    - its settings          %APPDATA%\Tabscape
echo    - "Start with Windows"
echo    - Tabscape.exe in this folder, if it's here
echo.
choice /c YN /m " Uninstall Tabscape"
if errorlevel 2 exit /b

echo.
taskkill /im Tabscape.exe /f >nul 2>&1
timeout /t 1 /nobreak >nul
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v Tabscape /f >nul 2>&1
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v WinOverview /f >nul 2>&1
rmdir /s /q "%APPDATA%\Tabscape" >nul 2>&1
rmdir /s /q "%LOCALAPPDATA%\Tabscape" >nul 2>&1
if exist "%~dp0Tabscape.exe" del /q "%~dp0Tabscape.exe" >nul 2>&1

echo  Tabscape has been uninstalled. You can delete this file now.
echo.
pause
