# KaelOS - punto de restauración antes de cambiar nada (si la Protección del sistema está activa).
. "$PSScriptRoot\Common.ps1"
Remove-Item $KaelFailures -Force -ErrorAction SilentlyContinue   # primer paso del Playbook: avisos de otra pasada

$key = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore'
$name = 'SystemRestorePointCreationFrequency'
# Windows solo crea uno cada 24 h salvo que se quite ese límite durante esta llamada.
$previous = (Get-ItemProperty -Path $key -ErrorAction SilentlyContinue).$name
try {
    Enable-ComputerRestore -Drive "$env:SystemDrive\" -ErrorAction Stop
    Set-ItemProperty -Path $key -Name $name -Value 0 -Type DWord -ErrorAction Stop
    Checkpoint-Computer -Description 'KaelOS - antes del Playbook' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop
    Write-Log 'Punto de restauración creado.'
} catch {
    Write-Fail "Punto de restauración no creado: $($_.Exception.Message)"
} finally {
    if ($null -eq $previous) { Remove-ItemProperty -Path $key -Name $name -ErrorAction SilentlyContinue }
    else { Set-ItemProperty -Path $key -Name $name -Value $previous -Type DWord -ErrorAction SilentlyContinue }
}
