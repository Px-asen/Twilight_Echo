Unicode true
RequestExecutionLevel user
Name "Twilight Echo GPUI"
OutFile "${SETUP_EXE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_FILENAME}"
Icon "${APP_ICON}"
UninstallIcon "${APP_ICON}"
!ifdef STORE_PAYLOAD
  SetCompress off
!else
  SetCompressor /SOLID lzma
!endif

!include LogicLib.nsh
!include "${PROJECT_DIR}\gpui-owned-files.nsh"
!include gpui-managed-installer.nsh
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\52012069-c962-5125-96cf-86809b3ce164"
!define INSTALL_KEY "Software\52012069-c962-5125-96cf-86809b3ce164"
!define UNINSTALL_EXE "Uninstall ${APP_FILENAME}.exe"

Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Function .onInit
  !insertmacro customInit
FunctionEnd

Function un.onInit
  !insertmacro customUnInit
FunctionEnd

Section
  !insertmacro customCheckAppRunning
  ; The installed version owns the inventory required to retire its payload.
  ${If} ${FileExists} "$INSTDIR\${UNINSTALL_EXE}"
    InitPluginsDir
    CopyFiles /SILENT "$INSTDIR\${UNINSTALL_EXE}" "$PLUGINSDIR\old-uninstall.exe"
    StrCpy $0 2
    ExecWait '"$PLUGINSDIR\old-uninstall.exe" /S --updated _?=$INSTDIR' $0
    ${If} $0 != 0
      SetErrorLevel $0
      Abort
    ${EndIf}
  ${EndIf}
  SetOutPath "$INSTDIR"
  File /r "${PAYLOAD}\*"
  WriteUninstaller "$INSTDIR\${UNINSTALL_EXE}"
  CreateShortcut "$SMPROGRAMS\Twilight Echo GPUI.lnk" "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
  WriteRegStr HKCU "${INSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Twilight Echo GPUI"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALL_EXE}"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALL_EXE}" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Function .onInstSuccess
  IfSilent +2
  ExecShell "open" "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
FunctionEnd

Section "Uninstall"
  !insertmacro customCheckAppRunning
  !insertmacro gpuiRetireOwnedFiles
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "--updated" $1
  ${If} ${Errors}
    !insertmacro gpuiRemoveAutoStart
  ${EndIf}
  Delete "$SMPROGRAMS\Twilight Echo GPUI.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${INSTALL_KEY}"
SectionEnd
