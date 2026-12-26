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
  ; The program does not do this for an agent. But a person can let an agent remove the app, and then
  ; the entries have to go too. By these signs the program knows agents, see crates/cli/src/ui.rs.
  !insertmacro FORGET_SIGN "CLAUDECODE"
  !insertmacro FORGET_SIGN "CODEX_SANDBOX"
  !insertmacro FORGET_SIGN "CURSOR_AGENT"
  !insertmacro FORGET_SIGN "GEMINI_CLI"
  !insertmacro FORGET_SIGN "OPENCODE"
  !insertmacro FORGET_SIGN "AI_AGENT"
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

!macro FORGET_SIGN name
  System::Call 'kernel32::SetEnvironmentVariable(t "${name}", p 0)'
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
  ; An agent that is still open may still run it, and may start it again when it ends.
  ${For} $2 1 10
    !insertmacro END_PROGRAM "$MytopusHome\bin\mytopus.exe"
    Delete "$MytopusHome\bin\mytopus.exe"
    ${IfNot} ${FileExists} "$MytopusHome\bin\mytopus.exe"
      ${Break}
    ${EndIf}
    Sleep 200
  ${Next}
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

; Ends every program that runs from this file, and no other one. The Restart Manager of Windows, which
; Tauri uses for the app, would do more: it presses Ctrl+C in the console of the program. That is also
; the console of the agent that started it, so the agent and its terminal would end too.
!macro END_PROGRAM file
  ; This keeps all registers as they are.
  System::Store "S"
  StrCpy $6 "${file}"
  System::Call 'kernel32::GetLongPathNameW(w r6, w .r6, i ${NSIS_MAX_STRLEN})'
  System::Alloc 65536
  Pop $1
  StrCpy $2 0
  System::Call 'psapi::EnumProcesses(p r1, i 65536, *i .r2)'
  ; $2 is the size of the list. Each number of a process has 4 bytes.
  IntOp $2 $2 - 4
  ${ForEach} $3 0 $2 + 4
    IntPtrOp $4 $1 + $3
    System::Call '*$4(i .r4)'
    ; The program may be ended, asked for its name, and waited for.
    System::Call 'kernel32::OpenProcess(i 0x101001, i 0, i r4) p .r5'
    ${If} $5 P<> 0
      StrCpy $7 ""
      StrCpy $8 ${NSIS_MAX_STRLEN}
      System::Call 'kernel32::QueryFullProcessImageNameW(p r5, i 0, w .r7, *i r8r8)'
      System::Call 'kernel32::GetLongPathNameW(w r7, w .r7, i ${NSIS_MAX_STRLEN})'
      ${If} $7 != ""
      ${AndIf} $7 == $6
        System::Call 'kernel32::TerminateProcess(p r5, i 1)'
        System::Call 'kernel32::WaitForSingleObject(p r5, i 5000)'
      ${EndIf}
      System::Call 'kernel32::CloseHandle(p r5)'
    ${EndIf}
  ${Next}
  System::Free $1
  System::Store "L"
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
