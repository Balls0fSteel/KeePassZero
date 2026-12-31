; The setup program of VaultBadger for Windows: NSIS 3, x64 or arm64, English (D46).
; tools/windows/package.ps1 builds it; what it does for the user is in docs/WINDOWS.md.
;
;   makensis /DVERSION=1.0.0 /DARCH=x64 /DAPP=<exe> /DPROXY=<exe> /DUPDATER=<exe>
;     /DOUTFILE=<setup exe> packaging\windows\vaultbadger.nsi
;
; - For one user (the default) it installs into %LOCALAPPDATA%\Programs\VaultBadger without
;   administrator rights; for all users into Program Files. It runs as the user, and starts
;   itself again as administrator when all users is chosen.
; - An installation is its key under Uninstall: HKCU for one user, HKLM for all. A later setup
;   finds that key and installs over it in the same place. The updater goes by it, too
;   (crates/update/src/windows/place.rs).
; - Nothing that runs is ended. An open VaultBadger gets Retry / Cancel. The browser helper and
;   the updater can be in use for as long as a browser is open: they are moved aside.
; - Files are unpacked beside the old ones first and then take their place, the app before the
;   others, so a full disk or an app in use leaves the old version as it was.
; - Databases, their backups and unsaved changes are never touched, not by the uninstaller
;   either.
;
; Switches besides /S and /D=<folder> (last) of NSIS:
;   /CURRENTUSER, /ALLUSERS  for whom, without asking (else: as the installation that is there)
;   /DESKTOPSHORTCUT         a desktop shortcut in a silent installation
;   /UPDATE=<process>        an update by the app: wait up to a minute for that process to end,
;                            and start VaultBadger afterwards whether it worked or not. With /S.
;   /MARK=<handle>           with it: the sign that keeps VaultBadger from starting meanwhile, held
;                            from the updater on and closed before VaultBadger is started
; Internal, for the copy with administrator rights: /ELEVATED, /CONTINUE.
;
; /DREHEARSE makes a setup for tools\windows\test-setup.ps1 only: started as administrator, it
; acts as if it were not and starts the copy with administrator rights, without a question.

Unicode true

!macro REQUIRE NAME
  !ifndef ${NAME}
    !error "${NAME} is not set: use tools\windows\package.ps1"
  !endif
!macroend
!insertmacro REQUIRE VERSION
!insertmacro REQUIRE ARCH
!insertmacro REQUIRE APP
!insertmacro REQUIRE PROXY
!insertmacro REQUIRE UPDATER
!insertmacro REQUIRE OUTFILE
!if "${ARCH}" != "x64"
!if "${ARCH}" != "arm64"
  !error "ARCH is ${ARCH}: x64 or arm64"
!endif
!endif

!define ROOT "${__FILEDIR__}\..\.."
!define ICON "${__FILEDIR__}\VaultBadger.ico"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\KeePassZero"
!define PROGID "KeePassZero.kdbx"
; How the copy with administrator rights says that it is done and the box for the settings was ticked.
!define DONE_WITH_DATA 100
!define SITE "https://balls0fsteel.github.io/KeePassZero/"
!define RELEASES "https://github.com/Balls0fSteel/KeePassZero/releases"
; Windows wants four numbers: 1.0.0-beta.4 is 1.0.0.0.
!searchparse "${VERSION}-" "" VERSION_MAJOR "." VERSION_MINOR "." VERSION_PATCH "-"
!define VERSION_QUAD "${VERSION_MAJOR}.${VERSION_MINOR}.${VERSION_PATCH}.0"

Name "VaultBadger"
OutFile "${OUTFILE}"
RequestExecutionLevel user
; Not lzma: NSIS has that module under the Common Public License, all else under zlib's.
SetCompressor /SOLID zlib
; A file that cannot be written ends the installation; it is not left out.
AllowSkipFiles off
ManifestDPIAware true
ManifestSupportedOS Win10
BrandingText "VaultBadger ${VERSION}"

!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include Sections.nsh
!include WinVer.nsh
!include x64.nsh
!include nsDialogs.nsh
!include Integration.nsh

Var Mode       ; "user" or "all"
Var ModeFixed  ; 1: a switch or the installation found decided it (no Users page)
Var IsAdmin    ; 1: this process has administrator rights
Var Elevated   ; 1: started by another copy of itself
Var Continue   ; 1: that copy showed the first pages already
Var DirGiven   ; 1: /D= chose the folder
Var GivenDir
Var PrevDir    ; the installation that is there, if any
Var Upgrade    ; 1: installing over it
Var OptDesktop ; 1: /DESKTOPSHORTCUT
Var UpdatePid  ; /UPDATE=; "" otherwise
Var UpdateMark ; /MARK=; "" otherwise
Var UsersMe
Var UsersAll
Var AppExe
Var RelayExe
Var UpdateExe
Var HelperPrefix

; Every user's autostart and browser registration must keep working, including users
; who are not signed in during an all-users upgrade. Only the two fixed layouts are
; accepted. Never take a program name from the registry.
!macro PROGRAM_NAMES
  StrCpy $AppExe "VaultBadger.exe"
  StrCpy $HelperPrefix "vaultbadger"
  ReadRegStr $0 SHCTX "${UNINST_KEY}" "DisplayIcon"
  ${If} $0 == "$INSTDIR\KeePassZero.exe,0"
    StrCpy $AppExe "KeePassZero.exe"
    StrCpy $HelperPrefix "keepasszero"
  ${EndIf}
  StrCpy $RelayExe "$HelperPrefix-proxy.exe"
  StrCpy $UpdateExe "$HelperPrefix-updater.exe"
!macroend

;--------------------------------
; Pages

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${ROOT}\packaging\windows\setup-side.bmp"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfContinue
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShieldOff
!insertmacro MUI_PAGE_LICENSE "${ROOT}\LICENSE.md"
Page custom UsersPage UsersPageLeave
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfUpgrade
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchApp
!insertmacro MUI_PAGE_FINISH

; %LOCALAPPDATA% as it is: for all users, $LOCALAPPDATA is another folder here.
!define MUI_UNCONFIRMPAGE_TEXT_TOP "VaultBadger will be removed from this PC. Your databases, backups and unsaved changes stay. Your backups are in %LOCALAPPDATA%\KeePassZero\Backups."
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

VIProductVersion "${VERSION_QUAD}"
VIFileVersion "${VERSION_QUAD}"
VIAddVersionKey "ProductName" "VaultBadger"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "VaultBadger setup"
VIAddVersionKey "LegalCopyright" "PolyForm Noncommercial 1.0.0"

;--------------------------------
; Shared by the installer and the uninstaller

; Starts $R2, a copy of this program, as administrator with $0 as its arguments and waits for it: $1 is
; its exit code, or "" when it did not start (the question of Windows was answered with No).
!macro RUN_ELEVATED UN
Function ${UN}RunElevated
  StrCpy $1 ""
  ; SHELLEXECUTEINFO with SEE_MASK_NOCLOSEPROCESS, for the process to wait for
  System::Call '*(&l4, i 0x40, p $HWNDPARENT, t "runas", t "$R2", t "$0", p 0, i 1, p, p, p, p, i, p, p) p .r2'
  ; W by name: shell32 has a function without a letter, too, which takes ANSI text.
  System::Call 'shell32::ShellExecuteExW(p r2) i .r3'
  ${If} $3 <> 0
    System::Call '*$2(i, i, p, p, p, p, p, i, p, p, p, p, i, p, p .r3)'
    System::Call 'kernel32::WaitForSingleObject(p r3, i -1)'
    System::Call 'kernel32::GetExitCodeProcess(p r3, *i .r1)'
    System::Call 'kernel32::CloseHandle(p r3)'
  ${EndIf}
  System::Free $2
FunctionEnd
!macroend
!insertmacro RUN_ELEVATED ""
!insertmacro RUN_ELEVATED "un."

; Goes on once VaultBadger is closed. A running program cannot be opened for writing. An update
; cannot ask, so it waits some seconds: the app or a virus scanner may be about to let go.
; The app can run without a window, with only its icon beside the clock. It is never ended by
; force: a database may be open in it. After Retry, too, it gets two seconds to end.
!macro APP_CLOSED UN
Function ${UN}AppClosed
  StrCpy $4 ""
  ${If} $Mode == all
    StrCpy $4 "$\r$\n$\r$\nIf another user of this PC is signed in, VaultBadger may be open there, too."
  ${EndIf}
  StrCpy $3 0
  ${IfNot} ${Silent}
    StrCpy $3 30
  ${EndIf}
  again:
  ${If} ${FileExists} "$INSTDIR\$AppExe"
    ClearErrors
    FileOpen $2 "$INSTDIR\$AppExe" a
    ${If} ${Errors}
      ${If} $3 < 30
        IntOp $3 $3 + 1
        Sleep 500
        Goto again
      ${EndIf}
      StrCpy $3 26
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "VaultBadger is open. Close all of its windows, then choose Retry.$\r$\n$\r$\nIf its icon is still beside the clock, right-click the icon and choose Quit VaultBadger.$4" /SD IDCANCEL IDRETRY again
      Abort "VaultBadger is open."
    ${EndIf}
    FileClose $2
  ${EndIf}
FunctionEnd
!macroend
!insertmacro APP_CLOSED ""
!insertmacro APP_CLOSED "un."

; What an earlier setup moved aside or left behind, unless it is still in use.
!macro SWEEP
  Delete "$INSTDIR\$AppExe.new"
  Delete "$INSTDIR\$HelperPrefix-*.exe.new"
  Delete "$INSTDIR\LICENSE.md.new"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.md.new"
  Delete "$INSTDIR\uninstall.exe.new"
  Delete "$INSTDIR\$HelperPrefix-*.exe.old*"
!macroend

!macro IS_ADMIN
  UserInfo::GetAccountType
  Pop $0
  StrCpy $IsAdmin 0
  ${If} $0 == "Admin"
    StrCpy $IsAdmin 1
  ${EndIf}
!ifdef REHEARSE
  ${If} $Elevated != 1
    StrCpy $IsAdmin 0
  ${EndIf}
!endif
!macroend

; Explorer reads the file types again.
!macro TYPES_CHANGED
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
!macroend

;--------------------------------
; Installer

; Puts $INSTDIR\$0.new in the place of $INSTDIR\$0, in one step where Windows can. A program in
; use can be renamed but not replaced: it is moved aside and removed by a later setup.
Function TakePlace
  ; MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
  System::Call 'kernel32::MoveFileEx(t "$INSTDIR\$0.new", t "$INSTDIR\$0", i 9) i .r1'
  ${If} $1 <> 0
    Return
  ${EndIf}
  ${If} $0 != "$AppExe"
    StrCpy $2 0
    ${While} ${FileExists} "$INSTDIR\$0.old$2"
      IntOp $2 $2 + 1
    ${EndWhile}
    System::Call 'kernel32::MoveFileEx(t "$INSTDIR\$0", t "$INSTDIR\$0.old$2", i 8) i .r1'
    ${If} $1 <> 0
      System::Call 'kernel32::MoveFileEx(t "$INSTDIR\$0.new", t "$INSTDIR\$0", i 9) i .r1'
      ${If} $1 <> 0
        Return
      ${EndIf}
      System::Call 'kernel32::MoveFileEx(t "$INSTDIR\$0.old$2", t "$INSTDIR\$0", i 8)'
    ${EndIf}
  ${EndIf}
  MessageBox MB_ICONSTOP "$INSTDIR\$0 could not be replaced. Close VaultBadger and your browser, then run the setup again." /SD IDOK
  Abort "$0 could not be replaced."
FunctionEnd

!macro TAKE_PLACE FILE
  StrCpy $0 "${FILE}"
  Call TakePlace
!macroend

Section "VaultBadger" SecMain
  SectionIn RO
  Call AppClosed
  SetOutPath "$INSTDIR"
  !insertmacro SWEEP
  File "/oname=$AppExe.new" "${APP}"
  File "/oname=$RelayExe.new" "${PROXY}"
  File "/oname=$UpdateExe.new" "${UPDATER}"
  File "/oname=LICENSE.md.new" "${ROOT}\LICENSE.md"
  File "/oname=THIRD-PARTY-NOTICES.md.new" "${ROOT}\THIRD-PARTY-NOTICES.md"
  ClearErrors
  WriteUninstaller "$INSTDIR\uninstall.exe.new"
  ${If} ${Errors}
    MessageBox MB_ICONSTOP "The files could not be written to $INSTDIR." /SD IDOK
    Abort "The files could not be written."
  ${EndIf}
  Call AppClosed
  !insertmacro TAKE_PLACE "$AppExe"
  !insertmacro TAKE_PLACE "$UpdateExe"
  !insertmacro TAKE_PLACE "$RelayExe"
  !insertmacro TAKE_PLACE "LICENSE.md"
  !insertmacro TAKE_PLACE "THIRD-PARTY-NOTICES.md"
  !insertmacro TAKE_PLACE "uninstall.exe"
  CreateShortcut "$SMPROGRAMS\VaultBadger.lnk" "$INSTDIR\$AppExe"

  ; "Open with" for databases. The program that opens them now stays the one that does.
  WriteRegStr SHCTX "Software\Classes\${PROGID}" "" "KeePass database"
  WriteRegStr SHCTX "Software\Classes\${PROGID}\DefaultIcon" "" "$INSTDIR\$AppExe,0"
  WriteRegStr SHCTX "Software\Classes\${PROGID}\shell\open" "FriendlyAppName" "VaultBadger"
  WriteRegStr SHCTX "Software\Classes\${PROGID}\shell\open\command" "" '"$INSTDIR\$AppExe" "%1"'
  WriteRegStr SHCTX "Software\Classes\.kdbx\OpenWithProgids" "${PROGID}" ""
  !insertmacro TYPES_CHANGED

  ; Settings > Apps. SHCTX is HKCU or HKLM, as SetShellVarContext says.
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayName" "VaultBadger"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr SHCTX "${UNINST_KEY}" "Publisher" "Balls0fSteel"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\$AppExe,0"
  WriteRegStr SHCTX "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr SHCTX "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr SHCTX "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr SHCTX "${UNINST_KEY}" "URLInfoAbout" "${SITE}"
  WriteRegStr SHCTX "${UNINST_KEY}" "URLUpdateInfo" "${RELEASES}"
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD SHCTX "${UNINST_KEY}" "EstimatedSize" $0
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\VaultBadger.lnk" "$INSTDIR\$AppExe"
SectionEnd

Section "-Finish"
  ${If} $AppExe == "KeePassZero.exe"
    Delete "$SMPROGRAMS\KeePassZero.lnk"
    Delete "$DESKTOP\KeePassZero.lnk"
  ${EndIf}
  ; Unticked over an earlier installation: its shortcut goes.
  ${If} $Upgrade == 1
  ${AndIfNot} ${SectionIsSelected} ${SecDesktop}
    Delete "$DESKTOP\VaultBadger.lnk"
  ${EndIf}
SectionEnd

Function .onInit
  SetRegView 64
  StrCpy $0 0
  ${If} ${AtLeastWin10}
  ${AndIf} ${AtLeastBuild} 17763
!if "${ARCH}" == "arm64"
    ${If} ${IsNativeARM64}
      StrCpy $0 1
    ${EndIf}
!else
    ; Windows 11 runs x64 programs on ARM, too.
    ${If} ${IsNativeAMD64}
      StrCpy $0 1
    ${ElseIf} ${IsNativeARM64}
    ${AndIf} ${AtLeastWin11}
      StrCpy $0 1
    ${EndIf}
!endif
  ${EndIf}
  ${If} $0 <> 1
!if "${ARCH}" == "arm64"
    MessageBox MB_ICONSTOP "This setup is for Windows on ARM (Windows 10 version 1809 or later). Most PCs need the x64 setup." /SD IDOK
!else
    MessageBox MB_ICONSTOP "VaultBadger needs 64-bit Windows 10 version 1809 or later, or Windows 11." /SD IDOK
!endif
    SetErrorLevel 1
    Quit
  ${EndIf}

  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/ELEVATED" $R1
  ${IfNot} ${Errors}
    StrCpy $Elevated 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/CONTINUE" $R1
  ${IfNot} ${Errors}
    StrCpy $Continue 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/CURRENTUSER" $R1
  ${IfNot} ${Errors}
    StrCpy $Mode user
    StrCpy $ModeFixed 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/ALLUSERS" $R1
  ${IfNot} ${Errors}
    StrCpy $Mode all
    StrCpy $ModeFixed 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/DESKTOPSHORTCUT" $R1
  ${IfNot} ${Errors}
    StrCpy $OptDesktop 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/MARK=" $R1
  ${IfNot} ${Errors}
    StrCpy $UpdateMark $R1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/UPDATE=" $R1
  ${IfNot} ${Errors}
    StrCpy $UpdatePid $R1
    Call WaitForApp
  ${EndIf}
  ${If} $INSTDIR != ""
    StrCpy $DirGiven 1
    StrCpy $GivenDir $INSTDIR
  ${EndIf}
  !insertmacro IS_ADMIN

  ; Without a switch, the installation that is there decides: this user's first.
  ${If} $ModeFixed != 1
    ReadRegStr $0 HKCU "${UNINST_KEY}" "InstallLocation"
    ReadRegStr $1 HKLM "${UNINST_KEY}" "InstallLocation"
    StrCpy $Mode user
    ${If} $0 != ""
      StrCpy $ModeFixed 1
    ${ElseIf} $1 != ""
      StrCpy $Mode all
      StrCpy $ModeFixed 1
    ${EndIf}
  ${EndIf}
  Call ApplyMode

  ; All users is decided already: the copy with administrator rights shows every page.
  ${If} $Mode == all
  ${AndIf} $IsAdmin != 1
    StrCpy $R1 ""
    Call Elevate
    SetErrorLevel 740 ; ERROR_ELEVATION_REQUIRED
    Quit
  ${EndIf}
  Call PresetSections
FunctionEnd

; The folders, and whether something is there already, for $Mode.
Function ApplyMode
  ${If} $Mode == all
    SetShellVarContext all
    ReadRegStr $PrevDir HKLM "${UNINST_KEY}" "InstallLocation"
    StrCpy $0 "$PROGRAMFILES64\VaultBadger"
  ${Else}
    SetShellVarContext current
    ReadRegStr $PrevDir HKCU "${UNINST_KEY}" "InstallLocation"
    StrCpy $0 "$LOCALAPPDATA\Programs\VaultBadger"
  ${EndIf}
  ${If} $DirGiven == 1
    StrCpy $INSTDIR $GivenDir
  ${ElseIf} $PrevDir != ""
    StrCpy $INSTDIR $PrevDir
  ${Else}
    StrCpy $INSTDIR $0
  ${EndIf}
  StrCpy $Upgrade 0
  ${If} $PrevDir != ""
  ${AndIf} $PrevDir == $INSTDIR
    StrCpy $Upgrade 1
  ${EndIf}
  !insertmacro PROGRAM_NAMES
FunctionEnd

; The desktop shortcut: as it is over an earlier installation, ticked in a new one, none when
; silent unless asked for.
Function PresetSections
  !insertmacro SelectSection ${SecDesktop}
  ${If} $OptDesktop != 1
    ${If} $Upgrade == 1
      ${IfNot} ${FileExists} "$DESKTOP\VaultBadger.lnk"
      ${AndIfNot} ${FileExists} "$DESKTOP\KeePassZero.lnk"
        !insertmacro UnselectSection ${SecDesktop}
      ${EndIf}
    ${ElseIf} ${Silent}
      !insertmacro UnselectSection ${SecDesktop}
    ${EndIf}
  ${EndIf}
FunctionEnd

; Runs the copy with administrator rights ($R1: more switches for it), waits for it and quits
; with its exit code. Returns only when it did not start, after saying so.
Function Elevate
  ${If} $Elevated != 1 ; no second try
    StrCpy $0 "/ELEVATED /ALLUSERS $R1"
    ${If} ${Silent}
      StrCpy $0 "/S $0"
    ${EndIf}
    ${If} $OptDesktop == 1
      StrCpy $0 "$0 /DESKTOPSHORTCUT"
    ${EndIf}
    ${If} $DirGiven == 1
      StrCpy $0 "$0 /D=$INSTDIR"
    ${EndIf}
    HideWindow
    StrCpy $R2 "$EXEPATH"
    Call RunElevated
    ; An update starts the app from this copy, which runs as the user: the new version, or the
    ; old one when it did not work.
    ${If} $UpdatePid != ""
      Call LaunchApp
    ${EndIf}
    ${If} $1 != ""
      SetErrorLevel $1
      Quit
    ${EndIf}
    BringToFront
  ${EndIf}
  MessageBox MB_ICONEXCLAMATION "Installing for all users needs an administrator." /SD IDOK
FunctionEnd

; A process that has ended already is not waited for. If it still runs after the minute,
; AppClosed deals with it.
Function WaitForApp
  ; SYNCHRONIZE
  System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i $UpdatePid) p .r0'
  ${If} $0 P<> 0
    System::Call 'kernel32::WaitForSingleObject(p r0, i 60000)'
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  ${If} $UpdatePid != ""
    Call LaunchApp
  ${EndIf}
FunctionEnd

; What was unpacked and not used goes, and an update that failed starts the version that is there.
Function .onInstFailed
  !insertmacro SWEEP
  ${If} $UpdatePid != ""
    Call LaunchApp
  ${EndIf}
FunctionEnd

Function SkipIfContinue
  ${If} $Continue == 1
    Abort
  ${EndIf}
FunctionEnd

Function SkipIfUpgrade
  ${If} $Upgrade == 1
    Abort
  ${EndIf}
FunctionEnd

; The shield of Windows on Next while it would ask for an administrator.
Function Shield
  GetDlgItem $1 $HWNDPARENT 1
  StrCpy $2 0
  ${If} $IsAdmin != 1
    ${NSD_GetState} $UsersAll $0
    ${If} $0 == ${BST_CHECKED}
      StrCpy $2 1
    ${EndIf}
  ${EndIf}
  SendMessage $1 ${BCM_SETSHIELD} 0 $2
FunctionEnd

Function ShieldOff
  GetDlgItem $1 $HWNDPARENT 1
  SendMessage $1 ${BCM_SETSHIELD} 0 0
FunctionEnd

Function UsersPage
  ${If} $ModeFixed == 1
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Who will use VaultBadger?" "Settings and backups are each user's own either way."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateRadioButton} 0 0 100% 12u "Only for &me"
  Pop $UsersMe
  ${NSD_AddStyle} $UsersMe ${WS_GROUP}
  ${NSD_CreateRadioButton} 0 18u 100% 12u "For &all users of this PC (needs an administrator, also for updates)"
  Pop $UsersAll
  ${NSD_OnClick} $UsersMe UsersClick
  ${NSD_OnClick} $UsersAll UsersClick
  ${If} $Mode == all
    ${NSD_Check} $UsersAll
  ${Else}
    ${NSD_Check} $UsersMe
  ${EndIf}
  Call Shield
  nsDialogs::Show
FunctionEnd

Function UsersClick
  Pop $0
  Call Shield
FunctionEnd

Function UsersPageLeave
  Call ShieldOff
  StrCpy $Mode user
  ${NSD_GetState} $UsersAll $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $Mode all
  ${EndIf}
  Call ApplyMode
  Call PresetSections
  ${If} $Mode == all
  ${AndIf} $IsAdmin != 1
    StrCpy $R1 "/CONTINUE"
    Call Elevate
    Call Shield
    Abort ; stay here: "only for me" still works
  ${EndIf}
FunctionEnd

; With administrator rights, Explorer starts the app, as the user who is signed in.
Function LaunchApp
  ${If} $UpdateMark != ""
    System::Call 'kernel32::CloseHandle(p $UpdateMark)'
    StrCpy $UpdateMark ""
  ${EndIf}
  ; What starts here gets this as its working folder, and would keep the uninstaller from removing it.
  SetOutPath "$WINDIR"
  ${If} $IsAdmin == 1
    Exec '"$WINDIR\explorer.exe" "$INSTDIR\$AppExe"'
  ${Else}
    Exec '"$INSTDIR\$AppExe"'
  ${EndIf}
FunctionEnd

;--------------------------------
; Uninstaller

; Deletes the program $0 of the folder, or moves it to the temporary folder while a browser
; still uses it.
Function un.DeleteProgram
  ClearErrors
  Delete "$INSTDIR\$0"
  ${If} ${Errors}
    GetTempFileName $1
    Delete "$1"
    ClearErrors
    Rename "$INSTDIR\$0" "$1"
    ${If} ${Errors}
      Delete /REBOOTOK "$INSTDIR\$0"
    ${Else}
      Delete /REBOOTOK "$1"
    ${EndIf}
  ${EndIf}
FunctionEnd

!macro DELETE_PROGRAM FILE
  StrCpy $0 "${FILE}"
  Call un.DeleteProgram
!macroend

; The downloaded updates of the user who runs this.
Function un.UserFiles
  SetShellVarContext current
  Delete "$LOCALAPPDATA\KeePassZero\update\keepasszero-setup-*"
  Delete "$LOCALAPPDATA\KeePassZero\update\vaultbadger-setup-*"
  Delete "$LOCALAPPDATA\KeePassZero\update\update.txt"
  RMDir "$LOCALAPPDATA\KeePassZero\update"
  RMDir "$LOCALAPPDATA\KeePassZero"
FunctionEnd

; By name; the backups and unsaved changes in Backups are not among them.
Function un.UserData
  SetShellVarContext current
  Delete "$LOCALAPPDATA\KeePassZero\settings.json"
  Delete "$APPDATA\KeePassZero\settings.json"
  RMDir "$APPDATA\KeePassZero"
  Delete "$LOCALAPPDATA\KeePassZero\quick\*.bin"
  Delete "$LOCALAPPDATA\KeePassZero\quick\.tmp-*"
  RMDir "$LOCALAPPDATA\KeePassZero\quick"
  RMDir "$LOCALAPPDATA\KeePassZero"
FunctionEnd

Function un.onInit
  SetRegView 64
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/ELEVATED" $R1
  ${IfNot} ${Errors}
    StrCpy $Elevated 1
  ${EndIf}
  !insertmacro IS_ADMIN

  ; For all users when the key of the PC names this folder.
  StrCpy $Mode user
  SetShellVarContext current
  ReadRegStr $0 HKLM "${UNINST_KEY}" "InstallLocation"
  ${If} $0 != ""
  ${AndIf} $0 == $INSTDIR
    StrCpy $Mode all
    SetShellVarContext all
  ${EndIf}
  !insertmacro PROGRAM_NAMES

  ${If} $Mode == all
  ${AndIf} $IsAdmin != 1
    ${If} $Elevated != 1
      ; What is the user's own is removed by this copy, and only when the program is gone: the
      ; administrator who is asked for can be another user. The program that knows how is kept for it.
      InitPluginsDir
      CopyFiles /SILENT "$INSTDIR\$AppExe" "$PLUGINSDIR\$AppExe"
      ; Windows shows the name of the file in its question. The one that runs now is called Un.exe.
      StrCpy $R2 "$PLUGINSDIR\Uninstall VaultBadger.exe"
      CopyFiles /SILENT "$EXEPATH" "$R2"
      ; _?= lets it run from there, so uninstall.exe can go
      StrCpy $0 "/ELEVATED _?=$INSTDIR"
      ${If} ${Silent}
        StrCpy $0 "/S $0"
      ${EndIf}
      Call un.RunElevated
      ${If} $1 == 0
      ${OrIf} $1 == ${DONE_WITH_DATA}
        ExecWait '"$PLUGINSDIR\$AppExe" --unregister "$INSTDIR"'
        Call un.UserFiles
        ${If} $1 == ${DONE_WITH_DATA}
          Call un.UserData
        ${EndIf}
        StrCpy $1 0
      ${EndIf}
      ${If} $1 != ""
        SetErrorLevel $1
        Quit
      ${EndIf}
    ${EndIf}
    MessageBox MB_ICONSTOP|MB_SETFOREGROUND|MB_TOPMOST "VaultBadger is installed for all users: removing it needs an administrator." /SD IDOK
    SetErrorLevel 740 ; ERROR_ELEVATION_REQUIRED
    Quit
  ${EndIf}
FunctionEnd

Section "un.VaultBadger" SecUnMain
  SectionIn RO
  Call un.AppClosed
  ; The browsers' entries that name this folder's helper and the start with Windows of this
  ; program (crates/ffi/src/bin/vaultbadger-windows.rs). See un.onInit for the other case.
  ${If} $Elevated != 1
    ExecWait '"$INSTDIR\$AppExe" --unregister' $0
  ${EndIf}
  ${UnpinShortcut} "$SMPROGRAMS\VaultBadger.lnk"
  Delete "$SMPROGRAMS\VaultBadger.lnk"
  Delete "$DESKTOP\VaultBadger.lnk"
  !insertmacro SWEEP
  !insertmacro DELETE_PROGRAM "$AppExe"
  !insertmacro DELETE_PROGRAM "$RelayExe"
  !insertmacro DELETE_PROGRAM "$UpdateExe"
  Delete "$INSTDIR\LICENSE.md"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.md"
  ; The folder goes only when it is empty: whatever else is there is the user's. A virus scanner
  ; can keep a deleted file, and so the folder, for a moment.
  ${For} $2 1 10
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    ${IfNot} ${FileExists} "$INSTDIR\*.*"
      ${Break}
    ${EndIf}
    Sleep 200
  ${Next}
  DeleteRegValue SHCTX "Software\Classes\.kdbx\OpenWithProgids" "${PROGID}"
  DeleteRegKey /ifempty SHCTX "Software\Classes\.kdbx\OpenWithProgids"
  DeleteRegKey /ifempty SHCTX "Software\Classes\.kdbx"
  DeleteRegKey SHCTX "Software\Classes\${PROGID}"
  !insertmacro TYPES_CHANGED
  DeleteRegKey SHCTX "${UNINST_KEY}"
  ${If} $Elevated != 1
    Call un.UserFiles
  ${EndIf}
SectionEnd

; Not ticked. For the user who uninstalls.
Section /o "un.My settings, recent files and Hello data" SecUnData
  ${If} $Elevated == 1
    SetErrorLevel ${DONE_WITH_DATA}
  ${Else}
    Call un.UserData
  ${EndIf}
SectionEnd
