; Additions to Tauri's installer for Farloop. The installer runs as the current user
; and never asks for administrator rights.

!macro NSIS_HOOK_PREINSTALL
  ; An update replaces farloop.exe, which Windows refuses while the daemon runs from it.
  IfFileExists "$INSTDIR\farloop.exe" 0 +2
    ExecWait '"$INSTDIR\farloop.exe" stop'
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Put the folder that holds farloop.exe on this user's PATH, so that a new terminal
  ; finds the `farloop` command. The app does it itself, in Rust: an installer script
  ; cannot read a PATH longer than its own string limit without cutting it short.
  ExecWait '"$INSTDIR\farloop-app.exe" --add-to-path'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; The daemon stops first: Windows will not delete a program that is running.
  IfFileExists "$INSTDIR\farloop.exe" 0 +2
    ExecWait '"$INSTDIR\farloop.exe" stop'
  ; When Farloop is really being removed (not replaced by a newer one), it takes itself
  ; out of the list of browsers, so that no link is sent to a handler that is gone. An
  ; update keeps the person's choice of default browser.
  ${If} $UpdateMode <> 1
    IfFileExists "$INSTDIR\farloop.exe" 0 +2
      ExecWait '"$INSTDIR\farloop.exe" browser unregister'
  ${EndIf}
  ExecWait '"$INSTDIR\farloop-app.exe" --remove-from-path'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; "Delete the application data" also means this computer's key and its pairing with
  ; the phone. The daemon keeps them in %LOCALAPPDATA%\Farloop\Data, wherever the
  ; programs were installed. Without that tick they stay, and a later install finds the
  ; phone still paired.
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RMDir /r "$LOCALAPPDATA\Farloop\Data"
    RMDir "$LOCALAPPDATA\Farloop"
  ${EndIf}
!macroend
