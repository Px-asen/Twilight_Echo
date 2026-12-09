; Only the dedicated per-user GPUI program tree is replaceable. Never follow the
; stock /D override, a moved uninstaller, or a junction into a profile or library.
!macro gpuiValidateRoot expected mode
  GetFullPathName $0 "${expected}"
  GetFullPathName $1 "$INSTDIR"
  StrCpy $R8 1
  ${If} $0 != $1
    StrCpy $R8 0
  ${Else}
    System::Call 'kernel32::GetFileAttributesW(w r1)i.r2'
    ${If} $2 == -1
      !if "${mode}" == "remove"
        StrCpy $R8 0
      !endif
    ${Else}
      IntOp $2 $2 & 0x400 ; FILE_ATTRIBUTE_REPARSE_POINT
      ${If} $2 != 0
        StrCpy $R8 0
      ${Else}
        ; Existing trees must bear the identity from the actual managed payload.
        ClearErrors
        FileOpen $3 "$INSTDIR\gpui-install.id" r
        ${If} ${Errors}
          StrCpy $R8 0
          !if "${mode}" == "install"
            ; A genuinely empty program folder has no content to claim.
            StrCpy $R8 1
            FindFirst $6 $7 "$INSTDIR\*.*"
            ${DoWhile} $7 != ""
              ${If} $7 != "."
              ${AndIf} $7 != ".."
                StrCpy $R8 0
                ${ExitDo}
              ${EndIf}
              FindNext $6 $7
            ${Loop}
            FindClose $6
          !endif
        ${Else}
          FileRead $3 $4
          FileClose $3
          ${If} $4 != "${APP_ID}"
            StrCpy $R8 0
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro gpuiRequireManagedRoot mode
  StrCpy $R7 "$LOCALAPPDATA\Programs"
  System::Call 'shell32::SHGetKnownFolderPath(g "{5CD7AEE2-2219-4A67-B85D-6C9CE15660CB}", i 0, p 0, *p .r2)i.r1'
  ${If} $1 == 0
    System::Call '*$2(&w${NSIS_MAX_STRLEN} .s)'
    Pop $R7
    System::Call 'ole32::CoTaskMemFree(p r2)'
  ${EndIf}
  !insertmacro gpuiValidateRoot "$R7\${APP_FILENAME}" "${mode}"
  ${If} $R8 == 0
    MessageBox MB_OK|MB_ICONSTOP "Twilight Echo GPUI cannot change this folder. Use the original per-user GPUI installation folder. No files have been changed." /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
!macroend

!macro customInit
  !insertmacro gpuiRequireManagedRoot "install"
!macroend
!macro customUnInit
  !insertmacro gpuiRequireManagedRoot "remove"
!macroend

; A portable copy or source build can use the same executable name. Never find
; or kill a process by name: test only the exact image that will be replaced.
!macro customCheckAppRunning
  ${If} ${FileExists} "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
    StrCpy $R6 0
    gpui_wait_for_exit:
    System::Call 'kernel32::CreateFileW(w "$INSTDIR\${APP_EXECUTABLE_FILENAME}", i 0x40000000, i 7, p 0, i 3, i 0, p 0)p.r2'
    ${If} $2 != -1
      System::Call 'kernel32::CloseHandle(p r2)'
    ${Else}
      IntOp $R6 $R6 + 1
      ${If} $R6 < 12
        Sleep 250
        Goto gpui_wait_for_exit
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Exit the installed Twilight Echo GPUI player, then retry. If it is already closed, check that this folder is writable." /SD IDCANCEL IDRETRY gpui_wait_for_exit
      SetErrorLevel 2
      Quit
    ${EndIf}
  ${EndIf}
!macroend

!macro customRemoveFiles
  !include "${PROJECT_DIR}\gpui-owned-files.nsh"
  !insertmacro gpuiRetireOwnedFiles
  ${IfNot} ${isUpdated}
    ; Keep the autostart preference on upgrades. Never remove Electron's entry,
    ; a portable entry or a value that no longer targets this managed install.
    ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
    ${If} $0 == '"$INSTDIR\${APP_EXECUTABLE_FILENAME}"'
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
    ${EndIf}
    Delete "$LOCALAPPDATA\${APP_INSTALLER_STORE_FILE}"
    RMDir "$LOCALAPPDATA\${APP_PACKAGE_NAME}-updater"
  ${EndIf}
!macroend
