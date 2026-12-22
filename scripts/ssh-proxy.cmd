@echo off
"%~dp0avd.exe" --ssh-proxy
if errorlevel 1 pause
