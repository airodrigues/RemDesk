# RemDesk: som do desktop no aparelho que controla — design curto

Data: 2026-12-12. Situação: **aprovado pelo dono em 2026-12-12** ("Aprovo"). A aprovação não autoriza instalar nada: reinstalar o serviço é pedido na hora.

## Por que

O dono quer ouvir o som do desktop no notebook ou no S25 enquanto usa o RemDesk (vídeo, reunião vista no desktop), contínuo, com atraso baixo e junto com a imagem. Microfone ficou de fora: para ditado ele usa o microfone do próprio notebook e copia o texto.

## Objetivos

- O que sai nos alto-falantes do desktop toca na página, contínuo.
- Atraso baixo e som junto com a imagem (sem diferença perceptível entre boca e voz num vídeo).
- Funciona no notebook (Chrome, Edge) e no S25.

## Fora do escopo

- Microfone (aparelho → desktop).
- Escolher qual programa ou dispositivo de saída é ouvido: é o som padrão do desktop, inteiro.
- Silenciar os alto-falantes de casa.

## Anti-objetivos

- O som atrasar ou travar o mouse e o teclado.
- O som ficar cada vez mais atrasado com o tempo (acúmulo de fila).
- Tocar sozinho sem o dono pedir.

## Abordagens (escolha do dono: 1)

1. **Som sem compressão** (PCM, 48 kHz, estéreo, 16 bits, ~1,5 Mbit/s) pela conexão de trabalho, tocado pela página. Escolhida: menor atraso, mais simples, sem biblioteca nova.
2. AAC pelo Media Foundation do Windows e descompressão pelo navegador: 10× menos banda, mais código e 20 a 40 ms a mais.
3. WebRTC: descartado, refaria a conexão inteira.

## Como funciona

- **Captura:** o ajudante escuta o dispositivo de saída padrão em modo "loopback" do WASAPI, em blocos de 10 ms, e converte para 48 kHz estéreo 16 bits se o Windows entregar outro formato. Cada bloco leva o instante da captura no mesmo relógio do vídeo (`QueryPerformanceCounter`).
- **Envio:** mensagem binária nova (tipo 5, mesmo cabeçalho de 10 bytes) na conexão de trabalho, fora do portão do vídeo (o som não espera quadro de vídeo, e o vídeo não espera som). Se a rede não der conta, blocos antigos de som são jogados fora no desktop, nunca acumulados (máximo de ~100 ms na fila).
- **Só quando pedido:** o desktop só captura e manda som enquanto a página pediu (mensagem `{"t":"audio","on":true|false}`).
- **Página:** botão "Som" na barra (desligado ao conectar; o navegador só toca som depois de um clique). Toca por um `AudioWorklet` com uma pequena reserva (~40 ms, ajustável) para cobrir a variação da rede; se a reserva passar de ~150 ms, descarta o excesso para não acumular atraso.
- **Sincronia:** como som e vídeo levam o instante de captura no mesmo relógio, a página atrasa o que chegar adiantado para ficarem juntos dentro de ~40 ms.
- **Telas de senha:** o som continua (é o som do Windows); nada muda.
- **Registro:** só "som ligado/desligado", nunca conteúdo.

## Riscos a provar primeiro

1. **O ajudante (conta do sistema, na sessão do dono) consegue capturar o som da sessão do dono.** Primeiro teste, com o serviço instalado. Se não conseguir: um processo de captura com a conta do dono, aberto pelo serviço (como o leitor de arquivos), mandando o som por um cano.
2. Atraso total e sincronia medidos no notebook e no S25 pelo 5G.

## Aceite (com o dono)

1. Um vídeo no desktop: o som toca no notebook, junto com a imagem.
2. Pelo 5G, no S25: o som toca e não fica atrasando com o tempo (10 minutos).
3. Desligar o "Som" para a captura no desktop (registro).
4. Mouse e teclado continuam sem atraso com o som ligado.

## Chamadas do agente (o dono pode mudar)

- Som desligado ao conectar; botão "Som" na barra.
- Alto-falantes de casa continuam tocando.
- Reserva de ~40 ms na página; descarte acima de ~150 ms.
- Formato fixo: 48 kHz, estéreo, 16 bits.
