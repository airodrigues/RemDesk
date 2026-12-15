# RemDesk

Acesso remoto ao desktop de casa, escrito em Rust do zero. São duas partes:

1. **Ligar o desktop de longe.** Um Android antigo fica em casa, na tomada. Pelo Tailscale, você manda um comando a ele, e ele envia o pacote de Wake-on-LAN que liga o desktop.
2. **Usar o desktop de longe.** Pelo navegador (Chrome ou Edge) do notebook ou do celular, você vê a tela e controla o mouse e o teclado, com som, área de transferência e arquivos nas duas direções.

Tudo passa só pela rede privada do [Tailscale](https://tailscale.com): nada fica aberto para a internet.

> O [RustDesk](https://github.com/rustdesk/rustdesk) serviu só de referência de funcionalidades. Nenhum código dele foi copiado (ele é AGPL-3.0).

## Situação

| Parte | Situação |
|---|---|
| Fase 1: agente no Android que liga o desktop | Construída; teste de sete dias em andamento |
| Fase 2: tela, mouse e teclado pelo navegador | Construída, instalada e aceita |
| Copiar e colar, arquivos, som | Construídos e aceitos |
| Escala do notebook (o desktop se ajusta à tela de quem controla) | Construída e aceita |
| Janela de estatísticas (atraso, quadros, compressor, arquivos) | Construída e aceita |
| Demais funcionalidades do RustDesk | Não iniciadas |

Só foi instalado e testado num desktop Windows 11 com placa NVIDIA, controlado por um notebook Windows e por celulares Android.

## Como funciona (fase 2)

- **Um programa só, `remdesk.exe`, instalado como serviço do Windows.** Ele é ao mesmo tempo o servidor web: entrega a página, escuta só no endereço do Tailscale na porta 443 e usa o certificado HTTPS que o Tailscale fornece.
- **A página** é um único arquivo HTML com JavaScript puro, embutido no programa. Ela não usa nenhuma biblioteca de fora.
- **Imagem:** captura pelo DXGI Desktop Duplication; conversão BGRA → NV12 e compressão H.264 feitas na placa de vídeo, pelo Media Foundation (na NVIDIA, o NVENC). No navegador, o vídeo é descomprimido pelo WebCodecs.
- **Transporte:** um WebSocket sobre HTTPS leva vídeo, som (PCM 48 kHz estéreo), mouse, teclado e área de transferência. Os arquivos vão por pedidos HTTP separados.
- **Sessão do usuário:** o serviço roda com a conta do sistema e abre um "ajudante" na sessão de quem está usando o Windows. É o ajudante que captura a tela e injeta o mouse e o teclado. Assim funcionam também a tela de login, o bloqueio e a janela de permissão de administrador.
- **Segurança:** só aceita conexões vindas do Tailscale e do dono da máquina (conferido pelo próprio Tailscale), além da senha do RemDesk, com limite de tentativas. Um aparelho por vez. Há registro de acessos.

## Estrutura

| Pasta | O que é |
|---|---|
| `crates/remdesk-host` | O programa do desktop (`remdesk.exe`): serviço, ajudante, captura, compressão, servidor web e página (`assets/index.html`) |
| `crates/remdesk-host-core` | Regras puras do desktop, sem Windows (protocolo, sessão, senha, ritmo do vídeo, escala, estatísticas), com testes |
| `crates/remdesk-agent` | Núcleo do agente que liga o desktop (Wake-on-LAN, filtro de acesso, página) |
| `crates/remdesk-agent-jni` | Ponte do núcleo para o app Android |
| `crates/remdesk-agent-cli` | O mesmo agente como programa de PC |
| `android/` | App Android do agente (Kotlin) |
| `docs/` | Memória do projeto: comece por `docs/INDEX.md` |

## Compilar e testar

Requisitos: Rust estável, Windows 10/11 para o `remdesk-host`, e, para o app Android, o Android SDK/NDK e o `cargo-ndk`.

```powershell
cargo build --release -p remdesk-host
cargo test -p remdesk-host -p remdesk-host-core
```

Para o app Android: `android\gradlew.bat -p android assembleDebug`.

## Instalar no desktop

No desktop com o Tailscale conectado, abra o PowerShell **como administrador** e rode:

```powershell
.\remdesk.exe install
& "C:\Program Files\RemDesk\remdesk.exe" set-password
```

Depois, abra `https://<nome-da-máquina>.<sua-rede>.ts.net` no navegador de outro aparelho do mesmo Tailscale. O passo a passo completo, com os pontos de atenção, está em [`docs/instalar-em-outro-pc.md`](docs/instalar-em-outro-pc.md).

Para desinstalar: `& "C:\Program Files\RemDesk\remdesk.exe" uninstall`, também como administrador.

## Como o projeto é feito

Cada funcionalidade passa por conversa, design escrito e aprovado, plano e código com testes. Os designs e planos ficam em `docs/superpowers/`, e as decisões, em `docs/decisoes.md`.
