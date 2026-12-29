; Установщик Верстака для Windows (Inno Setup 6).
; Собирается автоматически на GitHub Actions (.github/workflows/release.yml):
;   ISCC.exe /DAppVersion=1.1.0 installer\verstak.iss
; Ставит программу для текущего пользователя, права администратора не нужны.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define AppName "Верстак"
#define AppExe "Verstak.exe"
#define Repo "https://github.com/S39TimSuperiOR/verstak"

[Setup]
; постоянный идентификатор: по нему новая версия ставится поверх старой
AppId={{5517B47B-A4F4-48FB-B8AB-77E74183CB89}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Timur Nishanbayev
AppPublisherURL={#Repo}
AppSupportURL={#Repo}/issues
AppUpdatesURL={#Repo}/releases
VersionInfoVersion={#AppVersion}
VersionInfoProductName=Verstak
DefaultDirName={localappdata}\Programs\Verstak
DisableDirPage=auto
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=Verstak-Setup-{#AppVersion}
SetupIconFile=..\assets\verstak.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Верстак работает в фоне — закрываем его сами перед заменой файлов (см. [Code])
CloseApplications=no
RestartApplications=no

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "Запускать вместе с Windows — язычок всегда у края экрана"; GroupDescription: "Дополнительно:"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "Дополнительно:"

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\verstak.exe"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
; PDFium — движок PDF для просмотра (скачивается при сборке релиза)
Source: "..\dist\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; ярлык от старой установки через build.bat
Type: files; Name: "{userprograms}\Verstak.lnk"

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; Comment: "Помощник для проектов"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Comment: "Помощник для проектов"; Tasks: desktopicon

[Registry]
; автозапуск для текущего пользователя; удаляется вместе с программой
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Verstak"; ValueData: """{app}\{#AppExe}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#AppExe}"; Description: "Запустить Верстак"; Flags: nowait postinstall skipifsilent
; тихое обновление из самого Верстака: запустить новую версию сразу
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: WizardSilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM {#AppExe}"; Flags: runhidden; RunOnceId: "StopVerstak"

[Messages]
ru.WelcomeLabel2=Будет установлен [name/ver].%n%nВерстак — панель у правого края экрана со всеми твоими проектами: поиск, просмотр PDF, 3D и плат, полка файлов, GitHub и резервная копия на флешку.%n%nПроекты и настройки не затрагиваются.

[Code]
var
  Closed, Installed: Boolean;

// Верстак мог быть запущен — закрываем, иначе Windows не даст заменить exe
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  if Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
    Closed := ResultCode = 0;
  Sleep(600);
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

// Установка сорвалась (файл занят, не пустил антивирус, нажали «Отмена») — открываем снова тот Верстак, который закрыли
procedure DeinitializeSetup();
var
  ResultCode: Integer;
begin
  if Closed and not Installed then
    Exec(ExpandConstant('{app}\{#AppExe}'), '', '', SW_SHOWNORMAL, ewNoWait, ResultCode);
end;
