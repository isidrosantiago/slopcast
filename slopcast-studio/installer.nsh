; Slopcast Studio's own steps in the Windows setup Tauri makes
; (tauri.conf.json, bundle > windows > nsis > installerHooks).
;
; Uninstalling Studio asks whether to take the mod out of the game too (yes
; by default) and whether to delete the stations (no by default), then has
; Studio's exe do it (main.rs, `uninstall`), before the exe is deleted.
; Exit codes: 0 done or nothing to do, 1 failed, 2 the game is running.
;
; An update runs the old version's uninstaller too: then nothing is asked
; and the mod and the stations stay as they are. Two ways an update runs it:
; the updater's /UPDATE ($UpdateMode is 1), and a newer setup run by hand,
; whose "uninstall before installing" runs it in place with _?= (so $EXEDIR
; is the install folder). Uninstalled from Windows' Apps settings, NSIS
; copies the uninstaller to a temp folder first, so $EXEDIR is not.

!macro NSIS_HOOK_PREUNINSTALL
  Push $R8
  Push $R9
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    StrCpy $R8 ""
    MessageBox MB_YESNO|MB_ICONQUESTION "Also remove the Slopcast mod from the game?$\n$\nYour stations are kept unless you choose to delete them next." /SD IDYES IDNO slopcast_ask_stations
    StrCpy $R8 "--remove-mod"
    slopcast_ask_stations:
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your stations?$\n$\nThese are the stations you made in Studio, kept in the mods folder (slopcast\radio). Your original music files are not touched." /SD IDNO IDNO slopcast_run
    StrCpy $R8 "$R8 --delete-stations"
    slopcast_run:
    ${If} $R8 != ""
      slopcast_retry:
      ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" $R8' $R9
      ${If} $R9 == 2
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "The game is running. Close it, then choose Retry.$\n$\nCancel leaves the mod and your stations as they are." /SD IDCANCEL IDRETRY slopcast_retry
      ${ElseIf} $R9 != 0
        MessageBox MB_OK|MB_ICONEXCLAMATION "Slopcast could not be taken out of the game completely. Check the mods folder for slopcast.dll." /SD IDOK
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $R9
  Pop $R8
!macroend
