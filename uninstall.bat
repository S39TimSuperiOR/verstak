@echo off
chcp 65001 >nul
setlocal
set "DEST=%LOCALAPPDATA%\Programs\Verstak"
rem Поставлен установщиком (Verstak-Setup.exe) — удаляем его же средством, оно уберёт и запись в «Приложениях»
if exist "%DEST%\unins000.exe" ( start "" "%DEST%\unins000.exe" & exit /b 0 )
echo Удаление Верстака с этого компьютера.
echo Будут удалены: программа в %DEST%, ярлык в меню Пуск и автозапуск.
echo Настройки, шаблоны и резервные копии в %APPDATA%\Verstak останутся.
echo Твои проекты и файлы не затрагиваются.
echo.
choice /C YN /M "Удалить программу? Y - да, N - нет"
if errorlevel 2 exit /b 0
taskkill /IM Verstak.exe /F >nul 2>nul
timeout /t 1 /nobreak >nul
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v Verstak /f >nul 2>nul
del "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Verstak.lnk" >nul 2>nul
del "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Верстак.lnk" >nul 2>nul
if exist "%DEST%" rmdir /S /Q "%DEST%"
echo.
echo Готово. Чтобы убрать и настройки — удали вручную папку %APPDATA%\Verstak
pause
