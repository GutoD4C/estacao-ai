; Inno Setup Script para Estação-ai (Windows 10 e Windows 11 - 64-bit)
; Instala e configura tudo automaticamente (MCP, hooks, skills, serviço de login,
; modelos locais e atalhos na Área de Trabalho / Menu Iniciar) sem precisar de comandos.
#ifndef MyAppVersion
  #define MyAppVersion "1.8.12"
#endif

[Setup]
AppId={{8D4E6C1F-42B9-4E83-9C35-E57AC40A19B1}
AppName=Estação-ai
AppVersion={#MyAppVersion}
AppPublisher=GutoD4C
AppPublisherURL=https://github.com/GutoD4C/estacao-ai
DefaultDirName={localappdata}\Programs\estacao-ai
DefaultGroupName=Estação-ai
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.10240
CloseApplications=force
CloseApplicationsFilter=estacao-ai.exe,estacao-ai-desktop.exe,ai-memory.exe
OutputDir=..\..\target\packages
OutputBaseFilename=Estacao-ai-Setup-win10-11-x64
SetupIconFile=estacao-ai.ico
UninstallDisplayIcon={app}\estacao-ai.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[InstallDelete]
Type: files; Name: "{app}\*.old"
Type: files; Name: "{app}\*.new"
Type: files; Name: "{app}\*.anterior-*"
Type: files; Name: "{app}\*.bak"
Type: files; Name: "{app}\*.tmp"
Type: files; Name: "{app}\estacao-ai-desktop.exe"
Type: files; Name: "{app}\ai-memory.exe"
Type: files; Name: "{app}\*.dll"
Type: filesandordirs; Name: "{app}\hooks"
Type: filesandordirs; Name: "{app}\scripts"
Type: filesandordirs; Name: "{localappdata}\Programs\ai-memory"
Type: filesandordirs; Name: "{localappdata}\Programs\estacao-ai-desktop"
Type: files; Name: "{group}\ai-memory.lnk"
Type: files; Name: "{group}\AI Memory.lnk"
Type: files; Name: "{autodesktop}\ai-memory.lnk"
Type: files; Name: "{autodesktop}\AI Memory.lnk"

[Files]
Source: "..\..\target\release\estacao-ai.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "estacao-ai.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\iniciar.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\hooks\*"; DestDir: "{app}\hooks"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\..\scripts\*"; DestDir: "{app}\scripts"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Estação-ai"; Filename: "{app}\estacao-ai.exe"; Parameters: "app"; IconFilename: "{app}\estacao-ai.ico"; Comment: "Abrir Estação I.A no navegador"
Name: "{autodesktop}\Estação-ai"; Filename: "{app}\estacao-ai.exe"; Parameters: "app"; IconFilename: "{app}\estacao-ai.ico"; Comment: "Abrir Estação I.A no navegador"

[Run]
; O iniciador configura a primeira execução e abre a Estação I.A em uma guia do navegador padrão.
Filename: "{app}\estacao-ai.exe"; Parameters: "app"; Description: "Abrir Estação I.A no navegador"; Flags: nowait postinstall skipifsilent runhidden

[UninstallRun]
; Remove hooks, MCP, skills e entrada de login antes de remover o executável,
; evitando hooks quebrados em Antigravity, Codex, Claude Code, Gemini etc. (preserva dados).
Filename: "{app}\estacao-ai.exe"; Parameters: "uninstall --apply --yes"; Flags: runhidden; RunOnceId: "EstacaoAiUninstallWiring"

[Code]
var
  ReiniciarSupervisor: Boolean;

procedure EncerrarProcessosAntigos();
var
  Codigo: Integer;
begin
  Exec('taskkill.exe', '/F /IM estacao-ai.exe /T', '', SW_HIDE, ewWaitUntilTerminated, Codigo);
  Exec('taskkill.exe', '/F /IM estacao-ai-desktop.exe /T', '', SW_HIDE, ewWaitUntilTerminated, Codigo);
  Exec('taskkill.exe', '/F /IM ai-memory.exe /T', '', SW_HIDE, ewWaitUntilTerminated, Codigo);
end;

function ExtrairCaminhoDesinstalador(const Comando: String): String;
var
  S: String;
  PosAspas: Integer;
begin
  S := Trim(Comando);
  if S = '' then begin
    Result := '';
    Exit;
  end;
  if S[1] = '"' then begin
    Delete(S, 1, 1);
    PosAspas := Pos('"', S);
    if PosAspas > 0 then
      Result := Copy(S, 1, PosAspas - 1)
    else
      Result := S;
  end else begin
    PosAspas := Pos(' ', S);
    if PosAspas > 0 then
      Result := Copy(S, 1, PosAspas - 1)
    else
      Result := S;
  end;
end;

procedure ExecutarDesinstaladorSeExistir(const RootKey: Integer; const SubKey: String; const IgnorarSeMesmaPasta: Boolean);
var
  Cmd, ExePath, InstallLoc, AppAtual: String;
  Codigo: Integer;
begin
  if not RegKeyExists(RootKey, SubKey) then Exit;
  if IgnorarSeMesmaPasta then begin
    AppAtual := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
    if RegQueryStringValue(RootKey, SubKey, 'InstallLocation', InstallLoc) then begin
      if CompareText(RemoveBackslashUnlessRoot(Trim(InstallLoc)), AppAtual) = 0 then Exit;
    end;
    if RegQueryStringValue(RootKey, SubKey, 'Inno Setup: App Path', InstallLoc) then begin
      if CompareText(RemoveBackslashUnlessRoot(Trim(InstallLoc)), AppAtual) = 0 then Exit;
    end;
  end;
  Cmd := '';
  if not RegQueryStringValue(RootKey, SubKey, 'QuietUninstallString', Cmd) then
    RegQueryStringValue(RootKey, SubKey, 'UninstallString', Cmd);
  ExePath := ExtrairCaminhoDesinstalador(Cmd);
  if (ExePath <> '') and FileExists(ExePath) then
    Exec(ExePath, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Codigo);
end;

procedure LimparGlob(const DirPath, Pattern, ExcetoCaminho: String);
var
  FindRec: TFindRec;
  FullPath: String;
begin
  if not DirExists(DirPath) then Exit;
  if FindFirst(AddBackslash(DirPath) + Pattern, FindRec) then begin
    try
      repeat
        if (FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY) = 0 then begin
          FullPath := AddBackslash(DirPath) + FindRec.Name;
          if (ExcetoCaminho = '') or (CompareText(FullPath, ExcetoCaminho) <> 0) then
            DeleteFile(FullPath);
        end;
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
end;

procedure LimparBinariosLegadosUsuario();
var
  Perfil, CargoBin, LocalBin, TempDir, SrcExe: String;
begin
  Perfil := GetEnv('USERPROFILE');
  if Perfil <> '' then begin
    CargoBin := AddBackslash(Perfil) + '.cargo\bin';
    LimparGlob(CargoBin, 'estacao-ai.exe*', '');
    LimparGlob(CargoBin, 'ai-memory.exe*', '');
    LocalBin := AddBackslash(Perfil) + '.local\bin';
    LimparGlob(LocalBin, 'estacao-ai.exe*', '');
    LimparGlob(LocalBin, 'ai-memory.exe*', '');
  end;
  TempDir := ExpandConstant('{tmp}');
  SrcExe := ExpandConstant('{srcexe}');
  LimparGlob(ExtractFileDir(TempDir), 'estacao-update-*.exe', SrcExe);
  LimparGlob(GetEnv('TEMP'), 'estacao-update-*.exe', SrcExe);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Pasta, Estado: String;
  I: Integer;
begin
  Result := '';
  Pasta := ExpandConstant('{localappdata}\estacao-ai\');
  Estado := Pasta + 'service-host.json';
  if FileExists(Estado) then
  begin
    ReiniciarSupervisor := True;
    if SaveStringToFile(Pasta + 'service-host.stop', 'stop', False) then
      for I := 1 to 100 do begin
        if not FileExists(Estado) then begin
          ReiniciarSupervisor := True;
          Break;
        end;
        Sleep(100);
      end;
  end;
  EncerrarProcessosAntigos();
  ExecutarDesinstaladorSeExistir(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\ai-memory_is1', False);
  ExecutarDesinstaladorSeExistir(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\ai-memory_is1', False);
  ExecutarDesinstaladorSeExistir(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\estacao-ai-desktop_is1', False);
  ExecutarDesinstaladorSeExistir(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\estacao-ai-desktop_is1', False);
  ExecutarDesinstaladorSeExistir(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8D4E6C1F-42B9-4E83-9C35-E57AC40A19B1}_is1', True);
  ExecutarDesinstaladorSeExistir(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8D4E6C1F-42B9-4E83-9C35-E57AC40A19B1}_is1', True);
  LimparBinariosLegadosUsuario();
end;

procedure RestaurarSupervisor();
var
  Codigo: Integer;
begin
  if ReiniciarSupervisor and WizardSilent() then
    if Exec(ExpandConstant('{app}\estacao-ai.exe'), 'service-host', '', SW_HIDE, ewNoWait, Codigo) then
      ReiniciarSupervisor := False;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then RestaurarSupervisor();
end;

procedure DeinitializeSetup();
begin
  RestaurarSupervisor();
end;
