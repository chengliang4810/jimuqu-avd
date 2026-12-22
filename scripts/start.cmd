@echo off
cd /d "%~dp0"
"%~dp0avd.exe" --interactive
if errorlevel 1 pause
