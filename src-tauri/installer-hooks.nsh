; BoomBang Launcher 2.0: al instalar se quita la versión anterior (Electron, 1.x) sin borrar los datos
; (%APPDATA%\BoomBangLauncher: perfiles, ajustes y cuentas se quedan y los usa la 2.0).

!define BB_OLD_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\23f0ee36-8b4e-5ed1-9661-201942fe2b81"

!macro NSIS_HOOK_PREINSTALL
  ; Dónde se instaló la 1.x (el usuario podía elegir la carpeta); si no consta, la carpeta de siempre.
  ReadRegStr $R2 HKCU "${BB_OLD_KEY}" "InstallLocation"
  StrCmp $R2 "" 0 +2
    StrCpy $R2 "$LOCALAPPDATA\Programs\boombang-launcher"
  IfFileExists "$R2\Uninstall BoomBang Launcher.exe" 0 bb_old_done
    nsExec::Exec 'taskkill /IM "BoomBang Launcher.exe" /F /T'
    Sleep 800
    ExecWait '"$R2\Uninstall BoomBang Launcher.exe" /S /currentuser _?=$R2'
    Delete "$R2\Uninstall BoomBang Launcher.exe"
    RMDir "$R2"
  bb_old_done:
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Actualización desde el launcher (instalador con /S --force-run): se vuelve a abrir solo.
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "--force-run" $R1
  IfErrors bb_no_run 0
    Exec '"$INSTDIR\${MAINBINARYNAME}.exe"'
  bb_no_run:
!macroend
