# DESCARTAVEL (Portao 0, itens G7 e G8). Roda ELEVADO.
# Para e apaga o servico RemDeskProto, encerra qualquer proto-sistema que tenha
# sobrado e apaga C:\Program Files\RemDeskProto\ e C:\ProgramData\RemDeskProto\.
# Funciona mesmo com a instalacao pela metade (o que nao existir e ignorado).
param([string]$Registro = "")
if ($Registro) { Start-Transcript -Path $Registro -Force | Out-Null }
if (Get-Service -Name RemDeskProto -ErrorAction SilentlyContinue) {
    & sc.exe stop RemDeskProto | Out-Host
    Start-Sleep -Seconds 3
}
Get-Process -Name proto-sistema -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
if (Get-Service -Name RemDeskProto -ErrorAction SilentlyContinue) { & sc.exe delete RemDeskProto | Out-Host }
Start-Sleep -Seconds 1
foreach ($p in 'C:\Program Files\RemDeskProto', 'C:\ProgramData\RemDeskProto') {
    if (Test-Path $p) { Remove-Item -Recurse -Force $p -ErrorAction SilentlyContinue }
}
Write-Host '--- conferencia ---'
& sc.exe query RemDeskProto | Out-Host
Write-Host ("Program Files\RemDeskProto existe: " + (Test-Path 'C:\Program Files\RemDeskProto'))
Write-Host ("ProgramData\RemDeskProto existe: " + (Test-Path 'C:\ProgramData\RemDeskProto'))
Write-Host ("processos proto-sistema: " + @(Get-Process -Name proto-sistema -ErrorAction SilentlyContinue).Count)
if ($Registro) { Stop-Transcript | Out-Null }
