; What Panda's installer does beside Tauri's own
; (DESIGN, "The Windows and Linux applications").
; Everything is the person's own (HKCU: the installer asks for no
; administrator).
;
; Markdown files are offered to Panda in File Explorer's "Open with", and what
; opens them now is left as it is. (Tauri's `fileAssociations` makes the
; application the default at once.)
!define PANDA_PROGID "Panda.Markdown"
!define PANDA_CLASSES "Software\Classes"
!define PANDA_COMMAND '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'

!macro PANDA_OFFER EXT
  WriteRegStr HKCU "${PANDA_CLASSES}\${EXT}\OpenWithProgids" "${PANDA_PROGID}" ""
  WriteRegStr HKCU "${PANDA_CLASSES}\Applications\${MAINBINARYNAME}.exe\SupportedTypes" "${EXT}" ""
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "${PANDA_CLASSES}\${PANDA_PROGID}" "" "Markdown note"
  WriteRegStr HKCU "${PANDA_CLASSES}\${PANDA_PROGID}\shell\open\command" "" '${PANDA_COMMAND}'
  WriteRegStr HKCU "${PANDA_CLASSES}\Applications\${MAINBINARYNAME}.exe" "FriendlyAppName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${PANDA_CLASSES}\Applications\${MAINBINARYNAME}.exe\shell\open\command" "" '${PANDA_COMMAND}'
  !insertmacro PANDA_OFFER ".md"
  !insertmacro PANDA_OFFER ".markdown"
  !insertmacro UPDATEFILEASSOC
!macroend

; "Delete the application data", ticked in the uninstaller, would take the
; drafts too, which are the person's notes: asked again, by their name.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} ${FileExists} "$LOCALAPPDATA\${BUNDLEID}\Drafts\*.*"
    MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "Panda's data has your drafts in it ($LOCALAPPDATA\${BUNDLEID}\Drafts), and every note's history. Delete them too?" /SD IDNO IDYES +2
    StrCpy $DeleteAppDataCheckboxState 0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "${PANDA_CLASSES}\${PANDA_PROGID}"
    DeleteRegKey HKCU "${PANDA_CLASSES}\Applications\${MAINBINARYNAME}.exe"
    DeleteRegValue HKCU "${PANDA_CLASSES}\.md\OpenWithProgids" "${PANDA_PROGID}"
    DeleteRegValue HKCU "${PANDA_CLASSES}\.markdown\OpenWithProgids" "${PANDA_PROGID}"
    !insertmacro UPDATEFILEASSOC
  ${EndIf}
!macroend
