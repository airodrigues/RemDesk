# S22: acender a tela quando o Wi-Fi não volta — design curto

Data: 2026-12-19. Ramo `fase2-controle`. Mudança pequena no app do S22 (fase 1).

## Por quê

Em 2026-12-15, às 22:42, faltou energia. O roteador voltou, mas o S22, de tela apagada, ficou 3,5 dias fora do Wi-Fi. Nesse tempo o agente estava de pé, mas ninguém alcançava a página. Com a tela apagada, a busca pela rede fica com o chip de Wi-Fi, e o chip nunca achou o roteador. O S22 reconectou 2 s depois de o dono acender a tela (detalhes em `docs/fase1-agente-s22.md`, aceite 6). O dono viaja em 2026-12-20 e fica um mês fora: o S22 precisa se recuperar sozinho.

## Objetivo, fora do escopo, o que seria fracasso

- **Objetivo:** se o S22 ficar sem Wi-Fi por 3 minutos, o próprio app acende a tela, como o dono fez. Assim o S22 nunca fica inalcançável por mais de alguns minutos depois que o roteador volta.
- **Fora do escopo:** religar o Tailscale sozinho; avisar o dono; o link "Conectar" e o filtro de acesso (etapa 3 da fase 2).
- **Fracasso, mesmo funcionando:** o agente cair ou deixar de responder por causa da mudança; a tela acender sem parar com o Wi-Fi presente. O dono disse que a tela acender sozinha, inclusive de madrugada, não incomoda.

## Abordagens consideradas

1. **Trava que acende a tela, chamada pelo vigia** (escolhida pelo dono). Usa `PowerManager` com `SCREEN_DIM_WAKE_LOCK | ACQUIRE_CAUSES_WAKEUP`, por alguns segundos. No Android 16 (alvo 36), essa trava só acende a tela se o app tiver a permissão `TURN_SCREEN_ON`. Ela é declarada no manifesto e concedida pelo `adb` (`appops set com.remdesk.agent TURN_SCREEN_ON allow`); no S22 ela é `signature|privileged|appop`. Mexe só no vigia, que já acorda de minuto em minuto, mesmo com o processo morto.
2. **Abrir a tela do app por cima, com `setTurnScreenOn`.** Precisa de "sobrepor a outros apps" (`SYSTEM_ALERT_WINDOW`), também pelo `adb`, e mexe em mais partes. Fica de reserva se a 1 não acender a tela no S22.
3. **Descartadas:** pedir uma busca de redes pelo app (exige localização ligada e não está provado que reconecta); desligar e religar o Wi-Fi pelo app (proibido desde o Android 10).

## Como funciona

- **A cada toque do vigia (1 minuto)**, ele lê o Wi-Fi direto do Android, sem depender do serviço do agente: se o Wi-Fi está ligado e se há uma rede com transporte Wi-Fi que não seja a VPN.
- **Regra (pura, testada no PC):**
  - com Wi-Fi conectado: zera o "sem Wi-Fi desde";
  - sem Wi-Fi: guarda o "sem Wi-Fi desde" na primeira vez que o vê;
  - **acende a tela** se o Wi-Fi está ligado e desconectado há 3 minutos ou mais, e se a última tela acesa foi há 10 minutos ou mais, ou foi antes de esta falta começar;
  - **não acende** se o Wi-Fi está desligado no aparelho (acender não adiantaria), nem se a tela já está acesa;
  - uma hora no futuro (relógio mexido) conta como recomeço, nunca como "há muito tempo".
- **Acender:** a trava de tela fraca, por 10 s, liberada sozinha; depois a tela apaga no tempo normal (30 s). Sem bloqueio de tela no S22, não há nada para desbloquear. Acender a tela gera o mesmo evento do Android que reconectou o S22 em 2026-12-19.
- **Guardado no aparelho** (junto do registro do vigia, sobrevive a reinícios): "sem Wi-Fi desde", hora da última tela acesa e quantas vezes acendeu.
- **Registro e tela do app:** uma linha no registro (`vigia: sem Wi-Fi há N min; acendendo a tela`) e, na tela do app, uma terceira linha do vigia, só quando já acendeu alguma vez: "O vigia acendeu a tela por falta de Wi-Fi N vezes. Última: …".
- **Falhas nunca derrubam o vigia:** erro ao ler o Wi-Fi ou ao acender vira uma linha de aviso no registro; o alarme é rearmado antes, como hoje.

## Instalação, teste no aparelho e volta atrás

- Antes de instalar: copiar o APK instalado hoje (`0.1.0`, de 2026-12-09) do S22 para o desktop, como reserva.
- A versão nova sobe para `0.1.1`. Depois de instalar: conceder `TURN_SCREEN_ON` pelo `adb` e conferir com `appops get`.
- **Teste com o dono, antes da viagem:** tela do S22 apagada; o dono tira o roteador da tomada por uns 2 minutos e religa. Esperado: em até uns 3 minutos depois de o roteador voltar (falta de 3 min + 1 toque), a tela acende sozinha, o S22 reconecta, a página volta a responder, e o registro mostra a linha do vigia.
- **Se falhar:** tentar a abordagem 2 só se houver tempo; senão, reinstalar o APK reserva e o dono viaja com a versão provada.

## Deixado para quem constrói

Nomes de funções e chaves, onde a leitura do Wi-Fi mora (de preferência reaproveitando o critério de `AgentService.snapshotWifi`) e o texto exato da linha da tela, seguindo o tom das linhas que já existem.
