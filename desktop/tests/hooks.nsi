; Runs only what ../windows/hooks.nsh adds to the installer and the uninstaller, for test_installer.py.
; It installs nothing, and it only reads the registry. The app is in the folder MYTOPUS_TEST_APP.
;
; PLUGINS   the plugins that Tauri uses
; PARTS     where `cargo tauri build` puts the parts of the real installer
; HOOKS     the folder with hooks.nsh and English.nsh
; VERSION   the version that this pretends to be
; KEY       where in the registry it looks for the version that is installed

Unicode true
RequestExecutionLevel user
AutoCloseWindow true
Name "Mytopus test"
OutFile "${OUT}"
!addplugindir "${PLUGINS}"

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include "Win\RestartManager.nsh"

!include "${HOOKS}\hooks.nsh"

; Not the real names: the hooks also delete what is called so in the registry.
!define PRODUCTNAME "Mytopus test"
!define MANUKEY "Software\Mytopus test"
!define MANUPRODUCTKEY "${MANUKEY}\Mytopus test"
!define MAINBINARYNAME "mytopus-desktop"
!define UNINSTKEY "${KEY}"

Var Arguments
Var Answer
Var PassiveMode
Var UpdateMode
Var DeleteAppDataCheckboxState

!include "${PARTS}\console.nsh"
!include "${PARTS}\process.nsh"

!insertmacro NSIS_HOOK_PREFINISHPAGE
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!include "${HOOKS}\English.nsh"

Section
  ReadEnvStr $INSTDIR "MYTOPUS_TEST_APP"
  ${GetParameters} $Arguments
  ${GetOptions} $Arguments "/FORGET" $Answer
  ${IfNot} ${Errors}
    StrCpy $DeleteAppDataCheckboxState 1
  ${EndIf}
  ${GetOptions} $Arguments "/INSTALL" $Answer
  ${IfNot} ${Errors}
    ; The key is one that every Windows has for all of its users.
    SetShellVarContext all
    Call AnnounceUpdate
    ; As if the person had chosen to remove the other version first.
    ExecWait '"$EXEPATH" /S' $Answer
    SetErrorLevel $Answer
    Quit
  ${EndIf}
  !insertmacro NSIS_HOOK_PREUNINSTALL
  !insertmacro NSIS_HOOK_POSTUNINSTALL
SectionEnd
