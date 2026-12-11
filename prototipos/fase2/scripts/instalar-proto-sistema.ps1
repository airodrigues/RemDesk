# DESCARTAVEL (Portao 0, itens G7 e G8). Roda ELEVADO, so depois do "sim" do dono.
# Copia o proto-sistema.exe para C:\Program Files\RemDeskProto\, cria a pasta de
# dados C:\ProgramData\RemDeskProto\ (so o sistema, os administradores e a conta
# do dono leem), cria o servico RemDeskProto sem reinicio automatico e o inicia
# uma vez.
#   Sem -Inicio (G7): inicio MANUAL, modo "servico"; encerra sozinho em 7 minutos.
#   Com -Inicio (G8): inicio AUTOMATICO (sobe junto com o Windows), modo
#   "servico-inicio". Iniciado agora, com o dono na conta, e o ensaio: encerra
#   em 6 minutos. Ao subir com ninguem na conta (depois de ligar o desktop),
#   volta o proprio inicio para manual e encerra em ate 10 minutos.
# Para desfazer: remover-proto-sistema.ps1 (mesma pasta).
param(
    [Parameter(Mandatory = $true)][string]$Usuario,
    [string]$Registro = "",
    [switch]$Inicio
)
$ErrorActionPreference = 'Stop'
if ($Registro) { Start-Transcript -Path $Registro -Force | Out-Null }
try {
    $origem = Join-Path $PSScriptRoot '..\target\release\proto-sistema.exe'
    $pasta = 'C:\Program Files\RemDeskProto'
    $dados = 'C:\ProgramData\RemDeskProto'
    if (Get-Service -Name RemDeskProto -ErrorAction SilentlyContinue) { throw 'o servico RemDeskProto ja existe; rode antes o remover-proto-sistema.ps1' }
    New-Item -ItemType Directory -Force $pasta | Out-Null
    Copy-Item $origem (Join-Path $pasta 'proto-sistema.exe') -Force
    New-Item -ItemType Directory -Force $dados | Out-Null
    # Sistema e administradores: tudo. A conta do dono: so ler (o agente le as imagens por ela).
    & icacls.exe $dados /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' "${Usuario}:(OI)(CI)RX" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'icacls falhou' }
    # New-Service, e nao sc.exe: o PowerShell 5.1 quebra as aspas do caminho com espaco ao chamar sc.exe.
    if ($Inicio) {
        $caminho = '"C:\Program Files\RemDeskProto\proto-sistema.exe" servico-inicio'
        $tipo = 'Automatic'
    } else {
        $caminho = '"C:\Program Files\RemDeskProto\proto-sistema.exe" servico'
        $tipo = 'Manual'
    }
    New-Service -Name RemDeskProto -BinaryPathName $caminho -DisplayName 'RemDesk prototipo (temporario)' -StartupType $tipo | Out-Host
    $lido = (Get-CimInstance Win32_Service -Filter "Name='RemDeskProto'")
    Write-Host ("PathName: " + $lido.PathName + " | conta: " + $lido.StartName + " | inicio: " + $lido.StartMode)
    if ($lido.PathName -ne $caminho) {
        & sc.exe delete RemDeskProto | Out-Host
        throw 'o caminho do servico nao ficou como devia; servico apagado'
    }
    & sc.exe qfailure RemDeskProto | Out-Host
    & sc.exe start RemDeskProto | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'sc start falhou' }
    Write-Host 'Servico de teste instalado e iniciado.'
} catch {
    Write-Host "ERRO: $_"
} finally {
    if ($Registro) { Stop-Transcript | Out-Null }
}
