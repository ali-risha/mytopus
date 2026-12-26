; What the installer for Windows does in addition to the usual. Tauri puts these macros into its
; script. The texts are in English.nsh.

; Set by an installer that brings another version, for the uninstaller of the old one.
!define UPDATE_SIGN "MYTOPUS_UPDATE"

; ---- Installer ----

!define MUI_WELCOMEPAGE_TEXT "$(mytopusWelcome)"

; This is a place outside of all sections, and everything that the function needs is known here.
!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_CUSTOMFUNCTION_GUIINIT AnnounceUpdate

  ; If an older version is installed, the installer offers to remove it first. The uninstaller of
  ; that version has to know that a new one follows. Otherwise it would disconnect all agents, and
  ; the person would have to connect them again after every update.
  Function AnnounceUpdate
    Push $0
    ReadRegStr $0 SHCTX "${UNINSTKEY}" "DisplayVersion"
    ${If} $0 != ""
    ${AndIf} $0 != "${VERSION}"
      System::Call 'kernel32::SetEnvironmentVariable(t "${UPDATE_SIGN}", t "1")'
    ${EndIf}
    Pop $0
  FunctionEnd
!macroend

; ---- Uninstaller ----

; Where the program keeps its things. A register would not do: the macros of Tauri use them too.
Var MytopusHome

!macro NSIS_HOOK_PREUNINSTALL
  ReadEnvStr $0 "${UPDATE_SIGN}"
  ${If} $0 == "1"
    ; Then the entry for starting with the computer and the icons on the desktop stay too.
    StrCpy $UpdateMode 1
  ${EndIf}
  ${If} $UpdateMode <> 1
    ; While the app runs, it would connect the agents again.
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    !insertmacro DISCONNECT_AGENTS "$INSTDIR\mytopus.exe"
    !insertmacro FIND_HOME
    !insertmacro REMOVE_PROGRAM_OF_AGENTS
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ; What the task manager of Windows remembers about programs that start with the computer.
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${PRODUCTNAME}"
    ; In which folder the app was. Tauri keeps that, but nobody needs it any more.
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
    !insertmacro FIND_HOME
    ${If} $DeleteAppDataCheckboxState = 1
      Delete "$MytopusHome\desktop.json"
    ${EndIf}
    ${If} $PassiveMode <> 1
      !insertmacro SAY_WHAT_STAYS
    ${EndIf}
  ${EndIf}
!macroend

; Takes Mytopus out of the files of all agents. An agent would show errors if its entry stayed
; behind without the program.
!macro DISCONNECT_AGENTS program
  !define /redef LABEL "disconnect_${__COUNTER__}"
  ${If} ${FileExists} "${program}"
    ${LABEL}_again:
    DetailPrint "$(mytopusDisconnects)"
    nsExec::ExecToLog '"${program}" disconnect --all'
    Pop $0
    ${If} $0 != "0"
    ${AndIf} $PassiveMode <> 1
      MessageBox MB_ICONEXCLAMATION|MB_ABORTRETRYIGNORE "$(mytopusNotDisconnected)" /SD IDIGNORE IDRETRY ${LABEL}_again IDIGNORE ${LABEL}_go_on
      Abort
      ${LABEL}_go_on:
    ${EndIf}
  ${EndIf}
!macroend

; The program looks at the same variable itself.
!macro FIND_HOME
  ReadEnvStr $MytopusHome "MYTOPUS_HOME"
  ${If} $MytopusHome == ""
    StrCpy $MytopusHome "$PROFILE\.mytopus"
  ${EndIf}
!macroend

; Only what Mytopus put there itself, name by name. Everything else in this folder is the brain.
!macro REMOVE_PROGRAM_OF_AGENTS
  ; An agent that is still open may still run it.
  !insertmacro RestartManager_StartSession $RestartManagerSession
  ${If} $RestartManagerSession != ""
    !insertmacro RestartManager_RegisterFile $RestartManagerSession "$MytopusHome\bin\mytopus.exe"
    ${If} $0 = 0
      System::Call 'RSTRTMGR::RmShutdown(p $RestartManagerSession, i ${RmForceShutdown}, p 0) i .r0'
    ${EndIf}
    !insertmacro RestartManager_EndSession $RestartManagerSession
  ${EndIf}
  Delete "$MytopusHome\bin\mytopus.exe"
  Delete "$MytopusHome\bin\origin.json"
  Delete "$MytopusHome\bin\old-*"
  Delete "$MytopusHome\bin\new-*"
  RMDir "$MytopusHome\bin"
  ; The files of WebView2, which showed the window. It needs a moment to end.
  ${For} $2 1 40
    RMDir /r "$MytopusHome\webview\EBWebView"
    ${IfNot} ${FileExists} "$MytopusHome\webview\EBWebView\*.*"
      ${Break}
    ${EndIf}
    Sleep 250
  ${Next}
  RMDir "$MytopusHome\webview"
!macroend

; The brain belongs to the person, not to the app. So it stays, but they have to know where.
!macro SAY_WHAT_STAYS
  ReadEnvStr $2 "MYTOPUS_BRAIN"
  ${If} $2 == ""
    StrCpy $2 "$PROFILE\Mytopus"
  ${EndIf}
  ${If} ${FileExists} "$2\*.*"
    MessageBox MB_ICONINFORMATION|MB_OK "$(mytopusStays)$\n$\n$2$\n$MytopusHome" /SD IDOK
  ${EndIf}
!macroend
