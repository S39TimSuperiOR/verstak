@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0"
rem Куда ставится программа: %LOCALAPPDATA%\Programs\Verstak (права администратора не нужны)
set "DEST=%LOCALAPPDATA%\Programs\Verstak"

rem Сборка релиза на GitHub: описание лежит в installer\release.yml, GitHub ищет его в .github\workflows
if exist "installer\release.yml" (
  if not exist ".github\workflows" mkdir ".github\workflows"
  copy /Y "installer\release.yml" ".github\workflows\release.yml" >nul
)

where cargo >nul 2>nul || (echo Rust не найден. Установите с https://rustup.rs и запустите снова. & pause & exit /b 1)
echo [1/4] Обновляю Rust до последней стабильной версии...
where rustup >nul 2>nul && rustup update stable

echo [2/4] Собираю Верстак, первый раз это несколько минут...
rem Статическая C-библиотека: exe запускается и на чистой Windows (например, с флешки после переустановки)
set "RUSTFLAGS=-C target-feature=+crt-static"
rem -j 2: не больше двух компиляторов сразу — иначе на ноутбуке кончается память
cargo build --release --target x86_64-pc-windows-msvc -j 2
if errorlevel 1 (
  echo.
  echo Сборка упала. Если выше есть "Файл подкачки слишком мал" или "out of memory" — не хватило памяти.
  echo Пробую ещё раз, по одному файлу: медленнее, но памяти нужно меньше...
  cargo build --release --target x86_64-pc-windows-msvc -j 1 || (echo. & echo Не вышло и так. Закрой тяжёлые программы, проверь место на диске C: и попробуй снова. Не помогло - напиши в Issues на GitHub, приложи текст ошибки. & pause & exit /b 1)
)

echo [3/4] Устанавливаю в %DEST%
if not exist "%DEST%" mkdir "%DEST%"
rem PDFium (движок PDF из Chrome) нужен для просмотра PDF — берём уже скачанный или скачиваем один раз
if not exist "%DEST%\pdfium.dll" if exist "%~dp0pdfium.dll" copy /Y "%~dp0pdfium.dll" "%DEST%\pdfium.dll" >nul
if not exist "%DEST%\pdfium.dll" (
  echo Скачиваю PDFium для просмотра PDF...
  pushd "%TEMP%"
  curl -L --fail -o pdfium-win-x64.tgz https://github.com/bblanchon/pdfium-binaries/releases/latest/download/pdfium-win-x64.tgz && tar -xzf pdfium-win-x64.tgz bin/pdfium.dll && move /Y bin\pdfium.dll "%DEST%\pdfium.dll" >nul
  if exist pdfium-win-x64.tgz del pdfium-win-x64.tgz
  if exist bin rmdir bin
  popd
  if not exist "%DEST%\pdfium.dll" echo Не удалось скачать PDFium — PDF будут открываться во внешней программе.
)
rem Верстак работает в фоне: закрываем его, чтобы заменить exe
taskkill /IM Verstak.exe /F >nul 2>nul
timeout /t 1 /nobreak >nul
copy /Y target\x86_64-pc-windows-msvc\release\verstak.exe "%DEST%\Verstak.exe" >nul || (echo Не удалось заменить Verstak.exe — закрой Верстак и запусти снова. & pause & exit /b 1)

echo [4/4] Ярлык в меню Пуск: Верстак
set "LNKNAME=Верстак"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$p=[Environment]::GetFolderPath('Programs'); Remove-Item -LiteralPath ($p+'\Verstak.lnk') -ErrorAction SilentlyContinue; $s=(New-Object -ComObject WScript.Shell).CreateShortcut($p+'\'+$env:LNKNAME+'.lnk'); $s.TargetPath=$env:DEST+'\Verstak.exe'; $s.WorkingDirectory=$env:DEST; $s.IconLocation=$env:DEST+'\Verstak.exe,0'; $s.Description='Verstak'; $s.Save()" >nul 2>nul

start "" "%DEST%\Verstak.exe"
echo.
echo Готово: Верстак установлен и запущен.
echo  - найти в меню Пуск: Верстак
echo  - показать панель: язычок у правого края экрана или Ctrl+Alt+Space
echo  - автозапуск с Windows: Настройки в Верстаке
if exist "%~dp0Verstak.exe" echo  - старый Verstak.exe в папке проекта больше не нужен, его можно удалить вручную
pause
