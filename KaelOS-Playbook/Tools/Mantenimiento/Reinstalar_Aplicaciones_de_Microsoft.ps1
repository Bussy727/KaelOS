# Reinstala lo que KaelOS quitó, por si lo necesitas: Edge, Recortes o la Grabadora de voz.
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`""; return }
$apps = [ordered]@{ '1' = @('Microsoft Edge', 'Microsoft.Edge', 'winget'); '2' = @('Recortes', '9MZ95KL8MR0L', 'msstore'); '3' = @('Grabadora de voz', '9WZDNCRFHWKN', 'msstore') }
$apps.GetEnumerator() | ForEach-Object { Write-Host "[$($_.Key)] $($_.Value[0])" }
$pick = $apps[(Read-Host 'Elige')]
if ($pick) {
    if ($pick[1] -eq 'Microsoft.Edge') {
        # Quita el bloqueo que puso el Playbook para que Windows Update no lo reinstalara.
        Remove-ItemProperty 'HKLM:\SOFTWARE\Microsoft\EdgeUpdate', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate' -Name 'DoNotUpdateToEdgeWithChromium', 'Install{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}' -ErrorAction SilentlyContinue
    }
    winget install --id $pick[1] --exact --source $pick[2] --accept-package-agreements --accept-source-agreements
}
Read-Host 'Enter para salir'
