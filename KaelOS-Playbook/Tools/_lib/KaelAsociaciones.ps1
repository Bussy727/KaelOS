# KaelOS Tools - compara la app que Windows usa de verdad en cada formato con la que propone KaelOS.
# Solo lee. La propuesta la deja Install-Apps.ps1 en C:\ProgramData\KaelOS\DefaultApps.xml.
Add-Type -Namespace Kael -Name Assoc -MemberDefinition @'
[DllImport("shlwapi.dll", CharSet = CharSet.Unicode)]
public static extern int AssocQueryStringW(int flags, int str, string assoc, string extra, System.Text.StringBuilder output, ref int size);
'@
# Ejecutable que abre un tipo (.pdf), protocolo (http) o ProgId. Vacío si lo abre una app de la
# Tienda (no tiene ejecutable propio) o si no hay ninguna.
function Get-AssocExe([string]$Assoc) {
    $size = 1024; $out = New-Object Text.StringBuilder $size
    $flags = 0x400                                                # INIT_IGNOREUNKNOWN
    if ($Assoc -like 'Applications\*') { $flags += 2; $Assoc = Split-Path $Assoc -Leaf }   # OPEN_BYEXENAME: si no, lo toma por un .exe
    $ok = [Kael.Assoc]::AssocQueryStringW($flags, 2, $Assoc, 'open', $out, [ref]$size) -eq 0   # EXECUTABLE
    if ($ok -and (Test-Path -LiteralPath $out.ToString() -PathType Leaf)) { $out.ToString() } else { '' }
}
function Get-KaelAssociations([string]$Path = "$env:ProgramData\KaelOS\DefaultApps.xml") {
    foreach ($a in ([xml](Get-Content -LiteralPath $Path -Raw -Encoding UTF8)).DefaultAssociations.Association) {
        $want = Get-AssocExe $a.ProgId
        [pscustomobject]@{ Tipo = $a.Identifier; App = $a.ApplicationName; Ok = [bool]$want -and (Get-AssocExe $a.Identifier) -eq $want }
    }
}
